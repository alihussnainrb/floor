//! Floor auth module: each project's own users and how they sign in.
//!
//! A project turns on the sign-in methods it wants (email and password, username and password,
//! an email code or link, a phone code) and its apps call the auth API with the project's
//! publishable key:
//!
//! ```text
//! GET  /auth/v1/{project}/settings      the methods that are on
//! POST /auth/v1/{project}/signup        an account (when sign-ups are open)
//! POST /auth/v1/{project}/token         a password, or a refresh token → a session
//! POST /auth/v1/{project}/code          send a code (or a link) to an email or phone
//! POST /auth/v1/{project}/verify        a code, or a link's token → a session
//! POST /auth/v1/{project}/recover       email a password reset link
//! POST /auth/v1/{project}/reset         the reset link's token and a new password
//! POST /auth/v1/{project}/invite/accept an invite's token (and a password)
//! GET  /auth/v1/{project}/user          the signed-in person; PATCH changes their name or password
//! POST /auth/v1/{project}/logout        this session, or all of theirs
//! ```
//!
//! Access tokens are Floor's: signed with its keys, `aud` and `project` the project, `roles` the
//! person's role, `token_use: "access"` and `pool: "project"`. A backend reads them as before
//! (`cx.user()`, `cx.can()`). The project's operators manage it all under
//! `/v1/projects/{slug}/auth/...` (users, settings, keys and redirect URLs, events).
//!
//! Organizations (`orgs`, Clerk-style): people belong to many, with one of the project's roles in
//! each; the app's calls are in `org_http`, the console's in `org_admin`, and the access token
//! carries the session's active organization (`org`, `org_id`, `org_role`, `org_permissions`).
//!
//! Operators of Floor itself are not here: they sign in to the console through the identity
//! module.

pub mod admin;
pub mod backend;
pub mod code;
pub mod flows;
pub mod http;
mod limits;
pub mod org_admin;
pub mod org_http;
pub mod orgs;
pub mod send;
pub mod sessions;
pub mod settings;
pub mod users;

use std::sync::Arc;

use axum::http::Uri;
use floor_core::{Error, ProjectsDomain, Result, SecretBox};
use sqlx::PgPool;
use uuid::Uuid;

pub use send::Outbox;

#[derive(Clone)]
pub struct AuthState {
    pub db: PgPool,
    pub secrets: SecretBox,
    /// Floor's public URL: the tokens' issuer.
    pub issuer: String,
    pub(crate) send: send::Sender,
    pub(crate) limits: Arc<limits::Limits>,
    addresses: Option<Addresses>,
}

/// Where projects' own addresses are.
#[derive(Clone)]
struct Addresses {
    domain: ProjectsDomain,
    scheme: String,
    /// `:8080`, or nothing.
    port: String,
}

impl AuthState {
    /// Codes, links and invites go out through Floor's messages.
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        issuer: &str,
        notify: Option<floor_notify::NotifyState>,
    ) -> Self {
        Self {
            db,
            secrets,
            issuer: issuer.trim_end_matches('/').to_owned(),
            send: match notify {
                Some(n) => send::Sender::Notify(Box::new(n)),
                None => send::Sender::Log,
            },
            addresses: None,
            limits: Arc::default(),
        }
    }

    /// For tests: what would have been sent is kept here instead.
    pub fn with_outbox(mut self, outbox: Outbox) -> Self {
        self.send = send::Sender::Memory(outbox);
        self
    }

    /// Projects have addresses of their own under `domain`, reached over `scheme`
    /// (`[deploys] projects_domain`).
    pub fn with_projects_domain(mut self, domain: ProjectsDomain, scheme: &str) -> Self {
        // Development has no gateway in front: projects are on floord's own port.
        let port = match (scheme, self.issuer.parse::<Uri>()) {
            ("http", Ok(issuer)) => issuer
                .port_u16()
                .map_or_else(String::new, |p| format!(":{p}")),
            _ => String::new(),
        };
        self.addresses = Some(Addresses {
            domain,
            scheme: scheme.to_owned(),
            port,
        });
        self
    }

    /// The project's auth URL: where its apps call the auth API. At the project's own address
    /// when it has one on Floor's domain, else at Floor's, which goes on answering too. Tokens
    /// name Floor as their issuer either way.
    pub async fn auth_url(&self, project: &Project) -> Result<String> {
        let slug = &project.slug;
        if let Some(a) = &self.addresses {
            let hostname = a.domain.address(slug);
            let has = "SELECT EXISTS (SELECT 1 FROM core.project_hostnames
                                       WHERE hostname = $1 AND project_id = $2)";
            if sqlx::query_scalar(has)
                .bind(&hostname)
                .bind(project.id)
                .fetch_one(&self.db)
                .await?
            {
                return Ok(format!(
                    "{}://{hostname}{}/auth/v1/{slug}",
                    a.scheme, a.port
                ));
            }
        }
        Ok(format!("{}/auth/v1/{slug}", self.issuer))
    }
}

/// A project, as the auth module needs it.
#[derive(Debug, Clone)]
pub struct Project {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
}

pub(crate) async fn project(db: &PgPool, slug: &str) -> Result<Project> {
    let row: Option<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, slug, name FROM core.projects WHERE slug = $1")
            .bind(slug)
            .fetch_optional(db)
            .await?;
    let (id, slug, name) = row.ok_or_else(|| Error::not_found(format!("no project {slug:?}")))?;
    Ok(Project { id, slug, name })
}

/// Something that happened to a project's user, for its activity and the Users page's numbers.
pub(crate) async fn event(
    db: &PgPool,
    project: Uuid,
    user: Option<Uuid>,
    kind: &str,
    detail: &str,
    ip: Option<&str>,
) {
    let r = sqlx::query(
        "INSERT INTO auth.events (id, project_id, user_id, kind, detail, ip) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(project)
    .bind(user)
    .bind(kind)
    .bind(detail)
    .bind(ip)
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, "recording an auth event failed");
    }
}

/// Events older than 90 days, and spent codes and links a day after they lapse, are removed
/// hourly.
pub fn spawn_pruner(db: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            for sql in [
                "DELETE FROM auth.events WHERE at < now() - interval '90 days'",
                "DELETE FROM auth.challenges WHERE expires_at < now() - interval '1 day'",
                "DELETE FROM auth.sessions WHERE expires_at < now() - interval '1 day'
                    OR revoked_at < now() - interval '30 days'",
            ] {
                if let Err(e) = sqlx::query(sql).execute(&db).await {
                    tracing::warn!(error = %e, "pruning auth state failed");
                }
            }
        }
    });
}
