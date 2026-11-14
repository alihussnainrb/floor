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

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
}

pub type AuthFuture = Pin<Box<dyn Future<Output = Result<Grant, Refused>> + Send>>;

/// Checks a CONNECT's credentials.
pub trait Authenticator: Send + Sync + 'static {
    fn authenticate(
        &self,
        client_id: &str,
        username: Option<&str>,
        password: Option<&[u8]>,
    ) -> AuthFuture;
}

/// A message as published.
#[derive(Debug, Clone)]
pub struct Message {
    pub topic: String,
    pub payload: Bytes,
    pub qos: u8,
    pub retain: bool,
    /// Who published it: a username, or `None` for floord itself.
    pub from: Option<String>,
}

type MessageHook = Arc<dyn Fn(&Message) + Send + Sync>;
type ClientHook = Arc<dyn Fn(&str, &str, Option<SocketAddr>) + Send + Sync>;

/// What floord hears from the broker.
#[derive(Default, Clone)]
pub struct Hooks {
    /// Every message a client publishes (after its access was checked).
    pub message: Option<MessageHook>,
    /// A client signed in: (client id, username, address).
    pub connected: Option<ClientHook>,
    /// A client's connection ended: (client id, username, address).
    pub disconnected: Option<ClientHook>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub max_connections: usize,
    pub max_packet_bytes: usize,
    /// QoS 1 messages sent to a client and not yet acknowledged.
    pub max_inflight: usize,
    /// Messages waiting for a client (online, or offline with a persistent session).
    pub max_queued: usize,
    pub max_subscriptions: usize,
    /// Messages a client may publish per second (and in a burst).
    pub publish_rate: u32,
    pub publish_burst: u32,
    pub max_retained: usize,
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
            max_subscriptions: 100,
            publish_rate: 50,
            publish_burst: 200,
            max_retained: 100_000,
            session_expiry: Duration::from_secs(2 * 3600),
            connect_timeout: Duration::from_secs(10),
        }
    }
}

/// Counters, for metrics and the console.
#[derive(Debug, Default)]
pub struct Stats {
    pub connections: AtomicU64,
    pub messages_in: AtomicU64,
    pub messages_out: AtomicU64,
    /// Dropped: a client's queue was full, or it published faster than its rate.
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
    /// QoS 1 sent and not acknowledged (resent on reconnect): packet id → message.
    pub inflight: Vec<(u16, Delivery)>,
    pub persistent: bool,
    /// When the connection ended (a persistent session waiting for it).
    pub offline_since: Option<Instant>,
}

/// One connected client.
pub(crate) struct Online {
    pub conn: u64,
    pub username: String,
    pub tx: mpsc::Sender<Delivery>,
    /// Closes the connection (a takeover, a shutdown).
    pub kick: Arc<Notify>,
}

#[derive(Default)]
pub(crate) struct State {
    pub online: HashMap<String, Online>,
    pub sessions: HashMap<String, Session>,
    pub subs: trie::Trie,
    pub retained: HashMap<String, (Bytes, u8)>,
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
}

/// Connects per client id in the last minute: past the limit, refused for five minutes.
#[derive(Default)]
pub(crate) struct Flapping(Mutex<HashMap<String, Window>>);

/// When the minute started, connects in it, and until when the client is refused.
type Window = (Instant, u32, Option<Instant>);

impl Flapping {
    const PER_MINUTE: u32 = 15;
    const BAN: Duration = Duration::from_secs(300);

    pub fn allow(&self, client_id: &str) -> bool {
        let now = Instant::now();
        let mut m = self.0.lock().expect("flapping lock");
        if m.len() > 50_000 {
            m.retain(|_, (start, _, banned)| {
                now.duration_since(*start) < Duration::from_secs(60)
                    || banned.is_some_and(|b| b > now)
            });
        }
        let e = m.entry(client_id.to_owned()).or_insert((now, 0, None));
        if e.2.is_some_and(|until| until > now) {
            return false;
        }
        if now.duration_since(e.0) >= Duration::from_secs(60) {
            *e = (now, 0, None);
        }
        e.1 += 1;
        if e.1 > Self::PER_MINUTE {
            e.2 = Some(now + Self::BAN);
            tracing::warn!(%client_id, "MQTT client reconnects too often; refused for 5 minutes");
            return false;
        }
        true
    }
}

#[derive(Clone)]
pub struct Broker {
    pub(crate) inner: Arc<Inner>,
}

impl Broker {
    pub fn new(
        config: Config,
        auth: Arc<dyn Authenticator>,
        hooks: Hooks,
        db: Option<PgPool>,
    ) -> Self {
        let slots = Arc::new(Semaphore::new(config.max_connections));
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
            let mut st = self.inner.state.lock().expect("broker lock");
            for (topic, payload, qos) in rows {
                st.retained
                    .insert(topic, (Bytes::from(payload), qos.clamp(0, 1) as u8));
            }
            tracing::info!(
                retained = st.retained.len(),
                "MQTT retained messages loaded"
            );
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
            if let Some(s) = st.sessions.remove(&id) {
                for f in s.subscriptions.keys() {
                    st.subs.remove(f, &id);
                }
            }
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
                let peer = if peer.ip().is_loopback() && session::has_proxy_v2(&tcp).await {
                    match session::read_proxy_v2(&mut tcp).await {
                        Ok(Some(addr)) => addr,
                        Ok(None) => peer,
                        Err(e) => {
                            tracing::debug!(%peer, error = %e, "bad PROXY header");
                            return;
                        }
                    }
                } else {
                    peer
                };
                me.serve_stream(tcp, Some(peer)).await;
            });
        }
    }

    /// Serve one connection (TCP, TLS from the gateway, anything that reads and writes).
    pub async fn serve_stream<S>(&self, stream: S, peer: Option<SocketAddr>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let Ok(slot) = self.inner.slots.clone().try_acquire_owned() else {
            tracing::warn!(?peer, "too many MQTT connections; refusing a new one");
            return;
        };
        self.inner.stats.connections.fetch_add(1, Ordering::Relaxed);
        metrics::gauge!("floor_mqtt_connections").increment(1.0);
        if let Err(e) = session::run(self.clone(), stream, peer).await {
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
        if !topic::valid_name(topic) {
            anyhow::bail!("{topic:?} isn't a topic name");
        }
        self.route(Message {
            topic: topic.to_owned(),
            payload,
            qos: qos.min(1),
            retain,
            from: None,
        })
        .await;
        Ok(())
    }

    /// Deliver a message to its subscribers; keep it when retained.
    pub(crate) async fn route(&self, m: Message) {
        let persist = {
            let mut st = self.inner.state.lock().expect("broker lock");
            let persist = if m.retain {
                if m.payload.is_empty() {
                    st.retained.remove(&m.topic);
                    Some(None)
                } else if st.retained.len() < self.inner.config.max_retained
                    || st.retained.contains_key(&m.topic)
                {
                    st.retained
                        .insert(m.topic.clone(), (m.payload.clone(), m.qos.min(1)));
                    Some(Some((m.payload.clone(), m.qos.min(1))))
                } else {
                    tracing::warn!(topic = %m.topic, "too many retained messages; not keeping this one");
                    None
                }
            } else {
                None
            };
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
            persist
        };
        // floord hears its own publishes too, as it did subscribed to `#` on EMQX.
        if let Some(hook) = &self.inner.hooks.message {
            hook(&m);
        }
        if let (Some(change), Some(db)) = (persist, &self.inner.db) {
            let res = match change {
                Some((payload, qos)) => sqlx::query(
                    "INSERT INTO mqtt.retained (topic, payload, qos, updated_at) VALUES ($1, $2, $3, now())
                     ON CONFLICT (topic) DO UPDATE SET payload = EXCLUDED.payload, qos = EXCLUDED.qos,
                                                       updated_at = now()",
                )
                .bind(&m.topic)
                .bind(payload.as_ref())
                .bind(i16::from(qos))
                .execute(db)
                .await,
                None => sqlx::query("DELETE FROM mqtt.retained WHERE topic = $1")
                    .bind(&m.topic)
                    .execute(db)
                    .await,
            };
            if let Err(e) = res {
                tracing::warn!(topic = %m.topic, error = %e, "keeping a retained message failed");
            }
        }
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

    pub fn stats(&self) -> &Stats {
        &self.inner.stats
    }

    /// Connected clients and subscriptions now.
    pub fn counts(&self) -> (usize, usize, usize) {
        let st = self.inner.state.lock().expect("broker lock");
        (st.online.len(), st.subs.len(), st.retained.len())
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
    if let Some(o) = st.online.get(client) {
        match o.tx.try_send(d) {
            Ok(()) => {}
            Err(_) => {
                inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
                metrics::counter!("floor_mqtt_dropped_total").increment(1);
            }
        }
        return;
    }
    if d.qos == 0 {
        return;
    }
    if let Some(s) = st.sessions.get_mut(client)
        && s.persistent
    {
        if s.queued.len() >= inner.config.max_queued {
            s.queued.pop_front();
            inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
            metrics::counter!("floor_mqtt_dropped_total").increment(1);
        }
        s.queued.push_back(d);
    }
}

#[cfg(test)]
mod tests;
