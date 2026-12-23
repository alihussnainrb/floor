//! Identity routes, mounted by floord under `/v1`.

use axum::extract::{Path, State};
use axum::http::header::USER_AGENT;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{
    ClientSecret, CreateClient, CreateInvite, CreateOrg, CreateUser, CreatedClient, Invited, Link,
    LinkInfo, LoginRequest, LoginResponse, Me, OidcClient, Org, RoleInUse, SessionInfo,
    SetPassword, SetRoleDefs, SetRoles, UpdateOrg, UpdateUser, UseLink, User, UserEvent,
    UserStatus,
};
use floor_core::{AuditNote, Error, Result};
use uuid::Uuid;

use crate::auth::Principal;
use crate::{
    IdentityState, clients, events, links, orgs, password, roles, sessions, users, validate,
};

/// Accounts, passwords, sign-in links, invites, early access, roles (who has them and what they
/// grant), organisations, clients and tokens change only from a signed-in session: an access
/// token (a script's, an AI tool's) could otherwise turn itself into a permanent account.
async fn sessions_only(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let from_token = crate::auth::bearer(&req).is_some_and(|t| {
        t.starts_with(crate::access_tokens::PREFIX)
            || t.starts_with(crate::superusers::TOKEN_PREFIX)
    });
    let path = req.uri().path();
    let path = path.strip_prefix("/v1").unwrap_or(path);
    let path = path.strip_prefix("/admin").unwrap_or(path);
    let guarded = path.starts_with("/users")
        || path.starts_with("/invites")
        || path.starts_with("/access-tokens")
        || path.contains("/clients")
        // What roles grant, and the organisations accounts belong to.
        || path.ends_with("/roles")
        || path.starts_with("/orgs")
        // Who gets an account, and whether anyone can.
        || path.starts_with("/early-access")
        // Who's in a customer's team, and who owns it.
        || path.starts_with("/team")
        // A passkey would be a way in that outlives the token.
        || path.starts_with("/auth/passkeys");
    if from_token
        && guarded
        && !matches!(
            *req.method(),
            axum::http::Method::GET | axum::http::Method::HEAD
        )
    {
        return Error::forbidden(
            "access tokens (what `floor login` saves is one) can't change accounts, roles, \
             sign-in clients or tokens; use the console",
        )
        .into_response();
    }
    next.run(req).await
}

/// Accounts, teams, early access, feature requests, sign-in limits and the super users
/// themselves: super users only (`/v1/admin`).
pub fn admin_router(state: IdentityState) -> Router {
    Router::new()
        .route("/orgs", get(list_orgs).post(create_org))
        .route(
            "/orgs/{slug}",
            get(get_org).patch(update_org).delete(delete_org),
        )
        .route("/users", get(list_users).post(create_user))
        .route(
            "/users/{id}",
            get(get_user).patch(update_user).delete(delete_user),
        )
        .route("/users/{id}/password", put(set_password))
        .route("/users/{id}/roles", put(set_roles))
        .route("/users/{id}/link", post(issue_link))
        .route(
            "/users/{id}/sessions",
            get(list_sessions).delete(revoke_sessions),
        )
        .route("/users/{id}/events", get(list_events))
        .route("/invites", post(invite))
        .merge(crate::superusers::admin_routes())
        .merge(crate::early_access::admin_routes(state.hosted))
        .layer(axum::middleware::from_fn(sessions_only))
        .with_state(state.clone())
        .merge(crate::feature_requests::admin_router(state.clone()))
        .merge(crate::limiter::admin_router(state))
}

/// The caller's own account and tokens, their team, and projects' roles and clients: customers
/// and super users.
pub fn operator_router(state: IdentityState) -> Router {
    Router::new()
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .route(
            "/access-tokens",
            get(list_access_tokens).post(create_access_token),
        )
        .route(
            "/access-tokens/{id}",
            axum::routing::delete(revoke_access_token),
        )
        .route("/projects/{slug}/roles", get(list_roles).put(set_role_defs))
        .route(
            "/projects/{slug}/clients",
            get(list_clients).post(create_client),
        )
        .route(
            "/projects/{slug}/clients/{client_id}",
            axum::routing::delete(delete_client),
        )
        .route(
            "/projects/{slug}/clients/{client_id}/secret",
            post(rotate_client_secret),
        )
        .merge(crate::signin::operator_routes())
        .layer(axum::middleware::from_fn(sessions_only))
        .with_state(state.clone())
        .merge(crate::team::router(state.clone()).layer(axum::middleware::from_fn(sessions_only)))
        .merge(crate::cli_login::router(state.clone()))
        .merge(crate::ai_tools::router(state))
}

// --- personal access tokens -----------------------------------------------------------------

/// Every operator's tokens (to revoke a leaked one), or only the caller's with `?mine=true`.
async fn list_access_tokens(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<crate::access_tokens::AccessToken>>> {
    let mine = match (&p, q.get("mine").map(String::as_str)) {
        // A customer sees only their own.
        (Principal::Member { user_id, .. }, _) => Some(*user_id),
        (Principal::Operator { user_id, .. }, Some("true")) => Some(*user_id),
        _ => None,
    };
    Ok(Json(crate::access_tokens::list(&s.db, mine).await?))
}

/// A new token for the signed-in operator. Only from a console session: a token can't make
/// more tokens, and the admin token belongs to no one.
async fn create_access_token(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Json(body): Json<crate::access_tokens::CreateAccessToken>,
) -> Result<(StatusCode, Json<crate::access_tokens::NewAccessToken>)> {
    let from_token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with(&format!("Bearer {}", crate::access_tokens::PREFIX)));
    if let Principal::Operator { .. } = p {
        return Err(Error::forbidden(
            "super users make tokens in the admin panel (Your account), not here",
        ));
    }
    let Principal::Member { user_id, .. } = p else {
        return Err(Error::forbidden(
            "sign in with your own account to make an access token; the admin token belongs to no one",
        ));
    };
    if from_token {
        return Err(Error::forbidden(
            "an access token can't make access tokens; use the console or `floor login`",
        ));
    }
    let made = crate::access_tokens::create(&s.db, user_id, body).await?;
    crate::events::record_pool(
        &s.db,
        user_id,
        "token_created",
        &format!(
            "{} ({}, {})",
            made.token.name,
            made.token.prefix,
            made.token.scope.as_str()
        ),
        &made.token.email,
    )
    .await;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Super admins revoke anyone's (a leaked one); customers only their own.
async fn revoke_access_token(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<crate::access_tokens::AccessToken>> {
    if let Principal::Member { user_id, .. } = p
        && crate::access_tokens::get(&s.db, id)
            .await
            .is_ok_and(|t| t.user_id != user_id)
    {
        return Err(Error::not_found(format!("access token {id}")));
    }
    Ok(Json(crate::access_tokens::revoke(&s.db, id).await?))
}

/// Routes anyone can call: sign-in, one-time links and the hosted product sign-in page.
pub fn public_router(state: IdentityState) -> Router {
    Router::new()
        .route("/auth/login", post(login))
        // The token travels in the body, never the path: paths end up in access logs.
        .route("/auth/links/info", post(link_info))
        .route("/auth/links/redeem", post(redeem_link))
        .with_state(state.clone())
        .merge(crate::signin::public_router(state.clone()))
        .merge(crate::superusers::public_router(state.clone()))
        .merge(crate::superusers::session_router(state.clone()))
        .merge(crate::early_access::public_router(state.clone()))
        .merge(crate::feature_requests::public_router(state.clone()))
        .merge(crate::cli_login::public_router(state.clone()))
        .merge(crate::oidc::signin_router(state))
}

async fn list_clients(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<OidcClient>>> {
    Ok(Json(clients::list(&s.db, &slug).await?))
}

async fn create_client(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Json(body): Json<CreateClient>,
) -> Result<(StatusCode, Json<CreatedClient>)> {
    Ok((
        StatusCode::CREATED,
        Json(clients::create(&s.db, &slug, body).await?),
    ))
}

async fn delete_client(
    State(s): State<IdentityState>,
    Path((slug, client_id)): Path<(String, String)>,
) -> Result<StatusCode> {
    clients::delete(&s.db, &slug, &client_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_client_secret(
    State(s): State<IdentityState>,
    Path((slug, client_id)): Path<(String, String)>,
) -> Result<Json<ClientSecret>> {
    Ok(Json(ClientSecret {
        secret: clients::rotate_secret(&s.db, &slug, &client_id).await?,
    }))
}

/// The client's address as Floor's gateway saw it (it sets `X-Real-IP` itself), for
/// throttling; none when floord is reached directly.
pub fn client_address(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit(',').next())
        })
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Count an attempt from this client address (sign-ins, one-time links).
pub(crate) async fn throttle_address(s: &IdentityState, headers: &HeaderMap) -> Result<()> {
    match client_address(headers) {
        Some(ip) => {
            s.limiter
                .begin(&format!("ip:{ip}"), crate::limiter::MAX_PER_ADDRESS)
                .await
        }
        None => Ok(()),
    }
}

/// Check an email and password, with throttling, and return the active account behind them.
/// Wrong, unknown and not-yet-activated accounts all look the same: 401.
pub(crate) async fn check_password(
    s: &IdentityState,
    headers: &HeaderMap,
    raw_email: &str,
    password_plain: String,
) -> Result<(String, users::Credentials)> {
    let email = validate::normalize_email(raw_email);
    throttle_address(s, headers).await?;
    // Counted before checking, forgiven on success.
    s.limiter
        .begin(&email, crate::limiter::MAX_FAILURES)
        .await?;

    let creds = users::credentials(&s.db, &email).await?;
    let hash = creds.as_ref().and_then(|c| c.password_hash.clone());
    let ok = password::verify_blocking(password_plain, hash).await?;
    let creds = match creds {
        Some(c) if ok => c,
        _ => return Err(Error::Unauthorized),
    };
    match creds.status {
        UserStatus::Active => {}
        UserStatus::Disabled => return Err(Error::forbidden("this account is disabled")),
        UserStatus::Invited => return Err(Error::Unauthorized),
    }
    s.limiter.clear(&email).await;
    // A good sign-in doesn't count against the address (an office behind one IP).
    if let Some(ip) = client_address(headers) {
        s.limiter.release(&format!("ip:{ip}")).await;
    }
    Ok((email, creds))
}

/// The response, with the email that signed in (or tried to) as the audit log's actor: no
/// token exists yet for the auth layer to name.
pub(crate) fn signed_in_as(mut res: Response, email: &str) -> Response {
    let email: String = email.trim().to_lowercase().chars().take(100).collect();
    res.extensions_mut().insert(AuditNote {
        actor: Some(email),
        ..AuditNote::default()
    });
    res
}

async fn login(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Response {
    let email = body.email.clone();
    signed_in_as(
        console_login(s, headers, body).await.into_response(),
        &email,
    )
}

async fn console_login(
    s: IdentityState,
    headers: HeaderMap,
    body: LoginRequest,
) -> Result<Json<LoginResponse>> {
    let (email, creds) = check_password(&s, &headers, &body.email, body.password).await?;
    if !creds.console() {
        return Err(Error::forbidden("this account can't use the Floor console"));
    }

    Ok(Json(
        open_session(
            &s,
            &headers,
            creds.id,
            &email,
            "Floor console",
            body.remember,
        )
        .await?,
    ))
}

/// A console session for an operator who just proved who they are (a password, a passkey, an
/// emailed link, GitHub; `how` says which, in their activity log).
pub(crate) async fn open_session(
    s: &IdentityState,
    headers: &HeaderMap,
    user_id: Uuid,
    email: &str,
    how: &str,
    remember: bool,
) -> Result<LoginResponse> {
    let user_agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let mut tx = s.db.begin().await?;
    let session = sessions::create(
        &mut tx,
        user_id,
        sessions::Kind::Console,
        remember,
        user_agent,
    )
    .await?;
    sqlx::query("UPDATE identity.users SET last_sign_in_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    events::record(&mut tx, user_id, "signed_in", how, email).await?;
    tx.commit().await?;

    Ok(LoginResponse {
        token: session.token,
        expires_at: session.expires_at,
        user: users::get(&s.db, user_id).await?,
    })
}

async fn me(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Me>> {
    Ok(Json(match p {
        Principal::AdminToken => Me::AdminToken,
        Principal::Operator { user_id, .. } => Me::User {
            user: crate::superusers::as_user(&s.db, user_id).await?,
        },
        Principal::Member { user_id, .. } => {
            let mut user = users::get(&s.db, user_id).await?;
            // An operator's account of before is a customer now; super users sign in apart.
            user.operator = false;
            Me::User { user }
        }
        // Operator routes never see service tokens.
        Principal::Service { .. } | Principal::User { .. } | Principal::Deploy { .. } => {
            return Err(floor_core::Error::Unauthorized);
        }
    }))
}

async fn logout(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<StatusCode> {
    if let Principal::Operator {
        session_id,
        via_token: false,
        ..
    }
    | Principal::Member {
        session_id,
        via_token: false,
        ..
    } = p
    {
        sessions::revoke(&s.db, session_id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
struct LinkToken {
    token: String,
}

async fn link_info(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<LinkToken>,
) -> Result<Json<LinkInfo>> {
    throttle_address(&s, &headers).await?;
    Ok(Json(links::info(&s.db, &body.token).await?))
}

#[derive(serde::Deserialize)]
struct RedeemLink {
    token: String,
    #[serde(flatten)]
    body: UseLink,
}

async fn redeem_link(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(r): Json<RedeemLink>,
) -> Result<Json<User>> {
    throttle_address(&s, &headers).await?;
    Ok(Json(links::redeem(&s.db, &r.token, r.body).await?))
}

async fn list_orgs(State(s): State<IdentityState>) -> Result<Json<Vec<Org>>> {
    Ok(Json(orgs::list(&s.db).await?))
}

async fn create_org(
    State(s): State<IdentityState>,
    Json(body): Json<CreateOrg>,
) -> Result<(StatusCode, Json<Org>)> {
    Ok((StatusCode::CREATED, Json(orgs::create(&s.db, body).await?)))
}

async fn get_org(State(s): State<IdentityState>, Path(slug): Path<String>) -> Result<Json<Org>> {
    Ok(Json(orgs::get(&s.db, &slug).await?))
}

async fn update_org(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateOrg>,
) -> Result<Json<Org>> {
    Ok(Json(orgs::update(&s.db, &slug, body).await?))
}

async fn delete_org(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<StatusCode> {
    orgs::delete(&s.db, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_users(State(s): State<IdentityState>) -> Result<Json<Vec<User>>> {
    Ok(Json(users::list(&s.db).await?))
}

async fn create_user(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<CreateUser>,
) -> Result<(StatusCode, Json<User>)> {
    let user = users::create(&s.db, body, &p.actor()).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn get_user(State(s): State<IdentityState>, Path(id): Path<Uuid>) -> Result<Json<User>> {
    Ok(Json(users::get(&s.db, id).await?))
}

async fn update_user(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateUser>,
) -> Result<Json<User>> {
    guard_self(&p, id, &body)?;
    Ok(Json(users::update(&s.db, id, body, &p.actor()).await?))
}

/// Operators can't lock themselves out of the console by mistake.
fn guard_self(p: &Principal, id: Uuid, body: &UpdateUser) -> Result<()> {
    if let Principal::Operator { user_id, .. } = p
        && *user_id == id
        && (body.status == Some(UserStatus::Disabled) || body.operator == Some(false))
    {
        return Err(Error::invalid(
            "you can't disable your own account or remove your own operator access",
        ));
    }
    Ok(())
}

async fn delete_user(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    if let Principal::Operator { user_id, .. } = p
        && user_id == id
    {
        return Err(Error::invalid("you can't delete your own account"));
    }
    users::delete(&s.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_password(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<SetPassword>,
) -> Result<StatusCode> {
    users::set_password(&s.db, id, &body.password, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_roles(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<SetRoles>,
) -> Result<Json<User>> {
    Ok(Json(
        users::set_roles(&s.db, id, body.roles, &p.actor()).await?,
    ))
}

async fn issue_link(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<Link>> {
    Ok(Json(links::issue_for_user(&s.db, id, &p.actor()).await?))
}

async fn list_sessions(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<SessionInfo>>> {
    Ok(Json(sessions::list(&s.db, id).await?))
}

async fn revoke_sessions(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let mut tx = s.db.begin().await?;
    let n = sessions::revoke_all(&mut tx, id).await?;
    events::record(
        &mut tx,
        id,
        "signed_out_everywhere",
        &format!("{n} sessions"),
        &p.actor(),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_events(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<UserEvent>>> {
    Ok(Json(events::list(&s.db, id, 50).await?))
}

async fn invite(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<CreateInvite>,
) -> Result<(StatusCode, Json<Invited>)> {
    Ok((
        StatusCode::CREATED,
        Json(links::invite(&s.db, body, &p.actor()).await?),
    ))
}

async fn list_roles(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<RoleInUse>>> {
    Ok(Json(roles::list(&s.db, &slug).await?))
}

async fn set_role_defs(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<SetRoleDefs>,
) -> Result<Json<Vec<RoleInUse>>> {
    Ok(Json(
        roles::replace(&s.db, &slug, body.roles, &body.replace, &p.actor()).await?,
    ))
}
