//! floord's own MQTT connection to EMQX.
//!
//! floord signs in as `floor` with a token it mints itself (signed by the same key as device
//! tokens, so EMQX checks it against Floor's JWKS), renewed on every reconnect. It subscribes to
//! every topic and to EMQX's client connect/disconnect events, and turns them into device
//! presence, last-seen times, health, reported config, command acks, and messages on the realtime
//! hub. It also publishes desired config (retained) and commands to devices.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use floor_core::{Error, Result};
use floor_devices::control;
use floor_devices::presence::{self, Change};
use floor_identity::keys;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::RealtimeState;

const TOKEN_TTL: i64 = 3600;
const FLUSH_SEEN_EVERY: Duration = Duration::from_secs(15);
const RECONCILE_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct BridgeConfig {
    /// `host:port` of the broker's MQTT listener.
    pub mqtt: String,
    /// EMQX's REST API (`http://host:18083`) and an API key, to reconcile presence.
    pub emqx_api: Option<String>,
    pub emqx_api_key: Option<String>,
    pub emqx_api_secret: Option<String>,
}

/// Device messages being saved at once. A device flooding `health` gets the rest dropped (and
/// counted) instead of piling up tasks that wait on the database.
const SAVING_AT_ONCE: usize = 64;

pub struct BridgeStatus {
    pub configured: AtomicBool,
    pub connected: AtomicBool,
    pub messages: AtomicU64,
    pub since: Mutex<Option<OffsetDateTime>>,
    pub last_error: Mutex<Option<String>>,
    /// Devices that sent something since the last flush: (project, hardware_id) → when.
    seen: Mutex<HashMap<(String, String), OffsetDateTime>>,
    /// The live connection, for publishing to devices.
    client: Mutex<Option<AsyncClient>>,
    saving: Arc<tokio::sync::Semaphore>,
    /// Device messages dropped because saving was saturated.
    pub dropped: AtomicU64,
}

impl Default for BridgeStatus {
    fn default() -> Self {
        Self {
            configured: AtomicBool::default(),
            connected: AtomicBool::default(),
            messages: AtomicU64::default(),
            since: Mutex::default(),
            last_error: Mutex::default(),
            seen: Mutex::default(),
            client: Mutex::default(),
            saving: Arc::new(tokio::sync::Semaphore::new(SAVING_AT_ONCE)),
            dropped: AtomicU64::default(),
        }
    }
}

/// A slot to save one device message in, or None (and counted) when saving is saturated.
fn saving_slot(s: &RealtimeState) -> Option<tokio::sync::OwnedSemaphorePermit> {
    match s.bridge.saving.clone().try_acquire_owned() {
        Ok(p) => Some(p),
        Err(_) => {
            s.bridge.dropped.fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

impl BridgeStatus {
    /// Publish to a device (QoS 1). Fails when floord isn't connected to the broker.
    pub async fn publish(&self, topic: &str, payload: &Value, retain: bool) -> Result<()> {
        self.publish_raw(topic, payload.to_string().as_bytes(), retain)
            .await
    }

    /// Publish bytes as they are; an empty retained message clears the topic's retained one.
    pub async fn publish_raw(&self, topic: &str, payload: &[u8], retain: bool) -> Result<()> {
        let client = self
            .client
            .lock()
            .expect("bridge lock")
            .clone()
            .ok_or_else(|| {
                Error::conflict(
                    "Floor isn't connected to the MQTT broker right now; try again shortly",
                )
            })?;
        client
            .publish(topic, QoS::AtLeastOnce, retain, payload.to_vec())
            .await
            .map_err(|e| Error::Internal(anyhow::anyhow!("publishing to {topic}: {e}")))
    }
}

/// A token for floord's own broker login: read every topic and EMQX's client events, and send
/// devices their config, commands and release offers.
async fn mint(s: &RealtimeState) -> Result<String> {
    let key = keys::active(&s.identity.db, &s.identity.secrets).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    keys::sign(
        &key,
        &json!({
            "iss": s.identity.issuer, "sub": "floor:bridge", "aud": "floor-mqtt",
            "iat": now, "exp": now + TOKEN_TTL, "jti": Uuid::now_v7(), "token_use": "bridge",
            "mqtt_username": "floor",
            "acl": [
                { "permission": "allow", "action": "subscribe", "topic": "#" },
                { "permission": "allow", "action": "subscribe", "topic": "$SYS/brokers/+/clients/#" },
                { "permission": "allow", "action": "publish", "topic": "+/+/config" },
                { "permission": "allow", "action": "publish", "topic": "+/+/cmd" },
                // Release offers (retained; an empty message clears one).
                { "permission": "allow", "action": "publish", "topic": "+/+/ota" },
            ],
        }),
    )
}

fn ms(v: &Value) -> Option<OffsetDateTime> {
    let n = v.as_i64()?;
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(n) * 1_000_000).ok()
}

/// The hub message for a presence change.
fn presence_event(c: &Change) -> Value {
    json!({
        "type": if c.online { "device.online" } else { "device.offline" },
        "device": c.hardware_id, "device_id": c.device_id,
        "at": c.at.unix_timestamp(), "reason": c.reason,
    })
}

fn announce(s: &RealtimeState, changes: &[Change]) {
    for c in changes {
        let event = presence_event(c);
        s.webhook(
            &c.project,
            if c.online {
                "device.online"
            } else {
                "device.offline"
            },
            json!({ "device": c.hardware_id, "device_id": c.device_id,
                    "at": c.at.unix_timestamp(), "reason": c.reason }),
        );
        s.hub.publish(&c.project, "devices".into(), event);
    }
}

/// A broker message as JSON for the hub: parsed JSON, else text, else base64.
fn payload_value(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(text) => serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())),
        Err(_) => json!({ "base64": STANDARD.encode(bytes) }),
    }
}

/// EMQX's `$SYS/brokers/<node>/clients/<clientid>/connected|disconnected`.
async fn client_event(s: &RealtimeState, connected: bool, payload: &[u8]) -> Result<()> {
    let v: Value = serde_json::from_slice(payload).map_err(|e| Error::Internal(e.into()))?;
    let Some(username) = v["username"].as_str() else {
        return Ok(());
    };
    let db = &s.identity.db;
    let change = if connected {
        let at = ms(&v["connected_at"])
            .or_else(|| ms(&v["ts"]))
            .unwrap_or_else(OffsetDateTime::now_utc);
        presence::connected(db, username, at, v["ipaddress"].as_str()).await?
    } else {
        let at = ms(&v["disconnected_at"])
            .or_else(|| ms(&v["ts"]))
            .unwrap_or_else(OffsetDateTime::now_utc);
        presence::disconnected(db, username, at, v["reason"].as_str()).await?
    };
    if let Some(c) = change {
        tracing::info!(device = %c.hardware_id, project = %c.project, online = c.online, "device presence");
        announce(s, &[c]);
    }
    Ok(())
}

fn on_message(s: &RealtimeState, topic: &str, payload: &[u8], retained: bool) {
    s.bridge.messages.fetch_add(1, Ordering::Relaxed);
    if let Some(rest) = topic.strip_prefix("$SYS/brokers/") {
        let connected = rest.ends_with("/connected");
        if connected || rest.ends_with("/disconnected") {
            let (s, payload) = (s.clone(), payload.to_vec());
            tokio::spawn(async move {
                if let Err(e) = client_event(&s, connected, &payload).await {
                    tracing::warn!(error = %e, "handling a client event failed");
                }
            });
        }
        return;
    }
    let mut levels = topic.splitn(3, '/');
    let (Some(project), Some(hw)) = (levels.next(), levels.next()) else {
        return;
    };
    let now = OffsetDateTime::now_utc();
    let rest = levels.next();
    // Only what a device sends now counts as seeing it: not floord's own messages to devices
    // (desired config, commands, release offers), and not retained messages replayed on connect.
    let to_device = matches!(rest, Some("config" | "cmd" | "ota"));
    if !retained && !to_device {
        s.bridge
            .seen
            .lock()
            .expect("seen lock")
            .insert((project.to_owned(), hw.to_owned()), now);
        if let Some(data) = &s.data {
            floor_data::ingest::offer(data, project, topic, payload, now);
        }
    }
    // Retained messages replayed on (re)connect are old news, not what a device says now.
    match rest {
        _ if retained => {}
        Some("health") => on_health(s, project, hw, payload, now),
        Some("state") => on_state(s, project, hw, payload, now),
        Some("cmd/ack") => on_ack(s, project, hw, payload, now),
        Some("ota/status") => {
            if let Some(handler) = s.ota.get() {
                handler(project.to_owned(), hw.to_owned(), payload.to_vec());
            }
        }
        Some("maps/live") => {
            if let Some(handler) = s.maps_live.get() {
                handler(project.to_owned(), hw.to_owned(), payload.to_vec());
            }
        }
        _ => {}
    }
    if s.hub.listening(project) {
        s.hub.publish(
            project,
            format!("mqtt:{topic}"),
            json!({ "topic": topic, "payload": payload_value(payload) }),
        );
    }
}

fn on_health(s: &RealtimeState, project: &str, hw: &str, payload: &[u8], now: OffsetDateTime) {
    let Ok(health) = serde_json::from_slice::<Value>(payload) else {
        return;
    };
    if !health.is_object() {
        return;
    }
    let Some(slot) = saving_slot(s) else { return };
    let (s, project, hw) = (s.clone(), project.to_owned(), hw.to_owned());
    tokio::spawn(async move {
        let _slot = slot;
        match presence::set_health(&s.identity.db, &project, &hw, &health, now).await {
            Ok(Some(id)) => {
                s.hub.publish(
                    &project,
                    "devices".into(),
                    json!({ "type": "device.health", "device": hw, "device_id": id,
                            "at": now.unix_timestamp(), "health": health }),
                );
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "saving device health failed"),
        }
    });
}

/// The device reported the config it runs (`<project>/<device>/state`).
fn on_state(s: &RealtimeState, project: &str, hw: &str, payload: &[u8], now: OffsetDateTime) {
    let Ok(state) = serde_json::from_slice::<Value>(payload) else {
        return;
    };
    let Some(slot) = saving_slot(s) else { return };
    let (s, project, hw) = (s.clone(), project.to_owned(), hw.to_owned());
    tokio::spawn(async move {
        let _slot = slot;
        match control::set_reported(&s.identity.db, &project, &hw, &state, now).await {
            Ok(Some(id)) => {
                s.hub.publish(
                    &project,
                    "devices".into(),
                    json!({ "type": "device.config", "device": hw, "device_id": id,
                            "at": now.unix_timestamp() }),
                );
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "saving reported config failed"),
        }
    });
}

fn announce_command(s: &RealtimeState, project: &str, c: &floor_api::Command) {
    // Products hear about a command once it is answered or timed out.
    if c.status != floor_api::CommandStatus::Sent {
        s.webhook(project, "device.command", json!({ "command": c }));
    }
    s.hub.publish(
        project,
        "devices".into(),
        json!({ "type": "device.command", "command": c }),
    );
}

/// The device answered a command (`<project>/<device>/cmd/ack`).
fn on_ack(s: &RealtimeState, project: &str, hw: &str, payload: &[u8], now: OffsetDateTime) {
    let Ok(ack) = serde_json::from_slice::<Value>(payload) else {
        return;
    };
    let Some(slot) = saving_slot(s) else { return };
    let (s, project, hw) = (s.clone(), project.to_owned(), hw.to_owned());
    tokio::spawn(async move {
        let _slot = slot;
        match control::ack(&s.identity.db, &project, &hw, &ack, now).await {
            Ok(Some(c)) => {
                tracing::info!(device = %hw, command = %c.name, status = ?c.status, "command answered");
                announce_command(&s, &project, &c);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "saving a command ack failed"),
        }
    });
}

/// Publish every device's desired config again (the broker may have lost retained messages).
async fn republish_config(s: &RealtimeState) -> Result<usize> {
    let all = control::all_desired(&s.identity.db).await?;
    for (topic, message) in &all {
        s.bridge.publish(topic, message, true).await?;
    }
    Ok(all.len())
}

/// Usernames of every client connected to the broker, from EMQX's REST API.
async fn connected_usernames(cfg: &BridgeConfig) -> Result<Option<HashSet<String>>> {
    let (Some(api), Some(key), Some(secret)) =
        (&cfg.emqx_api, &cfg.emqx_api_key, &cfg.emqx_api_secret)
    else {
        return Ok(None);
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| Error::Internal(e.into()))?;
    let mut names = HashSet::new();
    for page in 1..=1000 {
        let res = http
            .get(format!(
                "{}/api/v5/clients?limit=1000&page={page}&conn_state=connected",
                api.trim_end_matches('/')
            ))
            .basic_auth(key, Some(secret))
            .send()
            .await
            .map_err(|e| Error::Internal(anyhow::Error::from(e).context("EMQX API")))?;
        if !res.status().is_success() {
            return Err(Error::Internal(anyhow::anyhow!(
                "EMQX API answered {}",
                res.status()
            )));
        }
        let body: Value = res.json().await.map_err(|e| Error::Internal(e.into()))?;
        for c in body["data"].as_array().into_iter().flatten() {
            if let Some(u) = c["username"].as_str() {
                names.insert(u.to_owned());
            }
        }
        if body["meta"]["hasnext"] != true {
            break;
        }
    }
    Ok(Some(names))
}

async fn reconcile(s: &RealtimeState, cfg: &BridgeConfig) -> Result<Option<String>> {
    let as_of = OffsetDateTime::now_utc();
    let Some(names) = connected_usernames(cfg).await? else {
        return Ok(None);
    };
    let changes = presence::reconcile(&s.identity.db, &names, as_of).await?;
    announce(s, &changes);
    let devices = names
        .iter()
        .filter(|n| presence::parse_username(n).is_some())
        .count();
    Ok(Some(if changes.is_empty() {
        format!("{devices} devices connected")
    } else {
        format!("{devices} devices connected; corrected {}", changes.len())
    }))
}

async fn flush_seen(s: &RealtimeState) -> Result<()> {
    let batch: Vec<(String, String, OffsetDateTime)> = {
        let mut seen = s.bridge.seen.lock().expect("seen lock");
        seen.drain().map(|((p, h), at)| (p, h, at)).collect()
    };
    presence::touch(&s.identity.db, &batch).await
}

/// Connect, and reconnect for as long as floord runs.
pub fn spawn(s: RealtimeState, cfg: BridgeConfig) {
    s.bridge.configured.store(true, Ordering::Relaxed);
    let (host, port) = match cfg
        .mqtt
        .rsplit_once(':')
        .and_then(|(h, p)| Some((h.to_owned(), p.parse::<u16>().ok()?)))
    {
        Some(hp) => hp,
        None => {
            tracing::error!(mqtt = %cfg.mqtt, "realtime.mqtt must be host:port; the MQTT bridge is off");
            return;
        }
    };

    let flusher = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(FLUSH_SEEN_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = flush_seen(&flusher).await {
                tracing::warn!(error = %e, "saving last-seen times failed");
            }
        }
    });

    let (reconciler, rcfg) = (s.clone(), cfg.clone());
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RECONCILE_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(
                &reconciler.identity.db,
                "devices.presence",
                "every minute",
                async { reconcile(&reconciler, &rcfg).await },
            )
            .await;
        }
    });

    let pruner = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&pruner.identity.db, "devices.history", "hourly", async {
                let events = presence::prune(&pruner.identity.db).await?;
                let commands = control::prune(&pruner.identity.db).await?;
                Ok((events + commands > 0).then(|| {
                    format!(
                        "{events} presence events and {commands} commands over 30 days old removed"
                    )
                }))
            })
            .await;
        }
    });

    let expirer = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            match control::expire_commands(&expirer.identity.db).await {
                Ok(expired) => {
                    for (project, c) in &expired {
                        announce_command(&expirer, project, c);
                    }
                }
                Err(e) => tracing::warn!(error = %e, "timing out commands failed"),
            }
        }
    });

    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            match run_once(&s, &host, port).await {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(e) => {
                    tracing::warn!(error = %e, "MQTT bridge disconnected; reconnecting");
                    *s.bridge.last_error.lock().expect("bridge lock") = Some(e.to_string());
                }
            }
            s.bridge.connected.store(false, Ordering::Relaxed);
            *s.bridge.client.lock().expect("bridge lock") = None;
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });
}

/// One connection, until the broker drops it (the token expires after an hour, for one).
async fn run_once(s: &RealtimeState, host: &str, port: u16) -> Result<()> {
    let token = mint(s).await?;
    let mut opts = MqttOptions::new(format!("floord-{}", Uuid::now_v7().simple()), host, port);
    opts.set_credentials("floor", token);
    opts.set_keep_alive(Duration::from_secs(30));
    opts.set_max_packet_size(1024 * 1024, 1024 * 1024);
    opts.set_clean_session(true);
    let (client, mut events) = AsyncClient::new(opts, 100);
    loop {
        match events.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                client
                    .subscribe("$SYS/brokers/+/clients/+/connected", QoS::AtMostOnce)
                    .await
                    .map_err(|e| Error::Internal(e.into()))?;
                client
                    .subscribe("$SYS/brokers/+/clients/+/disconnected", QoS::AtMostOnce)
                    .await
                    .map_err(|e| Error::Internal(e.into()))?;
                client
                    .subscribe("#", QoS::AtMostOnce)
                    .await
                    .map_err(|e| Error::Internal(e.into()))?;
                *s.bridge.client.lock().expect("bridge lock") = Some(client.clone());
                s.bridge.connected.store(true, Ordering::Relaxed);
                let republisher = s.clone();
                tokio::spawn(async move {
                    match republish_config(&republisher).await {
                        Ok(n) if n > 0 => tracing::info!(devices = n, "desired configs published"),
                        Ok(_) => {}
                        Err(e) => tracing::warn!(error = %e, "publishing desired configs failed"),
                    }
                });
                *s.bridge.since.lock().expect("bridge lock") = Some(OffsetDateTime::now_utc());
                *s.bridge.last_error.lock().expect("bridge lock") = None;
                tracing::info!(%host, port, "MQTT bridge connected");
            }
            Ok(Event::Incoming(Packet::Publish(p))) => {
                on_message(s, &p.topic, &p.payload, p.retain)
            }
            Ok(_) => {}
            Err(e) => return Err(Error::Internal(anyhow::anyhow!("{e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads_become_json() {
        assert_eq!(payload_value(br#"{"lux":40}"#), json!({ "lux": 40 }));
        assert_eq!(payload_value(b"online"), json!("online"));
        assert_eq!(payload_value(&[0xff, 0x00]), json!({ "base64": "/wA=" }));
        assert_eq!(
            ms(&json!(1_794_000_000_123_i64)).unwrap().unix_timestamp(),
            1_794_000_000
        );
    }
}
