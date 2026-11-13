//! Floor realtime module: floord's MQTT bridge to EMQX (device presence, last seen, health) and
//! the realtime hub that product dashboards and backends subscribe to over WebSocket or SSE.
//!
//! This replaces each product's own realtime layer (native WebSocket in SAC and street-lights,
//! Socket.IO in STS, SSE in maps) with one authenticated hub: listen to your devices' presence,
//! to MQTT topics under your project's prefix, or to `app:` channels your backend publishes on.

pub mod bridge;
pub mod control;
pub mod http;
pub mod hub;

use std::sync::Arc;

use floor_identity::IdentityState;

pub use bridge::BridgeConfig;

#[derive(Clone)]
pub struct RealtimeState {
    pub identity: IdentityState,
    pub hub: Arc<hub::Hub>,
    pub bridge: Arc<bridge::BridgeStatus>,
    /// Where bridged messages go for telemetry ingest.
    pub data: Option<floor_data::DataState>,
    /// Where device events go out to products (device.online, device.offline, device.command).
    pub webhooks: Option<floor_webhooks::WebhooksState>,
    /// Who hears devices' update progress (`<project>/<device>/ota/status`): the releases module.
    pub ota: Arc<std::sync::OnceLock<OtaHandler>>,
    /// Who hears devices' live map values (`<project>/<device>/maps/live`): the maps module.
    pub maps_live: Arc<std::sync::OnceLock<OtaHandler>>,
    /// Desired-config publishes one at a time, so the retained message is always the newest.
    pub(crate) config_publish: Arc<tokio::sync::Mutex<()>>,
}

/// Called with (project, hardware id, payload) for each `ota/status` message.
pub type OtaHandler = Arc<dyn Fn(String, String, Vec<u8>) + Send + Sync>;

impl RealtimeState {
    pub fn new(identity: IdentityState) -> Self {
        Self {
            identity,
            hub: Arc::default(),
            bridge: Arc::default(),
            config_publish: Arc::default(),
            data: None,
            webhooks: None,
            ota: Arc::default(),
            maps_live: Arc::default(),
        }
    }

    /// Hand devices' `ota/status` messages to `handler` (set once, after the releases module
    /// exists; every clone sees it).
    pub fn set_ota(&self, handler: OtaHandler) {
        let _ = self.ota.set(handler);
    }

    /// Hand devices' `maps/live` messages to `handler` (the maps module).
    pub fn set_maps_live(&self, handler: OtaHandler) {
        let _ = self.maps_live.set(handler);
    }

    /// Send device events to the project's webhook endpoints too.
    pub fn with_webhooks(mut self, webhooks: floor_webhooks::WebhooksState) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    /// Queue a webhook event without waiting on it.
    pub(crate) fn webhook(&self, project: &str, kind: &'static str, data: serde_json::Value) {
        if let Some(w) = &self.webhooks {
            let (w, project) = (w.clone(), project.to_owned());
            tokio::spawn(async move {
                w.emit(&project, kind, data).await;
            });
        }
    }

    /// Hand every bridged device message to telemetry ingest too.
    pub fn with_ingest(mut self, data: floor_data::DataState) -> Self {
        self.data = Some(data);
        self
    }

    /// Start the MQTT bridge (when configured).
    pub fn spawn_bridge(&self, cfg: Option<BridgeConfig>) {
        match cfg {
            Some(cfg) => bridge::spawn(self.clone(), cfg),
            None => tracing::info!("realtime.mqtt not set: no device presence or MQTT channels"),
        }
    }
}
