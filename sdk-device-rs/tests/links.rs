//! The device on bad links: against floord's own broker, through a proxy that dies, crawls or
//! goes silent. No running Floor needed.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use floor_device::{Config, Connection, Device, DeviceKey, Error, Event, Outbox, QoS};
use floor_mqtt::{At, AuthFuture, Authenticator, Broker, Grant, Hooks, Message, Rule, Taking};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const DEVICE: &str = "sl/GW-1/";

struct Everyone;

impl Authenticator for Everyone {
    fn authenticate(
        &self,
        _: &str,
        username: Option<&str>,
        password: Option<&[u8]>,
        _: &At,
    ) -> AuthFuture {
        let username = username.unwrap_or_default().to_owned();
        // A token here is the time it ends.
        let ends = password
            .and_then(|p| std::str::from_utf8(p).ok()?.parse().ok())
            .map(|s| UNIX_EPOCH + Duration::from_secs(s));
        Box::pin(async move {
            Ok(Grant {
                username,
                rules: vec![Rule {
                    allow: true,
                    publish: true,
                    subscribe: true,
                    topic: "#".into(),
                    ..Rule::default()
                }],
                expires_at: ends,
            })
        })
    }
}

/// What Floor has: readings by their `v` and how often each came, other messages in order.
#[derive(Default)]
struct Stored {
    readings: Mutex<BTreeMap<u64, u32>>,
    messages: Mutex<Vec<(String, Value)>>,
    connects: AtomicUsize,
    /// Publishes with readings in them.
    batches: AtomicU64,
    /// The database is away: nothing is stored, so nothing is acknowledged.
    away: AtomicBool,
}

impl Stored {
    fn count(&self) -> usize {
        self.readings.lock().unwrap().len()
    }

    fn missing(&self, made: u64) -> Vec<u64> {
        let have = self.readings.lock().unwrap();
        (0..made).filter(|v| !have.contains_key(v)).collect()
    }

    fn twice(&self) -> usize {
        self.readings
            .lock()
            .unwrap()
            .values()
            .filter(|n| **n > 1)
            .count()
    }

    fn of(&self, subtopic: &str) -> Vec<Value> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| t.strip_prefix(DEVICE) == Some(subtopic))
            .map(|(_, v)| v.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Link {
    Good,
    /// Bytes a second towards Floor.
    Slow(usize),
    /// Connections stay open and nothing gets through: a cable pulled behind the modem.
    Silent,
    /// Connections drop and new ones are refused.
    Cut,
}

struct Site {
    /// How long the tokens it gives last, in seconds.
    token_life: Arc<AtomicU64>,
    floor: Arc<Stored>,
    broker: Broker,
    link: watch::Sender<Link>,
    url: String,
    mqtt: String,
}

async fn listen() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

impl Site {
    async fn new() -> Self {
        let floor = Arc::new(Stored::default());
        let (taken, heard, met) = (floor.clone(), floor.clone(), floor.clone());
        let hooks = Hooks {
            take: Some(Arc::new(move |m: &Message| {
                let batch = m.topic == format!("{DEVICE}telemetry/batch");
                if !batch && (m.qos == 0 || m.topic != format!("{DEVICE}telemetry")) {
                    return None;
                }
                let v: Value = serde_json::from_slice(&m.payload).unwrap();
                let readings = if batch {
                    v.as_array().unwrap().clone()
                } else {
                    vec![v]
                };
                let floor = taken.clone();
                floor.batches.fetch_add(1, Ordering::SeqCst);
                Some(Taking {
                    units: readings.len() as u32,
                    done: Box::pin(async move {
                        while floor.away.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        let mut have = floor.readings.lock().unwrap();
                        for r in readings {
                            assert!(r["ts"].as_i64().unwrap() > 1_700_000_000_000);
                            *have.entry(r["v"].as_u64().unwrap()).or_default() += 1;
                        }
                        true
                    }),
                })
            })),
            message: Some(Arc::new(move |m: &Message| {
                let v = serde_json::from_slice(&m.payload).unwrap_or(Value::Null);
                heard.messages.lock().unwrap().push((m.topic.clone(), v));
            })),
            connected: Some(Arc::new(move |_: &str, _: &str, _| {
                met.connects.fetch_add(1, Ordering::SeqCst);
            })),
            disconnected: None,
            too_fast: None,
        };
        let broker = Broker::new(
            floor_mqtt::Config::default(),
            Arc::new(Everyone),
            hooks,
            None,
        );
        let (l, broker_port) = listen().await;
        let b = broker.clone();
        tokio::spawn(async move { b.serve(l).await });

        let (link, state) = watch::channel(Link::Good);
        let (l, port) = listen().await;
        tokio::spawn(async move {
            loop {
                let (near, _) = l.accept().await.unwrap();
                if *state.borrow() == Link::Cut {
                    continue;
                }
                tokio::spawn(carry(near, broker_port, state.clone()));
            }
        });

        let (l, http) = listen().await;
        let token_life = Arc::new(AtomicU64::new(3600));
        let life = token_life.clone();
        tokio::spawn(async move {
            loop {
                let (s, _) = l.accept().await.unwrap();
                tokio::spawn(give_token(s, life.load(Ordering::SeqCst)));
            }
        });
        Self {
            token_life,
            floor,
            broker,
            link,
            url: format!("http://127.0.0.1:{http}"),
            mqtt: format!("mqtt://127.0.0.1:{port}"),
        }
    }

    fn config(&self) -> Config {
        Config::new(&self.url, "sl", "GW-1")
            .mqtt(&self.mqtt)
            .keep_alive(Duration::from_secs(1))
            .reconnect_spread(Duration::from_millis(100))
    }

    async fn connect(&self, config: Config) -> Connection {
        Device::new(config, DeviceKey::generate().unwrap())
            .unwrap()
            .connect()
            .await
            .unwrap()
    }

    /// Wait until Floor has `n` different readings.
    async fn until(&self, n: u64, within: Duration) {
        let end = Instant::now() + within;
        while (self.floor.count() as u64) < n {
            assert!(
                Instant::now() < end,
                "{} of {n} after {within:?}; missing {:?}…",
                self.floor.count(),
                self.floor.missing(n).iter().take(5).collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// One connection through the link, both ways.
async fn carry(near: TcpStream, port: u16, mut state: watch::Receiver<Link>) {
    // One made while it's silent gets through once it isn't, as TCP's retries do.
    let _ = state.wait_for(|l| *l != Link::Silent).await;
    let Ok(far) = TcpStream::connect(("127.0.0.1", port)).await else {
        return;
    };
    let (nr, nw) = near.into_split();
    let (fr, fw) = far.into_split();
    tokio::select! {
        () = pass(nr, fw, state.clone(), true) => {}
        () = pass(fr, nw, state, false) => {}
    }
}

async fn pass(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mut state: watch::Receiver<Link>,
    up: bool,
) {
    let mut buf = vec![0; 2048];
    loop {
        let link = *state.borrow_and_update();
        match link {
            Link::Cut => return,
            // What was on its way when it went silent is lost with it: this connection never
            // carries anything again.
            Link::Silent => std::future::pending::<()>().await,
            Link::Good | Link::Slow(_) => {}
        }
        let n = tokio::select! {
            r = from.read(&mut buf) => match r {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            },
            _ = state.changed() => continue,
        };
        if let Link::Slow(rate) = link
            && up
        {
            tokio::time::sleep(Duration::from_secs_f64(n as f64 / rate as f64)).await;
        }
        if *state.borrow() == Link::Silent {
            continue;
        }
        if to.write_all(&buf[..n]).await.is_err() {
            return;
        }
    }
}

/// `POST /v1/devices/token`, for anyone.
async fn give_token(mut s: TcpStream, life: u64) {
    let mut buf = vec![0; 8192];
    let _ = s.read(&mut buf).await;
    if life == 0 {
        return;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let body = json!({
        "access_token": (now.as_secs() + life).to_string(), "token_type": "Bearer", "expires_in": life,
        "mqtt_username": "sl:GW-1", "mqtt_topics": "sl/GW-1/#", "media_path": "sl/GW-1",
    })
    .to_string();
    let _ = s
        .write_all(
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await;
    let _ = s.shutdown().await;
}

async fn connected(conn: &mut Connection) {
    let wait = async {
        loop {
            if let Event::Connected = conn.next().await.expect("the connection stopped") {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .expect("no connection");
}

/// Keep reading events, as firmware does.
fn listen_on(mut conn: Connection) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move { while conn.next().await.is_some() {} })
}

/// The link goes silent while readings, an event, a settings report and a command's answer are
/// on their way. The device can't know for a keep-alive or two; nothing may be lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_goes_silent_loses_nothing() {
    let site = Site::new().await;
    let mut conn = site.connect(site.config()).await;
    connected(&mut conn).await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    let mut v = 0;
    for i in 0..250 {
        if i == 40 {
            site.link.send_replace(Link::Silent);
        }
        if i == 50 {
            // The device still believes it's connected.
            assert!(p.is_connected());
            p.event(&json!({ "door": "forced" })).await.unwrap();
            p.ack("01c", json!({ "on": true })).await.unwrap();
            for version in 1..=3 {
                p.report_state(version, &serde_json::Map::new())
                    .await
                    .unwrap();
            }
        }
        if i == 200 {
            site.link.send_replace(Link::Good);
        }
        p.telemetry(&json!({ "v": v })).await.unwrap();
        v += 1;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    site.until(v, Duration::from_secs(20)).await;
    assert_eq!(p.outbox().unwrap().dropped_full, 0);
    let events = site.floor.of("events");
    assert_eq!(events.last().unwrap()["door"], "forced");
    assert!(events[0]["ts"].is_i64());
    assert_eq!(site.floor.of("cmd/ack").last().unwrap()["id"], "01c");
    assert_eq!(site.floor.of("state").last().unwrap()["version"], 3);
    listening.abort();
}

/// 6 KB/s, a poor 2G link, and 3,000 readings waiting. Big batches would time out, be sent
/// again and time out again.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_link_drains_a_backlog_without_starting_over() {
    let site = Site::new().await;
    site.link.send_replace(Link::Slow(12_000));
    let conn = site
        .connect(site.config().keep_alive(Duration::from_secs(5)))
        .await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let backlog: Vec<Value> = (0..3_000)
        .map(|v| json!({ "v": v, "ts": now - 3_000_000 + v * 1_000 }))
        .collect();
    p.telemetry_batch(&backlog).await.unwrap();
    site.until(3_000, Duration::from_secs(40)).await;
    assert_eq!(site.floor.connects.load(Ordering::SeqCst), 1);
    assert_eq!(site.floor.twice(), 0);
    listening.abort();
}

/// floord's database is away: what's sent waits unacknowledged, nothing is sent twice, and it
/// all arrives once the database is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_floor_that_cant_store_is_waited_for() {
    let site = Site::new().await;
    let mut conn = site.connect(site.config()).await;
    connected(&mut conn).await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    site.floor.away.store(true, Ordering::SeqCst);
    for v in 0..200 {
        p.telemetry(&json!({ "v": v })).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(site.floor.count(), 0);
    assert_eq!(site.floor.batches.load(Ordering::SeqCst), 1);
    assert_eq!(p.outbox().unwrap().queued, 200);
    site.floor.away.store(false, Ordering::SeqCst);
    site.until(200, Duration::from_secs(10)).await;
    assert_eq!(site.floor.twice(), 0);
    assert_eq!(site.floor.connects.load(Ordering::SeqCst), 1);
    listening.abort();
}

/// Hours offline, and the power goes before the link comes back. What was in the spool file
/// arrives after the restart, once each, in order.
#[test]
fn an_outage_with_a_power_cut_loses_seconds_at_most() {
    let dir = std::env::temp_dir().join(format!("floor-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let after = tokio::runtime::Runtime::new().unwrap();
    let site = after.block_on(Site::new());
    let outbox = Outbox::new()
        .spool(dir.join("outbox"))
        .save_every(Duration::from_millis(400));
    let config = site.config().outbox(outbox);
    site.link.send_replace(Link::Cut);

    let before = tokio::runtime::Runtime::new().unwrap();
    before.block_on(async {
        let conn = site.connect(config.clone()).await;
        for v in 0..5_000 {
            conn.telemetry(&json!({ "v": v })).await.unwrap();
        }
        // Two saves pass; then the last readings before the power goes.
        tokio::time::sleep(Duration::from_millis(900)).await;
        for v in 5_000..5_010 {
            conn.telemetry(&json!({ "v": v })).await.unwrap();
        }
    });
    // Everything stops where it is.
    before.shutdown_timeout(Duration::from_millis(500));

    after.block_on(async {
        site.link.send_replace(Link::Good);
        let conn = site.connect(config).await;
        let kept = conn.publisher().outbox().unwrap().queued;
        assert!(kept >= 5_000, "{kept}");
        site.until(5_000, Duration::from_secs(20)).await;
        assert_eq!(site.floor.twice(), 0);
        conn.close().await;
    });
    // Sent, so gone from the file too.
    let left = std::fs::read_to_string(dir.join("outbox")).unwrap();
    assert!(left.lines().last().unwrap().starts_with("d\tr\t0\t") || !left.contains("\nr\t"));
    let _ = std::fs::remove_dir_all(dir);
}

/// `close()` right after the last readings: they still arrive. And with floord gone it doesn't
/// wait for ever.
#[tokio::test(flavor = "multi_thread")]
async fn closing_gives_the_last_readings_a_moment() {
    let site = Site::new().await;
    let mut conn = site.connect(site.config()).await;
    connected(&mut conn).await;
    for v in 0..100 {
        conn.telemetry(&json!({ "v": v })).await.unwrap();
    }
    conn.close().await;
    assert_eq!(site.floor.count(), 100);

    let mut conn = site.connect(site.config()).await;
    connected(&mut conn).await;
    site.floor.away.store(true, Ordering::SeqCst);
    conn.telemetry(&json!({ "v": 100 })).await.unwrap();
    let t = Instant::now();
    conn.close().await;
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
}

/// A broker that keeps throwing the device out isn't hammered.
#[tokio::test(flavor = "multi_thread")]
async fn being_thrown_out_backs_off() {
    let site = Site::new().await;
    let conn = site.connect(site.config()).await;
    let listening = listen_on(conn);
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        site.broker.disconnect_username("sl:GW-1");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let connects = site.floor.connects.load(Ordering::SeqCst);
    assert!((2..=7).contains(&connects), "{connects}");
    listening.abort();
}

/// Time to renew: one new connection with a new token. (0.3 connected again with the old token,
/// about once a second, until Floor refused the device for five minutes. Every hour.)
#[tokio::test(flavor = "multi_thread")]
async fn renewing_the_token_is_one_reconnect() {
    let site = Site::new().await;
    // Just past the time an hour's token is renewed at.
    site.token_life.store(320, Ordering::SeqCst);
    let conn = site.connect(site.config()).await;
    let steady = conn.publisher();
    let first = listen_on(conn);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(steady.is_connected());
    assert_eq!(site.floor.connects.load(Ordering::SeqCst), 1);
    first.abort();

    // And one that's due within seconds.
    let site = Site::new().await;
    site.token_life.store(12, Ordering::SeqCst);
    let conn = site.connect(site.config()).await;
    site.token_life.store(3600, Ordering::SeqCst);
    let p = conn.publisher();
    let listening = listen_on(conn);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(p.is_connected());
    assert_eq!(site.floor.connects.load(Ordering::SeqCst), 2);
    listening.abort();
}

/// The time to renew comes while Floor gives no tokens: the connection stays up on the old one.
#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_that_fails_keeps_the_connection() {
    let site = Site::new().await;
    site.token_life.store(40, Ordering::SeqCst);
    let conn = site.connect(site.config()).await;
    site.token_life.store(0, Ordering::SeqCst); // no more
    let p = conn.publisher();
    let listening = listen_on(conn);
    // Due after 20 seconds.
    tokio::time::sleep(Duration::from_secs(26)).await;
    assert!(p.is_connected());
    assert_eq!(site.floor.connects.load(Ordering::SeqCst), 1);
    // It ends with its token, and is back once there are tokens again.
    tokio::time::sleep(Duration::from_secs(18)).await;
    assert!(!p.is_connected());
    site.token_life.store(3600, Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(30);
    while !p.is_connected() {
        assert!(Instant::now() < end, "it didn't come back");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    listening.abort();
}

/// An event that takes the link far longer than a keep-alive arrives, instead of breaking the
/// connection every time.
#[tokio::test(flavor = "multi_thread")]
async fn a_big_event_gets_through_a_slow_link() {
    let site = Site::new().await;
    site.link.send_replace(Link::Slow(4_000));
    let conn = site
        .connect(site.config().keep_alive(Duration::from_secs(4)))
        .await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    // 12 seconds of it.
    p.event(&json!({ "photo": "x".repeat(48_000) }))
        .await
        .unwrap();
    let end = Instant::now() + Duration::from_secs(80);
    // Until the device knows it's there, or it would send it for ever.
    while p.outbox().unwrap().queued > 0 {
        assert!(
            Instant::now() < end,
            "not there after {} connects",
            site.floor.connects.load(Ordering::SeqCst)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    listening.abort();
}

/// Floor takes assertions signed within a minute of its own time. A device whose clock is off
/// goes by Floor's.
#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_clock_doesnt_keep_a_device_out() {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let (l, port) = listen().await;
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![0; 8192];
            let n = s.read(&mut buf).await.unwrap();
            let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
            let body = asked.split("\r\n\r\n").nth(1).unwrap();
            let body: Value = serde_json::from_str(body).unwrap();
            let claims = body["assertion"]
                .as_str()
                .unwrap()
                .split('.')
                .nth(1)
                .unwrap();
            let claims: Value =
                serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
            // Floor's clock says 24 December 2030, 15:53.
            let floors = 1_924_357_980_i64;
            let ok = (claims["iat"].as_i64().unwrap() - floors).abs() < 60;
            let (status, body) = if ok {
                (
                    "200 OK",
                    json!({
                        "access_token": "t", "token_type": "Bearer", "expires_in": 3600,
                        "mqtt_username": "sl:GW-1", "mqtt_topics": "", "media_path": "",
                    }),
                )
            } else {
                ("401 Unauthorized", json!({}))
            };
            let body = body.to_string();
            let _ = s
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\ndate: Tue, 24 Dec 2030 15:53:00 GMT\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    let config = Config::new(format!("http://127.0.0.1:{port}"), "sl", "GW-1");
    let device = Device::new(config, DeviceKey::generate().unwrap()).unwrap();
    device.token().await.unwrap();
}

/// Hundreds of events from an outage go out faster than Floor takes messages. Each arrives: an
/// acknowledgment means Floor has it.
#[tokio::test(flavor = "multi_thread")]
async fn every_event_of_a_long_outage_arrives() {
    let site = Site::new().await;
    site.link.send_replace(Link::Cut);
    let conn = site.connect(site.config()).await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    // 200 at once, then 50 a second.
    for n in 0..350 {
        p.event(&json!({ "n": n })).await.unwrap();
    }
    site.link.send_replace(Link::Good);
    let end = Instant::now() + Duration::from_secs(20);
    while p.outbox().unwrap().queued > 0 {
        assert!(Instant::now() < end, "{:?}", p.outbox());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let got: Vec<u64> = site
        .floor
        .of("events")
        .iter()
        .map(|e| e["n"].as_u64().unwrap())
        .collect();
    assert_eq!(got, (0..350).collect::<Vec<_>>());
    assert_eq!(p.outbox().unwrap().sent, 350);
    listening.abort();
}

/// Camera previews on a slow link: each waits for the one before, so none is old when it leaves.
#[tokio::test(flavor = "multi_thread")]
async fn a_publish_can_be_waited_for() {
    let site = Site::new().await;
    let mut conn = site
        .connect(site.config().keep_alive(Duration::from_secs(5)))
        .await;
    connected(&mut conn).await;
    let p = conn.publisher();
    let listening = listen_on(conn);
    site.link.send_replace(Link::Slow(40_000));
    let picture = json!({ "jpeg": "x".repeat(20_000) }).to_string();
    let queued = Instant::now();
    p.publish("app/preview", picture.clone(), QoS::AtLeastOnce, false)
        .await
        .unwrap();
    assert!(queued.elapsed() < Duration::from_millis(100), "only queued");
    for n in 2..=3 {
        let sent = Instant::now();
        p.publish_and_wait("app/preview", picture.clone(), false)
            .await
            .unwrap();
        assert!(sent.elapsed() > Duration::from_millis(400));
        assert_eq!(site.floor.of("app/preview").len(), n);
    }

    // Given up on, it still goes out, and the next answer isn't taken for it.
    let gave_up = tokio::time::timeout(
        Duration::from_millis(50),
        p.publish_and_wait("app/preview", picture.clone(), false),
    );
    assert!(gave_up.await.is_err());
    p.publish_and_wait("app/preview", picture.clone(), false)
        .await
        .unwrap();
    assert_eq!(site.floor.of("app/preview").len(), 5);

    // The link breaks on the way: it says so, and doesn't wait for ever.
    let (p2, picture2) = (p.clone(), picture.clone());
    let lost =
        tokio::spawn(async move { p2.publish_and_wait("app/preview", picture2, false).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    site.link.send_replace(Link::Cut);
    let lost = tokio::time::timeout(Duration::from_secs(5), lost)
        .await
        .expect("still waiting")
        .unwrap();
    assert!(matches!(lost, Err(Error::NotConnected)), "{lost:?}");
    let offline = p.publish_and_wait("app/preview", picture, false).await;
    assert!(matches!(offline, Err(Error::NotConnected)), "{offline:?}");
    listening.abort();
}
