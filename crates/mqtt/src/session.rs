//! One client connection: CONNECT and sign-in, then packets in (publishes, subscriptions, acks)
//! and deliveries out, until it closes, its keep-alive lapses, its token expires or the same
//! client id connects again.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, anyhow, bail};
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use futures_util::stream::FuturesOrdered;
use rumqttc::mqttbytes::QoS;
use rumqttc::mqttbytes::v4::{
    ConnAck, ConnectReturnCode, Packet, PingResp, PubAck, PubComp, PubRec, Publish, SubAck,
    SubscribeReasonCode, UnsubAck,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};

use crate::topic::{self, Action};
use crate::{At, Broker, Comeback, Delivery, Grant, Message, Online, Refused, TooFast};

fn qos_of(n: u8) -> QoS {
    match n {
        0 => QoS::AtMostOnce,
        1 => QoS::AtLeastOnce,
        _ => QoS::ExactlyOnce,
    }
}

fn level(q: QoS) -> u8 {
    q as u8
}

/// The next packet, or `None` when a part of it arrived: a big one takes minutes on a slow link,
/// and its client isn't silent meanwhile.
async fn read_some<R: AsyncRead + Unpin>(
    r: &mut R,
    buf: &mut BytesMut,
    max: usize,
) -> anyhow::Result<Option<Packet>> {
    match Packet::read(buf, max) {
        Ok(p) => Ok(Some(p)),
        Err(rumqttc::mqttbytes::Error::InsufficientBytes(n)) => {
            // Grow as bytes arrive, not by what the header claims is coming.
            buf.reserve(n.clamp(1024, 64 * 1024));
            if r.read_buf(buf).await? == 0 {
                bail!("connection closed");
            }
            Ok(None)
        }
        Err(e) => bail!("bad packet: {e:?}"),
    }
}

/// Read one packet, reading more from `r` as needed.
async fn read_packet<R: AsyncRead + Unpin>(
    r: &mut R,
    buf: &mut BytesMut,
    max: usize,
) -> anyhow::Result<Packet> {
    loop {
        if let Some(p) = read_some(r, buf, max).await? {
            return Ok(p);
        }
    }
}

/// The largest CONNECT read before sign-in (its will included).
const MAX_CONNECT: usize = 64 * 1024;

/// How long a write to a client may take before it is given up as too slow.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

async fn send<W: AsyncWrite + Unpin>(wr: &mut W, bytes: &[u8]) -> anyhow::Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, wr.write_all(bytes))
        .await
        .context("the client reads too slowly")??;
    Ok(())
}

/// The protocol level a CONNECT asks for, read before parsing (3.1.1 is 4, 5.0 is 5).
fn connect_level(buf: &[u8]) -> Option<u8> {
    // Fixed header: type byte, then 1-4 bytes of remaining length.
    let mut i = 1;
    while i < buf.len() && i <= 4 && buf[i] & 0x80 != 0 {
        i += 1;
    }
    i += 1;
    // Protocol name: two length bytes and the name.
    let len = usize::from(u16::from_be_bytes([*buf.get(i)?, *buf.get(i + 1)?]));
    buf.get(i + 2 + len).copied()
}

const PROXY_SIG: [u8; 12] = *b"\r\n\r\n\0\r\nQUIT\n";

/// Whether a connection starts with a PROXY protocol v2 header. A peek may see only part of
/// it while the rest is still arriving: look again while what's there matches.
pub(crate) async fn has_proxy_v2(tcp: &tokio::net::TcpStream) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut peek = [0u8; 12];
    loop {
        let n = match tokio::time::timeout_at(deadline, tcp.peek(&mut peek)).await {
            Ok(Ok(n)) => n,
            _ => return false,
        };
        if n == 0 || peek[..n] != PROXY_SIG[..n] {
            return false;
        }
        if n == PROXY_SIG.len() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A PROXY protocol v2 header's source address (`None` for a LOCAL command), and the address the
/// client connected to.
pub(crate) async fn read_proxy_v2(
    tcp: &mut tokio::net::TcpStream,
) -> anyhow::Result<(Option<SocketAddr>, At)> {
    const SIG: [u8; 12] = PROXY_SIG;
    let mut head = [0u8; 16];
    tokio::time::timeout(Duration::from_secs(5), tcp.read_exact(&mut head)).await??;
    if head[..12] != SIG {
        bail!("not a PROXY v2 header");
    }
    let len = usize::from(u16::from_be_bytes([head[14], head[15]]));
    if len > 512 {
        bail!("PROXY header too long");
    }
    let mut body = vec![0u8; len];
    tcp.read_exact(&mut body).await?;
    if head[12] & 0x0f == 0 {
        return Ok((None, At::default())); // LOCAL
    }
    let addresses = match head[13] >> 4 {
        1 => 12,
        2 => 36,
        _ => return Ok((None, At::default())),
    };
    let at = proxy_fields(body.get(addresses..).unwrap_or_default())?;
    let addr = match head[13] >> 4 {
        1 if body.len() >= 12 => Some(SocketAddr::from((
            [body[0], body[1], body[2], body[3]],
            u16::from_be_bytes([body[8], body[9]]),
        ))),
        2 if body.len() >= 36 => {
            let mut ip = [0u8; 16];
            ip.copy_from_slice(&body[..16]);
            Some(SocketAddr::from((
                ip,
                u16::from_be_bytes([body[32], body[33]]),
            )))
        }
        _ => None,
    };
    Ok((addr, at))
}

/// The fields after a PROXY v2 header's addresses: a type, two bytes of length, the value. One
/// that can't be read ends the connection: skipping it could drop which project it was for.
fn proxy_fields(mut rest: &[u8]) -> anyhow::Result<At> {
    let mut at = At::default();
    while !rest.is_empty() {
        let (head, tail) = rest.split_at_checked(3).context("a cut-off PROXY field")?;
        let len = usize::from(u16::from_be_bytes([head[1], head[2]]));
        let (value, tail) = tail
            .split_at_checked(len)
            .context("a cut-off PROXY field")?;
        let text = || std::str::from_utf8(value).map(str::to_owned);
        match head[0] {
            crate::PROXY_AUTHORITY => at.host = Some(text()?),
            crate::PROXY_PROJECT => at.project = Some(text()?),
            _ => {}
        }
        rest = tail;
    }
    Ok(at)
}

/// A token bucket for a client's publishes.
struct Rate {
    tokens: f64,
    last: Instant,
    per_sec: f64,
    burst: f64,
}

impl Rate {
    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f64() * self.per_sec)
            .min(self.burst);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// Take `n` even when there aren't enough, going into debt: how long until it's paid off.
    fn owe(&mut self, n: u32) -> Duration {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f64() * self.per_sec)
            .min(self.burst)
            - f64::from(n);
        self.last = now;
        if self.tokens >= 0.0 || self.per_sec <= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.per_sec)
        }
    }
}

/// Counts a connection's messages past its rate, and tells floord now and then. What's left is
/// told when the connection ends, however it ends.
struct Overrun<'a> {
    hook: Option<&'a crate::TooFastHook>,
    username: &'a str,
    so_far: TooFast,
    /// When to tell what's counted.
    due: Option<tokio::time::Instant>,
}

impl Overrun<'_> {
    const EVERY: Duration = Duration::from_secs(5);

    fn count(&mut self, what: impl FnOnce(&mut TooFast)) {
        what(&mut self.so_far);
        self.due
            .get_or_insert_with(|| tokio::time::Instant::now() + Self::EVERY);
    }

    fn tell(&mut self) {
        self.due = None;
        let so_far = std::mem::take(&mut self.so_far);
        if so_far != TooFast::default()
            && let Some(hook) = self.hook
        {
            hook(self.username, so_far);
        }
    }
}

impl Drop for Overrun<'_> {
    fn drop(&mut self) {
        self.tell();
    }
}

/// Sleep until then; forever without a time.
async fn at(when: Option<tokio::time::Instant>) {
    match when {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

/// A message being taken: what to acknowledge it with (nothing for QoS 0), its size, and
/// whether floord has it.
type Taken = (Option<Packet>, usize, bool);

pub(crate) async fn run<S>(
    broker: Broker,
    stream: S,
    peer: Option<SocketAddr>,
    at: At,
) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let inner = broker.inner.clone();
    let cfg = inner.config.clone();
    let (mut rd, mut wr) = tokio::io::split(stream);
    let mut buf = BytesMut::with_capacity(4096);
    let mut out = BytesMut::with_capacity(4096);

    // --- CONNECT -----------------------------------------------------------------------------
    let first = tokio::time::timeout(cfg.connect_timeout, async {
        // Enough of it to see the protocol level.
        while buf.len() < 12 {
            if rd.read_buf(&mut buf).await? == 0 {
                bail!("closed before CONNECT");
            }
        }
        if buf[0] >> 4 != 1 {
            bail!("the first packet isn't CONNECT");
        }
        if let Some(level) = connect_level(&buf)
            && level != 4
        {
            return Ok(Err(level));
        }
        read_packet(&mut rd, &mut buf, MAX_CONNECT.min(cfg.max_packet_bytes))
            .await
            .map(Ok)
    })
    .await
    .context("no CONNECT in time")??;
    let connect = match first {
        Ok(Packet::Connect(c)) => c,
        Ok(_) => bail!("the first packet isn't CONNECT"),
        Err(level) => {
            // Only MQTT 3.1.1: refuse others plainly (the client may retry with 3.1.1).
            ConnAck::new(ConnectReturnCode::RefusedProtocolVersion, false).write(&mut out)?;
            send(&mut wr, &out).await?;
            bail!("protocol level {level} isn't served");
        }
    };
    let refuse = |code: ConnectReturnCode| -> anyhow::Result<BytesMut> {
        let mut b = BytesMut::new();
        ConnAck::new(code, false).write(&mut b)?;
        Ok(b)
    };
    let client_id = if connect.client_id.is_empty() {
        if !connect.clean_session {
            send(&mut wr, &refuse(ConnectReturnCode::BadClientId)?).await?;
            bail!("an empty client id needs a clean session");
        }
        format!("auto-{}", inner.next_conn.fetch_add(1, Ordering::Relaxed))
    } else {
        connect.client_id.clone()
    };
    if client_id.len() > 256 {
        send(&mut wr, &refuse(ConnectReturnCode::BadClientId)?).await?;
        bail!("client id too long");
    }
    let (username, password) = match &connect.login {
        Some(l) => (Some(l.username.as_str()), Some(l.password.as_bytes())),
        None => (None, None),
    };
    // Who keeps failing to sign in is refused for a while (before asking the authenticator
    // again): one username from one address, so that a device with a bad token doesn't take the
    // others at its site down with it. The whole address only far past that.
    let failing = peer.map(|p| {
        let addr = p.ip().to_canonical();
        let name = username.filter(|u| u.len() <= 256).unwrap_or_default();
        [
            (format!("addr {addr} {name}"), crate::Flapping::FAILURES),
            (format!("addr {addr}"), crate::Flapping::ADDRESS_FAILURES),
        ]
    });
    if let Some((k, _)) = failing
        .iter()
        .flatten()
        .find(|(k, _)| inner.flapping.banned(k))
    {
        send(&mut wr, &refuse(ConnectReturnCode::ServiceUnavailable)?).await?;
        bail!("{k} failed to sign in too often; refused for a while");
    }
    let signed_in = tokio::time::timeout(
        cfg.connect_timeout,
        inner.auth.authenticate(&client_id, username, password, &at),
    )
    .await
    .unwrap_or(Err(Refused::Unavailable));
    let grant: Grant = match signed_in {
        Ok(g) => g,
        // Floor's trouble, not the client's: nothing counts against it.
        Err(Refused::Unavailable) => {
            metrics::counter!("floor_mqtt_auth_unavailable_total").increment(1);
            send(&mut wr, &refuse(ConnectReturnCode::ServiceUnavailable)?).await?;
            bail!("the sign-in couldn't be checked now");
        }
        Err(why) => {
            for (k, limit) in failing.iter().flatten() {
                inner.flapping.hit(k, *limit);
            }
            inner.stats.auth_failures.fetch_add(1, Ordering::Relaxed);
            metrics::counter!("floor_mqtt_auth_failures_total").increment(1);
            let code = match why {
                Refused::BadCredentials => ConnectReturnCode::BadUserNamePassword,
                _ => ConnectReturnCode::NotAuthorized,
            };
            send(&mut wr, &refuse(code)?).await?;
            bail!("sign-in refused ({why:?})");
        }
    };
    let key = crate::session_key(&grant.username, &client_id);
    // Counted once signed in, so nobody else can get a device refused by connecting as it.
    match inner.comebacks.next(&key) {
        // Device SDKs before 0.4 go round in circles when it's time to renew their token: they
        // connect again with the old one, over and over. Told that it's no good any more, they
        // get a new one, and stay.
        Comeback::In { again, .. }
            if again >= crate::Comebacks::CIRCLES
                && grant.expires_at.is_some_and(|t| {
                    t.duration_since(SystemTime::now()).unwrap_or_default()
                        < crate::Comebacks::ENDS_SOON
                }) =>
        {
            send(&mut wr, &refuse(ConnectReturnCode::NotAuthorized)?).await?;
            bail!(
                "{client_id} keeps connecting with a token that's about to end; it needs a new one"
            );
        }
        // One that connects too often is slowed down, not locked out: whatever is wrong with its
        // link, it's back seconds after that's over.
        Comeback::In { wait, .. } => tokio::time::sleep(wait).await,
        Comeback::Refused => {
            metrics::counter!("floor_mqtt_reconnects_refused_total").increment(1);
            send(&mut wr, &refuse(ConnectReturnCode::ServiceUnavailable)?).await?;
            bail!("{client_id} has too many connections waiting to sign in");
        }
    }
    // A will must be one the client could publish itself.
    let will = connect.last_will.clone().filter(|w| {
        topic::valid_name(&w.topic)
            && topic::permits(
                &grant.rules,
                topic::Request {
                    action: Action::Publish,
                    topic: &w.topic,
                    qos: level(w.qos),
                    retain: w.retain,
                },
            )
    });

    // --- the session -------------------------------------------------------------------------
    // One username (a device) may hold only so many connections and sessions; its own client
    // id again is a takeover, not one more.
    let crowded = {
        let st = inner.state.lock().expect("broker lock");
        let prefix = crate::session_key(&grant.username, "");
        let mine = |k: &&String| k.starts_with(&prefix) && **k != key;
        st.online.keys().filter(mine).count() >= cfg.max_per_username
            || st.sessions.keys().filter(mine).count() >= cfg.max_per_username
    };
    if crowded {
        send(&mut wr, &refuse(ConnectReturnCode::ServiceUnavailable)?).await?;
        bail!("{} holds too many connections or sessions", grant.username);
    }
    let conn = inner.next_conn.fetch_add(1, Ordering::Relaxed);
    let queued_bytes = Arc::new(AtomicUsize::new(0));
    let (tx, mut rx) = mpsc::channel::<Delivery>(cfg.max_queued);
    let kick = Arc::new(Notify::new());
    let (session_present, resend, queued) = {
        let mut st = inner.state.lock().expect("broker lock");
        // The same client (username and client id) again: the old connection goes (§3.1.4).
        if let Some(old) = st.online.remove(&key) {
            old.kick.notify_one();
        }
        let present = !connect.clean_session && st.sessions.contains_key(&key);
        if connect.clean_session
            && let Some(old) = st.sessions.remove(&key)
        {
            for f in old.subscriptions.keys() {
                st.subs.remove(f, &key);
            }
        }
        let s = st.sessions.entry(key.clone()).or_default();
        s.persistent = !connect.clean_session;
        s.offline_since = None;
        let resend = std::mem::take(&mut s.inflight);
        let queued: Vec<Delivery> = s.queued.drain(..).collect();
        s.queued_bytes = 0;
        queued_bytes.store(
            queued.iter().map(|d| d.topic.len() + d.payload.len()).sum(),
            Ordering::Relaxed,
        );
        st.online.insert(
            key.clone(),
            Online {
                conn,
                since: Instant::now(),
                username: grant.username.clone(),
                tx: tx.clone(),
                queued_bytes: queued_bytes.clone(),
                kick: kick.clone(),
            },
        );
        (present, resend, queued)
    };
    out.clear();
    ConnAck::new(ConnectReturnCode::Success, session_present).write(&mut out)?;
    send(&mut wr, &out).await?;
    if let Some(hook) = &inner.hooks.connected {
        hook(&client_id, &grant.username, peer);
    }
    tracing::debug!(%client_id, username = %grant.username, ?peer, "MQTT client connected");

    let result = connected(
        &broker,
        &client_id,
        &key,
        &grant,
        connect.keep_alive,
        &mut rd,
        &mut wr,
        buf,
        &mut rx,
        &kick,
        &queued_bytes,
        resend,
        queued,
    )
    .await;

    // --- the end -----------------------------------------------------------------------------
    let clean_end = matches!(result, Ok(true));
    let still_ours = {
        let mut st = inner.state.lock().expect("broker lock");
        // Unless a newer connection took this client id over.
        let ours = st.online.get(&key).is_some_and(|o| o.conn == conn);
        if ours {
            st.online.remove(&key);
            let persistent = st.sessions.get(&key).is_some_and(|s| s.persistent);
            if persistent {
                if let Some(s) = st.sessions.get_mut(&key) {
                    s.offline_since = Some(Instant::now());
                    // What was still waiting goes back into the session.
                    while let Ok(d) = rx.try_recv() {
                        let size = d.topic.len() + d.payload.len();
                        if d.qos > 0
                            && s.queued.len() < cfg.max_queued
                            && s.queued_bytes + size <= cfg.max_queued_bytes
                        {
                            s.queued_bytes += size;
                            s.queued.push_back(d);
                        }
                    }
                }
            } else if let Some(s) = st.sessions.remove(&key) {
                for f in s.subscriptions.keys() {
                    st.subs.remove(f, &key);
                }
            }
        }
        ours
    };
    if !clean_end && let Some(w) = will {
        broker
            .route(Message {
                topic: w.topic,
                payload: w.message,
                qos: level(w.qos).min(1),
                retain: w.retain,
                from: Some(grant.username.clone()),
                taken: false,
            })
            .await;
    }
    // Taken over by the same client: it's still connected, so no disconnect to tell.
    if still_ours && let Some(hook) = &inner.hooks.disconnected {
        hook(&client_id, &grant.username, peer);
    }
    tracing::debug!(%client_id, "MQTT client disconnected");
    result.map(|_| ())
}

/// Serve a signed-in client. Ok(true): it sent DISCONNECT (no will).
#[allow(clippy::too_many_arguments)]
async fn connected<R, W>(
    broker: &Broker,
    client_id: &str,
    key: &str,
    grant: &Grant,
    keep_alive: u16,
    rd: &mut R,
    wr: &mut W,
    mut buf: BytesMut,
    rx: &mut mpsc::Receiver<Delivery>,
    kick: &Notify,
    queued_bytes: &AtomicUsize,
    resend: Vec<(u16, Delivery)>,
    queued: Vec<Delivery>,
) -> anyhow::Result<bool>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let inner = &broker.inner;
    let cfg = &inner.config;
    let mut out = BytesMut::with_capacity(4096);
    let mut next_pkid: u16 = 1;
    // QoS 1 sent, not yet acknowledged.
    let mut inflight: Vec<(u16, Delivery)> = Vec::new();
    // Deliveries waiting for an inflight slot.
    let mut waiting: std::collections::VecDeque<Delivery> = queued.into();
    // QoS 2 publishes received, waiting for PUBREL (delivered once, on arrival).
    let mut incoming_qos2: HashSet<u16> = HashSet::new();
    let mut rate = Rate {
        tokens: f64::from(cfg.publish_burst.max(1)),
        last: Instant::now(),
        per_sec: f64::from(cfg.publish_rate.max(1)),
        burst: f64::from(cfg.publish_burst.max(1)),
    };
    // It published faster than its rate: nothing more is read from it before this.
    let mut held: Option<tokio::time::Instant> = None;
    let mut overrun = Overrun {
        hook: inner.hooks.too_fast.as_ref(),
        username: &grant.username,
        so_far: TooFast::default(),
        due: None,
    };
    let mut pace = Rate {
        tokens: f64::from(cfg.take_burst),
        last: Instant::now(),
        per_sec: f64::from(cfg.take_rate),
        burst: f64::from(cfg.take_burst),
    };
    // Messages floord is taking, in the order they came: acknowledgments go out in that order
    // (§4.6), so while any is here, later ones wait behind it.
    let mut taking: FuturesOrdered<Pin<Box<dyn Future<Output = Taken> + Send>>> =
        FuturesOrdered::new();
    let mut taking_bytes = 0usize;
    // The client must send something within 1.5 × its keep-alive (§3.1.2.10).
    let idle = (keep_alive > 0).then(|| Duration::from_millis(u64::from(keep_alive) * 1500));
    let mut last_heard = tokio::time::Instant::now();
    let expires = grant.expires_at.map(|t| {
        let left = t.duration_since(SystemTime::now()).unwrap_or_default();
        tokio::time::Instant::now() + left
    });

    let encode = |d: &Delivery, pkid: u16, dup: bool, out: &mut BytesMut| -> anyhow::Result<()> {
        let mut p = Publish::new(d.topic.clone(), qos_of(d.qos), d.payload.to_vec());
        p.pkid = pkid;
        p.retain = d.retain;
        p.dup = dup;
        p.write(out).map_err(|e| anyhow!("{e:?}"))?;
        Ok(())
    };

    // The next packet id not in flight (ids wrap at 65535; one still unacknowledged is skipped).
    let take_pkid = |next: &mut u16, inflight: &[(u16, Delivery)]| -> u16 {
        loop {
            let id = *next;
            *next = next.wrapping_add(1).max(1);
            if !inflight.iter().any(|(i, _)| *i == id) {
                return id;
            }
        }
    };

    // Unacknowledged messages of a resumed session go again, marked as duplicates.
    for (pkid, d) in resend {
        encode(&d, pkid, true, &mut out)?;
        next_pkid = next_pkid.max(pkid.wrapping_add(1)).max(1);
        inflight.push((pkid, d));
    }
    if !out.is_empty() {
        send(wr, &out).await?;
        out.clear();
    }

    loop {
        // Send what can go now: QoS 0 at once, QoS 1 while inflight has room.
        while let Some(d) = waiting.front() {
            if d.qos > 0 && inflight.len() >= cfg.max_inflight {
                break;
            }
            let d = waiting.pop_front().expect("front");
            queued_bytes.fetch_sub(
                (d.topic.len() + d.payload.len()).min(queued_bytes.load(Ordering::Relaxed)),
                Ordering::Relaxed,
            );
            if d.qos > 0 {
                let pkid = take_pkid(&mut next_pkid, &inflight);
                encode(&d, pkid, false, &mut out)?;
                inflight.push((pkid, d));
            } else {
                encode(&d, 0, false, &mut out)?;
            }
            inner.stats.messages_out.fetch_add(1, Ordering::Relaxed);
        }
        if !out.is_empty() {
            send(wr, &out).await?;
            out.clear();
        }

        // Only what the client sends counts as hearing from it.
        // While it has as much being taken as it may, nothing is read, so silence is ours.
        let full = taking.len() >= cfg.max_taking || taking_bytes >= cfg.max_taking_bytes;
        let idle_sleep = async {
            match idle {
                Some(d) if !full && held.is_none() => {
                    tokio::time::sleep_until(last_heard + d).await
                }
                _ => std::future::pending().await,
            }
        };
        let expiry = at(expires);
        tokio::select! {
            biased;
            () = kick.notified() => {
                save_inflight(broker, key, inflight, waiting);
                bail!("closed: taken over or shut down");
            }
            () = expiry => {
                save_inflight(broker, key, inflight, waiting);
                bail!("its token expired");
            }
            d = rx.recv() => {
                if let Some(d) = d {
                    if waiting.len() < cfg.max_queued {
                        waiting.push_back(d);
                    } else {
                        queued_bytes.fetch_sub(
                            (d.topic.len() + d.payload.len()).min(queued_bytes.load(Ordering::Relaxed)),
                            Ordering::Relaxed,
                        );
                        inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Some((ack, size, safe)) = taking.next(), if !taking.is_empty() => {
                taking_bytes -= size;
                if full {
                    // Nothing was read meanwhile: give it its keep-alive again from now.
                    last_heard = tokio::time::Instant::now();
                }
                if !safe {
                    save_inflight(broker, key, inflight, waiting);
                    bail!("floord can't take its message now; it will send it again");
                }
                if let Some(ack) = ack {
                    write_ack(&ack, &mut out)?;
                }
            }
            () = at(overrun.due), if overrun.due.is_some() => overrun.tell(),
            () = at(held), if held.is_some() => {
                held = None;
                // Nothing was read meanwhile: give it its keep-alive again from now.
                last_heard = tokio::time::Instant::now();
            }
            p = read_some(rd, &mut buf, cfg.max_packet_bytes), if !full && held.is_none() => {
                let p = match p {
                    Ok(p) => {
                        last_heard = tokio::time::Instant::now();
                        match p {
                            Some(p) => p,
                            None => continue,
                        }
                    }
                    Err(e) => {
                        save_inflight(broker, key, inflight, waiting);
                        return Err(e);
                    }
                };
                match p {
                    Packet::Publish(p) => {
                        let qos = level(p.qos);
                        let ok_topic = topic::valid_name(&p.topic);
                        let allowed = ok_topic
                            && topic::permits(
                                &grant.rules,
                                topic::Request {
                                    action: Action::Publish,
                                    topic: &p.topic,
                                    qos,
                                    retain: p.retain,
                                },
                            );
                        let fresh = !(qos == 2 && incoming_qos2.contains(&p.pkid));
                        let mut take = None;
                        if !allowed {
                            inner.stats.denied.fetch_add(1, Ordering::Relaxed);
                            metrics::counter!("floor_mqtt_denied_total").increment(1);
                            tracing::debug!(%client_id, topic = %p.topic, "publish denied");
                        } else if fresh && qos == 0 && !rate.take() {
                            // Nobody was promised it. A QoS 1 message can't go this way: its
                            // acknowledgment would tell the client that floord has it.
                            inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
                            metrics::counter!("floor_mqtt_dropped_total").increment(1);
                            overrun.count(|n| n.dropped += 1);
                        } else if fresh {
                            if qos > 0 {
                                let wait = rate.owe(1);
                                if !wait.is_zero() {
                                    held = Some(tokio::time::Instant::now() + wait);
                                    metrics::counter!("floor_mqtt_slowed_total").increment(1);
                                    overrun.count(|n| n.slowed += 1);
                                }
                            }
                            let m = Message {
                                topic: p.topic.clone(),
                                payload: Bytes::from(p.payload.to_vec()),
                                qos: qos.min(1),
                                retain: p.retain,
                                from: Some(grant.username.clone()),
                                taken: false,
                            };
                            take = inner.hooks.take.as_ref().and_then(|hook| hook(&m));
                            // A device signs in as `<project>:<hardware_id>`: its project pays,
                            // for a batch what its readings would have cost one by one.
                            let units = take.as_ref().map_or(1, |t| t.units.max(1));
                            let project = grant.username.split_once(':').map(|(p, _)| p);
                            if project.is_some_and(|p| {
                                !floor_core::meter::admit_many(
                                    p,
                                    floor_core::meter::DEVICE_MESSAGES,
                                    units,
                                )
                            }) {
                                // Billing holds this project's messages back: a Free cap reached,
                                // or a Paid team slowed past its spend limit.
                                take = None;
                                inner.stats.dropped.fetch_add(1, Ordering::Relaxed);
                                metrics::counter!("floor_mqtt_dropped_total", "why" => "billing")
                                    .increment(1);
                            } else {
                                inner.stats.messages_in.fetch_add(1, Ordering::Relaxed);
                                metrics::counter!("floor_mqtt_messages_in_total").increment(1);
                                if let Some(p) = project {
                                    floor_core::meter::add(
                                        p,
                                        floor_core::meter::DEVICE_MESSAGES,
                                        units.into(),
                                    );
                                }
                                broker.route(m).await;
                            }
                        }
                        // Acknowledged even when refused: 3.1.1 has no way to say no, and an
                        // unacknowledged QoS 1 would only come back again.
                        let ack = match qos {
                            1 => Some(Packet::PubAck(PubAck::new(p.pkid))),
                            2 => {
                                incoming_qos2.insert(p.pkid);
                                Some(Packet::PubRec(PubRec::new(p.pkid)))
                            }
                            _ => None,
                        };
                        if let Some(t) = take {
                            let wait = pace.owe(t.units);
                            let size = p.payload.len();
                            taking_bytes += size;
                            taking.push_back(Box::pin(async move {
                                if !wait.is_zero() {
                                    tokio::time::sleep(wait).await;
                                }
                                (ack, size, t.done.await)
                            }));
                        } else if let Some(ack) = ack {
                            if taking.is_empty() {
                                write_ack(&ack, &mut out)?;
                            } else {
                                taking.push_back(Box::pin(async move { (Some(ack), 0, true) }));
                            }
                        }
                    }
                    Packet::PubRel(r) => {
                        incoming_qos2.remove(&r.pkid);
                        PubComp::new(r.pkid).write(&mut out).map_err(|e| anyhow!("{e:?}"))?;
                    }
                    Packet::PubAck(a) => inflight.retain(|(id, _)| *id != a.pkid),
                    // We send QoS 1 at most; tolerate a client acknowledging otherwise.
                    Packet::PubRec(r) => inflight.retain(|(id, _)| *id != r.pkid),
                    Packet::PubComp(_) => {}
                    Packet::Subscribe(s) => {
                        let mut codes = Vec::with_capacity(s.filters.len());
                        let mut retained: Vec<Delivery> = Vec::new();
                        // The same filter twice in one SUBSCRIBE replays its retained messages once.
                        let mut seen: HashSet<&str> = HashSet::new();
                        {
                            let mut st = inner.state.lock().expect("broker lock");
                            for (i, f) in s.filters.iter().enumerate() {
                                if i >= cfg.max_subscriptions {
                                    codes.push(SubscribeReasonCode::Failure);
                                    continue;
                                }
                                let count = st.sessions.get(key).map_or(0, |x| x.subscriptions.len());
                                let ok = topic::valid_filter(&f.path)
                                    && topic::permits(
                                        &grant.rules,
                                        topic::Request {
                                            action: Action::Subscribe,
                                            topic: &f.path,
                                            qos: level(f.qos),
                                            retain: false,
                                        },
                                    )
                                    && (count < cfg.max_subscriptions
                                        || st.sessions.get(key).is_some_and(|x| x.subscriptions.contains_key(&f.path)));
                                if !ok {
                                    inner.stats.denied.fetch_add(1, Ordering::Relaxed);
                                    codes.push(SubscribeReasonCode::Failure);
                                    continue;
                                }
                                let granted = level(f.qos).min(1);
                                st.subs.insert(&f.path, key, granted);
                                if let Some(x) = st.sessions.get_mut(key) {
                                    x.subscriptions.insert(f.path.clone(), granted);
                                }
                                codes.push(SubscribeReasonCode::Success(qos_of(granted)));
                                if seen.insert(f.path.as_str()) {
                                    for (t, r) in st.retained_for(&f.path) {
                                        retained.push(Delivery {
                                            topic: t,
                                            payload: r.payload,
                                            qos: r.qos.min(granted),
                                            retain: true,
                                        });
                                    }
                                }
                            }
                        }
                        SubAck::new(s.pkid, codes).write(&mut out).map_err(|e| anyhow!("{e:?}"))?;
                        waiting.extend(retained);
                    }
                    Packet::Unsubscribe(u) => {
                        {
                            let mut st = inner.state.lock().expect("broker lock");
                            for t in &u.topics {
                                st.subs.remove(t, key);
                                if let Some(x) = st.sessions.get_mut(key) {
                                    x.subscriptions.remove(t);
                                }
                            }
                        }
                        UnsubAck::new(u.pkid).write(&mut out).map_err(|e| anyhow!("{e:?}"))?;
                    }
                    Packet::PingReq => {
                        PingResp.write(&mut out).map_err(|e| anyhow!("{e:?}"))?;
                    }
                    Packet::Disconnect => {
                        save_inflight(broker, key, inflight, waiting);
                        return Ok(true);
                    }
                    Packet::Connect(_) => {
                        // A second CONNECT is a protocol violation (§3.1.0).
                        save_inflight(broker, key, inflight, waiting);
                        bail!("a second CONNECT");
                    }
                    Packet::ConnAck(_) | Packet::SubAck(_) | Packet::UnsubAck(_) | Packet::PingResp => {
                        save_inflight(broker, key, inflight, waiting);
                        bail!("a server packet from a client");
                    }
                }
            }
            () = idle_sleep => {
                save_inflight(broker, key, inflight, waiting);
                bail!("keep-alive lapsed");
            }
        }
    }
}

fn write_ack(ack: &Packet, out: &mut BytesMut) -> anyhow::Result<()> {
    match ack {
        Packet::PubAck(a) => a.write(out),
        Packet::PubRec(r) => r.write(out),
        _ => return Ok(()),
    }
    .map(|_| ())
    .map_err(|e| anyhow!("{e:?}"))
}

/// A persistent session keeps what wasn't acknowledged or sent, for its next connection.
fn save_inflight(
    broker: &Broker,
    key: &str,
    inflight: Vec<(u16, Delivery)>,
    waiting: std::collections::VecDeque<Delivery>,
) {
    let mut st = broker.inner.state.lock().expect("broker lock");
    if let Some(s) = st.sessions.get_mut(key)
        && s.persistent
    {
        s.inflight = inflight;
        let cfg = &broker.inner.config;
        for d in waiting {
            let size = d.topic.len() + d.payload.len();
            if d.qos > 0
                && s.queued.len() < cfg.max_queued
                && s.queued_bytes + size <= cfg.max_queued_bytes
            {
                s.queued_bytes += size;
                s.queued.push_back(d);
            }
        }
    }
}
