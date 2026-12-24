//! Floor's MQTT broker, inside floord (in place of EMQX).
//!
//! What it does, for the devices and floord:
//! - **MQTT 3.1.1**, over the gateway's TLS (port 8883) or a plain local listener.
//! - **Sign-in** with a Floor token as the password, checked by the [`Authenticator`] floord
//!   gives it (signature, expiry, `mqtt_username` matching the username). A connection ends
//!   when its token expires, as EMQX did.
//! - **Access** from the token's `acl` claim (see [`topic::Rule`]): nothing it doesn't allow,
//!   so a device stays inside `<project>/<hardware_id>/#`.
//! - **QoS 0 and 1** to subscribers (a QoS 2 subscription is granted 1). QoS 2 publishes are
//!   accepted and delivered once.
//! - **Retained messages**, kept in Postgres so they survive a restart (desired config,
//!   release offers).
//! - **Last will**, **persistent sessions** (`clean_session = false`: subscriptions and queued
//!   QoS 1 messages kept for a while), **client takeover** (the same client id again closes the
//!   old connection), **keep-alive**.
//! - **Limits:** connections, packet size, subscriptions and queued messages per client, a
//!   message rate per client.
//!
//! floord sees every message, connect and disconnect through [`Hooks`] (no MQTT login of its
//! own, no `$SYS` topics, no HTTP API) and publishes with [`Broker::publish`].

mod session;
pub mod topic;
mod trie;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use bytes::Bytes;
use sqlx::PgPool;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::sync::{Notify, Semaphore};

pub use topic::{Action, Rule};

/// What a client may do once signed in.
#[derive(Debug, Clone)]
pub struct Grant {
    /// The username it signed in as (a device: `<project>:<hardware_id>`).
    pub username: String,
    pub rules: Vec<Rule>,
    /// When the token runs out: the connection ends then.
    pub expires_at: Option<std::time::SystemTime>,
}

/// Why a sign-in was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    BadCredentials,
    NotAuthorized,
    /// The sign-in couldn't be checked now (the database is down or busy): the client is told
    /// the service is unavailable, so it keeps its token and comes back later, and nothing
    /// counts against its address.
    Unavailable,
}

pub type AuthFuture = Pin<Box<dyn Future<Output = Result<Grant, Refused>> + Send>>;

/// Checks a CONNECT's credentials.
pub trait Authenticator: Send + Sync + 'static {
    fn authenticate(
        &self,
        client_id: &str,
        username: Option<&str>,
        password: Option<&[u8]>,
        at: &At,
    ) -> AuthFuture;
}

/// The address a client connected to, as far as it's known: the gateway passes on the name the
/// client asked for. Nothing for plain MQTT.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct At {
    pub host: Option<String>,
    /// The address is this project's own: only its devices may sign in there.
    pub project: Option<String>,
}

/// The type of the PROXY v2 field (among those left to applications) that names the project
/// whose address was used. The hostname is in the standard one, [`PROXY_AUTHORITY`].
pub const PROXY_PROJECT: u8 = 0xe0;
pub const PROXY_AUTHORITY: u8 = 0x02;

/// A message as published.
#[derive(Debug, Clone)]
pub struct Message {
    pub topic: String,
    pub payload: Bytes,
    pub qos: u8,
    pub retain: bool,
    /// Who published it: a username, or `None` for floord itself.
    pub from: Option<String>,
    /// floord has already stored it: one reading out of a batch ([`Broker::publish_taken`]).
    pub taken: bool,
}

/// floord taking a client's message for itself: storing it before it's acknowledged.
pub struct Taking {
    /// How many messages it counts as, for metering and pacing (a batch's readings).
    pub units: u32,
    /// Resolves to true once the message is safe with floord; only then is a QoS 1 or 2
    /// publish acknowledged. False closes the connection without acknowledging, so the client
    /// sends the message again. Dropped if the client goes away first.
    pub done: Pin<Box<dyn Future<Output = bool> + Send>>,
}

impl std::fmt::Debug for Taking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Taking")
            .field("units", &self.units)
            .finish_non_exhaustive()
    }
}

type TakeHook = Arc<dyn Fn(&Message) -> Option<Taking> + Send + Sync>;
type MessageHook = Arc<dyn Fn(&Message) + Send + Sync>;
type ClientHook = Arc<dyn Fn(&str, &str, Option<SocketAddr>) + Send + Sync>;
type TooFastHook = Arc<dyn Fn(&str, TooFast) + Send + Sync>;

/// How often a client went past [`Config::publish_rate`] since it was last told.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TooFast {
    /// QoS 1 and 2 messages the client was made to wait for. None is lost.
    pub slowed: u32,
    /// QoS 0 messages dropped.
    pub dropped: u32,
}

/// What floord hears from the broker.
#[derive(Default, Clone)]
pub struct Hooks {
    /// Every message a client publishes (after its access was checked).
    pub message: Option<MessageHook>,
    /// Asked for every message a client publishes, before `message`: `Some` when floord must
    /// have it before it's acknowledged. While it's being taken the client's other messages
    /// and pings go on, up to [`Config::max_taking`].
    pub take: Option<TakeHook>,
    /// A client signed in: (client id, username, address).
    pub connected: Option<ClientHook>,
    /// A client's connection ended: (client id, username, address).
    pub disconnected: Option<ClientHook>,
    /// A client publishes faster than it may: (username, how often). Told at most every
    /// 5 seconds for a connection, and when it ends.
    pub too_fast: Option<TooFastHook>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub max_connections: usize,
    pub max_packet_bytes: usize,
    /// QoS 1 messages sent to a client and not yet acknowledged.
    pub max_inflight: usize,
    /// Messages waiting for a client (online, or offline with a persistent session).
    pub max_queued: usize,
    /// The same, in bytes: a client's waiting messages together.
    pub max_queued_bytes: usize,
    /// Connections and sessions one username may hold at once (a device: one, maybe two).
    pub max_per_username: usize,
    /// Believe a PROXY v2 header from this machine (the gateway sends one when its
    /// `mqtt_proxy_protocol` is on). Off: no client may claim another address.
    pub proxy_protocol: bool,
    pub max_subscriptions: usize,
    /// Messages a client may publish per second (and in a burst), at least 1. Past it nothing
    /// more is read from the client until its QoS 1 message is paid for, so it slows down and
    /// loses nothing. QoS 0 messages, which nobody acknowledges, are dropped.
    pub publish_rate: u32,
    pub publish_burst: u32,
    /// Units a client may have taken per second ([`Taking::units`]), and in a burst: past it
    /// its acknowledgments wait, so a backlog comes in at this pace instead of being dropped.
    pub take_rate: u32,
    pub take_burst: u32,
    /// Messages of one client being taken at once, and their bytes together. Past either,
    /// nothing more is read from it until some are done.
    pub max_taking: usize,
    pub max_taking_bytes: usize,
    pub max_retained: usize,
    /// All retained messages' bytes (topics and payloads) together.
    pub max_retained_bytes: usize,
    /// One project's part of both (a topic's first level is its project), so a project that keeps
    /// a lot leaves room for the others.
    pub max_retained_per_project: usize,
    pub max_retained_bytes_per_project: usize,
    /// Retained messages one username may keep (floord's own are never refused).
    pub max_retained_per_client: usize,
    /// How long a persistent session outlives its connection.
    pub session_expiry: Duration,
    /// How long a new connection has to send CONNECT.
    pub connect_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_connections: 10_000,
            max_packet_bytes: 256 * 1024,
            max_inflight: 32,
            max_queued: 1000,
            max_queued_bytes: 16 * 1024 * 1024,
            max_per_username: 20,
            proxy_protocol: true,
            max_subscriptions: 100,
            publish_rate: 50,
            publish_burst: 200,
            take_rate: 1000,
            take_burst: 2000,
            max_taking: 256,
            max_taking_bytes: 1024 * 1024,
            max_retained: 100_000,
            max_retained_bytes: 64 * 1024 * 1024,
            max_retained_per_project: 40_000,
            max_retained_bytes_per_project: 24 * 1024 * 1024,
            max_retained_per_client: 100,
            session_expiry: Duration::from_secs(2 * 3600),
            // A 2G or satellite link takes many seconds for what a data center does in one.
            connect_timeout: Duration::from_secs(30),
        }
    }
}

/// Counters, for metrics and the console.
#[derive(Debug, Default)]
pub struct Stats {
    pub connections: AtomicU64,
    pub messages_in: AtomicU64,
    pub messages_out: AtomicU64,
    /// Dropped: a client's queue was full, or it published QoS 0 faster than its rate.
    pub dropped: AtomicU64,
    pub auth_failures: AtomicU64,
    /// Publishes and subscriptions refused by the client's access rules.
    pub denied: AtomicU64,
}

/// A message on its way to one client.
#[derive(Debug, Clone)]
pub(crate) struct Delivery {
    pub topic: String,
    pub payload: Bytes,
    pub qos: u8,
    pub retain: bool,
}

/// What a client's session keeps: its subscriptions and, while offline, its queue.
#[derive(Debug, Default)]
pub(crate) struct Session {
    pub subscriptions: HashMap<String, u8>,
    pub queued: VecDeque<Delivery>,
    /// Bytes in `queued`.
    pub queued_bytes: usize,
    /// QoS 1 sent and not acknowledged (resent on reconnect): packet id → message.
    pub inflight: Vec<(u16, Delivery)>,
    pub persistent: bool,
    /// When the connection ended (a persistent session waiting for it).
    pub offline_since: Option<Instant>,
}

/// One connected client.
pub(crate) struct Online {
    pub conn: u64,
    pub since: Instant,
    pub username: String,
    pub tx: mpsc::Sender<Delivery>,
    /// Bytes on their way to it (sent to `tx`, not yet written to the socket).
    pub queued_bytes: Arc<AtomicUsize>,
    /// Closes the connection (a takeover, a shutdown).
    pub kick: Arc<Notify>,
}

#[derive(Default)]
pub(crate) struct State {
    /// By [`session_key`] (username and client id), as are sessions and subscriptions.
    pub online: HashMap<String, Online>,
    pub sessions: HashMap<String, Session>,
    pub subs: trie::Trie,
    /// Sorted, so a subscription finds its retained messages by the filter's literal prefix.
    pub retained: BTreeMap<String, Retained>,
    pub retained_bytes: usize,
    /// Retained messages kept per username.
    pub retained_by: HashMap<String, usize>,
    /// What each project's topics keep: messages and bytes.
    pub retained_in: HashMap<String, (usize, usize)>,
}

/// Who asks to keep a message, which decides the limits it's under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keeper<'a> {
    /// floord itself (a device's config, a release offer): never refused.
    Floor,
    /// A project's backend: its project's part.
    Backend,
    /// A signed-in client: its project's part, and its own.
    Client(&'a str),
}

/// The project a topic is in: its first level.
fn project_of(topic: &str) -> &str {
    topic.split('/').next().unwrap_or(topic)
}

#[derive(Debug, Clone)]
pub(crate) struct Retained {
    pub payload: Bytes,
    pub qos: u8,
    /// Who kept it: a username, or `None` for floord (and messages loaded at start).
    pub owner: Option<String>,
}

/// A retained message to write to (or clear from) Postgres.
type RetainedChange = (String, Option<(Bytes, u8)>);

impl State {
    fn forget_retained(&mut self, topic: &str) {
        if let Some(old) = self.retained.remove(topic) {
            let bytes = topic.len() + old.payload.len();
            self.retained_bytes -= bytes;
            let project = project_of(topic);
            if let Some(kept) = self.retained_in.get_mut(project) {
                kept.0 -= 1;
                kept.1 -= bytes;
                if kept.0 == 0 {
                    self.retained_in.remove(project);
                }
            }
            if let Some(o) = &old.owner
                && let Some(n) = self.retained_by.get_mut(o)
            {
                *n -= 1;
                if *n == 0 {
                    self.retained_by.remove(o);
                }
            }
        }
    }

    /// Forget a session and its subscriptions.
    fn drop_session(&mut self, key: &str) {
        if let Some(s) = self.sessions.remove(key) {
            for f in s.subscriptions.keys() {
                self.subs.remove(f, key);
            }
        }
    }

    /// Keep a retained message, within the limits of who asks. False: not kept.
    fn keep_retained(
        &mut self,
        cfg: &Config,
        topic: &str,
        payload: Bytes,
        qos: u8,
        keeper: Keeper<'_>,
    ) -> bool {
        let old = self.retained.get(topic);
        let bytes = topic.len() + payload.len();
        let owner = match keeper {
            Keeper::Client(username) => Some(username),
            Keeper::Floor | Keeper::Backend => None,
        };
        if keeper != Keeper::Floor {
            let replacing = old.map_or(0, |r| topic.len() + r.payload.len());
            let (count, held) = self
                .retained_in
                .get(project_of(topic))
                .copied()
                .unwrap_or_default();
            if (old.is_none()
                && (self.retained.len() >= cfg.max_retained
                    || count >= cfg.max_retained_per_project))
                || self.retained_bytes - replacing + bytes > cfg.max_retained_bytes
                || held - replacing + bytes > cfg.max_retained_bytes_per_project
            {
                return false;
            }
        }
        if let Some(owner) = owner
            && !old.is_some_and(|r| r.owner.as_deref() == Some(owner))
            && self.retained_by.get(owner).copied().unwrap_or(0) >= cfg.max_retained_per_client
        {
            return false;
        }
        self.forget_retained(topic);
        self.retained_bytes += bytes;
        let kept = self
            .retained_in
            .entry(project_of(topic).to_owned())
            .or_default();
        kept.0 += 1;
        kept.1 += bytes;
        if let Some(o) = owner {
            *self.retained_by.entry(o.to_owned()).or_insert(0) += 1;
        }
        self.retained.insert(
            topic.to_owned(),
            Retained {
                payload,
                qos,
                owner: owner.map(str::to_owned),
            },
        );
        true
    }

    /// Retained messages a filter matches: only the topics under its literal prefix are looked at.
    pub fn retained_for(&self, filter: &str) -> Vec<(String, Retained)> {
        let prefix = match filter.find(['+', '#']) {
            Some(i) => &filter[..i],
            None => {
                return self
                    .retained
                    .get(filter)
                    .map(|r| vec![(filter.to_owned(), r.clone())])
                    .unwrap_or_default();
            }
        };
        self.retained
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(t, _)| t.starts_with(prefix))
            .filter(|(t, _)| topic::matches(filter, t))
            .map(|(t, r)| (t.clone(), r.clone()))
            .collect()
    }
}

pub(crate) struct Inner {
    pub config: Config,
    pub auth: Arc<dyn Authenticator>,
    pub hooks: Hooks,
    pub state: Mutex<State>,
    pub stats: Stats,
    pub slots: Arc<Semaphore>,
    pub next_conn: AtomicU64,
    pub db: Option<PgPool>,
    pub flapping: Flapping,
    pub comebacks: Comebacks,
    /// Retained changes to keep, in the order they happened (queued under the state lock).
    pub persist: mpsc::UnboundedSender<RetainedChange>,
    pub persist_rx: Mutex<Option<mpsc::UnboundedReceiver<RetainedChange>>>,
    /// Retained changes queued and not yet written.
    pub persist_pending: Arc<AtomicUsize>,
}

/// How often signed-in clients connect. Past 15 in a row a client gets a connection every four
/// seconds: enough to spare floord, and never long enough to look offline. (It used to be refused
/// for five minutes, so a device with a bad link was gone long after its link was fine again.)
#[derive(Default)]
pub(crate) struct Comebacks(Mutex<ComebackState>);

#[derive(Default)]
pub(crate) struct ComebackState {
    /// Until when each client's connects are paid for, at [`Comebacks::EVERY`] apiece.
    paid: HashMap<String, Instant>,
    pruned: Option<Instant>,
}

/// What to do with a client that connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Comeback {
    /// Let it in after `wait`. It has connected about `again` times just before.
    In { wait: Duration, again: u32 },
    /// It has others waiting already.
    Refused,
}

impl Comebacks {
    const EVERY: Duration = Duration::from_secs(4);
    const IN_A_ROW: u32 = 15;
    /// The longest a connection waits: well within what clients give one to be answered.
    const LONGEST: Duration = Duration::from_secs(10);
    /// This many times in a row, with a token that ends this soon: it isn't the link.
    pub const CIRCLES: u32 = 3;
    pub const ENDS_SOON: Duration = Duration::from_secs(15 * 60);

    pub fn next(&self, key: &str) -> Comeback {
        self.next_at(key, Instant::now())
    }

    fn next_at(&self, key: &str, now: Instant) -> Comeback {
        let mut m = self.0.lock().expect("comebacks lock");
        // Forget who's been quiet now and then, not on every connect.
        if m.paid.len() > 10_000
            && m.pruned
                .is_none_or(|t| now.duration_since(t) > Duration::from_secs(10))
        {
            m.paid.retain(|_, paid| *paid > now);
            m.pruned = Some(now);
        }
        let owed = m
            .paid
            .get(key)
            .map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
        let wait = (owed + Self::EVERY).saturating_sub(Self::EVERY * Self::IN_A_ROW);
        if wait > Self::LONGEST {
            return Comeback::Refused;
        }
        m.paid.insert(key.to_owned(), now + owed + Self::EVERY);
        let again = owed.as_millis().div_ceil(Self::EVERY.as_millis()) as u32;
        Comeback::In { wait, again }
    }
}

/// Failed sign-ins per key in the last minute (a username from an address, or the address): past
/// the limit, the key is refused for five minutes.
#[derive(Default)]
pub(crate) struct Flapping(Mutex<FlapState>);

#[derive(Default)]
pub(crate) struct FlapState {
    windows: HashMap<String, Window>,
    pruned: Option<Instant>,
}

/// When the minute started, events in it, and until when the key is refused.
type Window = (Instant, u32, Option<Instant>);

impl Flapping {
    /// Failed sign-ins a minute, per username and address.
    pub const FAILURES: u32 = 30;
    /// Failed sign-ins a minute per address, whoever as: a site's devices share one.
    pub const ADDRESS_FAILURES: u32 = 600;
    const BAN: Duration = Duration::from_secs(300);

    /// Whether `key` is refused now (without counting anything).
    pub fn banned(&self, key: &str) -> bool {
        let m = self.0.lock().expect("flapping lock");
        m.windows
            .get(key)
            .is_some_and(|w| w.2.is_some_and(|until| until > Instant::now()))
    }

    /// Count one event for `key`; false when it's refused (now or from before).
    pub fn hit(&self, key: &str, per_minute: u32) -> bool {
        let now = Instant::now();
        let mut m = self.0.lock().expect("flapping lock");
        // Forget finished windows now and then, not on every event.
        if m.windows.len() > 10_000
            && m.pruned
                .is_none_or(|t| now.duration_since(t) > Duration::from_secs(10))
        {
            m.windows.retain(|_, (start, _, banned)| {
                now.duration_since(*start) < Duration::from_secs(60)
                    || banned.is_some_and(|b| b > now)
            });
            m.pruned = Some(now);
        }
        let e = m.windows.entry(key.to_owned()).or_insert((now, 0, None));
        if e.2.is_some_and(|until| until > now) {
            return false;
        }
        if now.duration_since(e.0) >= Duration::from_secs(60) {
            *e = (now, 0, None);
        }
        e.1 += 1;
        if e.1 > per_minute {
            e.2 = Some(now + Self::BAN);
            tracing::warn!(%key, "MQTT: too many failed sign-ins; refused for 5 minutes");
            return false;
        }
        true
    }
}

/// A session's key: the username it signed in as and its client id. Another token naming the
/// same client id is another session, so no client can take over or resume someone else's.
pub(crate) fn session_key(username: &str, client_id: &str) -> String {
    format!("{username}\u{1f}{client_id}")
}

#[derive(Clone)]
pub struct Broker {
    pub(crate) inner: Arc<Inner>,
}

/// A broker's handle that doesn't keep it: for what its own hooks hold, which would otherwise
/// keep the broker, its sessions and its database pool for good.
#[derive(Clone, Default)]
pub struct WeakBroker {
    inner: Weak<Inner>,
}

impl WeakBroker {
    /// The broker, while something still runs it.
    pub fn upgrade(&self) -> Option<Broker> {
        self.inner.upgrade().map(|inner| Broker { inner })
    }
}

impl Broker {
    pub fn downgrade(&self) -> WeakBroker {
        WeakBroker {
            inner: Arc::downgrade(&self.inner),
        }
    }

    pub fn new(
        config: Config,
        auth: Arc<dyn Authenticator>,
        hooks: Hooks,
        db: Option<PgPool>,
    ) -> Self {
        let slots = Arc::new(Semaphore::new(config.max_connections));
        let (persist, persist_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(Inner {
                config,
                auth,
                hooks,
                state: Mutex::default(),
                stats: Stats::default(),
                slots,
                next_conn: AtomicU64::new(1),
                db,
                flapping: Flapping::default(),
                comebacks: Comebacks::default(),
                persist,
                persist_rx: Mutex::new(Some(persist_rx)),
                persist_pending: Arc::default(),
            }),
        }
    }

    /// Load retained messages kept from before, and start the session sweeper.
    pub async fn start(&self) -> anyhow::Result<()> {
        if let Some(db) = &self.inner.db {
            let rows: Vec<(String, Vec<u8>, i16)> =
                sqlx::query_as("SELECT topic, payload, qos FROM mqtt.retained")
                    .fetch_all(db)
                    .await?;
            {
                let mut st = self.inner.state.lock().expect("broker lock");
                for (topic, payload, qos) in rows {
                    st.keep_retained(
                        &self.inner.config,
                        &topic,
                        Bytes::from(payload),
                        qos.clamp(0, 1) as u8,
                        Keeper::Floor,
                    );
                }
                tracing::info!(
                    retained = st.retained.len(),
                    "MQTT retained messages loaded"
                );
            }
            // One writer, so changes reach Postgres in the order they happened.
            if let Some(mut rx) = self.inner.persist_rx.lock().expect("persist lock").take() {
                let db = db.clone();
                let pending = self.inner.persist_pending.clone();
                tokio::spawn(async move {
                    while let Some((topic, change)) = rx.recv().await {
                        let res = match change {
                            Some((payload, qos)) => sqlx::query(
                                "INSERT INTO mqtt.retained (topic, payload, qos, updated_at) VALUES ($1, $2, $3, now())
                                 ON CONFLICT (topic) DO UPDATE SET payload = EXCLUDED.payload, qos = EXCLUDED.qos,
                                                                   updated_at = now()",
                            )
                            .bind(&topic)
                            .bind(payload.as_ref())
                            .bind(i16::from(qos))
                            .execute(&db)
                            .await,
                            None => sqlx::query("DELETE FROM mqtt.retained WHERE topic = $1")
                                .bind(&topic)
                                .execute(&db)
                                .await,
                        };
                        if let Err(e) = res {
                            tracing::warn!(%topic, error = %e, "keeping a retained message failed");
                        }
                        pending.fetch_sub(1, Ordering::Relaxed);
                    }
                });
            }
        }
        let me = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                me.expire_sessions();
            }
        });
        Ok(())
    }

    fn expire_sessions(&self) {
        let expiry = self.inner.config.session_expiry;
        let mut st = self.inner.state.lock().expect("broker lock");
        let gone: Vec<String> = st
            .sessions
            .iter()
            .filter(|(id, s)| {
                !st.online.contains_key(*id)
                    && s.offline_since.is_some_and(|t| t.elapsed() > expiry)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            st.drop_session(&id);
        }
    }

    /// Accept connections on a plain TCP listener (devices on the local network, the gateway's
    /// MQTTS passthrough). A connection from this machine (the gateway) may start with a PROXY
    /// v2 header giving the device's real address; from anywhere else it's not believed.
    pub async fn serve(&self, listener: tokio::net::TcpListener) {
        loop {
            let (tcp, peer) = match listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(error = %e, "MQTT accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let _ = tcp.set_nodelay(true);
            let me = self.clone();
            tokio::spawn(async move {
                let mut tcp = tcp;
                let (peer, at) = if me.inner.config.proxy_protocol
                    && peer.ip().is_loopback()
                    && session::has_proxy_v2(&tcp).await
                {
                    match session::read_proxy_v2(&mut tcp).await {
                        Ok((addr, at)) => (addr.unwrap_or(peer), at),
                        Err(e) => {
                            tracing::debug!(%peer, error = %e, "bad PROXY header");
                            return;
                        }
                    }
                } else {
                    (peer, At::default())
                };
                me.serve_stream(tcp, Some(peer), at).await;
            });
        }
    }

    /// Serve one connection (TCP, TLS from the gateway, anything that reads and writes).
    pub async fn serve_stream<S>(&self, stream: S, peer: Option<SocketAddr>, at: At)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let Ok(slot) = self.inner.slots.clone().try_acquire_owned() else {
            tracing::warn!(?peer, "too many MQTT connections; refusing a new one");
            return;
        };
        self.inner.stats.connections.fetch_add(1, Ordering::Relaxed);
        metrics::gauge!("floor_mqtt_connections").increment(1.0);
        if let Err(e) = session::run(self.clone(), stream, peer, at).await {
            tracing::debug!(?peer, error = %e, "MQTT connection ended");
        }
        self.inner.stats.connections.fetch_sub(1, Ordering::Relaxed);
        metrics::gauge!("floor_mqtt_connections").decrement(1.0);
        drop(slot);
    }

    /// Publish as floord: no access check. Retained when `retain` (an empty payload clears).
    pub async fn publish(
        &self,
        topic: &str,
        payload: Bytes,
        qos: u8,
        retain: bool,
    ) -> anyhow::Result<()> {
        self.publish_as(false, topic, payload, qos, retain).await?;
        Ok(())
    }

    /// Publish for a project's backend. False, and nothing is sent, when the project keeps as many
    /// retained messages as it may.
    pub async fn publish_for_backend(
        &self,
        topic: &str,
        payload: Bytes,
        qos: u8,
        retain: bool,
    ) -> anyhow::Result<bool> {
        self.publish_as(true, topic, payload, qos, retain).await
    }

    async fn publish_as(
        &self,
        backend: bool,
        topic: &str,
        payload: Bytes,
        qos: u8,
        retain: bool,
    ) -> anyhow::Result<bool> {
        if !topic::valid_name(topic) {
            anyhow::bail!("{topic:?} isn't a topic name");
        }
        let m = Message {
            topic: topic.to_owned(),
            payload,
            qos: qos.min(1),
            retain,
            from: None,
            taken: false,
        };
        Ok(self.route_as(m, backend).await)
    }

    /// Pass on a message that came inside another (a reading in a batch) and that floord has
    /// stored: subscribers and hooks get it like any other, marked [`Message::taken`].
    pub async fn publish_taken(&self, topic: &str, payload: Bytes, qos: u8) {
        self.route(Message {
            topic: topic.to_owned(),
            payload,
            qos: qos.min(1),
            retain: false,
            from: None,
            taken: true,
        })
        .await;
    }

    pub(crate) async fn route(&self, m: Message) {
        self.route_as(m, false).await;
    }

    /// Deliver a message to its subscribers; keep it when retained. A client's message over the
    /// limits still goes out and isn't kept; a backend hears of it (false) and nothing goes out.
    async fn route_as(&self, m: Message, backend: bool) -> bool {
        let keeper = match &m.from {
            Some(username) => Keeper::Client(username),
            None if backend => Keeper::Backend,
            None => Keeper::Floor,
        };
        {
            let mut st = self.inner.state.lock().expect("broker lock");
            if m.retain {
                let change = if m.payload.is_empty() {
                    st.forget_retained(&m.topic);
                    Some(None)
                } else if st.keep_retained(
                    &self.inner.config,
                    &m.topic,
                    m.payload.clone(),
                    m.qos.min(1),
                    keeper,
                ) {
                    Some(Some((m.payload.clone(), m.qos.min(1))))
                } else {
                    self.inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(topic = %m.topic, from = ?m.from, "retained messages over their limits; not keeping this one");
                    if keeper == Keeper::Backend {
                        return false;
                    }
                    None
                };
                if let Some(change) = change
                    && self.inner.db.is_some()
                    && self.inner.persist.send((m.topic.clone(), change)).is_ok()
                {
                    self.inner.persist_pending.fetch_add(1, Ordering::Relaxed);
                }
            }
            let subs = st.subs.matching(&m.topic);
            for (client, granted) in subs {
                let d = Delivery {
                    topic: m.topic.clone(),
                    payload: m.payload.clone(),
                    qos: m.qos.min(granted),
                    // Live messages go out without the retain flag (§3.3.1.3).
                    retain: false,
                };
                deliver(&self.inner, &mut st, &client, d);
            }
        }
        // floord hears its own publishes too, as it did subscribed to `#` on EMQX.
        if let Some(hook) = &self.inner.hooks.message {
            hook(&m);
        }
        true
    }

    /// Usernames signed in now (for device presence).
    pub fn connected_usernames(&self) -> Vec<String> {
        self.inner
            .state
            .lock()
            .expect("broker lock")
            .online
            .values()
            .map(|o| o.username.clone())
            .collect()
    }

    /// How long the newest connection signed in as `username` has been up, if there is one.
    pub fn connected_for(&self, username: &str) -> Option<Duration> {
        let st = self.inner.state.lock().expect("broker lock");
        st.online
            .values()
            .filter(|o| o.username == username)
            .map(|o| o.since.elapsed())
            .min()
    }

    /// The connections signed in as `username` and subscribed to `topic`: whom a message there
    /// would reach now. A client that connects again is another connection.
    pub fn listeners(&self, username: &str, topic: &str) -> Vec<u64> {
        let st = self.inner.state.lock().expect("broker lock");
        st.subs
            .matching(topic)
            .keys()
            .filter_map(|client| st.online.get(client))
            .filter(|o| o.username == username)
            .map(|o| o.conn)
            .collect()
    }

    /// Whether a client signed in as `username` is connected and subscribed to `topic`: whether
    /// a message there would reach it now.
    pub fn hears(&self, username: &str, topic: &str) -> bool {
        !self.listeners(username, topic).is_empty()
    }

    pub fn stats(&self) -> &Stats {
        &self.inner.stats
    }

    /// Connected clients and subscriptions now.
    pub fn counts(&self) -> (usize, usize, usize) {
        let st = self.inner.state.lock().expect("broker lock");
        (st.online.len(), st.subs.len(), st.retained.len())
    }

    /// Stop: close every connection (their sessions keep what wasn't acknowledged), then wait
    /// up to `grace` for them to end and for retained changes to reach Postgres.
    pub async fn shutdown(&self, grace: Duration) {
        {
            let st = self.inner.state.lock().expect("broker lock");
            for o in st.online.values() {
                o.kick.notify_one();
            }
        }
        let end = tokio::time::Instant::now() + grace;
        while tokio::time::Instant::now() < end
            && (self.inner.stats.connections.load(Ordering::Relaxed) > 0
                || self.inner.persist_pending.load(Ordering::Relaxed) > 0)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A deleted project: close its devices' connections, and drop their sessions and every
    /// retained message under its topics, here and in Postgres. Devices sign in as
    /// `<project>:<hardware id>` and topics start with `<project>/`.
    pub async fn forget_project(&self, project: &str) -> anyhow::Result<()> {
        let (ours, topics) = (format!("{project}:"), format!("{project}/"));
        let end = tokio::time::Instant::now() + Duration::from_secs(5);
        // A connection that ends may leave a last message (its will), so they end first. It goes
        // out just after the connection is gone: hence two looks that find none.
        let mut none = 0;
        while none < 2 {
            let left = {
                let st = self.inner.state.lock().expect("broker lock");
                let mine = st.online.values().filter(|o| o.username.starts_with(&ours));
                mine.map(|o| o.kick.notify_one()).count()
            };
            none = if left == 0 { none + 1 } else { 0 };
            anyhow::ensure!(
                left == 0 || tokio::time::Instant::now() < end,
                "{left} of its devices are still connected"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let kept = {
            let mut st = self.inner.state.lock().expect("broker lock");
            let sessions: Vec<String> = st
                .sessions
                .keys()
                .filter(|k| k.starts_with(&ours))
                .cloned()
                .collect();
            for key in sessions {
                st.drop_session(&key);
            }
            let kept: Vec<String> = st
                .retained
                .range::<str, _>((
                    std::ops::Bound::Included(topics.as_str()),
                    std::ops::Bound::Unbounded,
                ))
                .map(|(t, _)| t)
                .take_while(|t| t.starts_with(&topics))
                .cloned()
                .collect();
            for t in &kept {
                st.forget_retained(t);
                // After what the writer still has for this topic.
                if self.inner.db.is_some() && self.inner.persist.send((t.clone(), None)).is_ok() {
                    self.inner.persist_pending.fetch_add(1, Ordering::Relaxed);
                }
            }
            kept.len()
        };
        if let Some(db) = &self.inner.db {
            // Those over the limits when floord started are only there.
            sqlx::query("DELETE FROM mqtt.retained WHERE starts_with(topic, $1)")
                .bind(&topics)
                .execute(db)
                .await?;
        }
        if kept > 0 {
            tracing::info!(
                project,
                messages = kept,
                "dropped a deleted project's retained messages"
            );
        }
        Ok(())
    }

    /// Close the connections signed in as `username` (a revoked device). Returns how many.
    pub fn disconnect_username(&self, username: &str) -> usize {
        let st = self.inner.state.lock().expect("broker lock");
        let mut n = 0;
        for o in st.online.values() {
            if o.username == username {
                o.kick.notify_one();
                n += 1;
            }
        }
        n
    }
}

/// Queue a delivery for a client: online, to its connection; offline with a persistent session,
/// QoS 1 into its session. A full queue drops it (counted).
pub(crate) fn deliver(inner: &Inner, st: &mut State, client: &str, d: Delivery) {
    let drop_it = || {
        inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
        metrics::counter!("floor_mqtt_dropped_total").increment(1);
    };
    let size = d.topic.len() + d.payload.len();
    if let Some(o) = st.online.get(client) {
        if o.queued_bytes.load(Ordering::Relaxed) + size > inner.config.max_queued_bytes {
            drop_it();
            return;
        }
        match o.tx.try_send(d) {
            Ok(()) => {
                o.queued_bytes.fetch_add(size, Ordering::Relaxed);
            }
            Err(_) => drop_it(),
        }
        return;
    }
    if d.qos == 0 {
        return;
    }
    if let Some(s) = st.sessions.get_mut(client)
        && s.persistent
    {
        // The oldest go first, to keep within the count and the bytes.
        while !s.queued.is_empty()
            && (s.queued.len() >= inner.config.max_queued
                || s.queued_bytes + size > inner.config.max_queued_bytes)
        {
            if let Some(old) = s.queued.pop_front() {
                s.queued_bytes -= old.topic.len() + old.payload.len();
            }
            drop_it();
        }
        if size > inner.config.max_queued_bytes {
            drop_it();
            return;
        }
        s.queued_bytes += size;
        s.queued.push_back(d);
    }
}

#[cfg(test)]
mod tests;
