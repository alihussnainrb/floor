//! More ways for operators to sign in to the console, beside email and password, each off
//! until it's set up (a self-hosted Floor signs in with email and password alone):
//!
//! - **Passkeys**, once `[sign_in] passkeys = true`. An operator adds one from their account (it's discoverable, so signing in
//!   needs no email), then signs in with the device's PIN or biometrics. Checked by
//!   [`crate::webauthn`].
//! - **A link by email**, once Floor can send email (`[notify] smtp_url` and a Floor-wide
//!   sender). It works once, for 15 minutes. Unknown addresses get the same answer
//!   as known ones, and no email.
//! - **GitHub.** An OAuth app (`[sign_in.github]`). The first time, the GitHub account is
//!   linked to the operator whose email matches one of its verified emails; after that, the
//!   link holds even if the emails change.
//!
//! Each ends in the same console session as a password sign-in ([`crate::http::open_session`]).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header::HOST;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use floor::api::{LoginResponse, UserStatus};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::auth::Principal;
use crate::http::{open_session, signed_in_as, throttle_address};
use crate::webauthn::{self, Party, b64, unb64};
use crate::{IdentityState, events, tokens, users, validate};

/// Sign-in links work this long.
pub const LINK_MINUTES: i64 = 15;
/// Links one address may ask for per 15 minutes.
const LINKS_PER_WINDOW: u32 = 5;
/// How long the browser has to answer a passkey prompt.
const PASSKEY_SECONDS: i64 = 300;
/// How long GitHub's consent page may take.
const GITHUB_MINUTES: i64 = 10;
/// Passkey prompts one address may open per 15 minutes.
const PROMPTS_PER_WINDOW: u32 = 100;

/// How operators may sign in besides a password.
#[derive(Debug, Clone)]
pub struct SignInConfig {
    /// The passkeys' relying party: the console's hostname (`usefloor.dev`). Passkeys
    /// made for one hostname don't work on another.
    pub rp_id: String,
    /// Where the console runs (`https://usefloor.dev`): passkeys are accepted from these
    /// pages only, and emailed links and GitHub send people back to them.
    pub origins: Vec<String>,
    /// Passkeys may be added and used. Off unless the server says so.
    pub passkeys: bool,
    pub github: Option<GithubSignIn>,
}

/// A GitHub OAuth app (or a GitHub App's client id and secret). Its callback URL is
/// `<public_url>/v1/auth/github/callback`.
#[derive(Debug, Clone)]
pub struct GithubSignIn {
    pub client_id: String,
    pub client_secret: String,
    /// `https://github.com` (or a GitHub Enterprise Server).
    pub web_url: String,
    /// `https://api.github.com`.
    pub api_url: String,
}

impl SignInConfig {
    /// The console at the issuer, passkeys (when turned on) on its hostname; no passkeys, no
    /// GitHub.
    pub fn for_issuer(issuer: &str) -> Self {
        let origin = origin_of(issuer);
        Self {
            rp_id: hostname(&origin),
            origins: vec![origin],
            passkeys: false,
            github: None,
        }
    }
}

/// `https://host:port`, without a path.
pub fn origin_of(url: &str) -> String {
    let url = url.trim_end_matches('/');
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
            format!("{scheme}://{host}")
        }
        None => url.to_owned(),
    }
}

fn hostname(origin: &str) -> String {
    let host = origin.split_once("://").map_or(origin, |(_, h)| h);
    match host.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) && !h.ends_with(']') => {
            h.to_owned()
        }
        _ => host.to_owned(),
    }
}

pub type MailFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

/// Sends Floor's own email (floord wires it to `notify`, which floor-identity can't depend
/// on).
pub trait Mailer: Send + Sync {
    /// Whether email can go out; the error says what's missing.
    fn ready(&self) -> MailFuture<'_>;
    /// Send now. `kept_text` is what may be stored (the text without its secret).
    fn send<'a>(
        &'a self,
        to: &'a str,
        subject: &'a str,
        text: &'a str,
        kept_text: &'a str,
    ) -> MailFuture<'a>;
}

/// Routes anyone can call, merged into [`crate::http::public_router`].
pub fn public_router(state: IdentityState) -> Router {
    Router::new()
        .route("/auth/methods", get(methods))
        .route("/auth/email-link", post(send_link))
        .route("/auth/email-link/redeem", post(redeem_link))
        .route("/auth/passkey/options", post(passkey_options))
        .route("/auth/passkey/login", post(passkey_login))
        .route("/auth/github/start", get(github_start))
        .route("/auth/github/callback", get(github_callback))
        .route("/auth/github/finish", post(github_finish))
        .with_state(state)
}

/// The signed-in operator's own passkeys, merged into [`crate::http::operator_router`]
/// (inside its sessions-only guard).
pub fn operator_routes() -> Router<IdentityState> {
    Router::new()
        .route("/auth/passkeys", get(list_passkeys).post(add_passkey))
        .route("/auth/passkeys/options", post(passkey_creation))
        .route("/auth/passkeys/{id}", delete(remove_passkey))
}

// --- one-time state between two steps --------------------------------------------------------

async fn put_state(
    s: &IdentityState,
    kind: &str,
    secret: &[u8],
    user_id: Option<Uuid>,
    data: Value,
    ttl: Duration,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO identity.sign_in_states (id, kind, secret_hash, user_id, data, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(kind)
    .bind(Sha256::digest(secret).to_vec())
    .bind(user_id)
    .bind(sqlx::types::Json(data))
    .bind(OffsetDateTime::now_utc() + ttl)
    .execute(&s.db)
    .await?;
    Ok(())
}

/// The state, used up: a second try finds nothing.
pub(crate) async fn take_state(
    s: &IdentityState,
    kind: &str,
    secret: &[u8],
) -> Result<Option<(Option<Uuid>, Value)>> {
    let row: Option<(Option<Uuid>, sqlx::types::Json<Value>)> = sqlx::query_as(
        "DELETE FROM identity.sign_in_states
          WHERE secret_hash = $1 AND kind = $2 AND expires_at > now()
          RETURNING user_id, data",
    )
    .bind(Sha256::digest(secret).to_vec())
    .bind(kind)
    .fetch_optional(&s.db)
    .await?;
    Ok(row.map(|(u, d)| (u, d.0)))
}

fn random() -> Result<Vec<u8>> {
    let mut b = vec![0u8; 32];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    Ok(b)
}

/// The console page this request came from: its `Origin` (fetch), its `Referer` (a
/// navigation), the allowed origin whose host it was sent to, or else the first allowed one.
pub(crate) fn console_origin(s: &IdentityState, headers: &HeaderMap) -> String {
    let allowed = &s.sign_in.origins;
    let header = |h| headers.get(h).and_then(|v| v.to_str().ok());
    if let Some(o) = header(axum::http::header::ORIGIN)
        && allowed.iter().any(|a| a == o)
    {
        return o.to_owned();
    }
    // A navigation sends no Origin, but its Referer is the sign-in page (behind a proxy that
    // rewrites Host, like the console's dev server, it's the only clue).
    if let Some(r) = header(axum::http::header::REFERER).map(origin_of)
        && allowed.contains(&r)
    {
        return r;
    }
    if let Some(host) = header(HOST)
        && let Some(a) = allowed
            .iter()
            .find(|a| a.split_once("://").is_some_and(|(_, h)| h == host))
    {
        return a.clone();
    }
    allowed
        .first()
        .cloned()
        .unwrap_or_else(|| origin_of(&s.issuer))
}

/// An active operator's email, or why they can't use the console.
async fn operator_email(s: &IdentityState, user_id: Uuid) -> Result<String> {
    let user = users::get(&s.db, user_id).await?;
    match user.status {
        UserStatus::Active => {}
        UserStatus::Disabled => return Err(Error::forbidden("this account is disabled")),
        UserStatus::Invited => {
            return Err(Error::forbidden(
                "finish your invite first: use the link you were sent",
            ));
        }
    }
    if !user.operator && !user.customer {
        return Err(Error::forbidden("this account can't use the Floor console"));
    }
    Ok(user.email)
}

/// A sign-in that ended in a session: the response names who signed in for the audit log.
fn signed_in(r: Result<(String, LoginResponse)>) -> Response {
    match r {
        Ok((email, res)) => signed_in_as(Json(res).into_response(), &email),
        Err(e) => e.into_response(),
    }
}

// --- what's on ---------------------------------------------------------------------------

#[derive(Serialize)]
struct Methods {
    password: bool,
    passkey: bool,
    email_link: bool,
    github: bool,
}

async fn methods(State(s): State<IdentityState>) -> Json<Methods> {
    let email_link = match &s.mailer {
        Some(m) => m.ready().await.is_ok(),
        None => false,
    };
    Json(Methods {
        password: true,
        passkey: s.sign_in.passkeys,
        email_link,
        github: s.sign_in.github.is_some(),
    })
}

// --- a link by email -------------------------------------------------------------------------

#[derive(Deserialize)]
struct EmailLink {
    email: String,
}

async fn send_link(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<EmailLink>,
) -> Response {
    let email = validate::normalize_email(&body.email);
    signed_in_as(
        email_link(&s, &headers, &email).await.into_response(),
        &email,
    )
}

async fn email_link(
    s: &IdentityState,
    headers: &HeaderMap,
    email: &str,
) -> Result<(StatusCode, Json<Value>)> {
    if !email.contains('@') || email.len() > 254 {
        return Err(Error::invalid("enter your work email"));
    }
    let Some(mailer) = &s.mailer else {
        return Err(Error::invalid(
            "this Floor can't send email; sign in another way",
        ));
    };
    mailer.ready().await?;
    throttle_address(s, headers).await?;
    s.limiter
        .begin(&format!("link:{email}"), LINKS_PER_WINDOW)
        .await?;

    // Only active operators get one; everyone gets the same answer.
    let creds = users::credentials(&s.db, email).await?;
    if let Some(c) = creds.filter(|c| c.console() && matches!(c.status, UserStatus::Active)) {
        let token = tokens::generate(tokens::LINK_PREFIX)?;
        // The same sign-in as a code to type from the email: two rows, one for the link and one
        // for the code, so either redeems it (both expire and are used independently).
        let code = sign_in_code()?;
        let expires = OffsetDateTime::now_utc() + Duration::minutes(LINK_MINUTES);
        let mut tx = s.db.begin().await?;
        sqlx::query(
            "UPDATE identity.links SET expires_at = now()
              WHERE user_id = $1 AND kind = 'sign_in' AND used_at IS NULL AND expires_at > now()",
        )
        .bind(c.id)
        .execute(&mut *tx)
        .await?;
        for value in [&token, &code] {
            sqlx::query(
                "INSERT INTO identity.links (id, user_id, kind, token_hash, created_by, expires_at)
                 VALUES ($1, $2, 'sign_in', $3, $4, $5)",
            )
            .bind(Uuid::now_v7())
            .bind(c.id)
            .bind(tokens::hash(value))
            .bind(email)
            .bind(expires)
            .execute(&mut *tx)
            .await?;
        }
        events::record(&mut tx, c.id, "sign_in_link_sent", "by email", email).await?;
        tx.commit().await?;

        let origin = console_origin(s, headers);
        let host = origin.split_once("://").map_or(origin.as_str(), |(_, h)| h);
        let name = users::get(&s.db, c.id).await?.name;
        let text = |link: &str, code: &str| {
            format!(
                "Hi {name},\n\n\
                 Use this link to sign in to Floor at {host}. It works once, in the next \
                 {LINK_MINUTES} minutes:\n\n\
                 {link}\n\n\
                 Or enter this code on the sign-in page instead of the link:\n\n\
                 {code}\n\n\
                 If you didn't ask for it, you can ignore this email: nobody can sign in \
                 without the link or the code.\n"
            )
        };
        mailer
            .send(
                email,
                "Your link to sign in to Floor",
                &text(&format!("{origin}/login#link={token}"), &code),
                &text("(the link isn't kept)", "(the code isn't kept)"),
            )
            .await?;
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "sent": true }))))
}

/// A code a person types from the email instead of opening the link: 8 characters from an
/// alphabet without look-alikes (I, L, O, 0, 1), so 40 bits - unguessable next to the
/// address throttle, and short enough to retype.
fn sign_in_code() -> anyhow::Result<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect())
}

#[derive(Deserialize)]
struct RedeemLink {
    token: String,
    #[serde(default)]
    remember: bool,
}

async fn redeem_link(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<RedeemLink>,
) -> Response {
    signed_in(
        async {
            throttle_address(&s, &headers).await?;
            let row: Option<(Uuid, String)> = sqlx::query_as(
                "UPDATE identity.links l SET used_at = now()
                   FROM identity.users u
                  WHERE l.token_hash = $1 AND l.kind = 'sign_in' AND l.used_at IS NULL
                    AND l.expires_at > now() AND u.id = l.user_id
                    AND u.status = 'active' AND (u.operator OR u.customer)
                  RETURNING l.user_id, u.email",
            )
            .bind(tokens::hash(&body.token))
            .fetch_optional(&s.db)
            .await?;
            let Some((user_id, email)) = row else {
                return Err(Error::not_found(format!(
                    "this link was used or has expired (links work once, for \
                     {LINK_MINUTES} minutes); ask for a new one"
                )));
            };
            let res = open_session(
                &s,
                &headers,
                user_id,
                &email,
                "Floor console, with a link by email",
                body.remember,
            )
            .await?;
            Ok((email, res))
        }
        .await,
    )
}

// --- passkeys: signing in --------------------------------------------------------------------

pub(crate) fn party(s: &IdentityState) -> Party<'_> {
    Party {
        rp_id: &s.sign_in.rp_id,
        origins: &s.sign_in.origins,
    }
}

/// `PublicKeyCredentialRequestOptions`, with binary fields as base64url.
/// Passkeys are turned on for this Floor.
pub(crate) fn passkeys_on(s: &IdentityState) -> Result<()> {
    if s.sign_in.passkeys {
        Ok(())
    } else {
        Err(Error::invalid(
            "passkeys are off on this Floor: sign in with your email and password",
        ))
    }
}

async fn passkey_options(
    State(s): State<IdentityState>,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    passkeys_on(&s)?;
    if let Some(ip) = crate::http::client_address(&headers) {
        s.limiter
            .begin(&format!("prompt:{ip}"), PROMPTS_PER_WINDOW)
            .await?;
    }
    let challenge = random()?;
    put_state(
        &s,
        "passkey",
        &challenge,
        None,
        json!({}),
        Duration::seconds(PASSKEY_SECONDS),
    )
    .await?;
    Ok(Json(json!({
        "challenge": b64(&challenge),
        "rpId": s.sign_in.rp_id,
        "timeout": PASSKEY_SECONDS * 1000,
        "userVerification": "required",
        "allowCredentials": [],
    })))
}

/// The browser's `PublicKeyCredential` (an assertion), binary fields as base64url.
#[derive(Deserialize)]
struct PasskeyLogin {
    id: String,
    client_data_json: String,
    authenticator_data: String,
    signature: String,
    #[serde(default)]
    user_handle: Option<String>,
    #[serde(default)]
    remember: bool,
}

async fn passkey_login(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<PasskeyLogin>,
) -> Response {
    signed_in(passkey_sign_in(&s, &headers, body).await)
}

async fn passkey_sign_in(
    s: &IdentityState,
    headers: &HeaderMap,
    body: PasskeyLogin,
) -> Result<(String, LoginResponse)> {
    passkeys_on(s)?;
    throttle_address(s, headers).await?;
    let unb = |v: &str| unb64(v).map_err(Error::invalid);
    let client_data = unb(&body.client_data_json)?;
    let challenge = webauthn::challenge_of(&client_data).map_err(Error::invalid)?;
    if take_state(s, "passkey", &challenge).await?.is_none() {
        return Err(Error::invalid("that passkey prompt expired; try again"));
    }
    let row: Option<(Uuid, Uuid, Vec<u8>, i64, String)> = sqlx::query_as(
        "SELECT id, user_id, public_key, sign_count, name FROM identity.passkeys
          WHERE credential_id = $1",
    )
    .bind(unb(&body.id)?)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, user_id, public_key, count, name)) = row else {
        return Err(Error::forbidden(
            "this passkey isn't on this Floor (it may have been removed); sign in another way",
        ));
    };
    if let Some(handle) = body.user_handle.as_deref().filter(|h| !h.is_empty())
        && unb(handle)? != user_id.as_bytes()
    {
        return Err(Error::Unauthorized);
    }
    let email = operator_email(s, user_id).await?;
    let ok = webauthn::authenticate(
        &client_data,
        &unb(&body.authenticator_data)?,
        &unb(&body.signature)?,
        &public_key,
        u32::try_from(count).unwrap_or(u32::MAX),
        &challenge,
        &party(s),
    )
    .map_err(Error::forbidden)?;
    sqlx::query(
        "UPDATE identity.passkeys SET sign_count = $2, backed_up = $3, last_used_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(i64::from(ok.sign_count))
    .bind(ok.backed_up)
    .execute(&s.db)
    .await?;
    if let Some(ip) = crate::http::client_address(headers) {
        s.limiter.release(&format!("ip:{ip}")).await;
    }
    let how = format!("Floor console, with the passkey “{name}”");
    let res = open_session(s, headers, user_id, &email, &how, body.remember).await?;
    Ok((email, res))
}

// --- passkeys: the operator's own ------------------------------------------------------------

/// The operator signed in with a session (passkeys belong to an account, and access tokens
/// can't add a way in).
fn session_operator(p: &Principal) -> Result<(Uuid, String)> {
    match p {
        Principal::Operator {
            superuser: true, ..
        } => Err(Error::forbidden(
            "these passkeys are your console account's; sign in to the console to change them",
        )),
        Principal::Operator {
            user_id,
            email,
            via_token: false,
            ..
        }
        | Principal::Member { user_id, email, .. } => Ok((*user_id, email.clone())),
        Principal::Operator { .. } => Err(Error::forbidden(
            "access tokens can't change how you sign in; use the console",
        )),
        _ => Err(Error::forbidden(
            "passkeys belong to an account: sign in with yours (not the admin token) to add one",
        )),
    }
}

#[derive(Serialize)]
struct Passkey {
    id: Uuid,
    name: String,
    /// Synced across the operator's devices.
    synced: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    last_used_at: Option<OffsetDateTime>,
}

type PasskeyRow = (Uuid, String, bool, OffsetDateTime, Option<OffsetDateTime>);

fn passkey((id, name, synced, created_at, last_used_at): PasskeyRow) -> Passkey {
    Passkey {
        id,
        name,
        synced,
        created_at,
        last_used_at,
    }
}

async fn list_passkeys(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Vec<Passkey>>> {
    let (user_id, _) = session_operator(&p)?;
    let rows: Vec<PasskeyRow> = sqlx::query_as(
        "SELECT id, name, backed_up, created_at, last_used_at FROM identity.passkeys
          WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows.into_iter().map(passkey).collect()))
}

/// `PublicKeyCredentialCreationOptions`, with binary fields as base64url.
async fn passkey_creation(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>> {
    passkeys_on(&s)?;
    let (user_id, email) = session_operator(&p)?;
    let user = users::get(&s.db, user_id).await?;
    let existing: Vec<(Vec<u8>, Vec<String>)> = sqlx::query_as(
        "SELECT credential_id, transports FROM identity.passkeys WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_all(&s.db)
    .await?;
    let challenge = random()?;
    put_state(
        &s,
        "passkey_register",
        &challenge,
        Some(user_id),
        json!({}),
        Duration::seconds(PASSKEY_SECONDS),
    )
    .await?;
    let exclude: Vec<Value> = existing
        .iter()
        .map(|(id, transports)| json!({ "type": "public-key", "id": b64(id), "transports": transports }))
        .collect();
    Ok(Json(json!({
        "challenge": b64(&challenge),
        "rp": { "id": s.sign_in.rp_id, "name": "Floor" },
        "user": { "id": b64(user_id.as_bytes()), "name": email, "displayName": user.name },
        "pubKeyCredParams": [{ "type": "public-key", "alg": webauthn::ES256 }],
        "timeout": PASSKEY_SECONDS * 1000,
        "attestation": "none",
        "authenticatorSelection": {
            "residentKey": "required",
            "requireResidentKey": true,
            "userVerification": "required",
        },
        "excludeCredentials": exclude,
    })))
}

/// The browser's new `PublicKeyCredential` (an attestation), binary fields as base64url.
#[derive(Deserialize)]
struct AddPasskey {
    #[serde(default)]
    name: Option<String>,
    client_data_json: String,
    attestation_object: String,
    #[serde(default)]
    transports: Vec<String>,
}

const TRANSPORTS: [&str; 6] = ["usb", "nfc", "ble", "internal", "hybrid", "smart-card"];

async fn add_passkey(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<AddPasskey>,
) -> Result<(StatusCode, Json<Passkey>)> {
    passkeys_on(&s)?;
    let (user_id, email) = session_operator(&p)?;
    let unb = |v: &str| unb64(v).map_err(Error::invalid);
    let client_data = unb(&body.client_data_json)?;
    let challenge = webauthn::challenge_of(&client_data).map_err(Error::invalid)?;
    match take_state(&s, "passkey_register", &challenge).await? {
        Some((Some(owner), _)) if owner == user_id => {}
        _ => {
            return Err(Error::invalid(
                "that passkey prompt expired; add the passkey again",
            ));
        }
    }
    let reg = webauthn::register(
        &client_data,
        &unb(&body.attestation_object)?,
        &challenge,
        &party(&s),
    )
    .map_err(Error::invalid)?;
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Passkey");
    if name.chars().count() > 100 {
        return Err(Error::invalid("a passkey's name is at most 100 characters"));
    }
    let transports: Vec<&str> = body
        .transports
        .iter()
        .map(String::as_str)
        .filter(|t| TRANSPORTS.contains(t))
        .collect();
    let row: Option<PasskeyRow> = sqlx::query_as(
        "INSERT INTO identity.passkeys
            (id, user_id, credential_id, public_key, sign_count, name, backup_eligible,
             backed_up, transports)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (credential_id) DO NOTHING
         RETURNING id, name, backed_up, created_at, last_used_at",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(&reg.credential_id)
    .bind(&reg.public_key)
    .bind(i64::from(reg.sign_count))
    .bind(name)
    .bind(reg.backup_eligible)
    .bind(reg.backed_up)
    .bind(&transports)
    .fetch_optional(&s.db)
    .await?;
    let Some(row) = row else {
        return Err(Error::conflict("this passkey is already on Floor"));
    };
    events::record_pool(&s.db, user_id, "passkey_added", name, &email).await;
    Ok((StatusCode::CREATED, Json(passkey(row))))
}

async fn remove_passkey(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let (user_id, email) = session_operator(&p)?;
    let name: Option<String> = sqlx::query_scalar(
        "DELETE FROM identity.passkeys WHERE id = $1 AND user_id = $2 RETURNING name",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(&s.db)
    .await?;
    let Some(name) = name else {
        return Err(Error::not_found("no such passkey"));
    };
    events::record_pool(&s.db, user_id, "passkey_removed", &name, &email).await;
    Ok(StatusCode::NO_CONTENT)
}

// --- GitHub ----------------------------------------------------------------------------------

fn back_with_error(origin: &str, message: &str) -> Response {
    let message = message.trim_end_matches('.');
    Redirect::to(&format!(
        "{origin}/login#error={}",
        crate::oidc::enc(message)
    ))
    .into_response()
}

fn redirect_uri(s: &IdentityState) -> String {
    format!("{}/v1/auth/github/callback", s.issuer)
}

#[derive(Deserialize)]
struct GithubStart {
    #[serde(default)]
    remember: bool,
}

/// The browser comes here from "Continue with GitHub" and goes on to GitHub.
async fn github_start(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Query(q): Query<GithubStart>,
) -> Response {
    let origin = console_origin(&s, &headers);
    let begin = async {
        let Some(gh) = &s.sign_in.github else {
            return Err(Error::invalid("GitHub sign-in isn't set up on this Floor"));
        };
        let state = b64(&random()?);
        let verifier = b64(&random()?);
        let challenge = b64(&Sha256::digest(verifier.as_bytes()));
        put_state(
            &s,
            "github",
            state.as_bytes(),
            None,
            json!({ "verifier": verifier, "origin": origin, "remember": q.remember }),
            Duration::minutes(GITHUB_MINUTES),
        )
        .await?;
        Ok(crate::oidc::with_query(
            &format!("{}/login/oauth/authorize", gh.web_url.trim_end_matches('/')),
            &[
                ("client_id", Some(&gh.client_id)),
                ("redirect_uri", Some(&redirect_uri(&s))),
                ("scope", Some("read:user user:email")),
                ("state", Some(&state)),
                ("code_challenge", Some(&challenge)),
                ("code_challenge_method", Some("S256")),
                ("allow_signup", Some("false")),
            ],
        ))
    };
    match begin.await {
        Ok(url) => Redirect::to(&url).into_response(),
        Err(e) => back_with_error(&origin, &e.to_string()),
    }
}

#[derive(Deserialize)]
struct GithubCallback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// GitHub sends the browser back here. On success it goes on to the console with a one-time
/// code (`/login#github=…`) that `/auth/github/finish` trades for a session.
async fn github_callback(
    State(s): State<IdentityState>,
    Query(q): Query<GithubCallback>,
) -> Response {
    let home = s
        .sign_in
        .origins
        .first()
        .cloned()
        .unwrap_or_else(|| origin_of(&s.issuer));
    let taken = match &q.state {
        Some(state) => take_state(&s, "github", state.as_bytes()).await,
        None => Ok(None),
    };
    let data = match taken {
        Ok(Some((_, data))) => data,
        Ok(None) => {
            return back_with_error(&home, "That GitHub sign-in expired; try again");
        }
        Err(e) => return back_with_error(&home, &e.to_string()),
    };
    let field = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or_default();
    let origin = Some(field("origin"))
        .filter(|o| s.sign_in.origins.iter().any(|a| a == o))
        .map_or(home, str::to_owned);
    if let Some(err) = &q.error {
        let why = if err == "access_denied" {
            "You cancelled signing in with GitHub".to_owned()
        } else {
            q.error_description.clone().unwrap_or_else(|| err.clone())
        };
        return back_with_error(&origin, &why);
    }
    let (Some(gh), Some(code)) = (&s.sign_in.github, &q.code) else {
        return back_with_error(&origin, "GitHub sent you back without a sign-in; try again");
    };
    let remember = data
        .get("remember")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match github_user(&s, gh, code, field("verifier")).await {
        Ok(user_id) => {
            let done = async {
                let code = b64(&random()?);
                put_state(
                    &s,
                    "github_done",
                    code.as_bytes(),
                    Some(user_id),
                    json!({ "remember": remember }),
                    Duration::minutes(2),
                )
                .await?;
                Ok::<_, Error>(code)
            };
            match done.await {
                Ok(code) => Redirect::to(&format!("{origin}/login#github={code}")).into_response(),
                Err(e) => back_with_error(&origin, &e.to_string()),
            }
        }
        Err(e) => back_with_error(&origin, &e.to_string()),
    }
}

/// The operator behind a GitHub sign-in: the one this GitHub account is linked to, or the one
/// whose email is among its verified emails (then linked).
async fn github_user(
    s: &IdentityState,
    gh: &GithubSignIn,
    code: &str,
    verifier: &str,
) -> Result<Uuid> {
    let upstream = |e: reqwest::Error| Error::Upstream(format!("couldn't reach GitHub: {e}"));
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Floor")
        .build()
        .map_err(upstream)?;
    let form = serde_urlencoded::to_string([
        ("client_id", gh.client_id.as_str()),
        ("client_secret", gh.client_secret.as_str()),
        ("code", code),
        ("redirect_uri", &redirect_uri(s)),
        ("code_verifier", verifier),
    ])
    .map_err(|e| anyhow::anyhow!("form: {e}"))?;
    #[derive(Deserialize)]
    struct Token {
        access_token: Option<String>,
        error_description: Option<String>,
    }
    let token: Token = http
        .post(format!(
            "{}/login/oauth/access_token",
            gh.web_url.trim_end_matches('/')
        ))
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .map_err(upstream)?
        .json()
        .await
        .map_err(upstream)?;
    let Some(access) = token.access_token else {
        return Err(Error::Upstream(format!(
            "GitHub didn't sign you in: {}",
            token
                .error_description
                .unwrap_or_else(|| "no reason given".into())
        )));
    };
    let api = gh.api_url.trim_end_matches('/');
    let get = |path: &str| {
        http.get(format!("{api}{path}"))
            .bearer_auth(&access)
            .header("accept", "application/vnd.github+json")
            .send()
    };
    #[derive(Deserialize)]
    struct GhUser {
        id: i64,
        login: String,
    }
    let me: GhUser = get("/user")
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(upstream)?
        .json()
        .await
        .map_err(upstream)?;
    let subject = me.id.to_string();

    let linked: Option<Uuid> = sqlx::query_scalar(
        "UPDATE identity.external_accounts SET last_used_at = now(), login = $2
          WHERE provider = 'github' AND subject = $1 RETURNING user_id",
    )
    .bind(&subject)
    .bind(&me.login)
    .fetch_optional(&s.db)
    .await?;
    if let Some(user_id) = linked {
        operator_email(s, user_id).await?;
        return Ok(user_id);
    }

    #[derive(Deserialize)]
    struct GhEmail {
        email: String,
        verified: bool,
    }
    let emails: Vec<GhEmail> = get("/user/emails")
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(upstream)?
        .json()
        .await
        .map_err(upstream)?;
    let verified: Vec<String> = emails
        .into_iter()
        .filter(|e| e.verified)
        .map(|e| validate::normalize_email(&e.email))
        .collect();
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, email FROM identity.users
          WHERE email = ANY($1) AND (operator OR customer) AND status = 'active'
          ORDER BY created_at LIMIT 1",
    )
    .bind(&verified)
    .fetch_optional(&s.db)
    .await?;
    let Some((user_id, email)) = found else {
        let ask = if s.hosted {
            "or ask for early access with that email"
        } else {
            "or ask a super admin to add you with that email"
        };
        return Err(Error::forbidden(format!(
            "No Floor account has a verified email of the GitHub account {}. Sign in another way, \
             {ask}",
            me.login
        )));
    };
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO identity.external_accounts (provider, subject, user_id, login, last_used_at)
         VALUES ('github', $1, $2, $3, now())",
    )
    .bind(&subject)
    .bind(user_id)
    .bind(&me.login)
    .execute(&mut *tx)
    .await?;
    events::record(
        &mut tx,
        user_id,
        "github_linked",
        &format!("GitHub account {}", me.login),
        &email,
    )
    .await?;
    tx.commit().await?;
    Ok(user_id)
}

#[derive(Deserialize)]
struct GithubFinish {
    code: String,
}

async fn github_finish(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<GithubFinish>,
) -> Response {
    signed_in(
        async {
            throttle_address(&s, &headers).await?;
            let Some((Some(user_id), data)) =
                take_state(&s, "github_done", body.code.as_bytes()).await?
            else {
                return Err(Error::not_found("that GitHub sign-in expired; try again"));
            };
            let email = operator_email(&s, user_id).await?;
            let remember = data
                .get("remember")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res = open_session(
                &s,
                &headers,
                user_id,
                &email,
                "Floor console, with GitHub",
                remember,
            )
            .await?;
            Ok((email, res))
        }
        .await,
    )
}

/// Keep the trait object's type nameable for floord.
pub type SharedMailer = Arc<dyn Mailer>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_and_hostnames() {
        assert_eq!(origin_of("https://usefloor.dev/"), "https://usefloor.dev");
        assert_eq!(
            origin_of("http://127.0.0.1:8080/x"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(hostname("http://localhost:5173"), "localhost");
        assert_eq!(hostname("https://usefloor.dev"), "usefloor.dev");
        let c = SignInConfig::for_issuer("https://usefloor.dev");
        assert_eq!(c.rp_id, "usefloor.dev");
        assert_eq!(c.origins, ["https://usefloor.dev"]);
    }
}
