use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use rumqttc::QoS;
use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event as MqttEvent, EventLoop, MqttOptions,
    NetworkOptions, Outgoing, Packet, Publish, StateError, SubscribeReasonCode, TlsConfiguration,
    Transport,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::clock::floor_now;
use crate::clock::{parse_rfc3339_ms, unix_now_ms};
use crate::config::Endpoint;
use crate::device::unix_now;
use crate::messages::ota_status_body;
use crate::outbox::{Batch, Leased, MAX_BATCH_BYTES, OutboxStats, Queue, Route};
use crate::{Command, Config, Desired, Device, Error, OtaOffer, OtaState, Result, Token};

/// Renew the token this long before it ends: the broker closes connections whose token ended.
const RENEW_BEFORE: i64 = 300;
/// ...plus a random part up to this, so a fleet that connected together doesn't renew together.
const RENEW_SPREAD: u64 = 600;
/// A renewal that failed is tried again after this, plus up to as much again. The connection stays
/// up meanwhile.
const RENEW_AGAIN: Duration = Duration::from_secs(30);
/// This often in a row a network may refuse one way to Floor before the other is tried.
const TRIES: u32 = 2;
/// How many times longer than usual the device waits, at most, on a link that proves too slow.
const MOST_PATIENCE: u32 = 4;
/// floord acknowledges once it has stored, so while its database restarts this can take a while.
/// Past this the connection is taken for broken and made again.
const ACK_TIMEOUT: Duration = Duration::from_secs(300);
/// After connecting with a backlog (this many readings or more), wait a random time up to the
/// spread before sending it.
const BACKLOG: usize = 20;
const FLUSH_SPREAD: Duration = Duration::from_secs(3);
/// Batches start this big, grow while the link takes them quickly and shrink when it doesn't.
const FIRST_BATCH_BYTES: usize = 16 * 1024;
const LEAST_BATCH_BYTES: usize = 1024;
const QUICK_ACK: Duration = Duration::from_secs(2);
const SLOW_ACK: Duration = Duration::from_secs(10);
/// Floor's broker takes packets up to 256 KiB.
const MAX_PACKET: usize = 256 * 1024;
/// To connect (TCP, TLS and the broker's answer), and to hand the network what's to be sent. A
/// satellite or 2G link needs more than the few seconds a data center does.
const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// A connection that lasted this long was a good one: the next backoff starts over. (floord slows
/// a device that keeps connecting down.)
const LASTED: Duration = Duration::from_secs(60);
/// On close, wait this long at most for what's in the outbox to reach Floor.
const DRAIN: Duration = Duration::from_secs(5);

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
    link: Mutex<Link>,
    token: Mutex<Option<String>>,
    http: reqwest::Client,
    outbox: Option<Mutex<Queue>>,
    /// Publishes go to the client in the order their tags are kept.
    send_lock: tokio::sync::Mutex<()>,
    /// Something new in the outbox, an acknowledgment, or the connection changed.
    wake: Notify,
    /// The connection stopped answering: make a new one.
    broken: Notify,
    online: watch::Sender<bool>,
}

/// What a publish carries, to know what an acknowledgment is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carries {
    /// Not from the outbox.
    Nothing,
    /// The batch of readings with this number.
    Readings(u64),
    /// The outbox message with this number.
    Message(u64),
    /// The publish somebody waits for ([`Publisher::publish_and_wait`]), with this number.
    Awaited(u64),
}

/// The connection, and what's on its way over it. rumqttc reports every publish as it goes out
/// (`Outgoing::Publish(pkid)`), in the order they were handed to it, so one tag per publish
/// tells what each packet id carries.
#[derive(Default)]
struct Link {
    client: Option<AsyncClient>,
    /// Counts connections, so nothing said about one is taken for the next.
    number: u64,
    tags: VecDeque<Carries>,
    flying: HashMap<u16, Carries>,
    /// Who waits for which publish. They go with the connection, which tells them it's lost.
    awaited: HashMap<u64, oneshot::Sender<()>>,
    /// Goes on over connections, so no number is given twice.
    last_awaited: u64,
}

/// Takes the last tag back when its publish never reached the client (an error, or the caller
/// gave up waiting).
struct Tag<'a> {
    link: &'a Mutex<Link>,
    number: u64,
    sent: bool,
}

impl Drop for Tag<'_> {
    fn drop(&mut self) {
        if !self.sent {
            let mut link = self.link.lock().expect("link lock");
            if link.number == self.number {
                link.tags.pop_back();
            }
        }
    }
}

/// Forgets who waited for a publish, once they no longer do.
struct Waiting<'a> {
    link: &'a Mutex<Link>,
    number: u64,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut link = self.link.lock().expect("link lock");
        if link.number == self.number {
            link.awaited.remove(&self.id);
        }
    }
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
                link: Mutex::new(Link::default()),
                token: Mutex::new(None),
                http,
                outbox: outbox.map(Mutex::new),
                send_lock: tokio::sync::Mutex::new(()),
                wake: Notify::new(),
                broken: Notify::new(),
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
        self.with_outbox(|q| q.stats())
    }

    fn with_outbox<T>(&self, f: impl FnOnce(&mut Queue) -> T) -> Option<T> {
        let q = self.shared.outbox.as_ref()?;
        Some(f(&mut q.lock().expect("outbox lock")))
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.shared.http
    }

    fn set_client(&self, client: Option<AsyncClient>) {
        let online = client.is_some();
        {
            let mut link = self.shared.link.lock().expect("link lock");
            if !online && link.client.is_none() {
                return;
            }
            *link = Link {
                client,
                number: link.number + 1,
                last_awaited: link.last_awaited,
                ..Link::default()
            };
        }
        // Whatever was in flight on the old one goes out again on the next.
        self.with_outbox(Queue::release);
        self.shared.online.send_replace(online);
        self.shared.wake.notify_waiters();
    }

    /// rumqttc sent a publish (`pkid` 0 for QoS 0).
    fn sent(&self, pkid: u16) {
        let mut link = self.shared.link.lock().expect("link lock");
        match link.tags.pop_front() {
            None | Some(Carries::Nothing) => {}
            Some(c) => {
                link.flying.insert(pkid, c);
            }
        }
    }

    /// The broker acknowledged a QoS 1 publish.
    fn acked(&self, pkid: u16) {
        let what = self
            .shared
            .link
            .lock()
            .expect("link lock")
            .flying
            .remove(&pkid);
        match what {
            Some(Carries::Readings(id)) => self.with_outbox(|q| q.ack_batch(id)),
            Some(Carries::Message(id)) => self.with_outbox(|q| q.ack_message(id)),
            Some(Carries::Awaited(id)) => {
                let mut link = self.shared.link.lock().expect("link lock");
                if let Some(tx) = link.awaited.remove(&id) {
                    // Whoever waited may have given up.
                    let _ = tx.send(());
                }
                return;
            }
            None | Some(Carries::Nothing) => return,
        };
        self.shared.wake.notify_waiters();
    }

    pub fn is_connected(&self) -> bool {
        self.shared.link.lock().expect("link lock").client.is_some()
    }

    /// The current device token, for the product's `#[post(device)]` routes
    /// (`Authorization: Bearer <token>`).
    pub fn access_token(&self) -> Option<String> {
        self.shared.token.lock().expect("token lock").clone()
    }

    /// Publish on a subtopic of the device's own (`app/display`, …). Fails with
    /// [`Error::NotConnected`] while the connection is down, and nothing is kept: use
    /// [`Publisher::telemetry`] and [`Publisher::event`] for what must arrive.
    ///
    /// It returns once the message is in the queue of what's to be sent (up to 64), which on a
    /// slow link can be long before it leaves: see [`Publisher::publish_and_wait`]. Floor takes
    /// 50 messages a second from a device, with bursts of 200. Past that QoS 1 messages wait
    /// their turn, and QoS 0 ones are dropped.
    pub async fn publish(
        &self,
        subtopic: &str,
        payload: impl Into<Vec<u8>>,
        qos: QoS,
        retain: bool,
    ) -> Result<()> {
        self.send(subtopic, payload.into(), qos, retain, Carries::Nothing)
            .await
    }

    /// Publish at QoS 1 and wait until Floor has acknowledged it, so it has left the device and
    /// crossed the link. For what's only worth sending fresh, such as camera previews: send one,
    /// wait, then send the newest, and a slow link gets fewer pictures instead of old ones.
    ///
    /// Fails with [`Error::NotConnected`] when the connection is down, or drops before the
    /// answer: Floor may or may not have it then, and it isn't sent again. To wait no longer
    /// than you like, put it in `tokio::time::timeout`; the message still goes out.
    ///
    /// The answer comes while the connection's events are read, so don't wait for it in the
    /// task that calls [`Connection::next`]. Floor also acknowledges what it won't take, on
    /// topics that aren't the device's or past a billing limit.
    pub async fn publish_and_wait(
        &self,
        subtopic: &str,
        payload: impl Into<Vec<u8>>,
        retain: bool,
    ) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        let (number, id) = {
            let mut link = self.shared.link.lock().expect("link lock");
            if link.client.is_none() {
                return Err(Error::NotConnected);
            }
            link.last_awaited += 1;
            let id = link.last_awaited;
            link.awaited.insert(id, tx);
            (link.number, id)
        };
        // Whatever ends this, nobody waits for it any more.
        let _waiting = Waiting {
            link: &self.shared.link,
            number,
            id,
        };
        let payload = payload.into();
        self.send(
            subtopic,
            payload,
            QoS::AtLeastOnce,
            retain,
            Carries::Awaited(id),
        )
        .await?;
        rx.await.map_err(|_| Error::NotConnected)
    }

    async fn send(
        &self,
        subtopic: &str,
        payload: Vec<u8>,
        qos: QoS,
        retain: bool,
        carries: Carries,
    ) -> Result<()> {
        let _order = self.shared.send_lock.lock().await;
        let (client, mut tag) = {
            let mut link = self.shared.link.lock().expect("link lock");
            let client = link.client.clone().ok_or(Error::NotConnected)?;
            link.tags.push_back(carries);
            let tag = Tag {
                link: &self.shared.link,
                number: link.number,
                sent: false,
            };
            (client, tag)
        };
        client
            .publish(
                format!("{}{subtopic}", self.shared.prefix),
                qos,
                retain,
                payload,
            )
            .await
            .map_err(|e| Error::Mqtt(e.to_string()))?;
        tag.sent = true;
        Ok(())
    }

    /// A message that must arrive: kept in the outbox until acknowledged, or without one sent
    /// at QoS 1 now.
    async fn deliver(&self, route: Route, body: &Value, stamp: bool) -> Result<()> {
        let body = serde_json::to_vec(body)?;
        if self.shared.outbox.is_none() {
            return self
                .publish(&route.subtopic, body, QoS::AtLeastOnce, route.retain)
                .await;
        }
        self.with_outbox(|q| q.push_message(route, body, stamp))
            .unwrap_or(Ok(()))?;
        self.shared.wake.notify_waiters();
        Ok(())
    }

    /// Readings, as a JSON object (fields of the device's type). It's stamped with `ts` (unix
    /// milliseconds) unless it has one, and goes into the [`Outbox`](crate::Outbox): out at
    /// once when online, and kept until floord has stored it. So this doesn't fail offline,
    /// only when the reading isn't an object or is over 64 KiB. Without an outbox
    /// ([`Config::no_outbox`]) it goes out at QoS 0, and fails offline.
    pub async fn telemetry(&self, readings: &impl Serialize) -> Result<()> {
        let mut value = serde_json::to_value(readings)?;
        let own_ts = own_time(&value)?;
        if self.shared.outbox.is_none() {
            stamp_now(&mut value);
            return self
                .publish(
                    "telemetry",
                    serde_json::to_vec(&value)?,
                    QoS::AtMostOnce,
                    false,
                )
                .await;
        }
        let body = serde_json::to_vec(&value)?;
        self.with_outbox(|q| q.push_reading(body, own_ts))
            .unwrap_or(Ok(()))?;
        self.shared.wake.notify_waiters();
        Ok(())
    }

    /// Several readings at once (a JSON object each): readings the device sampled itself (a
    /// sensor's buffer, a LoRa node's backlog). Give each its own `ts`; those without one are
    /// stamped now, a millisecond apart. They go through the outbox like
    /// [`Publisher::telemetry`]. Without an outbox at most 500, as one `telemetry/batch`
    /// message at QoS 1.
    pub async fn telemetry_batch<T: Serialize>(&self, readings: &[T]) -> Result<()> {
        let mut values = Vec::with_capacity(readings.len());
        for r in readings {
            let v = serde_json::to_value(r)?;
            values.push((own_time(&v)?, v));
        }
        if self.shared.outbox.is_none() {
            if values.len() > crate::outbox::MAX_BATCH {
                return Err(Error::Reading(format!(
                    "at most {} in a batch",
                    crate::outbox::MAX_BATCH
                )));
            }
            let all: Vec<Value> = values
                .into_iter()
                .map(|(_, mut v)| {
                    stamp_now(&mut v);
                    v
                })
                .collect();
            return self
                .publish(
                    "telemetry/batch",
                    serde_json::to_vec(&all)?,
                    QoS::AtLeastOnce,
                    false,
                )
                .await;
        }
        for (own_ts, v) in values {
            let body = serde_json::to_vec(&v)?;
            self.with_outbox(|q| q.push_reading(body, own_ts))
                .unwrap_or(Ok(()))?;
        }
        self.shared.wake.notify_waiters();
        Ok(())
    }

    /// An event for the product (`events`: a door forced, a fault). Kept in the outbox until
    /// Floor has it, ahead of any readings; a JSON object without a `ts` gets the time it
    /// happened (unix milliseconds), since it may arrive hours later. It can arrive twice when
    /// a connection breaks at the wrong moment: give it an `id` if that matters.
    pub async fn event(&self, event: &impl Serialize) -> Result<()> {
        let value = serde_json::to_value(event)?;
        let stamp = value.as_object().is_some_and(|m| !m.contains_key("ts"));
        let mut value = value;
        if stamp && self.shared.outbox.is_none() {
            stamp_now(&mut value);
        }
        self.deliver(kept("events"), &value, stamp).await
    }

    /// Health for the console: `rssi_dbm`, `uptime_s`, `free_heap_kb`, `temp_c`… QoS 0, for
    /// right now only: it fails with [`Error::NotConnected`] offline.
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
        self.deliver(kept("cmd/ack"), &body, false).await
    }

    /// Answer a command as failed.
    pub async fn fail(&self, command_id: &str, error: impl Into<String>) -> Result<()> {
        let body = json!({ "id": command_id, "ok": false, "error": error.into() });
        self.deliver(kept("cmd/ack"), &body, false).await
    }

    /// Report the settings the device runs (retained on `state`). Offline, the last report is
    /// the one that goes out.
    pub async fn report_state(&self, version: i64, config: &Map<String, Value>) -> Result<()> {
        let body = json!({ "version": version, "config": config });
        let route = Route {
            subtopic: "state".into(),
            retain: true,
            latest_only: true,
        };
        self.deliver(route, &body, false).await
    }

    /// Report an update's progress (on `ota/status`).
    pub async fn ota_status(&self, release: &str, state: OtaState) -> Result<()> {
        let route = Route {
            latest_only: matches!(state, OtaState::Downloading(_)),
            ..kept("ota/status")
        };
        self.deliver(route, &ota_status_body(release, &state), false)
            .await
    }
}

fn kept(subtopic: &str) -> Route {
    Route {
        subtopic: subtopic.into(),
        retain: false,
        latest_only: false,
    }
}

/// A reading's own `ts` in milliseconds, as Floor reads it: seconds, milliseconds or RFC 3339.
/// `None` when it has none. One Floor can't read counts as now.
fn own_time(reading: &Value) -> Result<Option<i64>> {
    let Value::Object(map) = reading else {
        return Err(Error::Reading("must be a JSON object".into()));
    };
    Ok(map.get("ts").map(|ts| match ts {
        Value::String(s) => parse_rfc3339_ms(s).unwrap_or_else(unix_now_ms),
        ts => match ts.as_f64() {
            Some(t) if t > 1e11 => t as i64,
            Some(t) => (t * 1000.0) as i64,
            None => unix_now_ms(),
        },
    }))
}

fn stamp_now(v: &mut Value) {
    if let Value::Object(map) = v {
        map.entry("ts").or_insert_with(|| json!(unix_now_ms()));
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

    /// Give what's in the outbox up to 5 seconds to reach Floor (when connected), then
    /// disconnect cleanly and stop. What's left is in the spool file, if there is one.
    pub async fn close(self) {
        let Self { rx, handle } = self;
        // Nobody reads events any more: don't let a full queue of them hold it up.
        drop(rx);
        handle.close().await;
    }
}

#[derive(Debug)]
pub(crate) struct Handle {
    pub(crate) publisher: Publisher,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Handle {
    /// Tell it to stop, without waiting.
    pub(crate) fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub(crate) async fn close(self) {
        self.stop();
        let _ = self.task.await;
    }
}

pub(crate) async fn spawn_single(device: Device, token: Option<Token>) -> Result<Connection> {
    let (tx, rx) = mpsc::channel(256);
    let handle = spawn(device, token, Sink::Single(tx)).await?;
    Ok(Connection { rx, handle })
}

pub(crate) async fn spawn(device: Device, token: Option<Token>, sink: Sink) -> Result<Handle> {
    let outbox = match device.config().outbox.clone() {
        Some(o) => Some(open_outbox(o).await?),
        None => None,
    };
    let publisher = Publisher::new(device.config().prefix(), device.http().clone(), outbox);
    let (stop, stop_rx) = watch::channel(false);
    let p = publisher.clone();
    let task = tokio::spawn(async move {
        let (over, over_rx) = watch::channel(false);
        let mut helpers = Vec::new();
        if p.shared.outbox.is_some() {
            helpers.push(tokio::spawn(send_readings(p.clone(), over_rx.clone())));
            helpers.push(tokio::spawn(send_messages(p.clone(), over_rx.clone())));
            helpers.push(tokio::spawn(keep_saved(p.clone(), over_rx)));
        }
        run(device, token, sink, p.clone(), stop_rx).await;
        over.send_replace(true);
        for h in helpers {
            let _ = h.await;
        }
        save(&p, true).await;
        p.with_outbox(Queue::close);
    });
    Ok(Handle {
        publisher,
        stop,
        task,
    })
}

/// The outbox with what its spool file holds. A connection of this device that's just closing
/// still has the file for a moment.
async fn open_outbox(cfg: crate::Outbox) -> Result<Queue> {
    if cfg.spool.is_none() {
        return Ok(Queue::new(cfg));
    }
    let give_up = Instant::now() + DRAIN * 2;
    loop {
        let c = cfg.clone();
        let opened = tokio::task::spawn_blocking(move || Queue::open(c))
            .await
            .map_err(std::io::Error::other)??;
        match opened {
            Some(q) => return Ok(q),
            None if Instant::now() < give_up => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            None => {
                return Err(Error::Config(format!(
                    "the spool file {} is in use by another device or process; give each its own",
                    cfg.spool.unwrap_or_default().display()
                )));
            }
        }
    }
}

/// Bring the spool file up to date, without holding up readings while the disk works.
async fn save(p: &Publisher, all: bool) {
    let Some(write) = p.with_outbox(|q| q.take_unsaved(all)).flatten() else {
        return;
    };
    let done = tokio::task::spawn_blocking(move || write.write())
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
    if let Err(e) = done {
        tracing::warn!(error = %e, "writing the outbox's spool file failed; trying again in a minute");
        p.with_outbox(Queue::save_failed);
    }
}

/// Every so often: save, and notice a connection that takes messages without acknowledging them.
async fn keep_saved(p: Publisher, mut over: watch::Receiver<bool>) {
    let every = p
        .with_outbox(|q| q.save_every() / 2)
        .unwrap_or(Duration::from_secs(5));
    while !wait(&mut over, every).await {
        save(&p, false).await;
        if p.with_outbox(|q| q.message_waited())
            .flatten()
            .is_some_and(|w| w > ACK_TIMEOUT)
        {
            p.shared.broken.notify_one();
        }
    }
}

impl Publisher {
    async fn send_leased(&self, l: Leased, carries: Carries) -> Result<()> {
        self.send(&l.subtopic, l.payload, QoS::AtLeastOnce, l.retain, carries)
            .await
    }
}

/// Send the outbox's messages as they come, a few in flight.
async fn send_messages(p: Publisher, mut over: watch::Receiver<bool>) {
    loop {
        let wake = p.shared.wake.notified();
        tokio::pin!(wake);
        wake.as_mut().enable();
        if p.is_connected()
            && let Some(m) = p.with_outbox(Queue::lease_message).flatten()
        {
            let id = m.id;
            if p.send_leased(m, Carries::Message(id)).await.is_ok() {
                continue;
            }
            // The connection went just now; the next one wakes us.
            p.with_outbox(|q| q.release_message(id));
        }
        tokio::select! {
            _ = over.changed() => return,
            () = wake => {}
        }
    }
}

/// Send the outbox's readings: one batch in flight at a time, each gone once Floor stored it.
async fn send_readings(p: Publisher, mut over: watch::Receiver<bool>) {
    let mut online = p.shared.online.subscribe();
    let mut size = FIRST_BATCH_BYTES;
    loop {
        while !*online.borrow_and_update() {
            tokio::select! {
                _ = over.changed() => return,
                r = online.changed() => if r.is_err() { return },
            }
        }
        // A fleet coming back together doesn't send its backlogs together.
        if p.with_outbox(|q| q.readings()).unwrap_or(0) >= BACKLOG
            && wait(&mut over, jitter_upto(FLUSH_SPREAD)).await
        {
            return;
        }
        while *online.borrow() {
            let wake = p.shared.wake.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let Some(batch) = p.with_outbox(|q| q.lease_readings(size)).flatten() else {
                tokio::select! {
                    _ = over.changed() => return,
                    () = wake => {}
                }
                continue;
            };
            let (id, readings, cut) = (batch.id, batch.n, batch.cut);
            let sent_at = Instant::now();
            if p.send_leased(batch, Carries::Readings(id)).await.is_err() {
                // The connection went just now; losing it wakes us.
                p.with_outbox(|q| q.release_batch(id));
                tokio::select! {
                    _ = over.changed() => return,
                    () = wake => break,
                }
            }
            let Some(stored) = stored(&p, id, &mut over).await else {
                return;
            };
            let took = sent_at.elapsed();
            size = next_size(size, stored, cut, took);
            tracing::debug!(
                readings,
                stored,
                ?took,
                next_batch_bytes = size,
                "outbox batch"
            );
        }
    }
}

/// Wait until the batch is stored (true) or lost with its connection (false). `None` when it's
/// time to stop.
async fn stored(p: &Publisher, id: u64, over: &mut watch::Receiver<bool>) -> Option<bool> {
    let give_up = tokio::time::sleep(ACK_TIMEOUT);
    tokio::pin!(give_up);
    loop {
        let wake = p.shared.wake.notified();
        tokio::pin!(wake);
        wake.as_mut().enable();
        match p.with_outbox(|q| q.batch(id))? {
            Batch::Stored => return Some(true),
            Batch::Lost => return Some(false),
            Batch::InFlight => {}
        }
        tokio::select! {
            _ = over.changed() => return None,
            () = wake => {}
            () = &mut give_up => {
                p.shared.broken.notify_one();
                give_up.as_mut().reset(Instant::now() + ACK_TIMEOUT);
            }
        }
    }
}

/// How many bytes the next batch may have. A link that loses or crawls gets smaller ones, so
/// that some get through; one that keeps up gets bigger ones.
fn next_size(size: usize, stored: bool, cut: bool, took: Duration) -> usize {
    if !stored || took > SLOW_ACK {
        (size / 2).max(LEAST_BATCH_BYTES)
    } else if cut && took < QUICK_ACK {
        (size * 2).min(MAX_BATCH_BYTES)
    } else {
        size
    }
}

/// Sleep, unless told to stop first. True when it should stop.
async fn wait(stop: &mut watch::Receiver<bool>, how_long: Duration) -> bool {
    tokio::select! {
        () = tokio::time::sleep(how_long) => *stop.borrow(),
        changed = stop.changed() => changed.is_err() || *stop.borrow(),
    }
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
pub(crate) fn jittered(d: Duration) -> Duration {
    d / 2 + jitter_upto(d / 2)
}

async fn disconnect(publisher: &Publisher, client: AsyncClient, el: &mut EventLoop) {
    let connected = publisher.is_connected();
    publisher.set_client(None);
    if connected && client.try_disconnect().is_ok() {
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

/// Wait for the word to stop (or for whoever could give it to be gone).
async fn told(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|s| *s).await;
}

/// Hand an event over. False when nobody listens any more, or it's time to stop (a full queue
/// that nobody reads doesn't hold that up).
async fn tell(sink: &Sink, event: Event, stop: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        ok = sink.send(event) => ok,
        () = told(stop) => false,
    }
}

/// How long to wait before connecting again.
struct Backoff {
    next: Duration,
    spread: Duration,
}

impl Backoff {
    const FIRST: Duration = Duration::from_secs(1);

    /// After failing to connect, or to get a token.
    fn failed(&mut self) -> Duration {
        let d = jittered(self.next);
        self.next = (self.next * 2).min(MAX_BACKOFF);
        d
    }

    /// After a connection that was up for `lasted`. Everyone else's likely dropped too (floord
    /// restarted), so come back at a random moment within the spread. One that didn't last
    /// backs off as well: something is wrong with it.
    fn dropped(&mut self, lasted: Duration) -> Duration {
        let mut d = jitter_upto(self.spread);
        if lasted >= LASTED {
            self.next = Self::FIRST;
        } else {
            d += self.failed();
        }
        d
    }
}

/// A token, and when to get the next one.
struct Held {
    token: Token,
    renew_at: Instant,
}

impl Held {
    /// Renewed 5 to 15 minutes before it ends, so devices that connected together (after a
    /// floord restart, say) don't all reconnect together every hour. Chosen once for each token:
    /// chosen again at every connect, a device renewed one it had just used, again and again.
    fn new(token: Token) -> Self {
        let left = token.expires_at() - unix_now();
        let spread = random_below(RENEW_SPREAD) as i64;
        let renew_in = (left - RENEW_BEFORE - spread).max(left / 2).max(1);
        Self {
            token,
            renew_at: Instant::now() + Duration::from_secs(renew_in as u64),
        }
    }

    fn due(&self) -> bool {
        Instant::now() >= self.renew_at
    }

    /// Floor still takes it.
    fn good(&self) -> bool {
        self.token.expires_at() - unix_now() > 5
    }

    fn later(&mut self) {
        self.renew_at = Instant::now() + RENEW_AGAIN + jitter_upto(RENEW_AGAIN);
    }
}

/// The ways to Floor's broker: the usual one, and for a network that only lets HTTPS out, MQTT
/// over a WebSocket on port 443. The one that worked last stays.
struct Ways {
    all: Vec<Endpoint>,
    now: usize,
    failed: u32,
}

impl Ways {
    fn new(cfg: &Config) -> Result<Self> {
        let mut all = vec![cfg.mqtt_endpoint()?];
        all.extend(cfg.other_endpoint());
        Ok(Self {
            all,
            now: 0,
            failed: 0,
        })
    }

    fn worked(&mut self) {
        self.failed = 0;
    }

    fn failed(&mut self) {
        self.failed += 1;
        if self.failed >= TRIES && self.all.len() > 1 {
            self.failed = 0;
            self.now = (self.now + 1) % self.all.len();
            tracing::info!(to = ?self.all[self.now], "can't connect; trying another way to Floor");
        }
    }
}

/// A big message on a slow link keeps the answer to a ping waiting behind it, and the connection
/// is taken for dead, every time. After two of those in a row the device waits longer.
#[derive(Default)]
struct Patience {
    level: u32,
    in_a_row: u32,
}

impl Patience {
    fn times(&self) -> u32 {
        (1 << self.level).min(MOST_PATIENCE)
    }

    /// A connection that was up for `lasted` ended, `silent` if Floor took too long to answer.
    fn ended(&mut self, silent: bool, lasted: Duration) {
        if !silent || lasted > ACK_TIMEOUT {
            // Something else, or a link that was fine until it went.
            self.in_a_row = 0;
            if lasted > ACK_TIMEOUT {
                self.level = 0;
            }
            return;
        }
        self.in_a_row += 1;
        if self.in_a_row >= 2 && self.times() < MOST_PATIENCE {
            self.level += 1;
        }
    }
}

type Renewing = std::pin::Pin<Box<dyn Future<Output = Result<Token>> + Send>>;

/// The renewal under way, if there is one.
async fn renewed(renewing: &mut Option<Renewing>) -> Result<Token> {
    match renewing {
        Some(r) => r.await,
        None => std::future::pending().await,
    }
}

async fn run(
    device: Device,
    token: Option<Token>,
    sink: Sink,
    publisher: Publisher,
    mut stop: watch::Receiver<bool>,
) {
    let cfg = device.config().clone();
    let prefix = cfg.prefix();
    let mut backoff = Backoff {
        next: Backoff::FIRST,
        spread: cfg.reconnect_spread,
    };
    let mut held = token.map(Held::new);
    let mut patience = Patience::default();
    let mut ways = match Ways::new(&cfg) {
        Ok(w) => w,
        Err(e) => {
            let reason = e.to_string();
            tell(&sink, Event::Disconnected { reason }, &mut stop).await;
            return;
        }
    };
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
        if held.as_ref().is_none_or(|h| h.due() || !h.good()) {
            let asked = tokio::select! {
                t = device.token() => t,
                () = told(&mut stop) => break,
            };
            match asked {
                Ok(t) => {
                    held = Some(Held::new(t));
                    said_waiting = false;
                }
                Err(Error::Pending) => {
                    if !said_waiting {
                        if !tell(&sink, Event::Waiting, &mut stop).await {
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
                    tell(&sink, Event::Revoked, &mut stop).await;
                    break;
                }
                // The one it has will do for now.
                Err(e) if held.as_ref().is_some_and(Held::good) => {
                    tracing::warn!(error = %e, "couldn't renew the device token; trying again soon");
                    if let Some(h) = &mut held {
                        h.later();
                    }
                }
                Err(e) => {
                    let reason = format!("getting a token: {e}");
                    if !tell(&sink, Event::Disconnected { reason }, &mut stop).await
                        || wait(&mut stop, backoff.failed()).await
                    {
                        break;
                    }
                    continue;
                }
            }
        }
        let Some(h) = held.as_ref() else { continue };
        let (t, renew_at) = (&h.token, h.renew_at);
        *publisher.shared.token.lock().expect("token lock") = Some(t.access_token.clone());
        let opts = match mqtt_options(&cfg, t, &ways.all[ways.now], patience.times()) {
            Ok(o) => o,
            Err(e) => {
                let reason = e.to_string();
                tell(&sink, Event::Disconnected { reason }, &mut stop).await;
                break;
            }
        };
        let (client, mut el) = AsyncClient::new(opts, 64);
        let mut network = NetworkOptions::new();
        network.set_connection_timeout(NETWORK_TIMEOUT.as_secs() * u64::from(patience.times()));
        el.set_network_options(network);
        let mut up_since: Option<Instant> = None;
        let renew = tokio::time::sleep_until(renew_at);
        tokio::pin!(renew);
        let mut renewing: Option<Renewing> = None;
        // Floor took too long to answer, as on a link that's too slow for what's sent.
        let mut silent = false;
        // Set once it's time to stop: until then what's in the outbox may still go out.
        let mut closing: Option<Instant> = None;

        loop {
            if closing.is_some_and(|until| {
                Instant::now() >= until || publisher.outbox().is_none_or(|s| s.queued == 0)
            }) {
                disconnect(&publisher, client, &mut el).await;
                break 'outer;
            }
            let ev = tokio::select! {
                () = told(&mut stop), if closing.is_none() => {
                    closing = Some(Instant::now() + if up_since.is_some() { DRAIN } else { Duration::ZERO });
                    continue;
                }
                () = tokio::time::sleep_until(closing.unwrap_or_else(Instant::now)), if closing.is_some() => continue,
                () = &mut renew, if closing.is_none() && renewing.is_none() => {
                    // The new token first: until it's here, this connection goes on.
                    tracing::debug!(device = %cfg.hardware_id, "renewing the device token");
                    let device = device.clone();
                    renewing = Some(Box::pin(async move { device.token().await }));
                    continue;
                }
                new = renewed(&mut renewing), if closing.is_none() => {
                    renewing = None;
                    match new {
                        Ok(t) => held = Some(Held::new(t)),
                        // Asked again without a connection, which these mean.
                        Err(Error::Pending | Error::Revoked) => held = None,
                        Err(e) => {
                            tracing::warn!(error = %e, "couldn't renew the device token; trying again soon");
                            if let Some(h) = &mut held {
                                h.later();
                                renew.as_mut().reset(h.renew_at);
                            }
                            continue;
                        }
                    }
                    // A new connection with it; Connected comes again.
                    disconnect(&publisher, client, &mut el).await;
                    continue 'outer;
                }
                () = publisher.shared.broken.notified(), if up_since.is_some() => {
                    Err("Floor stopped acknowledging".to_owned())
                }
                ev = el.poll() => ev.map_err(|e| {
                    silent = matches!(
                        e,
                        ConnectionError::MqttState(StateError::AwaitPingResp)
                            | ConnectionError::FlushTimeout
                    );
                    if up_since.is_none() && !matches!(e, ConnectionError::ConnectionRefused(_)) {
                        ways.failed();
                    }
                    if matches!(
                        e,
                        ConnectionError::ConnectionRefused(
                            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized
                        )
                    ) {
                        // A revoked device, or a token that stopped working: asking for a new
                        // one tells which.
                        held = None;
                    }
                    e.to_string()
                }),
            };
            let event = match ev {
                Ok(MqttEvent::Incoming(Packet::ConnAck(_))) => {
                    up_since = Some(Instant::now());
                    ways.worked();
                    #[cfg(feature = "connect")]
                    let rings = agent.iter().flat_map(crate::connect::Agent::topics);
                    #[cfg(not(feature = "connect"))]
                    let rings = std::iter::empty::<&str>();
                    let subs = ["cmd", "config", "ota"]
                        .into_iter()
                        .chain(rings)
                        .map(str::to_owned)
                        .chain(cfg.subscribe.iter().cloned());
                    for sub in subs {
                        // The queue is empty and takes 64: no waiting here, where the event
                        // loop that empties it would be waiting too.
                        if let Err(e) =
                            client.try_subscribe(format!("{prefix}{sub}"), QoS::AtLeastOnce)
                        {
                            tracing::warn!(error = %e, "subscribe failed");
                        }
                    }
                    publisher.set_client(Some(client.clone()));
                    Some(Event::Connected)
                }
                Ok(MqttEvent::Incoming(Packet::SubAck(ack))) => {
                    if ack
                        .return_codes
                        .iter()
                        .any(|c| matches!(c, SubscribeReasonCode::Failure))
                    {
                        tracing::warn!(device = %cfg.hardware_id, "the broker refused a subscription");
                    }
                    None
                }
                Ok(MqttEvent::Outgoing(Outgoing::Publish(pkid))) => {
                    publisher.sent(pkid);
                    None
                }
                Ok(MqttEvent::Incoming(Packet::PubAck(ack))) => {
                    publisher.acked(ack.pkid);
                    None
                }
                Ok(MqttEvent::Incoming(Packet::Publish(p))) => {
                    #[cfg(feature = "connect")]
                    let rung = agent
                        .as_ref()
                        .filter(|a| a.topics().any(|t| p.topic.strip_prefix(&prefix) == Some(t)));
                    #[cfg(feature = "connect")]
                    if let Some(agent) = rung {
                        if closing.is_none() {
                            tokio::select! {
                                () = agent.ring(&p.payload, &sink) => {}
                                () = told(&mut stop) => {}
                            }
                        }
                        continue;
                    }
                    route(&prefix, &publisher, &p, &mut seen)
                }
                Ok(_) => None,
                Err(reason) => {
                    publisher.set_client(None);
                    if closing.is_some() {
                        break 'outer;
                    }
                    let pause = match up_since {
                        Some(t) => {
                            patience.ended(silent, t.elapsed());
                            backoff.dropped(t.elapsed())
                        }
                        None => backoff.failed(),
                    };
                    if !tell(&sink, Event::Disconnected { reason }, &mut stop).await
                        || wait(&mut stop, pause).await
                    {
                        break 'outer;
                    }
                    continue 'outer;
                }
            };
            if let Some(event) = event
                && closing.is_none()
                && !tell(&sink, event, &mut stop).await
                && !*stop.borrow()
            {
                // Nobody listens any more.
                disconnect(&publisher, client, &mut el).await;
                break 'outer;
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

/// A message in Floor's format, or a warning that says what's wrong with it. The reason names the
/// value that's wrong and its place; the rest of the message stays out of the log, since it may
/// hold secrets.
fn readable<T>(p: &Publish, parsed: serde_json::Result<T>) -> Option<T> {
    parsed
        .inspect_err(|e| {
            tracing::warn!(
                topic = %p.topic,
                bytes = p.payload.len(),
                error = %e,
                "dropped a message that isn't in Floor's format; see https://usefloor.dev/docs/services/move-a-device"
            );
        })
        .ok()
}

fn route(prefix: &str, publisher: &Publisher, p: &Publish, seen: &mut Seen) -> Option<Event> {
    let sub = p.topic.strip_prefix(prefix)?;
    match sub {
        "cmd" => {
            let cmd = readable(p, Command::parse(&p.payload, publisher.clone()))?;
            // Past expires_at, Floor has marked it timed out already.
            if cmd.expires_at != 0 && floor_now() > cmd.expires_at {
                tracing::warn!(
                    topic = %p.topic,
                    id = %cmd.id,
                    name = %cmd.name,
                    late_by_secs = floor_now() - cmd.expires_at,
                    "a command came after its time and was dropped; if it was sent just now, this device's clock is wrong"
                );
                return None;
            }
            Some(Event::Command(cmd))
        }
        "config" => {
            let desired = readable(p, Desired::parse(&p.payload, publisher.clone()))?;
            if seen.config_version == Some(desired.version) {
                return None;
            }
            seen.config_version = Some(desired.version);
            Some(Event::Config(desired))
        }
        "ota" if p.payload.is_empty() => seen.offer.take().map(|_| Event::Ota(None)),
        "ota" => {
            let offer = readable(p, OtaOffer::parse(&p.payload, publisher.clone()))?;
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

/// TLS with the public web's roots and the config's own, and a crypto provider of our own choosing: a program that
/// links two would otherwise panic at the first connection.
pub(crate) fn tls_client(own_roots: &[String]) -> Result<Arc<rustls::ClientConfig>> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for pem in own_roots {
        let bad = |e: String| Error::Config(format!("root certificate: {e}"));
        let mut any = false;
        for cert in CertificateDer::pem_slice_iter(pem.as_bytes()) {
            let cert = cert.map_err(|e| bad(e.to_string()))?;
            roots.add(cert).map_err(|e| bad(e.to_string()))?;
            any = true;
        }
        if !any {
            return Err(bad("no certificate in the PEM".into()));
        }
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| Error::Mqtt(format!("TLS: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}

fn mqtt_options(cfg: &Config, t: &Token, to: &Endpoint, patience: u32) -> Result<MqttOptions> {
    let (host, port) = match to {
        Endpoint::Tcp { host, port } | Endpoint::Tls { host, port } => (host.clone(), *port),
        // rumqttc takes the whole URL as the host for WebSocket.
        Endpoint::Ws { url, port } | Endpoint::Wss { url, port } => (url.clone(), *port),
    };
    // The username is also the client id: connecting again takes the old session over.
    let mut o = MqttOptions::new(t.mqtt_username.clone(), host, port);
    o.set_credentials(t.mqtt_username.clone(), t.access_token.clone());
    o.set_keep_alive(cfg.keep_alive * patience);
    o.set_clean_session(true);
    o.set_max_packet_size(MAX_PACKET, MAX_PACKET);
    match to {
        Endpoint::Tcp { .. } => {}
        Endpoint::Tls { .. } => {
            o.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
                tls_client(&cfg.root_certificates)?,
            )));
        }
        Endpoint::Ws { .. } => {
            o.set_transport(Transport::Ws);
        }
        Endpoint::Wss { .. } => {
            o.set_transport(Transport::wss_with_config(TlsConfiguration::Rustls(
                tls_client(&cfg.root_certificates)?,
            )));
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

    #[test]
    fn a_network_that_blocks_mqtt_gets_the_other_way() {
        let cfg = Config::new("https://sl.floor.example", "sl", "GW-1");
        let mut ways = Ways::new(&cfg).unwrap();
        let ws = |w: &Ways| matches!(&w.all[w.now], Endpoint::Wss { url, port: 443 } if url == "wss://sl.floor.example:443/mqtt");
        ways.failed();
        assert!(!ws(&ways));
        ways.failed();
        assert!(ws(&ways), "{:?}", ways.all);
        // It works, so it stays, over a failure too.
        ways.worked();
        ways.failed();
        assert!(ws(&ways));
        ways.failed();
        assert!(!ws(&ways), "and back, when neither does");
        // Where somebody said how to connect, that's how.
        let own = Ways::new(&cfg.mqtt("mqtts://mqtt.example:8883")).unwrap();
        assert_eq!(own.all.len(), 1);
    }

    #[test]
    fn patience_is_for_links_that_never_manage() {
        let (short, long) = (Duration::from_secs(60), Duration::from_secs(3600));
        let mut p = Patience::default();
        p.ended(true, short);
        assert_eq!(p.times(), 1, "once can be anything");
        p.ended(true, short);
        p.ended(true, short);
        p.ended(true, short);
        assert_eq!(p.times(), MOST_PATIENCE);
        p.ended(true, long);
        assert_eq!(p.times(), 1);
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
        let batch = p
            .with_outbox(|q| q.lease_readings(MAX_BATCH_BYTES))
            .flatten()
            .unwrap();
        assert_eq!(batch.n, 2);
        let v: Value = serde_json::from_slice(&batch.payload).unwrap();
        // Its own ts kept (seconds); the other stamped in milliseconds when taken.
        assert_eq!(v[0]["ts"], a_minute_ago);
        assert!(v[1]["ts"].as_i64().unwrap() > 1_700_000_000_000);
        assert!(p.telemetry(&json!([1, 2])).await.is_err());
        p.with_outbox(|q| q.ack_batch(batch.id)).unwrap();
        // What the product must hear about is kept too, with the time it happened.
        p.event(&json!({ "door": "forced" })).await.unwrap();
        let e = p.with_outbox(Queue::lease_message).flatten().unwrap();
        assert_eq!(e.subtopic, "events");
        let v: Value = serde_json::from_slice(&e.payload).unwrap();
        assert!(v["ts"].as_i64().unwrap() > 1_700_000_000_000);
    }

    #[test]
    fn batches_follow_the_link() {
        let (quick, slow) = (Duration::from_millis(300), Duration::from_secs(15));
        // Nothing more was waiting: no reason to grow.
        assert_eq!(next_size(16_384, true, false, quick), 16_384);
        assert_eq!(next_size(16_384, true, true, quick), 32_768);
        assert_eq!(
            next_size(MAX_BATCH_BYTES, true, true, quick),
            MAX_BATCH_BYTES
        );
        assert_eq!(next_size(16_384, true, true, slow), 8_192);
        assert_eq!(next_size(16_384, false, true, quick), 8_192);
        assert_eq!(next_size(1_024, false, true, quick), 1_024);
    }

    #[test]
    fn a_connection_that_keeps_dropping_backs_off() {
        let mut b = Backoff {
            next: Backoff::FIRST,
            spread: Duration::ZERO,
        };
        let secs = Duration::from_secs;
        // Up for hours: back within the spread.
        assert_eq!(b.dropped(secs(7200)), Duration::ZERO);
        // Dropped right after connecting, again and again: fewer than 15 connects a minute.
        let mut minute = Duration::ZERO;
        let mut connects = 0;
        while minute < secs(60) {
            minute += b.dropped(Duration::from_millis(100));
            connects += 1;
        }
        assert!(connects <= 10, "{connects}");
        assert!(b.failed() >= secs(16));
        // A good connection starts it over.
        b.dropped(secs(60));
        assert!(b.failed() <= secs(1));
    }

    #[tokio::test]
    async fn a_publish_given_up_on_leaves_no_tag() {
        let p = Publisher::detached();
        let (client, el) = AsyncClient::new(MqttOptions::new("x", "127.0.0.1", 1), 1);
        p.set_client(Some(client));
        p.publish("a", "1", QoS::AtMostOnce, false).await.unwrap();
        // The queue to the network is full; the caller stops waiting.
        let stuck = p.publish("b", "2", QoS::AtMostOnce, false);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), stuck)
                .await
                .is_err()
        );
        assert_eq!(p.shared.link.lock().unwrap().tags.len(), 1);
        drop(el);
        assert!(p.publish("c", "3", QoS::AtMostOnce, false).await.is_err());
        assert_eq!(p.shared.link.lock().unwrap().tags.len(), 1);
    }

    /// Everything logged while `f` runs.
    fn logged(f: impl FnOnce()) -> String {
        #[derive(Clone, Default)]
        struct Out(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Out {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let out = Out::default();
        let writer = out.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = out.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[tokio::test]
    async fn what_it_cant_read_is_said_and_whats_in_it_isnt() {
        let p = Publisher::detached();
        let hear = |sub: &str, body: &str| {
            let message = publish(&format!("test/DEV/{sub}"), body.as_bytes());
            logged(|| assert!(route("test/DEV/", &p, &message, &mut Seen::default()).is_none()))
        };
        let log = hear("cmd", r#"{"id":7,"name":"open_barrier","args":"s3cret"}"#);
        assert!(
            log.contains("WARN") && log.contains("test/DEV/cmd"),
            "{log}"
        );
        assert!(
            log.contains("invalid type: integer `7`, expected a string"),
            "{log}"
        );
        assert!(!log.contains("s3cret"), "{log}");
        assert!(hear("config", r#"{"version":3}"#).contains("missing field `config`"));
        assert!(hear("ota", "v2").contains("WARN"));
        let late = hear("cmd", r#"{"id":"1","name":"reboot","expires_at":2}"#);
        assert!(late.contains("came after its time"), "{late}");
        // Offers are withdrawn with an empty message: nothing to say.
        assert_eq!(hear("ota", ""), "");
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
        let to = cfg.mqtt_endpoint().unwrap();
        let o = mqtt_options(&cfg, &t, &to, 1).unwrap();
        assert_eq!(o.client_id(), "sl:GW-1");
        assert_eq!(o.broker_address(), ("127.0.0.1".to_owned(), 1883));
        let login = o.credentials().unwrap();
        assert_eq!(
            (login.username.as_str(), login.password.as_str()),
            ("sl:GW-1", "tok")
        );
        let cfg = cfg.mqtt("mqtts://floor.test");
        let to = cfg.mqtt_endpoint().unwrap();
        let tls = mqtt_options(&cfg, &t, &to, 1).unwrap();
        assert_eq!(tls.broker_address(), ("floor.test".to_owned(), 8883));
        assert!(matches!(tls.transport(), Transport::Tls(_)));
    }

    #[test]
    fn own_root_certificates() {
        assert!(tls_client(&[]).is_ok());
        for bad in ["", "not a certificate"] {
            let refused = tls_client(&[bad.to_owned()]).unwrap_err();
            assert!(
                refused.to_string().contains("root certificate"),
                "{refused}"
            );
        }
    }
}
