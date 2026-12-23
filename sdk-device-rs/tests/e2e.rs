//! End-to-end tests against a running Floor. They're ignored by default:
//!
//! ```sh
//! FLOOR_E2E_TOKEN=flp_… FLOOR_E2E_PROJECT=<slug> \
//!   cargo test -p usefloor-device --test e2e -- --ignored --test-threads 1
//! ```
//!
//! `FLOOR_E2E_URL` defaults to `http://127.0.0.1:8080` (MQTT on 1883 of the same host). To have
//! the devices use another address, the project's own, set `FLOOR_E2E_DEVICE_URL`
//! (`https://sac.localhost:8443`), with its certificate in the file `FLOOR_E2E_CA` when that's
//! self-signed. The
//! token needs write access to the project's devices. The tests make claim codes, devices and
//! a small device type (`sdk-e2e`), and revoke and delete their devices afterwards.

use std::time::Duration;

use floor_device::{Config, Device, DeviceKey, Error, Event, Gateway, Outbox, Status};
use serde_json::{Value, json};

#[derive(Clone)]
struct Floor {
    url: String,
    /// Where devices find Floor.
    device_url: String,
    ca: Option<String>,
    project: String,
    http: reqwest::Client,
    token: String,
}

impl Floor {
    fn from_env() -> Self {
        let url = std::env::var("FLOOR_E2E_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".into());
        Self {
            device_url: std::env::var("FLOOR_E2E_DEVICE_URL").unwrap_or_else(|_| url.clone()),
            ca: std::env::var("FLOOR_E2E_CA")
                .ok()
                .map(|path| std::fs::read_to_string(path).expect("FLOOR_E2E_CA")),
            url,
            project: std::env::var("FLOOR_E2E_PROJECT").unwrap_or_else(|_| "sac".into()),
            http: reqwest::Client::new(),
            token: std::env::var("FLOOR_E2E_TOKEN")
                .expect("set FLOOR_E2E_TOKEN to an operator token with write access to devices"),
        }
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        let mut req = self
            .http
            .request(
                method.clone(),
                format!("{}/v1/projects/{}{path}", self.url, self.project),
            )
            .bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.unwrap();
        let status = res.status();
        let text = res.text().await.unwrap();
        assert!(status.is_success(), "{method} {path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    fn device(&self, hw: &str) -> Config {
        let config = Config::new(&self.device_url, &self.project, hw);
        match &self.ca {
            Some(pem) => config.root_certificate(pem),
            None => config,
        }
    }

    async fn get(&self, path: &str) -> Value {
        self.call(reqwest::Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }

    /// The device type that makes Floor store `temp_c` and `lamps_on`.
    async fn ensure_type(&self) {
        let exists = self
            .http
            .get(format!(
                "{}/v1/projects/{}/device-types/sdk-e2e",
                self.url, self.project
            ))
            .bearer_auth(&self.token)
            .send()
            .await
            .unwrap()
            .status()
            .is_success();
        if !exists {
            let source = "name = \"SDK end-to-end test\"\nversion = 1\n\n[telemetry.temp_c]\nunit = \"°C\"\ntype = \"float\"\n\n[telemetry.lamps_on]\ntype = \"int\"\n";
            self.call(
                reqwest::Method::PUT,
                "/device-types/sdk-e2e",
                Some(json!({ "source": source })),
            )
            .await;
        }
    }

    async fn claim_code(&self) -> String {
        let made = self
            .post(
                "/claim-codes",
                json!({ "count": 1, "label": "Rust SDK end-to-end test", "auto_approve": true, "expires_in_days": 1 }),
            )
            .await;
        made["codes"][0].as_str().unwrap().to_owned()
    }

    async fn command(&self, hw: &str, name: &str, args: Value) -> String {
        // Floor knows the device is online a moment after the device knows it's connected.
        for _ in 0..40 {
            let res = self
                .http
                .post(format!(
                    "{}/v1/projects/{}/devices/{hw}/commands",
                    self.url, self.project
                ))
                .bearer_auth(&self.token)
                .json(&json!({ "name": name, "args": args, "timeout_secs": 20 }))
                .send()
                .await
                .unwrap();
            let status = res.status();
            let text = res.text().await.unwrap();
            if status == reqwest::StatusCode::CONFLICT && text.contains("offline") {
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            assert!(status.is_success(), "command {name}: {status} {text}");
            let cmd: Value = serde_json::from_str(&text).unwrap();
            return cmd["id"].as_str().unwrap().to_owned();
        }
        panic!("Floor never saw {hw} online");
    }

    /// Wait until Floor has the command answered.
    async fn command_status(&self, hw: &str, id: &str) -> Value {
        for _ in 0..40 {
            let list = self.get(&format!("/devices/{hw}/commands")).await;
            if let Some(c) = list.as_array().unwrap().iter().find(|c| c["id"] == id)
                && c["status"] != "sent"
            {
                return c.clone();
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("command {id} was never answered");
    }

    async fn remove(&self, device_id: &str) {
        let _ = self
            .http
            .post(format!(
                "{}/v1/projects/{}/devices/{device_id}/revoke",
                self.url, self.project
            ))
            .bearer_auth(&self.token)
            .json(&json!({}))
            .send()
            .await;
        let _ = self
            .http
            .delete(format!(
                "{}/v1/projects/{}/devices/{device_id}",
                self.url, self.project
            ))
            .bearer_auth(&self.token)
            .send()
            .await;
    }
}

fn hardware_id(what: &str) -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    format!("SDK-RS-{what}-{n}")
}

/// The next event that `want` picks, within 15 seconds.
async fn expect<T>(
    conn: &mut floor_device::Connection,
    what: &str,
    mut want: impl FnMut(Event) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let ev = tokio::time::timeout_at(deadline, conn.next())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .unwrap_or_else(|| panic!("the connection stopped waiting for {what}"));
        if let Some(t) = want(ev) {
            return t;
        }
    }
}

async fn expect_child<T>(
    gw: &mut Gateway,
    what: &str,
    mut want: impl FnMut(&str, Event) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let (hw, ev) = tokio::time::timeout_at(deadline, gw.next())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .unwrap();
        if let Some(t) = want(&hw, ev) {
            return t;
        }
    }
}

#[tokio::test]
#[ignore = "needs a running Floor: see the file's header"]
async fn device_claims_connects_publishes_and_answers() {
    let floor = Floor::from_env();
    floor.ensure_type().await;
    let hw = hardware_id("E2E");
    let config = floor
        .device(&hw)
        .claim_code(floor.claim_code().await)
        .kind("sdk-e2e")
        .firmware_version("rs-e2e-0.1.0");
    let device = Device::new(config, DeviceKey::generate().unwrap()).unwrap();

    // Claim with an auto-approve code: let in at once.
    let claim = device.claim().await.unwrap();
    assert_eq!(claim.status, Status::Active);
    assert_eq!(claim.key_fingerprint.len(), 95);
    // Claiming again with the same key is harmless.
    assert_eq!(device.claim().await.unwrap().device_id, claim.device_id);

    let f = floor.clone();
    let result = async move {
        let floor = f;
        let token = device.token().await.unwrap();
        assert_eq!(token.mqtt_username, format!("{}:{hw}", floor.project));
        assert_eq!(token.mqtt_topics, format!("{}/{hw}/#", floor.project));
        assert_eq!(token.expires_in, 3600);

        let mut conn = device.connect().await.unwrap();
        expect(&mut conn, "Connected", |e| {
            matches!(e, Event::Connected).then_some(())
        })
        .await;
        assert!(conn.access_token().is_some());

        conn.telemetry(&json!({ "temp_c": 23.5, "lamps_on": 2 }))
            .await
            .unwrap();
        conn.health(&json!({ "uptime_s": 1, "rssi_dbm": -60 }))
            .await
            .unwrap();

        // New settings arrive and are reported back.
        floor
            .call(
                reqwest::Method::PATCH,
                &format!("/devices/{hw}/config"),
                Some(json!({ "set": { "telemetry_interval_s": 15 } })),
            )
            .await;
        let desired = expect(&mut conn, "Config", |e| match e {
            Event::Config(d) => Some(d),
            _ => None,
        })
        .await;
        assert_eq!(desired.config["telemetry_interval_s"], 15);
        desired.report_applied().await.unwrap();

        // A command arrives and is answered.
        let id = floor
            .command(&hw, "relay.set", json!({ "switch": 3, "on": true }))
            .await;
        let cmd = expect(&mut conn, "Command", |e| match e {
            Event::Command(c) => Some(c),
            _ => None,
        })
        .await;
        assert_eq!(cmd.id, id);
        assert_eq!(cmd.name, "relay.set");
        assert_eq!(cmd.args["switch"], 3);
        cmd.ack(json!({ "switch": 3, "state": "on" }))
            .await
            .unwrap();

        let answered = floor.command_status(&hw, &id).await;
        assert_eq!(answered["status"], "acked", "{answered}");
        assert_eq!(answered["result"]["state"], "on");

        // And one that fails.
        let id = floor.command(&hw, "reboot", json!(null)).await;
        let cmd = expect(&mut conn, "Command", |e| match e {
            Event::Command(c) => Some(c),
            _ => None,
        })
        .await;
        cmd.fail("not now").await.unwrap();
        let answered = floor.command_status(&hw, &id).await;
        assert_eq!(answered["status"], "failed");
        assert_eq!(answered["error"], "not now");

        // Floor has the settings in sync and the readings stored.
        let config = floor.get(&format!("/devices/{hw}/config")).await;
        assert_eq!(config["reported"]["telemetry_interval_s"], 15, "{config}");
        let mut stored = false;
        for _ in 0..20 {
            let q = floor
                .post(
                    "/telemetry/query",
                    json!({ "field": "temp_c", "agg": "count", "devices": [hw], "range": "1h" }),
                )
                .await;
            if q["groups"].as_array().is_some_and(|g| !g.is_empty()) {
                stored = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert!(stored, "Floor didn't store the telemetry");
        conn.close().await;
    };
    let outcome = tokio::spawn(result).await;
    floor.remove(&claim.device_id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

#[tokio::test]
#[ignore = "needs a running Floor: see the file's header"]
async fn gateway_speaks_for_children_through_approval_and_revocation() {
    let floor = Floor::from_env();
    let dir = std::env::temp_dir().join(format!("floor-gw-e2e-{}", std::process::id()));
    let mut gw = Gateway::new(&dir);
    let a = hardware_id("NODE-A");
    let b = hardware_id("NODE-B");

    // A has an auto-approve code; B has none, so it waits for an operator.
    let claim_a = gw
        .add(
            floor
                .device(&a)
                .claim_code(floor.claim_code().await)
                .kind("sdk-e2e"),
        )
        .await
        .unwrap();
    let claim_b = gw
        .add(
            floor
                .device(&b)
                .kind("sdk-e2e")
                .approval_retry(Duration::from_secs(1)),
        )
        .await
        .unwrap();
    assert_eq!(claim_a.status, Status::Active);
    assert_eq!(claim_b.status, Status::Pending);
    // Its token is refused until it's let in.
    assert!(matches!(
        gw.device(&b).unwrap().token().await,
        Err(Error::Pending)
    ));

    let (a2, b2) = (a.clone(), b.clone());
    let ids = (claim_a.device_id.clone(), claim_b.device_id.clone());
    let f = floor.clone();
    let test = async move {
        let floor = f;
        let mut a_up = false;
        let mut b_waiting = false;
        while !(a_up && b_waiting) {
            expect_child(&mut gw, "A connected and B waiting", |hw, e| {
                match e {
                    Event::Connected if hw == a2 => a_up = true,
                    Event::Waiting if hw == b2 => b_waiting = true,
                    _ => {}
                }
                Some(())
            })
            .await;
        }

        // An operator lets B in; it connects by itself.
        floor
            .post(&format!("/devices/{}/approve", ids.1), json!({}))
            .await;
        expect_child(&mut gw, "B connected", |hw, e| {
            (hw == b2 && matches!(e, Event::Connected)).then_some(())
        })
        .await;

        // Each child gets its own commands, and the gateway answers as that child.
        let id_b = floor
            .command(&b2, "relay.set", json!({ "switch": 2 }))
            .await;
        let id_a = floor
            .command(&a2, "relay.set", json!({ "switch": 1 }))
            .await;
        let mut seen = 0;
        while seen < 2 {
            let (hw, cmd) = expect_child(&mut gw, "commands", |hw, e| match e {
                Event::Command(c) => Some((hw.to_owned(), c)),
                _ => None,
            })
            .await;
            let expected = if hw == a2 { &id_a } else { &id_b };
            assert_eq!(&cmd.id, expected, "{hw} got another child's command");
            cmd.ack(json!({ "relayed_to": hw })).await.unwrap();
            seen += 1;
        }
        assert_eq!(
            floor.command_status(&a2, &id_a).await["result"]["relayed_to"],
            a2
        );
        assert_eq!(
            floor.command_status(&b2, &id_b).await["result"]["relayed_to"],
            b2
        );
        gw.publisher(&a2)
            .unwrap()
            .telemetry(&json!({ "temp_c": 19.0 }))
            .await
            .unwrap();

        // Revoking A disconnects it, and the gateway stops speaking for it.
        floor
            .post(&format!("/devices/{}/revoke", ids.0), json!({}))
            .await;
        expect_child(&mut gw, "A revoked", |hw, e| {
            (hw == a2 && matches!(e, Event::Revoked)).then_some(())
        })
        .await;
        assert!(gw.publisher(&b2).unwrap().is_connected());
        gw.close().await;
    };
    let outcome = tokio::spawn(test).await;
    floor.remove(&claim_a.device_id).await;
    floor.remove(&claim_b.device_id).await;
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

/// How many `temp_c` readings Floor stored for `hw` in the last hour.
async fn stored_count(floor: &Floor, hw: &str) -> f64 {
    let q = floor
        .post(
            "/telemetry/query",
            json!({ "field": "temp_c", "agg": "count", "devices": [hw], "range": "1h" }),
        )
        .await;
    q["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["points"].as_array().cloned().unwrap_or_default())
        .map(|p| p[1].as_f64().unwrap_or(0.0))
        .sum()
}

/// Readings taken while Floor can't be reached wait in the spool file, survive a restart of the
/// device, and reach Floor in a batch, each at the time it was taken.
#[tokio::test]
#[ignore = "needs a running Floor: see the file's header"]
async fn offline_readings_reach_floor_in_a_batch() {
    let floor = Floor::from_env();
    floor.ensure_type().await;
    let hw = hardware_id("OUTBOX");
    let dir = std::env::temp_dir().join(format!("floor-e2e-{hw}"));
    let spool = dir.join("outbox.spool");
    let key = DeviceKey::generate().unwrap();
    let config = floor
        .device(&hw)
        .claim_code(floor.claim_code().await)
        .kind("sdk-e2e")
        .outbox(Outbox::new().spool(&spool).batch_size(2));

    // No broker on this port: the device can't connect, so readings wait.
    let offline = Device::new(config.clone().mqtt("mqtt://127.0.0.1:1"), key.clone()).unwrap();
    let claim = offline.claim().await.unwrap();
    let f = floor.clone();
    let result = async move {
        let floor = f;
        let conn = offline.connect().await.unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        for (i, t) in [20.0, 20.5, 21.0, 21.5, 22.0].iter().enumerate() {
            conn.telemetry(&json!({ "temp_c": t, "ts": now - 600 + i as i64 * 60 }))
                .await
                .unwrap();
        }
        let stats = conn.publisher().outbox().unwrap();
        assert_eq!(stats.queued, 5);
        // The device restarts: the spool keeps the readings.
        conn.close().await;
        assert!(spool.exists());

        let device = Device::new(config, key).unwrap();
        let mut conn = device.connect().await.unwrap();
        expect(&mut conn, "Connected", |e| {
            matches!(e, Event::Connected).then_some(())
        })
        .await;
        assert_eq!(conn.publisher().outbox().unwrap().queued, 5);
        let mut stored = 0.0;
        for _ in 0..60 {
            stored = stored_count(&floor, &hw).await;
            if stored >= 5.0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(stored, 5.0, "Floor should have stored all five readings");
        let stats = conn.publisher().outbox().unwrap();
        assert_eq!((stats.queued, stats.sent), (0, 5), "{stats:?}");

        // A batch while connected goes straight through the outbox too.
        conn.publisher()
            // Each with its own time: Floor keeps one point per field and time.
            .telemetry_batch(&[
                json!({ "temp_c": 1.0, "ts": now - 30 }),
                json!({ "temp_c": 2.0, "ts": now - 20 }),
            ])
            .await
            .unwrap();
        for _ in 0..60 {
            stored = stored_count(&floor, &hw).await;
            if stored >= 7.0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(stored, 7.0);
        conn.close().await;
    };
    let outcome = tokio::spawn(result).await;
    floor.remove(&claim.device_id).await;
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

/// MQTT over WebSocket, as for networks that only let HTTPS out.
#[tokio::test]
#[ignore = "needs a running Floor: see the file's header"]
async fn device_connects_over_websocket() {
    let floor = Floor::from_env();
    let hw = hardware_id("WS");
    let ws = floor.device_url.replacen("http", "ws", 1) + "/mqtt";
    let device = Device::new(
        floor
            .device(&hw)
            .claim_code(floor.claim_code().await)
            .mqtt(ws),
        DeviceKey::generate().unwrap(),
    )
    .unwrap();
    let claim = device.claim().await.unwrap();
    let f = floor.clone();
    let result = async move {
        let floor = f;
        let mut conn = device.connect().await.unwrap();
        expect(&mut conn, "Connected", |e| {
            matches!(e, Event::Connected).then_some(())
        })
        .await;
        let id = floor.command(&hw, "ping", json!(null)).await;
        let cmd = expect(&mut conn, "Command", |e| match e {
            Event::Command(c) => Some(c),
            _ => None,
        })
        .await;
        cmd.ack(json!("pong")).await.unwrap();
        assert_eq!(floor.command_status(&hw, &id).await["status"], "acked");
        conn.close().await;
    };
    let outcome = tokio::spawn(result).await;
    floor.remove(&claim.device_id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

/// Floor Connect: a person opens a session, the device answers the ring with its shell, and
/// what the shell prints reaches the person. Needs the `connect` feature.
#[cfg(feature = "connect")]
#[tokio::test]
#[ignore = "needs a running Floor: see the file's header"]
async fn connect_answers_a_ring_with_a_shell() {
    use floor_device::{ConnectEvent, ConnectPolicy};
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let floor = Floor::from_env();
    // A person on the project's team: only people may open sessions (not admin or AI tokens).
    let org = floor.get("").await["org"].clone();
    let email = format!("{}@example.com", hardware_id("PERSON").to_lowercase());
    let made = floor
        .http
        .post(format!("{}/v1/admin/users", floor.url))
        .bearer_auth(&floor.token)
        .json(
            &json!({ "email": email, "name": "Connect E2E", "org": org, "team_role": "owner",
                       "password": "correct horse battery staple" }),
        )
        .send()
        .await
        .unwrap();
    let status = made.status();
    assert!(
        status.is_success(),
        "making a person: {status} {}",
        made.text().await.unwrap()
    );
    let login: Value = floor
        .http
        .post(format!("{}/v1/auth/login", floor.url))
        .json(&json!({ "email": email, "password": "correct horse battery staple" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let person = login["token"].as_str().expect("a session token").to_owned();

    let hw = hardware_id("CONNECT");
    let device = Device::new(
        floor
            .device(&hw)
            .claim_code(floor.claim_code().await)
            .connect(
                ConnectPolicy::shell("/bin/sh")
                    .args(["-c", "echo hello-from-$FLOOR_SESSION_NAME; sleep 1"])
                    .env("FLOOR_SESSION_NAME", "device"),
            ),
        DeviceKey::generate().unwrap(),
    )
    .unwrap();
    let claim = device.claim().await.unwrap();
    let f = floor.clone();
    let result = async move {
        let floor = f;
        let mut conn = device.connect().await.unwrap();
        expect(&mut conn, "Connected", |e| {
            matches!(e, Event::Connected).then_some(())
        })
        .await;
        // Presence lands a moment after the connect.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let started: Value = floor
            .http
            .post(format!(
                "{}/v1/projects/{}/devices/{hw}/connect",
                floor.url, floor.project
            ))
            .bearer_auth(&person)
            .json(&json!({ "kind": "shell", "cols": 80, "rows": 24 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let path = started["path"]
            .as_str()
            .unwrap_or_else(|| panic!("{started}"));
        let ws = format!("{}{path}", floor.url.replacen("http", "ws", 1));
        let (mut client, _) = tokio_tungstenite::connect_async(ws).await.unwrap();
        let session = expect(&mut conn, "Connect started", |e| match e {
            Event::Connect(ConnectEvent::Started { session }) => Some(session),
            _ => None,
        })
        .await;
        assert_eq!(session, started["session"].as_str().unwrap());
        let mut seen = String::new();
        let mut exited = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while let Ok(Some(Ok(m))) = tokio::time::timeout_at(deadline, client.next()).await {
            match m {
                Message::Binary(b) => seen.push_str(&String::from_utf8_lossy(&b)),
                Message::Text(t) if t.contains("\"exit\"") => {
                    exited = true;
                    break;
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        assert!(seen.contains("hello-from-device"), "{seen:?}");
        assert!(exited, "the device should say the shell exited");
        let ended = expect(&mut conn, "Connect ended", |e| match e {
            Event::Connect(ConnectEvent::Ended { reason, .. }) => Some(reason),
            _ => None,
        })
        .await;
        assert!(ended.contains("exited"), "{ended}");
        conn.close().await;
    };
    let outcome = tokio::spawn(result).await;
    floor.remove(&claim.device_id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
