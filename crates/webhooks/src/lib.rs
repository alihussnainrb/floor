//! Floor webhooks module: signed HTTP callbacks from Floor to products.
//!
//! Other modules call [`WebhooksState::emit`] when something happens (a device goes offline, a
//! command is answered, a message bounces). The event is stored, one delivery is queued
//! for every enabled endpoint of the project whose filter matches, and a worker posts them:
//!
//! ```text
//! POST <endpoint url>
//! Content-Type: application/json
//! Floor-Event: device.offline
//! Floor-Delivery: <delivery id>
//! Floor-Signature: t=<unix seconds>,v1=<hex HMAC-SHA256(secret, "<t>.<body>")>
//!
//! {"id": "<event id>", "type": "device.offline", "project": "sl", "created_at": "…", "data": {…}}
//! ```
//!
//! A 2xx answer within 10 seconds counts as delivered. Anything else is retried with backoff
//! (30 s, 2 min, 10 min, 30 min, 2 h, 6 h, 15 h: 8 attempts over about 24 hours), then the
//! delivery is failed and can be redelivered by hand.
//!
//! Each event also goes, as it happens, to whoever [`WebhooksState::listen`]s in this process: the
//! engine hands them to product backends with an `#[event]` trigger.

pub mod deliver;
pub mod endpoints;
pub mod http;

use std::sync::Arc;
use std::time::Duration;

use floor_core::{Result, SecretBox};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::Notify;
use uuid::Uuid;

#[derive(Clone)]
pub struct WebhooksState {
    pub db: PgPool,
    pub secrets: SecretBox,
    http: reqwest::Client,
    /// Wakes the worker when deliveries are queued or a slot frees up.
    wake: Arc<Notify>,
    /// Deliveries in flight at once, across all projects.
    slots: Arc<tokio::sync::Semaphore>,
    /// Allow endpoints on private networks (loopback, LAN, Docker names): only for development,
    /// since anything a project's token registers would otherwise reach floord's own network.
    allow_private: bool,
    /// Every event as it's emitted, for in-process listeners.
    live: tokio::sync::broadcast::Sender<Arc<LiveEvent>>,
}

/// An event as it's emitted: its project, type and data, with the id and time its webhook
/// deliveries carry.
#[derive(Debug, Clone)]
pub struct LiveEvent {
    pub id: Uuid,
    pub at: OffsetDateTime,
    pub project: String,
    pub kind: String,
    pub data: serde_json::Value,
}

impl WebhooksState {
    pub fn new(db: PgPool, secrets: SecretBox) -> anyhow::Result<Self> {
        Self::build(db, secrets, false)
    }

    /// Endpoints may be on private networks too (development).
    pub fn allowing_private_endpoints(self) -> anyhow::Result<Self> {
        let live = self.live.clone();
        let mut s = Self::build(self.db, self.secrets, true)?;
        s.live = live;
        Ok(s)
    }

    /// Every event from now on, as it's emitted (for all projects). A slow listener misses
    /// events rather than holding emitters up.
    pub fn listen(&self) -> tokio::sync::broadcast::Receiver<Arc<LiveEvent>> {
        self.live.subscribe()
    }

    fn build(db: PgPool, secrets: SecretBox, allow_private: bool) -> anyhow::Result<Self> {
        let mut http = reqwest::Client::builder()
            .user_agent("Floor-Webhooks/1")
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none());
        if !allow_private {
            // Names resolve to public addresses only, and the connection goes to exactly those.
            http = http.dns_resolver(Arc::new(floor_core::net::PublicResolver));
        }
        Ok(Self {
            db,
            secrets,
            http: http.build()?,
            wake: Arc::default(),
            slots: Arc::new(tokio::sync::Semaphore::new(64)),
            allow_private,
            live: tokio::sync::broadcast::channel(1024).0,
        })
    }

    /// Whether `url` may be delivered to: a private IP address only when allowed.
    pub(crate) fn check_target(&self, url: &str) -> Result<(), String> {
        if self.allow_private {
            return Ok(());
        }
        floor_core::net::check_url(&floor_core::net::url_lite::Url(url))
    }

    /// Record an event for `project` and queue it for every matching endpoint. Returns how many
    /// deliveries were queued. Failures are logged, not returned: the caller's work stands.
    pub async fn emit(&self, project: &str, kind: &str, data: serde_json::Value) -> usize {
        let id = Uuid::now_v7();
        if self.live.receiver_count() > 0 {
            let _ = self.live.send(Arc::new(LiveEvent {
                id,
                at: OffsetDateTime::now_utc(),
                project: project.to_owned(),
                kind: kind.to_owned(),
                data: data.clone(),
            }));
        }
        match deliver::emit(self, id, project, kind, data, None).await {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(%project, event = %kind, error = %e, "queueing webhook event failed");
                0
            }
        }
    }

    pub fn spawn_worker(&self) {
        deliver::spawn(self.clone());
    }
}

/// Event types and patterns: `device.offline`, `device.*`, `*`.
pub fn matches(patterns: &[String], kind: &str) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|p| {
            p == "*"
                || p == kind
                || p.strip_suffix(".*").is_some_and(|prefix| {
                    kind.starts_with(prefix) && kind[prefix.len()..].starts_with('.')
                })
        })
}

pub(crate) fn check_patterns(patterns: &[String]) -> Result<()> {
    let ok = |p: &str| {
        p == "*"
            || p.strip_suffix(".*").unwrap_or(p).split('.').all(|seg| {
                !seg.is_empty()
                    && seg
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            })
    };
    if patterns.len() > 50 {
        return Err(floor_core::Error::invalid("at most 50 event filters"));
    }
    match patterns.iter().find(|p| !ok(p)) {
        Some(bad) => Err(floor_core::Error::invalid(format!(
            "event filter {bad:?} must be an event type like device.offline, a prefix like device.*, or *"
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let p = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(matches(&[], "device.offline"));
        assert!(matches(&p(&["device.*"]), "device.offline"));
        assert!(!matches(&p(&["device.*"]), "devices.offline"));
        assert!(!matches(&p(&["device.*"]), "message.received"));
        assert!(matches(
            &p(&["message.received", "device.offline"]),
            "device.offline"
        ));
        assert!(matches(&p(&["*"]), "anything.at.all"));
        assert!(check_patterns(&p(&["device.*", "message.status", "*"])).is_ok());
        assert!(check_patterns(&p(&["Device.*"])).is_err());
        assert!(check_patterns(&p(&["device..x"])).is_err());
    }
}
