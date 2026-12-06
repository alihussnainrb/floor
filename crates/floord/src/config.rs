//! floord configuration: built-in defaults, then `floord.toml` (optional), then `FLOORD_*`
//! environment variables, with `__` separating sections, e.g. `FLOORD_DATABASE__URL`.
//! Secrets (`security.*`) should come from the environment, not the file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use figment::Figment;
use figment::providers::{Env, Format, Toml};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub security: SecurityConfig,
    #[serde(default)]
    pub data: DataConfig,
    /// floord's MQTT broker (devices sign in with their Floor tokens).
    #[serde(default)]
    pub mqtt: MqttSection,
    #[serde(default)]
    pub notify: NotifyConfig,
    /// The gateway in front of everything (HTTPS with certificates, host routing, MQTTS). Unset:
    /// floord serves only its API listener.
    pub gateway: Option<GatewayConfig>,
    /// The engine: product backends connect over the Floor link and get their triggers. Unset
    /// turns it off.
    pub engine: Option<EngineSection>,
    /// The media control plane over MediaMTX; unset turns it off.
    pub media: Option<MediaConfig>,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default)]
    pub observability: ObservabilityConfig,
    #[serde(default)]
    pub alerts: AlertsConfig,
    #[serde(default)]
    pub webhooks: WebhooksSection,
    #[serde(default)]
    pub packages: PackagesSection,
    #[serde(default)]
    pub deploys: DeploysSection,
    /// The container engine floord drives (apps, previews, map daemons).
    #[serde(default)]
    pub containers: ContainersSection,
    #[serde(default)]
    pub maps: MapsSection,
    /// How operators sign in to the console besides a password: passkeys, a link by email,
    /// GitHub.
    #[serde(default)]
    pub sign_in: SignInSection,
    #[serde(default)]
    pub log: LogConfig,
}

/// Passkeys need nothing set when the console runs at `server.public_url`. A link by email
/// needs `[notify] smtp_url` and a Floor-wide email sender.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SignInSection {
    /// The passkeys' hostname. Default: `server.public_url`'s. Changing it means everyone adds
    /// their passkeys again.
    pub passkey_rp_id: Option<String>,
    /// Where the console runs. Default: `server.public_url`. Add the console dev server here
    /// (`http://localhost:5173`); passkeys work from these pages only.
    pub console_origins: Vec<String>,
    /// "Continue with GitHub": a GitHub OAuth app whose callback URL is
    /// `<public_url>/v1/auth/github/callback`.
    pub github: Option<GithubSignInConfig>,
}

#[derive(Debug, Deserialize)]
pub struct GithubSignInConfig {
    pub client_id: String,
    pub client_secret: Redacted,
    #[serde(default = "default_github_web")]
    pub web_url: String,
    #[serde(default = "default_github_api")]
    pub api_url: String,
}

fn default_github_web() -> String {
    "https://github.com".into()
}

/// Floor Maps: the version 1 maps API, on Floor's own hostname under `/maps`
/// (`https://usefloor.dev/maps/v1/…`), and on any hostnames of its own.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct MapsSection {
    /// Also answered with the maps API, whole, e.g. `["maps.example.com"]`; usually empty.
    pub hostnames: Vec<String>,
    /// What the style's URLs start with; default `https://<first hostname>`, or with no
    /// hostnames `<server.public_url>/maps`.
    pub public_url: Option<String>,
    /// The map data: a version directory, or one holding `current` (see floor-maps' data module).
    pub data_dir: Option<PathBuf>,
    /// Routes, e.g. `http://valhalla:8002`. Place search runs inside floord, from the map data.
    pub valhalla_url: Option<String>,
    /// The Floor project whose blob storage holds map data versions (`maps-data/<version>.tar`).
    pub data_project: Option<String>,
    /// Containers restarted after switching map data, e.g. `["floor-valhalla-1"]`.
    pub restart: Vec<String>,
}

/// Metrics and logs. floord samples its metrics (and the machine's) every 30 s into its own
/// database; logs are the system journal's, read as they are asked for. The keys VictoriaMetrics
/// and VictoriaLogs used (`victoriametrics_url`, `journal`, …) are ignored.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ObservabilityConfig {
    /// Days of metrics kept (default 7).
    pub metrics_days: i32,
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self { metrics_days: 7 }
    }
}

/// Webhook delivery to products' endpoints.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WebhooksSection {
    /// Let endpoints be on private networks (loopback, LAN, Docker names). Development only:
    /// a project's token could otherwise point Floor at its own network.
    pub allow_private_endpoints: bool,
}

/// Which container engine: Podman's socket by default when it exists (no daemon running), else
/// Docker. Any engine with Docker's API works (`unix:///run/kiri/docker.sock`, say).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ContainersSection {
    /// `unix:///run/podman/podman.sock`, a socket path, or `http://127.0.0.1:2375`.
    pub socket: Option<String>,
}

/// Built programs at /packages/binaries/ (the floor CLI, floord), with the CLI's installers at
/// /install.sh.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct PackagesSection {
    /// GitHub Actions workflows that may publish their packages with GitHub's OIDC token, no
    /// secret kept: by default, Floor's own releases publish the floor CLI and floord.
    pub trusted_publishers: Vec<floor_packages::TrustedPublisher>,
}

impl Default for PackagesSection {
    fn default() -> Self {
        Self {
            trusted_publishers: vec![
                floor_packages::TrustedPublisher {
                    repository: "alihussnainrb/floor".into(),
                    workflow: ".github/workflows/cli-release.yml".into(),
                    packages: vec!["binaries/floor".into()],
                },
                floor_packages::TrustedPublisher {
                    repository: "alihussnainrb/floor".into(),
                    workflow: ".github/workflows/floord-release.yml".into(),
                    packages: vec!["binaries/floord".into()],
                },
            ],
        }
    }
}

/// Deploys from CI: `.floor` releases holding sites and apps. Apps run as sandboxed
/// systemd services (`floor-app@.service`), not containers.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct DeploysSection {
    /// Pull-request previews are gone (each environment deploys from its own branch); this only
    /// keeps the wildcard certificate for previews deployed before. Leave it unset.
    pub preview_domain: Option<String>,
    /// `https` when the gateway serves the hostnames with certificates.
    pub scheme: String,
    /// Run apps at all.
    pub apps: bool,
    /// Run apps as plain child processes of floord, with no sandbox, even where systemd is:
    /// for development and CI only, never on a server.
    pub unsandboxed_apps: bool,
    /// Each app release's files (default `apps`, under floord's working folder).
    pub apps_dir: PathBuf,
    /// The `.floor` files kept per project (default `releases`).
    pub releases_dir: PathBuf,
    /// The audience CI asks GitHub for; default server.public_url.
    pub github_audience: Option<String>,
    /// The Floor GitHub App: check runs, deployments and PR comments, and its webhook.
    pub github_app: Option<GithubAppConfig>,
}

#[derive(Debug, Deserialize)]
pub struct GithubAppConfig {
    pub app_id: u64,
    /// The App's private key (PEM); or `private_key_file`.
    pub private_key: Option<Redacted>,
    pub private_key_file: Option<PathBuf>,
    pub webhook_secret: Redacted,
    #[serde(default = "default_github_api")]
    pub api_url: String,
}

fn default_github_api() -> String {
    "https://api.github.com".into()
}

impl Default for DeploysSection {
    fn default() -> Self {
        Self {
            preview_domain: None,
            scheme: "https".into(),
            apps: true,
            unsandboxed_apps: false,
            apps_dir: "apps".into(),
            releases_dir: "releases".into(),
            github_audience: None,
            github_app: None,
        }
    }
}

/// Who alerts are sent to, through Floor's own messaging.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AlertsConfig {
    /// The project whose WhatsApp numbers and email senders send them; unset: alerts show in
    /// the console and go to webhooks only.
    pub project: Option<String>,
    pub whatsapp_to: Vec<String>,
    pub email_to: Vec<String>,
    pub email_critical_only: bool,
    #[serde(with = "humantime_serde")]
    pub every: Duration,
}

impl Default for AlertsConfig {
    fn default() -> Self {
        Self {
            project: None,
            whatsapp_to: Vec::new(),
            email_to: Vec::new(),
            email_critical_only: true,
            every: Duration::from_secs(30),
        }
    }
}

/// Hosted models (through Rig) and OCR (the floor-ai worker) for projects.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    /// floord's Anthropic key, used when a project has no `ANTHROPIC_API_KEY` secret
    /// (env FLOORD_AI__ANTHROPIC_API_KEY).
    pub anthropic_api_key: Option<Redacted>,
    pub anthropic_base_url: String,
    /// An OpenAI-compatible endpoint for `openai/<model>`, and floord's key for it.
    pub openai_api_key: Option<Redacted>,
    pub openai_base_url: String,
    pub default_model: String,
    /// Let Anthropic answer with another model when one declines.
    pub fallbacks: bool,
    /// The floor-ai worker, e.g. `http://127.0.0.1:8090`; unset turns OCR off.
    pub ocr_url: Option<String>,
    /// The token the worker expects (its FLOOR_AI_TOKEN).
    pub ocr_token: Option<Redacted>,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            anthropic_api_key: None,
            anthropic_base_url: "https://api.anthropic.com".into(),
            openai_api_key: None,
            openai_base_url: "https://api.openai.com/v1".into(),
            default_model: "claude-opus-5-5".into(),
            fallbacks: true,
            ocr_url: None,
            ocr_token: None,
        }
    }
}

/// Cameras, viewer leases, snapshots and recording over MediaMTX.
#[derive(Debug, Deserialize)]
pub struct MediaConfig {
    /// MediaMTX's control API, e.g. `http://127.0.0.1:9997`.
    pub api_url: String,
    /// Where viewers reach WHEP: a gateway `media` route (`https://media.example.com`).
    pub whep_base: String,
    /// MediaMTX's RTSP listener as floord reaches it, for snapshots.
    #[serde(default = "default_rtsp")]
    pub rtsp_url: String,
    /// ffmpeg for snapshots; unset turns snapshots off.
    pub ffmpeg: Option<String>,
    /// The recordings folder as MediaMTX sees it...
    #[serde(default = "default_mtx_recordings")]
    pub mtx_recordings_path: String,
    /// ...and as floord sees it; unset leaves recordings on MediaMTX's disk.
    pub recordings_dir: Option<PathBuf>,
    #[serde(default = "default_segment")]
    pub segment: String,
    #[serde(default = "default_weak_kbps")]
    pub weak_kbps: i64,
}

fn default_rtsp() -> String {
    "rtsp://127.0.0.1:8554".into()
}

fn default_mtx_recordings() -> String {
    "/recordings".into()
}

fn default_segment() -> String {
    "5m".into()
}

fn default_weak_kbps() -> i64 {
    300
}

/// Product backends (native processes) and their link to floord (docs/engine.md).
#[derive(Debug, Deserialize)]
pub struct EngineSection {
    /// Where backends connect: `unix:/run/floor/link.sock` on a server, `127.0.0.1:<port>` on a
    /// laptop.
    pub listen: String,
}

#[derive(Debug, Deserialize)]
pub struct GatewayConfig {
    /// `0.0.0.0:80`: ACME challenges and redirects to HTTPS.
    pub http: Option<SocketAddr>,
    /// `0.0.0.0:443`.
    pub https: Option<SocketAddr>,
    /// `0.0.0.0:8883`: MQTT over TLS, passed to `mqtt_upstream`.
    pub mqtts: Option<SocketAddr>,
    /// floord's API as the gateway reaches it; defaults to `server.listen` on 127.0.0.1.
    pub floor_upstream: Option<String>,
    /// MediaMTX's WebRTC listener, e.g. `http://127.0.0.1:8889`, for `media` routes.
    pub media_upstream: Option<String>,
    /// floord's plain MQTT listener (`[mqtt] listen`), e.g. `127.0.0.1:1883`.
    pub mqtt_upstream: Option<String>,
    /// Tell the broker the device's address with a PROXY protocol v2 header, so device presence
    /// shows real addresses (it trusts one only from this machine). On unless turned off.
    #[serde(default = "default_true")]
    pub mqtt_proxy_protocol: bool,
    /// Redirect plain HTTP to HTTPS; turn off only in development.
    #[serde(default = "default_true")]
    pub redirect_http: bool,
    /// CIDRs (or `cloudflare`) whose `CF-Connecting-IP` / `X-Forwarded-For` are believed.
    #[serde(default)]
    pub trusted_proxies: Vec<String>,
    #[serde(default = "default_upstream_timeout", with = "humantime_serde")]
    pub upstream_timeout: Duration,
    /// Certificates from Let's Encrypt (or another ACME CA). Unset: self-signed, for development.
    pub acme: Option<AcmeConfig>,
}

#[derive(Debug, Deserialize)]
pub struct AcmeConfig {
    /// Defaults to Let's Encrypt production. Staging:
    /// `https://acme-staging-v02.api.letsencrypt.org/directory`.
    pub directory: Option<String>,
    /// `mailto:` addresses Let's Encrypt writes to about expiring certificates.
    #[serde(default)]
    pub contact: Vec<String>,
    /// Trust this root for the ACME server itself (Pebble in tests).
    pub ca_pem: Option<PathBuf>,
    /// DNS-01 for wildcard certificates (previews): where challenge records are written.
    pub dns: Option<DnsSection>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum DnsSection {
    /// A Cloudflare API token allowed `Zone:DNS:Edit` on the zone.
    Cloudflare {
        api_token: Redacted,
        #[serde(default)]
        api_url: Option<String>,
    },
    /// Pebble's challenge test server, for trying DNS-01 locally.
    Challtestsrv { url: String },
}

fn default_upstream_timeout() -> Duration {
    Duration::from_secs(60)
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Public API listener.
    pub listen: SocketAddr,
    #[serde(with = "humantime_serde")]
    pub request_timeout: Duration,
    /// How long in-flight requests get to finish after SIGTERM / Ctrl-C.
    #[serde(with = "humantime_serde")]
    pub shutdown_grace: Duration,
    /// Built console (`console/dist`) to serve at `/`. `None` serves the API only.
    pub console_dir: Option<PathBuf>,
    /// Built docs site (`site/app/out`) to serve at `/docs`. `None`: the docs' Markdown and
    /// llms.txt still answer; pages say how to build it.
    pub docs_dir: Option<PathBuf>,
    /// The URL people and products reach floord at, e.g. `https://usefloor.dev`. It is the
    /// OIDC issuer, so changing it invalidates tokens already issued.
    pub public_url: String,
    /// Browser origins (e.g. `https://dash.example.com`) allowed to call the API from another
    /// origin with a bearer token. Empty: only same-origin pages (the console) can.
    pub cors_origins: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: ([0, 0, 0, 0], 8080).into(),
            request_timeout: Duration::from_secs(30),
            shutdown_grace: Duration::from_secs(20),
            console_dir: None,
            docs_dir: None,
            public_url: "http://127.0.0.1:8080".into(),
            cors_origins: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct DatabaseConfig {
    pub url: Redacted,
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
    /// Apply pending migrations at startup. Turn off when migrations run as a separate
    /// deploy step (`floord migrate`).
    #[serde(default = "default_true")]
    pub run_migrations: bool,
}

#[derive(Debug, Deserialize)]
pub struct SecurityConfig {
    /// 32 random bytes, base64. Generate with `floord keygen`.
    pub master_key: Redacted,
    /// Bootstrap bearer token for the admin API until `identity` lands (Phase 1).
    pub admin_token: Redacted,
}

/// floord's MQTT broker. Devices reach it through the gateway's MQTTS (8883, which passes to
/// `listen`) or MQTT over WebSocket at `/mqtt` on floord's own listener.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct MqttSection {
    /// Plain MQTT, for the gateway and this machine; unset: no TCP listener.
    pub listen: Option<SocketAddr>,
    pub max_connections: usize,
    pub max_packet_bytes: usize,
    /// Messages a client may publish per second.
    pub publish_rate: u32,
}

impl Default for MqttSection {
    fn default() -> Self {
        Self {
            listen: Some(([127, 0, 0, 1], 1883).into()),
            max_connections: 10_000,
            max_packet_bytes: 256 * 1024,
            publish_rate: 50,
        }
    }
}

/// Messaging: email through an SMTP relay.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    /// `smtps://user:pass@host:465` or `smtp://user:pass@host:587?tls=required`; in development
    /// `smtp://127.0.0.1:1025` (Mailpit). Unset turns email off.
    pub smtp_url: Option<Redacted>,
    /// How the relay is shown in the console, e.g. `Amazon SES · ap-southeast-1`.
    pub relay: String,
    /// Hold mail from domains whose SPF or DKIM don't pass. Turn off only in development.
    pub enforce_dns: bool,
    /// The relay's SPF include (`amazonses.com`), for the SPF record domains are asked to add.
    pub spf_include: Option<String>,
    /// Where DMARC reports go, for the suggested DMARC record.
    pub dmarc_rua: Option<String>,
    /// WhatsApp through the OpenWA sidecar; unset turns WhatsApp off.
    pub whatsapp: Option<WhatsappConfig>,
    /// Push notifications through Expo; unset turns push off.
    pub push: Option<PushConfig>,
}

#[derive(Debug, Deserialize)]
pub struct PushConfig {
    #[serde(default = "default_expo_url")]
    pub expo_url: String,
    /// Expo's access token, when the Expo project requires one.
    pub access_token: Option<Redacted>,
}

fn default_expo_url() -> String {
    "https://exp.host".into()
}

#[derive(Debug, Deserialize)]
pub struct WhatsappConfig {
    /// OpenWA's API, e.g. `http://openwa:2785`.
    pub openwa_url: String,
    pub api_key: Redacted,
    /// Signs OpenWA's webhooks to floord; 16 characters or more.
    pub webhook_secret: Redacted,
    /// floord's events URL as OpenWA reaches it, e.g. `http://floord:8080/v1/whatsapp/openwa-events`.
    pub callback_url: String,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            smtp_url: None,
            relay: String::new(),
            enforce_dns: true,
            spf_include: None,
            dmarc_rua: None,
            whatsapp: None,
            push: None,
        }
    }
}

/// Where project databases and caches live.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DataConfig {
    /// Postgres server for project databases, as a superuser (it creates roles and databases and
    /// installs extensions). Defaults to `database.url`.
    pub postgres_url: Option<Redacted>,
    /// `host:port` products reach that server at; defaults to the host in the URL.
    pub postgres_host: Option<String>,
    /// Valkey as its admin (`default`) user, e.g. `redis://:password@127.0.0.1:6379`. Unset turns
    /// project caches off.
    pub valkey_url: Option<Redacted>,
    /// `host:port` products reach Valkey at; defaults to the host in the URL.
    pub valkey_host: Option<String>,
    /// S3-compatible blob storage; unset turns it off.
    pub blob: Option<BlobConfig>,
    /// Backups of the Postgres server with pgBackRest; unset turns them off.
    pub backups: Option<BackupsConfig>,
}

/// pgBackRest itself is configured in the Postgres container (deploy/pgbackrest); floord runs
/// it, schedules it and reports on it.
#[derive(Debug, Deserialize)]
pub struct BackupsConfig {
    /// Where the repository is, as shown in the console, e.g. `Cloudflare R2 · floor-backups`.
    pub repository: String,
}

/// One bucket on R2, Garage or any S3-compatible store; projects get `<project>/` in it.
#[derive(Debug, Deserialize)]
pub struct BlobConfig {
    /// Where floord reaches the store, e.g. `https://<account>.r2.cloudflarestorage.com`.
    pub endpoint: String,
    /// Where clients reach it, if different (signed URLs are bound to this host).
    pub public_endpoint: Option<String>,
    #[serde(default = "default_region")]
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: Redacted,
    /// Path-style URLs; Garage needs them, R2 accepts them.
    #[serde(default = "default_true")]
    pub path_style: bool,
    /// Shown in the console.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// What each project may keep in blob storage, in GiB (default 50).
    #[serde(default = "default_project_quota_gib")]
    pub project_quota_gib: u64,
}

fn default_project_quota_gib() -> u64 {
    50
}

fn default_region() -> String {
    "auto".into()
}

fn default_provider() -> String {
    "S3".into()
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct LogConfig {
    pub format: LogFormat,
    /// `tracing` filter directive; `RUST_LOG` overrides it when set.
    pub filter: String,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            format: LogFormat::Pretty,
            filter: "info".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Pretty,
    Json,
}

/// A string that never prints its value.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct Redacted(String);

impl Redacted {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Redacted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

fn default_max_connections() -> u32 {
    10
}

fn default_true() -> bool {
    true
}

pub const MIN_ADMIN_TOKEN_LEN: usize = 32;

impl Config {
    pub fn load(path: Option<&Path>) -> anyhow::Result<Self> {
        let mut figment = Figment::new();
        match path {
            Some(p) => {
                if !p.exists() {
                    bail!("config file {} does not exist", p.display());
                }
                figment = figment.merge(Toml::file_exact(p));
            }
            None => figment = figment.merge(Toml::file("floord.toml")),
        }
        let config: Config = figment
            .merge(Env::prefixed("FLOORD_").split("__"))
            .extract()
            .context("invalid floord configuration")?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> anyhow::Result<()> {
        if self.security.admin_token.expose().len() < MIN_ADMIN_TOKEN_LEN {
            bail!("security.admin_token must be at least {MIN_ADMIN_TOKEN_LEN} characters");
        }
        for o in &self.server.cors_origins {
            let ok = reqwest::Url::parse(o).is_ok_and(|u| {
                matches!(u.scheme(), "https" | "http")
                    && u.host_str().is_some()
                    && u.path() == "/"
                    && u.query().is_none()
                    && !o.ends_with('/')
            });
            if !ok {
                bail!("server.cors_origins: {o:?} isn't an origin like https://dash.example.com");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
mod tests {
    use super::*;
    use figment::Jail;

    #[test]
    fn env_overrides_file_and_defaults_apply() {
        Jail::expect_with(|jail| {
            jail.create_file(
                "floord.toml",
                r#"
                [database]
                url = "postgres://file"
                [security]
                master_key = "k"
                admin_token = "from-file-from-file-from-file-0000"
                "#,
            )?;
            jail.set_env("FLOORD_DATABASE__URL", "postgres://env");
            let config = Config::load(None).expect("config loads");
            assert_eq!(config.database.url.expose(), "postgres://env");
            assert_eq!(config.server.listen.port(), 8080);
            assert!(config.database.run_migrations);
            // No [mqtt] section: the broker listens on this machine only.
            assert!(config.gateway.is_none());
            assert_eq!(config.mqtt.listen, Some(([127, 0, 0, 1], 1883).into()));
            Ok(())
        });
    }

    #[test]
    fn gateway_sends_device_addresses_by_default() {
        Jail::expect_with(|jail| {
            jail.create_file(
                "floord.toml",
                r#"
                [database]
                url = "postgres://file"
                [security]
                master_key = "k"
                admin_token = "from-file-from-file-from-file-0000"
                [gateway]
                mqtts = "0.0.0.0:8883"
                mqtt_upstream = "127.0.0.1:1883"
                "#,
            )?;
            let config = Config::load(None).expect("config loads");
            assert!(config.gateway.expect("gateway").mqtt_proxy_protocol);
            Ok(())
        });
    }

    #[test]
    fn short_admin_token_rejected() {
        Jail::expect_with(|jail| {
            jail.set_env("FLOORD_DATABASE__URL", "postgres://x");
            jail.set_env("FLOORD_SECURITY__MASTER_KEY", "k");
            jail.set_env("FLOORD_SECURITY__ADMIN_TOKEN", "short");
            assert!(Config::load(None).is_err());
            Ok(())
        });
    }

    #[test]
    fn redacted_never_prints() {
        let r = Redacted("hunter2".into());
        assert_eq!(format!("{r:?}"), "<redacted>");
    }
}
