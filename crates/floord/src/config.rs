//! floord configuration: built-in defaults, then `floord.toml` (optional), then `FLOORD_*`
//! environment variables, with `__` separating sections, e.g. `FLOORD_DATABASE__URL`.
//! Secrets (`security.*`) should come from the environment, not the file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use figment::Figment;
use figment::providers::{Env, Format, Toml};
use floor_core::ProjectsDomain;
use floor_gateway::domains::hostname_of;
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
    #[serde(default)]
    pub functions: FunctionsSection,
    /// How operators sign in to the console besides a password: passkeys, a link by email,
    /// GitHub.
    #[serde(default)]
    pub sign_in: SignInSection,
    #[serde(default)]
    pub log: LogConfig,
    /// What teams pay: the prices file and Paddle. Usage is counted either way; without
    /// `[billing.paddle]` nobody can move to Paid.
    #[serde(default)]
    pub billing: BillingConfig,
}

/// Billing (docs/billing.md).
#[derive(Debug, Default, Deserialize)]
pub struct BillingConfig {
    /// A prices file to use instead of the built-in one (`crates/floord/src/billing/prices.toml`).
    pub prices: Option<std::path::PathBuf>,
    pub paddle: Option<PaddleConfig>,
}

/// Paddle Billing, Floor's merchant of record. `floord paddle-setup` makes all of these in the
/// Paddle account an API key belongs to: a client-side token, a notification destination
/// pointing at `<public_url>/v1/billing/paddle` (its secret is `webhook_secret`), a "Floor Paid"
/// product with the monthly base price (`base_price_id`), and a "Floor usage" product
/// (`usage_product_id`).
#[derive(Debug, Deserialize)]
pub struct PaddleConfig {
    /// `sandbox` (test cards, no money moves) or `production`.
    #[serde(default = "default_paddle_environment")]
    pub environment: String,
    pub api_key: Redacted,
    /// The client-side token Paddle.js opens checkout with (safe to send to browsers).
    pub client_token: String,
    pub webhook_secret: Redacted,
    pub base_price_id: String,
    pub usage_product_id: String,
}

impl PaddleConfig {
    /// A sandbox key in production (or the other way round) would only show when a team pays.
    fn check(&self) -> anyhow::Result<()> {
        let production = match self.environment.as_str() {
            "production" => true,
            "sandbox" => false,
            other => {
                bail!("billing.paddle.environment is \"sandbox\" or \"production\", not {other:?}")
            }
        };
        let key = self.api_key.expose();
        for (what, is_sandbox, is_live) in [
            (
                "api_key",
                key.starts_with("pdl_sdbx_"),
                key.starts_with("pdl_live_"),
            ),
            (
                "client_token",
                self.client_token.starts_with("test_"),
                self.client_token.starts_with("live_"),
            ),
        ] {
            if (production && is_sandbox) || (!production && is_live) {
                bail!(
                    "billing.paddle.{what} is from Paddle's other environment: billing.paddle.environment is {:?}",
                    self.environment
                );
            }
        }
        for (what, value, prefix) in [
            ("base_price_id", &self.base_price_id, "pri_"),
            ("usage_product_id", &self.usage_product_id, "pro_"),
        ] {
            if !value.starts_with(prefix) {
                bail!("billing.paddle.{what} starts with {prefix}: {value:?} doesn't");
            }
        }
        if key.is_empty() || self.webhook_secret.expose().is_empty() {
            bail!("billing.paddle needs api_key and webhook_secret");
        }
        Ok(())
    }
}

fn default_paddle_environment() -> String {
    "sandbox".into()
}

/// Email and password always work. The rest is off until set up: passkeys with `passkeys =
/// true` (nothing else needed when the console runs at `server.public_url`), a link by email
/// once `[notify] smtp_url` and a Floor-wide email sender are set, GitHub with `[sign_in.github]`.
/// `floor server install` asks for each.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SignInSection {
    /// Let operators add passkeys and sign in with them. Off by default.
    pub passkeys: bool,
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
    /// Give every project an address under this domain, `<project>.<domain>`, so its first
    /// deploy needs no hostname of its own. `*.<domain>` must point at this server, and one
    /// wildcard certificate covers it (`gateway.acme.dns`). Not the domain Floor itself is on:
    /// docs/deploys.md, Project addresses. Unset: projects get no address until they're given one.
    pub projects_domain: Option<String>,
    /// Every project on this Floor belongs to people you trust, so `projects_domain` may be the
    /// domain Floor's own hostname is under (`usefloor.dev` for `app.usefloor.dev`), or that
    /// hostname. Off by default: a stranger's page there could set cookies that Floor gets too.
    pub trusted_projects: bool,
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
    /// What one customer team's apps may take together, unless a super admin gives the team
    /// limits of its own (docs/deploys.md, Team limits). Floor's own team has none.
    pub team_apps: i64,
    pub team_memory_mb: i64,
    pub team_cpu: f64,
}

/// Projects' functions (docs/functions.md): what install-functions.sh sets up is the default.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct FunctionsSection {
    pub enabled: bool,
    /// Unset: systemd units (`floor-fn@.service`) with a gVisor sandbox in each. `gvisor`: floord
    /// runs the sandboxes itself, for containers. `process`: no sandbox at all, for development.
    pub runner: Option<String>,
    /// Instances' sockets and settings: a folder in memory that's only for them.
    pub run_dir: PathBuf,
    pub bun: PathBuf,
    /// For `runner = "gvisor"`; the units name their own.
    pub runsc: PathBuf,
    pub passt: PathBuf,
    /// The memory all instances may have together (default 60% of the machine's).
    pub memory_mb: Option<u32>,
    /// Instances starting at the same time.
    pub starts: usize,
}

impl Default for FunctionsSection {
    fn default() -> Self {
        let floor_deploys::FunctionsConfig {
            runner,
            run_dir,
            bun,
            runsc,
            passt,
            memory_mb,
            starts,
        } = floor_deploys::FunctionsConfig::default();
        Self {
            enabled: true,
            runner,
            run_dir,
            bun,
            runsc,
            passt,
            memory_mb,
            starts,
        }
    }
}

impl From<&FunctionsSection> for floor_deploys::FunctionsConfig {
    fn from(f: &FunctionsSection) -> Self {
        Self {
            runner: f.runner.clone(),
            run_dir: f.run_dir.clone(),
            bun: f.bun.clone(),
            runsc: f.runsc.clone(),
            passt: f.passt.clone(),
            memory_mb: f.memory_mb,
            starts: f.starts,
        }
    }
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
            projects_domain: None,
            trusted_projects: false,
            scheme: "https".into(),
            apps: true,
            unsandboxed_apps: false,
            apps_dir: "apps".into(),
            releases_dir: "releases".into(),
            github_audience: None,
            github_app: None,
            team_apps: 3,
            team_memory_mb: 1024,
            team_cpu: 2.0,
        }
    }
}

/// Who alerts are sent to, through Floor's own messaging.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AlertsConfig {
    /// The project whose SMS and email providers send them; unset: alerts show in the console
    /// and go to webhooks only.
    pub project: Option<String>,
    /// Phone numbers, e.g. `+923335550188`. (`whatsapp_to`, from before SMS, still reads.)
    #[serde(alias = "whatsapp_to")]
    pub sms_to: Vec<String>,
    pub email_to: Vec<String>,
    pub email_critical_only: bool,
    #[serde(with = "humantime_serde")]
    pub every: Duration,
}

impl Default for AlertsConfig {
    fn default() -> Self {
        Self {
            project: None,
            sms_to: Vec::new(),
            email_to: Vec::new(),
            email_critical_only: true,
            every: Duration::from_secs(30),
        }
    }
}

/// Hosted models (through Rig) for projects.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    /// floord's Anthropic key, used when a project has no `ANTHROPIC_API_KEY` secret
    /// (env FLOORD_AI__ANTHROPIC_API_KEY).
    pub anthropic_api_key: Option<Redacted>,
    pub anthropic_base_url: String,
    /// An OpenAI-compatible endpoint for `openai/<model>`, and floord's key for it
    /// (env FLOORD_AI__OPENAI_API_KEY).
    pub openai_api_key: Option<Redacted>,
    pub openai_base_url: String,
    /// The model projects get by default, and the one the console's assistant answers with:
    /// `claude-…` or `anthropic/<model>` (the Anthropic Messages API at `anthropic_base_url`), or
    /// `openai/<model>` (Chat Completions at `openai_base_url`).
    pub default_model: String,
    /// Let Anthropic answer with another model when one declines.
    pub fallbacks: bool,
    /// The most the console's assistant may write in one reply, reasoning included (its
    /// `max_tokens`). Models that always reason, such as SubQ Savant, want more than the default;
    /// some older OpenAI-compatible ones refuse more than about 16,000.
    pub assistant_max_tokens: u64,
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
            assistant_max_tokens: 16_000,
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
    /// MediaMTX's systemd unit (`mediamtx.service`), for floord to run only while a project has
    /// a camera. Unset or empty: MediaMTX is always running.
    pub unit: Option<String>,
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
    /// This server's public addresses, e.g. `["203.0.113.10"]`: what an address's A (and AAAA)
    /// records should hold. Empty: what `server.public_url`'s hostname resolves to.
    #[serde(default)]
    pub public_ips: Vec<std::net::IpAddr>,
    /// The hostname customers' own domains CNAME to, e.g. `domains.example.com`. It has to lead
    /// straight to this server. Unset: `server.public_url`'s.
    pub domains_host: Option<String>,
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
    /// Check each address's DNS in public DNS before asking for its certificate. Turn off for a
    /// private CA whose names public DNS doesn't know (Pebble).
    #[serde(default = "default_true")]
    pub check_dns: bool,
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
    /// The URL people and products reach floord at, e.g. `https://usefloor.dev`. It is the
    /// OIDC issuer, so changing it invalidates tokens already issued.
    pub public_url: String,
    /// The admin panel's own URL, e.g. `https://admin.usefloor.dev`: the console's `/admin`
    /// pages move there (and the console on that host opens on them). Unset: they stay on
    /// `public_url`. Both hosts serve the same console, so it needs its own gateway route and
    /// certificate, and its origin is added to the sign-in origins. The admin API
    /// (`/v1/admin/…`) and super users' tokens then work on it and nowhere else.
    pub admin_url: Option<String>,
    /// Browser origins (e.g. `https://dash.example.com`) allowed to call the API from another
    /// origin with a bearer token. Empty: only same-origin pages (the console) can.
    pub cors_origins: Vec<String>,
    /// Floor's own hosted service: early access from the landing page, approved by super admins.
    /// Off on every self-hosted Floor, whose people are the ones its super admins add.
    pub hosted: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: ([0, 0, 0, 0], 8080).into(),
            request_timeout: Duration::from_secs(30),
            shutdown_grace: Duration::from_secs(20),
            console_dir: None,
            public_url: "http://127.0.0.1:8080".into(),
            admin_url: None,
            cors_origins: Vec::new(),
            hosted: false,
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

/// Messaging: Floor's SMTP relay (its own email and projects' built-in email), Expo, and where
/// Meta's Graph API is for projects' WhatsApp numbers.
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
    /// Emails a month each project may send through the relay before adding an email provider
    /// of its own; 0 makes every project bring its own.
    pub builtin_monthly: i64,
    /// Floor's own Expo access, for projects without an Expo provider; unset: projects add one.
    pub push: Option<PushConfig>,
    /// WhatsApp through Meta's Cloud API: where Graph is, and the files kept from messages.
    pub whatsapp: Option<WhatsappConfig>,
}

/// WhatsApp through Meta's Cloud API. Every setting has a default, so the section is optional;
/// keys left from the OpenWA days (`openwa_url`, `api_key`, `webhook_secret`, `callback_url`)
/// are ignored.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct WhatsappConfig {
    /// Meta's Graph API (default `https://graph.facebook.com`).
    pub graph_url: String,
    /// The Graph API version Floor calls (default `v26.0`).
    pub graph_version: String,
    /// The largest image or document Floor keeps from a message that comes in (default 16 MiB).
    /// A larger one still arrives as `message.received`, with `media.error = "too_large"`.
    pub media_max_bytes: u64,
    /// Days a kept file stays before Floor deletes it (default 30).
    pub media_keep_days: i32,
}

impl Default for WhatsappConfig {
    fn default() -> Self {
        Self {
            graph_url: "https://graph.facebook.com".into(),
            graph_version: "v26.0".into(),
            media_max_bytes: default_media_max_bytes(),
            media_keep_days: default_media_keep_days(),
        }
    }
}

fn default_media_max_bytes() -> u64 {
    16 * 1024 * 1024
}

fn default_media_keep_days() -> i32 {
    30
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

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            smtp_url: None,
            relay: String::new(),
            enforce_dns: true,
            spf_include: None,
            dmarc_rua: None,
            builtin_monthly: 1000,
            push: None,
            whatsapp: None,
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

/// pgBackRest itself is configured where Postgres runs (/etc/pgbackrest on a server, through
/// `floor-backups`; deploy/pgbackrest in development); floord runs it, schedules it and reports on it.
#[derive(Debug, Deserialize)]
pub struct BackupsConfig {
    /// Where the repository is, as shown in the console, e.g. `Amazon S3 · floor-backups`.
    pub repository: String,
    /// Where the projects' files are copied to, for blob storage on the server's own disk
    /// (`floor-backups` sets it); unset leaves them with one copy.
    pub files: Option<FilesBackupConfig>,
}

/// An S3 bucket, and a key that may list, read, write and delete in it.
#[derive(Debug, Deserialize)]
pub struct FilesBackupConfig {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// The folder in it.
    #[serde(default = "default_files_prefix")]
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: Redacted,
    #[serde(default)]
    pub path_style: bool,
}

fn default_files_prefix() -> String {
    "files".into()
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
        if let Some(p) = &self.billing.paddle {
            p.check()?;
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
        if let Some(a) = &self.server.admin_url {
            let ok = reqwest::Url::parse(a).is_ok_and(|u| {
                matches!(u.scheme(), "https" | "http")
                    && u.host_str().is_some()
                    && u.path() == "/"
                    && u.query().is_none()
                    && !a.ends_with('/')
            });
            if !ok {
                bail!("server.admin_url: {a:?} isn't an origin like https://admin.example.com");
            }
            if a == self.server.public_url.trim_end_matches('/') {
                bail!("server.admin_url must be a different origin from server.public_url");
            }
        }
        if let Some(host) = self.gateway.as_ref().and_then(|g| g.domains_host.as_ref())
            && floor_core::validate::hostname(&host.to_ascii_lowercase()).is_err()
        {
            bail!("gateway.domains_host: {host:?} isn't a hostname like domains.example.com");
        }
        self.projects_domain()?;
        Ok(())
    }

    /// Where else browsers reach Floor: stored files and video.
    fn other_hostnames(&self) -> Vec<String> {
        [
            self.data
                .blob
                .as_ref()
                .map(|b| b.public_endpoint.as_ref().unwrap_or(&b.endpoint)),
            self.media.as_ref().map(|m| &m.whep_base),
        ]
        .into_iter()
        .flatten()
        .filter_map(|url| hostname_of(url))
        .collect()
    }

    /// The hostnames that lead to Floor itself.
    pub fn own_hostnames(&self) -> Vec<String> {
        let urls = [
            Some(&self.server.public_url),
            self.server.admin_url.as_ref(),
        ];
        urls.into_iter()
            .flatten()
            .filter_map(|url| hostname_of(url))
            .chain(self.other_hostnames())
            .collect()
    }

    /// `deploys.projects_domain`, once it's known not to be Floor's own.
    pub fn projects_domain(&self) -> anyhow::Result<Option<ProjectsDomain>> {
        let Some(domain) = &self.deploys.projects_domain else {
            return Ok(None);
        };
        let public = hostname_of(&self.server.public_url);
        let admin = self.server.admin_url.as_deref().and_then(hostname_of);
        let others = self.other_hostnames();
        let domain = ProjectsDomain::new(
            domain,
            public.as_deref(),
            admin.as_deref(),
            self.deploys.trusted_projects,
        )
        .map_err(|e| anyhow::anyhow!("deploys.projects_domain: {e}"))?
        .keeping(others.iter().map(String::as_str));
        // Trusted projects under Floor's own hostname always share its passkeys' name, set or
        // not. Asking for one there gets them nothing: Floor takes a passkey's answer only from
        // its own pages (`webauthn`).
        if let Some(rp) = &self.sign_in.passkey_rp_id
            && domain.reaches(rp)
            && public.as_ref() != Some(rp)
        {
            bail!(
                "sign_in.passkey_rp_id {rp:?} covers deploys.projects_domain ({}): a project's \
                 page could ask for people's Floor passkeys. Leave it unset, or name Floor's own \
                 hostname",
                domain.as_str()
            );
        }
        Ok(Some(domain))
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
    fn projects_get_a_domain_apart_from_floors() {
        Jail::expect_with(|jail| {
            jail.set_env("FLOORD_DATABASE__URL", "postgres://x");
            jail.set_env("FLOORD_SECURITY__MASTER_KEY", "k");
            jail.set_env("FLOORD_SECURITY__ADMIN_TOKEN", "x".repeat(32));
            jail.set_env("FLOORD_SERVER__PUBLIC_URL", "https://app.floor.example");
            jail.set_env("FLOORD_SERVER__ADMIN_URL", "https://admin.other.example");
            // Unset: projects get no address.
            assert!(
                Config::load(None)
                    .unwrap()
                    .projects_domain()
                    .unwrap()
                    .is_none()
            );
            jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", "floor-apps.example");
            let domain = Config::load(None).unwrap().projects_domain().unwrap();
            assert_eq!(domain.unwrap().address("gate"), "gate.floor-apps.example");
            // Floor's own, by either of its addresses, stops floord with the reason.
            for own in ["floor.example", "x.app.floor.example", "other.example"] {
                jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", own);
                let e = Config::load(None).unwrap_err().to_string();
                assert!(e.contains("deploys.projects_domain"), "{own}: {e}");
            }
            // With only trusted projects, the domain above Floor's is fine; one under it isn't.
            jail.set_env("FLOORD_DEPLOYS__TRUSTED_PROJECTS", "true");
            jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", "x.app.floor.example");
            assert!(Config::load(None).is_err(), "under Floor's own");
            jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", "floor.example");
            let domain = Config::load(None).unwrap().projects_domain().unwrap();
            assert_eq!(domain.unwrap().address("gate"), "gate.floor.example");
            // Passkeys for a domain that projects share would be theirs to ask for.
            jail.set_env("FLOORD_SIGN_IN__PASSKEY_RP_ID", "floor.example");
            let e = Config::load(None).unwrap_err().to_string();
            assert!(e.contains("passkey_rp_id"), "{e}");
            jail.set_env("FLOORD_SIGN_IN__PASSKEY_RP_ID", "app.floor.example");
            assert!(Config::load(None).is_ok());
            // So is Floor's own hostname, but not the admin panel's.
            jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", "app.floor.example");
            let domain = Config::load(None).unwrap().projects_domain().unwrap();
            assert_eq!(domain.unwrap().address("gate"), "gate.app.floor.example");
            jail.set_env("FLOORD_DEPLOYS__PROJECTS_DOMAIN", "admin.other.example");
            assert!(Config::load(None).is_err(), "the admin panel's");
            Ok(())
        });
    }

    #[test]
    fn customers_domains_point_at_a_hostname() {
        Jail::expect_with(|jail| {
            jail.set_env("FLOORD_DATABASE__URL", "postgres://x");
            jail.set_env("FLOORD_SECURITY__MASTER_KEY", "k");
            jail.set_env("FLOORD_SECURITY__ADMIN_TOKEN", "x".repeat(32));
            jail.set_env("FLOORD_GATEWAY__DOMAINS_HOST", "domains.floor.example");
            assert!(Config::load(None).is_ok());
            jail.set_env(
                "FLOORD_GATEWAY__DOMAINS_HOST",
                "https://domains.floor.example",
            );
            let e = Config::load(None).unwrap_err().to_string();
            assert!(e.contains("gateway.domains_host"), "{e}");
            Ok(())
        });
    }

    #[test]
    fn admin_url_must_be_an_origin_apart_from_public_url() {
        Jail::expect_with(|jail| {
            jail.set_env("FLOORD_DATABASE__URL", "postgres://x");
            jail.set_env("FLOORD_SECURITY__MASTER_KEY", "k");
            jail.set_env(
                "FLOORD_SECURITY__ADMIN_TOKEN",
                "from-file-from-file-from-file-0000",
            );
            jail.set_env("FLOORD_SERVER__PUBLIC_URL", "https://app.example.com");
            // Unset: the admin panel stays on public_url.
            assert_eq!(
                Config::load(None).expect("config loads").server.admin_url,
                None
            );
            jail.set_env("FLOORD_SERVER__ADMIN_URL", "https://admin.example.com");
            let config = Config::load(None).expect("config loads");
            assert_eq!(
                config.server.admin_url.as_deref(),
                Some("https://admin.example.com")
            );
            // Not an origin (a path), and not public_url itself.
            for bad in ["https://admin.example.com/panel", "https://app.example.com"] {
                jail.set_env("FLOORD_SERVER__ADMIN_URL", bad);
                assert!(Config::load(None).is_err(), "{bad} should be refused");
            }
            Ok(())
        });
    }

    #[test]
    fn redacted_never_prints() {
        let r = Redacted("hunter2".into());
        assert_eq!(format!("{r:?}"), "<redacted>");
    }
}
