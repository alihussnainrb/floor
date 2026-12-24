//! floord and its MQTT broker (floor-mqtt, in the same process).
//!
//! The broker tells floord of every message, connect and disconnect ([`hooks`]); floord turns
//! them into device presence, last-seen times, health, reported config, command acks, and
//! messages on the realtime hub. It publishes desired config (retained) and commands to devices
//! through the broker. Devices sign in with their Floor device token ([`DeviceAuth`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use floor_core::{Error, Result};
use floor_devices::control;
use floor_devices::presence::{self, Change};
use floor_identity::{IdentityState, keys};
use floor_mqtt::{
    At, AuthFuture, Authenticator, Broker, Grant, Hooks, Message, Refused, Rule, Taking, TooFast,
    WeakBroker,
};
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::RealtimeState;

const FLUSH_SEEN_EVERY: Duration = Duration::from_secs(15);
/// Readings in one `telemetry/batch` message; the rest are counted as rejected.
pub const MAX_BATCH_READINGS: usize = 500;
/// Bytes of device messages waiting to be stored, everyone's together. Past this a device's
/// connection is closed without acknowledging: it keeps its readings and comes back later.
const TAKING_BYTES: usize = 256 * 1024 * 1024;
/// How long a batch's readings wait for a project's backend that has no room for them.
const WAIT_FOR_BACKEND: Duration = Duration::from_secs(30);
const RECONCILE_EVERY: Duration = Duration::from_secs(60);
/// A device that's back within this time never went offline: a new token, a cell tower's
/// handover, a link that stutters. Device SDKs come back within 5 seconds and a handshake.
const COMES_BACK: Duration = Duration::from_secs(15);
/// After floord starts, devices have this long to come back before those that didn't are offline.
const ALL_COME_BACK: Duration = Duration::from_secs(90);

/// Devices sign in to the broker with their Floor device token as the password: signed by
/// Floor, unexpired, for devices (`token_use`), and naming the username it signs in with
/// (`mqtt_username`). Its `acl` claim is what it may publish and subscribe to.
pub struct DeviceAuth(pub IdentityState);

impl Authenticator for DeviceAuth {
    fn authenticate(
        &self,
        _client_id: &str,
        username: Option<&str>,
        password: Option<&[u8]>,
        at: &At,
    ) -> AuthFuture {
        let identity = self.0.clone();
        let at = at.clone();
        let username = username.map(str::to_owned);
        let password = password
            .and_then(|p| std::str::from_utf8(p).ok())
            .map(str::to_owned);
        Box::pin(async move {
            let (Some(username), Some(token)) = (username, password) else {
                return Err(Refused::NotAuthorized);
            };
            let claims = keys::verify(&identity.db, &token, &identity.issuer)
                .await
                .map_err(|e| {
                    if e.is_unavailable() {
                        Refused::Unavailable
                    } else {
                        Refused::BadCredentials
                    }
                })?;
            if claims["token_use"] != "device"
                || claims["mqtt_username"].as_str() != Some(username.as_str())
            {
                return Err(Refused::BadCredentials);
            }
            // A project's own address is for its devices.
            if at
                .project
                .as_deref()
                .is_some_and(|p| claims["project"].as_str() != Some(p))
            {
                return Err(Refused::NotAuthorized);
            }
            // A revoked or deleted device's token stays valid until it expires: ask the
            // registry, so it can't sign in again after being disconnected.
            let device_id = claims["device_id"]
                .as_str()
                .or_else(|| {
                    claims["sub"]
                        .as_str()
                        .and_then(|s| s.strip_prefix("device:"))
                })
                .and_then(|d| uuid::Uuid::parse_str(d).ok())
                .ok_or(Refused::BadCredentials)?;
            let device: Option<(String, Option<String>)> =
                sqlx::query_as("SELECT status, mqtt_host FROM devices.devices WHERE id = $1")
                    .bind(device_id)
                    .fetch_optional(&identity.db)
                    .await
                    .map_err(|_| Refused::Unavailable)?;
            let Some((_, was_at)) = device.filter(|(status, _)| status == "active") else {
                return Err(Refused::NotAuthorized);
            };
            // Which addresses devices still use: written when it changes, seldom. Not worth
            // refusing the device over.
            if at.host != was_at
                && let Err(e) =
                    sqlx::query("UPDATE devices.devices SET mqtt_host = $2 WHERE id = $1")
                        .bind(device_id)
                        .bind(&at.host)
                        .execute(&identity.db)
                        .await
            {
                tracing::warn!(error = %e, "noting a device's MQTT address failed");
            }
            // Every rule must be readable: dropping one (a deny, say) would allow more.
            let rules: Vec<Rule> = claims["acl"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Rule::from_json)
                .collect::<Option<_>>()
                .ok_or(Refused::NotAuthorized)?;
            if rules.is_empty() {
                return Err(Refused::NotAuthorized);
            }
            let expires_at = claims["exp"]
                .as_i64()
                .and_then(|e| u64::try_from(e).ok())
                .map(|e| std::time::UNIX_EPOCH + Duration::from_secs(e));
            Ok(Grant {
                username,
                rules,
                expires_at,
            })
        })
    }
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
    /// The broker, for publishing to devices. Its hooks hold this state, so not the other way
    /// round too: neither would ever be let go.
    client: Mutex<WeakBroker>,
    saving: Arc<tokio::sync::Semaphore>,
    /// Device messages dropped because saving was saturated.
    pub dropped: AtomicU64,
    /// Readings that came in `telemetry/batch` messages and went on as `telemetry`.
    pub batch_readings: AtomicU64,
    /// Readings (or whole batches) refused: not a JSON array of objects, or over
    /// [`MAX_BATCH_READINGS`].
    pub batch_rejected: AtomicU64,
    /// Room for messages being stored ([`TAKING_BYTES`]).
    taking: Arc<tokio::sync::Semaphore>,
    /// Projects whose backend has no room, and since when.
    backend_full: Mutex<HashMap<String, Instant>>,
    /// Who a connection ended of in the last [`COMES_BACK`]: when, as which username.
    left: Mutex<VecDeque<(OffsetDateTime, String)>>,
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
            batch_readings: AtomicU64::default(),
            batch_rejected: AtomicU64::default(),
            taking: Arc::new(tokio::sync::Semaphore::new(TAKING_BYTES)),
            backend_full: Mutex::default(),
            left: Mutex::default(),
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
        self.running()?
            .publish(topic, bytes::Bytes::copy_from_slice(payload), 1, retain)
            .await
            .map_err(|e| Error::Internal(e.context(format!("publishing to {topic}"))))
    }

    /// The same for a project's backend, whose retained messages are its project's part.
    pub async fn publish_for_backend(
        &self,
        topic: &str,
        payload: &[u8],
        retain: bool,
    ) -> Result<()> {
        let sent = self
            .running()?
            .publish_for_backend(topic, bytes::Bytes::copy_from_slice(payload), 1, retain)
            .await
            .map_err(|e| Error::Internal(e.context(format!("publishing to {topic}"))))?;
        if sent {
            Ok(())
        } else {
            Err(Error::TooManyRequests(
                "this project keeps as many retained messages as it may: publish an empty retained \
                 message to a topic to clear it"
                    .into(),
            ))
        }
    }

    fn running(&self) -> Result<Broker> {
        self.broker()
            .ok_or_else(|| Error::conflict("Floor's MQTT broker isn't running"))
    }

    /// The broker, once floord started it.
    pub fn broker(&self) -> Option<Broker> {
        self.client.lock().expect("bridge lock").upgrade()
    }

    /// Close a device's connections (it was revoked or deleted).
    pub fn disconnect(&self, username: &str) -> usize {
        self.broker().map_or(0, |b| b.disconnect_username(username))
    }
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

fn changed(s: &RealtimeState, change: Option<Change>) {
    if let Some(c) = change {
        tracing::info!(device = %c.hardware_id, project = %c.project, online = c.online, "device presence");
        announce(s, &[c]);
    }
}

/// Those who left [`COMES_BACK`] ago and have no connection now are offline, since they left. A
/// device may have several connections (its own program beside `floor-agent`, say): it's online
/// while it has one.
async fn note_gone(s: &RealtimeState) -> Result<()> {
    let until = OffsetDateTime::now_utc() - COMES_BACK;
    let due: Vec<(OffsetDateTime, String)> = {
        let left = s.bridge.left.lock().expect("left lock");
        left.iter()
            .take_while(|(at, _)| *at <= until)
            .cloned()
            .collect()
    };
    let Some(broker) = s.bridge.broker().filter(|_| !due.is_empty()) else {
        return Ok(());
    };
    let here: HashSet<String> = broker.connected_usernames().into_iter().collect();
    for (at, username) in due {
        if !here.contains(&username) {
            let gone = presence::disconnected(&s.identity.db, &username, at, None).await?;
            changed(s, gone);
        }
        // Kept until it's done: what fails is tried again.
        s.bridge.left.lock().expect("left lock").pop_front();
    }
    Ok(())
}

/// What floord hears from the broker.
pub fn hooks(s: &RealtimeState) -> Hooks {
    let on_msg = s.clone();
    // Connects are handled one at a time, in the order they happened. (Disconnects: `note_gone`.)
    let (events, mut rx) =
        tokio::sync::mpsc::unbounded_channel::<(OffsetDateTime, String, Option<String>)>();
    {
        let s = s.clone();
        tokio::spawn(async move {
            while let Some((at, username, ip)) = rx.recv().await {
                let db = &s.identity.db;
                match presence::connected(db, &username, at, ip.as_deref()).await {
                    Ok(change) => changed(&s, change),
                    Err(e) => tracing::warn!(error = %e, "noting a device's connect failed"),
                }
            }
        });
    }
    let bridge = s.bridge.clone();
    // At most one every 5 seconds from a connection, so a queue without a bound stays short.
    let (fast, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, TooFast)>();
    {
        let db = s.identity.db.clone();
        tokio::spawn(async move {
            while let Some((username, n)) = rx.recv().await {
                let at = OffsetDateTime::now_utc();
                if let Err(e) = presence::too_fast(&db, &username, at, n.slowed, n.dropped).await {
                    tracing::warn!(error = %e, "noting a device that sends too fast failed");
                }
            }
        });
    }
    let on_take = s.clone();
    Hooks {
        // Live messages: not retained replays (the broker only replays to subscribers).
        message: Some(Arc::new(move |m: &Message| on_message(&on_msg, m, false))),
        take: Some(Arc::new(move |m: &Message| take(&on_take, m))),
        connected: Some(Arc::new(move |_client, username, addr| {
            let ip = addr.map(|a| a.ip().to_string());
            let _ = events.send((OffsetDateTime::now_utc(), username.to_owned(), ip));
        })),
        disconnected: Some(Arc::new(move |_client, username, _addr| {
            // In the order of their times, which `note_gone` counts on.
            let mut left = bridge.left.lock().expect("left lock");
            left.push_back((OffsetDateTime::now_utc(), username.to_owned()));
        })),
        too_fast: Some(Arc::new(move |username: &str, n: TooFast| {
            let _ = fast.send((username.to_owned(), n));
        })),
    }
}

/// Telemetry is acknowledged once it's stored, so what a device drops from its outbox Floor
/// has: a QoS 1 reading, or a `telemetry/batch` message. A batch's readings then go on as
/// ordinary `telemetry` messages, so ingest rules, backend triggers, MQTT subscribers and the
/// realtime hub see them as they see any reading; while a rule's database or the backend is
/// behind, the batch waits, and the device with it.
fn take(s: &RealtimeState, m: &Message) -> Option<Taking> {
    let mut levels = m.topic.splitn(3, '/');
    let (project, hw, rest) = (levels.next()?, levels.next()?, levels.next()?);
    let batch = match rest {
        "telemetry" if m.qos > 0 && s.telemetry.is_some() => false,
        "telemetry/batch" => true,
        _ => return None,
    };
    let (readings, rejected) = if batch {
        split_batch(&m.payload)
    } else {
        (vec![m.payload.to_vec()], 0)
    };
    if rejected > 0 {
        s.bridge
            .batch_rejected
            .fetch_add(rejected, Ordering::Relaxed);
        metrics::counter!("floor_mqtt_batch_rejected_total").increment(rejected);
        tracing::debug!(topic = %m.topic, rejected, "refused readings in a telemetry batch");
    }
    let units = u32::try_from(readings.len()).unwrap_or(u32::MAX).max(1);
    let size = u32::try_from(m.payload.len()).unwrap_or(u32::MAX);
    let Ok(room) = s.bridge.taking.clone().try_acquire_many_owned(size) else {
        metrics::counter!("floor_mqtt_take_refused_total").increment(1);
        tracing::warn!(topic = %m.topic, "too many device messages waiting to be stored; the device will send this again");
        return Some(Taking {
            units,
            done: Box::pin(async { false }),
        });
    };
    let (s, project, hw, qos) = (s.clone(), project.to_owned(), hw.to_owned(), m.qos);
    let received = OffsetDateTime::now_utc();
    let done = Box::pin(async move {
        let _room = room;
        if !batch {
            return match &s.telemetry {
                Some(t) => t.keep(&project, &hw, readings, received).await,
                None => true,
            };
        }
        if let Some(t) = &s.telemetry
            && !t.keep(&project, &hw, readings.clone(), received).await
        {
            return false;
        }
        let topic = format!("{project}/{hw}/telemetry");
        let n = readings.len();
        if let Some(data) = &s.data {
            floor_data::ingest::wait_for_room(data, &project, &topic, n).await;
        }
        wait_for_backend(&s, &project, &topic, n).await;
        // Nothing waits from here on, so the readings go on together or not at all.
        if let Some(broker) = s.bridge.broker() {
            for r in readings {
                broker
                    .publish_taken(&topic, bytes::Bytes::from(r), qos)
                    .await;
            }
        }
        s.bridge
            .batch_readings
            .fetch_add(n as u64, Ordering::Relaxed);
        metrics::counter!("floor_mqtt_batch_readings_total").increment(n as u64);
        true
    });
    Some(Taking { units, done })
}

/// Wait while the project's backend has no room for `n` more messages, up to
/// [`WAIT_FOR_BACKEND`]. One that has been full for that long isn't waited for again until it
/// has room: a backend that can't keep up loses its oldest triggers, as ever, and doesn't hold
/// up the devices' telemetry.
async fn wait_for_backend(s: &RealtimeState, project: &str, topic: &str, n: usize) {
    let Some(has_room) = s.room.get() else {
        return;
    };
    loop {
        {
            let room = has_room(topic, n);
            let mut full = s.bridge.backend_full.lock().expect("bridge lock");
            if room {
                full.remove(project);
                return;
            }
            let since = *full.entry(project.to_owned()).or_insert_with(Instant::now);
            if since.elapsed() > WAIT_FOR_BACKEND {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn on_message(s: &RealtimeState, m: &Message, retained: bool) {
    let (topic, payload) = (m.topic.as_str(), m.payload.as_ref());
    s.bridge.messages.fetch_add(1, Ordering::Relaxed);
    if crate::connect::is_ring(topic) {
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
        // A batch's readings come by themselves, once it's stored ([`take`]).
        if let Some(data) = &s.data
            && rest != Some("telemetry/batch")
        {
            floor_data::ingest::offer(data, project, topic, payload, now);
        }
        // Stored by [`take`] already: a batch's readings, and a device's own at QoS 1.
        let stored = m.taken || (m.qos > 0 && m.from.is_some());
        if rest == Some("telemetry")
            && !stored
            && let Some(t) = &s.telemetry
        {
            t.offer(project, hw, payload, now);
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

/// The readings of a batch, each as its own JSON object, and how many were refused.
pub fn split_batch(payload: &[u8]) -> (Vec<Vec<u8>>, u64) {
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(payload) else {
        return (Vec::new(), 1);
    };
    let mut rejected = items.len().saturating_sub(MAX_BATCH_READINGS) as u64;
    let mut out = Vec::with_capacity(items.len().min(MAX_BATCH_READINGS));
    for item in items.into_iter().take(MAX_BATCH_READINGS) {
        if item.is_object() {
            out.push(item.to_string().into_bytes());
        } else {
            rejected += 1;
        }
    }
    (out, rejected)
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

fn announce_command(s: &RealtimeState, project: &str, c: &floor::api::Command) {
    // Products hear about a command once it is answered or timed out.
    if c.status != floor::api::CommandStatus::Sent {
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

async fn reconcile(s: &RealtimeState, broker: &Broker) -> Result<Option<String>> {
    let as_of = OffsetDateTime::now_utc();
    let names: HashSet<String> = broker.connected_usernames().into_iter().collect();
    // Who just left may be back in a moment: that's for `note_gone` to say.
    let left: HashSet<String> = {
        let left = s.bridge.left.lock().expect("left lock");
        left.iter().map(|(_, username)| username.clone()).collect()
    };
    let changes = presence::reconcile(&s.identity.db, &names, &left, as_of).await?;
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

/// Work with the broker for as long as floord runs: last-seen times, presence, history, command
/// timeouts, and desired config published again at start.
pub fn spawn(s: RealtimeState, broker: Broker) {
    s.bridge.configured.store(true, Ordering::Relaxed);
    *s.bridge.client.lock().expect("bridge lock") = broker.downgrade();
    s.bridge.connected.store(true, Ordering::Relaxed);
    *s.bridge.since.lock().expect("bridge lock") = Some(OffsetDateTime::now_utc());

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

    let gone = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = note_gone(&gone).await {
                tracing::warn!(error = %e, "noting who went offline failed; trying again");
            }
        }
    });

    let (reconciler, rbroker) = (s.clone(), broker.clone());
    tokio::spawn(async move {
        // Not at once: floord itself was away, and its devices are on their way back.
        let first = tokio::time::Instant::now() + ALL_COME_BACK;
        let mut tick = tokio::time::interval_at(first, RECONCILE_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(
                &reconciler.identity.db,
                "devices.presence",
                "every minute",
                async { reconcile(&reconciler, &rbroker).await },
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
                crate::connect::close_forgotten(&pruner).await?;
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

    // Retained config survives in the broker's store; publish it again anyway, so a device
    // whose desired config changed while floord was down gets the newest.
    tokio::spawn(async move {
        match republish_config(&s).await {
            Ok(n) if n > 0 => tracing::info!(devices = n, "desired configs published"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "publishing desired configs failed"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads_become_json() {
        assert_eq!(payload_value(br#"{"lux":40}"#), json!({ "lux": 40 }));
        assert_eq!(payload_value(b"online"), json!("online"));
        assert_eq!(payload_value(&[0xff, 0x00]), json!({ "base64": "/wA=" }));
    }

    #[test]
    fn batches_split_into_readings() {
        let (r, bad) = split_batch(br#"[{"a":1},2,{"b":2}]"#);
        assert_eq!((r.len(), bad), (2, 1));
        assert_eq!(split_batch(b"{}").1, 1);
        let big = serde_json::to_vec(&vec![json!({"a": 1}); MAX_BATCH_READINGS + 7]).unwrap();
        let (r, bad) = split_batch(&big);
        assert_eq!((r.len(), bad), (MAX_BATCH_READINGS, 7));
    }
}
