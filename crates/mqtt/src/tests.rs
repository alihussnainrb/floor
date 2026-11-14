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
    ) -> AuthFuture {
        let username = username.map(str::to_owned);
        let ok = password == Some(b"ok".as_slice());
        Box::pin(async move {
            let username = username.ok_or(Refused::NotAuthorized)?;
            if !ok {
                return Err(Refused::BadCredentials);
            }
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
                expires_at: None,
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
}

async fn broker() -> (Broker, u16, Arc<Heard>) {
    let heard = Arc::new(Heard::default());
    let (h1, h2, h3) = (heard.clone(), heard.clone(), heard.clone());
    let hooks = Hooks {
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
    };
    let b = Broker::new(Config::default(), Arc::new(TestAuth), hooks, None);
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
