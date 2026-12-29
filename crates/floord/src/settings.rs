//! The Settings page: how this Floor is set up and which services it reaches, and turning the
//! bootstrap admin token off once people sign in with accounts.

use axum::extract::State;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use floor::api::{OperatorInfo, PlatformSettings, ServiceStatus, SetAdminToken};
use floor_core::{Error, Result};
use floor_identity::{IdentityState, Principal};
use sqlx::PgPool;
use time::OffsetDateTime;

const ADMIN_TOKEN_KEY: &str = "admin_token_enabled";

#[derive(Clone)]
pub struct SettingsState {
    pub db: PgPool,
    pub identity: IdentityState,
    pub started_at: OffsetDateTime,
    pub public_url: String,
    /// The admin panel's own URL (`server.admin_url`), when it has one.
    pub admin_url: Option<String>,
    /// e.g. `Garage · floor-blobs · http://127.0.0.1:3900`.
    pub blob: Option<String>,
    /// e.g. `Mailpit (dev)`.
    pub email: Option<String>,
    /// Where blob storage and the email relay listen (`host:port`), so the overview can check
    /// that they answer rather than only that they are configured.
    pub blob_addr: Option<String>,
    pub email_addr: Option<String>,
    /// Where projects get addresses of their own.
    pub projects_domain: Option<String>,
    /// Days of metrics kept.
    pub metrics_days: i32,
    pub media: Option<floor_media::MediaState>,
    pub ai: floor_ai::AiState,
    pub data: floor_data::DataState,
}

pub fn router(state: SettingsState) -> Router {
    Router::new()
        .route("/settings", get(overview))
        .route("/settings/admin-token", put(set_admin_token))
        .with_state(state)
}

/// The console's own configuration: where its hosts are. Public (no sign-in): the console
/// needs it before anyone is signed in, and it says only what a DNS lookup already tells.
pub fn public_router(state: SettingsState) -> Router {
    Router::new()
        .route("/console", get(console_config))
        .with_state(state)
}

async fn console_config(State(s): State<SettingsState>) -> Json<floor::api::ConsoleConfig> {
    Json(floor::api::ConsoleConfig {
        public_url: s.public_url.clone(),
        admin_url: s.admin_url.clone(),
        hosted: s.identity.hosted,
        projects_domain: s.projects_domain.clone(),
    })
}

/// Apply the stored on/off for the admin token (on unless an operator turned it off).
pub async fn load_admin_token(db: &PgPool, identity: &IdentityState) -> anyhow::Result<()> {
    let on: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT value FROM ops.settings WHERE key = $1")
            .bind(ADMIN_TOKEN_KEY)
            .fetch_optional(db)
            .await?;
    let on = on.and_then(|v| v.as_bool()).unwrap_or(true);
    identity.admin.set_enabled(on);
    if !on {
        tracing::info!("the bootstrap admin token is turned off (Settings)");
    }
    Ok(())
}

/// A configured service is `ok` only if it answers: a TCP connection to where it listens, within
/// two seconds. Being in the config file says nothing about whether it is running.
async fn probed(name: &str, detail: String, addr: Option<&str>) -> ServiceStatus {
    let Some(addr) = addr else {
        return service(
            name,
            detail,
            "degraded",
            Some("couldn't tell where it listens to check it".into()),
        );
    };
    let connect = tokio::net::TcpStream::connect(addr);
    match tokio::time::timeout(std::time::Duration::from_secs(2), connect).await {
        Ok(Ok(_)) => service(name, detail, "ok", None),
        Ok(Err(e)) => service(name, detail, "down", Some(format!("{addr}: {e}"))),
        Err(_) => service(
            name,
            detail,
            "down",
            Some(format!("{addr}: no answer in 2 s")),
        ),
    }
}

/// `host:port` of a URL (its scheme's port when it names none), for a reachability check.
pub fn listen_addr(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let port = u.port_or_known_default().or(match u.scheme() {
        "smtp" => Some(25),
        "smtps" => Some(465),
        _ => None,
    })?;
    Some(format!("{}:{port}", u.host_str()?))
}

fn service(
    name: &str,
    detail: impl Into<String>,
    status: &str,
    note: Option<String>,
) -> ServiceStatus {
    ServiceStatus {
        name: name.into(),
        detail: detail.into(),
        status: status.into(),
        note,
    }
}

async fn services(s: &SettingsState) -> Vec<ServiceStatus> {
    let mut out = vec![service("Postgres", "floord's database", "ok", None)];

    out.push(match &s.blob {
        Some(b) => probed("Blob storage", b.clone(), s.blob_addr.as_deref()).await,
        None => service("Blob storage", "not set up (data.blob)", "off", None),
    });

    match floor_data::backups::status(&s.data).await {
        Ok(b) if !b.configured => {
            out.push(service("Backups", "not set up (data.backups)", "off", None))
        }
        Ok(b) => out.push(service(
            "Backups",
            b.repository.clone(),
            if b.ok && b.off_server != Some(false) && b.files.as_ref().is_none_or(|f| f.ok) {
                "ok"
            } else {
                "degraded"
            },
            b.error
                .clone()
                .or_else(|| {
                    (b.off_server == Some(false))
                        .then(|| "kept on this server's own disk, with the data".to_owned())
                })
                .or_else(|| {
                    let files = b.files.as_ref().filter(|f| !f.ok)?;
                    Some(files.error.as_ref().map_or_else(
                        || "the projects' files weren't copied for a day".to_owned(),
                        |e| format!("the projects' files: {e}"),
                    ))
                }),
        )),
        Err(e) => out.push(service("Backups", "", "down", Some(e.to_string()))),
    }

    out.push(match &s.email {
        Some(e) => probed("Email relay", e.clone(), s.email_addr.as_deref()).await,
        None => service("Email relay", "not set up (notify.smtp_url)", "off", None),
    });

    match &s.media {
        None => out.push(service("MediaMTX", "not set up (media)", "off", None)),
        Some(m) => match floor_media::cameras::overview(m).await {
            Ok(o) if !o.needed => out.push(service(
                "MediaMTX",
                "starts with the first camera",
                "off",
                None,
            )),
            Ok(o) => out.push(service(
                "MediaMTX",
                format!("{} cameras, {} live", o.cameras, o.live),
                if o.mediamtx { "ok" } else { "down" },
                None,
            )),
            Err(e) => out.push(service("MediaMTX", "", "down", Some(e.to_string()))),
        },
    }

    // Metrics are floord's own: sampled every 30 s into its database.
    let last: Result<Option<OffsetDateTime>, _> =
        sqlx::query_scalar("SELECT max(time) FROM ops.samples")
            .fetch_one(&s.db)
            .await;
    let detail = format!("in floord, kept {} days", s.metrics_days);
    out.push(match last {
        Ok(Some(t)) if OffsetDateTime::now_utc() - t < time::Duration::minutes(2) => {
            service("Metrics", detail, "ok", None)
        }
        Ok(_) => service(
            "Metrics",
            detail,
            "down",
            Some("no sample in the last 2 minutes".into()),
        ),
        Err(e) => service("Metrics", detail, "down", Some(e.to_string())),
    });
    let journal = ["/var/log/journal", "/run/log/journal"]
        .iter()
        .any(|p| std::path::Path::new(p).is_dir());
    out.push(if journal {
        service("Logs", "the system journal", "ok", None)
    } else {
        service("Logs", "no system journal on this machine", "off", None)
    });

    match s.ai.overview().await {
        Ok(o) => {
            out.push(service(
                "AI models",
                if o.providers.is_empty() {
                    "no platform keys; projects bring their own".to_owned()
                } else {
                    o.providers.join(", ")
                },
                "ok",
                None,
            ));
        }
        Err(e) => out.push(service("AI models", "", "down", Some(e.to_string()))),
    }
    out
}

async fn overview(State(s): State<SettingsState>) -> Result<Json<PlatformSettings>> {
    let db_version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&s.db)
        .await?;
    let operators: Vec<(String, String, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT email, name, last_sign_in_at FROM identity.superusers
          WHERE status = 'active' ORDER BY last_sign_in_at DESC NULLS LAST",
    )
    .fetch_all(&s.db)
    .await?;
    let keys: (i64, Option<OffsetDateTime>) = sqlx::query_as(
        "SELECT count(*), max(created_at) FROM identity.signing_keys WHERE retired_at IS NULL",
    )
    .fetch_one(&s.db)
    .await?;
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_default();
    Ok(Json(PlatformSettings {
        version: env!("CARGO_PKG_VERSION").into(),
        started_at: s.started_at,
        public_url: s.public_url.clone(),
        admin_url: s.admin_url.clone(),
        timezone: "Asia/Karachi".into(),
        host: [std::env::consts::OS, std::env::consts::ARCH, &host]
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · "),
        database: format!(
            "Postgres {}",
            db_version.split_whitespace().next().unwrap_or(&db_version)
        ),
        admin_token_enabled: s.identity.admin.enabled(),
        admin_token_last_used_at: s.identity.admin.last_used(),
        operators: operators
            .into_iter()
            .map(|(email, name, last_sign_in_at)| OperatorInfo {
                email,
                name,
                last_sign_in_at,
            })
            .collect(),
        services: services(&s).await,
        signing_keys: keys.0,
        signing_key_since: keys.1,
    }))
}

async fn set_admin_token(
    State(s): State<SettingsState>,
    Extension(who): Extension<Principal>,
    Json(body): Json<SetAdminToken>,
) -> Result<Json<PlatformSettings>> {
    if !body.enabled {
        // Turning it off from an operator's own session proves that account works.
        // A session, not a personal access token: a token says nothing about signing in.
        if !matches!(
            who,
            Principal::Operator {
                via_token: false,
                ..
            }
        ) {
            return Err(Error::forbidden(
                "sign in with your super user account to turn the admin token off, so you know it works",
            ));
        }
        // Someone must still be able to get in.
        let can_sign_in: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM identity.superusers u
              WHERE u.status = 'active'
                AND ((u.password_hash IS NOT NULL AND u.totp_confirmed_at IS NOT NULL)
                     OR EXISTS (SELECT 1 FROM identity.superuser_passkeys p WHERE p.superuser_id = u.id))",
        )
        .fetch_one(&s.db)
        .await?;
        if can_sign_in == 0 {
            return Err(Error::conflict(
                "no super user can sign in yet (a password and an authenticator app, or a passkey); add one first, or you'd lock everyone out",
            ));
        }
    }
    sqlx::query(
        "INSERT INTO ops.settings (key, value, updated_by) VALUES ($1, $2, $3)
         ON CONFLICT (key) DO UPDATE SET value = $2, updated_by = $3, updated_at = now()",
    )
    .bind(ADMIN_TOKEN_KEY)
    .bind(serde_json::Value::Bool(body.enabled))
    .bind(who.actor())
    .execute(&s.db)
    .await?;
    s.identity.admin.set_enabled(body.enabled);
    tracing::warn!(by = %who.actor(), enabled = body.enabled, "bootstrap admin token switched");
    overview(State(s)).await
}
