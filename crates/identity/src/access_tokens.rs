//! Personal access tokens (`flp_…`): an operator's long-lived token for scripts, CI and AI
//! tools (MCP). Only a SHA-256 is kept. A `read` token may only read; a `write` token may do
//! what its operator can.

use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::tokens;

pub const PREFIX: &str = "flp_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Read,
    Write,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AccessToken {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub name: String,
    /// The first characters, to tell tokens apart: `flp_AbCd…`.
    pub prefix: String,
    pub scope: Scope,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, Deserialize)]
pub struct CreateAccessToken {
    pub name: String,
    pub scope: Scope,
    /// Days until it stops; none for a token that never expires.
    pub expires_in_days: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct NewAccessToken {
    pub token: AccessToken,
    /// Shown once.
    pub secret: String,
}

/// The operator behind a working token.
#[derive(Debug, Clone)]
pub struct TokenUser {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub operator: bool,
    pub scope: Scope,
}

type Row = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
);

const COLUMNS: &str = "t.id, t.user_id, u.email, t.name, t.prefix, t.scope, t.created_at, \
    t.last_used_at, t.expires_at, t.revoked_at";

fn from_row(r: Row) -> AccessToken {
    AccessToken {
        id: r.0,
        user_id: r.1,
        email: r.2,
        name: r.3,
        prefix: r.4,
        scope: if r.5 == "write" {
            Scope::Write
        } else {
            Scope::Read
        },
        created_at: r.6,
        last_used_at: r.7,
        expires_at: r.8,
        revoked_at: r.9,
    }
}

pub async fn create(db: &PgPool, user_id: Uuid, req: CreateAccessToken) -> Result<NewAccessToken> {
    create_for(db, user_id, req, None).await
}

/// A token, made by an AI tool's sign-in (`client`) or by hand.
pub(crate) async fn create_for(
    db: &PgPool,
    user_id: Uuid,
    req: CreateAccessToken,
    client: Option<Uuid>,
) -> Result<NewAccessToken> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("a token's name is 1 to 80 characters"));
    }
    let expires_at = match req.expires_in_days {
        Some(0) => return Err(Error::invalid("a token lasts at least a day")),
        Some(d) if d > 3650 => return Err(Error::invalid("a token lasts at most 3650 days")),
        Some(d) => Some(OffsetDateTime::now_utc() + Duration::days(i64::from(d))),
        None => None,
    };
    let secret = tokens::generate(PREFIX)?;
    let prefix = format!("{}…", &secret[..PREFIX.len() + 6]);
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.access_tokens
             (id, user_id, name, prefix, token_hash, scope, expires_at, client_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(user_id)
    .bind(name)
    .bind(&prefix)
    .bind(tokens::hash(&secret))
    .bind(req.scope.as_str())
    .bind(expires_at)
    .bind(client)
    .execute(db)
    .await?;
    let token = get(db, id).await?;
    Ok(NewAccessToken { token, secret })
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<AccessToken> {
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
          WHERE t.id = $1"
    )))
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.map(from_row)
        .ok_or_else(|| Error::not_found(format!("access token {id}")))
}

/// Every token (operators see each other's, to revoke a leaked one), newest first.
pub async fn list(db: &PgPool, user_id: Option<Uuid>) -> Result<Vec<AccessToken>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
          WHERE ($1::uuid IS NULL OR t.user_id = $1)
          ORDER BY t.revoked_at IS NOT NULL, t.created_at DESC"
    )))
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn revoke(db: &PgPool, id: Uuid) -> Result<AccessToken> {
    let done = sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = coalesce(revoked_at, now()) WHERE id = $1",
    )
    .bind(id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("access token {id}")));
    }
    get(db, id).await
}

/// The operator behind a working token, noting that it was used (at most once a minute).
pub async fn authenticate(db: &PgPool, secret: &str) -> Result<Option<TokenUser>> {
    let row: Option<(Uuid, Uuid, String, bool, String, bool)> = sqlx::query_as(
        "SELECT t.id, u.id, u.email, u.operator, t.scope,
                t.last_used_at IS NULL OR t.last_used_at < now() - interval '1 minute'
           FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
          WHERE t.token_hash = $1 AND t.revoked_at IS NULL
            AND (t.expires_at IS NULL OR t.expires_at > now())
            AND u.status = 'active'",
    )
    .bind(tokens::hash(secret))
    .fetch_optional(db)
    .await?;
    // Noted at most once a minute: no row write (and lock) on every request.
    if let Some((id, .., true)) = &row {
        sqlx::query(
            "UPDATE identity.access_tokens SET last_used_at = now()
             WHERE id = $1 AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
        )
        .bind(id)
        .execute(db)
        .await?;
    }
    let row = row.map(|(a, b, c, d, e, _)| (a, b, c, d, e));
    Ok(row.map(|(id, user_id, email, operator, scope)| TokenUser {
        id,
        user_id,
        email,
        operator,
        scope: if scope == "write" {
            Scope::Write
        } else {
            Scope::Read
        },
    }))
}
