//! Super users: the people who run Floor, with accounts of their own (`identity.superusers`),
//! apart from customers' (`identity.users`). They sign in to the admin panel with a password
//! and a second factor (an authenticator app's code), or with a passkey, which counts as both.
//!
//! - Sessions are `fsu_…` bearer tokens: 12 hours at most, 30 minutes idle. A session made by a
//!   password alone can only finish signing in, for 10 minutes.
//! - Access tokens are `fsa_…`, for the CLI and scripts: they always expire, 90 days at most.
//! - Invite and reset links are `fsk_…`, 24 hours, used once.
//!
//! Creating or disabling super users needs a second factor checked in the last 15 minutes.

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::http::header::USER_AGENT;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::access_tokens::{Area, Scope};
use crate::auth::{Principal, bearer};
use crate::http::{client_address, signed_in_as, throttle_address};
use crate::{IdentityState, password, tokens, validate, webauthn};

pub const SESSION_PREFIX: &str = "fsu_";
pub const TOKEN_PREFIX: &str = "fsa_";
pub const LINK_PREFIX: &str = "fsk_";

const SESSION: Duration = Duration::hours(12);
const PENDING: Duration = Duration::minutes(10);
const IDLE_MINUTES: i32 = 30;
const FRESH: Duration = Duration::minutes(15);
const LINK: Duration = Duration::hours(24);
const MAX_TOKEN_DAYS: u32 = 90;
/// Sign-in tries per email, and code tries per super user, in the limiter's 15 minutes.
const MAX_TRIES: u32 = 5;
const TOTP_STEP: i64 = 30;
const TOTP_ISSUER: &str = "Floor admin";

/// Sign-in, invite links and passkeys: no session yet.
pub fn public_router(state: IdentityState) -> Router {
    Router::new()
        .route("/admin/sign-in", post(sign_in))
        .route("/admin/sign-in/passkey", post(passkey_sign_in))
        .route("/admin/links/info", post(link_info))
        .route("/admin/links/redeem", post(redeem_link))
        .with_state(state)
}

/// Finishing a sign-in: any live session, its second factor checked or not.
pub fn session_router(state: IdentityState) -> Router {
    Router::new()
        .route("/admin/me", get(me))
        .route("/admin/sign-out", post(sign_out))
        .route("/admin/mfa/totp", post(check_totp))
        .route("/admin/mfa/totp/setup", post(setup_totp))
        .route("/admin/mfa/totp/confirm", post(confirm_totp))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_session,
        ))
        .with_state(state)
}

/// Managing super users and their tokens, behind `require_operator` with the other admin routes.
pub fn admin_routes() -> Router<IdentityState> {
    Router::new()
        .route("/admin/superusers", get(list).post(create))
        .route("/admin/superusers/{id}", patch(update))
        .route("/admin/superusers/{id}/reset", post(reset_link))
        .route("/admin/tokens", get(list_tokens).post(create_token))
        .route("/admin/tokens/{id}", axum::routing::delete(revoke_token))
}

// --- sessions and tokens -----------------------------------------------------------------------

/// A live admin panel session.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: Uuid,
    pub superuser_id: Uuid,
    pub email: String,
    /// When the second factor was last checked; none while signing in.
    pub mfa_at: Option<OffsetDateTime>,
}

/// The session behind `token`, if it's live and its super user is active. Notes that it was used
/// (at most once a minute).
pub async fn session(db: &PgPool, token: &str) -> Result<Option<Session>> {
    let row: Option<(Uuid, Uuid, String, Option<OffsetDateTime>, bool)> = sqlx::query_as(
        "SELECT s.id, u.id, u.email, s.mfa_at, s.last_seen_at < now() - interval '1 minute'
           FROM identity.superuser_sessions s JOIN identity.superusers u ON u.id = s.superuser_id
          WHERE s.token_hash = $1 AND s.expires_at > now() AND u.status = 'active'
            AND s.last_seen_at > now() - make_interval(mins => $2)",
    )
    .bind(tokens::hash(token))
    .bind(IDLE_MINUTES)
    .fetch_optional(db)
    .await?;
    if let Some((id, .., true)) = &row {
        sqlx::query("UPDATE identity.superuser_sessions SET last_seen_at = now() WHERE id = $1")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(row.map(|(id, superuser_id, email, mfa_at, _)| Session {
        id,
        superuser_id,
        email,
        mfa_at,
    }))
}

/// A live access token of an active super user.
#[derive(Debug, Clone)]
pub struct Token {
    pub id: Uuid,
    pub superuser_id: Uuid,
    pub email: String,
    pub scope: Scope,
    pub areas: Option<BTreeMap<Area, Scope>>,
}

pub async fn token(db: &PgPool, token: &str) -> Result<Option<Token>> {
    type Row = (
        Uuid,
        Uuid,
        String,
        String,
        Option<sqlx::types::Json<BTreeMap<Area, Scope>>>,
        bool,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT t.id, u.id, u.email, t.scope, t.areas,
                t.last_used_at IS NULL OR t.last_used_at < now() - interval '1 minute'
           FROM identity.superuser_tokens t JOIN identity.superusers u ON u.id = t.superuser_id
          WHERE t.token_hash = $1 AND t.revoked_at IS NULL AND t.expires_at > now()
            AND u.status = 'active'",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?;
    let Some((id, superuser_id, email, scope, areas, stale)) = row else {
        return Ok(None);
    };
    if stale {
        sqlx::query("UPDATE identity.superuser_tokens SET last_used_at = now() WHERE id = $1")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(Some(Token {
        id,
        superuser_id,
        email,
        scope: if scope == "write" {
            Scope::Write
        } else {
            Scope::Read
        },
        areas: areas.map(|a| a.0),
    }))
}

async fn open_session(
    s: &IdentityState,
    headers: &HeaderMap,
    superuser_id: Uuid,
    mfa: bool,
) -> Result<SignedIn> {
    let token = tokens::generate(SESSION_PREFIX)?;
    let now = OffsetDateTime::now_utc();
    let expires_at = now + if mfa { SESSION } else { PENDING };
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|ua| ua.chars().take(200).collect::<String>());
    let ip = client_address(headers).map(|ip| ip.to_string());
    sqlx::query(
        "INSERT INTO identity.superuser_sessions
                (id, superuser_id, token_hash, user_agent, ip, mfa_at, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5::inet, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(superuser_id)
    .bind(tokens::hash(&token))
    .bind(user_agent)
    .bind(ip)
    .bind(mfa.then_some(now))
    .bind(now)
    .bind(expires_at)
    .execute(&s.db)
    .await?;
    if mfa {
        signed_in_now(&s.db, superuser_id).await?;
    }
    let me = about(&s.db, superuser_id, mfa).await?;
    Ok(SignedIn {
        token,
        expires_at,
        next: me.next,
    })
}

async fn signed_in_now(db: &PgPool, superuser_id: Uuid) -> Result<()> {
    sqlx::query("UPDATE identity.superusers SET last_sign_in_at = now() WHERE id = $1")
        .bind(superuser_id)
        .execute(db)
        .await?;
    Ok(())
}

/// The second factor was just checked: the session now works for 12 hours from sign-in.
async fn finish(db: &PgPool, session_id: Uuid, superuser_id: Uuid) -> Result<()> {
    sqlx::query(
        "UPDATE identity.superuser_sessions
            SET mfa_at = now(), expires_at = created_at + interval '12 hours'
          WHERE id = $1",
    )
    .bind(session_id)
    .execute(db)
    .await?;
    signed_in_now(db, superuser_id).await
}

/// Sign a super user out everywhere, and stop their tokens.
async fn end_everything(db: &PgPool, superuser_id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM identity.superuser_sessions WHERE superuser_id = $1")
        .bind(superuser_id)
        .execute(db)
        .await?;
    sqlx::query(
        "UPDATE identity.superuser_tokens SET revoked_at = now()
          WHERE superuser_id = $1 AND revoked_at IS NULL",
    )
    .bind(superuser_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Middleware for [`session_router`]: a live session, finished or not.
async fn require_session(State(s): State<IdentityState>, mut req: Request, next: Next) -> Response {
    let Some(t) = bearer(&req).filter(|t| t.starts_with(SESSION_PREFIX)) else {
        return Error::Unauthorized.into_response();
    };
    match session(&s.db, t).await {
        Ok(Some(found)) => {
            req.extensions_mut().insert(found);
            next.run(req).await
        }
        Ok(None) => Error::Unauthorized.into_response(),
        Err(e) => e.into_response(),
    }
}

// --- signing in ----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct SignedIn {
    token: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    next: Next2,
}

/// What a session needs before the admin panel opens.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Next2 {
    /// Enter the code from the authenticator app.
    Totp,
    /// Finish with a passkey (`POST /admin/sign-in/passkey`): the account has one, and no
    /// authenticator app.
    Passkey,
    /// Set an authenticator app up first (no second factor yet).
    SetupTotp,
    /// Signed in.
    Done,
}

#[derive(Deserialize)]
struct SignIn {
    email: String,
    password: String,
}

async fn sign_in(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<SignIn>,
) -> Response {
    let email = validate::normalize_email(&body.email);
    let r = password_sign_in(&s, &headers, &email, body.password).await;
    signed_in_as(r.map(Json).into_response(), &format!("superuser:{email}"))
}

async fn password_sign_in(
    s: &IdentityState,
    headers: &HeaderMap,
    email: &str,
    plain: String,
) -> Result<SignedIn> {
    throttle_address(s, headers).await?;
    let key = format!("superuser:{email}");
    s.limiter.begin(&key, MAX_TRIES).await?;
    let row: Option<(Uuid, Option<String>, String)> = sqlx::query_as(
        "SELECT id, password_hash, status FROM identity.superusers WHERE email = $1",
    )
    .bind(email)
    .fetch_optional(&s.db)
    .await?;
    // Unknown, wrong, invited and disabled all take as long and look the same.
    let hash = row.as_ref().and_then(|r| r.1.clone());
    let ok = password::verify_blocking(plain, hash).await?;
    let id = match row {
        Some((id, _, status)) if ok && status == "active" => id,
        _ => return Err(Error::Unauthorized),
    };
    s.limiter.clear(&key).await;
    if let Some(ip) = client_address(headers) {
        s.limiter.release(&format!("ip:{ip}")).await;
    }
    open_session(s, headers, id, false).await
}

/// The browser's `PublicKeyCredential` (an assertion), binary fields as base64url. The prompt
/// comes from `POST /auth/passkey/options`, the same as the console's.
#[derive(Deserialize)]
struct PasskeyLogin {
    id: String,
    client_data_json: String,
    authenticator_data: String,
    signature: String,
    #[serde(default)]
    user_handle: Option<String>,
}

async fn passkey_sign_in(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<PasskeyLogin>,
) -> Response {
    match passkey(&s, &headers, body).await {
        Ok((email, res)) => signed_in_as(Json(res).into_response(), &format!("superuser:{email}")),
        Err(e) => e.into_response(),
    }
}

async fn passkey(
    s: &IdentityState,
    headers: &HeaderMap,
    body: PasskeyLogin,
) -> Result<(String, SignedIn)> {
    crate::signin::passkeys_on(s)?;
    throttle_address(s, headers).await?;
    let unb = |v: &str| webauthn::unb64(v).map_err(Error::invalid);
    let client_data = unb(&body.client_data_json)?;
    let challenge = webauthn::challenge_of(&client_data).map_err(Error::invalid)?;
    if crate::signin::take_state(s, "passkey", &challenge)
        .await?
        .is_none()
    {
        return Err(Error::invalid("that passkey prompt expired; try again"));
    }
    let row: Option<(Uuid, Uuid, Vec<u8>, i64, String, String)> = sqlx::query_as(
        "SELECT p.id, u.id, p.public_key, p.sign_count, u.email, u.status
           FROM identity.superuser_passkeys p JOIN identity.superusers u ON u.id = p.superuser_id
          WHERE p.credential_id = $1",
    )
    .bind(unb(&body.id)?)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, superuser_id, public_key, count, email, status)) = row else {
        return Err(Error::forbidden(
            "this passkey isn't a super user's on this Floor; sign in another way",
        ));
    };
    if let Some(handle) = body.user_handle.as_deref().filter(|h| !h.is_empty())
        && unb(handle)? != superuser_id.as_bytes()
    {
        return Err(Error::Unauthorized);
    }
    if status != "active" {
        return Err(Error::forbidden("this super user can't sign in"));
    }
    let ok = webauthn::authenticate(
        &client_data,
        &unb(&body.authenticator_data)?,
        &unb(&body.signature)?,
        &public_key,
        u32::try_from(count).unwrap_or(u32::MAX),
        &challenge,
        &crate::signin::party(s),
    )
    .map_err(Error::forbidden)?;
    sqlx::query(
        "UPDATE identity.superuser_passkeys SET sign_count = $2, backed_up = $3, last_used_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(i64::from(ok.sign_count))
    .bind(ok.backed_up)
    .execute(&s.db)
    .await?;
    if let Some(ip) = client_address(headers) {
        s.limiter.release(&format!("ip:{ip}")).await;
    }
    // A passkey is something you have and (with user verification) something you are.
    let res = open_session(s, headers, superuser_id, true).await?;
    Ok((email, res))
}

async fn sign_out(
    State(s): State<IdentityState>,
    Extension(me): Extension<Session>,
) -> Result<StatusCode> {
    sqlx::query("DELETE FROM identity.superuser_sessions WHERE id = $1")
        .bind(me.id)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- who's signed in ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct Me {
    id: Uuid,
    email: String,
    name: String,
    totp: bool,
    passkeys: i64,
    github: Option<String>,
    next: Next2,
}

async fn about(db: &PgPool, id: Uuid, mfa: bool) -> Result<Me> {
    let row: Option<(String, String, bool, i64, Option<String>)> = sqlx::query_as(
        "SELECT u.email, u.name, u.totp_confirmed_at IS NOT NULL,
                (SELECT count(*) FROM identity.superuser_passkeys p WHERE p.superuser_id = u.id),
                u.github_login
           FROM identity.superusers u WHERE u.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let (email, name, totp, passkeys, github) =
        row.ok_or_else(|| Error::not_found("super user not found"))?;
    let next = if mfa {
        Next2::Done
    } else if totp {
        Next2::Totp
    } else if passkeys > 0 {
        Next2::Passkey
    } else {
        Next2::SetupTotp
    };
    Ok(Me {
        id,
        email,
        name,
        totp,
        passkeys,
        github,
        next,
    })
}

async fn me(State(s): State<IdentityState>, Extension(me): Extension<Session>) -> Result<Json<Me>> {
    Ok(Json(
        about(&s.db, me.superuser_id, me.mfa_at.is_some()).await?,
    ))
}

/// A super user in the shape the console knows from `GET /auth/me` (`operator` set).
pub async fn as_user(db: &PgPool, id: Uuid) -> Result<floor::api::User> {
    type Row = (
        String,
        String,
        String,
        bool,
        i64,
        Option<String>,
        OffsetDateTime,
        Option<OffsetDateTime>,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT u.email, u.name, u.status, u.password_hash IS NOT NULL,
                (SELECT count(*) FROM identity.superuser_passkeys p WHERE p.superuser_id = u.id),
                u.github_login, u.created_at, u.last_sign_in_at
           FROM identity.superusers u WHERE u.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let (email, name, status, has_password, passkeys, github, created_at, last_sign_in_at) =
        row.ok_or_else(|| Error::not_found("super user not found"))?;
    Ok(floor::api::User {
        id,
        email,
        name,
        org: None,
        operator: true,
        customer: false,
        team_role: None,
        passkeys,
        github,
        status: match status.as_str() {
            "active" => floor::api::UserStatus::Active,
            "invited" => floor::api::UserStatus::Invited,
            _ => floor::api::UserStatus::Disabled,
        },
        roles: Vec::new(),
        has_password,
        created_at,
        last_sign_in_at,
        invite_expires_at: None,
    })
}

// --- the authenticator app (TOTP, RFC 6238: SHA-1, 6 digits, 30 seconds) -------------------------

fn hotp(secret: &[u8], counter: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).expect("any key length");
    mac.update(&counter.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let at = usize::from(h[h.len() - 1] & 0x0f);
    let bin = (u32::from(h[at]) & 0x7f) << 24
        | u32::from(h[at + 1]) << 16
        | u32::from(h[at + 2]) << 8
        | u32::from(h[at + 3]);
    bin % 1_000_000
}

/// The step `code` is right for, the one before or after now (a phone's clock drifts), if any.
fn totp_step(secret: &[u8], code: &str, now: i64) -> Option<i64> {
    let code = code.trim().replace(' ', "");
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let want: u32 = code.parse().ok()?;
    let step = now.div_euclid(TOTP_STEP);
    (step - 1..=step + 1).find(|&st| {
        let got = hotp(secret, u64::try_from(st).unwrap_or(0));
        bool::from(subtle::ConstantTimeEq::ct_eq(
            &got.to_be_bytes()[..],
            &want.to_be_bytes()[..],
        ))
    })
}

/// RFC 4648 base32 without padding, as authenticator apps read it.
fn base32(bytes: &[u8]) -> String {
    const ABC: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in bytes {
        buf = (buf << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ABC[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ABC[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Secrets are sealed bound to the super user (the AEAD's associated data).
fn seal_name(id: Uuid) -> String {
    format!("superuser-totp:{id}")
}

fn open_secret(s: &IdentityState, id: Uuid, bytes: Vec<u8>, key_id: i16) -> Result<Vec<u8>> {
    s.secrets
        .open(
            Uuid::nil(),
            &seal_name(id),
            &floor_core::crypto::Sealed { key_id, bytes },
        )
        .map_err(|e| Error::Internal(e.context("opening a TOTP secret")))
}

/// The step `code` is right for. At most [`MAX_TRIES`] tries in 15 minutes, until one is right
/// (the caller clears [`tries_key`]).
async fn right_step(s: &IdentityState, id: Uuid, secret: &[u8], code: &str) -> Result<i64> {
    s.limiter.begin(&tries_key(id), MAX_TRIES).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    totp_step(secret, code, now).ok_or_else(|| {
        Error::invalid("that code isn't right; check your authenticator app and try again")
    })
}

fn tries_key(id: Uuid) -> String {
    format!("superuser-totp:{id}")
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

async fn check_totp(
    State(s): State<IdentityState>,
    Extension(me): Extension<Session>,
    Json(body): Json<Code>,
) -> Result<Json<Me>> {
    let id = me.superuser_id;
    let row: Option<(Vec<u8>, i16)> = sqlx::query_as(
        "SELECT totp_secret_sealed, totp_key_id FROM identity.superusers
          WHERE id = $1 AND totp_confirmed_at IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    let Some((sealed, key_id)) = row else {
        return Err(Error::invalid("set up an authenticator app first"));
    };
    let secret = open_secret(&s, id, sealed.clone(), key_id)?;
    let step = right_step(&s, id, &secret, &body.code).await?;
    // Each code works once, also when two requests bring it at the same moment.
    let used = sqlx::query(
        "UPDATE identity.superusers SET totp_last_step = $2
          WHERE id = $1 AND totp_secret_sealed = $3
            AND (totp_last_step IS NULL OR totp_last_step < $2)",
    )
    .bind(id)
    .bind(step)
    .bind(sealed)
    .execute(&s.db)
    .await?;
    if used.rows_affected() == 0 {
        return Err(Error::invalid(
            "that code was used already; wait for the next one",
        ));
    }
    s.limiter.clear(&tries_key(id)).await;
    finish(&s.db, me.id, id).await?;
    Ok(Json(about(&s.db, id, true).await?))
}

#[derive(Serialize)]
struct TotpSetup {
    /// For typing into the app.
    secret: String,
    /// `otpauth://` for a QR code.
    uri: String,
}

/// A password alone mustn't add or replace a second factor on an account that has one: an
/// authenticator app or a passkey has to be checked in the last 15 minutes.
async fn may_set_up(s: &IdentityState, me: &Session) -> Result<()> {
    if me
        .mfa_at
        .is_some_and(|at| at > OffsetDateTime::now_utc() - FRESH)
    {
        return Ok(());
    }
    let now = about(&s.db, me.superuser_id, false).await?;
    if now.totp {
        return Err(Error::forbidden(
            "you have an authenticator app already; sign in with it to set up a new one",
        ));
    }
    if now.passkeys > 0 {
        return Err(Error::forbidden(
            "you have a passkey; sign in with it to set up an authenticator app",
        ));
    }
    Ok(())
}

async fn setup_totp(
    State(s): State<IdentityState>,
    Extension(me): Extension<Session>,
) -> Result<Json<TotpSetup>> {
    may_set_up(&s, &me).await?;
    let mut secret = [0u8; 20];
    getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    let sealed = s
        .secrets
        .seal(Uuid::nil(), &seal_name(me.superuser_id), &secret)
        .map_err(Error::Internal)?;
    // Kept apart until a code from the app checks out; the one in use (if any) works till then.
    sqlx::query(
        "UPDATE identity.superusers
            SET totp_pending_sealed = $2, totp_pending_key_id = $3, updated_at = now()
          WHERE id = $1",
    )
    .bind(me.superuser_id)
    .bind(sealed.bytes)
    .bind(sealed.key_id)
    .execute(&s.db)
    .await?;
    let secret = base32(&secret);
    let label = format!("{TOTP_ISSUER}:{}", me.email).replace(' ', "%20");
    let uri = format!(
        "otpauth://totp/{label}?secret={secret}&issuer={}&algorithm=SHA1&digits=6&period=30",
        TOTP_ISSUER.replace(' ', "%20")
    );
    Ok(Json(TotpSetup { secret, uri }))
}

async fn confirm_totp(
    State(s): State<IdentityState>,
    Extension(me): Extension<Session>,
    Json(body): Json<Code>,
) -> Result<Json<Me>> {
    may_set_up(&s, &me).await?;
    let id = me.superuser_id;
    let row: Option<(Vec<u8>, i16)> = sqlx::query_as(
        "SELECT totp_pending_sealed, totp_pending_key_id FROM identity.superusers
          WHERE id = $1 AND totp_pending_sealed IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    let Some((sealed, key_id)) = row else {
        return Err(Error::invalid(
            "start setting up an authenticator app first",
        ));
    };
    let secret = open_secret(&s, id, sealed.clone(), key_id)?;
    let step = right_step(&s, id, &secret, &body.code).await?;
    // It takes over from the one in use, unless another set-up began meanwhile.
    let swapped = sqlx::query(
        "UPDATE identity.superusers
            SET totp_secret_sealed = totp_pending_sealed, totp_key_id = totp_pending_key_id,
                totp_confirmed_at = now(), totp_last_step = $3,
                totp_pending_sealed = NULL, totp_pending_key_id = NULL, updated_at = now()
          WHERE id = $1 AND totp_pending_sealed = $2",
    )
    .bind(id)
    .bind(sealed)
    .bind(step)
    .execute(&s.db)
    .await?;
    if swapped.rows_affected() == 0 {
        return Err(Error::conflict(
            "this set-up was started again somewhere else; use the newest key",
        ));
    }
    s.limiter.clear(&tries_key(id)).await;
    finish(&s.db, me.id, id).await?;
    Ok(Json(about(&s.db, id, true).await?))
}

// --- invite and reset links ---------------------------------------------------------------------

async fn issue_link(
    db: &PgPool,
    superuser_id: Uuid,
    kind: &str,
    by: &str,
) -> Result<(String, OffsetDateTime)> {
    let token = tokens::generate(LINK_PREFIX)?;
    // Both times from this clock: the table checks them against each other, and the database's
    // can be a little off.
    let now = OffsetDateTime::now_utc();
    let expires_at = now + LINK;
    // A new link replaces any unused one.
    sqlx::query("DELETE FROM identity.superuser_links WHERE superuser_id = $1 AND used_at IS NULL")
        .bind(superuser_id)
        .execute(db)
        .await?;
    sqlx::query(
        "INSERT INTO identity.superuser_links (id, superuser_id, kind, token_hash, created_by, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(superuser_id)
    .bind(kind)
    .bind(tokens::hash(&token))
    .bind(by)
    .bind(now)
    .bind(expires_at)
    .execute(db)
    .await?;
    Ok((token, expires_at))
}

/// A way in from the server itself, for `floord superuser`: the first super user of a new Floor,
/// or someone who lost their password, passkey or phone when nobody else can send them a link.
/// Whoever can run it already has floord's config and database.
pub struct Recovery {
    /// Open it on the admin panel's address: `/admin/welcome#<token>`.
    pub path: String,
    pub expires_at: OffsetDateTime,
    /// There was no such super user, so one was made.
    pub created: bool,
}

/// A one-time link for the super user with `email`, made (with `name`) if there's none. A
/// disabled one is turned back on. `forget_authenticator` also drops their authenticator app and
/// passkeys, so the link sets a new one up; their sessions and tokens end at once.
pub async fn recover(
    db: &PgPool,
    email: &str,
    name: Option<&str>,
    forget_authenticator: bool,
) -> Result<Recovery> {
    const BY: &str = "floord superuser";
    let email = validate::normalize_email(email);
    validate::email(&email)?;
    let found: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, status FROM identity.superusers WHERE email = $1")
            .bind(&email)
            .fetch_optional(db)
            .await?;
    let (id, kind, created) = match found {
        Some((id, status)) => {
            if status == "disabled" {
                sqlx::query(
                    "UPDATE identity.superusers SET status = 'active', updated_at = now() WHERE id = $1",
                )
                .bind(id)
                .execute(db)
                .await?;
            }
            if forget_authenticator {
                forget_second_factors(db, id).await?;
                end_everything(db, id).await?;
            }
            let kind = if status == "invited" {
                "invite"
            } else {
                "reset"
            };
            (id, kind, false)
        }
        None => {
            let name = name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| {
                    Error::invalid(format!(
                        "{email} isn't a super user yet: give their name too (--name) to add them"
                    ))
                })?;
            validate::person_name(name)?;
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO identity.superusers (id, email, name, status, created_by)
                 VALUES ($1, $2, $3, 'invited', $4)",
            )
            .bind(id)
            .bind(&email)
            .bind(name)
            .bind(BY)
            .execute(db)
            .await?;
            (id, "invite", true)
        }
    };
    let (token, expires_at) = issue_link(db, id, kind, BY).await?;
    Ok(Recovery {
        path: format!("/admin/welcome#{token}"),
        expires_at,
        created,
    })
}

/// The first super user of a new Floor, with the password its installer asked for: they sign in
/// and set up an authenticator app. `false` when there is one with that email already (left as
/// it is).
pub async fn install(db: &PgPool, email: &str, name: &str, plain: String) -> Result<bool> {
    let email = validate::normalize_email(email);
    validate::email(&email)?;
    validate::person_name(name)?;
    validate::password(&plain)?;
    let hash = password::hash_blocking(plain).await?;
    let made = sqlx::query(
        "INSERT INTO identity.superusers (id, email, name, status, password_hash, created_by)
         VALUES ($1, $2, $3, 'active', $4, 'floord superuser') ON CONFLICT (email) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(&email)
    .bind(name.trim())
    .bind(hash)
    .execute(db)
    .await?;
    Ok(made.rows_affected() == 1)
}

/// Their authenticator app and passkeys no longer sign them in: the next sign-in sets one up.
async fn forget_second_factors(db: &PgPool, superuser_id: Uuid) -> Result<()> {
    sqlx::query(
        "UPDATE identity.superusers
            SET totp_secret_sealed = NULL, totp_key_id = NULL, totp_confirmed_at = NULL,
                totp_last_step = NULL, totp_pending_sealed = NULL, totp_pending_key_id = NULL,
                updated_at = now()
          WHERE id = $1",
    )
    .bind(superuser_id)
    .execute(db)
    .await?;
    sqlx::query("DELETE FROM identity.superuser_passkeys WHERE superuser_id = $1")
        .bind(superuser_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Where a link opens: the admin panel's welcome page, the token in the hash (never sent to a
/// server, so never in an access log).
fn link_url(s: &IdentityState, headers: &HeaderMap, token: &str) -> String {
    format!(
        "{}/admin/welcome#{token}",
        crate::signin::console_origin(s, headers)
    )
}

#[derive(Deserialize)]
struct LinkToken {
    token: String,
}

#[derive(Serialize)]
struct LinkInfo {
    email: String,
    name: String,
    kind: String,
}

async fn find_link(db: &PgPool, token: &str) -> Result<(Uuid, Uuid, String, String, String)> {
    let row: Option<(Uuid, Uuid, String, String, String)> = sqlx::query_as(
        "SELECT l.id, u.id, u.email, u.name, l.kind
           FROM identity.superuser_links l JOIN identity.superusers u ON u.id = l.superuser_id
          WHERE l.token_hash = $1 AND l.used_at IS NULL AND l.expires_at > now()
            AND u.status <> 'disabled'",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?;
    row.ok_or_else(|| {
        Error::not_found(
            "this link has expired or was used already; ask another super user for a new one",
        )
    })
}

async fn link_info(
    State(s): State<IdentityState>,
    Json(body): Json<LinkToken>,
) -> Result<Json<LinkInfo>> {
    let (_, _, email, name, kind) = find_link(&s.db, &body.token).await?;
    Ok(Json(LinkInfo { email, name, kind }))
}

#[derive(Deserialize)]
struct Redeem {
    token: String,
    password: String,
}

/// Sets the password and signs in, short of the second factor (set up next for a new one).
async fn redeem_link(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<Redeem>,
) -> Result<Json<SignedIn>> {
    throttle_address(&s, &headers).await?;
    validate::password(&body.password)?;
    let (link_id, id, _, _, kind) = find_link(&s.db, &body.token).await?;
    let hash = password::hash_blocking(body.password).await?;
    let mut tx = s.db.begin().await?;
    let used = sqlx::query(
        "UPDATE identity.superuser_links SET used_at = now() WHERE id = $1 AND used_at IS NULL",
    )
    .bind(link_id)
    .execute(&mut *tx)
    .await?;
    if used.rows_affected() != 1 {
        return Err(Error::not_found("this link was used already"));
    }
    sqlx::query(
        "UPDATE identity.superusers SET password_hash = $2, status = 'active', updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if kind == "reset" {
        // A new password ends every session it might have been guessed into.
        end_everything(&s.db, id).await?;
    }
    Ok(Json(open_session(&s, &headers, id, false).await?))
}

// --- managing super users -----------------------------------------------------------------------

#[derive(Serialize)]
struct SuperUser {
    id: Uuid,
    email: String,
    name: String,
    status: String,
    totp: bool,
    passkeys: i64,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    last_sign_in_at: Option<OffsetDateTime>,
}

type SuperRow = (
    Uuid,
    String,
    String,
    String,
    bool,
    i64,
    OffsetDateTime,
    Option<OffsetDateTime>,
);

fn super_user(
    (id, email, name, status, totp, passkeys, created_at, last_sign_in_at): SuperRow,
) -> SuperUser {
    SuperUser {
        id,
        email,
        name,
        status,
        totp,
        passkeys,
        created_at,
        last_sign_in_at,
    }
}

const SELECT: &str = "SELECT u.id, u.email, u.name, u.status, u.totp_confirmed_at IS NOT NULL,
        (SELECT count(*) FROM identity.superuser_passkeys p WHERE p.superuser_id = u.id),
        u.created_at, u.last_sign_in_at
   FROM identity.superusers u";

async fn list(State(s): State<IdentityState>) -> Result<Json<Vec<SuperUser>>> {
    let rows: Vec<SuperRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} ORDER BY u.email")))
            .fetch_all(&s.db)
            .await?;
    Ok(Json(rows.into_iter().map(super_user).collect()))
}

async fn get_one(db: &PgPool, id: Uuid) -> Result<SuperUser> {
    let row: Option<SuperRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE u.id = $1")))
            .bind(id)
            .fetch_optional(db)
            .await?;
    row.map(super_user)
        .ok_or_else(|| Error::not_found("super user not found"))
}

/// A super user who checked their second factor in the last 15 minutes, from a session (a
/// token says nothing about who is at the keyboard).
async fn fresh(s: &IdentityState, p: &Principal) -> Result<(Uuid, String)> {
    let Principal::Operator {
        user_id,
        email,
        session_id,
        via_token: false,
        ..
    } = p
    else {
        return Err(Error::forbidden(
            "sign in to the admin panel yourself to do this (not with a token)",
        ));
    };
    let mfa_at: Option<Option<OffsetDateTime>> = sqlx::query_scalar(
        "SELECT mfa_at FROM identity.superuser_sessions WHERE id = $1 AND superuser_id = $2",
    )
    .bind(session_id)
    .bind(user_id)
    .fetch_optional(&s.db)
    .await?;
    match mfa_at.flatten() {
        Some(at) if at > OffsetDateTime::now_utc() - FRESH => Ok((*user_id, email.clone())),
        Some(_) => Err(Error::forbidden(
            "enter a code from your authenticator app again first (it's been over 15 minutes)",
        )),
        None => Err(Error::forbidden(
            "sign in to the admin panel with your super user account to do this",
        )),
    }
}

#[derive(Deserialize)]
struct Create {
    email: String,
    name: String,
}

#[derive(Serialize)]
struct Invited {
    superuser: SuperUser,
    /// The invite, once: send it to them yourself, it isn't stored.
    link: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

async fn create(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Json(body): Json<Create>,
) -> Result<(StatusCode, Json<Invited>)> {
    let by = match &p {
        // Only to make the first one, on a Floor that has none.
        Principal::AdminToken => {
            let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM identity.superusers)")
                .fetch_one(&s.db)
                .await?;
            if any {
                return Err(Error::forbidden(
                    "this Floor has super users: one of them must add more",
                ));
            }
            "admin token".to_owned()
        }
        p => format!("superuser:{}", fresh(&s, p).await?.1),
    };
    let email = validate::normalize_email(&body.email);
    validate::email(&email)?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(Error::invalid("give a name, up to 100 characters"));
    }
    let id = Uuid::now_v7();
    let made = sqlx::query(
        "INSERT INTO identity.superusers (id, email, name, status, created_by)
         VALUES ($1, $2, $3, 'invited', $4) ON CONFLICT (email) DO NOTHING",
    )
    .bind(id)
    .bind(&email)
    .bind(name)
    .bind(&by)
    .execute(&s.db)
    .await?;
    if made.rows_affected() == 0 {
        return Err(Error::Conflict(format!("{email} is a super user already")));
    }
    let (token, expires_at) = issue_link(&s.db, id, "invite", &by).await?;
    Ok((
        StatusCode::CREATED,
        Json(Invited {
            superuser: get_one(&s.db, id).await?,
            link: link_url(&s, &headers, &token),
            expires_at,
        }),
    ))
}

#[derive(Deserialize)]
struct Update {
    status: String,
}

async fn update(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(body): Json<Update>,
) -> Result<Json<SuperUser>> {
    let (me, _) = fresh(&s, &p).await?;
    let status = match body.status.as_str() {
        "active" | "disabled" => body.status.as_str(),
        _ => return Err(Error::invalid("status is active or disabled")),
    };
    if id == me && status == "disabled" {
        return Err(Error::invalid("you can't disable yourself"));
    }
    // Re-enabling an invited super user keeps them invited.
    let done = sqlx::query(
        "UPDATE identity.superusers
            SET status = CASE WHEN $2 = 'active' AND password_hash IS NULL
                                   AND NOT EXISTS (SELECT 1 FROM identity.superuser_passkeys p WHERE p.superuser_id = id)
                              THEN 'invited' ELSE $2 END,
                updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("super user not found"));
    }
    if status == "disabled" {
        end_everything(&s.db, id).await?;
    }
    Ok(Json(get_one(&s.db, id).await?))
}

#[derive(Serialize)]
struct Reset {
    link: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ResetHow {
    /// They lost their phone: drop their authenticator app and passkeys too, and sign them out.
    forget_authenticator: bool,
}

async fn reset_link(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    body: Bytes,
) -> Result<Json<Reset>> {
    // No body is fine: a password link only.
    let how: ResetHow = if body.is_empty() {
        ResetHow::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| Error::invalid(format!("the body: {e}")))?
    };
    let (me, by) = fresh(&s, &p).await?;
    let one = get_one(&s.db, id).await?;
    if one.status == "disabled" {
        return Err(Error::invalid("turn this super user back on first"));
    }
    if how.forget_authenticator {
        if id == me {
            return Err(Error::invalid(
                "another super user must reset your authenticator app",
            ));
        }
        forget_second_factors(&s.db, id).await?;
        end_everything(&s.db, id).await?;
    }
    let kind = if one.status == "invited" {
        "invite"
    } else {
        "reset"
    };
    let (token, expires_at) = issue_link(&s.db, id, kind, &format!("superuser:{by}")).await?;
    Ok(Json(Reset {
        link: link_url(&s, &headers, &token),
        expires_at,
    }))
}

// --- access tokens -----------------------------------------------------------------------------

#[derive(Serialize)]
struct TokenInfo {
    id: Uuid,
    name: String,
    prefix: String,
    scope: String,
    areas: Option<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

type TokenRow = (
    Uuid,
    String,
    String,
    String,
    Option<sqlx::types::Json<serde_json::Value>>,
    OffsetDateTime,
    Option<OffsetDateTime>,
    OffsetDateTime,
);

/// The caller, a super user (from a session or one of their tokens).
fn super_caller(p: &Principal) -> Result<(Uuid, bool)> {
    match p {
        Principal::Operator {
            user_id, via_token, ..
        } => Ok((*user_id, *via_token)),
        _ => Err(Error::forbidden(
            "sign in to the admin panel with your super user account first",
        )),
    }
}

async fn list_tokens(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Vec<TokenInfo>>> {
    let (me, _) = super_caller(&p)?;
    let rows: Vec<TokenRow> = sqlx::query_as(
        "SELECT id, name, prefix, scope, areas, created_at, last_used_at, expires_at
           FROM identity.superuser_tokens
          WHERE superuser_id = $1 AND revoked_at IS NULL AND expires_at > now()
          ORDER BY created_at DESC",
    )
    .bind(me)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(id, name, prefix, scope, areas, created_at, last_used_at, expires_at)| {
                    TokenInfo {
                        id,
                        name,
                        prefix,
                        scope,
                        areas: areas.map(|a| a.0),
                        created_at,
                        last_used_at,
                        expires_at,
                    }
                },
            )
            .collect(),
    ))
}

#[derive(Deserialize)]
struct NewToken {
    name: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    areas: Option<BTreeMap<Area, Scope>>,
    expires_in_days: u32,
}

#[derive(Serialize)]
struct MadeToken {
    /// Shown once.
    token: String,
    #[serde(flatten)]
    info: TokenInfo,
}

async fn create_token(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<NewToken>,
) -> Result<(StatusCode, Json<MadeToken>)> {
    let (me, via_token) = super_caller(&p)?;
    if via_token {
        return Err(Error::forbidden(
            "a token can't make tokens; use the admin panel",
        ));
    }
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("give the token a name, up to 80 characters"));
    }
    if body.expires_in_days == 0 || body.expires_in_days > MAX_TOKEN_DAYS {
        return Err(Error::invalid(format!(
            "a super user token lasts 1 to {MAX_TOKEN_DAYS} days"
        )));
    }
    let scope = match &body.areas {
        Some(a) if a.is_empty() => {
            return Err(Error::invalid(
                "give the token at least one area, or leave areas out for every area",
            ));
        }
        Some(a) => a.values().copied().max().unwrap_or(Scope::Read),
        None => body.scope.unwrap_or(Scope::Read),
    };
    let token = tokens::generate(TOKEN_PREFIX)?;
    let prefix: String = token.chars().take(TOKEN_PREFIX.len() + 4).collect();
    let id = Uuid::now_v7();
    let row: TokenRow = sqlx::query_as(
        "INSERT INTO identity.superuser_tokens
                (id, superuser_id, name, prefix, token_hash, scope, areas, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(days => $8))
         RETURNING id, name, prefix, scope, areas, created_at, last_used_at, expires_at",
    )
    .bind(id)
    .bind(me)
    .bind(name)
    .bind(&prefix)
    .bind(tokens::hash(&token))
    .bind(scope.as_str())
    .bind(body.areas.map(sqlx::types::Json))
    .bind(i32::try_from(body.expires_in_days).unwrap_or(1))
    .fetch_one(&s.db)
    .await?;
    let (id, name, prefix, scope, areas, created_at, last_used_at, expires_at) = row;
    Ok((
        StatusCode::CREATED,
        Json(MadeToken {
            token,
            info: TokenInfo {
                id,
                name,
                prefix,
                scope,
                areas: areas.map(|a| a.0),
                created_at,
                last_used_at,
                expires_at,
            },
        }),
    ))
}

async fn revoke_token(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let (me, _) = super_caller(&p)?;
    let done = sqlx::query(
        "UPDATE identity.superuser_tokens SET revoked_at = now()
          WHERE id = $1 AND superuser_id = $2 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(me)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("token not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B, SHA-1, cut to 6 digits.
    #[test]
    fn totp_matches_the_rfc() {
        let secret = b"12345678901234567890";
        for (t, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
        ] {
            assert_eq!(totp_step(secret, code, t), Some(t / 30), "{t}");
        }
        // One step either side is fine, two isn't.
        assert_eq!(totp_step(secret, "287082", 59 + 30), Some(1));
        assert_eq!(totp_step(secret, "287082", 59 + 60), None);
        assert_eq!(totp_step(secret, "28708", 59), None);
        assert_eq!(totp_step(secret, "abcdef", 59), None);
    }

    #[test]
    fn base32_is_rfc_4648() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(
            base32(b"12345678901234567890"),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
    }
}
