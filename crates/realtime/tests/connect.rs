//! Floor Connect against a real Postgres (`DATABASE_URL`), Floor's own broker and a device that
//! answers as the device SDK does: it runs what it's asked with `sh`, and its "shell" says what
//! was typed back. (The SDK's own side is tested in `sdk-device-rs/src/connect.rs`.)

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::ai_tools::ThroughMcp;
use floor_identity::{AdminToken, IdentityState, keys};
use floor_realtime::RealtimeState;
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::io::AsyncWriteExt;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use uuid::Uuid;

const ISSUER: &str = "http://floor.test";
const RUN: &str = "/v1/projects/sl/devices/GW-1/connect/run";
const SETTINGS: &str = "/v1/projects/sl/connect/settings";

/// A project `sl` of a team, with a device GW-1, behind a floord on a port of its own.
struct World {
    db: PgPool,
    app: Router,
    base: String,
    mqtt_port: u16,
    ident: IdentityState,
    device: Uuid,
    /// Its team's owner.
    owner: Uuid,
}

impl World {
    async fn new(db: PgPool) -> Self {
        let secrets =
            SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
        let ident = IdentityState::new(
            db.clone(),
            AdminToken::new("test-admin-token-test-admin-token-0000"),
            secrets,
            ISSUER,
        );
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: "sl".into(),
                name: "Street Lights".into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
        let device = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key, claimed_at)
             SELECT $1, id, 'GW-1', 'active', $2, now() - interval '1 hour'
               FROM core.projects WHERE slug = 'sl'",
        )
        .bind(device)
        .bind(vec![4u8; 65])
        .execute(&db)
        .await
        .unwrap();
        let team = Uuid::now_v7();
        sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, 'team', 'Team')")
            .bind(team)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("UPDATE core.projects SET org_id = $1")
            .bind(team)
            .execute(&db)
            .await
            .unwrap();
        let owner = person(&db, "Maya", "owner").await;

        let mut state = RealtimeState::new(ident.clone());
        state.connect = Arc::new(floor_realtime::connect::Sessions::rechecked_every(
            Duration::from_millis(200),
        ));
        let broker = floor_mqtt::Broker::new(
            floor_mqtt::Config::default(),
            Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
            floor_realtime::hooks(&state),
            Some(db.clone()),
        );
        broker.start().await.unwrap();
        let mqtt = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mqtt_port = mqtt.local_addr().unwrap().port();
        let b = broker.clone();
        tokio::spawn(async move { b.serve(mqtt).await });
        state.spawn_bridge(broker);

        let app = Router::new().nest(
            "/v1",
            floor_realtime::connect::project_router(state.clone())
                .layer(axum::middleware::from_fn_with_state(
                    ident.clone(),
                    floor_identity::require_project_caller,
                ))
                .merge(floor_realtime::connect::public_router(state.clone()))
                .merge(floor_realtime::http::router(state)),
        );
        let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("ws://{}", http.local_addr().unwrap());
        let served = app.clone();
        tokio::spawn(async move { axum::serve(http, served).await.unwrap() });
        Self {
            db,
            app,
            base,
            mqtt_port,
            ident,
            device,
            owner,
        }
    }

    /// The device signs in to the broker, and answers Floor Connect if its program does.
    async fn comes_online(&self, answers: bool) {
        self.comes(answers, true).await;
    }

    async fn listens_to(&self, topics: &[&str]) {
        self.comes_as("gw-1", topics, true).await;
    }

    /// The same, in a task to stop when it goes. Not `hearing`, what Floor sends it is lost, as on
    /// a connection that's dead without either side knowing.
    async fn comes(&self, answers: bool, hearing: bool) -> tokio::task::JoinHandle<()> {
        let topics = if answers { &["connect/ring"] } else { &["cmd"] };
        self.comes_as("gw-1", topics, hearing).await
    }

    async fn comes_as(
        &self,
        client_id: &str,
        topics: &[&str],
        hearing: bool,
    ) -> tokio::task::JoinHandle<()> {
        use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};

        let key = keys::active(&self.db, &self.ident.secrets).await.unwrap();
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let token = keys::sign(
            &key,
            &json!({
                "iss": ISSUER, "sub": format!("device:{}", self.device), "aud": "floor-device",
                "iat": now, "exp": now + 3600, "token_use": "device", "mqtt_username": "sl:GW-1",
                "acl": [{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }],
            }),
        )
        .unwrap();
        let mut o = MqttOptions::new(client_id, "127.0.0.1", self.mqtt_port);
        o.set_credentials("sl:GW-1", token);
        let (gw, mut el) = AsyncClient::new(o, 16);
        for t in topics {
            let topic = format!("sl/GW-1/{t}");
            gw.subscribe(topic, QoS::AtLeastOnce).await.unwrap();
        }
        let mut unheard = topics.len();
        let base = self.base.clone();
        let (ready, subscribed) = tokio::sync::oneshot::channel();
        let device = tokio::spawn(async move {
            let _gw = gw;
            let mut ready = Some(ready);
            while let Ok(e) = el.poll().await {
                match e {
                    Event::Incoming(Packet::SubAck(_)) => {
                        unheard -= 1;
                        if unheard == 0 {
                            ready.take().map(|r| r.send(()));
                        }
                    }
                    Event::Incoming(Packet::Publish(p))
                        if hearing && p.topic.starts_with("sl/GW-1/connect/") =>
                    {
                        let ring: Value = serde_json::from_slice(&p.payload).unwrap();
                        let for_screen = p.topic.ends_with("/screen");
                        assert_eq!(ring["kind"] == "screen", for_screen);
                        tokio::spawn(answer(base.clone(), ring));
                    }
                    _ => {}
                }
            }
        });
        subscribed.await.unwrap();
        for _ in 0..100 {
            let online: bool =
                sqlx::query_scalar("SELECT online FROM devices.devices WHERE id = $1")
                    .bind(self.device)
                    .fetch_one(&self.db)
                    .await
                    .unwrap();
            if online {
                return device;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the device should be online");
    }

    async fn ask(
        &self,
        method: Method,
        uri: &str,
        who: &Who,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", who.token));
        if let Some(program) = who.through_mcp {
            req = req.extension(ThroughMcp(program.into()));
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let said = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, said)
    }

    async fn get(&self, uri: &str, who: &Who) -> (StatusCode, Value) {
        self.ask(Method::GET, uri, who, None).await
    }

    async fn post(&self, uri: &str, who: &Who, body: Value) -> (StatusCode, Value) {
        self.ask(Method::POST, uri, who, Some(body)).await
    }

    /// Let AI tools control the devices, or stop.
    async fn ai_tools(&self, on: bool) {
        let owner = Who::signed_in(&self.db, self.owner).await;
        let body = Some(json!({ "ai_tools": on }));
        let (status, said) = self.ask(Method::PUT, SETTINGS, &owner, body).await;
        assert_eq!(status, StatusCode::OK, "{said}");
        assert_eq!(said["ai_tools"], on);
    }

    /// Whether a session ends for this reason within a few seconds.
    async fn ended(&self, why: &str) -> bool {
        for _ in 0..100 {
            let n: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM devices.connect_sessions WHERE end_reason = $1",
            )
            .bind(why)
            .fetch_one(&self.db)
            .await
            .unwrap();
            if n == 1 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }
}

/// Someone in the project's team.
async fn person(db: &PgPool, name: &str, role: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role, status)
         VALUES ($1, $2, $3, (SELECT id FROM identity.orgs WHERE slug = 'team'), true, $4, 'active')",
    )
    .bind(id)
    .bind(format!("{}@example.com", name.to_lowercase()))
    .bind(name)
    .bind(role)
    .execute(db)
    .await
    .unwrap();
    id
}

/// Who asks Floor, and how they signed in.
struct Who {
    token: String,
    through_mcp: Option<&'static str>,
}

impl Who {
    /// With an access token of `scope`, for scripts and the CLI.
    async fn with_token(db: &PgPool, user: Uuid, scope: &str) -> Self {
        let token = floor_identity::access_tokens::create(
            db,
            user,
            serde_json::from_value(json!({ "name": "laptop", "scope": scope })).unwrap(),
        )
        .await
        .unwrap();
        Self {
            token: token.secret,
            through_mcp: None,
        }
    }

    /// An AI tool that signed in for `user`.
    async fn ai_tool(db: &PgPool, user: Uuid, scope: &str) -> Self {
        let who = Self::with_token(db, user, scope).await;
        let client = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO identity.oidc_clients (id, client_id, name, kind, registered)
             VALUES ($1, $2, 'Claude Code', 'native', true)",
        )
        .bind(client)
        .bind(format!("mcp-{}", client.simple()))
        .execute(db)
        .await
        .unwrap();
        sqlx::query("UPDATE identity.access_tokens SET client_id = $1 WHERE token_hash = $2")
            .bind(client)
            .bind(floor_identity::tokens::hash(&who.token))
            .execute(db)
            .await
            .unwrap();
        who
    }

    /// In the console.
    async fn signed_in(db: &PgPool, user: Uuid) -> Self {
        let token = floor_identity::tokens::generate("fls_").unwrap();
        sqlx::query(
            "INSERT INTO identity.sessions (id, user_id, token_hash, expires_at)
             VALUES ($1, $2, $3, now() + interval '1 hour')",
        )
        .bind(Uuid::now_v7())
        .bind(user)
        .bind(floor_identity::tokens::hash(&token))
        .execute(db)
        .await
        .unwrap();
        Self {
            token,
            through_mcp: None,
        }
    }
}

/// The device's side of one ring.
async fn answer(base: String, ring: Value) {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "{base}/v1/connect/agent?session={}&ticket={}",
        ring["session"].as_str().unwrap(),
        ring["ticket"].as_str().unwrap()
    ))
    .await
    .unwrap();
    if ring["kind"] == "shell" {
        let _ = ws
            .send(Message::Binary("\x1b[32mpi@gw\x1b[0m$ ".into()))
            .await;
        while let Some(Ok(m)) = ws.next().await {
            let Message::Binary(b) = m else { continue };
            let typed = String::from_utf8_lossy(&b).replace('\r', "\r\n");
            if typed.starts_with("exit") {
                let _ = ws
                    .send(Message::Text(r#"{"type":"exit","code":0}"#.into()))
                    .await;
                return;
            }
            let said = format!("{typed}you typed {typed}pi@gw$ ");
            let _ = ws.send(Message::Binary(said.into())).await;
        }
        return;
    }
    if ring["kind"] == "screen" {
        let _ = ws.send(Message::Binary("RFB 003.008\n".into())).await;
        while let Some(Ok(m)) = ws.next().await {
            let Message::Binary(b) = m else { continue };
            if b.starts_with(b"fail") {
                let why = r#"{"type":"error","message":"pi has no desktop open"}"#;
                let _ = ws.send(Message::Text(why.into())).await;
                return;
            }
            let _ = ws.send(Message::Binary(b)).await;
        }
        return;
    }
    assert_eq!(ring["kind"], "command");
    let (mut run, mut input) = (Value::Null, Vec::new());
    while let Some(Ok(m)) = ws.next().await {
        match m {
            Message::Text(t) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["type"] == "eof" {
                    break;
                }
                run = v;
            }
            Message::Binary(b) => input.extend_from_slice(&b),
            _ => {}
        }
    }
    let mut child = tokio::process::Command::new("sh")
        .args(["-c", run["command"].as_str().unwrap()])
        // Where its floor-agent is.
        .env(
            "PATH",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/device:/usr/bin:/bin"),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(&input).await;
    drop(stdin);
    let time = Duration::from_secs(run["timeout_secs"].as_u64().unwrap());
    let done = tokio::select! {
        done = tokio::time::timeout(time, child.wait_with_output()) => done,
        // Floor closed it: nobody waits for this any more.
        _ = ws.next() => return,
    };
    let Ok(out) = done else {
        let _ = ws
            .send(Message::Text(
                r#"{"type":"exit","code":null,"timed_out":true}"#.into(),
            ))
            .await;
        return;
    };
    let out = out.unwrap();
    for (n, said) in [(1u8, &out.stdout), (2, &out.stderr)] {
        for part in said.chunks(8000) {
            let framed = [&[n], part].concat();
            if ws.send(Message::Binary(framed.into())).await.is_err() {
                return;
            }
        }
    }
    let exit = json!({ "type": "exit", "code": out.status.code() });
    let _ = ws.send(Message::Text(exit.to_string().into())).await;
}

/// A command answers with what it printed and how it ended, and is kept on the record: what
/// ran, for whom, but not what it printed.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_command_runs_on_the_device(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;

    let (status, said) = w.post(RUN, &who, json!({ "command": "true" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(said.to_string().contains("is offline"), "{said}");
    // Online with a program that doesn't answer: said at once, not after a wait.
    w.comes_online(false).await;
    let (_, info) = w.get("/v1/projects/sl/devices/GW-1/connect", &who).await;
    assert_eq!(
        info,
        json!({ "online": true, "answers": false, "screen": false, "ai_tools": false, "open": 0 })
    );
    let (status, said) = w.post(RUN, &who, json!({ "command": "true" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        said.to_string().contains("doesn't answer Floor Connect"),
        "{said}"
    );

    w.comes_online(true).await;
    let (_, info) = w.get("/v1/projects/sl/devices/GW-1/connect", &who).await;
    assert_eq!(info["answers"], true);
    let command = "echo to out; echo to err >&2; exit 3";
    let (status, said) = w.post(RUN, &who, json!({ "command": command })).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said["stdout"], "to out\n");
    assert_eq!(said["stderr"], "to err\n");
    assert_eq!(
        (&said["exit_code"], &said["stopped"], &said["cut"]),
        (&json!(3), &Value::Null, &json!(false))
    );

    // One that runs too long says so.
    let long = json!({ "command": "sleep 30", "timeout_secs": 1 });
    let (status, said) = w.post(RUN, &who, long).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(said["exit_code"], Value::Null);
    assert_eq!(said["stopped"], "it ran longer than 1 seconds");

    // What can't be run is refused before the device hears of it.
    for body in [
        json!({ "command": " " }),
        json!({ "command": "x".repeat(17 * 1024) }),
        json!({ "command": "true", "timeout_secs": 301 }),
    ] {
        let (status, _) = w.post(RUN, &who, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    let (_, list) = w.get("/v1/projects/sl/connect/sessions", &who).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2, "{list:?}");
    let first = &list[1];
    assert_eq!(
        (&first["kind"], &first["what"], &first["exit_code"]),
        (&json!("command"), &json!(command), &json!(3))
    );
    assert_eq!(first["ai_tool"], Value::Null);
    assert_eq!(first["end_reason"], "it finished");
    assert_eq!(list[0]["end_reason"], "it ran longer than 1 seconds");
    let (_, info) = w.get("/v1/projects/sl/devices/GW-1/connect", &who).await;
    assert_eq!(info["open"], 0, "they're over");
}

/// Whoever asked goes away: the command is stopped, and the record says why.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_command_nobody_waits_for_is_stopped(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    w.comes_online(true).await;
    let asked = w.post(RUN, &who, json!({ "command": "sleep 30" }));
    assert!(
        tokio::time::timeout(Duration::from_secs(1), asked)
            .await
            .is_err()
    );
    assert!(w.ended("whoever asked went away").await);
}

/// A look-only token reads a device's logs and its health check, and does nothing else there.
#[sqlx::test(migrator = "MIGRATOR")]
async fn look_only_tokens_read_logs_and_the_check(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "read").await;
    w.comes_online(true).await;

    let at = "/v1/projects/sl/devices/GW-1/connect";
    let (status, said) = w.get(&format!("{at}/check"), &who).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let text = said["stdout"].as_str().unwrap();
    assert!(
        text.contains("== system ==\nLinux") && text.contains("== disks =="),
        "{text}"
    );
    let (status, said) = w.get(&format!("{at}/logs?lines=5"), &who).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let (status, _) = w.get(&format!("{at}/logs?unit=a%3Breboot"), &who).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a unit's name is only that"
    );

    for (path, body) in [
        ("run", json!({ "command": "true" })),
        ("read-file", json!({ "path": "/etc/hostname" })),
        ("write-file", json!({ "path": "/tmp/x", "content": "" })),
        ("shell", json!({})),
        ("screenshot", json!({})),
    ] {
        let (status, _) = w.post(&format!("{at}/{path}"), &who, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let (_, list) = w.get("/v1/projects/sl/connect/sessions", &who).await;
    let kinds: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["logs", "check"]);
}

/// Files go both ways as they are, whatever is in them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn files_are_read_and_written(db: PgPool) {
    use std::os::unix::fs::PermissionsExt;

    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    w.comes_online(true).await;
    let read = "/v1/projects/sl/devices/GW-1/connect/read-file";
    let write = "/v1/projects/sl/devices/GW-1/connect/write-file";

    let dir = std::env::temp_dir().join(format!("floor-connect-{}", Uuid::now_v7()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("it's a $(file)");
    let at = path.to_str().unwrap();
    let content = "naïve\n\"quotes\" 'and' `more` $HOME\n".repeat(5000);
    let (status, said) = w
        .post(write, &who, json!({ "path": at, "content": content }))
        .await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said["size"], content.len());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    let (status, said) = w.post(read, &who, json!({ "path": at })).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said["content"], content);

    // Written into the file that's there: it keeps its mode.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (status, _) = w
        .post(write, &who, json!({ "path": at, "content": "" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(
        (after.len(), after.permissions().mode() & 0o777),
        (0, 0o755)
    );

    let missing = dir.join("nope").to_str().unwrap().to_owned();
    std::fs::write(dir.join("binary"), [0u8, 159, 146, 150]).unwrap();
    std::fs::write(dir.join("big"), vec![b'x'; 300 * 1024]).unwrap();
    for (path, status, why) in [
        (missing.as_str(), StatusCode::CONFLICT, "No such file"),
        (dir.to_str().unwrap(), StatusCode::CONFLICT, "is a folder"),
        (
            dir.join("binary").to_str().unwrap(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "isn't text (4 bytes)",
        ),
        (
            dir.join("big").to_str().unwrap(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "bigger than 256 KiB",
        ),
        (
            "etc/hostname",
            StatusCode::UNPROCESSABLE_ENTITY,
            "whole path",
        ),
    ] {
        let (got, said) = w.post(read, &who, json!({ "path": path })).await;
        assert_eq!(got, status, "{path}: {said}");
        assert!(said.to_string().contains(why), "{path}: {said}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A device that's between two connections, or whose connection died without anyone knowing, is
/// reached all the same once it's back.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_short_drop_doesnt_fail_a_command(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    let echo = json!({ "command": "echo here" });

    let device = w.comes(true, true).await;
    device.abort();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (ran, _) = tokio::join!(w.post(RUN, &who, echo.clone()), async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        w.comes(true, true).await;
    });
    assert_eq!(
        (ran.0, &ran.1["stdout"]),
        (StatusCode::OK, &json!("here\n"))
    );

    // The ring goes into a dead connection; the device notices, and connects again.
    w.comes(true, false).await;
    let (ran, _) = tokio::join!(w.post(RUN, &who, echo), async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        w.comes(true, true).await;
    });
    assert_eq!(
        (ran.0, &ran.1["stdout"]),
        (StatusCode::OK, &json!("here\n"))
    );
}

/// Offline means no connection for a while: not one of two that ended, and not a reconnect.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_device_is_offline_once_its_gone_a_while(db: PgPool) {
    let w = World::new(db.clone()).await;
    let state = async || -> (bool, i64) {
        sqlx::query_as(
            "SELECT online, (SELECT count(*) FROM devices.presence_events WHERE NOT online)
               FROM devices.devices WHERE id = $1",
        )
        .bind(w.device)
        .fetch_one(&w.db)
        .await
        .unwrap()
    };
    // Its own program, and another with a client id of its own.
    let own = w.comes(true, true).await;
    let other = w.comes_as("other", &["connect/ring"], true).await;
    other.abort();
    tokio::time::sleep(Duration::from_secs(8)).await;
    own.abort();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let own = w.comes(true, true).await;
    tokio::time::sleep(Duration::from_secs(17)).await;
    assert_eq!(state().await, (true, 0));
    own.abort();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(state().await, (true, 0));
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(state().await, (false, 1));
}

/// A device that shows its screen gives a picture of it, and one that doesn't is said so at once.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_picture_of_the_screen(db: PgPool) {
    use base64::Engine;

    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    let ai = Who::ai_tool(&db, w.owner, "write").await;
    let at = "/v1/projects/sl/devices/GW-1/connect";
    let shot = format!("{at}/screenshot");
    w.comes_online(true).await;
    let (status, said) = w.post(&shot, &who, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        said.to_string().contains("doesn't show its screen"),
        "{said}"
    );
    let (_, info) = w.get(at, &who).await;
    assert_eq!(
        (&info["answers"], &info["screen"]),
        (&json!(true), &json!(false))
    );

    w.listens_to(&["connect/ring", "connect/screen"]).await;
    let (_, info) = w.get(at, &who).await;
    assert_eq!(
        (&info["answers"], &info["screen"]),
        (&json!(true), &json!(true))
    );
    let (status, said) = w.post(&shot, &who, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(
        (&said["media_type"], &said["width"], &said["height"]),
        (&json!("image/jpeg"), &json!(1920), &json!(1080))
    );
    let picture = base64::engine::general_purpose::STANDARD
        .decode(said["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        picture[..3],
        [0xff, 0xd8, 0xff],
        "without the login's words"
    );
    assert_eq!(said["size"], picture.len());

    let (_, said) = w.post(&shot, &who, json!({ "max_side": 1000 })).await;
    assert_eq!(said["width"], 1000);
    let (status, said) = w.post(&shot, &who, json!({ "max_side": 101 })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        said.to_string()
            .contains("the device said: pi has no desktop open"),
        "{said}"
    );
    let (status, _) = w.post(&shot, &who, json!({ "max_side": 5 })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A screen can show anything, so AI tools wait for an owner here too.
    let (status, _) = w.post(&shot, &ai, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    w.ai_tools(true).await;
    let (status, said) = w.post(&shot, &ai, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let (_, list) = w.get("/v1/projects/sl/connect/sessions", &who).await;
    assert_eq!(
        (&list[0]["kind"], &list[0]["ai_tool"], &list[0]["exit_code"]),
        (&json!("screenshot"), &json!("Claude Code"), &json!(0))
    );
}

/// The live screen is bytes both ways, as the device and the viewer send them, for a person.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_screen_live(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    let ai = Who::ai_tool(&db, w.owner, "write").await;
    let at = "/v1/projects/sl/devices/GW-1/connect";
    let screen = json!({ "kind": "screen" });
    w.comes_online(true).await;
    let (status, _) = w.post(at, &who, screen.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "it doesn't show it");

    w.listens_to(&["connect/ring", "connect/screen"]).await;
    w.ai_tools(true).await;
    let (status, _) = w.post(at, &ai, screen.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a program can't look at it");
    let (status, _) = w.post(at, &who, json!({ "kind": "camera" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    for (says, why) in [
        ("bye", "the person closed it"),
        ("fail", "pi has no desktop open"),
    ] {
        let (status, started) = w.post(at, &who, screen.clone()).await;
        assert_eq!(status, StatusCode::CREATED, "{started}");
        let path = started["path"].as_str().unwrap();
        let (mut viewer, _) = tokio_tungstenite::connect_async(format!("{}{path}", w.base))
            .await
            .unwrap();
        viewer.send(Message::Binary(says.into())).await.unwrap();
        let (mut seen, mut error) = (Vec::new(), Value::Null);
        while let Some(Ok(m)) = viewer.next().await {
            match m {
                Message::Binary(b) => {
                    seen.extend_from_slice(&b);
                    if seen.ends_with(b"bye") {
                        viewer.close(None).await.unwrap();
                    }
                }
                Message::Text(t) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    if v["type"] == "error" {
                        error = v["message"].clone();
                    }
                }
                _ => {}
            }
        }
        if says == "bye" {
            assert_eq!(seen, b"RFB 003.008\nbye");
        } else {
            assert_eq!(error, why, "the viewer hears it");
        }
        assert!(w.ended(why).await, "{why}");
    }
}

/// AI tools look; they control a device once an owner of the team, in person, lets them, and no
/// longer than that.
#[sqlx::test(migrator = "MIGRATOR")]
async fn ai_tools_wait_for_an_owner(db: PgPool) {
    let w = World::new(db.clone()).await;
    let signed_in = Who::ai_tool(&db, w.owner, "write").await;
    let mut with_token = Who::with_token(&db, w.owner, "write").await;
    with_token.through_mcp = Some("cursor/1.0");
    w.comes_online(true).await;

    let at = "/v1/projects/sl/devices/GW-1/connect";
    for who in [&signed_in, &with_token] {
        let (status, _) = w.get(&format!("{at}/check"), who).await;
        assert_eq!(status, StatusCode::OK);
        for (path, body) in [
            ("run", json!({ "command": "true" })),
            ("read-file", json!({ "path": "/etc/hostname" })),
            ("write-file", json!({ "path": "/tmp/x", "content": "" })),
            ("shell", json!({})),
        ] {
            let (status, said) = w.post(&format!("{at}/{path}"), who, body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
            assert!(said.to_string().contains("An owner of the team"), "{said}");
        }
        // Nor can they let themselves.
        let body = Some(json!({ "ai_tools": true }));
        let (status, _) = w.ask(Method::PUT, SETTINGS, who, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (_, now) = w.get(SETTINGS, who).await;
        assert_eq!(
            (&now["ai_tools"], &now["can_change"]),
            (&json!(false), &json!(false))
        );
    }
    // The person themselves was never held back.
    let person = Who::with_token(&db, w.owner, "write").await;
    let (status, _) = w.post(RUN, &person, json!({ "command": "true" })).await;
    assert_eq!(status, StatusCode::OK);

    // A developer of the team can't turn it on, an owner can.
    let dev = person_who(&db, "Omar", "developer").await;
    let body = Some(json!({ "ai_tools": true }));
    let (status, _) = w.ask(Method::PUT, SETTINGS, &dev, body).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    w.ai_tools(true).await;
    let (_, now) = w.get(SETTINGS, &dev).await;
    assert_eq!(
        (&now["ai_tools"], &now["can_change"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(now["changed_by"], "maya@example.com");

    for who in [&signed_in, &with_token] {
        let (status, said) = w.post(RUN, who, json!({ "command": "echo hi" })).await;
        assert_eq!((status, &said["stdout"]), (StatusCode::OK, &json!("hi\n")));
        // The tickets are for programs that open a WebSocket.
        let (status, _) = w.post(at, who, json!({ "kind": "shell" })).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (_, list) = w.get("/v1/projects/sl/connect/sessions", &person).await;
    let tools: Vec<&Value> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "command")
        .map(|s| &s["ai_tool"])
        .collect();
    assert_eq!(
        tools,
        [&json!("cursor/1.0"), &json!("Claude Code"), &Value::Null]
    );

    // A look-only AI tool stays look-only.
    let looks = Who::ai_tool(&db, w.owner, "read").await;
    let (status, _) = w.post(RUN, &looks, json!({ "command": "true" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Turned off again, what's running stops.
    let (running, ()) = tokio::join!(
        w.post(RUN, &signed_in, json!({ "command": "sleep 30" })),
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            w.ai_tools(false).await;
        }
    );
    assert_eq!(
        running.1["stopped"],
        "AI tools may not control this project's devices any more"
    );
}

async fn person_who(db: &PgPool, name: &str, role: &str) -> Who {
    let id = person(db, name, role).await;
    Who::signed_in(db, id).await
}

/// A shell Floor holds between requests: opened, typed into, read, and only for its own caller.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_shell_waits_between_requests(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    w.comes_online(true).await;

    let open = "/v1/projects/sl/devices/GW-1/connect/shell";
    let (status, said) = w.post(open, &who, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{said}");
    assert_eq!(said["output"], "pi@gw$ ");
    let shell = format!(
        "/v1/projects/sl/connect/shells/{}",
        said["session"].as_str().unwrap()
    );
    let (status, said) = w.post(&shell, &who, json!({ "text": "ls\n" })).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said["output"], "ls\nyou typed ls\npi@gw$ ");
    // Read once, it's read.
    let (_, said) = w.post(&shell, &who, json!({ "wait_secs": 0 })).await;
    assert_eq!(
        (&said["output"], &said["ended"]),
        (&json!(""), &Value::Null)
    );
    let until = json!({ "text": "df\n", "until": "typed df", "wait_secs": 30 });
    let (_, said) = w.post(&shell, &who, until).await;
    assert!(said["output"].as_str().unwrap().contains("typed df"));

    // Not someone else's, nor this person's AI tool's.
    let omar = person_who(&db, "Omar", "developer").await;
    w.ai_tools(true).await;
    let tool = Who::ai_tool(&db, w.owner, "write").await;
    for other in [&omar, &tool] {
        let (status, _) = w.post(&shell, other, json!({ "text": "ls\n" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // Ended by its own exit, its last words can still be read.
    let (_, said) = w
        .post(&shell, &who, json!({ "text": "exit\n", "wait_secs": 5 }))
        .await;
    assert_eq!(said["ended"], "the shell exited", "{said}");
    let (_, info) = w.get("/v1/projects/sl/devices/GW-1/connect", &who).await;
    assert_eq!(info["open"], 0);

    // Closed, by an AI tool that opened its own.
    let (status, said) = w.post(open, &tool, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{said}");
    let shell = format!(
        "/v1/projects/sl/connect/shells/{}",
        said["session"].as_str().unwrap()
    );
    let (status, _) = w.ask(Method::DELETE, &shell, &tool, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(w.ended("it was closed").await);
}

/// The ring carries the ticket that opens a shell: only the device hears it. And an open
/// session ends once its device is revoked, or its person may not open one any more.
#[sqlx::test(migrator = "MIGRATOR")]
async fn connect_rings_quietly_and_ends_with_access(db: PgPool) {
    let w = World::new(db.clone()).await;
    let who = Who::with_token(&db, w.owner, "write").await;
    w.comes_online(true).await;

    let req = Request::builder()
        .uri("/v1/projects/sl/realtime/sse?channels=mqtt:sl/%23")
        .header("authorization", format!("Bearer {}", who.token))
        .body(Body::empty())
        .unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let heard: Arc<Mutex<String>> = Arc::default();
    let (mut everything, ears) = (res.into_body(), heard.clone());
    tokio::spawn(async move {
        while let Some(Ok(f)) = everything.frame().await {
            if let Some(b) = f.data_ref() {
                ears.lock().unwrap().push_str(&String::from_utf8_lossy(b));
            }
        }
    });

    let open = async || {
        let (status, started) = w
            .post(
                "/v1/projects/sl/devices/GW-1/connect",
                &who,
                json!({ "kind": "shell" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{started}");
        let path = started["path"].as_str().unwrap();
        let (person, _) = tokio_tungstenite::connect_async(format!("{}{path}", w.base))
            .await
            .unwrap();
        person
    };

    // Checked several times over, it stays open while nothing changes.
    let mut person = open().await;
    let quiet = tokio::time::timeout(Duration::from_millis(700), async {
        while let Some(Ok(m)) = person.next().await {
            if m.is_close() {
                break;
            }
        }
    });
    assert!(quiet.await.is_err(), "it ended early");
    {
        let heard = heard.lock().unwrap();
        assert!(heard.contains("_ready"), "{heard}");
        assert!(
            !heard.contains("connect/ring"),
            "nobody else hears the ring"
        );
    }

    // The person leaves the team.
    sqlx::query("UPDATE identity.users SET org_id = NULL WHERE id = $1")
        .bind(w.owner)
        .execute(&db)
        .await
        .unwrap();
    assert!(
        w.ended("the person can't open sessions here any more")
            .await
    );

    // Back again, and the device is revoked.
    sqlx::query(
        "UPDATE identity.users SET org_id = (SELECT org_id FROM core.projects WHERE slug = 'sl')
          WHERE id = $1",
    )
    .bind(w.owner)
    .execute(&db)
    .await
    .unwrap();
    let _open = open().await;
    sqlx::query("UPDATE devices.devices SET status = 'revoked' WHERE id = $1")
        .bind(w.device)
        .execute(&db)
        .await
        .unwrap();
    assert!(w.ended("the device was revoked").await);
}
