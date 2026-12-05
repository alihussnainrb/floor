//! Sessions: opaque tokens, 12 hours (or 30 days with "keep me signed in").
//!
//! - `console` sessions are bearer tokens for the Floor console and CLI (operators only).
//! - `sso` sessions live in the hosted sign-in cookie, so a user signed in to one
//!   product isn't asked for their password again by the next.

use floor::api::SessionInfo;
use floor_core::Result;
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::tokens;

const SHORT: Duration = Duration::hours(12);
const LONG: Duration = Duration::days(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Console,
    Sso,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Sso => "sso",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Console => tokens::SESSION_PREFIX,
            Self::Sso => tokens::SSO_PREFIX,
        }
    }
}

pub struct NewSession {
    pub token: String,
    pub expires_at: OffsetDateTime,
}

pub async fn create(
    conn: &mut PgConnection,
    user_id: Uuid,
    kind: Kind,
    remember: bool,
    user_agent: Option<&str>,
) -> Result<NewSession> {
    let token = tokens::generate(kind.prefix())?;
    let expires_at = OffsetDateTime::now_utc() + if remember { LONG } else { SHORT };
    sqlx::query(
        "INSERT INTO identity.sessions (id, user_id, kind, token_hash, user_agent, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(kind.as_str())
    .bind(tokens::hash(&token))
    .bind(user_agent.map(|ua| ua.chars().take(200).collect::<String>()))
    .bind(expires_at)
    .execute(conn)
    .await?;
    Ok(NewSession { token, expires_at })
}

/// The account behind a valid session token.
#[derive(Debug, Clone)]
pub struct SessionUser {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub operator: bool,
    /// A customer: uses the console for their own team only.
    pub customer: bool,
    /// Their team, once onboarding made one, and whether it's active (not suspended).
    pub org_id: Option<Uuid>,
    pub org_active: bool,
    pub created_at: OffsetDateTime,
}

/// Look up an unexpired session of this kind for an active user, and note that it was used
/// (at most once a minute, to keep writes down).
pub async fn authenticate(db: &PgPool, token: &str, kind: Kind) -> Result<Option<SessionUser>> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        Uuid,
        Uuid,
        String,
        bool,
        bool,
        Option<Uuid>,
        bool,
        OffsetDateTime,
        bool,
    )> = sqlx::query_as(
        "SELECT s.id, u.id, u.email, u.operator, u.customer, u.org_id,
                COALESCE(o.status = 'active', false), s.created_at,
                s.last_seen_at < now() - interval '1 minute'
           FROM identity.sessions s JOIN identity.users u ON u.id = s.user_id
           LEFT JOIN identity.orgs o ON o.id = u.org_id
          WHERE s.token_hash = $1 AND s.kind = $2 AND s.expires_at > now()
            AND u.status = 'active'",
    )
    .bind(tokens::hash(token))
    .bind(kind.as_str())
    .fetch_optional(db)
    .await?;
    // A write only when last_seen_at is a minute old, not on every request.
    if let Some((id, .., true)) = &row {
        sqlx::query("UPDATE identity.sessions SET last_seen_at = now() WHERE id = $1")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(row.map(
        |(session_id, user_id, email, operator, customer, org_id, org_active, created_at, _)| {
            SessionUser {
                session_id,
                user_id,
                email,
                operator,
                customer,
                org_id,
                org_active,
                created_at,
            }
        },
    ))
}

pub async fn revoke(db: &PgPool, session_id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM identity.sessions WHERE id = $1")
        .bind(session_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Sign a user out everywhere: console and SSO sessions, and every product refresh token.
/// Access tokens already issued run out within 15 minutes.
pub async fn revoke_all(conn: &mut PgConnection, user_id: Uuid) -> Result<u64> {
    let done = sqlx::query("DELETE FROM identity.sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    let refresh = sqlx::query(
        "UPDATE identity.refresh_tokens SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL AND used_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .execute(&mut *conn)
    .await?;
    // Access tokens too: "sign out everywhere" (and a new password) means everywhere.
    let tokens = sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() + refresh.rows_affected() + tokens.rows_affected())
}

pub async fn list(db: &PgPool, user_id: Uuid) -> Result<Vec<SessionInfo>> {
    let rows: Vec<(
        Uuid,
        String,
        Option<String>,
        OffsetDateTime,
        OffsetDateTime,
        OffsetDateTime,
    )> = sqlx::query_as(
        "SELECT id, kind, user_agent, created_at, last_seen_at, expires_at
         FROM identity.sessions
         WHERE user_id = $1 AND expires_at > now()
         ORDER BY last_seen_at DESC",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, kind, user_agent, created_at, last_seen_at, expires_at)| SessionInfo {
                id,
                kind,
                user_agent,
                created_at,
                last_seen_at,
                expires_at,
            },
        )
        .collect())
}
