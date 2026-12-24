//! Functions mode (docs/functions.md): the same files and handlers as a linked backend, with
//! Floor on the other side of two sockets. Requests and events come in over HTTP on
//! `FLOOR_LISTEN`, and `Cx`'s calls go out to `FLOOR_BINDINGS`. [`crate::run`] does this when
//! `FLOOR_LISTEN` is set.

mod bindings;
mod events;
mod manifest;
#[cfg(test)]
mod tests;
mod tokens;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use tokio::sync::watch;

use crate::App;
use crate::runtime::Runtime;
use crate::server::{Listener, serve_http, stop_signal, stopped};

use bindings::Bindings;
pub(crate) use events::{Events, MAX_BODY, PATH};
pub(crate) use manifest::manifest;

/// What a caller's check fails with when it's Floor that didn't answer, not the token that's bad.
pub(crate) const UNREAD: &str = "couldn't read the calling device: ";

/// How long a stopping instance has to finish what it's doing: Floor kills it after 10 s.
const DRAIN_WITHIN: Duration = Duration::from_secs(9);

/// Connections to the project's database, unless `FLOOR_DB_POOL` says. An instance's socket
/// takes 20.
const DB_POOL: u32 = 10;

/// Who the instance is and where Floor is, from its variables.
#[derive(Debug, Clone, Default)]
pub(crate) struct Config {
    pub listen: String,
    pub bindings: String,
    pub project: String,
    pub issuer: String,
    /// The project's public signing keys, as a JWKS document.
    pub jwks: String,
    pub event_secret: String,
    pub database_url: Option<String>,
}

impl Config {
    /// The instance's variables; `None` when this isn't one.
    pub fn from_env() -> Option<Self> {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        let listen = Some(var("FLOOR_LISTEN")).filter(|l| !l.is_empty())?;
        Some(Self {
            listen,
            bindings: var("FLOOR_BINDINGS"),
            project: var("FLOOR_PROJECT"),
            issuer: var("FLOOR_ISSUER"),
            jwks: var("FLOOR_JWKS"),
            event_secret: var("FLOOR_EVENT_SECRET"),
            database_url: std::env::var("DATABASE_URL").ok(),
        })
    }
}

/// Serves until told to stop, then finishes what it's doing.
pub(crate) async fn serve(app: App, config: Config) -> anyhow::Result<()> {
    serve_until(app, config, stop_signal()).await
}

async fn serve_until(
    app: App,
    config: Config,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let (name, version) = (app.name, app.version);
    let db = match &config.database_url {
        Some(url) => {
            let pool = std::env::var("FLOOR_DB_POOL")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(DB_POOL);
            // Connects at the first query: an instance is started by a request that's waiting.
            let db = sqlx::postgres::PgPoolOptions::new()
                .max_connections(pool)
                .connect_lazy(url)
                .context("DATABASE_URL")?;
            Some(db)
        }
        None => None,
    };
    let floor = Bindings::new(&config)?;
    let handlers = manifest::handlers(&app).map_err(anyhow::Error::msg)?;
    let rt = Runtime::new(app, config.project.clone(), db.clone(), Arc::new(floor))
        .map_err(anyhow::Error::msg)?
        .with_events(Events::new(handlers, config.event_secret));
    let listener = Listener::bind(&config.listen)
        .await
        .with_context(|| format!("listening on {}", config.listen))?;
    tracing::info!(
        listen = config.listen,
        project = config.project,
        "serving {name} {version}"
    );

    let (stop_tx, stop_rx) = watch::channel(false);
    let http = tokio::spawn(serve_http(Arc::new(rt), listener, stop_rx, DRAIN_WITHIN));
    stopped(&mut stop).await;
    tracing::info!("stopping");
    let _ = stop_tx.send(true);
    let _ = http.await;
    if let Some(db) = db {
        let _ = tokio::time::timeout(Duration::from_secs(1), db.close()).await;
    }
    Ok(())
}
