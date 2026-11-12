//! Floor webhooks module: signed HTTP callbacks from Floor to products.
//!
//! Other modules call [`WebhooksState::emit`] when something happens (a device goes offline, a
//! command is answered, a WhatsApp message arrives). The event is stored, one delivery is queued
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

pub mod deliver;
pub mod endpoints;
pub mod http;

use std::sync::Arc;
use std::time::Duration;

use floor_core::{Result, SecretBox};
use sqlx::PgPool;
use tokio::sync::Notify;

#[derive(Clone)]
pub struct WebhooksState {
    pub db: PgPool,
    pub secrets: SecretBox,
    http: reqwest::Client,
    /// Wakes the worker when deliveries are queued.
    wake: Arc<Notify>,
}

impl WebhooksState {
    pub fn new(db: PgPool, secrets: SecretBox) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("Floor-Webhooks/1")
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            db,
            secrets,
            http,
            wake: Arc::default(),
        })
    }

    /// Record an event for `project` and queue it for every matching endpoint. Returns how many
    /// deliveries were queued. Failures are logged, not returned: the caller's work stands.
    pub async fn emit(&self, project: &str, kind: &str, data: serde_json::Value) -> usize {
        match deliver::emit(self, project, kind, data, None).await {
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
