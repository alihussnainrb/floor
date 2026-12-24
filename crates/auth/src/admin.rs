//! The console's side: a project's users, Auth settings, keys and redirect URLs, and what
//! happened. Under `/v1/projects/{slug}/auth/…`, for operators.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{
    AuthEvent, AuthKeys, AuthSettings, AuthStats, AuthUser, AuthUserStatus, AuthUsers,
    CreateAuthUser, CreatedAuthUser, Recover, RedirectUrl, SetRedirectUrls, UpdateAuthUser,
};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{AuthState, Project, flows, users};

pub fn operator_router(s: AuthState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/auth/settings",
            get(get_settings).put(put_settings),
        )
        .route(
            "/projects/{slug}/auth/users",
            get(list_users).post(create_user),
        )
        .route(
            "/projects/{slug}/auth/users/{id}",
            get(get_user).patch(update_user).delete(delete_user),
        )
        .route(
            "/projects/{slug}/auth/users/{id}/sessions/end",
            post(end_sessions),
        )
        .route("/projects/{slug}/auth/users/{id}/reset", post(send_reset))
        .route("/projects/{slug}/auth/stats", get(stats))
        .route("/projects/{slug}/auth/keys", get(keys))
        .route("/projects/{slug}/auth/keys/roll", post(roll_key))
        .route(
            "/projects/{slug}/auth/redirect-urls",
            put(set_redirect_urls),
        )
        .route("/projects/{slug}/auth/events", get(events))
        .merge(crate::org_admin::routes())
        .with_state(s)
}

/// The project's publishable key, if anyone has asked for it yet.
pub(crate) async fn made_key(db: &PgPool, project: &Project) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT key FROM auth.publishable_keys WHERE project_id = $1")
            .bind(project.id)
            .fetch_optional(db)
            .await?,
    )
}

/// The project's publishable key, made the first time it's asked for.
pub async fn publishable_key(db: &PgPool, project: &Project) -> Result<String> {
    if let Some(k) = made_key(db, project).await? {
        return Ok(k);
    }
    let key = new_key(&project.slug)?;
    sqlx::query("INSERT INTO auth.publishable_keys (project_id, key) VALUES ($1, $2) ON CONFLICT (project_id) DO NOTHING")
        .bind(project.id)
        .bind(&key)
        .execute(db)
        .await?;
    Ok(
        sqlx::query_scalar("SELECT key FROM auth.publishable_keys WHERE project_id = $1")
            .bind(project.id)
            .fetch_one(db)
            .await?,
    )
}

fn new_key(slug: &str) -> Result<String> {
    let t = floor_identity::tokens::generate("").map_err(Error::Internal)?;
    Ok(format!("pk_{slug}_{}", &t[..26]))
}

async fn get_settings(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
) -> Result<Json<AuthSettings>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(crate::settings::get(&s.db, p.id).await?))
}

async fn put_settings(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(body): Json<AuthSettings>,
) -> Result<Json<AuthSettings>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(
        crate::settings::put(&s.db, p.id, body, &who.actor()).await?,
    ))
}

#[derive(Deserialize)]
struct UsersQuery {
    status: Option<String>,
    q: Option<String>,
    role: Option<String>,
    org_role: Option<String>,
    before: Option<String>,
    limit: Option<i64>,
}

async fn list_users(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<UsersQuery>,
) -> Result<Json<AuthUsers>> {
    let p = crate::project(&s.db, &slug).await?;
    if let Some(st) = &q.status
        && !["invited", "active", "disabled"].contains(&st.as_str())
    {
        return Err(Error::invalid("status is invited, active or disabled"));
    }
    Ok(Json(
        users::list(
            &s.db,
            p.id,
            users::UserFilter {
                status: q.status.as_deref(),
                q: q.q.as_deref(),
                role: q.role.as_deref(),
                org_role: q.org_role.as_deref(),
            },
            q.before.as_deref(),
            q.limit.unwrap_or(50),
        )
        .await?,
    ))
}

async fn create_user(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(body): Json<CreateAuthUser>,
) -> Result<(StatusCode, Json<CreatedAuthUser>)> {
    let p = crate::project(&s.db, &slug).await?;
    Ok((
        StatusCode::CREATED,
        Json(flows::create(&s, &p, body, &who.actor()).await?),
    ))
}

async fn get_user(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<AuthUser>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(users::by_id(&s.db, p.id, id).await?.full()))
}

/// Changes a user; disabling ends their sessions.
pub async fn update(
    s: &AuthState,
    p: &Project,
    id: Uuid,
    body: UpdateAuthUser,
    actor: &str,
) -> Result<AuthUser> {
    let before = users::by_id(&s.db, p.id, id).await?;
    if let Some(Some(role)) = &body.role {
        users::check_role(&s.db, p.id, role).await?;
    }
    let status = match body.status {
        None => None,
        Some(AuthUserStatus::Active) if before.status == "invited" => {
            return Err(Error::conflict(
                "an invited person becomes active by using their invite link",
            ));
        }
        Some(AuthUserStatus::Active) => Some("active"),
        Some(AuthUserStatus::Disabled) => Some("disabled"),
        Some(AuthUserStatus::Invited) => {
            return Err(Error::invalid("status can be set to active or disabled"));
        }
    };
    let name = body.name.as_deref().map(users::name).transpose()?;
    let org = match &body.org {
        Some(Some(o)) => Some(Some(users::org(o)?)),
        Some(None) => Some(None),
        None => None,
    };
    let hash = match body.password.as_deref().filter(|p| !p.is_empty()) {
        Some(pw) => {
            let settings = crate::settings::get(&s.db, p.id).await?;
            let min = settings.methods.email_password.min_length as usize;
            if pw.chars().count() < min {
                return Err(Error::invalid(format!(
                    "a password is at least {min} characters"
                )));
            }
            Some(floor_identity::password::hash_blocking(pw.to_owned()).await?)
        }
        None => None,
    };
    for m in [
        &body.public_metadata,
        &body.private_metadata,
        &body.unsafe_metadata,
    ]
    .into_iter()
    .flatten()
    {
        crate::orgs::metadata(m)?;
    }
    sqlx::query(
        "UPDATE auth.users SET
            name = coalesce($3, name),
            role = CASE WHEN $4 THEN $5 ELSE role END,
            granted_role = CASE WHEN NOT $4 THEN granted_role END,
            granted_org = CASE WHEN NOT $4 THEN granted_org END,
            org = CASE WHEN $6 THEN $7 ELSE org END,
            status = coalesce($8, status),
            password_hash = coalesce($9, password_hash),
            locked_until = CASE WHEN $9 IS NOT NULL THEN NULL ELSE locked_until END,
            public_metadata = coalesce($10, public_metadata),
            private_metadata = coalesce($11, private_metadata),
            unsafe_metadata = coalesce($12, unsafe_metadata),
            updated_at = now()
          WHERE project_id = $1 AND id = $2",
    )
    .bind(p.id)
    .bind(id)
    .bind(name)
    .bind(body.role.is_some())
    .bind(body.role.clone().flatten())
    .bind(org.is_some())
    .bind(org.flatten())
    .bind(status)
    .bind(hash.as_ref())
    .bind(body.public_metadata.clone().map(sqlx::types::Json))
    .bind(body.private_metadata.clone().map(sqlx::types::Json))
    .bind(body.unsafe_metadata.clone().map(sqlx::types::Json))
    .execute(&s.db)
    .await?;
    // Taking the role away ends their sessions too: their access tokens carry it.
    if status == Some("disabled") || hash.is_some() || matches!(body.role, Some(None)) {
        users::end_sessions(&s.db, id, None).await?;
    }
    if let Some(role) = &body.role {
        crate::event(
            &s.db,
            p.id,
            Some(id),
            "role_changed",
            role.as_deref().unwrap_or("none"),
            None,
        )
        .await;
    }
    if let Some(st) = status
        && st != before.status
    {
        crate::event(&s.db, p.id, Some(id), st, actor, None).await;
    }
    Ok(users::by_id(&s.db, p.id, id).await?.full())
}

async fn update_user(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    Json(body): Json<UpdateAuthUser>,
) -> Result<Json<AuthUser>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(update(&s, &p, id, body, &who.actor()).await?))
}

async fn delete_user(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    let p = crate::project(&s.db, &slug).await?;
    let done = sqlx::query("DELETE FROM auth.users WHERE project_id = $1 AND id = $2")
        .bind(p.id)
        .bind(id)
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such user"));
    }
    tracing::info!(project = %slug, user = %id, actor = %who.actor(), "auth user deleted");
    Ok(StatusCode::NO_CONTENT)
}

async fn end_sessions(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let p = crate::project(&s.db, &slug).await?;
    users::by_id(&s.db, p.id, id).await?;
    users::end_sessions(&s.db, id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_reset(
    State(s): State<AuthState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let p = crate::project(&s.db, &slug).await?;
    let u = users::by_id(&s.db, p.id, id).await?;
    let email = u
        .email
        .ok_or_else(|| Error::invalid("this user has no email to send a reset to"))?;
    flows::recover(
        &s,
        &p,
        Recover {
            email,
            redirect_to: None,
        },
        &crate::sessions::Client::default(),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn stats(State(s): State<AuthState>, Path(slug): Path<String>) -> Result<Json<AuthStats>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(users::stats(&s.db, p.id).await?))
}

async fn keys_of(s: &AuthState, p: &Project) -> Result<AuthKeys> {
    let urls: Vec<(String, String)> = sqlx::query_as(
        "SELECT url, note FROM auth.redirect_urls WHERE project_id = $1 ORDER BY created_at, url",
    )
    .bind(p.id)
    .fetch_all(&s.db)
    .await?;
    Ok(AuthKeys {
        auth_url: s.auth_url(p).await?,
        publishable_key: publishable_key(&s.db, p).await?,
        redirect_urls: urls
            .into_iter()
            .map(|(url, note)| RedirectUrl { url, note })
            .collect(),
    })
}

async fn keys(State(s): State<AuthState>, Path(slug): Path<String>) -> Result<Json<AuthKeys>> {
    let p = crate::project(&s.db, &slug).await?;
    Ok(Json(keys_of(&s, &p).await?))
}

/// A new publishable key; the old one stops working at once.
async fn roll_key(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
) -> Result<Json<AuthKeys>> {
    let p = crate::project(&s.db, &slug).await?;
    sqlx::query(
        "INSERT INTO auth.publishable_keys (project_id, key) VALUES ($1, $2)
         ON CONFLICT (project_id) DO UPDATE SET key = EXCLUDED.key, created_at = now()",
    )
    .bind(p.id)
    .bind(new_key(&p.slug)?)
    .execute(&s.db)
    .await?;
    tracing::info!(project = %slug, actor = %who.actor(), "publishable key rolled");
    Ok(Json(keys_of(&s, &p).await?))
}

fn check_url(u: &str) -> Result<()> {
    let prefix = u.strip_suffix('*').unwrap_or(u);
    let scheme_ok = prefix.starts_with("https://")
        || prefix.starts_with("http://localhost")
        || prefix.starts_with("http://127.0.0.1")
        || prefix.split_once("://").is_some_and(|(scheme, _)| {
            // An app's own scheme: sac://auth.
            !scheme.is_empty()
                && scheme.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '.' | '-')
                })
                && scheme != "http"
                && scheme != "javascript"
                && scheme != "data"
        });
    if !scheme_ok || u.len() > 500 || u.chars().any(char::is_whitespace) {
        return Err(Error::invalid(format!(
            "{u:?} isn't a redirect URL: https://…, http://localhost…, or an app's own scheme (sac://…)"
        )));
    }
    if prefix.matches("://").count() == 1
        && prefix
            .split_once("://")
            .is_some_and(|(_, rest)| rest.is_empty())
    {
        return Err(Error::invalid(format!(
            "{u:?} needs a host after the scheme"
        )));
    }
    Ok(())
}

async fn set_redirect_urls(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(body): Json<SetRedirectUrls>,
) -> Result<Json<AuthKeys>> {
    let p = crate::project(&s.db, &slug).await?;
    if body.urls.len() > 50 {
        return Err(Error::invalid("at most 50 redirect URLs"));
    }
    for u in &body.urls {
        check_url(&u.url)?;
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM auth.redirect_urls WHERE project_id = $1")
        .bind(p.id)
        .execute(&mut *tx)
        .await?;
    for (i, u) in body.urls.iter().enumerate() {
        sqlx::query(
            "INSERT INTO auth.redirect_urls (project_id, url, note, created_at)
             VALUES ($1, $2, $3, now() + make_interval(secs => $4)) ON CONFLICT DO NOTHING",
        )
        .bind(p.id)
        .bind(&u.url)
        .bind(u.note.chars().take(100).collect::<String>())
        .bind(i as f64 / 1000.0)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(project = %slug, actor = %who.actor(), "auth redirect URLs set");
    Ok(Json(keys_of(&s, &p).await?))
}

#[derive(Deserialize)]
struct EventsQuery {
    user: Option<Uuid>,
    limit: Option<i64>,
}

/// id, user, kind, detail, ip, at.
type EventRow = (
    Uuid,
    Option<Uuid>,
    String,
    String,
    Option<String>,
    OffsetDateTime,
);

async fn events(
    State(s): State<AuthState>,
    Path(slug): Path<String>,
    Query(q): Query<EventsQuery>,
) -> Result<Json<Vec<AuthEvent>>> {
    let p = crate::project(&s.db, &slug).await?;
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT id, user_id, kind, detail, ip, at FROM auth.events
          WHERE project_id = $1 AND ($2::uuid IS NULL OR user_id = $2)
          ORDER BY at DESC LIMIT $3",
    )
    .bind(p.id)
    .bind(q.user)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, user_id, kind, detail, ip, at)| AuthEvent {
                id,
                user_id,
                kind,
                detail,
                ip,
                at,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_urls_are_https_localhost_or_an_apps_scheme() {
        assert!(check_url("https://sac.example.com/*").is_ok());
        assert!(check_url("http://localhost:5173/*").is_ok());
        assert!(check_url("sac://auth").is_ok());
        assert!(check_url("http://sac.example.com/").is_err());
        assert!(check_url("javascript://x").is_err());
        assert!(check_url("https://").is_err());
        assert!(check_url("not a url").is_err());
    }

    #[test]
    fn keys_name_the_project() {
        let k = new_key("sac").unwrap();
        assert!(k.starts_with("pk_sac_"));
        assert_eq!(k.len(), "pk_sac_".len() + 26);
    }
}
