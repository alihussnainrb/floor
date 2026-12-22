//! Floor realtime module: floord's MQTT bridge to its broker (device presence, last seen, health) and
//! the realtime hub that product dashboards and backends subscribe to over WebSocket or SSE.
//!
//! This replaces each product's own realtime layer (native WebSocket in SAC and street-lights,
//! Socket.IO in STS) with one authenticated hub: listen to your devices' presence,
//! to MQTT topics under your project's prefix, or to `app:` channels your backend publishes on.

pub mod access;
pub mod bridge;
pub mod connect;
pub mod control;
pub mod http;
pub mod hub;
pub mod mqtt_ws;

use std::sync::Arc;

use floor_identity::IdentityState;

pub use bridge::{DeviceAuth, hooks};

#[derive(Clone)]
pub struct RealtimeState {
    pub identity: IdentityState,
    pub hub: Arc<hub::Hub>,
    pub bridge: Arc<bridge::BridgeStatus>,
    /// Where bridged messages go for telemetry ingest.
    pub data: Option<floor_data::DataState>,
    /// Where `<project>/<device>/telemetry` goes to be read through the device's type.
    pub telemetry: Option<floor_devices::telemetry::Telemetry>,
    /// Where device events go out to products (device.online, device.offline, device.command).
    pub webhooks: Option<floor_webhooks::WebhooksState>,
    /// Who hears devices' update progress (`<project>/<device>/ota/status`): the releases module.
    pub ota: Arc<std::sync::OnceLock<OtaHandler>>,
    /// Whether the project's backend can take more messages ([`RealtimeState::set_room`]).
    pub(crate) room: Arc<std::sync::OnceLock<RoomCheck>>,
    /// Desired-config publishes one at a time, so the retained message is always the newest.
    pub(crate) config_publish: Arc<tokio::sync::Mutex<()>>,
    /// Floor Connect sessions not over yet.
    pub connect: Arc<connect::Sessions>,
    /// How often an open stream asks again who is listening.
    recheck: std::time::Duration,
}

/// Called with (project, hardware id, payload) for each `ota/status` message.
pub type OtaHandler = Arc<dyn Fn(String, String, Vec<u8>) + Send + Sync>;

/// Whether `n` more messages on a topic have room to wait for the project's backend.
pub type RoomCheck = Arc<dyn Fn(&str, usize) -> bool + Send + Sync>;

impl RealtimeState {
    pub fn new(identity: IdentityState) -> Self {
        Self {
            identity,
            hub: Arc::default(),
            bridge: Arc::default(),
            config_publish: Arc::default(),
            connect: Arc::default(),
            recheck: http::RECHECK,
            data: None,
            telemetry: None,
            webhooks: None,
            ota: Arc::default(),
            room: Arc::default(),
        }
    }

    /// Asks open streams who is listening this often, instead of once a minute (tests).
    pub fn rechecked_every(mut self, every: std::time::Duration) -> Self {
        self.recheck = every;
        self
    }

    /// Hand devices' `ota/status` messages to `handler` (set once, after the releases module
    /// exists; every clone sees it).
    pub fn set_ota(&self, handler: OtaHandler) {
        let _ = self.ota.set(handler);
    }

    /// Ask `check` before a batch's readings go on to the project's backend: while it has no
    /// room, the batch waits and the device sends no more (set once, like [`Self::set_ota`]).
    pub fn set_room(&self, check: RoomCheck) {
        let _ = self.room.set(check);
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

    /// Hand devices' `telemetry` messages to typed telemetry too.
    pub fn with_telemetry(mut self, telemetry: floor_devices::telemetry::Telemetry) -> Self {
        self.telemetry = Some(telemetry);
        self
    }

    /// Work with floord's MQTT broker (presence, last seen, health, commands).
    pub fn spawn_bridge(&self, broker: floor_mqtt::Broker) {
        bridge::spawn(self.clone(), broker);
    }
}
