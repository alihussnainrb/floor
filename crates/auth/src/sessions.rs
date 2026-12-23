//! Sessions: an access token (a Floor JWT the product's backend checks) and a refresh token that
//! rotates on every use. A refresh token used a second time means it was copied, and the session
//! ends, unless it's right after the first: that's two tabs, or an answer that got lost.

use floor::api::{AuthAccessToken, AuthOrgSettings, AuthSession};
use floor_core::{Error, Result, crypto::Sealed};
use floor_identity::{keys, tokens};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::orgs::{self, Active};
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
    // Someone at a verified domain is invited to its organization (they accept in the app).
    if let Err(e) = orgs::auto_invite(
        &s.db,
        project.id,
        &settings.orgs,
        settings.invite_days,
        &user,
    )
    .await
    {
        tracing::warn!(project = %project.slug, error = %e, "domain invitations failed");
    }
    // The session starts in the organization they used last, or their only one.
    let active = orgs::pick(&s.db, project.id, &settings.orgs, user.id).await?;
    if let Some(a) = &active {
        sqlx::query("UPDATE auth.sessions SET org_id = $2 WHERE id = $1")
            .bind(session)
            .bind(a.id)
            .execute(&s.db)
            .await?;
    }
    let (access, ttl, exp) = access_token(
        s,
        project,
        &user,
        session,
        &settings.orgs,
        active.as_ref(),
        settings.access_minutes,
    )
    .await?;
    Ok(AuthSession {
        access_token: access,
        token_type: "bearer".into(),
        expires_in: ttl,
        expires_at: exp,
        refresh_token: refresh,
        user: user.user(),
    })
}

/// The claims of an access token. With organizations on, `org` is the active organization's
/// slug, beside `org_id`, `org_role` and `org_permissions`; with them off it's the person's
/// `org` as before.
#[allow(clippy::too_many_arguments)]
pub fn claims(
    issuer: &str,
    project: &Project,
    user: &Row,
    session: Uuid,
    orgs: &AuthOrgSettings,
    active: Option<&Active>,
    now: i64,
    ttl: i64,
) -> Value {
    let mut c = json!({
        "iss": issuer, "sub": user.id, "aud": project.slug, "iat": now, "exp": now + ttl,
        "jti": Uuid::now_v7(), "project": project.slug, "org": user.org,
        "roles": user.role.iter().collect::<Vec<_>>(), "email": user.email,
        "name": user.name, "username": user.username, "phone": user.phone,
        "email_verified": user.email_confirmed_at.is_some(),
        "phone_number_verified": user.phone_confirmed_at.is_some(),
        "token_use": "access", "pool": "project", "sid": session,
    });
    if orgs.on {
        c["org"] = json!(active.map(|a| &a.slug));
        if let Some(a) = active {
            c["org_id"] = json!(a.id);
            c["org_role"] = json!(a.role);
            c["org_permissions"] = json!(a.permissions);
        } else if orgs.required {
            c["pending"] = json!("choose_org");
        }
    }
    c
}

/// A signed access token: (token, seconds it lasts, when it ends in unix seconds).
async fn access_token(
    s: &AuthState,
    project: &Project,
    user: &Row,
    session: Uuid,
    orgs: &AuthOrgSettings,
    active: Option<&Active>,
    access_minutes: i32,
) -> Result<(String, i64, i64)> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let ttl = i64::from(access_minutes) * 60;
    let key = keys::active(&s.db, &s.secrets).await?;
    let access = keys::sign(
        &key,
        &claims(&s.issuer, project, user, session, orgs, active, now, ttl),
    )?;
    Ok((access, ttl, now + ttl))
}

/// Switches the session to `org` (`None`: no organization) and answers a new access token for
/// it. The refresh token stays as it is; the next refresh keeps the choice.
pub async fn switch_org(
    s: &AuthState,
    project: &Project,
    user: &Row,
    session: Uuid,
    org: Option<&str>,
) -> Result<AuthAccessToken> {
    let settings = crate::settings::get(&s.db, project.id).await?;
    if !settings.orgs.on {
        return Err(orgs::off());
    }
    let org = match org {
        Some(o) => Some(orgs::org(&s.db, project.id, o).await?.id),
        None => None,
    };
    let active = orgs::set_active(&s.db, project.id, session, user.id, org).await?;
    let (access, ttl, exp) = access_token(
        s,
        project,
        user,
        session,
        &settings.orgs,
        active.as_ref(),
        settings.access_minutes,
    )
    .await?;
    let membership = match &active {
        Some(a) => orgs::membership(&s.db, project.id, a.id, user.id, false).await?,
        None => None,
    };
    Ok(AuthAccessToken {
        access_token: access,
        token_type: "bearer".into(),
        expires_in: ttl,
        expires_at: exp,
        org: membership,
    })
}

/// How long the refresh token before the current one still gets an answer.
const REFRESH_GRACE: Duration = Duration::seconds(30);

/// A session found by a refresh token: its current one, or the one before it.
#[derive(sqlx::FromRow)]
struct Held {
    id: Uuid,
    user_id: Uuid,
    expires_at: OffsetDateTime,
    last_used_at: OffsetDateTime,
    revoked_at: Option<OffsetDateTime>,
    /// The token is the current one.
    current: bool,
    rotated_at: Option<OffsetDateTime>,
    refresh_sealed: Option<Vec<u8>>,
    refresh_key_id: Option<i16>,
}

async fn held_by(s: &AuthState, project: Uuid, hash: &[u8]) -> Result<Held> {
    let held: Option<Held> = sqlx::query_as(
        "SELECT id, user_id, expires_at, last_used_at, revoked_at, refresh_hash = $2 AS current,
                rotated_at, refresh_sealed, refresh_key_id
           FROM auth.sessions
          WHERE project_id = $1 AND (refresh_hash = $2 OR previous_hash = $2)",
    )
    .bind(project)
    .bind(hash)
    .fetch_optional(&s.db)
    .await?;
    held.filter(|h| h.revoked_at.is_none())
        .ok_or(Error::Unauthorized)
}

fn sealed_as(session: Uuid) -> String {
    format!("auth-refresh:{session}")
}

/// Makes the session's next refresh token, unless another refresh with the same one was first.
async fn rotate(
    s: &AuthState,
    project: &Project,
    held: &Held,
    hash: &[u8],
) -> Result<Option<String>> {
    let next = tokens::generate(REFRESH_PREFIX).map_err(Error::Internal)?;
    let sealed = s
        .secrets
        .seal(project.id, &sealed_as(held.id), next.as_bytes())?;
    let swapped = sqlx::query(
        "UPDATE auth.sessions
            SET previous_hash = refresh_hash, refresh_hash = $3, last_used_at = now(),
                rotated_at = now(), refresh_sealed = $4, refresh_key_id = $5
          WHERE id = $1 AND refresh_hash = $2 AND revoked_at IS NULL",
    )
    .bind(held.id)
    .bind(hash)
    .bind(tokens::hash(&next))
    .bind(sealed.bytes)
    .bind(sealed.key_id)
    .execute(&s.db)
    .await?;
    Ok((swapped.rows_affected() == 1).then_some(next))
}

/// The token before the current one came back. Within [`REFRESH_GRACE`] that's another tab, or
/// an answer that got lost, and it gets the current one too. Later, someone has a copy: the
/// session ends.
async fn answer_again(s: &AuthState, project: &Project, held: &Held) -> Result<String> {
    let fresh = held
        .rotated_at
        .is_some_and(|at| at + REFRESH_GRACE > OffsetDateTime::now_utc());
    if let (true, Some(bytes), Some(key_id)) = (fresh, &held.refresh_sealed, held.refresh_key_id) {
        let sealed = Sealed {
            key_id,
            bytes: bytes.clone(),
        };
        let token = s.secrets.open(project.id, &sealed_as(held.id), &sealed)?;
        return String::from_utf8(token).map_err(|e| Error::Internal(e.into()));
    }
    let ended = sqlx::query(
        "UPDATE auth.sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(held.id)
    .execute(&s.db)
    .await?;
    if ended.rows_affected() == 1 {
        tracing::warn!(project = %project.slug, user = %held.user_id, "a used refresh token came back; the session was ended");
        crate::event(
            &s.db,
            project.id,
            Some(held.user_id),
            "session_reused",
            "a refresh token was used twice; the session ended",
            None,
        )
        .await;
    }
    Err(Error::Unauthorized)
}

/// A new pair for a refresh token, which stops working (after [`REFRESH_GRACE`]).
pub async fn refresh(s: &AuthState, project: &Project, token: &str) -> Result<AuthSession> {
    let unauthorized = || Error::Unauthorized;
    if !token.starts_with(REFRESH_PREFIX) {
        return Err(unauthorized());
    }
    let hash = tokens::hash(token);
    let mut held = held_by(s, project.id, &hash).await?;
    let now = OffsetDateTime::now_utc();
    let settings = crate::settings::get(&s.db, project.id).await?;
    let idle = settings
        .idle_minutes
        .is_some_and(|m| held.last_used_at + Duration::minutes(m.into()) < now);
    if held.current && (held.expires_at <= now || idle) {
        return Err(unauthorized());
    }
    let user = users::by_id(&s.db, project.id, held.user_id).await?;
    if user.status != "active" {
        return Err(unauthorized());
    }
    let mut next = None;
    if held.current {
        next = rotate(s, project, &held, &hash).await?;
        if next.is_none() {
            // Another refresh with this token was first, so it's the one before by now.
            held = held_by(s, project.id, &hash).await?;
        }
    }
    let next = match next {
        Some(next) => next,
        None => answer_again(s, project, &held).await?,
    };
    let session = held.id;
    let active = orgs::current(&s.db, project.id, &settings.orgs, session, user.id).await?;
    let (access, ttl, exp) = access_token(
        s,
        project,
        &user,
        session,
        &settings.orgs,
        active.as_ref(),
        settings.access_minutes,
    )
    .await?;
    Ok(AuthSession {
        access_token: access,
        token_type: "bearer".into(),
        expires_in: ttl,
        expires_at: exp,
        refresh_token: next,
        user: user.user(),
    })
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

/// An access token's claims with the person's role and organization as they are now: something
/// that stays open for longer than one request asks again. A token of a Floor account comes back
/// as it is. `None` once the session or the account has ended.
pub async fn standing(db: &PgPool, mut claims: Value) -> Result<Option<Value>> {
    if claims["pool"] != "project" {
        return Ok(Some(claims));
    }
    let id = |k: &str| claims[k].as_str().and_then(|v| v.parse::<Uuid>().ok());
    let (Some(user), Some(session)) = (id("sub"), id("sid")) else {
        return Ok(None);
    };
    let org = id("org_id");
    let row: Option<(Uuid, Option<String>)> = sqlx::query_as(
        "SELECT u.project_id, u.role
           FROM auth.users u JOIN auth.sessions s ON s.user_id = u.id
          WHERE u.id = $1 AND s.id = $2 AND u.status = 'active'
            AND s.revoked_at IS NULL AND s.expires_at > now()",
    )
    .bind(user)
    .bind(session)
    .fetch_optional(db)
    .await?;
    let Some((project, role)) = row else {
        return Ok(None);
    };
    claims["roles"] = json!(role.iter().collect::<Vec<_>>());
    if let Some(org) = org {
        let active = orgs::active_of(db, project, org, user).await?;
        claims["org"] = json!(active.as_ref().map(|a| &a.slug));
        claims["org_id"] = json!(active.as_ref().map(|a| a.id));
        claims["org_role"] = json!(active.as_ref().map(|a| &a.role));
        claims["org_permissions"] = json!(active.map(|a| a.permissions).unwrap_or_default());
    }
    Ok(Some(claims))
}

pub async fn revoke(s: &AuthState, session: Uuid) -> Result<()> {
    sqlx::query("UPDATE auth.sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session)
        .execute(&s.db)
        .await?;
    Ok(())
}
