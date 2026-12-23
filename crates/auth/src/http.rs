//! The auth API a project's apps call: `/auth/v1/{project}/…`, each call with the project's
//! publishable key (`apikey` header, or `?apikey=` where a header can't be set).
//!
//! It answers any origin: there are no cookies, and the key only names the project.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use floor::api::{
    AcceptInvite, AuthSession, AuthUser, Logout, LogoutScope, PublicAuthOrgSettings,
    PublicAuthSettings, Recover, ResetPassword, SendCode, SignUp, SignedUp, TokenRequest, UpdateMe,
    VerifyCode,
};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

use crate::sessions::{self, Client};
use crate::{AuthState, Project, flows, users};

pub fn router(s: AuthState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("apikey"),
        ])
        .max_age(std::time::Duration::from_secs(3600));
    Router::new()
        .route("/auth/v1/{project}/settings", get(settings))
        .route("/auth/v1/{project}/signup", post(sign_up))
        .route("/auth/v1/{project}/token", post(token))
        .route("/auth/v1/{project}/code", post(code))
        .route("/auth/v1/{project}/verify", post(verify))
        .route("/auth/v1/{project}/recover", post(recover))
        .route("/auth/v1/{project}/reset", post(reset))
        .route("/auth/v1/{project}/invite/accept", post(accept_invite))
        .route("/auth/v1/{project}/user", get(me).patch(update_me))
        .route("/auth/v1/{project}/logout", post(logout))
        .route("/auth/v1/{project}/.well-known/jwks.json", get(jwks))
        .merge(crate::org_http::routes())
        .layer(cors)
        .with_state(s)
}

#[derive(Deserialize)]
pub(crate) struct KeyQuery {
    apikey: Option<String>,
}

/// The project, if the call carries its publishable key; and who's calling from where.
pub(crate) async fn open(
    s: &AuthState,
    slug: &str,
    headers: &HeaderMap,
    q: &KeyQuery,
) -> Result<(Project, Client)> {
    let project = crate::project(&s.db, slug).await?;
    let given = headers
        .get("apikey")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| q.apikey.clone());
    // Never made here: a project that has a key is one that's set up for sign-in, and gets a
    // certificate for its address. Strangers don't decide that.
    let key = crate::admin::made_key(&s.db, &project).await?;
    if given.is_none() || given != key {
        let wrong = match given {
            None => "send the project's publishable key in the apikey header",
            Some(_) => "this isn't the project's publishable key",
        };
        return Err(Error::WrongKey(format!(
            "{wrong}: it's on Auth › Keys and URLs in Floor's console"
        )));
    }
    // As the gateway saw it: the start of `X-Forwarded-For` is whatever the client wrote.
    let ip = floor_identity::http::client_address(headers);
    let client = Client {
        ip: ip.clone(),
        user_agent: headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    if let Some(ip) = &ip {
        s.limits.take(
            &format!("ip:{}:{ip}", project.id),
            crate::limits::PER_ADDRESS_MINUTE,
            std::time::Duration::from_secs(60),
            "sign-in attempts",
        )?;
    }
    Ok((project, client))
}

pub(crate) fn bearer(headers: &HeaderMap) -> Result<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .ok_or(Error::Unauthorized)
}

async fn settings(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<PublicAuthSettings>> {
    let (project, _) = open(&s, &slug, &headers, &q).await?;
    let settings = crate::settings::get(&s.db, project.id).await?;
    let orgs = settings.orgs.on.then_some(PublicAuthOrgSettings {
        noun: settings.orgs.noun,
        allow_create: settings.orgs.allow_create,
        required: settings.orgs.required,
    });
    Ok(Json(PublicAuthSettings {
        methods: settings.methods,
        signup: settings.signup,
        orgs,
    }))
}

async fn sign_up(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<SignUp>,
) -> Result<(StatusCode, Json<SignedUp>)> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    Ok((
        StatusCode::CREATED,
        Json(flows::sign_up(&s, &project, r, &client).await?),
    ))
}

async fn token(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<TokenRequest>,
) -> Result<Json<AuthSession>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    Ok(Json(match r {
        TokenRequest::Password {
            email,
            username,
            password,
        } => {
            flows::password_sign_in(
                &s,
                &project,
                email.as_deref(),
                username.as_deref(),
                &password,
                &client,
            )
            .await?
        }
        TokenRequest::RefreshToken { refresh_token } => {
            sessions::refresh(&s, &project, &refresh_token).await?
        }
    }))
}

/// Who's calling, for the calls that also work signed out.
async fn signed_in(
    s: &AuthState,
    project: &Project,
    headers: &HeaderMap,
) -> Result<Option<(users::Row, Uuid)>> {
    let Ok(token) = bearer(headers) else {
        return Ok(None);
    };
    match sessions::caller(s, project, token).await {
        Ok(me) => Ok(Some(me)),
        Err(Error::Unauthorized) => Ok(None),
        Err(e) => Err(e),
    }
}

async fn code(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<SendCode>,
) -> Result<Json<Value>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    let me = signed_in(&s, &project, &headers).await?;
    flows::send_code(&s, &project, me.as_ref(), r, &client).await?;
    // The same answer whether or not there's an account.
    Ok(Json(json!({ "sent": true })))
}

async fn verify(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<VerifyCode>,
) -> Result<Json<AuthSession>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    let me = signed_in(&s, &project, &headers).await?;
    Ok(Json(
        flows::verify(&s, &project, me.as_ref(), r, &client).await?,
    ))
}

async fn recover(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<Recover>,
) -> Result<Json<Value>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    flows::recover(&s, &project, r, &client).await?;
    Ok(Json(json!({ "sent": true })))
}

async fn reset(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<ResetPassword>,
) -> Result<Json<AuthSession>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    Ok(Json(flows::reset(&s, &project, r, &client).await?))
}

async fn accept_invite(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<AcceptInvite>,
) -> Result<Json<AuthSession>> {
    let (project, client) = open(&s, &slug, &headers, &q).await?;
    Ok(Json(flows::accept_invite(&s, &project, r, &client).await?))
}

async fn me(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<AuthUser>> {
    let (project, _) = open(&s, &slug, &headers, &q).await?;
    let (user, _) = sessions::caller(&s, &project, bearer(&headers)?).await?;
    Ok(Json(user.user()))
}

async fn update_me(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    Json(r): Json<UpdateMe>,
) -> Result<Json<AuthUser>> {
    let (project, _) = open(&s, &slug, &headers, &q).await?;
    let (user, session) = sessions::caller(&s, &project, bearer(&headers)?).await?;
    Ok(Json(
        flows::update_me(&s, &project, &user, session, r)
            .await?
            .user(),
    ))
}

async fn logout(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
    body: Option<Json<Logout>>,
) -> Result<StatusCode> {
    let (project, _) = open(&s, &slug, &headers, &q).await?;
    let (user, session) = sessions::caller(&s, &project, bearer(&headers)?).await?;
    match body.map(|b| b.0.scope).unwrap_or_default() {
        LogoutScope::This => sessions::revoke(&s, session).await?,
        LogoutScope::All => {
            crate::users::end_sessions(&s.db, user.id, None).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn jwks(State(s): State<AuthState>) -> Result<Json<Value>> {
    Ok(Json(floor_identity::keys::jwks(&s.db).await?))
}
