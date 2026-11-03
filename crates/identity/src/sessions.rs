//! Console sessions: opaque bearer tokens, 12 hours (or 30 days with "keep me signed in").

use floor_api::SessionInfo;
use floor_core::Result;
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::tokens;

const SHORT: Duration = Duration::hours(12);
const LONG: Duration = Duration::days(30);

pub struct NewSession {
    pub token: String,
    pub expires_at: OffsetDateTime,
}

pub async fn create(
    conn: &mut PgConnection,
    user_id: Uuid,
    remember: bool,
    user_agent: Option<&str>,
) -> Result<NewSession> {
    let token = tokens::generate(tokens::SESSION_PREFIX)?;
    let expires_at = OffsetDateTime::now_utc() + if remember { LONG } else { SHORT };
    sqlx::query(
        "INSERT INTO identity.sessions (id, user_id, token_hash, user_agent, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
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
}

/// Look up an unexpired session of an active user, and note that it was used (at most once a
/// minute, to keep writes down).
pub async fn authenticate(db: &PgPool, token: &str) -> Result<Option<SessionUser>> {
    let row: Option<(Uuid, Uuid, String, bool)> = sqlx::query_as(
        "UPDATE identity.sessions s
            SET last_seen_at = CASE WHEN s.last_seen_at < now() - interval '1 minute'
                                    THEN now() ELSE s.last_seen_at END
           FROM identity.users u
          WHERE s.token_hash = $1 AND s.expires_at > now()
            AND u.id = s.user_id AND u.status = 'active'
      RETURNING s.id, u.id, u.email, u.operator",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?;
    Ok(
        row.map(|(session_id, user_id, email, operator)| SessionUser {
            session_id,
            user_id,
            email,
            operator,
        }),
    )
}

pub async fn revoke(db: &PgPool, session_id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM identity.sessions WHERE id = $1")
        .bind(session_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn revoke_all(conn: &mut PgConnection, user_id: Uuid) -> Result<u64> {
    let done = sqlx::query("DELETE FROM identity.sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(conn)
        .await?;
    Ok(done.rows_affected())
}

pub async fn list(db: &PgPool, user_id: Uuid) -> Result<Vec<SessionInfo>> {
    let rows: Vec<(
        Uuid,
        Option<String>,
        OffsetDateTime,
        OffsetDateTime,
        OffsetDateTime,
    )> = sqlx::query_as(
        "SELECT id, user_agent, created_at, last_seen_at, expires_at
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
            |(id, user_agent, created_at, last_seen_at, expires_at)| SessionInfo {
                id,
                user_agent,
                created_at,
                last_seen_at,
                expires_at,
            },
        )
        .collect())
}
