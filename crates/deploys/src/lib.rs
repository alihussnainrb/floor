//! Deploys: what a project's repos ship, deployed from CI.
//!
//! - **Sites** are files served by floord from blob storage, with SPA fallback.
//! - **Apps** are plain files (a binary, or a bundle with its runtime), each release run as a
//!   sandboxed systemd service behind a gateway route: no container engine.
//! - **Functions** are apps that run only while there's something to do, one gVisor sandbox per
//!   project ([`functions`]).
//!
//! CI builds a `.floor` release file holding all of them (see `floor-bundle`) and uploads it;
//! Floor keeps the last few per project. Each environment follows its own branch. CI signs in by
//! trading its GitHub OIDC token for a short deploy token, so repos hold no long-lived secret.

pub mod apps;
pub mod bundles;
pub mod deployments;
#[cfg(unix)]
pub mod functions;
#[cfg(not(unix))]
#[path = "functions_off.rs"]
pub mod functions;
pub mod github;
pub mod http;
pub mod idle;
pub mod oidc;
mod permissions;
mod ports;
pub mod quotas;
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
    /// Where projects get addresses of their own (`gate.<domain>`): what a target without a
    /// hostname answers at.
    pub projects_domain: Option<floor_core::ProjectsDomain>,
    /// `https` when the gateway has certificates for the hostnames.
    pub scheme: String,
    /// Each app release's files, its variables file and (in development) its log.
    pub apps_dir: std::path::PathBuf,
    /// The `.floor` files Floor keeps, per project.
    pub releases_dir: std::path::PathBuf,
    /// GitHub Actions OIDC: the issuer and the audience CI asks for (floord's public URL).
    pub github_issuer: String,
    pub github_audience: String,
    /// Where the issuer's keys come from (tests point it at a fake).
    pub github_jwks_url: Option<String>,
    /// Run no apps (tests, or a Floor without apps).
    pub apps: bool,
    /// Run apps as plain child processes even where systemd is (development and CI only).
    pub unsandboxed_apps: bool,
    /// What a customer team's apps may take together unless it has limits of its own.
    pub team_limits: quotas::TeamLimits,
}

impl Default for DeploysConfig {
    fn default() -> Self {
        Self {
            preview_domain: None,
            projects_domain: None,
            scheme: "http".into(),
            apps_dir: "apps".into(),
            releases_dir: "releases".into(),
            github_issuer: oidc::GITHUB_ISSUER.into(),
            github_audience: String::new(),
            github_jwks_url: None,
            apps: true,
            unsandboxed_apps: false,
            team_limits: quotas::TeamLimits::default(),
        }
    }
}

/// How functions run here (floord's `[functions]`).
#[derive(Debug, Clone)]
pub struct FunctionsConfig {
    /// `systemd`, `gvisor` or `process`; unset, systemd on a server and processes on a Mac.
    pub runner: Option<String>,
    /// A folder of its own for instances' sockets and settings, in memory.
    pub run_dir: std::path::PathBuf,
    /// What runs JavaScript.
    pub bun: std::path::PathBuf,
    /// gVisor and the helper for its network, for `runner = "gvisor"`.
    pub runsc: std::path::PathBuf,
    pub passt: std::path::PathBuf,
    /// The memory all instances may have together; unset, 60% of the machine's.
    pub memory_mb: Option<u32>,
    /// Instances starting at the same time.
    pub starts: usize,
}

impl Default for FunctionsConfig {
    fn default() -> Self {
        let lib = std::path::Path::new("/usr/local/lib/floor");
        Self {
            runner: None,
            run_dir: "/run/floorfn".into(),
            bun: lib.join("bun/bun"),
            runsc: lib.join("gvisor/runsc"),
            passt: lib.join("passt"),
            memory_mb: None,
            starts: 4,
        }
    }
}

/// Issues a backend's link token: (project, project id, deployment) → `fl1_…`.
pub type IssueLinkToken = Arc<dyn Fn(&str, Uuid, &str) -> anyhow::Result<String> + Send + Sync>;

/// The engine's link, when floord runs one: where backends connect, and their tokens.
#[derive(Clone)]
pub struct Link {
    /// What a backend dials: `unix:/run/floor/link.sock`, or `127.0.0.1:7811` on a laptop.
    pub address: String,
    pub issue: IssueLinkToken,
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
    runner: Option<Arc<apps::Runner>>,
    /// Functions, where they run.
    functions: Option<Arc<functions::Functions>>,
    /// The engine's link, given to each app (see [`Link`]).
    pub(crate) link: Option<Link>,
    /// Apps that stop when idle and start on their next request or trigger.
    pub(crate) idle: Arc<idle::Idle>,
    /// Each app's port, and who may answer on it.
    pub(crate) ports: Arc<ports::Ports>,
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
        let runner = if config.apps {
            if config.unsandboxed_apps {
                tracing::warn!(
                    "apps run unsandboxed, as child processes ([deploys] unsandboxed_apps)"
                );
            }
            match apps::Runner::detect(config.unsandboxed_apps) {
                Ok(r) => Some(Arc::new(r)),
                Err(e) => {
                    tracing::warn!(error = %e, "app deploys are off");
                    None
                }
            }
        } else {
            None
        };
        let mut config = config;
        for d in [&mut config.apps_dir, &mut config.releases_dir] {
            std::fs::create_dir_all(&*d)?;
            // systemd mounts an app's folder by its full path.
            *d = std::fs::canonicalize(&*d)?;
            #[cfg(windows)]
            {
                // canonicalize gives `\\?\D:\…`, which child processes don't take.
                let plain = d.display().to_string();
                if let Some(p) = plain.strip_prefix(r"\\?\") {
                    *d = p.into();
                }
            }
        }
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            identity,
            data,
            gateway,
            runner,
            functions: None,
            link: None,
            idle: Arc::default(),
            ports: Arc::default(),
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

    /// Hand each app the engine's link: its address and a token for its deployment.
    pub fn with_link(mut self, link: Link) -> Self {
        self.link = Some(link);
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
        if self.has_apps()
            && let Err(e) = apps::restore(self).await
        {
            tracing::warn!(error = %e, "starting the apps that serve failed");
        }
        if self.has_apps() {
            idle::spawn(self);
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

    /// A deleted project (its rows are gone): its addresses stop leading anywhere, its `apps`
    /// (their deployments) stop, and their files and its releases go. Returns how many ran.
    pub async fn forget_project(&self, slug: &str, apps: &[Uuid]) -> floor_core::Result<usize> {
        // First what sends people there, so nobody meets an app that has just stopped.
        self.gateway.reload().await?;
        sites::reload(self).await?;
        functions::forget(self, slug, apps).await?;
        let stopped = apps::forget(self, apps).await?;
        bundles::forget(self, slug).await?;
        Ok(stopped)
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
