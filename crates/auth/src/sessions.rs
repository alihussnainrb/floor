//! Sessions: an access token (a Floor JWT the product's backend checks) and a refresh token that
//! rotates on every use. A refresh token used a second time means it was copied: the session
//! ends.

use floor::api::AuthSession;
use floor_core::{Error, Result};
use floor_identity::{keys, tokens};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::users::{self, Row};
use crate::{AuthState, Project};

/// Refresh tokens: `far_` and 32 random bytes.
pub const REFRESH_PREFIX: &str = "far_";

/// Where a session came from, for its row and the user's activity.
#[derive(Debug, Clone, Default)]
pub struct Client {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

/// Signs `user` in: a new session, its tokens, and the sign-in recorded.
pub async fn issue(
    s: &AuthState,
    project: &Project,
    user: &Row,
    method: &str,
    client: &Client,
) -> Result<AuthSession> {
    if user.status != "active" {
        return Err(Error::forbidden("this account is disabled"));
    }
    let settings = crate::settings::get(&s.db, project.id).await?;
    if settings.single_session {
        users::end_sessions(&s.db, user.id, None).await?;
    }
    let refresh = tokens::generate(REFRESH_PREFIX).map_err(Error::Internal)?;
    let session = Uuid::now_v7();
    let expires = OffsetDateTime::now_utc() + Duration::days(settings.session_days.into());
    sqlx::query(
        "INSERT INTO auth.sessions (id, project_id, user_id, refresh_hash, method, user_agent, ip, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(session)
    .bind(project.id)
    .bind(user.id)
    .bind(tokens::hash(&refresh))
    .bind(method)
    .bind(client.user_agent.as_deref().map(|u| u.chars().take(300).collect::<String>()))
    .bind(&client.ip)
    .bind(expires)
    .execute(&s.db)
    .await?;
    sqlx::query(
        "UPDATE auth.users SET last_sign_in_at = now(), last_method = $2, failed_attempts = 0,
                locked_until = NULL WHERE id = $1",
    )
    .bind(user.id)
    .bind(method)
    .execute(&s.db)
    .await?;
    crate::event(
        &s.db,
        project.id,
        Some(user.id),
        "sign_in",
        method,
        client.ip.as_deref(),
    )
    .await;
    let user = users::by_id(&s.db, project.id, user.id).await?;
    tokens_for(s, project, &user, session, refresh, settings.access_minutes).await
}

async fn tokens_for(
    s: &AuthState,
    project: &Project,
    user: &Row,
    session: Uuid,
    refresh: String,
    access_minutes: i32,
) -> Result<AuthSession> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let ttl = i64::from(access_minutes) * 60;
    let key = keys::active(&s.db, &s.secrets).await?;
    let access = keys::sign(
        &key,
        &json!({
            "iss": s.issuer, "sub": user.id, "aud": project.slug, "iat": now, "exp": now + ttl,
            "jti": Uuid::now_v7(), "project": project.slug, "org": user.org,
            "roles": user.role.iter().collect::<Vec<_>>(), "email": user.email,
            "name": user.name, "username": user.username, "phone": user.phone,
            "token_use": "access", "pool": "project", "sid": session,
        }),
    )?;
    Ok(AuthSession {
        access_token: access,
        token_type: "bearer".into(),
        expires_in: ttl,
        expires_at: now + ttl,
        refresh_token: refresh,
        user: user.user(),
    })
}

/// A new pair for a refresh token, which stops working.
pub async fn refresh(s: &AuthState, project: &Project, token: &str) -> Result<AuthSession> {
    let unauthorized = || Error::Unauthorized;
    if !token.starts_with(REFRESH_PREFIX) {
        return Err(unauthorized());
    }
    let hash = tokens::hash(token);
    let row: Option<(
        Uuid,
        Uuid,
        OffsetDateTime,
        OffsetDateTime,
        Option<OffsetDateTime>,
    )> = sqlx::query_as(
        "SELECT id, user_id, expires_at, last_used_at, revoked_at FROM auth.sessions
          WHERE project_id = $1 AND refresh_hash = $2",
    )
    .bind(project.id)
    .bind(&hash)
    .fetch_optional(&s.db)
    .await?;
    let Some((session, user_id, expires_at, last_used, revoked)) = row else {
        // The token before the current one: someone has a copy. End that session.
        let reused: Option<(Uuid, Uuid)> = sqlx::query_as(
            "UPDATE auth.sessions SET revoked_at = now()
              WHERE project_id = $1 AND previous_hash = $2 AND revoked_at IS NULL
          RETURNING id, user_id",
        )
        .bind(project.id)
        .bind(&hash)
        .fetch_optional(&s.db)
        .await?;
        if let Some((_, user)) = reused {
            tracing::warn!(project = %project.slug, %user, "a used refresh token came back; the session was ended");
            crate::event(
                &s.db,
                project.id,
                Some(user),
                "session_reused",
                "a refresh token was used twice; the session ended",
                None,
            )
            .await;
        }
        return Err(unauthorized());
    };
    let now = OffsetDateTime::now_utc();
    let settings = crate::settings::get(&s.db, project.id).await?;
    let idle = settings
        .idle_minutes
        .is_some_and(|m| last_used + Duration::minutes(m.into()) < now);
    if revoked.is_some() || expires_at <= now || idle {
        return Err(unauthorized());
    }
    let user = users::by_id(&s.db, project.id, user_id).await?;
    if user.status != "active" {
        return Err(unauthorized());
    }
    let next = tokens::generate(REFRESH_PREFIX).map_err(Error::Internal)?;
    let swapped = sqlx::query(
        "UPDATE auth.sessions SET previous_hash = refresh_hash, refresh_hash = $3, last_used_at = now()
          WHERE id = $1 AND refresh_hash = $2 AND revoked_at IS NULL",
    )
    .bind(session)
    .bind(&hash)
    .bind(tokens::hash(&next))
    .execute(&s.db)
    .await?;
    if swapped.rows_affected() == 0 {
        // Another refresh got there first with the same token.
        return Err(unauthorized());
    }
    tokens_for(s, project, &user, session, next, settings.access_minutes).await
}

/// The person behind an access token for this project, and their session.
pub async fn caller(s: &AuthState, project: &Project, bearer: &str) -> Result<(Row, Uuid)> {
    let claims: Value = keys::verify(&s.db, bearer, &s.issuer)
        .await
        .map_err(|_| Error::Unauthorized)?;
    if claims["pool"] != "project"
        || claims["token_use"] != "access"
        || claims["project"].as_str() != Some(project.slug.as_str())
    {
        return Err(Error::Unauthorized);
    }
    let user: Uuid = claims["sub"]
        .as_str()
        .and_then(|v| v.parse().ok())
        .ok_or(Error::Unauthorized)?;
    let session: Uuid = claims["sid"]
        .as_str()
        .and_then(|v| v.parse().ok())
        .ok_or(Error::Unauthorized)?;
    let live: Option<bool> = sqlx::query_scalar(
        "SELECT revoked_at IS NULL AND expires_at > now() FROM auth.sessions WHERE id = $1 AND user_id = $2",
    )
    .bind(session)
    .bind(user)
    .fetch_optional(&s.db)
    .await?;
    if live != Some(true) {
        return Err(Error::Unauthorized);
    }
    let row = users::by_id(&s.db, project.id, user)
        .await
        .map_err(|_| Error::Unauthorized)?;
    if row.status != "active" {
        return Err(Error::Unauthorized);
    }
    Ok((row, session))
}

pub async fn revoke(s: &AuthState, session: Uuid) -> Result<()> {
    sqlx::query("UPDATE auth.sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session)
        .execute(&s.db)
        .await?;
    Ok(())
}
