use std::sync::Mutex as StdMutex;

use rumqttc::{AsyncClient, Event, EventLoop, LastWill, MqttOptions, Packet, QoS};

use super::*;

/// Signs in `<project>:<hw>` with password `ok`, confined to `<project>/<hw>/#`, like a device
/// token; `floor-test` may do anything.
struct TestAuth;

impl Authenticator for TestAuth {
    fn authenticate(
        &self,
        _client_id: &str,
        username: Option<&str>,
        password: Option<&[u8]>,
        at: &At,
    ) -> AuthFuture {
        let username = username.map(str::to_owned);
        let at = at.project.clone();
        let ok = password == Some(b"ok".as_slice());
        Box::pin(async move {
            let username = username.ok_or(Refused::NotAuthorized)?;
            if username.starts_with("away:") {
                return Err(Refused::Unavailable);
            }
            if !ok {
                return Err(Refused::BadCredentials);
            }
            if at.is_some_and(|p| username.split(':').next() != Some(p.as_str())) {
                return Err(Refused::NotAuthorized);
            }
            let ends = username.starts_with("ends:");
            let topic = match username.split_once(':') {
                Some((p, hw)) => format!("{p}/{hw}/#"),
                None => "#".to_owned(),
            };
            Ok(Grant {
                username,
                rules: vec![Rule {
                    allow: true,
                    publish: true,
                    subscribe: true,
                    topic,
                    ..Rule::default()
                }],
                // `ends:` devices have a token with ten minutes left.
                expires_at: ends.then(|| std::time::SystemTime::now() + Duration::from_secs(600)),
            })
        })
    }
}

#[derive(Default)]
struct Heard {
    messages: StdMutex<Vec<(String, Vec<u8>)>>,
    connected: StdMutex<Vec<String>>,
    addresses: StdMutex<Vec<Option<std::net::SocketAddr>>>,
    disconnected: StdMutex<Vec<String>>,
    too_fast: StdMutex<Vec<(String, TooFast)>>,
}

async fn broker() -> (Broker, u16, Arc<Heard>) {
    broker_with(Config::default()).await
}

async fn broker_with(config: Config) -> (Broker, u16, Arc<Heard>) {
    broker_taking(config, None).await
}

async fn broker_taking(config: Config, take: Option<TakeHook>) -> (Broker, u16, Arc<Heard>) {
    let heard = Arc::new(Heard::default());
    let (h1, h2, h3) = (heard.clone(), heard.clone(), heard.clone());
    let h4 = heard.clone();
    let hooks = Hooks {
        take,
        message: Some(Arc::new(move |m: &Message| {
            h1.messages
                .lock()
                .unwrap()
                .push((m.topic.clone(), m.payload.to_vec()));
        })),
        connected: Some(Arc::new(move |_c: &str, u: &str, a| {
            h2.connected.lock().unwrap().push(u.to_owned());
            h2.addresses.lock().unwrap().push(a);
        })),
        disconnected: Some(Arc::new(move |_c: &str, u: &str, _a| {
            h3.disconnected.lock().unwrap().push(u.to_owned());
        })),
        too_fast: Some(Arc::new(move |u: &str, n| {
            h4.too_fast.lock().unwrap().push((u.to_owned(), n));
        })),
    };
    let b = Broker::new(config, Arc::new(TestAuth), hooks, None);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let b2 = b.clone();
    tokio::spawn(async move { b2.serve(listener).await });
    (b, port, heard)
}

fn client(port: u16, id: &str, user: &str, pass: &str) -> (AsyncClient, EventLoop) {
    let mut o = MqttOptions::new(id, "127.0.0.1", port);
    o.set_credentials(user, pass);
    o.set_keep_alive(Duration::from_secs(5));
    AsyncClient::new(o, 32)
}

/// Run the event loop until a ConnAck (or a refusal).
async fn connect(el: &mut EventLoop) -> Result<(), String> {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), el.poll()).await {
            Ok(Ok(Event::Incoming(Packet::ConnAck(a)))) => {
                return if a.code == rumqttc::ConnectReturnCode::Success {
                    Ok(())
                } else {
                    Err(format!("{:?}", a.code))
                };
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("timeout".into()),
        }
    }
}

/// Collect publishes for a moment.
async fn received(el: &mut EventLoop, wait: Duration) -> Vec<(String, Vec<u8>, bool)> {
    let mut out = Vec::new();
    let end = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(end, el.poll()).await {
            Ok(Ok(Event::Incoming(Packet::Publish(p)))) => {
                out.push((p.topic.clone(), p.payload.to_vec(), p.retain))
            }
            Ok(Ok(_)) => {}
            Ok(Err(_)) | Err(_) => return out,
        }
    }
}

/// Keep an event loop turning in the background.
fn spin(mut el: EventLoop) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move { while el.poll().await.is_ok() {} })
}

#[tokio::test]
async fn sign_in_is_checked() {
    let (_b, port, _) = broker().await;
    let (_c, mut el) = client(port, "gw1", "sl:GW-1", "nope");
    assert!(
        connect(&mut el)
            .await
            .unwrap_err()
            .contains("BadUserNamePassword")
    );
    let (_c, mut el) = client(port, "gw1", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
}

#[tokio::test]
async fn devices_stay_in_their_own_topics() {
    let (b, port, heard) = broker().await;
    let (gw1, mut el1) = client(port, "gw1", "sl:GW-1", "ok");
    connect(&mut el1).await.unwrap();
    gw1.subscribe("sl/GW-1/config", QoS::AtLeastOnce)
        .await
        .unwrap();
    // Not another device's topics, nor everything.
    gw1.subscribe("sl/GW-2/#", QoS::AtLeastOnce).await.unwrap();
    gw1.subscribe("#", QoS::AtLeastOnce).await.unwrap();
    let mut subacks = Vec::new();
    while subacks.len() < 3 {
        if let Ok(Event::Incoming(Packet::SubAck(a))) = el1.poll().await {
            subacks.push(a.return_codes[0]);
        }
    }
    assert_eq!(
        subacks,
        [
            rumqttc::SubscribeReasonCode::Success(QoS::AtLeastOnce),
            rumqttc::SubscribeReasonCode::Failure,
            rumqttc::SubscribeReasonCode::Failure,
        ]
    );
    let (gw2, mut el2) = client(port, "gw2", "sl:GW-2", "ok");
    connect(&mut el2).await.unwrap();
    let spinning = spin(el2);
    // GW-2 can't write GW-1's config; floord can.
    gw2.publish("sl/GW-1/config", QoS::AtLeastOnce, false, "evil")
        .await
        .unwrap();
    gw2.publish("sl/GW-2/health", QoS::AtLeastOnce, false, "fine")
        .await
        .unwrap();
    b.publish("sl/GW-1/config", Bytes::from_static(b"real"), 1, false)
        .await
        .unwrap();
    let got = received(&mut el1, Duration::from_millis(500)).await;
    assert_eq!(
        got,
        [("sl/GW-1/config".to_owned(), b"real".to_vec(), false)]
    );
    spinning.abort();
    // floord heard GW-2's allowed message and its own, not the refused one.
    let topics: Vec<String> = heard
        .messages
        .lock()
        .unwrap()
        .iter()
        .map(|m| m.0.clone())
        .collect();
    assert!(topics.contains(&"sl/GW-2/health".to_owned()));
    assert!(
        !heard
            .messages
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.1 == b"evil")
    );
    assert!(b.stats().denied.load(Ordering::Relaxed) >= 3);
}

#[tokio::test]
async fn retained_and_cleared() {
    let (b, port, _) = broker().await;
    b.publish("sl/GW-1/config", Bytes::from_static(b"v1"), 1, true)
        .await
        .unwrap();
    let (gw1, mut el) = client(port, "gw1", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
    gw1.subscribe("sl/GW-1/#", QoS::AtLeastOnce).await.unwrap();
    let got = received(&mut el, Duration::from_millis(400)).await;
    assert_eq!(got, [("sl/GW-1/config".to_owned(), b"v1".to_vec(), true)]);
    // An empty retained message clears it: a new subscriber gets nothing.
    b.publish("sl/GW-1/config", Bytes::new(), 1, true)
        .await
        .unwrap();
    drop(el);
    let (gw1b, mut el) = client(port, "gw1b", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
    gw1b.subscribe("sl/GW-1/#", QoS::AtLeastOnce).await.unwrap();
    let got = received(&mut el, Duration::from_millis(400)).await;
    assert!(got.iter().all(|m| !m.1.is_empty() || !m.2), "{got:?}");
    assert!(got.iter().all(|m| m.1 != b"v1"));
}

#[tokio::test]
async fn a_deleted_projects_devices_and_messages_go() {
    let (b, port, _) = broker().await;
    // `sl-2` starts like `sl` and isn't it.
    for topic in ["sl/GW-1/config", "sl/GW-9/config", "sl-2/GW-1/config"] {
        b.publish(topic, Bytes::from_static(b"v1"), 1, true)
            .await
            .unwrap();
    }
    let mut o = MqttOptions::new("gw1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_clean_session(false);
    o.set_last_will(LastWill::new(
        "sl/GW-1/status",
        "offline",
        QoS::AtLeastOnce,
        true,
    ));
    let (gw, mut el) = AsyncClient::new(o, 8);
    connect(&mut el).await.unwrap();
    gw.subscribe("sl/GW-1/#", QoS::AtLeastOnce).await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    let (_other, mut other) = client(port, "gw1", "sl-2:GW-1", "ok");
    connect(&mut other).await.unwrap();

    b.forget_project("sl").await.unwrap();

    assert_eq!(b.connected_usernames(), ["sl-2:GW-1"]);
    let st = b.inner.state.lock().unwrap();
    assert_eq!(
        st.retained.keys().collect::<Vec<_>>(),
        ["sl-2/GW-1/config"],
        "the will it left goes too"
    );
    assert!(st.sessions.keys().all(|k| k.starts_with("sl-2:")));
    assert_eq!(st.subs.len(), 0);
    assert_eq!(st.retained_bytes, "sl-2/GW-1/config".len() + 2);
}

#[tokio::test]
async fn will_presence_and_takeover() {
    let (b, port, heard) = broker().await;
    let (watcher, mut wel) = client(port, "ops", "floor-test", "ok");
    connect(&mut wel).await.unwrap();
    watcher
        .subscribe("sl/GW-1/status", QoS::AtLeastOnce)
        .await
        .unwrap();
    let _ = received(&mut wel, Duration::from_millis(200)).await;

    // A device with a will that drops off without DISCONNECT.
    let mut o = MqttOptions::new("gw1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_last_will(LastWill::new(
        "sl/GW-1/status",
        "offline",
        QoS::AtLeastOnce,
        false,
    ));
    let (_gw, mut el) = AsyncClient::new(o, 8);
    connect(&mut el).await.unwrap();
    assert_eq!(
        b.connected_usernames()
            .iter()
            .filter(|u| *u == "sl:GW-1")
            .count(),
        1
    );

    // The same client id again: the first connection goes, presence stays "connected".
    let (_gw2, mut el2) = client(port, "gw1", "sl:GW-1", "ok");
    connect(&mut el2).await.unwrap();
    drop(el);
    let got = received(&mut wel, Duration::from_millis(500)).await;
    assert_eq!(
        got,
        [("sl/GW-1/status".to_owned(), b"offline".to_vec(), false)]
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(b.connected_usernames().contains(&"sl:GW-1".to_owned()));
    assert!(
        !heard
            .disconnected
            .lock()
            .unwrap()
            .contains(&"sl:GW-1".to_owned())
    );
    assert_eq!(
        heard
            .connected
            .lock()
            .unwrap()
            .iter()
            .filter(|u| *u == "sl:GW-1")
            .count(),
        2
    );

    // Gone for real: disconnected.
    drop(el2);
    drop(_gw2);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        heard
            .disconnected
            .lock()
            .unwrap()
            .contains(&"sl:GW-1".to_owned())
    );
    assert!(!b.connected_usernames().contains(&"sl:GW-1".to_owned()));
}

#[tokio::test]
async fn persistent_sessions_keep_qos1_while_offline() {
    let (b, port, _) = broker().await;
    let mut o = MqttOptions::new("gw1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_clean_session(false);
    let (gw, mut el) = AsyncClient::new(o.clone(), 8);
    connect(&mut el).await.unwrap();
    gw.subscribe("sl/GW-1/cmd", QoS::AtLeastOnce).await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    gw.disconnect().await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    drop(el);
    // Sent while it's away.
    b.publish("sl/GW-1/cmd", Bytes::from_static(b"reboot"), 1, false)
        .await
        .unwrap();
    let (_gw, mut el) = AsyncClient::new(o, 8);
    connect(&mut el).await.unwrap();
    let got = received(&mut el, Duration::from_millis(500)).await;
    assert_eq!(got, [("sl/GW-1/cmd".to_owned(), b"reboot".to_vec(), false)]);
}

/// The gateway's PROXY v2 header (from this machine) gives the device's real address.
#[tokio::test]
async fn proxy_header_from_the_gateway_gives_the_device_address() {
    use rumqttc::mqttbytes::v4::{Connect, Login};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (_b, port, heard) = broker().await;
    let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    // PROXY v2, TCP over IPv4, from 203.0.113.5:4242 to 10.0.0.1:8883.
    let mut header = b"\r\n\r\n\0\r\nQUIT\n\x21\x11\x00\x0c".to_vec();
    header.extend_from_slice(&[203, 0, 113, 5, 10, 0, 0, 1]);
    header.extend_from_slice(&4242u16.to_be_bytes());
    header.extend_from_slice(&8883u16.to_be_bytes());
    let mut connect = Connect::new("gw1");
    connect.login = Some(Login::new("sl:GW-1", "ok"));
    let mut buf = bytes::BytesMut::new();
    connect.write(&mut buf).unwrap();
    header.extend_from_slice(&buf);
    tcp.write_all(&header).await.unwrap();
    let mut ack = [0u8; 4];
    tokio::time::timeout(Duration::from_secs(5), tcp.read_exact(&mut ack))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ack, [0x20, 2, 0, 0], "CONNACK accepted");
    let addrs = heard.addresses.lock().unwrap().clone();
    assert_eq!(addrs, [Some("203.0.113.5:4242".parse().unwrap())]);
}

/// The gateway also says at whose address the device connected, and the authenticator hears it.
#[tokio::test]
async fn proxy_header_says_whose_address_it_is() {
    use rumqttc::mqttbytes::v4::{Connect, Login};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (_b, port, _) = broker().await;
    // The first bytes of the answer to `sl:GW-1` behind these fields; nothing when closed.
    let ask = async |fields: &[u8]| {
        let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let mut header = b"\r\n\r\n\0\r\nQUIT\n\x21\x11".to_vec();
        header.extend_from_slice(&(12 + fields.len() as u16).to_be_bytes());
        header.extend_from_slice(&[203, 0, 113, 5, 10, 0, 0, 1, 0x10, 0x92, 0x22, 0xb3]);
        header.extend_from_slice(fields);
        let mut connect = Connect::new("gw1");
        connect.login = Some(Login::new("sl:GW-1", "ok"));
        let mut buf = bytes::BytesMut::new();
        connect.write(&mut buf).unwrap();
        header.extend_from_slice(&buf);
        tcp.write_all(&header).await.unwrap();
        let mut ack = [0u8; 4];
        match tokio::time::timeout(Duration::from_secs(5), tcp.read_exact(&mut ack))
            .await
            .unwrap()
        {
            Ok(_) => ack.to_vec(),
            Err(_) => vec![],
        }
    };
    let (accepted, refused) = ([0x20, 2, 0, 0], [0x20, 2, 0, 5]);
    assert_eq!(ask(b"\x02\x00\x07sl.test\xe0\x00\x02sl").await, accepted);
    assert_eq!(ask(b"\x02\x00\x07wt.test\xe0\x00\x02wt").await, refused);
    // Floor's own address, and fields Floor doesn't know.
    assert_eq!(ask(b"\x02\x00\x0afloor.test").await, accepted);
    assert_eq!(ask(b"\x04\x00\x01x\xe0\x00\x02sl").await, accepted);
    // Cut off: not taken for a connection at Floor's own address.
    assert!(ask(b"\xe0\x00\x09wt").await.is_empty());
    assert!(ask(b"\xe0\x00").await.is_empty());
}

/// Another token naming a device's client id gets a session of its own: it can't close the
/// device's connection, resume its session or read what was queued for it.
#[tokio::test]
async fn a_client_id_is_no_way_into_someone_elses_session() {
    let (b, port, heard) = broker().await;
    let mut o = MqttOptions::new("gw1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_clean_session(false);
    let (gw, mut el) = AsyncClient::new(o.clone(), 8);
    connect(&mut el).await.unwrap();
    gw.subscribe("sl/GW-1/cmd", QoS::AtLeastOnce).await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;

    // Another device, same client id, persistent session asked for.
    let mut other = MqttOptions::new("gw1", "127.0.0.1", port);
    other.set_credentials("sl:GW-2", "ok");
    other.set_clean_session(false);
    let (_x, mut xel) = AsyncClient::new(other, 8);
    connect(&mut xel).await.unwrap();
    let x_spin = spin(xel);

    // The first device is still connected, and still gets its commands.
    b.publish("sl/GW-1/cmd", Bytes::from_static(b"one"), 1, false)
        .await
        .unwrap();
    let got = received(&mut el, Duration::from_millis(400)).await;
    assert_eq!(got, [("sl/GW-1/cmd".to_owned(), b"one".to_vec(), false)]);
    assert!(
        !heard
            .disconnected
            .lock()
            .unwrap()
            .contains(&"sl:GW-1".to_owned())
    );

    // While the device is away, what's queued for it stays its own.
    gw.disconnect().await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    drop(el);
    b.publish("sl/GW-1/cmd", Bytes::from_static(b"two"), 1, false)
        .await
        .unwrap();
    x_spin.abort();
    let mut other = MqttOptions::new("gw1", "127.0.0.1", port);
    other.set_credentials("sl:GW-2", "ok");
    other.set_clean_session(false);
    let (_x, mut xel) = AsyncClient::new(other, 8);
    connect(&mut xel).await.unwrap();
    assert!(
        received(&mut xel, Duration::from_millis(400))
            .await
            .is_empty()
    );
    let (_gw, mut el) = AsyncClient::new(o, 8);
    connect(&mut el).await.unwrap();
    let got = received(&mut el, Duration::from_millis(400)).await;
    assert_eq!(got, [("sl/GW-1/cmd".to_owned(), b"two".to_vec(), false)]);
}

/// Reconnect limits count signed-in clients only; failed sign-ins are limited per address.
#[tokio::test]
async fn reconnect_limits_are_per_signed_in_client() {
    let (_b, port, _) = broker().await;
    // Someone without the token hammering the device's client id doesn't lock it out...
    for _ in 0..17 {
        let (_c, mut el) = client(port, "gw1", "sl:GW-1", "nope");
        assert!(connect(&mut el).await.is_err());
    }
    // ...though from their address it's refused once that has failed too often.
    for _ in 0..Flapping::FAILURES {
        let (_c, mut el) = client(port, "gw1", "sl:GW-1", "nope");
        let _ = connect(&mut el).await;
    }
    let (_c, mut el) = client(port, "gw1", "sl:GW-1", "ok");
    assert!(
        connect(&mut el)
            .await
            .unwrap_err()
            .contains("ServiceUnavailable")
    );
    // The other devices at that address aren't.
    let (_c, mut el) = client(port, "gw2", "sl:GW-2", "ok");
    connect(&mut el).await.unwrap();
}

/// However often a device connects, it's never locked out: each connect is a few seconds away.
#[test]
fn connecting_too_often_slows_down_and_never_locks_out() {
    let c = Comebacks::default();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    for i in 0..15 {
        let next = c.next_at("a", start);
        assert_eq!(
            next,
            Comeback::In {
                wait: Duration::ZERO,
                again: i
            }
        );
    }
    // One after another, as a client that waits to be let in does: every four seconds.
    let mut now = 0;
    for _ in 0..50 {
        let Comeback::In { wait, .. } = c.next_at("a", at(now)) else {
            panic!("refused");
        };
        assert!(wait <= Duration::from_secs(4), "{wait:?}");
        now += wait.as_millis() as u64;
    }
    // Many at once wait, and past a few are refused, which doesn't make the wait longer.
    let refused = (0..100).filter(|_| c.next_at("a", at(now)) == Comeback::Refused);
    assert!(refused.count() > 90);
    assert!(matches!(
        c.next_at("a", at(now + 10_000)),
        Comeback::In { .. }
    ));
    // Someone else isn't slowed, and neither is this one after a quiet minute.
    let fresh = Comeback::In {
        wait: Duration::ZERO,
        again: 0,
    };
    assert_eq!(c.next_at("b", at(now)), fresh);
    assert_eq!(c.next_at("a", at(now + 120_000)), fresh);
}

/// Device SDKs up to 0.3 connect again and again with a token they should renew. Told it's no good
/// any more they get a new one; a device whose token has long to go is just let in.
#[tokio::test]
async fn going_round_with_an_old_token_ends_soon() {
    let (_b, port, _) = broker().await;
    let mut answers = Vec::new();
    for user in ["ends:GW-1", "sl:GW-1"] {
        for _ in 0..5 {
            let (_c, mut el) = client(port, "gw1", user, "ok");
            answers.push(connect(&mut el).await);
        }
    }
    let refused = answers[3].as_ref().unwrap_err();
    assert!(refused.contains("NotAuthorized"), "{refused}");
    assert!(answers[..3].iter().all(Result::is_ok));
    assert!(answers[5..].iter().all(Result::is_ok));
}

/// A client on a slow link that takes longer over one message than its keep-alive isn't silent.
#[tokio::test]
async fn a_message_that_takes_long_is_heard() {
    use tokio::io::AsyncWriteExt;

    let (_b, port, heard) = broker().await;
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let mut out = bytes::BytesMut::new();
    let mut c = rumqttc::mqttbytes::v4::Connect::new("gw1");
    c.keep_alive = 1;
    c.set_login("sl:GW-1", "ok");
    c.write(&mut out).unwrap();
    s.write_all(&out).await.unwrap();
    out.clear();
    rumqttc::mqttbytes::v4::Publish::new("sl/GW-1/events", QoS::AtMostOnce, vec![b'x'; 400])
        .write(&mut out)
        .unwrap();
    // Four seconds for it, with a keep-alive of one.
    for piece in out.chunks(50) {
        s.write_all(piece).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(heard.messages.lock().unwrap().len(), 1);
}

#[test]
fn flapping_counts_and_bans_per_key() {
    let f = Flapping::default();
    for _ in 0..3 {
        assert!(f.hit("a", 3));
    }
    assert!(!f.hit("a", 3));
    assert!(f.banned("a"));
    assert!(!f.banned("b"));
    assert!(f.hit("b", 3));
}

#[test]
fn retained_limits_spare_floord() {
    let cfg = Config {
        max_retained: 4,
        max_retained_bytes: 64,
        max_retained_per_client: 2,
        ..Config::default()
    };
    let mut st = State::default();
    let b = |s: &'static str| Bytes::from_static(s.as_bytes());
    // A client keeps up to its share, and may replace its own.
    assert!(st.keep_retained(&cfg, "sl/A/1", b("x"), 1, Keeper::Client("sl:A")));
    assert!(st.keep_retained(&cfg, "sl/A/2", b("x"), 1, Keeper::Client("sl:A")));
    assert!(!st.keep_retained(&cfg, "sl/A/3", b("x"), 1, Keeper::Client("sl:A")));
    assert!(st.keep_retained(&cfg, "sl/A/1", b("yy"), 1, Keeper::Client("sl:A")));
    // Nobody may pass the byte budget...
    assert!(!st.keep_retained(
        &cfg,
        "sl/B/1",
        Bytes::from(vec![0u8; 60]),
        1,
        Keeper::Client("sl:B")
    ));
    // ...except floord, which also passes the count.
    assert!(st.keep_retained(
        &cfg,
        "sl/B/cfg",
        Bytes::from(vec![0u8; 60]),
        1,
        Keeper::Floor
    ));
    assert!(st.keep_retained(&cfg, "sl/C/cfg", b("z"), 1, Keeper::Floor));
    assert!(st.keep_retained(&cfg, "sl/D/cfg", b("z"), 1, Keeper::Floor));
    assert_eq!(st.retained.len(), 5);
    // Clearing gives the share back.
    st.forget_retained("sl/A/1");
    assert_eq!(st.retained_by.get("sl:A"), Some(&1));
    let total: usize = st
        .retained
        .iter()
        .map(|(t, r)| t.len() + r.payload.len())
        .sum();
    assert_eq!(st.retained_bytes, total);
}

/// One project can't keep so much that another has no room left.
#[test]
fn a_project_keeps_its_part_of_the_retained_messages() {
    let cfg = Config {
        max_retained: 100,
        max_retained_bytes: 1000,
        max_retained_per_project: 3,
        max_retained_bytes_per_project: 100,
        ..Config::default()
    };
    let mut st = State::default();
    let kept = |st: &mut State, topic: &str, bytes: usize, keeper: Keeper| {
        st.keep_retained(&cfg, topic, Bytes::from(vec![1; bytes]), 1, keeper)
    };
    // The backend and the devices of a project share its part.
    assert!(kept(&mut st, "sl/A/1", 1, Keeper::Backend));
    assert!(kept(&mut st, "sl/A/2", 1, Keeper::Client("sl:A")));
    assert!(kept(&mut st, "sl/B/1", 1, Keeper::Client("sl:B")));
    assert!(!kept(&mut st, "sl/A/3", 1, Keeper::Backend));
    assert!(!kept(&mut st, "sl/C/1", 1, Keeper::Client("sl:C")));
    // One it has may be replaced, within the bytes; another project isn't touched.
    assert!(kept(&mut st, "sl/A/1", 60, Keeper::Backend));
    assert!(!kept(&mut st, "sl/A/2", 60, Keeper::Client("sl:A")));
    assert!(kept(&mut st, "slow/A/1", 60, Keeper::Backend));
    // Floor's own go through, and count.
    assert!(kept(&mut st, "sl/C/config", 60, Keeper::Floor));
    assert_eq!(st.retained_in["sl"].0, 4);
    for t in ["sl/A/1", "sl/A/2", "sl/B/1", "sl/C/config"] {
        st.forget_retained(t);
    }
    assert!(!st.retained_in.contains_key("sl"));
    assert_eq!(st.retained_in["slow"], (1, "slow/A/1".len() + 60));
}

#[test]
fn retained_found_by_the_filters_prefix() {
    let cfg = Config::default();
    let mut st = State::default();
    for t in ["sl/A/cfg", "sl/A/x/y", "sl/AB/cfg", "sl/B/cfg", "other"] {
        st.keep_retained(&cfg, t, Bytes::from_static(b"1"), 1, Keeper::Floor);
    }
    let topics = |f: &str| {
        st.retained_for(f)
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
    };
    assert_eq!(topics("sl/A/#"), ["sl/A/cfg", "sl/A/x/y"]);
    assert_eq!(topics("sl/+/cfg"), ["sl/A/cfg", "sl/AB/cfg", "sl/B/cfg"]);
    assert_eq!(topics("sl/B/cfg"), ["sl/B/cfg"]);
    assert_eq!(topics("#").len(), 5);
    assert!(topics("sl/C/#").is_empty());
}

#[test]
fn unreadable_rule_qualifiers_make_the_rule_unreadable() {
    let rule = |v: serde_json::Value| Rule::from_json(&v);
    let base = |extra: serde_json::Value| {
        let mut v =
            serde_json::json!({ "permission": "deny", "action": "publish", "topic": "sl/#" });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    assert!(rule(base(serde_json::json!({}))).is_some());
    assert_eq!(
        rule(base(serde_json::json!({ "qos": [0, 1] })))
            .unwrap()
            .qos,
        Some(vec![0, 1])
    );
    // 256 isn't QoS 0, and "yes" isn't a retain flag: no rule, rather than a looser one.
    assert!(rule(base(serde_json::json!({ "qos": 256 }))).is_none());
    assert!(rule(base(serde_json::json!({ "qos": [1, "x"] }))).is_none());
    assert!(rule(base(serde_json::json!({ "retain": "yes" }))).is_none());
}

/// One device holds only so many connections at once; its own client id again is a takeover.
#[tokio::test]
async fn connections_per_username_are_capped() {
    let (_b, port, _) = broker_with(Config {
        max_per_username: 2,
        ..Config::default()
    })
    .await;
    let (_a, mut ael) = client(port, "a", "sl:GW-1", "ok");
    connect(&mut ael).await.unwrap();
    let _a = spin(ael);
    let (_b2, mut bel) = client(port, "b", "sl:GW-1", "ok");
    connect(&mut bel).await.unwrap();
    let _b2 = spin(bel);
    let (_c, mut cel) = client(port, "c", "sl:GW-1", "ok");
    assert!(
        connect(&mut cel)
            .await
            .unwrap_err()
            .contains("ServiceUnavailable")
    );
    // A takeover of "a" is fine, and another device isn't affected.
    let (_a2, mut a2el) = client(port, "a", "sl:GW-1", "ok");
    connect(&mut a2el).await.unwrap();
    let (_o, mut oel) = client(port, "c", "sl:GW-2", "ok");
    connect(&mut oel).await.unwrap();
}

/// What waits for an offline device is bounded in bytes: the oldest go first.
#[tokio::test]
async fn offline_queues_are_bounded_in_bytes() {
    let (b, port, _) = broker_with(Config {
        max_queued_bytes: 100,
        ..Config::default()
    })
    .await;
    let mut o = MqttOptions::new("gw1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_clean_session(false);
    let (gw, mut el) = AsyncClient::new(o.clone(), 8);
    connect(&mut el).await.unwrap();
    gw.subscribe("sl/GW-1/cmd", QoS::AtLeastOnce).await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    gw.disconnect().await.unwrap();
    let _ = received(&mut el, Duration::from_millis(200)).await;
    drop(el);
    for n in 1..=3u8 {
        b.publish("sl/GW-1/cmd", Bytes::from(vec![b'0' + n; 50]), 1, false)
            .await
            .unwrap();
    }
    let (_gw, mut el) = AsyncClient::new(o, 8);
    connect(&mut el).await.unwrap();
    let got = received(&mut el, Duration::from_millis(500)).await;
    assert_eq!(got, [("sl/GW-1/cmd".to_owned(), vec![b'3'; 50], false)]);
}

/// With the gateway not sending PROXY headers, a local client can't claim an address.
#[tokio::test]
async fn proxy_headers_ignored_when_not_expected() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (_b, port, heard) = broker_with(Config {
        proxy_protocol: false,
        ..Config::default()
    })
    .await;
    let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let mut header = b"\r\n\r\n\0\r\nQUIT\n\x21\x11\x00\x0c".to_vec();
    header.extend_from_slice(&[203, 0, 113, 5, 10, 0, 0, 1, 0x10, 0x92, 0x22, 0xb3]);
    tcp.write_all(&header).await.unwrap();
    let mut buf = [0u8; 4];
    let n = tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut buf))
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(n, 0, "closed: not MQTT");
    assert!(heard.addresses.lock().unwrap().is_empty());
}

/// The packets that come in within `wait`: acknowledged packet ids, and whether a ping was
/// answered.
async fn acks(el: &mut EventLoop, wait: Duration) -> (Vec<u16>, bool) {
    let (mut ids, mut pinged) = (Vec::new(), false);
    let end = tokio::time::Instant::now() + wait;
    while let Ok(Ok(ev)) = tokio::time::timeout_at(end, el.poll()).await {
        match ev {
            Event::Incoming(Packet::PubAck(a)) => ids.push(a.pkid),
            Event::Incoming(Packet::PingResp) => pinged = true,
            _ => {}
        }
    }
    (ids, pinged)
}

#[tokio::test]
async fn a_taken_message_is_acknowledged_once_its_safe_and_in_order() {
    let (safe, wait) = tokio::sync::watch::channel(false);
    let take: TakeHook = Arc::new(move |m: &Message| {
        let mut wait = wait.clone();
        m.topic.ends_with("/telemetry").then(|| Taking {
            units: 1,
            done: Box::pin(async move { wait.wait_for(|safe| *safe).await.is_ok() }),
        })
    });
    let (_b, port, heard) = broker_taking(Config::default(), Some(take)).await;
    let mut o = MqttOptions::new("gw", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_keep_alive(Duration::from_secs(1));
    let (c, mut el) = AsyncClient::new(o, 32);
    connect(&mut el).await.unwrap();
    for (topic, body) in [("telemetry", "{}"), ("events", "{}"), ("telemetry", "{}")] {
        c.publish(format!("sl/GW-1/{topic}"), QoS::AtLeastOnce, false, body)
            .await
            .unwrap();
    }
    // Not safe yet: nothing is acknowledged, not even the event behind it, but floord and its
    // subscribers have heard all three, and pings are answered.
    let (ids, pinged) = acks(&mut el, Duration::from_millis(1500)).await;
    assert_eq!(ids, Vec::<u16>::new());
    assert!(pinged);
    assert_eq!(heard.messages.lock().unwrap().len(), 3);
    safe.send(true).unwrap();
    let (ids, _) = acks(&mut el, Duration::from_millis(300)).await;
    assert_eq!(ids, vec![1, 2, 3]);
    // With nothing being taken, the next is acknowledged at once.
    c.publish("sl/GW-1/events", QoS::AtLeastOnce, false, "{}")
        .await
        .unwrap();
    let (ids, _) = acks(&mut el, Duration::from_millis(300)).await;
    assert_eq!(ids, vec![4]);
}

#[tokio::test]
async fn what_floord_cant_take_isnt_acknowledged() {
    let take: TakeHook = Arc::new(|_m: &Message| {
        Some(Taking {
            units: 1,
            done: Box::pin(async { false }),
        })
    });
    let (_b, port, _) = broker_taking(Config::default(), Some(take)).await;
    let (c, mut el) = client(port, "gw", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
    c.publish("sl/GW-1/telemetry", QoS::AtLeastOnce, false, "{}")
        .await
        .unwrap();
    // The connection closes instead, so the client keeps the message and sends it again.
    let end = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        match tokio::time::timeout_at(end, el.poll()).await.unwrap() {
            Ok(Event::Incoming(Packet::PubAck(_))) => panic!("acknowledged"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
}

#[tokio::test]
async fn a_backlog_is_slowed_and_bounded() {
    let config = Config {
        take_rate: 100,
        take_burst: 100,
        max_taking: 2,
        ..Config::default()
    };
    // 50 readings a message, taken at once.
    let take: TakeHook = Arc::new(|_m: &Message| {
        Some(Taking {
            units: 50,
            done: Box::pin(async { true }),
        })
    });
    let (_b, port, heard) = broker_taking(config, Some(take)).await;
    let (c, mut el) = client(port, "gw", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
    for _ in 0..6 {
        c.publish("sl/GW-1/telemetry/batch", QoS::AtLeastOnce, false, "[]")
            .await
            .unwrap();
    }
    // Two fit the burst; the rest are paid off at 100 a second. Nothing is dropped, and no
    // more than two wait at once: the rest isn't read yet.
    let (ids, _) = acks(&mut el, Duration::from_millis(250)).await;
    assert_eq!(ids, vec![1, 2]);
    assert!(heard.messages.lock().unwrap().len() <= 4);
    let (ids, _) = acks(&mut el, Duration::from_millis(2300)).await;
    assert_eq!(ids, vec![3, 4, 5, 6]);
}

/// An acknowledgment means floord has it, so a client past its rate waits instead of losing
/// messages it was told had arrived.
#[tokio::test]
async fn past_its_rate_a_client_waits_and_loses_nothing_acknowledged() {
    let config = Config {
        publish_rate: 100,
        publish_burst: 20,
        ..Config::default()
    };
    let (b, port, heard) = broker_with(config).await;
    let mut o = MqttOptions::new("gw", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", "ok");
    o.set_keep_alive(Duration::from_secs(1));
    let (c, mut el) = AsyncClient::new(o, 400);
    connect(&mut el).await.unwrap();
    let began = std::time::Instant::now();
    for i in 0..170 {
        let qos = [QoS::AtLeastOnce, QoS::ExactlyOnce][i % 2];
        c.publish("sl/GW-1/events", qos, false, i.to_string())
            .await
            .unwrap();
    }
    let all = || heard.messages.lock().unwrap().len();
    let (mut acked, mut pinged) = (0, false);
    while all() < 170 || acked < 170 {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{} arrived, {acked} acknowledged",
            all()
        );
        match tokio::time::timeout(Duration::from_secs(5), el.poll()).await {
            Ok(Ok(Event::Incoming(Packet::PubAck(_) | Packet::PubComp(_)))) => acked += 1,
            Ok(Ok(Event::Incoming(Packet::PingResp))) => pinged = true,
            Ok(Ok(_)) => {}
            e => panic!("{} arrived, {acked} acknowledged: {e:?}", all()),
        }
    }
    // 150 past the burst, at 100 a second.
    assert!(began.elapsed() >= Duration::from_millis(1400));
    assert!(pinged, "pings are answered meanwhile");
    let got: Vec<String> = heard
        .messages
        .lock()
        .unwrap()
        .iter()
        .map(|(_, p)| String::from_utf8(p.clone()).unwrap())
        .collect();
    assert_eq!(got, (0..170).map(|i| i.to_string()).collect::<Vec<_>>());
    assert_eq!(b.stats().dropped.load(Ordering::Relaxed), 0);

    // QoS 0, which nobody acknowledges, is dropped, and floord hears of both.
    for _ in 0..200 {
        c.publish("sl/GW-1/health", QoS::AtMostOnce, false, "{}")
            .await
            .unwrap();
    }
    c.disconnect().await.unwrap();
    while el.poll().await.is_ok() {}
    for _ in 0..100 {
        if !heard.disconnected.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let dropped = b.stats().dropped.load(Ordering::Relaxed);
    assert!(dropped > 100, "{dropped}");
    let told = heard.too_fast.lock().unwrap();
    assert!(told.iter().all(|(u, _)| u == "sl:GW-1"));
    let slowed: u32 = told.iter().map(|(_, n)| n.slowed).sum();
    let lost: u32 = told.iter().map(|(_, n)| n.dropped).sum();
    assert!((100..=150).contains(&slowed), "{slowed}");
    assert_eq!(u64::from(lost), dropped);
}

#[tokio::test]
async fn floords_own_trouble_isnt_held_against_an_address() {
    let (_b, port, _) = broker().await;
    // More than an address may fail in a minute, were it the devices' fault.
    for i in 0..40 {
        let (_c, mut el) = client(port, &format!("gw{i}"), &format!("away:GW-{i}"), "ok");
        assert!(
            connect(&mut el)
                .await
                .unwrap_err()
                .contains("ServiceUnavailable")
        );
    }
    let (_c, mut el) = client(port, "gw", "sl:GW-1", "ok");
    connect(&mut el).await.unwrap();
}
