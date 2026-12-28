//! Floor gateway: the front door of a Floor server.
//!
//! - **HTTP (80)** answers ACME challenges and redirects to HTTPS.
//! - **HTTPS (443)** ends TLS with the hostname's certificate (HTTP/1.1 and HTTP/2) and passes
//!   each request on by its route: a product's upstream servers (round robin, health checked),
//!   floord itself (API, console, sign-in), MediaMTX (WHEP playback, a project's paths only), or a
//!   redirect. Websockets pass through.
//! - **MQTTS (8883)** ends TLS for MQTT hostnames and passes the connection to floord's broker.
//!
//! Certificates come from Let's Encrypt (any ACME CA) over HTTP-01, or are self-signed when no
//! ACME directory is configured (development). An address's certificate is requested once its
//! DNS points here (see [`domains`]). Routes can carry a per-client rate limit. Every
//! request goes to the access log, metrics, the recent-requests list and per-minute traffic.
//!
//! Built on hyper and rustls inside floord rather than Pingora: Pingora 0.8's rustls backend
//! can't pick a certificate per hostname, and its other TLS backends need native OpenSSL or
//! BoringSSL builds. See docs/gateway.md.

pub mod certs;
mod connect;
mod conns;
pub mod dns;
pub mod domains;
pub mod functions;
pub mod http;
mod limit;
mod mqtts;
pub mod own;
mod proxy;
pub mod routes;
mod table;
pub mod traffic;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::Context;
use floor::api::{GatewayOverview, RouteKind};
use floor_core::{Result, SecretBox};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use ipnet::IpNet;
use rustls::crypto::CryptoProvider;
use sqlx::PgPool;
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tokio_rustls::TlsAcceptor;

use crate::certs::CertStore;
use crate::connect::Connect;
pub use crate::connect::PortCheck;
use crate::limit::Limiter;
use crate::proxy::Conn;
pub use crate::proxy::{BoxError, ProxyBody};
use crate::table::{RouteTable, Upstream};
use crate::traffic::Traffic;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// Plain HTTP: ACME challenges and redirects (`0.0.0.0:80`). `None` turns it off.
    pub http: Option<SocketAddr>,
    /// HTTPS (`0.0.0.0:443`).
    pub https: Option<SocketAddr>,
    /// MQTT over TLS (`0.0.0.0:8883`).
    pub mqtts: Option<SocketAddr>,
    /// floord's own API listener, for `floor` routes, e.g. `http://127.0.0.1:8080`.
    pub floor_upstream: String,
    /// MediaMTX's WebRTC listener, for `media` routes, e.g. `http://127.0.0.1:8889`.
    pub media_upstream: Option<String>,
    /// floord's plain MQTT listener, `127.0.0.1:1883`.
    pub mqtt_upstream: Option<String>,
    /// Send a PROXY protocol v2 header with the device's address (the broker reads it from
    /// this machine).
    pub mqtt_proxy_protocol: bool,
    /// Redirect plain HTTP to HTTPS. Off only in development.
    pub redirect_http: bool,
    /// Proxies whose `CF-Connecting-IP` / `X-Forwarded-For` are believed (Cloudflare's ranges).
    pub trusted_proxies: Vec<IpNet>,
    /// How long an upstream gets to start answering.
    pub upstream_timeout: Duration,
    /// Let's Encrypt (or another ACME CA); `None` makes self-signed certificates.
    pub acme: Option<AcmeConfig>,
    /// Wildcard certificates to hold (`*.preview.example.com`). Hostnames one label under one
    /// are served with it instead of a certificate of their own. With ACME they need
    /// `acme.dns`; without it each hostname still gets its own.
    pub wildcards: Vec<String>,
    /// Where projects get addresses of their own (`deploys.projects_domain`).
    pub projects_domain: Option<floor_core::ProjectsDomain>,
    /// floord's own hostname (from `server.public_url`). Subdomains are told to CNAME to it,
    /// and what it resolves to is taken as this server's address unless `public_ips` says.
    pub server_hostname: Option<String>,
    /// This server's public addresses, which addresses' A and AAAA records should hold. Empty:
    /// what `server_hostname` resolves to.
    pub public_ips: Vec<IpAddr>,
    /// The hostname customers' domains are told to CNAME to, when it isn't `server_hostname`.
    pub domains_host: Option<String>,
    /// Names no project may add as a domain of its own, nor any under them: Floor's own.
    pub kept_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AcmeConfig {
    /// `https://acme-v02.api.letsencrypt.org/directory`.
    pub directory: String,
    /// `mailto:ops@example.com`.
    pub contact: Vec<String>,
    /// Trust this root for the ACME server (Pebble in tests).
    pub ca_pem: Option<PathBuf>,
    /// Where DNS-01 records go; needed for wildcard certificates.
    pub dns: Option<dns::DnsProvider>,
    /// Look each address up in public DNS first, and ask for its certificate only once it
    /// points here. Off for a private CA whose names public DNS doesn't know (Pebble).
    pub check_dns: bool,
}

pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// Cloudflare's published edge ranges (https://www.cloudflare.com/ips/).
const CLOUDFLARE: &[&str] = &[
    "173.245.48.0/20",
    "103.21.244.0/22",
    "103.22.200.0/22",
    "103.31.4.0/22",
    "141.101.64.0/18",
    "108.162.192.0/18",
    "190.93.240.0/20",
    "188.114.96.0/20",
    "197.234.240.0/22",
    "198.41.128.0/17",
    "162.158.0.0/15",
    "104.16.0.0/13",
    "104.24.0.0/14",
    "172.64.0.0/13",
    "131.0.72.0/22",
    "2400:cb00::/32",
    "2606:4700::/32",
    "2803:f800::/32",
    "2405:b500::/32",
    "2405:8100::/32",
    "2a06:98c0::/29",
    "2c0f:f248::/32",
];

/// Open connections per listener at most.
const MAX_CONNECTIONS: usize = 10_000;

/// Whether `ip` is one of Cloudflare's addresses (only those set `CF-Connecting-IP`).
pub(crate) fn is_cloudflare(ip: IpAddr) -> bool {
    CLOUDFLARE
        .iter()
        .filter_map(|c| c.parse::<IpNet>().ok())
        .any(|n| n.contains(&ip))
}

/// Parse `trusted_proxies`: CIDRs, single addresses, or `cloudflare` for Cloudflare's ranges.
pub fn parse_trusted(list: &[String]) -> anyhow::Result<Vec<IpNet>> {
    let mut out = Vec::new();
    for item in list {
        let item = item.trim();
        if item.eq_ignore_ascii_case("cloudflare") {
            out.extend(
                CLOUDFLARE
                    .iter()
                    .map(|c| c.parse::<IpNet>().expect("valid range")),
            );
        } else if let Ok(net) = item.parse::<IpNet>() {
            out.push(net);
        } else {
            let ip: IpAddr = item
                .parse()
                .with_context(|| format!("trusted proxy {item:?} is not a CIDR or address"))?;
            out.push(IpNet::from(ip));
        }
    }
    Ok(out)
}

impl GatewayConfig {
    /// Listeners off: routes can be edited, nothing is served.
    pub fn off(floor_upstream: String) -> Self {
        Self {
            http: None,
            https: None,
            mqtts: None,
            floor_upstream,
            media_upstream: None,
            mqtt_upstream: None,
            mqtt_proxy_protocol: true,
            redirect_http: true,
            trusted_proxies: vec![],
            upstream_timeout: Duration::from_secs(60),
            acme: None,
            wildcards: vec![],
            projects_domain: None,
            server_hostname: None,
            public_ips: vec![],
            domains_host: None,
            kept_names: vec![],
        }
    }

    /// The hostname that stands for this server in DNS.
    pub(crate) fn points_at(&self) -> Option<&str> {
        self.domains_host
            .as_deref()
            .or(self.server_hostname.as_deref())
    }

    /// Whether Floor compares addresses' DNS with this server at all.
    pub(crate) fn compares_dns(&self) -> bool {
        self.acme.as_ref().is_some_and(|a| a.check_dns)
    }

    pub fn enabled(&self) -> bool {
        self.http.is_some() || self.https.is_some() || self.mqtts.is_some()
    }
}

type HttpClient = Client<hyper_rustls::HttpsConnector<Connect>, ProxyBody>;

#[derive(Clone)]
pub struct GatewayState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<GatewayConfig>,
    table: Arc<RwLock<Arc<RouteTable>>>,
    certs: Arc<CertStore>,
    /// HTTP-01 token → key authorization, while an order is open.
    challenges: Arc<Mutex<HashMap<String, String>>>,
    traffic: Arc<Traffic>,
    limiter: Arc<Limiter>,
    /// Upstream URL → answered the last health check.
    health: Arc<RwLock<HashMap<String, bool>>>,
    /// Wakes the certificate worker.
    wake: Arc<Notify>,
    /// Each address's last DNS check.
    domains: Arc<domains::Domains>,
    /// The fingerprint of the routes the table was last built from.
    loaded: Arc<std::sync::atomic::AtomicU64>,
    acme_account: Arc<tokio::sync::Mutex<Option<instant_acme::Account>>>,
    mqtt_open: Arc<AtomicI64>,
    floor: Upstream,
    media: Option<Upstream>,
    client: HttpClient,
    provider: Arc<CryptoProvider>,
    /// Told of each request an app's upstream is about to get (idle apps sleep and wake).
    activity: Arc<RwLock<Option<UpstreamActivity>>>,
    /// Who runs functions; none on a server where they're off.
    functions: Arc<RwLock<Option<functions::SharedFunctions>>>,
    instances: functions::InstanceClient,
    /// Says who holds a port on this machine before a connection to it is used.
    port_check: Arc<RwLock<Option<PortCheck>>>,
    /// Where names are looked up.
    names: Arc<dyn domains::Names>,
    /// Told when a customer's domain stops pointing here, and when Floor lets it go.
    domain_news: Arc<RwLock<Option<own::Listener>>>,
}

/// A request is about to go to this upstream: note it. A future comes back when the app must
/// start first (it was stopped for being idle); the request waits for it.
pub type UpstreamActivity = Arc<
    dyn Fn(&str) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>>
        + Send
        + Sync,
>;

impl GatewayState {
    pub fn new(db: PgPool, secrets: SecretBox, config: GatewayConfig) -> anyhow::Result<Self> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        // Floor links both ring and aws-lc-rs, so rustls can't pick a process default on its own,
        // and instant-acme's HTTP client asks for one. A no-op if floord already set it.
        let _ = CryptoProvider::install_default(rustls::crypto::aws_lc_rs::default_provider());
        let floor = Upstream::parse(&config.floor_upstream)
            .map_err(|e| anyhow::anyhow!("gateway.floor_upstream: {e}"))?;
        let media = config
            .media_upstream
            .as_deref()
            .map(Upstream::parse)
            .transpose()
            .map_err(|e| anyhow::anyhow!("gateway.media_upstream: {e}"))?;
        let port_check: Arc<RwLock<Option<PortCheck>>> = Arc::default();
        let mut http = HttpConnector::new();
        http.set_connect_timeout(Some(Duration::from_secs(5)));
        http.set_nodelay(true);
        http.enforce_http(false);
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(provider.clone())?
            .https_or_http()
            .enable_http1()
            .wrap_connector(Connect::new(http, port_check.clone()));
        let client = Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(32)
            .build(https);
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            table: Arc::default(),
            certs: Arc::new(CertStore::new(provider.clone())),
            challenges: Arc::default(),
            traffic: Arc::default(),
            limiter: Arc::default(),
            health: Arc::default(),
            wake: Arc::default(),
            domains: Arc::default(),
            loaded: Arc::default(),
            acme_account: Arc::default(),
            mqtt_open: Arc::default(),
            floor,
            media,
            client,
            provider,
            activity: Arc::default(),
            functions: Arc::default(),
            instances: functions::client(),
            port_check,
            names: Arc::new(domains::PublicDns),
            domain_news: Arc::default(),
        })
    }

    /// Look names up here instead of in public DNS (tests).
    pub fn with_names(mut self, names: Arc<dyn domains::Names>) -> Self {
        self.names = names;
        self
    }

    pub(crate) fn names(&self) -> Arc<dyn domains::Names> {
        self.names.clone()
    }

    /// Who tells a team about its domains (floord, by email).
    pub fn set_domain_news(&self, f: own::Listener) {
        *self.domain_news.write().expect("domain news lock") = Some(f);
    }

    pub(crate) fn domain_news(&self) -> Option<own::Listener> {
        self.domain_news.read().expect("domain news lock").clone()
    }

    /// Who runs functions, for `functions` routes.
    pub fn set_functions(&self, f: Arc<dyn functions::Functions>) {
        *self.functions.write().expect("functions lock") = Some(f);
        // Their routes serve from now on.
        self.loaded.store(0, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn functions(&self) -> Option<functions::SharedFunctions> {
        self.functions.read().expect("functions lock").clone()
    }

    /// Who hears of requests to apps' upstreams (floord's deploys, for idle apps).
    pub fn set_activity(&self, f: UpstreamActivity) {
        *self.activity.write().expect("activity lock") = Some(f);
    }

    /// Who knows which app each port on this machine belongs to (floord's deploys).
    pub fn set_port_check(&self, f: PortCheck) {
        *self.port_check.write().expect("port check lock") = Some(f);
    }

    pub(crate) fn activity(&self) -> Option<UpstreamActivity> {
        self.activity.read().expect("activity lock").clone()
    }

    pub(crate) fn table(&self) -> Arc<RouteTable> {
        self.table.read().expect("table lock").clone()
    }

    pub(crate) fn is_healthy(&self, url: &str) -> bool {
        self.health
            .read()
            .expect("health lock")
            .get(url)
            .copied()
            .unwrap_or(true)
    }

    pub(crate) fn mark_down(&self, url: &str) {
        let was = self
            .health
            .write()
            .expect("health lock")
            .insert(url.to_owned(), false);
        if was != Some(false) {
            tracing::warn!(upstream = %url, "upstream unreachable");
        }
    }

    pub(crate) fn trusts(&self, peer: IpAddr) -> bool {
        self.config
            .trusted_proxies
            .iter()
            .any(|n| n.contains(&peer))
    }

    /// Rebuild the routing table from the database and wake the certificate worker, when the
    /// routes, their projects' hostnames or the projects called there changed since last time.
    pub async fn reload(&self) -> anyhow::Result<()> {
        let rows = routes::routing_rows(&self.db).await?;
        let addresses = self.addresses().await?;
        let print = routes::fingerprint(&rows, &addresses);
        let last = self
            .loaded
            .swap(print, std::sync::atomic::Ordering::Relaxed);
        if last == print && last != 0 {
            return Ok(());
        }
        let list = rows
            .iter()
            .filter_map(|r| routes::to_route(self, r))
            .collect();
        *self.table.write().expect("table lock") =
            Arc::new(RouteTable::new(list).with_addresses(addresses));
        self.wake.notify_one();
        Ok(())
    }

    /// The hostnames of projects whose devices or users call Floor there: (hostname, project, whether it's on Floor's
    /// domain).
    async fn addresses(&self) -> anyhow::Result<Vec<(String, String, bool)>> {
        let rows: Vec<(String, String, bool)> = sqlx::query_as(
            "SELECT h.hostname, v.slug, h.from_floor
               FROM core.addressed_projects v JOIN core.project_hostnames h ON h.project_id = v.id
              ORDER BY h.hostname",
        )
        .fetch_all(&self.db)
        .await?;
        let domain = self.config.projects_domain.as_ref();
        Ok(rows
            .into_iter()
            // Floor's own hostname serves every project, even if one lists it.
            .filter(|(host, ..)| self.config.server_hostname.as_ref() != Some(host))
            .map(|(host, slug, from_floor)| {
                let on_floors = from_floor || domain.is_some_and(|d| d.address(&slug) == host);
                (host, slug, on_floors)
            })
            .collect())
    }

    pub(crate) async fn reload_or_log(&self) {
        if let Err(e) = self.reload().await {
            tracing::warn!(error = %e, "reloading gateway routes failed");
        }
    }

    /// Background work: certificates, upstream health, traffic totals. Nothing when the gateway
    /// has no listeners.
    pub fn spawn_workers(&self) {
        if !self.config.enabled() {
            return;
        }
        certs::spawn(self.clone());
        own::spawn(self.clone());
        if self.config.compares_dns() {
            domains::spawn(self.clone());
        }
        let state = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            loop {
                tick.tick().await;
                // Also picks up hostnames that left a project.
                state.reload_or_log().await;
                check_health(&state).await;
            }
        });
        let state = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            let mut n: u64 = 0;
            loop {
                tick.tick().await;
                n += 1;
                if let Err(e) = state.traffic.flush(&state.db, false).await {
                    tracing::warn!(error = %e, "writing gateway traffic failed");
                }
                let now = time::OffsetDateTime::now_utc().unix_timestamp().max(0) as u64;
                state.limiter.sweep(now);
                if n % 240 == 1
                    && let Err(e) = traffic::prune(&state.db).await
                {
                    tracing::warn!(error = %e, "pruning gateway traffic failed");
                }
            }
        });
    }

    /// Run the listeners until `stop`, then let open requests finish.
    pub async fn serve(self, mut stop: watch::Receiver<bool>) -> anyhow::Result<()> {
        if !self.config.enabled() {
            let _ = stop.wait_for(|s| *s).await;
            return Ok(());
        }
        self.reload().await.context("loading gateway routes")?;
        certs::load_all(&self)
            .await
            .context("loading certificates")?;
        let mut tasks = tokio::task::JoinSet::new();
        if let Some(addr) = self.config.http {
            let listener = bind(addr, "http").await?;
            tasks.spawn(serve_http(self.clone(), listener, None, stop.clone()));
        }
        if let Some(addr) = self.config.https {
            let listener = bind(addr, "https").await?;
            let acceptor = self.acceptor(vec![b"h2".to_vec(), b"http/1.1".to_vec()])?;
            tasks.spawn(serve_http(
                self.clone(),
                listener,
                Some(acceptor),
                stop.clone(),
            ));
        }
        if let (Some(addr), Some(_)) = (self.config.mqtts, &self.config.mqtt_upstream) {
            let listener = bind(addr, "mqtts").await?;
            let acceptor = self.acceptor(vec![])?;
            tasks.spawn(mqtts::serve(self.clone(), listener, acceptor, stop.clone()));
        }
        while let Some(res) = tasks.join_next().await {
            res??;
        }
        self.traffic.flush(&self.db, true).await?;
        Ok(())
    }

    fn acceptor(&self, alpn: Vec<Vec<u8>>) -> anyhow::Result<TlsAcceptor> {
        let mut cfg = rustls::ServerConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(self.certs.clone());
        cfg.alpn_protocols = alpn;
        Ok(TlsAcceptor::from(Arc::new(cfg)))
    }

    /// The listeners and certificate summary for the console.
    pub async fn overview(&self) -> Result<GatewayOverview> {
        let (routes, hostnames): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(DISTINCT hostname) FROM gateway.routes WHERE enabled",
        )
        .fetch_one(&self.db)
        .await?;
        let (active, failing, expiring): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE status = 'active' AND not_after > now()),
                    count(*) FILTER (WHERE status = 'failed' OR last_error IS NOT NULL),
                    count(*) FILTER (WHERE status = 'active'
                                       AND not_after < now() + interval '14 days')
               FROM gateway.certificates c
              WHERE EXISTS (SELECT 1 FROM gateway.routes r
                             WHERE r.hostname = c.hostname AND r.enabled)",
        )
        .fetch_one(&self.db)
        .await?;
        let (requests, errors): (i64, i64) = sqlx::query_as(
            "SELECT coalesce(sum(requests), 0)::bigint,
                    coalesce(sum(client_errors + server_errors), 0)::bigint
               FROM gateway.traffic WHERE minute >= now() - interval '24 hours'",
        )
        .fetch_one(&self.db)
        .await?;
        let c = &self.config;
        Ok(GatewayOverview {
            enabled: c.enabled(),
            http: c.http.map(|a| a.to_string()),
            https: c.https.map(|a| a.to_string()),
            mqtts: c
                .mqtts
                .filter(|_| c.mqtt_upstream.is_some())
                .map(|a| a.to_string()),
            certificates: if c.acme.is_some() {
                "acme".into()
            } else {
                "self_signed".into()
            },
            acme_directory: c.acme.as_ref().map(|a| a.directory.clone()),
            redirect_http: c.redirect_http,
            routes,
            hostnames,
            certificates_active: active,
            certificates_failing: failing,
            certificates_expiring: expiring,
            requests_24h: requests,
            errors_24h: errors,
            mqtt_connections: self.mqtt_open.load(std::sync::atomic::Ordering::Relaxed),
        })
    }

    /// Recent requests through the gateway, newest first.
    pub fn recent_requests(
        &self,
        host: Option<&str>,
        project: Option<&str>,
        errors_only: bool,
        limit: usize,
    ) -> Vec<floor::api::GatewayRequest> {
        self.traffic.recent(host, project, errors_only, limit)
    }
}

/// Resolves once floord is shutting down.
pub(crate) async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|s| *s).await;
}

async fn bind(addr: SocketAddr, what: &str) -> anyhow::Result<TcpListener> {
    let l = TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding the gateway {what} listener on {addr}"))?;
    tracing::info!(%addr, "gateway {what} listening");
    Ok(l)
}

async fn serve_http(
    state: GatewayState,
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let graceful = GracefulShutdown::new();
    // A cap on open connections per listener: past it, new ones are closed at once rather than
    // using up floord's file descriptors.
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    let per_address = conns::PerAddress::default();
    loop {
        let (tcp, peer) = tokio::select! {
            r = listener.accept() => match r {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(error = %e, "gateway accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            () = stopped(&mut stop) => break,
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            tracing::warn!(%peer, "too many open connections; closing a new one");
            continue;
        };
        // One address can't take all the slots (Cloudflare's, which carry everyone's
        // traffic, and this machine's aren't counted).
        let ip = peer.ip().to_canonical();
        let mine = if ip.is_loopback() || is_cloudflare(ip) {
            None
        } else {
            match per_address.acquire(ip, conns::PER_ADDRESS) {
                Some(s) => Some(s),
                None => {
                    tracing::debug!(%peer, "this address has too many open connections");
                    continue;
                }
            }
        };
        let _ = tcp.set_nodelay(true);
        // Nothing moving for a while closes it: idle HTTP/2 and keep-alive connections, and
        // clients that stopped sending or reading.
        let tcp = conns::IdleIo::new(tcp, conns::IDLE);
        let watcher = graceful.watcher();
        let state = state.clone();
        let tls = tls.clone();
        tokio::spawn(async move {
            let _slot = (slot, mine);
            let conn = Conn {
                peer,
                tls: tls.is_some(),
            };
            let svc =
                hyper::service::service_fn(move |req| proxy::handle(state.clone(), conn, req));
            let mut builder = auto::Builder::new(TokioExecutor::new());
            // Without a timer hyper doesn't enforce the header timeout: a client sending its
            // headers a byte a minute (slowloris) would hold the connection for ever.
            builder
                .http1()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(20));
            // No HTTP/2 pings: they would keep an idle connection open for ever. A dead peer's
            // connection goes once it has been idle for `conns::IDLE`.
            builder
                .http2()
                .timer(TokioTimer::new())
                .max_concurrent_streams(250);
            let result = match tls {
                Some(acceptor) => {
                    let stream =
                        match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp))
                            .await
                        {
                            Ok(Ok(s)) => s,
                            Ok(Err(e)) => {
                                tracing::debug!(%peer, error = %e, "TLS handshake failed");
                                return;
                            }
                            Err(_) => return,
                        };
                    watcher
                        .watch(
                            builder
                                .serve_connection_with_upgrades(TokioIo::new(stream), svc)
                                .into_owned(),
                        )
                        .await
                }
                None => {
                    watcher
                        .watch(
                            builder
                                .serve_connection_with_upgrades(TokioIo::new(tcp), svc)
                                .into_owned(),
                        )
                        .await
                }
            };
            if let Err(e) = result {
                tracing::debug!(%peer, error = %e, "gateway connection ended");
            }
        });
    }
    graceful.shutdown().await;
    Ok(())
}

/// TCP-connect to every upstream in use; remember who answered.
async fn check_health(state: &GatewayState) {
    let table = state.table();
    let mut targets: HashSet<(String, String)> = HashSet::new();
    for r in table.routes() {
        match r.kind {
            RouteKind::Upstream => {
                for u in &r.upstreams {
                    targets.insert((u.url.clone(), u.socket_addr()));
                }
            }
            RouteKind::Floor => {
                targets.insert((state.floor.url.clone(), state.floor.socket_addr()));
            }
            RouteKind::Media => {
                if let Some(m) = &state.media {
                    targets.insert((m.url.clone(), m.socket_addr()));
                }
            }
            // Functions run when they're asked for: not running is fine.
            RouteKind::Mqtt | RouteKind::Redirect | RouteKind::Functions => {}
        }
    }
    let checks = targets.into_iter().map(|(url, addr)| async move {
        let ok = matches!(
            tokio::time::timeout(Duration::from_secs(2), tokio::net::TcpStream::connect(addr))
                .await,
            Ok(Ok(_))
        );
        (url, ok)
    });
    let results = futures_join_all(checks).await;
    let mut health = state.health.write().expect("health lock");
    for (url, ok) in results {
        let was = health.insert(url.clone(), ok);
        match (was, ok) {
            (Some(false), true) => tracing::info!(upstream = %url, "upstream is back"),
            (Some(true) | None, false) => tracing::warn!(upstream = %url, "upstream unreachable"),
            _ => {}
        }
    }
}

/// Run futures concurrently and collect their outputs.
async fn futures_join_all<F: std::future::Future + Send + 'static>(
    futs: impl Iterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let mut set = tokio::task::JoinSet::new();
    for f in futs {
        set.spawn(f);
    }
    let mut out = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(v) = r {
            out.push(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_proxies_parse() {
        let nets =
            parse_trusted(&["cloudflare".into(), "10.0.0.0/8".into(), "::1".into()]).unwrap();
        assert!(
            nets.iter()
                .any(|n| n.contains(&"104.16.1.1".parse::<IpAddr>().unwrap()))
        );
        assert!(
            nets.iter()
                .any(|n| n.contains(&"10.2.3.4".parse::<IpAddr>().unwrap()))
        );
        assert!(
            nets.iter()
                .any(|n| n.contains(&"::1".parse::<IpAddr>().unwrap()))
        );
        assert!(parse_trusted(&["nope".into()]).is_err());
    }
}
