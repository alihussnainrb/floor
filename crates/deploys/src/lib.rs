//! Deploys: what a project's repos ship, deployed from CI.
//!
//! - **Sites** are files served by floord from blob storage, with SPA fallback.
//! - **Apps** are container images run by Docker on the Floor server behind a gateway route.
//! - **Workers** are WebAssembly components handed to the runtime.
//!
//! Production follows the repo's production branch. Each pull request gets a preview at its own
//! hostname, removed when the PR closes. CI signs in by trading its GitHub OIDC token for a
//! short deploy token, so repos hold no long-lived secret.

pub mod apps;
pub mod deployments;
pub mod github;
pub mod http;
pub mod oidc;
pub mod repos;
pub mod routing;
pub mod sites;
pub mod variables;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use floor_core::SecretBox;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct DeploysConfig {
    /// Previews live at `<target>-<project>-pr-<n>.<preview_domain>`; unset turns previews off.
    pub preview_domain: Option<String>,
    /// `https` when the gateway has certificates for the hostnames.
    pub scheme: String,
    /// Run apps on this Docker network and reach them by container name (floord in compose);
    /// unset publishes each app on 127.0.0.1 and reaches it there (floord on the host).
    pub docker_network: Option<String>,
    /// The container engine's API (see [`connect_engine`]); unset: Podman's socket or Docker's.
    pub container_socket: Option<String>,
    /// Registry credentials for pulling private images: (server, username, password).
    pub registries: Vec<(String, String, String)>,
    /// GitHub Actions OIDC: the issuer and the audience CI asks for (floord's public URL).
    pub github_issuer: String,
    pub github_audience: String,
    /// Where the issuer's keys come from (tests point it at a fake).
    pub github_jwks_url: Option<String>,
    /// Ask Docker for nothing (tests, or a Floor without apps).
    pub apps: bool,
}

impl Default for DeploysConfig {
    fn default() -> Self {
        Self {
            preview_domain: None,
            scheme: "http".into(),
            docker_network: None,
            container_socket: None,
            registries: Vec::new(),
            github_issuer: oidc::GITHUB_ISSUER.into(),
            github_audience: String::new(),
            github_jwks_url: None,
            apps: true,
        }
    }
}

/// (target, environment, pull request) → its go-live lock.
type LiveLocks = Arc<std::sync::Mutex<HashMap<(Uuid, String, i32), Arc<tokio::sync::Mutex<()>>>>>;

#[derive(Clone)]
pub struct DeploysState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<DeploysConfig>,
    pub identity: floor_identity::IdentityState,
    pub data: floor_data::DataState,
    pub gateway: floor_gateway::GatewayState,
    pub runtime: Option<floor_runtime::RuntimeState>,
    docker: Option<bollard::Docker>,
    /// Hostname → the site deployment serving it.
    sites: Arc<RwLock<HashMap<String, sites::SiteRef>>>,
    cache: Arc<sites::Cache>,
    http: reqwest::Client,
    jwks: Arc<tokio::sync::Mutex<Option<oidc::Jwks>>>,
    /// Held while GitHub's keys are fetched: one fetch at a time.
    jwks_fetch: Arc<tokio::sync::Mutex<()>>,
    /// The Floor GitHub App, when set up: check runs, deployments and PR comments.
    pub github: Option<Arc<github::GithubApp>>,
    /// One lock per (target, environment, pull request): what serves a hostname changes one
    /// deployment at a time.
    live: LiveLocks,
    /// Site archives unpacking now: two at a time.
    pub(crate) unpacking: Arc<tokio::sync::Semaphore>,
}

impl DeploysState {
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        config: DeploysConfig,
        identity: floor_identity::IdentityState,
        data: floor_data::DataState,
        gateway: floor_gateway::GatewayState,
    ) -> anyhow::Result<Self> {
        let docker = if config.apps {
            match connect_engine(config.container_socket.as_deref()) {
                Ok(d) => Some(d),
                Err(e) => {
                    tracing::warn!(error = %e, "no container engine (Podman or Docker); app deploys are off");
                    None
                }
            }
        } else {
            None
        };
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            identity,
            data,
            gateway,
            runtime: None,
            docker,
            sites: Arc::default(),
            cache: Arc::new(sites::Cache::new(64 * 1024 * 1024)),
            // No redirects: an app's health check answering `302 Location: <internal address>`
            // mustn't make floord fetch it (GitHub's API and JWKS don't redirect).
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            jwks: Arc::default(),
            jwks_fetch: Arc::default(),
            github: None,
            live: Arc::default(),
            unpacking: Arc::new(tokio::sync::Semaphore::new(2)),
        })
    }

    pub fn with_runtime(mut self, runtime: floor_runtime::RuntimeState) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub fn with_github(mut self, app: github::GithubApp) -> Self {
        self.github = Some(Arc::new(app));
        self
    }

    /// The lock for what serves `target`'s `environment` (and pull request).
    pub(crate) fn live_lock(
        &self,
        target: Uuid,
        environment: &str,
        pr: i32,
    ) -> Arc<tokio::sync::Mutex<()>> {
        let mut g = self.live.lock().expect("live locks");
        g.retain(|_, l| Arc::strong_count(l) > 1);
        g.entry((target, environment.to_owned(), pr))
            .or_default()
            .clone()
    }

    /// Load which sites serve which hostnames, close deployments a restart cut short, stop app
    /// containers nothing serves, and keep closing stuck deployments every 10 minutes.
    pub async fn start(&self) -> anyhow::Result<()> {
        if let Some(net) = &self.config.docker_network
            && self.docker.is_some()
        {
            // So existing previews answer after floord's container is recreated.
            if let Err(e) = apps::join_previews_network(self, net).await {
                tracing::warn!(error = %e, "joining the previews' network failed; previews may answer 502");
            }
        }
        if self.docker.is_some()
            && let Err(e) = apps::stop_orphans(self).await
        {
            tracing::warn!(error = %e, "checking for leftover app containers failed");
        }
        let me = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(600));
            tick.tick().await;
            loop {
                tick.tick().await;
                if let Err(e) = me.close_stuck().await {
                    tracing::warn!(error = %e, "closing stuck deployments failed");
                }
            }
        });
        // Nothing deploys before start: one still 'deploying' was cut off by a restart, and one
        // 'pending' for a day lost its CI run. Both would show as running forever.
        let n = sqlx::query(
            "UPDATE deploys.deployments
                SET status = 'failed',
                    error = CASE WHEN status = 'deploying'
                                 THEN 'Floor restarted while this deployed; deploy again'
                                 ELSE 'nothing was uploaded within a day' END
              WHERE status = 'deploying'
                 OR (status = 'pending' AND created_at < now() - interval '1 day')",
        )
        .execute(&self.db)
        .await?
        .rows_affected();
        if n > 0 {
            tracing::warn!(deployments = n, "closed deployments left unfinished");
        }
        sites::reload(self).await?;
        Ok(())
    }

    /// While running: a deployment 'deploying' for over an hour, or 'pending' for a day, is
    /// failed (a dropped request, a lost CI run).
    async fn close_stuck(&self) -> anyhow::Result<()> {
        let n = sqlx::query(
            "UPDATE deploys.deployments
                SET status = 'failed',
                    error = CASE WHEN status = 'deploying'
                                 THEN 'it stopped part way; deploy again'
                                 ELSE 'nothing was uploaded within a day' END
              WHERE (status = 'deploying' AND created_at < now() - interval '1 hour'
                     -- Deploying for an hour with nothing logged, not created an hour ago
                     -- (it may have waited for its upload most of that).
                     AND NOT EXISTS (SELECT 1 FROM deploys.events e
                                      WHERE e.deployment_id = deployments.id
                                        AND e.at > now() - interval '1 hour'))
                 OR (status = 'pending' AND created_at < now() - interval '1 day')",
        )
        .execute(&self.db)
        .await?
        .rows_affected();
        if n > 0 {
            tracing::warn!(deployments = n, "closed stuck deployments");
        }
        Ok(())
    }
}

/// The container engine's Docker-compatible API: `socket` when set (`unix:///run/podman/podman.sock`,
/// a bare socket path, or `http://host:port`); else Podman's system socket when there is one (no
/// daemon to keep running: systemd starts the API on demand); else Docker's usual place.
pub fn connect_engine(socket: Option<&str>) -> Result<bollard::Docker, bollard::errors::Error> {
    const PODMAN: &str = "/run/podman/podman.sock";
    let found = socket.map(str::to_owned).or_else(|| {
        std::path::Path::new(PODMAN)
            .exists()
            .then(|| format!("unix://{PODMAN}"))
    });
    match found.as_deref() {
        Some(s) if s.starts_with("http://") || s.starts_with("tcp://") => {
            bollard::Docker::connect_with_http(s, 120, bollard::API_DEFAULT_VERSION)
        }
        Some(s) => bollard::Docker::connect_with_socket(
            s.strip_prefix("unix://").unwrap_or(s),
            120,
            bollard::API_DEFAULT_VERSION,
        ),
        None => bollard::Docker::connect_with_local_defaults(),
    }
}

/// Whether floord itself runs in a container (and can reach others by name on a shared network).
pub fn in_container() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
}
