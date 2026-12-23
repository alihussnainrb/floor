//! Floor releases: firmware and edge AI models, signed in product CI, verified by Floor, and
//! rolled out to a device type in rings with soak times and an automatic pause on failures.
//!
//! 1. `floor releases keys add` registers a project's P-256 public key (the private key stays in
//!    CI).
//! 2. CI announces a release with its SHA-256 and signature (checked against the keys straight
//!    away), uploads the file to blob storage through the returned URL, and asks Floor to verify
//!    it: Floor reads it back and checks size, hash and signature.
//! 3. A rollout offers it on each device's retained `<project>/<device>/ota` topic, ring by
//!    ring; devices download through the signed link, check hash and signature, install with
//!    their own A/B mechanism and report on `ota/status`.

pub mod http;
pub mod keys;
pub mod releases;
pub mod rollout;

use std::sync::Arc;
use std::time::Duration;

use floor_core::SecretBox;
use sqlx::PgPool;
use tokio::sync::Notify;

#[derive(Clone)]
pub struct ReleasesState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub(crate) data: Option<floor_data::DataState>,
    pub(crate) realtime: floor_realtime::RealtimeState,
    pub(crate) http: reqwest::Client,
    /// Wakes the rollout worker.
    pub(crate) wake: Arc<Notify>,
    /// Releases being verified now: a second verify call waits for the same check.
    pub(crate) verifying: Arc<std::sync::Mutex<std::collections::HashSet<uuid::Uuid>>>,
    /// Rollout steps one at a time (the worker's round and a start's first step).
    pub(crate) ticking: Arc<tokio::sync::Mutex<()>>,
    /// Where offers go instead of the broker (tests).
    publisher: Option<Publisher>,
    /// Who hears what rollouts do by themselves.
    listener: Option<Listener>,
}

/// (topic, payload, retain).
pub type Publisher = Arc<dyn Fn(String, Vec<u8>, bool) + Send + Sync>;

/// Something a rollout did by itself while nobody may have been looking: it paused on failures,
/// or it finished.
#[derive(Debug, Clone)]
pub struct RolloutNews {
    pub project: String,
    /// `release.paused` or `release.completed`, as webhooks name it.
    pub kind: &'static str,
    /// Who started the rollout, as [`floor_identity::Principal::actor`] writes it.
    pub started_by: String,
    /// `release`, `target`, `kind`, `version`, `installed`, `failed`, `total`, and `reason` when
    /// it paused.
    pub data: serde_json::Value,
}

pub type Listener =
    Arc<dyn Fn(RolloutNews) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

impl ReleasesState {
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        data: Option<floor_data::DataState>,
        realtime: floor_realtime::RealtimeState,
    ) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(3600))
            .build()?;
        let s = Self {
            db,
            secrets,
            data,
            realtime,
            http,
            wake: Arc::default(),
            ticking: Arc::default(),
            verifying: Arc::default(),
            publisher: None,
            listener: None,
        };
        // Devices' progress reports reach us through floord's MQTT bridge.
        let me = s.clone();
        s.realtime.set_ota(Arc::new(move |project, hw, payload| {
            let me = me.clone();
            tokio::spawn(async move {
                if let Err(e) = rollout::on_status(&me, &project, &hw, &payload).await {
                    tracing::debug!(%project, device = %hw, error = %e, "ignored an ota/status message");
                }
            });
        }));
        Ok(s)
    }

    /// Send device messages to `publisher` instead of the MQTT broker (tests).
    pub fn with_publisher(mut self, publisher: Publisher) -> Self {
        self.publisher = Some(publisher);
        self
    }

    /// Tell `listener` when a rollout pauses itself or completes.
    pub fn with_listener(mut self, listener: Listener) -> Self {
        self.listener = Some(listener);
        self
    }

    pub(crate) async fn publish(
        &self,
        topic: &str,
        payload: &[u8],
        retain: bool,
    ) -> floor_core::Result<()> {
        match &self.publisher {
            Some(p) => {
                p(topic.to_owned(), payload.to_vec(), retain);
                Ok(())
            }
            None => {
                self.realtime
                    .bridge
                    .publish_raw(topic, payload, retain)
                    .await
            }
        }
    }

    /// Advance rollouts every 15 s (and whenever a device finishes).
    pub fn spawn_workers(&self) {
        let s = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = rollout::tick(&s).await {
                    tracing::warn!(error = %e, "rollout round failed");
                }
                tokio::select! {
                    () = s.wake.notified() => {}
                    () = tokio::time::sleep(Duration::from_secs(15)) => {}
                }
            }
        });
    }

    /// One rollout round now (tests).
    pub async fn tick(&self) -> anyhow::Result<()> {
        rollout::tick(self).await
    }

    /// Handle a device's `ota/status` message now (tests).
    pub async fn status(&self, project: &str, hw: &str, payload: &[u8]) -> anyhow::Result<()> {
        rollout::on_status(self, project, hw, payload).await
    }
}
