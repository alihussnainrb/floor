//! Signing the floor CLI in from a browser (the "device code" flow of RFC 8628, as `gh auth
//! login` does it). It works for everyone, passwords or not: super admins and customers alike.
//!
//! 1. `floor login` calls `POST /auth/cli/start` with the machine's name and gets a secret of
//!    its own (`device_code`), a short code to show (`user_code`) and the console page to open.
//! 2. The CLI opens `verification_uri_complete` (the console page with the code in it). The
//!    person, signed in to the console, sees which machine asked (`POST /auth/cli/info`) and the
//!    code to match against the terminal, then says yes or no (`POST /auth/cli/approve`). Nothing
//!    is signed in by opening the link: it takes that click. Without the code in the link (a
//!    terminal with no browser) they type it at `verification_uri`.
//! 3. The CLI polls `POST /auth/cli/poll` with its secret; once approved it gets an access token
//!    (`flp_…`, 90 days, listed with the person's other tokens), once.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::access_tokens::{self, CreateAccessToken, Scope};
use crate::auth::Principal;
use crate::{IdentityState, events, tokens};

/// How long a sign-in waits for its approval.
const MINUTES: i64 = 10;
/// How often the CLI should poll, in seconds.
const INTERVAL: u64 = 2;
/// How long the CLI's token lasts.
pub const TOKEN_DAYS: u32 = 90;
/// Sign-ins anyone may start per hour (starting needs no account), and per address.
const STARTS_PER_HOUR: i64 = 300;
const STARTS_PER_ADDRESS: u32 = 10;
/// Codes a signed-in person may try per 15 minutes.
const TRIES: u32 = 10;
/// Consonants only: no words, and nothing to confuse (as GitHub's device codes).
const ALPHABET: &[u8] = b"BCDFGHJKLMNPQRSTVWXZ";
const DEVICE_PREFIX: &str = "fld_";

pub fn public_router(state: IdentityState) -> Router {
    Router::new()
        .route("/auth/cli/start", post(start))
        .route("/auth/cli/poll", post(poll))
        .with_state(state)
}

/// For someone signed in to the console (a super admin or a customer), from a session.
pub fn router(state: IdentityState) -> Router {
    Router::new()
        .route("/auth/cli/info", post(info))
        .route("/auth/cli/approve", post(approve))
        .with_state(state)
}

#[derive(Deserialize)]
struct Start {
    #[serde(default)]
    host: String,
}

#[derive(Serialize)]
struct Started {
    device_code: String,
    /// As shown: `BKQT-MWZR`.
    user_code: String,
    /// The console page; the code is typed there.
    verification_uri: String,
    /// The same page with the code filled in, for the CLI to open in a browser.
    verification_uri_complete: String,
    expires_in: i64,
    interval: u64,
}

fn new_code() -> Result<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|e| Error::Internal(anyhow::anyhow!("os rng: {e}")))?;
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char)
        .collect())
}

fn shown(code: &str) -> String {
    format!("{}-{}", &code[..4], &code[4..])
}

/// What someone typed, as stored: letters only, upper case.
fn typed(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

async fn start(
    State(s): State<IdentityState>,
    headers: HeaderMap,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<Started>)> {
    if let Some(ip) = crate::http::client_address(&headers) {
        s.limiter
            .begin(&format!("cli-start:{ip}"), STARTS_PER_ADDRESS)
            .await?;
    }
    let host: String = body
        .host
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    let host = if host.is_empty() {
        "a computer".to_owned()
    } else {
        host
    };
    sqlx::query("DELETE FROM identity.cli_logins WHERE expires_at < now() - interval '1 day'")
        .execute(&s.db)
        .await?;
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM identity.cli_logins WHERE created_at > now() - interval '1 hour'",
    )
    .fetch_one(&s.db)
    .await?;
    if recent >= STARTS_PER_HOUR {
        return Err(Error::TooManyRequests(
            "too many CLI sign-ins right now; try again in a few minutes".into(),
        ));
    }
    let device = tokens::generate(DEVICE_PREFIX)?;
    // A clash of codes is unlikely (20^8); try again rather than fail.
    let mut code = new_code()?;
    for _ in 0..5 {
        let done = sqlx::query(
            "INSERT INTO identity.cli_logins (id, user_code, device_hash, host, expires_at)
             VALUES ($1, $2, $3, $4, now() + make_interval(mins => $5))
             ON CONFLICT (user_code) DO NOTHING",
        )
        .bind(Uuid::now_v7())
        .bind(&code)
        .bind(tokens::hash(&device))
        .bind(&host)
        .bind(MINUTES as i32)
        .execute(&s.db)
        .await?;
        if done.rows_affected() == 1 {
            let uri = format!("{}/cli", crate::signin::console_origin(&s, &headers));
            let user_code = shown(&code);
            return Ok((
                StatusCode::CREATED,
                Json(Started {
                    device_code: device,
                    verification_uri_complete: format!("{uri}?code={user_code}"),
                    user_code,
                    verification_uri: uri,
                    expires_in: MINUTES * 60,
                    interval: INTERVAL,
                }),
            ));
        }
        code = new_code()?;
    }
    Err(Error::Internal(anyhow::anyhow!(
        "couldn't find a free CLI sign-in code"
    )))
}

#[derive(Deserialize)]
struct Poll {
    device_code: String,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Polled {
    /// Not approved yet: poll again after `interval` seconds.
    Waiting {
        interval: u64,
    },
    Approved {
        token: String,
        email: String,
    },
}

async fn poll(State(s): State<IdentityState>, Json(body): Json<Poll>) -> Result<Json<Polled>> {
    type Row = (
        Uuid,
        Option<Uuid>,
        Option<OffsetDateTime>,
        Option<OffsetDateTime>,
        Option<OffsetDateTime>,
        bool,
        String,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, user_id, approved_at, denied_at, picked_up_at, expires_at < now(), host
           FROM identity.cli_logins WHERE device_hash = $1",
    )
    .bind(tokens::hash(&body.device_code))
    .fetch_optional(&s.db)
    .await?;
    let Some((id, user_id, approved, denied, picked_up, expired, host)) = row else {
        return Err(Error::not_found(
            "no such CLI sign-in; run `floor login` again",
        ));
    };
    if denied.is_some() {
        return Err(Error::forbidden(
            "the sign-in was turned down in the console",
        ));
    }
    if picked_up.is_some() {
        return Err(Error::conflict(
            "this sign-in already gave its token; run `floor login` again",
        ));
    }
    let (Some(_), Some(user_id)) = (approved, user_id) else {
        if expired {
            return Err(Error::conflict(
                "the sign-in ran out before anyone approved it; run `floor login` again",
            ));
        }
        return Ok(Json(Polled::Waiting { interval: INTERVAL }));
    };
    // Claim it first, so two polls at once can't both get a token.
    let claimed = sqlx::query(
        "UPDATE identity.cli_logins SET picked_up_at = now()
          WHERE id = $1 AND picked_up_at IS NULL",
    )
    .bind(id)
    .execute(&s.db)
    .await?
    .rows_affected();
    if claimed == 0 {
        return Err(Error::conflict(
            "this sign-in already gave its token; run `floor login` again",
        ));
    }
    let date = OffsetDateTime::now_utc().date();
    let made = access_tokens::create(
        &s.db,
        user_id,
        CreateAccessToken {
            name: format!("floor CLI on {host} ({date})")
                .chars()
                .take(80)
                .collect(),
            scope: Scope::Write,
            areas: None,
            projects: None,
            expires_in_days: Some(TOKEN_DAYS),
        },
    )
    .await?;
    events::record_pool(
        &s.db,
        user_id,
        "token_created",
        &format!("{} ({}, write)", made.token.name, made.token.prefix),
        &made.token.email,
    )
    .await;
    Ok(Json(Polled::Approved {
        token: made.secret,
        email: made.token.email,
    }))
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

#[derive(Serialize)]
struct Info {
    user_code: String,
    host: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

/// The person approving: a super admin or customer, from a console session (a token can't
/// make more tokens).
fn who(p: &Principal) -> Result<(Uuid, String)> {
    match p {
        Principal::Operator {
            superuser: true, ..
        } => Err(Error::forbidden(
            "`floor login` is for console accounts; super users make a token in the admin panel",
        )),
        Principal::Operator {
            user_id,
            email,
            via_token: false,
            ..
        }
        | Principal::Member {
            user_id,
            email,
            via_token: false,
            ..
        } => Ok((*user_id, email.clone())),
        _ => Err(Error::forbidden(
            "sign in to the console with your own account to sign the CLI in",
        )),
    }
}

/// A waiting sign-in by its code, counting the try.
async fn waiting(s: &IdentityState, user_id: Uuid, code: &str) -> Result<(Uuid, Info)> {
    let key = format!("cli-code:{user_id}");
    s.limiter.begin(&key, TRIES).await?;
    let code = typed(code);
    let row: Option<(Uuid, String, String, OffsetDateTime, OffsetDateTime)> = sqlx::query_as(
        "SELECT id, user_code, host, created_at, expires_at FROM identity.cli_logins
          WHERE user_code = $1 AND expires_at > now()
            AND approved_at IS NULL AND denied_at IS NULL",
    )
    .bind(&code)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, user_code, host, created_at, expires_at)) = row else {
        return Err(Error::not_found(
            "no CLI sign-in is waiting with that code; check it, or run `floor login` again",
        ));
    };
    s.limiter.release(&key).await;
    Ok((
        id,
        Info {
            user_code: shown(&user_code),
            host,
            created_at,
            expires_at,
        },
    ))
}

async fn info(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<Code>,
) -> Result<Json<Info>> {
    let (user_id, _) = who(&p)?;
    Ok(Json(waiting(&s, user_id, &body.code).await?.1))
}

#[derive(Deserialize)]
struct Approve {
    code: String,
    /// False turns it down.
    #[serde(default = "yes")]
    approve: bool,
}

fn yes() -> bool {
    true
}

async fn approve(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<Approve>,
) -> Result<StatusCode> {
    let (user_id, email) = who(&p)?;
    let (id, info) = waiting(&s, user_id, &body.code).await?;
    let done = if body.approve {
        sqlx::query(
            "UPDATE identity.cli_logins SET approved_at = now(), user_id = $2
              WHERE id = $1 AND approved_at IS NULL AND denied_at IS NULL",
        )
    } else {
        sqlx::query(
            "UPDATE identity.cli_logins SET denied_at = now(), user_id = $2
              WHERE id = $1 AND approved_at IS NULL AND denied_at IS NULL",
        )
    }
    .bind(id)
    .bind(user_id)
    .execute(&s.db)
    .await?
    .rows_affected();
    if done == 0 {
        return Err(Error::conflict("someone answered this sign-in already"));
    }
    if body.approve {
        events::record_pool(&s.db, user_id, "cli_approved", &info.host, &email).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_read_back_however_typed() {
        let code = new_code().unwrap();
        assert_eq!(code.len(), 8);
        assert!(code.bytes().all(|b| ALPHABET.contains(&b)));
        assert_eq!(typed(&shown(&code)), code);
        assert_eq!(typed(" bkqt-mwzr "), "BKQTMWZR");
    }
}
