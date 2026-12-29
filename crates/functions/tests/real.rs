//! The gate (`examples/functions/gate`, on the TypeScript framework, and `gate-rust`) as Floor
//! runs it: a device publishes plates to Floor's broker, the functions write visits to the project's own
//! Postgres and answer over MQTT, realtime and a queue.
//!
//! These need what `cargo test` alone doesn't have, so they only run when asked for
//! (`--ignored`; CI's `functions` job does, once per runner):
//!
//! - the examples built: `bun run build` in `gate`, and what `floor deploy` does for Rust in
//!   `gate-rust` (`build.sh` there);
//! - `FLOOR_TEST_RUNNER`: `process` (default), `gvisor` or `systemd`;
//! - gVisor, passt and Bun where `deploy/server/install-functions.sh` puts them, or elsewhere:
//!   `FLOOR_TEST_RUNSC`, `FLOOR_TEST_PASST` and `FLOOR_TEST_BUN`;
//! - for `systemd`: all of that script's set-up, and running as the `floor` user, with
//!   `FLOOR_TEST_DIR` a folder of its own outside `/tmp` and `/home`, which units don't see.
//!   One test at a time (`--test-threads=1`): they'd use the same units.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use floor::api::{CreateDatabase, CreateProject};
use floor_core::{MIGRATOR, SecretBox};
use floor_data::{DataConfig, DataState};
use floor_engine::functions::manifest::Manifest;
use floor_engine::functions::{Instance as Running, Upstream, Version};
use floor_engine::services::BoxFut;
use floor_engine::{EngineConfig, EngineState, FloorServices};
use floor_functions::{Config, Gvisor, Pool, Release, Releases, Runner, Times};
use floor_identity::{AdminToken, IdentityState, keys};
use floor_jobs::JobsState;
use floor_realtime::RealtimeState;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use uuid::Uuid;

const ISSUER: &str = "http://floor.test";

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn tool(at: &str, name: &str) -> PathBuf {
    var(at).map_or_else(|| Path::new("/usr/local/lib/floor").join(name), Into::into)
}

/// A folder made anew for one test.
fn folder(name: &str) -> PathBuf {
    let dir = var("FLOOR_TEST_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The release's files, where a unit can see them.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_name() == "node_modules" {
            continue;
        }
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn runner() -> Runner {
    match var("FLOOR_TEST_RUNNER").as_deref() {
        None | Some("process") => Runner::Process,
        Some("gvisor") => Runner::Gvisor(Gvisor {
            runsc: tool("FLOOR_TEST_RUNSC", "gvisor/runsc"),
            passt: Some(tool("FLOOR_TEST_PASST", "passt")),
        }),
        Some("systemd") => Runner::Systemd,
        Some(other) => panic!("FLOOR_TEST_RUNNER = {other:?}"),
    }
}

/// One release for every version, with the project's database.
struct Files {
    dir: PathBuf,
    database_url: Option<String>,
    outbound: Option<Vec<String>>,
}

impl Releases for Files {
    fn release<'a>(&'a self, _: &'a Version) -> BoxFut<'a, Result<Release, String>> {
        Box::pin(async {
            Ok(Release {
                dir: self.dir.clone(),
                env: vec![("FLOOR_ISSUER".into(), ISSUER.into())],
                database_url: self.database_url.clone(),
                cpu: 1.0,
                outbound: self.outbound.clone(),
            })
        })
    }
}

/// Floor as `floord` puts it together, for one project.
struct Floor {
    db: PgPool,
    data: DataState,
    realtime: RealtimeState,
    engine: EngineState,
    pool: Pool,
    project: String,
    project_id: Uuid,
    mqtt_port: u16,
    dir: PathBuf,
    run_dir: PathBuf,
}

impl Floor {
    async fn start(db: PgPool, app: &Path, with_database: bool, outbound: Option<&str>) -> Self {
        // Its own connections, which `end` closes. The test's pool shares 20 with the other tests
        // and gets them back only once every copy of it is gone: the engine and the functions'
        // pool have each other, so theirs never are.
        let db = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(PgConnectOptions::clone(&db.connect_options()))
            .await
            .unwrap();
        // Its database is on the server the other tests use too.
        let project = format!("gate{}", &Uuid::now_v7().simple().to_string()[24..]);
        let secrets =
            SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
        let identity = IdentityState::new(
            db.clone(),
            AdminToken::new("test-admin-token-test-admin-token-0000"),
            secrets.clone(),
            ISSUER,
        );
        let server = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let data = DataState::new(
            db.clone(),
            secrets.clone(),
            DataConfig {
                postgres_url: &server,
                postgres_host: None,
                valkey_url: None,
                valkey_host: None,
                blob: None,
                backup_repository: None,
                files_backup: None,
            },
        )
        .unwrap();
        let made = floor_core::projects::create(
            &db,
            CreateProject {
                slug: project.clone(),
                name: "Gate".into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
        let database_url = if with_database {
            let input = CreateDatabase {
                extensions: vec![],
                connection_limit: None,
            };
            floor_data::databases::create(&data, &project, input, "test")
                .await
                .unwrap();
            let it = floor_data::databases::reveal(&data, &project)
                .await
                .unwrap();
            Some(it.url)
        } else {
            None
        };

        let jobs = JobsState::new(db.clone());
        let realtime = RealtimeState::new(identity.clone());
        let services = FloorServices {
            db: db.clone(),
            secrets: secrets.clone(),
            realtime: realtime.clone(),
            data: Some(data.clone()),
            jobs: Some(jobs),
            notify: None,
            ai: None,
            media: None,
            webhooks: None,
            auth: None,
            orgs: floor_engine::services::OrgNames::default(),
        };
        let engine = EngineState::new(
            db.clone(),
            secrets,
            Arc::new(services),
            EngineConfig::new("127.0.0.1:0"),
        );
        let broker = floor_mqtt::Broker::new(
            floor_mqtt::Config::default(),
            Arc::new(floor_realtime::DeviceAuth(identity)),
            engine.wrap_hooks(floor_realtime::hooks(&realtime)),
            Some(db.clone()),
        );
        broker.start().await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mqtt_port = listener.local_addr().unwrap().port();
        realtime.spawn_bridge(broker.clone());
        tokio::spawn(async move { broker.serve(listener).await });

        let dir = folder(&format!("floor-{project}"));
        let release = dir.join("release");
        copy(app, &release);
        let runner = runner();
        let config = Config {
            // The units' parts are at a fixed place.
            run_dir: match runner {
                Runner::Systemd => "/run/floorfn".into(),
                _ => dir.join("run"),
            },
            runner,
            bun: tool("FLOOR_TEST_BUN", "bun/bun"),
            memory_mb: 1024,
            starts: 2,
            times: Times::default(),
        };
        let files = Files {
            dir: release,
            database_url,
            outbound: outbound.map(|h| vec![h.to_owned()]),
        };
        let run_dir = config.run_dir.clone();
        let pool = Pool::new(config, engine.clone(), Arc::new(files))
            .await
            .unwrap();
        engine.functions().set_instances(Arc::new(pool.clone()));
        Self {
            db,
            data,
            realtime,
            engine,
            pool,
            project,
            project_id: made.id,
            mqtt_port,
            dir,
            run_dir,
        }
    }

    fn version(&self, deployment: &str, manifest: &[u8]) -> Version {
        Version {
            project: self.project.clone(),
            project_id: self.project_id,
            deployment: deployment.into(),
            manifest: Manifest::parse(&self.project, manifest).unwrap(),
            secrets: vec!["whsec_real".into()],
        }
    }

    /// An approved device, connected to the broker with a token as the claim flow mints it.
    async fn device(&self, hw: &str) -> (AsyncClient, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key, claimed_at)
             VALUES ($1, $2, $3, 'active', $4, now())",
        )
        .bind(id)
        .bind(self.project_id)
        .bind(hw)
        .bind(vec![4u8; 65])
        .execute(&self.db)
        .await
        .unwrap();
        let key = keys::active(&self.db, &self.realtime.identity.secrets)
            .await
            .unwrap();
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let user = format!("{}:{hw}", self.project);
        let prefix = format!("{}/{hw}", self.project);
        let token = keys::sign(
            &key,
            &json!({
                "iss": ISSUER, "sub": format!("device:{id}"), "aud": "floor-device",
                "iat": now, "exp": now + 3600, "token_use": "device", "mqtt_username": user,
                "acl": [{ "permission": "allow", "action": "all", "topic": format!("{prefix}/#") }],
            }),
        )
        .unwrap();
        let mut o = MqttOptions::new(
            format!("c-{}", Uuid::now_v7().simple()),
            "127.0.0.1",
            self.mqtt_port,
        );
        o.set_credentials(user, token);
        let (client, mut events) = AsyncClient::new(o, 1000);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let barrier = format!("{prefix}/barrier");
        client.subscribe(&barrier, QoS::AtLeastOnce).await.unwrap();
        let (ready, is_ready) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut ready = Some(ready);
            loop {
                match events.poll().await {
                    Ok(Event::Incoming(Packet::SubAck(_))) => {
                        let _ = ready.take().map(|r| r.send(()));
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) => {
                        let _ = tx.send(serde_json::from_slice(&p.payload).unwrap());
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(5), is_ready)
            .await
            .unwrap()
            .unwrap();
        (client, rx)
    }

    async fn plate(&self, device: &AsyncClient, hw: &str, event: &str, lane: i32, plate: &str) {
        let body = json!({ "event_id": event, "lane_id": lane, "plate": plate }).to_string();
        device
            .publish(
                format!("{}/{hw}/events", self.project),
                QoS::AtLeastOnce,
                false,
                body,
            )
            .await
            .unwrap();
    }

    /// An instance of `tests/probe`. As it starts it makes a file beside its socket and takes it
    /// away again, which Floor refuses when it looks just then: that's a start to try again.
    async fn probe(&self, v: &Arc<Version>) -> Running {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            match self.pool.get(v).await {
                Ok(i) => return i,
                // (The pool answers with the same for a moment, before it starts another.)
                Err(e) if e.contains("fn.sock.x") && Instant::now() < until => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => panic!("{e}\n{}", self.story()),
            }
        }
    }

    /// Why it isn't going well, for a failing test.
    fn story(&self) -> String {
        let lines: Vec<String> = self
            .pool
            .logs(&self.project)
            .into_iter()
            .map(|l| format!("{}: {}", l.from, l.text))
            .collect();
        format!(
            "{}\n{}",
            serde_json::to_string_pretty(&self.engine.functions().status(&self.project)).unwrap(),
            lines.join("\n")
        )
    }

    async fn eventually<F: Future<Output = bool>>(&self, what: &str, mut ok: impl FnMut() -> F) {
        let until = Instant::now() + Duration::from_secs(20);
        while !ok().await {
            assert!(
                Instant::now() < until,
                "{what}: not in time\n{}",
                self.story()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    async fn end(self) {
        self.pool.stop_all().await;
        let run = std::fs::read_dir(&self.run_dir).unwrap();
        let left: Vec<_> = run
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != "root" && n != "state")
            .collect();
        assert!(left.is_empty(), "instances left {left:?} behind");
        let _ = floor_data::databases::delete(&self.data, &self.project, "test").await;
        self.db.close().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs the example's build and Bun: see the top of this file"]
async fn plates_become_visits(db: PgPool) {
    a_day_at_the_gate(db, "gate").await;
}

/// The same with the Rust framework's gate: a program of its own, and no Bun.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs the example's build: see the top of this file"]
async fn plates_become_visits_in_rust(db: PgPool) {
    a_day_at_the_gate(db, "gate-rust").await;
}

/// `example` of `examples/functions`, from its first plate to being replaced in a rush.
async fn a_day_at_the_gate(db: PgPool, example: &str) {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/functions");
    let app = app.join(example).canonicalize().unwrap();
    let f = Floor::start(db, &app, true, None).await;
    let mine = {
        let it = floor_data::databases::reveal(&f.data, &f.project)
            .await
            .unwrap();
        PgPoolOptions::new()
            .max_connections(2)
            .connect(&it.url)
            .await
            .unwrap()
    };
    let schema = std::fs::read_to_string(app.join("db/migrations/0001_gate.sql")).unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(schema))
        .execute(&mine)
        .await
        .unwrap();
    sqlx::raw_sql(
        "insert into lanes values (1, 'acme', 'In', 'in', 'cam-1'), (2, 'acme', 'Out', 'out', 'cam-1'),
                                  (3, 'acme', 'Side', 'in', 'cam-2');
         insert into vehicles (organization, plate_loose, owner_email) values ('acme', 'LEB4821', 'owner@example.com')",
    )
    .execute(&mine)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO auth.orgs (id, project_id, slug, name) VALUES ($1, $2, 'acme', 'Acme')",
    )
    .bind(Uuid::now_v7())
    .bind(f.project_id)
    .execute(&f.db)
    .await
    .unwrap();

    let manifest = std::fs::read(app.join(".floor/manifest.json")).expect("the example's build");
    f.engine.activate_functions(f.version("v1", &manifest));
    let mut heard = f.realtime.hub.subscribe(&f.project);
    let (cam, mut barrier) = f.device("cam-1").await;
    assert!(
        f.pool.status(&f.project).is_empty(),
        "nothing runs before there's something to do"
    );

    // In: a visit, the barrier opens, the lane card shows it.
    let sent = Instant::now();
    f.plate(&cam, "cam-1", "e1", 1, "LEB-4821").await;
    let opened = tokio::time::timeout(Duration::from_secs(15), barrier.recv())
        .await
        .unwrap_or_else(|_| panic!("the barrier didn't open\n{}", f.story()));
    println!(
        "a plate to an open barrier, the start included: {:.0?}",
        sent.elapsed()
    );
    assert_eq!(opened, Some(json!({ "lane": 1, "open": true })));
    let card = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let m = heard.recv().await.unwrap();
            if m.channel == "app:lanes" {
                return m.data.clone();
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no lane card\n{}", f.story()));
    assert_eq!(
        card,
        json!({ "lane": 1, "plate": "LEB-4821", "action": "open", "visit": 1 })
    );

    // The device sends it again, as devices do: nothing more happens. Then out: the visit is
    // closed, and its receipt goes through the queue and the KV.
    f.plate(&cam, "cam-1", "e1", 1, "LEB-4821").await;
    let sent = Instant::now();
    f.plate(&cam, "cam-1", "e2", 2, "leb 4821").await;
    let opened = barrier.recv().await.unwrap();
    println!(
        "a plate to an open barrier, running: {:.1?}",
        sent.elapsed()
    );
    assert_eq!(opened["lane"], 2);
    let visits: Vec<(i32, String, bool)> =
        sqlx::query_as("select id, status, exit_at is not null from visits order by id")
            .fetch_all(&mine)
            .await
            .unwrap();
    assert_eq!(visits, [(1, "done".into(), true)]);
    f.eventually("the receipt", || async {
        let kept = floor_data::kv::lookup(&f.data, &f.project, "receipt:1")
            .await
            .unwrap();
        kept.is_some()
    })
    .await;

    // A plate for a lane that isn't there is refused, not tried again.
    f.plate(&cam, "cam-1", "e3", 9, "LEB-4821").await;
    f.eventually("the refusal", || async {
        let s = f.engine.functions().status(&f.project).unwrap();
        let events = s.handlers.iter().find(|h| h.name == "mqtt.events").unwrap();
        events.counts.rejected == 1 && events.counts.retried == 0
    })
    .await;

    // Rush hour: 20 cameras, 100 plates each, all at once (more from one, and the broker holds
    // that device back).
    let (cameras, plates) = (20, 100);
    sqlx::query(
        "insert into lanes select n, 'acme', 'Lane ' || n, 'in', 'cam-' || n from generate_series(100, $1) n",
    )
    .bind(100 + cameras - 1)
    .execute(&mine)
    .await
    .unwrap();
    let mut cams = Vec::new();
    for lane in 100..100 + cameras {
        cams.push((lane, f.device(&format!("cam-{lane}")).await));
    }
    let began = Instant::now();
    for i in 0..plates {
        for (lane, (cam, _)) in &cams {
            f.plate(
                cam,
                &format!("cam-{lane}"),
                &format!("{lane}-{i}"),
                *lane,
                &format!("P-{i}"),
            )
            .await;
        }
    }
    let all = i64::from(cameras * plates);
    f.eventually("the rush", || async {
        let n: i64 =
            sqlx::query_scalar("select count(*) from edge_events where done_at is not null")
                .fetch_one(&mine)
                .await
                .unwrap();
        n >= all + 2
    })
    .await;
    let took = began.elapsed();
    println!(
        "{all} plates in {took:.1?}, {:.0} a second",
        all as f64 / took.as_secs_f64()
    );
    // Each camera's in the order it sent them.
    let want: Vec<String> = (0..plates).map(|i| format!("P-{i}")).collect();
    for (lane, _) in &cams {
        let got: Vec<String> =
            sqlx::query_scalar("select plate from visits where lane_id = $1 order by id")
                .bind(lane)
                .fetch_all(&mine)
                .await
                .unwrap();
        assert_eq!(got, want, "camera {lane}");
    }

    // What that took is read from outside: from the unit's cgroup, or the processes.
    let used = || {
        let s = f.pool.status(&f.project);
        s.iter()
            .find_map(|i| Some((i.cpu_ms?, i.memory_used_mb?)))
            .unwrap_or_default()
    };
    f.eventually("its use to be read", async || {
        let (cpu_ms, memory_mb) = used();
        cpu_ms >= 10 && (5..1024).contains(&memory_mb)
    })
    .await;
    println!("used {} ms and {} MB", used().0, used().1);

    // Replaced while a plate comes in every few milliseconds: none is lost.
    let before: i64 = sqlx::query_scalar("select count(*) from visits")
        .fetch_one(&mine)
        .await
        .unwrap();
    for i in 0..100 {
        f.plate(&cam, "cam-1", &format!("c{i}"), 1, &format!("C-{i}"))
            .await;
        if i == 30 {
            f.pool.restart(&f.project);
        }
        if i == 60 {
            f.engine.activate_functions(f.version("v2", &manifest));
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.eventually("the plates sent while it was replaced", || async {
        let now: i64 = sqlx::query_scalar("select count(*) from visits")
            .fetch_one(&mine)
            .await
            .unwrap();
        now == before + 100
    })
    .await;
    f.eventually("the old versions to go", || async {
        let s = f.pool.status(&f.project);
        s.len() == 1 && s[0].deployment == "v2"
    })
    .await;

    mine.close().await;
    f.end().await;
}

/// `GET path?x=arg` on the instance.
async fn ask(at: &Upstream, path: &str, arg: &str) -> String {
    try_ask(at, path, arg).await.unwrap()
}

async fn try_ask(at: &Upstream, path: &str, arg: &str) -> std::io::Result<String> {
    let Upstream::Unix(socket) = at else {
        panic!("not on a socket")
    };
    let mut s = floor_core::uds::connect(socket).await?;
    let arg = arg.replace(' ', "%20");
    s.write_all(
        format!("GET {path}?x={arg} HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n").as_bytes(),
    )
    .await?;
    let mut all = String::new();
    s.read_to_string(&mut all).await?;
    Ok(all
        .split_once("\r\n\r\n")
        .map_or(all.clone(), |(_, b)| b.trim().to_owned()))
}

/// This server's default routers.
fn routers() -> Vec<String> {
    let table = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut f = l.split_whitespace().skip(1);
            let (to, by) = (f.next()?, f.next()?);
            let by = u32::from_str_radix(by, 16).ok()?;
            (to == "00000000" && by != 0)
                .then(|| std::net::Ipv4Addr::from(by.swap_bytes()).to_string())
        })
        .collect()
}

/// What a function that means harm finds in its sandbox.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs gVisor: see the top of this file"]
async fn a_sandbox_keeps_its_function_in(db: PgPool) {
    if matches!(runner(), Runner::Process) {
        // A plain process isn't kept in anything.
        return;
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe");
    let f = Floor::start(db, &app, false, None).await;
    let m = json!({
        "protocol": 1, "runtime": "bun", "entry": "server.js", "limits": { "memory_mb": 128 },
    });
    f.engine
        .activate_functions(f.version("v1", m.to_string().as_bytes()));
    let v = f.engine.functions().live(&f.project).unwrap();
    let i = f.probe(&v).await;
    let ask = async |path, arg: &str| ask(&i.at, path, arg).await;

    // The server's files aren't there, and its own can't be changed.
    for path in [
        "/etc/shadow",
        "/root",
        "/home",
        "/var/lib",
        "/usr/bin",
        "/run/systemd",
    ] {
        let r = ask("/list", path).await;
        assert!(r.starts_with("no "), "{path}: {r}");
    }
    assert_eq!(
        ask("/list", "/").await,
        "ok app dev etc floor lib lib64 proc run sys tmp usr"
    );
    assert_eq!(ask("/list", "/run").await, "ok floor");
    assert_eq!(ask("/list", "/run/floor").await, "ok bindings.sock fn.sock");
    for path in [
        "/app/x",
        "/etc/x",
        "/usr/lib/x",
        "/floor/bun",
        "/run/floor/x",
    ] {
        let r = ask("/write", path).await;
        assert!(r.starts_with("no "), "{path}: {r}");
    }
    assert_eq!(ask("/write", "/tmp/x").await, "ok");
    assert!(ask("/run", "/bin/sh").await.starts_with("no "));

    // Its variables are its own; floord's aren't there.
    let env: Value = serde_json::from_str(&ask("/env", "").await).unwrap();
    assert_eq!(env["FLOOR_PROJECT"], json!(f.project));
    assert_eq!(env["FLOOR_LISTEN"], "unix:/run/floor/fn.sock");
    assert!(env.get("DATABASE_URL").is_none(), "{env}");

    // It doesn't reach what listens on the server: not at its loopback, its own address, or its
    // router's, which passt would otherwise turn into the server's loopback.
    let mine = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    mine.connect("192.0.2.1:9").unwrap();
    let mut hosts = vec![
        "127.0.0.1".to_owned(),
        "localhost".into(),
        "169.254.169.254".into(),
        mine.local_addr().unwrap().ip().to_string(),
    ];
    hosts.extend(routers());
    println!("trying to reach {hosts:?}");
    for h in hosts {
        for port in [f.mqtt_port, 5432] {
            let r = ask("/reach", &format!("{h} {port}")).await;
            assert!(r.starts_with("no "), "{h}:{port}: {r}");
        }
    }

    // The rest of the internet is there, by name too.
    println!("github.com: {}", ask("/reach", "github.com 443").await);

    // A port it opens is its own network's: nobody else gets to it.
    let theirs = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let free = theirs.local_addr().unwrap().port();
    drop(theirs);
    assert_eq!(
        ask("/listen", &free.to_string()).await,
        format!("ok {free}")
    );
    tokio::net::TcpStream::connect(("127.0.0.1", free))
        .await
        .unwrap_err();

    drop(i);
    f.end().await;
}

/// A start that Floor gives up on is gone for good: the next instance gets its number.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs Bun: see the top of this file"]
async fn a_start_given_up_isnt_in_the_way(db: PgPool) {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe");
    let f = Floor::start(db, &app, false, None).await;
    let manifest = |entry: &str| {
        json!({ "protocol": 1, "runtime": "bun", "entry": entry })
            .to_string()
            .into_bytes()
    };
    let crowded = Arc::new(f.version("v1", &manifest("crowded.js")));
    let Err(why) = f.pool.get(&crowded).await else {
        panic!("it started with a file beside its socket");
    };
    assert!(why.contains("fn.sock.x"), "{why}");

    let i = f
        .probe(&Arc::new(f.version("v2", &manifest("server.js"))))
        .await;
    assert!(ask(&i.at, "/env", "").await.contains("FLOOR_LISTEN"));

    drop(i);
    f.end().await;
}

/// What systemd holds an instance to: memory, and the hosts its release says it needs.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs systemd: see the top of this file"]
async fn a_unit_keeps_to_its_limits(db: PgPool) {
    if !matches!(runner(), Runner::Systemd) {
        return;
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe");
    let f = Floor::start(db, &app, false, Some("github.com")).await;
    let m = json!({
        "protocol": 1, "runtime": "bun", "entry": "server.js", "limits": { "memory_mb": 128 },
    });
    f.engine
        .activate_functions(f.version("v1", m.to_string().as_bytes()));
    let v = f.engine.functions().live(&f.project).unwrap();
    let i = f.probe(&v).await;

    // It knows the hosts it may reach, by the addresses it may reach, and no others: not by
    // asking a name server either, which could take a secret along.
    let start = Instant::now();
    assert_eq!(ask(&i.at, "/reach", "github.com 443").await, "ok");
    let r = ask(&i.at, "/reach", "registry.npmjs.org 443").await;
    assert!(r.starts_with("no E"), "{r}");
    println!("tried two hosts in {:.0?}", start.elapsed());
    // systemd limits addresses with cgroup v2 only, which every server Floor supports has.
    if Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        let mut other = tokio::net::lookup_host("registry.npmjs.org:443")
            .await
            .unwrap();
        let other = other.find(std::net::SocketAddr::is_ipv4).unwrap().ip();
        let r = ask(&i.at, "/reach", &format!("{other} 443")).await;
        assert!(r.starts_with("no "), "{r}");
    } else {
        println!("no cgroup v2 here: where it connects isn't tried");
    }

    // It takes more memory than it may: it's ended, its log says why, and the next is a new one.
    // Files in Floor's folder of sockets are memory too, also one that no longer has a name:
    // that's its own, not the other instances'.
    drop(i);
    for (n, path) in ["/eat", "/fill"].into_iter().enumerate() {
        let i = f.probe(&v).await;
        let took = tokio::time::timeout(Duration::from_secs(20), try_ask(&i.at, path, "600")).await;
        assert!(
            matches!(&took, Ok(Err(_))) || matches!(&took, Ok(Ok(a)) if a.is_empty()),
            "{path}: it could take all it wanted: {took:?}"
        );
        drop(i);
        f.eventually("its log says why", async || {
            let said = f.pool.logs(&f.project);
            let ended = |l: &&floor_functions::Line| l.text.contains("more memory than it may");
            said.iter().filter(ended).count() == n + 1
        })
        .await;
    }
    let i = f.probe(&v).await;
    assert_eq!(ask(&i.at, "/list", "/run").await, "ok floor");
    drop(i);
    f.end().await;
}
