use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use rumqttc::QoS;
use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event as MqttEvent, EventLoop, MqttOptions,
    Outgoing, Packet, Publish, SubscribeReasonCode, TlsConfiguration, Transport,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;

use crate::config::Endpoint;
use crate::device::unix_now;
use crate::messages::ota_status_body;
use crate::outbox::{OutboxStats, Queue};
use crate::{Command, Config, Desired, Device, Error, OtaOffer, OtaState, Result, Token};

/// Renew the token this long before it ends: the broker closes connections whose token ended.
const RENEW_BEFORE: i64 = 300;
/// ...plus a random part up to this, so a fleet that connected together doesn't renew together.
const RENEW_SPREAD: u64 = 600;
/// A batch not acknowledged within this goes back to the outbox.
const BATCH_ACK_TIMEOUT: Duration = Duration::from_secs(20);
/// After connecting, wait a random time up to this before sending the backlog.
const FLUSH_SPREAD: Duration = Duration::from_secs(3);
/// Floor's broker takes packets up to 256 KiB.
const MAX_PACKET: usize = 256 * 1024;
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// What happens on a device's connection.
#[derive(Debug)]
#[non_exhaustive]
pub enum Event {
    /// Connected and subscribed. Desired settings and any release offer follow at once.
    Connected,
    /// The connection dropped; it connects again by itself, with a backoff.
    Disconnected {
        reason: String,
    },
    /// Claimed but waiting for an operator's approval; it asks again every
    /// [`Config::approval_retry`] and connects once let in.
    Waiting,
    /// Revoked: the connection stops. The device must claim again.
    Revoked,
    Command(Command),
    /// New desired settings (each version once).
    Config(Desired),
    /// A release offer, or `None` when Floor withdraws it.
    Ota(Option<OtaOffer>),
    /// A message on another subtopic you subscribed to ([`Config::subscribe`]).
    Message {
        subtopic: String,
        payload: Vec<u8>,
    },
    /// A Floor Connect session started, ended or was refused (with the `connect` feature and a
    /// [`ConnectPolicy`](crate::ConnectPolicy)).
    #[cfg(feature = "connect")]
    Connect(crate::connect::ConnectEvent),
}

#[derive(Clone)]
pub(crate) enum Sink {
    Single(mpsc::Sender<Event>),
    Tagged(String, mpsc::Sender<(String, Event)>),
}

impl Sink {
    /// False when nobody listens any more.
    pub(crate) async fn send(&self, event: Event) -> bool {
        match self {
            Self::Single(tx) => tx.send(event).await.is_ok(),
            Self::Tagged(tag, tx) => tx.send((tag.clone(), event)).await.is_ok(),
        }
    }
}

struct Shared {
    prefix: String,
    client: Mutex<Option<AsyncClient>>,
    token: Mutex<Option<String>>,
    http: reqwest::Client,
    outbox: Option<Mutex<Queue>>,
    /// Publishes go to the client in the order their tags are kept.
    send_lock: tokio::sync::Mutex<()>,
    flight: Mutex<Flight>,
    /// New readings in the outbox, a batch acknowledged, or the connection changed.
    wake: Notify,
    online: watch::Sender<bool>,
}

/// Which outgoing publish is the outbox's batch, to know when the broker acknowledged it.
/// rumqttc reports every publish as it goes out (`Outgoing::Publish(pkid)`), in the order they
/// were handed to it; one tag per publish says whether it was the batch.
#[derive(Default)]
struct Flight {
    tags: VecDeque<bool>,
    /// The batch's packet id, once it went out.
    batch_pkid: Option<u16>,
    acked: bool,
    /// rumqttc held a publish back (a packet id collision), so the tags may be out of step:
    /// no batch counts as acknowledged until the next connection (it's sent again then).
    unsure: bool,
}

/// Publishes under one device's topics. Cheap to clone and to keep in other tasks.
#[derive(Clone)]
pub struct Publisher {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Publisher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Publisher")
            .field("prefix", &self.shared.prefix)
            .field("connected", &self.is_connected())
            .finish()
    }
}

impl Publisher {
    fn new(prefix: String, http: reqwest::Client, outbox: Option<Queue>) -> Self {
        Self {
            shared: Arc::new(Shared {
                prefix,
                client: Mutex::new(None),
                token: Mutex::new(None),
                http,
                outbox: outbox.map(Mutex::new),
                send_lock: tokio::sync::Mutex::new(()),
                flight: Mutex::new(Flight::default()),
                wake: Notify::new(),
                online: watch::channel(false).0,
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn detached() -> Self {
        Self::new("test/DEV/".into(), reqwest::Client::new(), None)
    }

    #[cfg(test)]
    pub(crate) fn detached_with_outbox(outbox: crate::Outbox) -> Self {
        Self::new(
            "test/DEV/".into(),
            reqwest::Client::new(),
            Some(Queue::new(outbox)),
        )
    }

    /// What the outbox holds and has done, when the device keeps one.
    pub fn outbox(&self) -> Option<OutboxStats> {
        self.shared
            .outbox
            .as_ref()
            .map(|q| q.lock().expect("outbox lock").stats())
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.shared.http
    }

    fn set_client(&self, client: Option<AsyncClient>) {
        let online = client.is_some();
        *self.shared.client.lock().expect("publisher lock") = client;
        if !online {
            // Whatever was in flight is lost with the connection; the batch goes out again.
            *self.shared.flight.lock().expect("flight lock") = Flight::default();
            if let Some(q) = &self.shared.outbox {
                q.lock().expect("outbox lock").release();
            }
        }
        self.shared.online.send_replace(online);
        self.shared.wake.notify_waiters();
    }

    /// rumqttc sent a publish (`pkid` 0 for QoS 0).
    fn sent(&self, pkid: u16) {
        let mut f = self.shared.flight.lock().expect("flight lock");
        if f.tags.pop_front() == Some(true) && !f.unsure {
            f.batch_pkid = Some(pkid);
        }
    }

    /// The broker acknowledged a QoS 1 publish.
    fn acked(&self, pkid: u16) {
        let mut f = self.shared.flight.lock().expect("flight lock");
        if f.batch_pkid == Some(pkid) {
            f.batch_pkid = None;
            f.acked = true;
            drop(f);
            self.shared.wake.notify_waiters();
        }
    }

    fn collided(&self) {
        let mut f = self.shared.flight.lock().expect("flight lock");
        f.unsure = true;
        f.batch_pkid = None;
    }

    pub fn is_connected(&self) -> bool {
        self.shared.client.lock().expect("publisher lock").is_some()
    }

    /// The current device token, for the product's `#[post(device)]` routes
    /// (`Authorization: Bearer <token>`).
    pub fn access_token(&self) -> Option<String> {
        self.shared.token.lock().expect("publisher lock").clone()
    }

    /// Publish on a subtopic of the device's own (`telemetry`, `app/display`, …). Fails with
    /// [`Error::NotConnected`] while the connection is down: nothing is queued for later.
    pub async fn publish(
        &self,
        subtopic: &str,
        payload: impl Into<Vec<u8>>,
        qos: QoS,
        retain: bool,
    ) -> Result<()> {
        self.publish_tagged(subtopic, payload.into(), qos, retain, false)
            .await
    }

    async fn publish_tagged(
        &self,
        subtopic: &str,
        payload: Vec<u8>,
        qos: QoS,
        retain: bool,
        batch: bool,
    ) -> Result<()> {
        let _order = self.shared.send_lock.lock().await;
        let client = self
            .shared
            .client
            .lock()
            .expect("publisher lock")
            .clone()
            .ok_or(Error::NotConnected)?;
        self.shared
            .flight
            .lock()
            .expect("flight lock")
            .tags
            .push_back(batch);
        let sent = client
            .publish(
                format!("{}{subtopic}", self.shared.prefix),
                qos,
                retain,
                payload,
            )
            .await;
        if let Err(e) = sent {
            self.shared
                .flight
                .lock()
                .expect("flight lock")
                .tags
                .pop_back();
            return Err(Error::Mqtt(e.to_string()));
        }
        Ok(())
    }

    async fn publish_json(
        &self,
        subtopic: &str,
        body: &Value,
        qos: QoS,
        retain: bool,
    ) -> Result<()> {
        self.publish(subtopic, serde_json::to_vec(body)?, qos, retain)
            .await
    }

    /// Readings, as a JSON object (fields of the device's type). It's stamped with `ts` (unix
    /// milliseconds) unless it has one. Online it goes out at once (QoS 0); offline it waits in
    /// the [`Outbox`](crate::Outbox) and goes out in a batch after the next connect, so this
    /// only fails offline when the device keeps no outbox ([`Config::no_outbox`]).
    pub async fn telemetry(&self, readings: &impl Serialize) -> Result<()> {
        let now_ms = unix_now_ms();
        let mut value = serde_json::to_value(readings)?;
        let Value::Object(map) = &mut value else {
            return Err(Error::Config("telemetry must be a JSON object".into()));
        };
        let at_ms = match map.get("ts") {
            Some(ts) => ts_ms(ts).unwrap_or(now_ms),
            None => {
                map.insert("ts".into(), json!(now_ms));
                now_ms
            }
        };
        let body = serde_json::to_vec(&value)?;
        let Some(outbox) = &self.shared.outbox else {
            return self
                .publish("telemetry", body, QoS::AtMostOnce, false)
                .await;
        };
        // Online with nothing waiting: straight out. Otherwise behind the backlog, so readings
        // reach Floor oldest first.
        let waiting = !outbox.lock().expect("outbox lock").is_empty();
        if !waiting && self.is_connected() {
            match self
                .publish("telemetry", body.clone(), QoS::AtMostOnce, false)
                .await
            {
                Err(Error::NotConnected | Error::Mqtt(_)) => {}
                other => return other,
            }
        }
        outbox.lock().expect("outbox lock").push(body, at_ms);
        self.shared.wake.notify_waiters();
        Ok(())
    }

    /// Several readings at once (a JSON object each, up to 500), as one `telemetry/batch`
    /// message at QoS 1: readings the device sampled itself (a sensor's buffer, a LoRa node's
    /// backlog). Give each its own `ts`: Floor keeps one point per field and time, and readings
    /// without one are all stamped now. They go through the outbox like
    /// [`Publisher::telemetry`].
    pub async fn telemetry_batch<T: Serialize>(&self, readings: &[T]) -> Result<()> {
        if readings.len() > crate::outbox::MAX_BATCH {
            return Err(Error::Config(format!(
                "at most {} readings in a batch",
                crate::outbox::MAX_BATCH
            )));
        }
        let now_ms = unix_now_ms();
        let mut items = Vec::with_capacity(readings.len());
        for r in readings {
            let mut v = serde_json::to_value(r)?;
            let Value::Object(map) = &mut v else {
                return Err(Error::Config("every reading must be a JSON object".into()));
            };
            let at = match map.get("ts") {
                Some(ts) => ts_ms(ts).unwrap_or(now_ms),
                None => {
                    map.insert("ts".into(), json!(now_ms));
                    now_ms
                }
            };
            items.push((serde_json::to_vec(&v)?, at));
        }
        if let Some(outbox) = &self.shared.outbox {
            let mut q = outbox.lock().expect("outbox lock");
            for (body, at) in items {
                q.push(body, at);
            }
            drop(q);
            self.shared.wake.notify_waiters();
            return Ok(());
        }
        let mut payload = b"[".to_vec();
        for (i, (body, _)) in items.iter().enumerate() {
            if i > 0 {
                payload.push(b',');
            }
            payload.extend_from_slice(body);
        }
        payload.push(b']');
        self.publish("telemetry/batch", payload, QoS::AtLeastOnce, false)
            .await
    }

    /// An event for the product (`events`: a door forced, a fault), QoS 1. Not kept offline.
    pub async fn event(&self, event: &impl Serialize) -> Result<()> {
        self.publish(
            "events",
            serde_json::to_vec(event)?,
            QoS::AtLeastOnce,
            false,
        )
        .await
    }

    /// Health for the console: `rssi_dbm`, `uptime_s`, `free_heap_kb`, `temp_c`… QoS 0.
    pub async fn health(&self, health: &impl Serialize) -> Result<()> {
        self.publish(
            "health",
            serde_json::to_vec(health)?,
            QoS::AtMostOnce,
            false,
        )
        .await
    }

    /// Answer a command as done (on `cmd/ack`).
    pub async fn ack(&self, command_id: &str, result: impl Serialize) -> Result<()> {
        let body = json!({ "id": command_id, "ok": true, "result": serde_json::to_value(result)? });
        self.publish_json("cmd/ack", &body, QoS::AtLeastOnce, false)
            .await
    }

    /// Answer a command as failed.
    pub async fn fail(&self, command_id: &str, error: impl Into<String>) -> Result<()> {
        let body = json!({ "id": command_id, "ok": false, "error": error.into() });
        self.publish_json("cmd/ack", &body, QoS::AtLeastOnce, false)
            .await
    }

    /// Report the settings the device runs (retained on `state`).
    pub async fn report_state(&self, version: i64, config: &Map<String, Value>) -> Result<()> {
        let body = json!({ "version": version, "config": config });
        self.publish_json("state", &body, QoS::AtLeastOnce, true)
            .await
    }

    /// Report an update's progress (on `ota/status`).
    pub async fn ota_status(&self, release: &str, state: OtaState) -> Result<()> {
        self.publish_json(
            "ota/status",
            &ota_status_body(release, &state),
            QoS::AtLeastOnce,
            false,
        )
        .await
    }
}

/// A running connection. Read its events with [`Connection::next`] (keep reading: the
/// connection waits while its events aren't taken); publish through it or a [`Publisher`].
#[derive(Debug)]
pub struct Connection {
    rx: mpsc::Receiver<Event>,
    handle: Handle,
}

impl Connection {
    /// The next event; `None` once the connection stopped (closed or revoked).
    pub async fn next(&mut self) -> Option<Event> {
        self.rx.recv().await
    }

    pub fn publisher(&self) -> Publisher {
        self.handle.publisher.clone()
    }

    pub fn is_connected(&self) -> bool {
        self.handle.publisher.is_connected()
    }

    pub fn access_token(&self) -> Option<String> {
        self.handle.publisher.access_token()
    }

    pub async fn telemetry(&self, readings: &impl Serialize) -> Result<()> {
        self.handle.publisher.telemetry(readings).await
    }

    pub async fn health(&self, health: &impl Serialize) -> Result<()> {
        self.handle.publisher.health(health).await
    }

    pub async fn publish(
        &self,
        subtopic: &str,
        payload: impl Into<Vec<u8>>,
        qos: QoS,
        retain: bool,
    ) -> Result<()> {
        self.handle
            .publisher
            .publish(subtopic, payload, qos, retain)
            .await
    }

    /// Disconnect cleanly and stop.
    pub async fn close(self) {
        self.handle.close().await;
    }
}

#[derive(Debug)]
pub(crate) struct Handle {
    pub(crate) publisher: Publisher,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Handle {
    pub(crate) async fn close(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

pub(crate) fn spawn_single(device: Device, token: Option<Token>) -> Connection {
    let (tx, rx) = mpsc::channel(256);
    let handle = spawn(device, token, Sink::Single(tx));
    Connection { rx, handle }
}

pub(crate) fn spawn(device: Device, token: Option<Token>, sink: Sink) -> Handle {
    let outbox = device.config().outbox.clone().map(Queue::new);
    let has_outbox = outbox.is_some();
    let publisher = Publisher::new(device.config().prefix(), device.http().clone(), outbox);
    let (stop, stop_rx) = watch::channel(false);
    let flusher = has_outbox.then(|| tokio::spawn(flush(publisher.clone(), stop_rx.clone())));
    let p = publisher.clone();
    let task = tokio::spawn(async move {
        run(device, token, sink, p.clone(), stop_rx).await;
        if let Some(f) = flusher {
            let _ = f.await;
        }
        if let Some(q) = &p.shared.outbox {
            q.lock().expect("outbox lock").save();
        }
    });
    Handle {
        publisher,
        stop,
        task,
    }
}

/// Send the outbox's backlog: one batch in flight at a time, each removed once acknowledged.
async fn flush(p: Publisher, mut stop: watch::Receiver<bool>) {
    let Some(outbox) = &p.shared.outbox else {
        return;
    };
    let mut online = p.shared.online.subscribe();
    let mut save = tokio::time::interval(Duration::from_secs(5));
    save.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        // Wait to be online.
        while !*online.borrow_and_update() {
            tokio::select! {
                _ = stop.changed() => return,
                r = online.changed() => if r.is_err() { return },
                _ = save.tick() => outbox.lock().expect("outbox lock").save(),
            }
        }
        // A fleet coming back together doesn't send its backlogs together.
        if wait(&mut stop, jitter_upto(FLUSH_SPREAD)).await {
            return;
        }
        while *online.borrow() {
            let wake = p.shared.wake.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let next = outbox.lock().expect("outbox lock").lease(unix_now_ms());
            let Some((batch, n)) = next else {
                tokio::select! {
                    _ = stop.changed() => return,
                    () = &mut wake => {}
                    _ = save.tick() => outbox.lock().expect("outbox lock").save(),
                }
                continue;
            };
            p.shared.flight.lock().expect("flight lock").acked = false;
            if p.publish_tagged("telemetry/batch", batch, QoS::AtLeastOnce, false, true)
                .await
                .is_err()
            {
                outbox.lock().expect("outbox lock").release();
                break;
            }
            let deadline = tokio::time::sleep(BATCH_ACK_TIMEOUT);
            tokio::pin!(deadline);
            let acked = loop {
                let wake = p.shared.wake.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                if p.shared.flight.lock().expect("flight lock").acked {
                    break true;
                }
                if !*online.borrow() {
                    break false;
                }
                tokio::select! {
                    _ = stop.changed() => {
                        outbox.lock().expect("outbox lock").release();
                        return;
                    }
                    () = &mut deadline => break false,
                    () = &mut wake => {}
                }
            };
            let done = {
                let mut q = outbox.lock().expect("outbox lock");
                if acked && q.leased() == n {
                    q.ack();
                    true
                } else {
                    q.release();
                    false
                }
            };
            if done {
                tracing::debug!(readings = n, "outbox batch acknowledged");
            } else {
                tracing::debug!(
                    readings = n,
                    "outbox batch not acknowledged; sending it again later"
                );
                if wait(&mut stop, Duration::from_secs(5)).await {
                    return;
                }
            }
        }
    }
}

/// Sleep, unless told to stop first. True when it should stop.
async fn wait(stop: &mut watch::Receiver<bool>, how_long: Duration) -> bool {
    tokio::select! {
        () = tokio::time::sleep(how_long) => *stop.borrow(),
        changed = stop.changed() => changed.is_err() || *stop.borrow(),
    }
}

fn next_backoff(d: Duration) -> Duration {
    (d * 2).min(MAX_BACKOFF)
}

/// A random number below `n` (0 when `n` is 0).
pub(crate) fn random_below(n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_err() {
        return n / 2;
    }
    u64::from_le_bytes(b) % n
}

/// Somewhere in [0, d].
fn jitter_upto(d: Duration) -> Duration {
    Duration::from_millis(random_below(d.as_millis() as u64 + 1))
}

/// Somewhere in [d/2, d]: a backoff that keeps its size but doesn't line up with the fleet's.
fn jittered(d: Duration) -> Duration {
    d / 2 + jitter_upto(d / 2)
}

pub(crate) fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// A reading's `ts` (seconds, milliseconds or RFC 3339) in milliseconds, as Floor reads it.
fn ts_ms(ts: &Value) -> Option<i64> {
    let t = ts.as_f64()?;
    Some(if t > 1e11 {
        t as i64
    } else {
        (t * 1000.0) as i64
    })
}

async fn close(publisher: &Publisher, client: AsyncClient, el: &mut EventLoop) {
    publisher.set_client(None);
    if client.try_disconnect().is_ok() {
        // Let the DISCONNECT go out, so the broker doesn't publish the will.
        let _ = tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                match el.poll().await {
                    Ok(MqttEvent::Outgoing(rumqttc::Outgoing::Disconnect)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        })
        .await;
    }
}

async fn run(
    device: Device,
    mut token: Option<Token>,
    sink: Sink,
    publisher: Publisher,
    mut stop: watch::Receiver<bool>,
) {
    let cfg = device.config().clone();
    let prefix = cfg.prefix();
    let mut backoff = Duration::from_secs(1);
    let mut said_waiting = false;
    let mut seen = Seen::default();
    #[cfg(feature = "connect")]
    let agent = cfg
        .connect
        .clone()
        .map(|policy| crate::connect::Agent::new(policy, &cfg));

    'outer: loop {
        if *stop.borrow() {
            break;
        }
        let fresh = token
            .as_ref()
            .is_some_and(|t| t.expires_at() - unix_now() > RENEW_BEFORE);
        if !fresh {
            match device.token().await {
                Ok(t) => {
                    token = Some(t);
                    said_waiting = false;
                }
                Err(Error::Pending) => {
                    if !said_waiting {
                        if !sink.send(Event::Waiting).await {
                            break;
                        }
                        said_waiting = true;
                    }
                    if wait(&mut stop, cfg.approval_retry).await {
                        break;
                    }
                    continue;
                }
                Err(Error::Revoked) => {
                    sink.send(Event::Revoked).await;
                    break;
                }
                Err(e) => {
                    let reason = format!("getting a token: {e}");
                    if !sink.send(Event::Disconnected { reason }).await
                        || wait(&mut stop, jittered(backoff)).await
                    {
                        break;
                    }
                    backoff = next_backoff(backoff);
                    continue;
                }
            }
        }
        let Some(t) = token.as_ref() else { continue };
        *publisher.shared.token.lock().expect("publisher lock") = Some(t.access_token.clone());
        let opts = match mqtt_options(&cfg, t) {
            Ok(o) => o,
            Err(e) => {
                sink.send(Event::Disconnected {
                    reason: e.to_string(),
                })
                .await;
                break;
            }
        };
        let (client, mut el) = AsyncClient::new(opts, 64);
        // Renew 5 to 15 minutes before the token ends, so devices that connected together
        // (after a floord restart, say) don't all reconnect together every hour.
        let spread = random_below(RENEW_SPREAD) as i64;
        let renew_in = (t.expires_at() - RENEW_BEFORE - spread - unix_now()).max(1) as u64;
        let mut was_up = false;
        let renew = tokio::time::sleep(Duration::from_secs(renew_in));
        tokio::pin!(renew);

        loop {
            tokio::select! {
                _ = stop.changed() => {
                    close(&publisher, client, &mut el).await;
                    break 'outer;
                }
                () = &mut renew => {
                    // A new token and a new connection; Connected comes again.
                    tracing::debug!(device = %cfg.hardware_id, "renewing the device token");
                    close(&publisher, client, &mut el).await;
                    continue 'outer;
                }
                ev = el.poll() => match ev {
                    Ok(MqttEvent::Incoming(Packet::ConnAck(_))) => {
                        was_up = true;
                        #[cfg(feature = "connect")]
                        let ring = agent.is_some().then(|| "connect/ring".to_owned());
                        #[cfg(not(feature = "connect"))]
                        let ring: Option<String> = None;
                        let subs = ["cmd", "config", "ota"]
                            .iter()
                            .map(|s| (*s).to_owned())
                            .chain(ring)
                            .chain(cfg.subscribe.iter().cloned());
                        for sub in subs {
                            if let Err(e) = client.subscribe(format!("{prefix}{sub}"), QoS::AtLeastOnce).await {
                                tracing::warn!(error = %e, "subscribe failed");
                            }
                        }
                        publisher.set_client(Some(client.clone()));
                        backoff = Duration::from_secs(1);
                        if !sink.send(Event::Connected).await {
                            close(&publisher, client, &mut el).await;
                            break 'outer;
                        }
                    }
                    Ok(MqttEvent::Incoming(Packet::SubAck(ack))) => {
                        if ack.return_codes.iter().any(|c| matches!(c, SubscribeReasonCode::Failure)) {
                            tracing::warn!(device = %cfg.hardware_id, "the broker refused a subscription");
                        }
                    }
                    Ok(MqttEvent::Outgoing(Outgoing::Publish(pkid))) => publisher.sent(pkid),
                    Ok(MqttEvent::Outgoing(Outgoing::AwaitAck(_))) => publisher.collided(),
                    Ok(MqttEvent::Incoming(Packet::PubAck(ack))) => publisher.acked(ack.pkid),
                    #[cfg(feature = "connect")]
                    Ok(MqttEvent::Incoming(Packet::Publish(p)))
                        if agent.is_some() && p.topic.strip_prefix(prefix.as_str()) == Some("connect/ring") =>
                    {
                        if let Some(agent) = &agent {
                            agent.ring(&p.payload, &sink).await;
                        }
                    }
                    Ok(MqttEvent::Incoming(Packet::Publish(p))) => {
                        if let Some(event) = route(&prefix, &publisher, &p, &mut seen)
                            && !sink.send(event).await
                        {
                            close(&publisher, client, &mut el).await;
                            break 'outer;
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        publisher.set_client(None);
                        if matches!(
                            e,
                            ConnectionError::ConnectionRefused(
                                ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized
                            )
                        ) {
                            // A revoked device, or a token that stopped working: asking for a
                            // new one tells which.
                            token = None;
                        }
                        // A connection that was up drops: everyone else's likely did too (floord
                        // restarted), so come back at a random moment within the spread.
                        // Failing to connect: back off, with jitter.
                        let pause = if was_up {
                            jitter_upto(cfg.reconnect_spread)
                        } else {
                            let p = jittered(backoff);
                            backoff = next_backoff(backoff);
                            p
                        };
                        if !sink.send(Event::Disconnected { reason: e.to_string() }).await
                            || wait(&mut stop, pause).await
                        {
                            break 'outer;
                        }
                        continue 'outer;
                    }
                }
            }
        }
    }
    publisher.set_client(None);
}

/// Retained messages come again on every connect: hand each config version and offer over once.
#[derive(Default)]
struct Seen {
    config_version: Option<i64>,
    offer: Option<String>,
}

fn route(prefix: &str, publisher: &Publisher, p: &Publish, seen: &mut Seen) -> Option<Event> {
    let sub = p.topic.strip_prefix(prefix)?;
    match sub {
        "cmd" => {
            let cmd = Command::parse(&p.payload, publisher.clone())?;
            // Past expires_at, Floor has marked it timed out already.
            if cmd.expires_at != 0 && unix_now() > cmd.expires_at {
                return None;
            }
            Some(Event::Command(cmd))
        }
        "config" => {
            let desired = Desired::parse(&p.payload, publisher.clone())?;
            if seen.config_version == Some(desired.version) {
                return None;
            }
            seen.config_version = Some(desired.version);
            Some(Event::Config(desired))
        }
        "ota" if p.payload.is_empty() => seen.offer.take().map(|_| Event::Ota(None)),
        "ota" => {
            let offer = OtaOffer::parse(&p.payload, publisher.clone())?;
            if seen.offer.as_deref() == Some(offer.release.as_str()) {
                return None;
            }
            seen.offer = Some(offer.release.clone());
            Some(Event::Ota(Some(offer)))
        }
        other => Some(Event::Message {
            subtopic: other.to_owned(),
            payload: p.payload.to_vec(),
        }),
    }
}

fn tls_config() -> Result<TlsConfiguration> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| Error::Mqtt(format!("TLS: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(TlsConfiguration::from(config))
}

fn mqtt_options(cfg: &Config, t: &Token) -> Result<MqttOptions> {
    let endpoint = cfg.mqtt_endpoint()?;
    let (host, port) = match &endpoint {
        Endpoint::Tcp { host, port } | Endpoint::Tls { host, port } => (host.clone(), *port),
        // rumqttc takes the whole URL as the host for WebSocket.
        Endpoint::Ws { url, port } | Endpoint::Wss { url, port } => (url.clone(), *port),
    };
    // The username is also the client id: connecting again takes the old session over.
    let mut o = MqttOptions::new(t.mqtt_username.clone(), host, port);
    o.set_credentials(t.mqtt_username.clone(), t.access_token.clone());
    o.set_keep_alive(cfg.keep_alive);
    o.set_clean_session(true);
    o.set_max_packet_size(MAX_PACKET, MAX_PACKET);
    match endpoint {
        Endpoint::Tcp { .. } => {}
        Endpoint::Tls { .. } => {
            o.set_transport(Transport::tls_with_config(tls_config()?));
        }
        Endpoint::Ws { .. } => {
            o.set_transport(Transport::Ws);
        }
        Endpoint::Wss { .. } => {
            o.set_transport(Transport::wss_with_config(tls_config()?));
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes_compat::publish;

    mod bytes_compat {
        use rumqttc::{Publish, QoS};

        pub fn publish(topic: &str, payload: &[u8]) -> Publish {
            Publish::new(topic, QoS::AtLeastOnce, payload.to_vec())
        }
    }

    #[tokio::test]
    async fn routes_messages_once() {
        let p = Publisher::detached();
        let mut seen = Seen::default();
        let prefix = "test/DEV/";
        let now = unix_now();

        let cmd = format!(
            r#"{{"id":"1","name":"reboot","sent_at":{now},"expires_at":{}}}"#,
            now + 30
        );
        assert!(matches!(
            route(prefix, &p, &publish("test/DEV/cmd", cmd.as_bytes()), &mut seen),
            Some(Event::Command(c)) if c.name == "reboot"
        ));
        let old = r#"{"id":"2","name":"reboot","sent_at":1,"expires_at":2}"#;
        assert!(
            route(
                prefix,
                &p,
                &publish("test/DEV/cmd", old.as_bytes()),
                &mut seen
            )
            .is_none()
        );

        let cfg = br#"{"version":3,"config":{"a":1}}"#;
        assert!(matches!(
            route(prefix, &p, &publish("test/DEV/config", cfg), &mut seen),
            Some(Event::Config(d)) if d.version == 3
        ));
        assert!(route(prefix, &p, &publish("test/DEV/config", cfg), &mut seen).is_none());

        let offer = br#"{"release":"r1","url":"https://x","version":"2"}"#;
        assert!(matches!(
            route(prefix, &p, &publish("test/DEV/ota", offer), &mut seen),
            Some(Event::Ota(Some(o))) if o.release == "r1"
        ));
        assert!(route(prefix, &p, &publish("test/DEV/ota", offer), &mut seen).is_none());
        assert!(matches!(
            route(prefix, &p, &publish("test/DEV/ota", b""), &mut seen),
            Some(Event::Ota(None))
        ));
        assert!(route(prefix, &p, &publish("test/DEV/ota", b""), &mut seen).is_none());

        assert!(matches!(
            route(prefix, &p, &publish("test/DEV/app/display", b"hi"), &mut seen),
            Some(Event::Message { subtopic, payload }) if subtopic == "app/display" && payload == b"hi"
        ));
        assert!(
            route(
                prefix,
                &p,
                &publish("test/OTHER/cmd", cmd.as_bytes()),
                &mut seen
            )
            .is_none()
        );
        assert!(route(prefix, &p, &publish("test/DEV/cmd", b"not json"), &mut seen).is_none());
    }

    #[tokio::test]
    async fn offline_telemetry_waits_in_the_outbox() {
        let p = Publisher::detached_with_outbox(crate::Outbox::new().capacity(2));
        let a_minute_ago = unix_now() - 60;
        p.telemetry(&json!({ "temp_c": 20 })).await.unwrap();
        p.telemetry(&json!({ "temp_c": 21, "ts": a_minute_ago }))
            .await
            .unwrap();
        p.telemetry(&json!({ "temp_c": 22 })).await.unwrap();
        let stats = p.outbox().unwrap();
        assert_eq!((stats.queued, stats.dropped_full), (2, 1));
        let (batch, n) = p
            .shared
            .outbox
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .lease(unix_now_ms())
            .unwrap();
        assert_eq!(n, 2);
        let v: Value = serde_json::from_slice(&batch).unwrap();
        // Its own ts kept (seconds); the other stamped in milliseconds when taken.
        assert_eq!(v[0]["ts"], a_minute_ago);
        assert!(v[1]["ts"].as_i64().unwrap() > 1_700_000_000_000);
        assert!(p.telemetry(&json!([1, 2])).await.is_err());
    }

    #[tokio::test]
    async fn publishing_needs_a_connection() {
        let p = Publisher::detached();
        assert!(matches!(
            p.telemetry(&json!({ "a": 1 })).await,
            Err(Error::NotConnected)
        ));
        assert!(!p.is_connected());
        assert!(p.access_token().is_none());
    }

    #[test]
    fn options_follow_the_token() {
        let cfg = Config::new("http://127.0.0.1:8080", "sl", "GW-1");
        let t = Token {
            access_token: "tok".into(),
            token_type: "Bearer".into(),
            expires_in: 3600,
            mqtt_username: "sl:GW-1".into(),
            mqtt_topics: "sl/GW-1/#".into(),
            media_path: "sl/GW-1".into(),
            issued_at: 0,
        };
        let o = mqtt_options(&cfg, &t).unwrap();
        assert_eq!(o.client_id(), "sl:GW-1");
        assert_eq!(o.broker_address(), ("127.0.0.1".to_owned(), 1883));
        let login = o.credentials().unwrap();
        assert_eq!(
            (login.username.as_str(), login.password.as_str()),
            ("sl:GW-1", "tok")
        );
        let tls = mqtt_options(&cfg.mqtt("mqtts://floor.test"), &t).unwrap();
        assert_eq!(tls.broker_address(), ("floor.test".to_owned(), 8883));
        assert!(matches!(tls.transport(), Transport::Tls(_)));
    }
}
