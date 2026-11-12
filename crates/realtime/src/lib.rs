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
}

impl RealtimeState {
    pub fn new(identity: IdentityState) -> Self {
        Self {
            identity,
            hub: Arc::default(),
            bridge: Arc::default(),
            data: None,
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
