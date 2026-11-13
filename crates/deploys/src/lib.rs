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
            match bollard::Docker::connect_with_local_defaults() {
                Ok(d) => Some(d),
                Err(e) => {
                    tracing::warn!(error = %e, "Docker isn't reachable; app deploys are off");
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
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?,
            jwks: Arc::default(),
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

    /// Load which sites serve which hostnames, and close deployments a restart cut short.
    pub async fn start(&self) -> anyhow::Result<()> {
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
}
