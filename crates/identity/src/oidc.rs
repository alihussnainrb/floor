//! Floor as an OpenID Connect provider for products.
//!
//! Flow for a product dashboard (`web` client):
//! 1. The product sends the browser to `/oauth/authorize` with PKCE.
//! 2. If the browser has a Floor SSO cookie and the user has a role in the product's project,
//!    Floor redirects straight back with a code. Otherwise the request is parked and the
//!    browser goes to the hosted sign-in page (`/signin?request=…`, rendered by the console).
//! 3. The sign-in page posts the password to `/v1/oidc/requests/{id}/login`, which sets the
//!    SSO cookie and answers with the redirect back to the product. (An AI tool's request is
//!    answered on the console's allow page instead: `crate::ai_tools`.)
//! 4. The product exchanges the code at `/oauth/token` for an access token, an ID token and a
//!    rotating refresh token, and verifies tokens against `/.well-known/jwks.json`.
//!
//! Service clients use `client_credentials` with their secret.

use axum::extract::{Path, Query, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, COOKIE, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use floor::api::{AuthRequestInfo, OidcLogin, OidcLoginResponse};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::clients::{self, ClientRecord};
use crate::http::check_password;
use crate::sessions::{self, Kind};
use crate::{IdentityState, events, keys, tokens, users};

const ACCESS_TTL: i64 = 15 * 60;
const CODE_TTL: Duration = Duration::seconds(60);
const REQUEST_TTL: Duration = Duration::minutes(10);
const REFRESH_TTL: Duration = Duration::days(30);
/// The sign-in cookie. Over https it's `__Host-floor_sso`: browsers take a `__Host-` cookie only
/// from the hostname itself, so a page on a hostname beside Floor's can't put its own there and
/// sign someone in as somebody else.
const COOKIE_NAME: &str = "floor_sso";
const SECURE_COOKIE_NAME: &str = "__Host-floor_sso";
const SUPPORTED_SCOPES: [&str; 4] = ["openid", "profile", "email", "offline_access"];

/// Root-level routes: discovery, JWKS and the OAuth endpoints.
pub fn router(state: IdentityState) -> Router {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/.well-known/jwks.json", get(jwks))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(token))
        .route("/oauth/userinfo", get(userinfo).post(userinfo))
        .route("/oauth/revoke", post(revoke))
        .route("/oauth/logout", get(logout))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            clients_cors,
        ))
        .with_state(state)
}

/// The origin of a URL: `https://sac.example.com` of `https://sac.example.com/auth/callback`.
fn origin_of(url: &str) -> Option<&str> {
    let after = url.find("://")? + 3;
    let end = url[after..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| after + i);
    (end > after).then(|| &url[..end])
}

/// Whether a browser on `origin` may call Floor's OAuth endpoints: it's the origin of a redirect
/// URI that a web or native client has registered (a sign-in page on the product's own origin,
/// which trades its code for tokens with `fetch`).
async fn client_origin(db: &PgPool, origin: &str) -> bool {
    let uris: Vec<String> = sqlx::query_scalar(
        "SELECT u FROM identity.oidc_clients c, unnest(c.redirect_uris) u
          WHERE c.kind IN ('web', 'native')",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();
    uris.iter()
        .filter_map(|u| origin_of(u))
        .any(|o| o.eq_ignore_ascii_case(origin))
}

/// CORS for the OAuth endpoints, for the origins of clients' redirect URIs: a preflight is
/// answered here, and responses carry `Access-Control-Allow-Origin`. Tokens travel in the body
/// and the Authorization header, never cookies, so credentials aren't allowed. (floord's own
/// `server.cors_origins` layer, outside this, is for the `/v1` API.)
async fn clients_cors(
    State(s): State<IdentityState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    use axum::http::header::{
        ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
        ACCESS_CONTROL_MAX_AGE, ORIGIN, VARY,
    };
    let origin = req
        .headers()
        .get(ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let allowed = match &origin {
        Some(o) => client_origin(&s.db, o).await,
        None => false,
    };
    let allow = |res: &mut Response, origin: &str| {
        if let Ok(v) = HeaderValue::from_str(origin) {
            let h = res.headers_mut();
            h.insert(ACCESS_CONTROL_ALLOW_ORIGIN, v);
            h.append(VARY, HeaderValue::from_static("Origin"));
        }
    };
    if req.method() == axum::http::Method::OPTIONS
        && let (true, Some(o)) = (allowed, origin.as_deref())
    {
        let mut res = StatusCode::NO_CONTENT.into_response();
        allow(&mut res, o);
        let h = res.headers_mut();
        h.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST"),
        );
        h.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("authorization, content-type"),
        );
        h.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("3600"));
        return res;
    }
    let mut res = next.run(req).await;
    if let (true, Some(o)) = (allowed, origin.as_deref()) {
        allow(&mut res, o);
    }
    res
}

/// Public `/v1` routes used by the hosted sign-in page.
pub fn signin_router(state: IdentityState) -> Router {
    Router::new()
        .route("/oidc/requests/{id}", get(request_info))
        .route("/oidc/requests/{id}/login", post(request_login))
        .with_state(state)
}

// --- helpers ---------------------------------------------------------------------------------

/// RFC 3986 percent-encoding for query values.
pub(crate) fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn with_query(base: &str, params: &[(&str, Option<&str>)]) -> String {
    let mut url = base.to_owned();
    let mut sep = if base.contains('?') { '&' } else { '?' };
    for (k, v) in params {
        if let Some(v) = v {
            url.push(sep);
            url.push_str(k);
            url.push('=');
            url.push_str(&enc(v));
            sep = '&';
        }
    }
    url
}

fn plain_error(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        format!("Sign-in request rejected: {message}"),
    )
        .into_response()
}

pub(crate) fn host_of(uri: &str) -> String {
    uri.split_once("://")
        .map(|(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest))
        .unwrap_or(uri)
        .to_owned()
}

fn has_scope(scope: &str, want: &str) -> bool {
    scope.split_whitespace().any(|s| s == want)
}

/// Keep only scopes Floor understands, in a stable order.
fn normalize_scope(scope: &str) -> String {
    SUPPORTED_SCOPES
        .iter()
        .filter(|s| has_scope(scope, s))
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_https(s: &IdentityState) -> bool {
    s.issuer.starts_with("https://")
}

fn cookie_name(https: bool) -> &'static str {
    if https {
        SECURE_COOKIE_NAME
    } else {
        COOKIE_NAME
    }
}

fn sso_cookie(headers: &HeaderMap, https: bool) -> Option<String> {
    let name = cookie_name(https);
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
}

fn cookie_header(s: &IdentityState, value: &str, max_age: i64) -> HeaderValue {
    let https = is_https(s);
    let secure = if https { "; Secure" } else { "" };
    let name = cookie_name(https);
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("cookie header is ASCII")
}

fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    if !(43..=128).contains(&verifier.len()) {
        return false;
    }
    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    computed.as_bytes().ct_eq(challenge.as_bytes()).into()
}

/// The user's role in a project, if they have one (and are active).
async fn role_in(db: &PgPool, user_id: Uuid, project_id: Uuid) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT r.role FROM identity.user_roles r JOIN identity.users u ON u.id = r.user_id
         WHERE r.user_id = $1 AND r.project_id = $2 AND u.status = 'active'",
    )
    .bind(user_id)
    .bind(project_id)
    .fetch_optional(db)
    .await?)
}

/// What `user_id` is to `client`: their role in its project, or `operator` for a platform
/// client (only platform operators may sign AI tools in to Floor).
async fn access_for(db: &PgPool, user_id: Uuid, client: &ClientRecord) -> Result<Option<String>> {
    match client.project_id {
        Some(project_id) => role_in(db, user_id, project_id).await,
        None => crate::ai_tools::who_may_connect(db, user_id).await,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn issue_code(
    conn: &mut PgConnection,
    client: &ClientRecord,
    user_id: Uuid,
    redirect_uri: &str,
    scope: &str,
    nonce: Option<&str>,
    code_challenge: &str,
    auth_time: OffsetDateTime,
) -> Result<String> {
    let code = tokens::generate(tokens::CODE_PREFIX)?;
    sqlx::query(
        "INSERT INTO identity.oidc_codes
            (code_hash, client_id, user_id, redirect_uri, scope, nonce, code_challenge,
             auth_time, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(tokens::hash(&code))
    .bind(client.id)
    .bind(user_id)
    .bind(redirect_uri)
    .bind(scope)
    .bind(nonce)
    .bind(code_challenge)
    .bind(auth_time)
    .bind(OffsetDateTime::now_utc() + CODE_TTL)
    .execute(conn)
    .await?;
    Ok(code)
}

// --- discovery -------------------------------------------------------------------------------

async fn discovery(State(s): State<IdentityState>) -> Json<Value> {
    let i = &s.issuer;
    Json(json!({
        "issuer": i,
        "authorization_endpoint": format!("{i}/oauth/authorize"),
        "token_endpoint": format!("{i}/oauth/token"),
        "userinfo_endpoint": format!("{i}/oauth/userinfo"),
        "revocation_endpoint": format!("{i}/oauth/revoke"),
        "end_session_endpoint": format!("{i}/oauth/logout"),
        "jwks_uri": format!("{i}/.well-known/jwks.json"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token", "client_credentials"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["ES256"],
        "scopes_supported": SUPPORTED_SCOPES,
        "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
        "code_challenge_methods_supported": ["S256"],
        "claims_supported": ["sub", "email", "name", "org", "project", "roles", "auth_time", "nonce"],
    }))
}

async fn jwks(State(s): State<IdentityState>) -> Result<Response> {
    let body = keys::jwks(&s.db).await?;
    Ok((
        [(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        )],
        Json(body),
    )
        .into_response())
}

// --- authorize -------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct AuthorizeParams {
    client_id: String,
    redirect_uri: String,
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    scope: String,
    state: Option<String>,
    nonce: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    prompt: Option<String>,
    /// RFC 8707: the resource the token is for (MCP clients send Floor's `/mcp`).
    resource: Option<String>,
}

async fn authorize(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Query(q): Query<AuthorizeParams>,
) -> Response {
    match authorize_inner(&s, &headers, q).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn authorize_inner(
    s: &IdentityState,
    headers: &HeaderMap,
    q: AuthorizeParams,
) -> Result<Response> {
    // Until the client and redirect URI check out, errors can't go back to the app.
    let Some(client) = clients::find(&s.db, &q.client_id).await? else {
        return Ok(plain_error("unknown client_id"));
    };
    let known = if client.project_id.is_none() {
        crate::oauth::redirect_registered(&client.redirect_uris, &q.redirect_uri)
    } else {
        client.redirect_uris.contains(&q.redirect_uri)
    };
    if !known {
        return Ok(plain_error("redirect_uri isn't registered for this client"));
    }
    // An AI tool registered before redirects were limited may hold one that's refused now.
    if client.project_id.is_none() && !crate::oauth::agent_redirect_ok(&q.redirect_uri) {
        return Ok(plain_error(
            "this AI tool's redirect_uri is no longer allowed; register the tool again",
        ));
    }
    let state = q.state.as_deref();
    // A self-registered AI tool's errors stay on Floor's page: anyone can register one, and
    // its redirect would make Floor an open redirect.
    let registered = client.project_id.is_none();
    let back = |error: &str, description: &str| {
        if registered {
            return plain_error(&format!("{error}: {description}"));
        }
        Redirect::to(&with_query(
            &q.redirect_uri,
            &[
                ("error", Some(error)),
                ("error_description", Some(description)),
                ("state", state),
            ],
        ))
        .into_response()
    };
    if client.kind == "service" {
        return Ok(back(
            "unauthorized_client",
            "service clients can't sign users in",
        ));
    }
    if q.response_type != "code" {
        return Ok(back(
            "unsupported_response_type",
            "only response_type=code is supported",
        ));
    }
    let platform = client.project_id.is_none();
    if platform {
        let ours = crate::oauth::mcp_resource(s);
        if q.resource.as_deref().is_some_and(|r| {
            r.trim_end_matches('/') != ours
                && r.trim_end_matches('/') != s.issuer.trim_end_matches('/')
        }) {
            return Ok(back(
                "invalid_target",
                "this Floor signs in to its own MCP server only",
            ));
        }
    } else if !has_scope(&q.scope, "openid") {
        return Ok(back("invalid_scope", "scope must include openid"));
    }
    if q.state.as_ref().is_some_and(|v| v.len() > 512)
        || q.nonce.as_ref().is_some_and(|v| v.len() > 512)
    {
        return Ok(back(
            "invalid_request",
            "state and nonce are at most 512 characters",
        ));
    }
    let challenge = match (&q.code_challenge, q.code_challenge_method.as_deref()) {
        (Some(c), Some("S256")) if (43..=128).contains(&c.len()) => c.clone(),
        _ => {
            return Ok(back(
                "invalid_request",
                "PKCE with code_challenge_method=S256 is required",
            ));
        }
    };
    let scope = if platform {
        crate::oauth::platform_scope(&q.scope).to_owned()
    } else {
        normalize_scope(&q.scope)
    };

    // Already signed in to Floor in this browser, with access to this project? (An AI tool
    // always gets the console's allow page: someone has to say what it may reach.)
    if !platform
        && q.prompt.as_deref() != Some("login")
        && let Some(cookie) = sso_cookie(headers, is_https(s))
        && let Some(session) = sessions::authenticate(&s.db, &cookie, Kind::Sso).await?
        && access_for(&s.db, session.user_id, &client).await?.is_some()
    {
        let mut conn = s.db.acquire().await?;
        let code = issue_code(
            &mut conn,
            &client,
            session.user_id,
            &q.redirect_uri,
            &scope,
            q.nonce.as_deref(),
            &challenge,
            session.created_at,
        )
        .await?;
        return Ok(Redirect::to(&with_query(
            &q.redirect_uri,
            &[("code", Some(&code)), ("state", state)],
        ))
        .into_response());
    }
    if q.prompt.as_deref() == Some("none") {
        return Ok(back("login_required", "the user isn't signed in"));
    }

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.oidc_requests
            (id, client_id, redirect_uri, scope, state, nonce, code_challenge, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(client.id)
    .bind(&q.redirect_uri)
    .bind(&scope)
    .bind(state)
    .bind(q.nonce.as_deref())
    .bind(&challenge)
    .bind(OffsetDateTime::now_utc() + REQUEST_TTL)
    .execute(&s.db)
    .await?;
    // An AI tool gets the console's allow page: the person signs in to the console as usual,
    // then picks the projects, look only or look and change, and for how long.
    if platform {
        return Ok(Redirect::to(&format!("/ai/allow?request={id}")).into_response());
    }
    Ok(Redirect::to(&format!("/signin?request={id}")).into_response())
}

// --- hosted sign-in page API -----------------------------------------------------------------

pub(crate) struct PendingRequest {
    pub client: ClientRecord,
    pub redirect_uri: String,
    pub scope: String,
    pub state: Option<String>,
    pub nonce: Option<String>,
    pub code_challenge: String,
    pub expires_at: OffsetDateTime,
}

pub(crate) async fn pending(db: &PgPool, id: Uuid) -> Result<PendingRequest> {
    type Row = (
        Uuid,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        OffsetDateTime,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT client_id, redirect_uri, scope, state, nonce, code_challenge, expires_at
         FROM identity.oidc_requests WHERE id = $1 AND expires_at > now()",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let gone =
        || Error::not_found("this sign-in request expired; go back to the app and try again");
    let (client_id, redirect_uri, scope, state, nonce, code_challenge, expires_at) =
        row.ok_or_else(gone)?;
    let client = clients::find_by_id(db, client_id).await?.ok_or_else(gone)?;
    Ok(PendingRequest {
        client,
        redirect_uri,
        scope,
        state,
        nonce,
        code_challenge,
        expires_at,
    })
}

async fn request_info(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
) -> Result<Json<AuthRequestInfo>> {
    let r = pending(&s.db, id).await?;
    let platform = r.client.project_id.is_none();
    Ok(Json(AuthRequestInfo {
        client_name: r.client.name.clone(),
        platform,
        return_to: if platform {
            r.redirect_uri.clone()
        } else {
            String::new()
        },
        scope: if platform {
            r.scope.clone()
        } else {
            String::new()
        },
        project_slug: r.client.project_slug.clone().unwrap_or_default(),
        project_name: r
            .client
            .project_name
            .clone()
            .unwrap_or_else(|| "Floor".to_owned()),
        return_host: host_of(&r.redirect_uri),
        expires_at: r.expires_at,
    }))
}

async fn request_login(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<OidcLogin>,
) -> Response {
    let email = body.email.clone();
    let res = sign_in_request(s, id, headers, body).await.into_response();
    crate::http::signed_in_as(res, &email)
}

async fn sign_in_request(
    s: IdentityState,
    id: Uuid,
    headers: HeaderMap,
    body: OidcLogin,
) -> Result<Response> {
    let r = pending(&s.db, id).await?;
    // A password alone doesn't let an AI tool in: the person says what it may reach on the
    // console's page, signed in there (crate::ai_tools).
    let (Some(_), Some(product)) = (r.client.project_id, r.client.project_name.as_deref()) else {
        return Err(Error::invalid(format!(
            "AI tools are allowed in Floor's console: open /ai/allow?request={id}"
        )));
    };
    let (email, creds) = check_password(&s, &headers, &body.email, body.password).await?;
    if access_for(&s.db, creds.id, &r.client).await?.is_none() {
        return Err(Error::forbidden(format!(
            "your account doesn't have access to {product}; ask your administrator to add you"
        )));
    }

    let user_agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let mut tx = s.db.begin().await?;
    let session = sessions::create(&mut tx, creds.id, Kind::Sso, body.remember, user_agent).await?;
    sqlx::query("UPDATE identity.users SET last_sign_in_at = now() WHERE id = $1")
        .bind(creds.id)
        .execute(&mut *tx)
        .await?;
    let deleted = sqlx::query("DELETE FROM identity.oidc_requests WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(Error::not_found("this sign-in request was already used"));
    }
    let code = issue_code(
        &mut tx,
        &r.client,
        creds.id,
        &r.redirect_uri,
        &r.scope,
        r.nonce.as_deref(),
        &r.code_challenge,
        OffsetDateTime::now_utc(),
    )
    .await?;
    events::record(
        &mut tx,
        creds.id,
        "signed_in",
        &format!("{product} ({})", r.client.client_id),
        &email,
    )
    .await?;
    tx.commit().await?;

    let max_age = (session.expires_at - OffsetDateTime::now_utc()).whole_seconds();
    let redirect = with_query(
        &r.redirect_uri,
        &[("code", Some(&code)), ("state", r.state.as_deref())],
    );
    Ok((
        [(SET_COOKIE, cookie_header(&s, &session.token, max_age))],
        Json(OidcLoginResponse { redirect }),
    )
        .into_response())
}

// --- token -----------------------------------------------------------------------------------

/// OAuth-style error body for the token endpoint (RFC 6749 §5.2).
struct OAuthError {
    status: StatusCode,
    error: &'static str,
    description: String,
}

impl OAuthError {
    fn new(status: StatusCode, error: &'static str, description: impl Into<String>) -> Self {
        Self {
            status,
            error,
            description: description.into(),
        }
    }

    fn grant(description: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_grant", description)
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        (
            self.status,
            [(CACHE_CONTROL, HeaderValue::from_static("no-store"))],
            Json(json!({ "error": self.error, "error_description": self.description })),
        )
            .into_response()
    }
}

impl From<Error> for OAuthError {
    fn from(e: Error) -> Self {
        tracing::error!(error = ?e, "token endpoint failure");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "internal error",
        )
    }
}

impl From<sqlx::Error> for OAuthError {
    fn from(e: sqlx::Error) -> Self {
        Error::from(e).into()
    }
}

impl From<anyhow::Error> for OAuthError {
    fn from(e: anyhow::Error) -> Self {
        Error::from(e).into()
    }
}

#[derive(Debug, Deserialize)]
struct TokenParams {
    grant_type: String,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
}

fn basic_credentials(headers: &HeaderMap) -> Option<(String, String)> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let decoded = STANDARD.decode(value.strip_prefix("Basic ")?).ok()?;
    let (id, secret) = std::str::from_utf8(&decoded).ok()?.split_once(':')?;
    Some((id.to_owned(), secret.to_owned()))
}

/// Identify the client; confidential (service) clients must present their secret.
async fn authenticate_client(
    s: &IdentityState,
    headers: &HeaderMap,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> std::result::Result<ClientRecord, OAuthError> {
    let (id, secret) = match basic_credentials(headers) {
        Some((id, secret)) => (Some(id), Some(secret)),
        None => (client_id, client_secret),
    };
    let unauthorized = || {
        OAuthError::new(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "client authentication failed",
        )
    };
    let id = id.ok_or_else(unauthorized)?;
    let client = clients::find(&s.db, &id).await?.ok_or_else(unauthorized)?;
    if let Some(hash) = &client.secret_hash {
        let presented = secret.ok_or_else(unauthorized)?;
        if !bool::from(tokens::hash(&presented).ct_eq(hash)) {
            return Err(unauthorized());
        }
    }
    Ok(client)
}

async fn token(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Form(p): Form<TokenParams>,
) -> std::result::Result<Response, OAuthError> {
    let client =
        authenticate_client(&s, &headers, p.client_id.clone(), p.client_secret.clone()).await?;
    let body = match p.grant_type.as_str() {
        "authorization_code" => code_grant(&s, &client, p).await?,
        "refresh_token" => refresh_grant(&s, &client, p).await?,
        "client_credentials" => service_grant(&s, &client).await?,
        _ => {
            return Err(OAuthError::new(
                StatusCode::BAD_REQUEST,
                "unsupported_grant_type",
                "grant_type must be authorization_code, refresh_token or client_credentials",
            ));
        }
    };
    Ok((
        [(CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Json(body),
    )
        .into_response())
}

async fn code_grant(
    s: &IdentityState,
    client: &ClientRecord,
    p: TokenParams,
) -> std::result::Result<Value, OAuthError> {
    let code = p
        .code
        .ok_or_else(|| OAuthError::grant("code is required"))?;
    type Row = (
        Uuid,
        Uuid,
        String,
        String,
        Option<String>,
        String,
        OffsetDateTime,
        Option<Vec<String>>,
        Option<i32>,
    );
    let row: Option<Row> = sqlx::query_as(
        "UPDATE identity.oidc_codes SET used_at = now()
         WHERE code_hash = $1 AND used_at IS NULL AND expires_at > now()
         RETURNING client_id, user_id, redirect_uri, scope, nonce, code_challenge, auth_time,
                   projects, token_days",
    )
    .bind(tokens::hash(&code))
    .fetch_optional(&s.db)
    .await?;
    let Some((
        client_id,
        user_id,
        redirect_uri,
        scope,
        nonce,
        challenge,
        auth_time,
        projects,
        token_days,
    )) = row
    else {
        // A code presented twice was probably intercepted: what it issued is revoked too
        // (RFC 6749 §4.1.2).
        let family: Option<Option<Uuid>> = sqlx::query_scalar(
            "UPDATE identity.oidc_codes SET reused_at = coalesce(reused_at, now())
              WHERE code_hash = $1 AND used_at IS NOT NULL
          RETURNING family_id",
        )
        .bind(tokens::hash(&code))
        .fetch_optional(&s.db)
        .await?;
        if let Some(Some(family)) = family {
            sqlx::query(
                "UPDATE identity.refresh_tokens SET revoked_at = now()
                 WHERE family_id = $1 AND revoked_at IS NULL",
            )
            .bind(family)
            .execute(&s.db)
            .await?;
            sqlx::query(
                "UPDATE identity.access_tokens SET revoked_at = now()
                 WHERE id = $1 AND revoked_at IS NULL",
            )
            .bind(family)
            .execute(&s.db)
            .await?;
            tracing::warn!(%family, "an authorization code was used twice; its tokens are revoked");
        }
        return Err(OAuthError::grant(
            "the code is invalid, expired or already used",
        ));
    };
    if client_id != client.id {
        return Err(OAuthError::grant("the code was issued to another client"));
    }
    if p.redirect_uri.as_deref() != Some(redirect_uri.as_str()) {
        return Err(OAuthError::grant(
            "redirect_uri doesn't match the authorization request",
        ));
    }
    let verifier = p.code_verifier.unwrap_or_default();
    if !pkce_matches(&verifier, &challenge) {
        return Err(OAuthError::grant(
            "code_verifier doesn't match the code_challenge",
        ));
    }
    if client.project_id.is_none() {
        let grant = crate::ai_tools::Grant {
            projects,
            days: token_days
                .and_then(|d| u32::try_from(d).ok())
                .unwrap_or(crate::oauth::TOKEN_DAYS),
        };
        return platform_token(s, client, user_id, &scope, &code, grant).await;
    }
    let mut tx = s.db.begin().await?;
    let family = Uuid::now_v7();
    let refresh = new_refresh(&mut tx, client, user_id, &scope, auth_time, family).await?;
    let nonce = nonce.as_deref();
    let body = user_tokens(s, client, user_id, &scope, nonce, auth_time, &refresh).await?;
    sqlx::query("UPDATE identity.oidc_codes SET family_id = $2 WHERE code_hash = $1")
        .bind(tokens::hash(&code))
        .bind(family)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // A second use that came while these were being made found no family to revoke: revoke
    // it now, and hand nothing out.
    let reused: bool = sqlx::query_scalar(
        "SELECT reused_at IS NOT NULL FROM identity.oidc_codes WHERE code_hash = $1",
    )
    .bind(tokens::hash(&code))
    .fetch_one(&s.db)
    .await?;
    if reused {
        sqlx::query(
            "UPDATE identity.refresh_tokens SET revoked_at = now()
              WHERE family_id = $1 AND revoked_at IS NULL",
        )
        .bind(family)
        .execute(&s.db)
        .await?;
        tracing::warn!(%family, "an authorization code was used twice; its tokens are revoked");
        return Err(OAuthError::grant(
            "the code was used twice; its tokens are revoked",
        ));
    }
    Ok(body)
}

/// An AI tool's sign-in ends in an access token for its operator (shown and revocable with
/// their other tokens), not in a JWT and refresh token: it is checked on every call, so
/// revoking it or disabling the operator stops the tool at once.
async fn platform_token(
    s: &IdentityState,
    client: &ClientRecord,
    user_id: Uuid,
    scope: &str,
    code: &str,
    grant: crate::ai_tools::Grant,
) -> std::result::Result<Value, OAuthError> {
    if access_for(&s.db, user_id, client).await?.is_none() {
        return Err(OAuthError::grant(
            "this account can't connect AI tools to Floor any more",
        ));
    }
    // A team that holds AI tools to look only gets a read-only token, whatever was allowed.
    let read_only = scope == crate::oauth::READ_SCOPE
        || crate::ai_tools::team_look_only(&s.db, user_id).await?;
    let scope = if read_only {
        crate::oauth::READ_SCOPE
    } else {
        scope
    };
    let days = grant.days;
    let date = OffsetDateTime::now_utc().date();
    let made = crate::access_tokens::create_for(
        &s.db,
        user_id,
        crate::access_tokens::CreateAccessToken {
            name: format!("{} (signed in {date})", client.name)
                .chars()
                .take(80)
                .collect(),
            scope: if read_only {
                crate::access_tokens::Scope::Read
            } else {
                crate::access_tokens::Scope::Write
            },
            areas: None,
            projects: grant.projects,
            expires_in_days: Some(days),
        },
        Some(client.id),
    )
    .await?;
    // The code remembers what it made, so a second use of it revokes the token; and if the
    // second use already came while this one was being made, the token stops now.
    sqlx::query("UPDATE identity.oidc_codes SET family_id = $2 WHERE code_hash = $1")
        .bind(tokens::hash(code))
        .bind(made.token.id)
        .execute(&s.db)
        .await?;
    let reused = sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = now()
          WHERE id = $1 AND EXISTS (SELECT 1 FROM identity.oidc_codes
                                     WHERE code_hash = $2 AND reused_at IS NOT NULL)",
    )
    .bind(made.token.id)
    .bind(tokens::hash(code))
    .execute(&s.db)
    .await?
    .rows_affected();
    if reused > 0 {
        return Err(OAuthError::grant(
            "the code was used twice; its token is revoked",
        ));
    }
    events::record_pool(
        &s.db,
        user_id,
        "token_created",
        &format!(
            "{} signed in ({}, {})",
            client.name,
            made.token.prefix,
            made.token.scope.as_str()
        ),
        &made.token.email,
    )
    .await;
    crate::ai_tools::tell_owners(s, user_id, &client.name, &made.token).await;
    sqlx::query("UPDATE identity.oidc_clients SET last_used_at = now() WHERE id = $1")
        .bind(client.id)
        .execute(&s.db)
        .await?;
    Ok(json!({
        "access_token": made.secret,
        "token_type": "Bearer",
        "expires_in": i64::from(days) * 86_400,
        "scope": scope,
    }))
}

/// How long a used refresh token still gets an answer.
const REFRESH_GRACE: Duration = Duration::seconds(30);

/// The refresh token a client presented.
#[derive(sqlx::FromRow)]
struct Presented {
    id: Uuid,
    family_id: Uuid,
    client_id: Uuid,
    user_id: Uuid,
    scope: String,
    auth_time: OffsetDateTime,
    expires_at: OffsetDateTime,
    used_at: Option<OffsetDateTime>,
    revoked_at: Option<OffsetDateTime>,
    /// The token that came after it, once it's used.
    next_sealed: Option<Vec<u8>>,
    next_key_id: Option<i16>,
}

fn sealed_as(refresh_token: Uuid) -> String {
    format!("oidc-refresh:{refresh_token}")
}

/// The token that came after `used`, if it may still be handed out: `used` was spent within
/// [`REFRESH_GRACE`], by another tab or by a request whose answer got lost, and nobody has
/// refreshed with the next one yet.
async fn answer_again(
    s: &IdentityState,
    conn: &mut PgConnection,
    used: &Presented,
) -> Result<Option<String>> {
    let fresh = used.revoked_at.is_none()
        && used
            .used_at
            .is_some_and(|at| at + REFRESH_GRACE > OffsetDateTime::now_utc());
    let (true, Some(bytes), Some(key_id)) = (fresh, &used.next_sealed, used.next_key_id) else {
        return Ok(None);
    };
    let sealed = Sealed {
        key_id,
        bytes: bytes.clone(),
    };
    let next = s.secrets.open(Uuid::nil(), &sealed_as(used.id), &sealed)?;
    let next = String::from_utf8(next).map_err(|e| Error::Internal(e.into()))?;
    let unused: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM identity.refresh_tokens
                         WHERE token_hash = $1 AND used_at IS NULL AND revoked_at IS NULL)",
    )
    .bind(tokens::hash(&next))
    .fetch_one(conn)
    .await?;
    Ok(unused.then_some(next))
}

async fn refresh_grant(
    s: &IdentityState,
    client: &ClientRecord,
    p: TokenParams,
) -> std::result::Result<Value, OAuthError> {
    let presented = p
        .refresh_token
        .ok_or_else(|| OAuthError::grant("refresh_token is required"))?;
    let mut tx = s.db.begin().await?;
    // Locked, so of two requests with the same token the second one sees it used.
    let held: Option<Presented> = sqlx::query_as(
        "SELECT id, family_id, client_id, user_id, scope, auth_time, expires_at, used_at,
                revoked_at, next_sealed, next_key_id
         FROM identity.refresh_tokens WHERE token_hash = $1 FOR UPDATE",
    )
    .bind(tokens::hash(&presented))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(held) = held else {
        return Err(OAuthError::grant("unknown refresh token"));
    };
    if held.client_id != client.id {
        return Err(OAuthError::grant(
            "the refresh token was issued to another client",
        ));
    }
    let next = if held.used_at.is_none() && held.revoked_at.is_none() {
        if held.expires_at <= OffsetDateTime::now_utc() {
            return Err(OAuthError::grant("the refresh token expired"));
        }
        let next = new_refresh(
            &mut tx,
            client,
            held.user_id,
            &held.scope,
            held.auth_time,
            held.family_id,
        )
        .await?;
        let sealed = s
            .secrets
            .seal(Uuid::nil(), &sealed_as(held.id), next.as_bytes())?;
        sqlx::query(
            "UPDATE identity.refresh_tokens
                SET used_at = now(), next_sealed = $2, next_key_id = $3
              WHERE id = $1",
        )
        .bind(held.id)
        .bind(sealed.bytes)
        .bind(sealed.key_id)
        .execute(&mut *tx)
        .await?;
        next
    } else if let Some(next) = answer_again(s, &mut tx, &held).await? {
        next
    } else {
        // A spent token came back: someone else may hold the newer one. End the whole family.
        let family = held.family_id;
        sqlx::query(
            "UPDATE identity.refresh_tokens SET revoked_at = now()
             WHERE family_id = $1 AND revoked_at IS NULL",
        )
        .bind(family)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::warn!(%family, "refresh token reuse; family revoked");
        return Err(OAuthError::grant(
            "the refresh token was already used or revoked",
        ));
    };
    let body = user_tokens(
        s,
        client,
        held.user_id,
        &held.scope,
        None,
        held.auth_time,
        &next,
    )
    .await?;
    tx.commit().await?;
    Ok(body)
}

async fn service_grant(
    s: &IdentityState,
    client: &ClientRecord,
) -> std::result::Result<Value, OAuthError> {
    if client.kind != "service" {
        return Err(OAuthError::new(
            StatusCode::BAD_REQUEST,
            "unauthorized_client",
            "only service clients can use client_credentials",
        ));
    }
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let key = keys::active(&s.db, &s.secrets).await?;
    let access = keys::sign(
        &key,
        &json!({
            "iss": s.issuer, "sub": format!("client:{}", client.client_id), "aud": client.client_id,
            "iat": now, "exp": now + ACCESS_TTL, "jti": Uuid::now_v7(),
            "client_id": client.client_id, "project": client.project_slug, "token_use": "service",
        }),
    )?;
    Ok(json!({ "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_TTL }))
}

/// A new refresh token, one of `family`: all that came from the same sign-in.
async fn new_refresh(
    conn: &mut PgConnection,
    client: &ClientRecord,
    user_id: Uuid,
    scope: &str,
    auth_time: OffsetDateTime,
    family: Uuid,
) -> std::result::Result<String, OAuthError> {
    let refresh = tokens::generate(tokens::REFRESH_PREFIX)?;
    sqlx::query(
        "INSERT INTO identity.refresh_tokens
            (id, family_id, token_hash, client_id, user_id, scope, auth_time, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(family)
    .bind(tokens::hash(&refresh))
    .bind(client.id)
    .bind(user_id)
    .bind(scope)
    .bind(auth_time)
    .bind(OffsetDateTime::now_utc() + REFRESH_TTL)
    .execute(conn)
    .await?;
    Ok(refresh)
}

/// Access token and ID token for a user who still has access, with their refresh token.
async fn user_tokens(
    s: &IdentityState,
    client: &ClientRecord,
    user_id: Uuid,
    scope: &str,
    nonce: Option<&str>,
    auth_time: OffsetDateTime,
    refresh: &str,
) -> std::result::Result<Value, OAuthError> {
    let Some(role) = access_for(&s.db, user_id, client).await? else {
        return Err(OAuthError::grant(
            "the user no longer has access to this project",
        ));
    };
    let user = users::get(&s.db, user_id).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let org = user.org.as_ref().map(|o| o.slug.clone());
    let key = keys::active(&s.db, &s.secrets).await?;

    let access = keys::sign(
        &key,
        &json!({
            "iss": s.issuer, "sub": user.id, "aud": client.client_id, "iat": now,
            "exp": now + ACCESS_TTL, "jti": Uuid::now_v7(), "scope": scope,
            "client_id": client.client_id, "project": client.project_slug, "org": org,
            "roles": [role], "email": user.email, "name": user.name, "token_use": "access",
            // An account is only active once a link sent there was opened, or an operator set it up.
            "email_verified": true,
        }),
    )?;
    let mut id_claims = json!({
        "iss": s.issuer, "sub": user.id, "aud": client.client_id, "iat": now,
        "exp": now + ACCESS_TTL, "auth_time": auth_time.unix_timestamp(),
        "project": client.project_slug, "org": org, "roles": [role],
    });
    if let Some(n) = nonce {
        id_claims["nonce"] = json!(n);
    }
    if has_scope(scope, "email") {
        id_claims["email"] = json!(user.email);
        id_claims["email_verified"] = json!(true);
    }
    if has_scope(scope, "profile") {
        id_claims["name"] = json!(user.name);
    }
    let id_token = keys::sign(&key, &id_claims)?;

    Ok(json!({
        "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_TTL,
        "id_token": id_token, "refresh_token": refresh, "scope": scope,
    }))
}

// --- userinfo, revoke, logout ----------------------------------------------------------------

async fn userinfo(State(s): State<IdentityState>, headers: HeaderMap) -> Response {
    let bearer = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let unauthorized = || {
        (
            StatusCode::UNAUTHORIZED,
            [("www-authenticate", "Bearer error=\"invalid_token\"")],
        )
            .into_response()
    };
    let Some(token) = bearer else {
        return unauthorized();
    };
    let Ok(claims) = keys::verify(&s.db, token, &s.issuer).await else {
        return unauthorized();
    };
    let user_id = match (claims["token_use"].as_str(), claims["sub"].as_str()) {
        (Some("access"), Some(sub)) => match sub.parse::<Uuid>() {
            Ok(id) => id,
            Err(_) => return unauthorized(),
        },
        _ => return unauthorized(),
    };
    match users::get(&s.db, user_id).await {
        Ok(user) if user.status == floor::api::UserStatus::Active => Json(json!({
            "sub": user.id, "email": user.email, "email_verified": true, "name": user.name,
            "org": user.org.map(|o| o.slug), "project": claims["project"],
            "roles": user.roles.iter()
                .filter(|r| Some(r.project.as_str()) == claims["project"].as_str())
                .map(|r| r.role.clone()).collect::<Vec<_>>(),
        }))
        .into_response(),
        _ => unauthorized(),
    }
}

#[derive(Debug, Deserialize)]
struct RevokeParams {
    token: String,
    client_id: Option<String>,
    client_secret: Option<String>,
}

/// RFC 7009: revoke a refresh token (and its family). Always 200 for a known client.
async fn revoke(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Form(p): Form<RevokeParams>,
) -> std::result::Result<StatusCode, OAuthError> {
    let client = authenticate_client(&s, &headers, p.client_id, p.client_secret).await?;
    // An AI tool signing out: its access token stops (only one it was given).
    if p.token.starts_with(crate::access_tokens::PREFIX) {
        sqlx::query(
            "UPDATE identity.access_tokens SET revoked_at = now()
             WHERE token_hash = $1 AND client_id = $2 AND revoked_at IS NULL",
        )
        .bind(tokens::hash(&p.token))
        .bind(client.id)
        .execute(&s.db)
        .await?;
        return Ok(StatusCode::OK);
    }
    sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now()
         WHERE revoked_at IS NULL AND client_id = $2
           AND family_id = (SELECT family_id FROM identity.refresh_tokens WHERE token_hash = $1)",
    )
    .bind(tokens::hash(&p.token))
    .bind(client.id)
    .execute(&s.db)
    .await?;
    Ok(StatusCode::OK)
}

#[derive(Debug, Deserialize)]
struct LogoutParams {
    client_id: Option<String>,
    post_logout_redirect_uri: Option<String>,
    state: Option<String>,
}

/// End Floor's SSO session in this browser, then go back to the app if it asked.
async fn logout(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Query(q): Query<LogoutParams>,
) -> Result<Response> {
    if let Some(cookie) = sso_cookie(&headers, is_https(&s)) {
        sqlx::query("DELETE FROM identity.sessions WHERE token_hash = $1 AND kind = 'sso'")
            .bind(tokens::hash(&cookie))
            .execute(&s.db)
            .await?;
    }
    let clear = [(SET_COOKIE, cookie_header(&s, "", 0))];
    if let (Some(client_id), Some(uri)) = (&q.client_id, &q.post_logout_redirect_uri)
        && let Some(client) = clients::find(&s.db, client_id).await?
        && client.post_logout_redirect_uris.contains(uri)
    {
        let to = with_query(uri, &[("state", q.state.as_deref())]);
        return Ok((clear, Redirect::to(&to)).into_response());
    }
    Ok((clear, "You're signed out.").into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_building_and_encoding() {
        assert_eq!(
            with_query(
                "https://a.pk/cb",
                &[("code", Some("x y&z")), ("state", None)]
            ),
            "https://a.pk/cb?code=x%20y%26z"
        );
        assert_eq!(
            with_query("https://a.pk/cb?v=1", &[("code", Some("c"))]),
            "https://a.pk/cb?v=1&code=c"
        );
    }

    #[test]
    fn pkce_s256() {
        // RFC 7636 appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert!(pkce_matches(
            verifier,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        ));
        assert!(!pkce_matches(
            verifier,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cX"
        ));
        assert!(!pkce_matches("short", "anything"));
    }

    #[test]
    fn scopes_and_cookies() {
        assert_eq!(
            normalize_scope("email openid admin offline_access"),
            "openid email offline_access"
        );
        let mut h = HeaderMap::new();
        h.insert(
            COOKIE,
            HeaderValue::from_static("a=1; floor_sso=fss_abc; b=2"),
        );
        assert_eq!(sso_cookie(&h, false).as_deref(), Some("fss_abc"));
        // Over https only the cookie that no other hostname can set counts.
        assert_eq!(sso_cookie(&h, true), None);
        h.append(COOKIE, HeaderValue::from_static("__Host-floor_sso=fss_own"));
        assert_eq!(sso_cookie(&h, true).as_deref(), Some("fss_own"));
        assert_eq!(
            host_of("https://sl.example.com/auth/callback?x=1"),
            "sl.example.com"
        );
    }
}
