//! Functions through deploys, as CI ships them: `.floor` files uploaded over the API, requests
//! through the gateway, events from the engine, on a real Postgres. Instances are plain processes:
//! this test binary again, running [`stand_in`]. The real framework in a real sandbox is in
//! `crates/functions/tests/real.rs`.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::{CreateDatabase, CreateProject, DeployKind, DeployTargetSpec};
use floor::bundle;
use floor_core::{MIGRATOR, SecretBox};
use floor_data::{DataConfig, DataState};
use floor_deploys::{DeploysConfig, DeploysState, FunctionsConfig};
use floor_engine::{EngineConfig, EngineState, FloorServices};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState, require_deployer, require_operator};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const ISSUER: &str = "http://floor.test";

/// What releases run, functions and app alike: a test, so that this binary can be it. It does
/// nothing unless a release started it.
#[tokio::test]
#[ignore = "what the other test's releases run"]
async fn stand_in() {
    use axum::routing::{get, post};

    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let version = var("VERSION");
    if version.is_empty() {
        return;
    }
    if var("MODE") == "exits" {
        eprintln!("Error: LANE_KEY isn't set");
        std::process::exit(3);
    }
    let db = PgPoolOptions::new()
        .connect_lazy(&var("DATABASE_URL"))
        .unwrap();
    let (count, add) = (db.clone(), db);
    let v = version.clone();
    let app = Router::new()
        .route("/_floor/health", get(|| async { StatusCode::OK }))
        .route("/api/version", get(move || async move { v }))
        .route(
            "/api/slow",
            get(|| async { tokio::time::sleep(Duration::from_secs(30)).await }),
        )
        .route(
            "/api/say/{word}",
            get(
                |headers: axum::http::HeaderMap,
                 axum::extract::Path(word): axum::extract::Path<String>| async move {
                    println!("{word}");
                    let call = headers["x-floor-call"].to_str().unwrap();
                    println!("\x1e{call} error\x1e{word}, marked");
                    StatusCode::IM_A_TEAPOT
                },
            ),
        )
        .route(
            "/api/env/{name}",
            get(
                |axum::extract::Path(n): axum::extract::Path<String>| async move {
                    std::env::var(n).unwrap_or_default()
                },
            ),
        )
        .route(
            "/api/visits",
            get(move || async move {
                let seen: Vec<String> = sqlx::query_scalar("SELECT plate FROM visits ORDER BY id")
                    .fetch_all(&count)
                    .await
                    .unwrap();
                axum::Json(seen)
            }),
        )
        .route(
            "/_floor/events/{name}",
            post(move |axum::Json(e): axum::Json<Value>| async move {
                sqlx::query("INSERT INTO visits (plate) VALUES ($1)")
                    .bind(format!("{} by {version}", e["text"].as_str().unwrap()))
                    .execute(&add)
                    .await
                    .unwrap();
            }),
        );
    let listen = var("FLOOR_LISTEN");
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    let stop = async move {
        term.recv().await;
    };
    if let Some(socket) = listen.strip_prefix("unix:") {
        let l = tokio::net::UnixListener::bind(socket).unwrap();
        axum::serve(l, app).with_graceful_shutdown(stop).await
    } else {
        let port: u16 = var("PORT").parse().unwrap();
        let l = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .unwrap();
        axum::serve(l, app).with_graceful_shutdown(stop).await
    }
    .unwrap();
}

/// A floord's parts, as far as functions need them.
struct Floord {
    deploys: DeploysState,
    engine: EngineState,
    api: Router,
    port: std::net::SocketAddr,
    stop: tokio::sync::watch::Sender<bool>,
}

struct World {
    db: PgPool,
    data: DataState,
    dir: PathBuf,
    project: String,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn data(db: PgPool) -> DataState {
    let server = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    DataState::new(
        db,
        SecretBox::from_base64(KEY).unwrap(),
        DataConfig {
            postgres_url: &server,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: None,
            backup_repository: None,
        },
    )
    .unwrap()
}

impl World {
    async fn new(db: PgPool) -> Self {
        // Databases are the whole server's: one name per run.
        let project = format!("gate{}", &Uuid::now_v7().simple().to_string()[20..]);
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: project.clone(),
                name: "Gate".into(),
                hostnames: vec!["gate.test".into()],
            },
        )
        .await
        .unwrap();
        let dir = std::env::temp_dir().join(format!("floor-{project}"));
        std::fs::create_dir_all(&dir).unwrap();
        let data = data(db.clone());
        Self {
            db,
            data,
            dir,
            project,
        }
    }

    async fn create_database(&self, project: &str) {
        let input = CreateDatabase {
            extensions: vec![],
            connection_limit: None,
        };
        floor_data::databases::create(&self.data, project, input, "test")
            .await
            .unwrap();
    }

    /// floord starts, with whatever the database says serves.
    async fn floord(&self) -> Floord {
        let (db, secrets) = (self.db.clone(), SecretBox::from_base64(KEY).unwrap());
        let admin = AdminToken::new(ADMIN);
        let identity = IdentityState::new(db.clone(), admin, secrets.clone(), ISSUER);
        floor_identity::keys::ensure_active(&db, &secrets)
            .await
            .unwrap();
        let services = FloorServices {
            db: db.clone(),
            secrets: secrets.clone(),
            realtime: floor_realtime::RealtimeState::new(identity.clone()),
            data: Some(self.data.clone()),
            jobs: Some(floor_jobs::JobsState::new(db.clone())),
            notify: None,
            ai: None,
            media: None,
            webhooks: None,
            auth: None,
            orgs: floor_engine::services::OrgNames::default(),
        };
        let engine = EngineState::new(
            db.clone(),
            secrets.clone(),
            Arc::new(services),
            EngineConfig::new("127.0.0.1:0"),
        );
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let mut config = GatewayConfig::off("http://127.0.0.1:9".into());
        config.http = Some(port);
        config.redirect_http = false;
        let gateway = GatewayState::new(db.clone(), secrets.clone(), config).unwrap();
        let deploys = DeploysState::new(
            db,
            secrets,
            DeploysConfig {
                apps_dir: self.dir.join("apps"),
                releases_dir: self.dir.join("releases"),
                unsandboxed_apps: true,
                ..DeploysConfig::default()
            },
            identity.clone(),
            self.data.clone(),
            gateway.clone(),
        )
        .unwrap()
        .with_functions(
            engine.clone(),
            FunctionsConfig {
                runner: Some("process".into()),
                run_dir: self.dir.join("run"),
                memory_mb: Some(2048),
                ..FunctionsConfig::default()
            },
        )
        .await
        .unwrap();
        deploys.start_functions().await.unwrap();
        deploys.start().await.unwrap();

        let (stop, stopped) = tokio::sync::watch::channel(false);
        tokio::spawn(gateway.serve(stopped));
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(port).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let api = floor_deploys::http::operator_router(deploys.clone())
            .layer(axum::middleware::from_fn_with_state(
                identity.clone(),
                require_operator,
            ))
            .merge(floor_deploys::http::deployer_router(deploys.clone()).layer(
                axum::middleware::from_fn_with_state(identity, require_deployer),
            ));
        Floord {
            deploys,
            engine,
            api,
            port,
            stop,
        }
    }

    /// A target's part of a release: [`stand_in`], saying it's `version`.
    fn part(&self, r: &Release) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;

        let work = self
            .dir
            .join(format!("build-{}", Uuid::now_v7().simple()))
            .join("app");
        let write = |path: &str, text: &str| {
            let p = work.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let me = std::env::current_exe().unwrap();
        write(
            "run",
            &format!(
                "#!/bin/sh\nVERSION={} MODE={} exec '{}' --exact stand_in --ignored --nocapture\n",
                r.version,
                r.mode,
                me.display()
            ),
        );
        if let Some(m) = &r.manifest {
            write(".floor/manifest.json", &m.to_string());
        }
        if let Some(p) = &r.permissions {
            write(".floor/permissions.json", &p.to_string());
        }
        for (name, sql) in &r.migrations {
            write(&format!("db/migrations/{name}.sql"), sql);
        }
        let part = work.with_file_name("part.tar.gz");
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&part).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        tar.append_dir_all(".", &work).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        part
    }

    fn bundle(&self, project: &str, r: &Release) -> Vec<u8> {
        let part = self.part(r);
        let file = part.with_file_name("release.floor");
        let mut b = bundle::Builder::new();
        b.add(
            DeployTargetSpec {
                name: r.target.into(),
                kind: Some(DeployKind::App),
                functions: r.manifest.is_some(),
                run: r.manifest.is_none().then(|| "./run".into()),
                health_path: Some("/api/version".into()),
                hostname: Some(r.hostname.into()),
                ..DeployTargetSpec::default()
            },
            part,
        )
        .unwrap();
        let m = bundle::Manifest {
            format: bundle::FORMAT,
            project: project.into(),
            release: bundle::release_name(project, r.version),
            version: r.version.into(),
            commit: "3f2c1ab".into(),
            branch: "main".into(),
            message: String::new(),
            author: String::new(),
            ci_url: None,
            built_at: String::new(),
            targets: vec![],
        };
        b.write(m, &file).unwrap();
        std::fs::read(file).unwrap()
    }
}

struct Release {
    target: &'static str,
    version: &'static str,
    mode: &'static str,
    hostname: &'static str,
    /// Functions, or an app without one.
    manifest: Option<Value>,
    /// What a Rust backend's build writes of its permissions.
    permissions: Option<Value>,
    migrations: Vec<(&'static str, &'static str)>,
}

const VISITS: (&str, &str) = (
    "0001_visits",
    "CREATE TABLE visits (id bigserial PRIMARY KEY, plate text NOT NULL)",
);

fn app(version: &'static str) -> Release {
    Release {
        target: "api",
        version,
        mode: "serves",
        hostname: "gate.test/api",
        manifest: None,
        permissions: None,
        migrations: vec![],
    }
}

fn functions(version: &'static str) -> Release {
    let route = |path: &str| json!({ "method": "GET", "path": path, "access": { "public": true } });
    Release {
        manifest: Some(json!({
            "protocol": 1, "runtime": "native", "entry": "run",
            "routes": [route("/api/version"), route("/status")],
            "events": [{ "name": "plates", "mqtt": "+/plates" }],
            "limits": { "memory_mb": 64 },
        })),
        migrations: vec![VISITS],
        ..app(version)
    }
}

impl Floord {
    async fn api(&self, method: Method, uri: &str, body: Body) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {ADMIN}"))
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        let res = self.api.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// Ships a release; the deployment once it's over, with its log.
    async fn ship(&self, w: &World, r: &Release) -> Result<Value, String> {
        self.ship_to(w, &w.project, r).await
    }

    async fn ship_to(&self, w: &World, project: &str, r: &Release) -> Result<Value, String> {
        let uri = format!("/projects/{project}/bundles");
        let body = Body::from(w.bundle(project, r));
        let (status, body) = self.api(Method::POST, &uri, body).await;
        if !status.is_success() {
            return Err(body["error"]["message"].as_str().unwrap().to_owned());
        }
        let id = body[0]["id"].as_str().unwrap();
        let d = self.over(project, id).await;
        if d["status"] == "ready" {
            Ok(d)
        } else {
            Err(d["error"].as_str().unwrap_or_default().to_owned())
        }
    }

    async fn over(&self, project: &str, id: &str) -> Value {
        let uri = format!("/projects/{project}/deployments/{id}");
        for _ in 0..600 {
            let (_, d) = self.api(Method::GET, &uri, Body::empty()).await;
            if d["status"] != "deploying" && d["status"] != "pending" {
                return d;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it's still deploying");
    }

    /// Serves an earlier deployment again.
    async fn back_to(&self, w: &World, d: &Value) {
        let id = d["id"].as_str().unwrap();
        let uri = format!("/projects/{}/deployments/{id}/activate", w.project);
        let (status, body) = self.api(Method::POST, &uri, Body::empty()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let uri = format!("/projects/{}/deployments/{id}", w.project);
        for _ in 0..200 {
            if self.api(Method::GET, &uri, Body::empty()).await.1["active"] == true {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let (_, d) = self.api(Method::GET, &uri, Body::empty()).await;
        panic!("it doesn't serve again: {d}");
    }

    fn client(&self) -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .resolve("gate.test", self.port)
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap()
    }

    fn url(&self, path: &str) -> String {
        format!("http://gate.test:{}{path}", self.port.port())
    }

    async fn get(&self, path: &str) -> (u16, String) {
        let r = self.client().get(self.url(path)).send().await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }

    async fn plate(&self, w: &World, plate: &str, by: &str) {
        self.engine.on_mqtt(
            &format!("{}/gw-1/plates", w.project),
            plate.as_bytes(),
            false,
        );
        let want = format!("{plate} by {by}");
        for _ in 0..200 {
            if self.get("/api/visits").await.1.contains(&want) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{want:?} isn't in {}", self.get("/api/visits").await.1);
    }

    /// What the project's instances are working on.
    async fn in_use(&self, w: &World) -> u64 {
        let uri = format!("/projects/{}/functions", w.project);
        let (_, s) = self.api(Method::GET, &uri, Body::empty()).await;
        let all = s["instances"].as_array().unwrap().iter();
        all.map(|i| i["in_use"].as_u64().unwrap()).sum()
    }

    async fn end(self) {
        let _ = self.stop.send(true);
        self.deploys.stop_functions().await;
    }
}

/// Asks for the version all the time, as callers do, and keeps what went wrong.
struct Callers {
    stop: Arc<AtomicBool>,
    asked: Arc<AtomicUsize>,
    wrong: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Callers {
    fn new(f: &Floord) -> Self {
        let (c, url) = (f.client(), f.url("/api/version"));
        let (stop, asked, wrong) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let (s, a, w) = (stop.clone(), asked.clone(), wrong.clone());
        let task = tokio::spawn(async move {
            while !s.load(Ordering::SeqCst) {
                let got = match c.get(&url).send().await {
                    Ok(r) if r.status() == 200 => None,
                    Ok(r) => Some(format!("{} {}", r.status(), r.text().await.unwrap())),
                    Err(e) => Some(format!("{e:?}")),
                };
                a.fetch_add(1, Ordering::SeqCst);
                w.lock().unwrap().extend(got);
                tokio::time::sleep(Duration::from_millis(3)).await;
            }
        });
        Self {
            stop,
            asked,
            wrong,
            task,
        }
    }

    async fn were_all_answered(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.task.await.unwrap();
        let wrong = self.wrong.lock().unwrap();
        let asked = self.asked.load(Ordering::SeqCst);
        assert!(
            wrong.is_empty(),
            "{} of {asked}: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(3)]
        );
        assert!(asked > 20, "only {asked}");
    }
}

fn said(d: &Value, what: &str) -> bool {
    let events = d["events"].as_array().unwrap();
    let mut texts = events.iter().filter_map(|e| e["message"].as_str());
    texts.any(|t| t.contains(what))
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_app_becomes_functions_and_goes_back(db: PgPool) {
    let w = World::new(db).await;
    let f = w.floord().await;
    w.create_database(&w.project).await;
    let variable = format!("/projects/{}/deploy-variables/production/LANE", w.project);
    let set = |v: &str| {
        f.api(
            Method::PUT,
            &variable,
            json!({ "value": v }).to_string().into(),
        )
    };
    assert_eq!(set("north").await.0, StatusCode::OK);

    let v0 = f.ship(&w, &app("v0")).await.unwrap();
    assert_eq!(f.get("/api/version").await, (200, "v0".into()));

    // The same target, as functions from now on: nobody notices.
    let callers = Callers::new(&f);
    let v1 = f.ship(&w, &functions("v1")).await.unwrap();
    assert_eq!(f.get("/api/version").await, (200, "v1".into()));
    assert!(said(&v1, "Migrated 0001 visits"), "{v1}");
    assert!(said(&v1, "none reaches GET /status"), "{v1}");
    assert_eq!(v1["artifact"]["functions"]["handlers"], 1);
    f.plate(&w, "LEA-1", "v1").await;

    // It's told who it is, and new variables without a deploy.
    for (name, is) in [
        ("FLOOR_ENV", "production"),
        ("FLOOR_ISSUER", ISSUER),
        ("FLOOR_PROJECT", &w.project),
        ("FLOOR_DEPLOYMENT", v1["id"].as_str().unwrap()),
        ("LANE", "north"),
        ("FLOORD_DATABASE__URL", ""),
    ] {
        assert_eq!(f.get(&format!("/api/env/{name}")).await.1, is, "{name}");
    }
    assert!(f.get("/api/env/FLOOR_JWKS").await.1.contains("\"keys\""));
    assert_eq!(set("south").await.0, StatusCode::OK);
    assert_eq!(f.get("/api/env/LANE").await.1, "south");
    // And a new password for its database, whose old one is no good any more.
    let old = f.get("/api/env/DATABASE_URL").await.1;
    floor_data::databases::rotate_password(&w.data, &w.project, "test")
        .await
        .unwrap();
    let new = f.get("/api/env/DATABASE_URL").await.1;
    assert!(new.starts_with("postgres://") && new != old);
    assert_eq!(
        f.get("/api/visits").await,
        (200, r#"["LEA-1 by v1"]"#.into())
    );

    // What's no good says so, and the version before serves on.
    let mut bad = functions("bad");
    bad.manifest.as_mut().unwrap()["events"][0]["mqtt"] = json!("/plates");
    let why = f.ship(&w, &bad).await.unwrap_err();
    assert!(why.contains("\"plates\""), "{why}");
    let mut bad = functions("bad");
    bad.manifest.as_mut().unwrap()["entry"] = json!("dist/server.js");
    let why = f.ship(&w, &bad).await.unwrap_err();
    assert!(why.contains("has no dist/server.js"), "{why}");
    let exits = Release {
        mode: "exits",
        ..functions("bad")
    };
    let why = f.ship(&w, &exits).await.unwrap_err();
    assert!(
        why.contains("doesn't start") && why.contains("LANE_KEY isn't set"),
        "{why}"
    );
    let mut bad = functions("bad");
    bad.migrations
        .push(("0002_lanes", "ALTER TABLE lanes ADD x int"));
    let why = f.ship(&w, &bad).await.unwrap_err();
    assert!(
        why.contains("0002 lanes") && why.contains("lanes\" does not exist"),
        "{why}"
    );
    let mut bad = functions("bad");
    bad.migrations[0].1 = "CREATE TABLE visits (id int)";
    let why = f.ship(&w, &bad).await.unwrap_err();
    assert!(why.contains("0001 visits changed after it ran"), "{why}");
    // Its SQL can't make floord hold what it answers, or write it all down.
    for (sql, says) in [
        (
            "DO $$ BEGIN RAISE EXCEPTION '%', repeat('x', 5000000); END $$",
            "xxx",
        ),
        ("SELECT repeat('x', 30000000)", "answered with over 16 MB"),
    ] {
        let mut bad = functions("bad");
        bad.migrations.push(("0002_big", sql));
        let why = f.ship(&w, &bad).await.unwrap_err();
        assert!(
            why.contains(says) && why.len() < 2_200,
            "{} bytes",
            why.len()
        );
    }
    let second = Release {
        target: "other",
        hostname: "gate.test/other",
        ..functions("bad")
    };
    let why = f.ship(&w, &second).await.unwrap_err();
    assert!(why.contains("its target api already"), "{why}");
    assert_eq!(f.get("/api/version").await, (200, "v1".into()));
    f.plate(&w, "LEA-2", "v1").await;

    // The next one, and back again.
    let mut v2 = functions("v2");
    v2.migrations
        .push(("0002_lane", "ALTER TABLE visits ADD lane text"));
    let v2 = f.ship(&w, &v2).await.unwrap();
    assert!(
        said(&v2, "Migrated 0002 lane") && !said(&v2, "0001"),
        "{v2}"
    );
    assert_eq!(f.get("/api/version").await, (200, "v2".into()));
    f.plate(&w, "LEA-3", "v2").await;
    f.back_to(&w, &v1).await;
    assert_eq!(f.get("/api/version").await, (200, "v1".into()));
    f.plate(&w, "LEA-4", "v1").await;

    // And back to being an app.
    f.back_to(&w, &v0).await;
    assert_eq!(f.get("/api/version").await, (200, "v0".into()));
    callers.were_all_answered().await;
    assert!(f.engine.functions().live(&w.project).is_none());

    // floord restarts: what served serves, from the first request and event on.
    f.back_to(&w, &v2).await;
    f.end().await;
    let f = w.floord().await;
    f.plate(&w, "LEA-5", "v2").await;
    let status = format!("/projects/{}/functions", w.project);
    let (_, s) = f.api(Method::GET, &status, Body::empty()).await;
    assert_eq!(s["live"]["deployment"], v2["id"]);
    assert_eq!(s["events"]["handlers"][0]["ok"], 1, "{s}");
    assert_eq!(s["instances"][0]["state"], "running", "{s}");

    // What they used, once it's written.
    floor_core::meter::flush(&w.db).await.unwrap();
    let (_, s) = f.api(Method::GET, &status, Body::empty()).await;
    let used = |k: &str| -> i64 {
        let days = s["usage"].as_array().unwrap().iter();
        days.map(|d| d[k].as_i64().unwrap()).sum()
    };
    assert!(used("calls") >= 5 && used("starts") >= 4, "{s}");
    assert!(used("cpu_ms") > 0, "{s}");

    let target = format!("/projects/{}/targets/api", w.project);
    let (code, _) = f.api(Method::DELETE, &target, Body::empty()).await;
    assert!(code.is_success());
    assert_eq!(f.get("/api/version").await.0, 404);
    let (_, s) = f.api(Method::GET, &status, Body::empty()).await;
    assert!(s["live"].is_null() && s["events"].is_null(), "{s}");

    // Its project is deleted: its instance ends with whatever it's doing, and its files go.
    f.back_to(&w, &v2).await;
    let (c, url) = (f.client(), f.url("/api/slow"));
    let slow = tokio::spawn(async move { c.get(url).send().await });
    let (run, apps) = (w.dir.join("run"), w.dir.join("apps"));
    let instances = || {
        let names = std::fs::read_dir(&run).unwrap();
        let names = names.map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.parse::<u32>().is_ok()).count()
    };
    while f.in_use(&w).await == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(instances(), 1);
    floor_data::databases::delete(&w.data, &w.project, "test")
        .await
        .unwrap();
    floor_core::projects::delete(&w.db, &w.project)
        .await
        .unwrap();
    let due = floor_core::projects::leftovers(&w.db).await.unwrap();
    let began = std::time::Instant::now();
    f.deploys
        .forget_project(&w.project, &due[0].leftovers.apps)
        .await
        .unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "it waited");
    assert_eq!(instances(), 0);
    assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 0);
    assert!(f.engine.functions().live(&w.project).is_none());
    assert_ne!(slow.await.unwrap().unwrap().status(), 200);
    assert_eq!(f.get("/api/version").await.0, 404);
    f.end().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_call_is_kept_with_who_and_what_it_printed(db: PgPool) {
    let w = World::new(db).await;
    let f = w.floord().await;
    w.create_database(&w.project).await;
    f.ship(&w, &functions("v1")).await.unwrap();
    f.plate(&w, "LEA-1", "v1").await;

    let secrets = SecretBox::from_base64(KEY).unwrap();
    let key = floor_identity::keys::active(&w.db, &secrets).await.unwrap();
    let token = |project: &str| {
        let exp = time::OffsetDateTime::now_utc().unix_timestamp() + 60;
        let claims = json!({
            "iss": ISSUER, "sub": "device:x", "exp": exp, "project": project,
            "token_use": "device", "hardware_id": "gw-1",
        });
        floor_identity::keys::sign(&key, &claims).unwrap()
    };
    let say = async |word: &str, token: String| {
        let url = f.url(&format!("/api/say/{word}?key=s3cret"));
        let r = f.client().get(url).header("user-agent", "gw/2");
        r.bearer_auth(token).send().await.unwrap().status()
    };
    // (A line that doesn't say whose it is could be the event's, for a moment after it.)
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(say("hello", token(&w.project)).await, 418);
    // Another project's token isn't somebody here.
    assert_eq!(say("psst", token("other")).await, 418);

    let calls = format!("/projects/{}/functions/calls", w.project);
    let look = async |q: &str| {
        f.api(Method::GET, &format!("{calls}{q}"), Body::empty())
            .await
            .1
    };
    let (hello, psst) = ("?kind=request&q=say/hello", "?result=rejected&q=psst");
    // While they're in memory, and once they're written.
    for _ in 0..2 {
        let page = look(hello).await;
        let (c, id) = (&page["calls"][0], page["calls"][0]["id"].as_str().unwrap());
        assert_eq!(page["calls"].as_array().unwrap().len(), 1, "{page}");
        assert_eq!(
            (&c["what"], &c["method"], &c["status"], &c["result"]),
            (
                &json!("/api/say/hello"),
                &json!("GET"),
                &json!(418),
                &json!("rejected")
            )
        );
        let one = look(&format!("/{id}")).await;
        assert_eq!(one["caller"]["kind"], "device", "{one}");
        assert_eq!(
            (&one["caller"]["id"], &one["agent"]),
            (&json!("gw-1"), &json!("gw/2"))
        );
        let lines = one["lines"].as_array().unwrap();
        let texts: Vec<_> = lines.iter().map(|l| l["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["hello", "hello, marked"]);
        assert_eq!(
            (&lines[0]["level"], &lines[1]["level"]),
            (&Value::Null, &json!("error"))
        );
        assert!(!one.to_string().contains("s3cret"));

        let id = look(psst).await["calls"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(look(&format!("/{id}")).await["caller"], Value::Null);

        // The event before them, with what the handler got.
        let page = look("?kind=mqtt").await;
        let (c, id) = (&page["calls"][0], page["calls"][0]["id"].as_str().unwrap());
        assert_eq!((&c["about"], &c["result"]), (&json!("gw-1"), &json!("ok")));
        let one = look(&format!("/{id}")).await;
        assert!(one["body"].as_str().unwrap().contains("LEA-1"), "{one}");
        assert!(one["instance_since"].is_string() && one["ran_ms"].as_i64() > Some(0));
        f.engine.functions().calls().unwrap().finish().await;
    }
    // The project's own lines say whose they are, without the mark.
    let (_, s) = f
        .api(
            Method::GET,
            &format!("/projects/{}/functions", w.project),
            Body::empty(),
        )
        .await;
    let lines = s["lines"].as_array().unwrap();
    let marked = lines.iter().find(|l| l["text"] == "hello, marked").unwrap();
    assert!(marked["call"].is_string() && marked["level"] == "error");
    assert_eq!(
        (&s["live"]["target"], &s["held_back"]),
        (&json!("api"), &Value::Null)
    );

    let bad = format!("{calls}?result=bad");
    assert_eq!(f.api(Method::GET, &bad, Body::empty()).await.0, 422);
    let none = format!("{calls}/{}", Uuid::now_v7());
    assert_eq!(f.api(Method::GET, &none, Body::empty()).await.0, 404);

    floor_data::databases::delete(&w.data, &w.project, "test")
        .await
        .unwrap();
    f.end().await;
}

/// A release whose code says who may do what.
fn who(version: &'static str, permissions: Value) -> Release {
    let mut r = functions(version);
    let m = r.manifest.as_mut().unwrap();
    m["permissions"] = permissions;
    m["routes"].as_array_mut().unwrap().push(json!({
        "method": "POST", "path": "/api/gates/{lane}/open", "access": { "can": "gates:open" },
    }));
    r
}

/// What each organization role may do, without Floor's own permissions.
async fn org_roles(db: &PgPool, project: Uuid) -> Value {
    let settings = floor_auth::settings::get(db, project).await.unwrap().orgs;
    let roles = floor_auth::code::with(db, project, &settings)
        .await
        .unwrap();
    let own = |r: floor::api::AuthRole| {
        let mut p = r.permissions;
        p.retain(|p| !p.starts_with("sys:"));
        (r.key, json!(p))
    };
    Value::Object(roles.roles.into_iter().map(own).collect())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deploy_gives_roles_what_its_code_says_and_shows_it(db: PgPool) {
    use floor::api::{AuthOrgSettings, AuthPermissionsFrom, CreateAuthPermission, SaveAuthRole};
    use floor_auth::{code, orgs, settings};

    let w = World::new(db).await;
    let f = w.floord().await;
    w.create_database(&w.project).await;
    let db = &w.db;
    let project = floor_core::projects::id_for_slug(db, &w.project)
        .await
        .unwrap();
    let on = AuthOrgSettings::default();
    for (role, people) in [("admin", 1), ("guard", 2), ("user", 0)] {
        sqlx::query("INSERT INTO identity.project_roles (project_id, role) VALUES ($1, $2)")
            .bind(project)
            .bind(role)
            .execute(db)
            .await
            .unwrap();
        for n in 0..people {
            sqlx::query(
                "INSERT INTO auth.users (id, project_id, email, name, role) VALUES ($1, $2, $3, $3, $4)",
            )
            .bind(Uuid::now_v7())
            .bind(project)
            .bind(format!("{role}{n}@gate.test"))
            .bind(role)
            .execute(db)
            .await
            .unwrap();
        }
    }
    let role = |key: &str, permissions: Option<Vec<String>>| SaveAuthRole {
        key: key.into(),
        permissions,
        ..Default::default()
    };
    let make =
        |key: &'static str| orgs::save_role(db, project, key, role(key, None), true, &on, "ali");
    make("technician").await.unwrap();
    // Set by hand, before the code said anything.
    for key in ["gates:open", "gates:close"] {
        let p = CreateAuthPermission {
            key: key.into(),
            ..Default::default()
        };
        orgs::create_permission(db, project, p, &on).await.unwrap();
    }
    let by_hand = |perms: &[&str]| {
        let perms = perms.iter().map(|p| (*p).to_owned()).collect();
        role("technician", Some(perms))
    };
    orgs::save_role(
        db,
        project,
        "technician",
        by_hand(&["gates:close"]),
        false,
        &on,
        "ali",
    )
    .await
    .unwrap();

    // Code that names no organization role leaves them alone. Nothing to compare with yet.
    let v1 = who(
        "v1",
        json!({ "gates:open": { "roles": ["admin", "guard"] } }),
    );
    let v1 = f.ship(&w, &v1).await.unwrap();
    assert!(!said(&v1, "Permissions:"), "{v1}");
    assert_eq!(
        org_roles(db, project).await["technician"],
        json!(["gates:close"])
    );

    // What people set in the console stays, until somebody chooses the code.
    let names = json!({
        "gates:open": {
            "roles": ["admin"], "limited": { "gaurd": ["own"] },
            "org_roles": ["technician", "driver"],
        },
        "gates:read": { "roles": [], "org_roles": ["technician", "member"] },
    });
    let v2 = f.ship(&w, &who("v2", names.clone())).await.unwrap();
    assert!(said(&v2, "so they stay as they are"), "{v2}");
    assert!(
        said(&v2, "Permissions: guard loses gates:open, 2 people"),
        "{v2}"
    );
    assert!(!said(&v2, "organization role technician loses"), "{v2}");
    assert_eq!(v2["permissions"]["console"], true);
    assert_eq!(
        org_roles(db, project).await["technician"],
        json!(["gates:close"])
    );
    let choose = async |from: Option<AuthPermissionsFrom>| {
        let mut all = settings::get(db, project).await.unwrap();
        all.orgs.permissions_from = from;
        settings::put(db, project, all, "ali").await.unwrap().orgs
    };
    // A client that doesn't know the setting leaves it.
    let console = choose(None).await;
    assert_eq!(console.permissions_from, Some(AuthPermissionsFrom::Console));
    let would = code::preview(db, project, &console, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(would.changes[1].lost, ["gates:close"]);
    let on = choose(Some(AuthPermissionsFrom::Code)).await;
    let v2 = f.ship(&w, &who("v2", names)).await.unwrap();
    for line in [
        "The code names the role \"gaurd\", which the project doesn't have. Did you mean \"guard\"?",
        "The code names the organization role \"driver\", which the project doesn't have",
    ] {
        assert!(said(&v2, line), "{line} isn't in {v2}");
    }
    assert_eq!(
        v2["permissions"]["unknown_org_roles"],
        json!([{ "role": "driver", "permissions": ["gates:open"] }])
    );
    assert_eq!(
        org_roles(db, project).await,
        json!({ "admin": [], "member": ["gates:read"], "technician": ["gates:open", "gates:read"] })
    );
    let known = code::with(db, project, &on).await.unwrap();
    let its = known.code.unwrap();
    assert!(its.decides);
    assert_eq!(its.permissions, ["gates:open", "gates:read"]);
    assert_eq!(its.releases[0].target, "api");
    assert_eq!(
        known.checks.unwrap()["gates:open"],
        ["POST /api/gates/{lane}/open"]
    );
    let change = &orgs::role_changes(db, project).await.unwrap()[0];
    assert!(change.release.is_none(), "a person chose the code");

    // The console can't change what it says, only Floor's own permissions and the roles.
    let refused = |e: floor_core::Error| {
        assert!(
            e.to_string().contains("the app's code says who has gates:"),
            "{e}"
        );
    };
    let save = |r: SaveAuthRole| orgs::save_role(db, project, "technician", r, false, &on, "ali");
    refused(save(by_hand(&["gates:close"])).await.unwrap_err());
    save(by_hand(&["gates:open", "gates:read", "sys:members:read"]))
        .await
        .unwrap();
    refused(
        orgs::undo_role_change(db, project, change.id, &on, "ali")
            .await
            .unwrap_err(),
    );
    let p = CreateAuthPermission {
        key: "gates:lock".into(),
        ..Default::default()
    };
    refused(
        orgs::create_permission(db, project, p, &on)
            .await
            .unwrap_err(),
    );
    // A role the code named before it was made has it from the start.
    let driver = orgs::save_role(
        db,
        project,
        "driver",
        role("driver", None),
        true,
        &on,
        "ali",
    )
    .await
    .unwrap();
    assert_eq!(driver.permissions, ["gates:open"]);

    // Staging has roles of its own; its deploys also say what they'd do in production.
    let staging = format!("{}-staging", w.project);
    let new = floor::api::CreateEnvironment {
        name: "staging".into(),
        hostnames: None,
    };
    floor_core::projects::create_environment(db, &w.project, new, None)
        .await
        .unwrap();
    w.create_database(&staging).await;
    let next = json!({
        "gates:open": { "roles": ["admin"], "limited": { "guard": ["own"] }, "org_roles": ["driver"] },
    });
    let mut r = who("v3", next.clone());
    r.hostname = "staging.gate.test/api";
    let d = f.ship_to(&w, &staging, &r).await.unwrap();
    for line in [
        "In production: guard would get gates:open (own), 2 people",
        "In production: organization role technician would lose gates:open and gates:read",
        "The code names the organization role \"driver\", which the project doesn't have",
    ] {
        assert!(said(&d, line), "{line} isn't in {d}");
    }
    assert!(!said(&d, "which production doesn't have"), "{d}");
    assert_eq!(
        d["permissions"]["production"]["org_roles"][1]["role"],
        "technician"
    );
    assert_eq!(
        org_roles(db, project).await["technician"],
        json!(["gates:open", "gates:read"])
    );
    // It had nothing by hand, so there the code decided at once.
    let id = floor_core::projects::id_for_slug(db, &staging)
        .await
        .unwrap();
    let from = settings::get(db, id).await.unwrap().orgs.permissions_from;
    assert_eq!(from, Some(AuthPermissionsFrom::Code));
    // The changes say so, though no role got or lost anything.
    let change = &orgs::role_changes(db, id).await.unwrap()[0];
    assert!(change.roles.is_empty());
    assert_eq!(json!(change.release.as_ref().unwrap().deployment), d["id"]);

    // Two targets add up: this one is an app, whose build wrote the file.
    let other = Release {
        target: "reports",
        hostname: "gate.test/reports",
        permissions: Some(json!({
            "permissions": { "reports:read": { "roles": ["admin"], "org_roles": ["member"] } },
            "checks": [{ "what": "GET /api/reports", "can": "reports:read" }],
        })),
        ..app("r1")
    };
    f.ship(&w, &other).await.unwrap();
    assert_eq!(
        org_roles(db, project).await,
        json!({
            "admin": [], "driver": ["gates:open"], "member": ["gates:read", "reports:read"],
            "technician": ["gates:open", "gates:read"],
        })
    );
    let target = format!("/projects/{}/targets/reports", w.project);
    assert!(
        f.api(Method::DELETE, &target, Body::empty())
            .await
            .0
            .is_success()
    );
    assert_eq!(
        org_roles(db, project).await["member"],
        json!(["gates:read"])
    );

    // With the console, a release changes nothing; back to the code, it does at once.
    let console = choose(Some(AuthPermissionsFrom::Console)).await;
    let hand = by_hand(&["gates:close"]);
    orgs::save_role(db, project, "technician", hand, false, &console, "ali")
        .await
        .unwrap();
    f.ship(&w, &who("v3", next)).await.unwrap();
    assert_eq!(
        org_roles(db, project).await["technician"],
        json!(["gates:close"])
    );
    choose(Some(AuthPermissionsFrom::Code)).await;
    assert_eq!(
        org_roles(db, project).await,
        json!({ "admin": [], "driver": ["gates:open"], "member": [], "technician": [] })
    );

    // A rollback brings back what the earlier release said.
    f.back_to(&w, &v2).await;
    let mut back = Value::Null;
    for _ in 0..100 {
        back = org_roles(db, project).await["technician"].clone();
        if back != json!([]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(back, json!(["gates:open", "gates:read"]));
    let change = &orgs::role_changes(db, project).await.unwrap()[0];
    let release = change.release.as_ref().unwrap();
    assert_eq!(json!(release.deployment), v2["id"]);
    assert_eq!(
        (release.commit.as_str(), release.file.as_str()),
        ("3f2c1ab", "permissions.rs")
    );

    // What Floor couldn't keep is refused before anything runs.
    let bad = who(
        "bad",
        json!({ "gates.lane:open": { "roles": [], "org_roles": ["guard"] } }),
    );
    let why = f.ship(&w, &bad).await.unwrap_err();
    assert!(why.contains("gates.lane:open"), "{why}");

    // Code that names none any more takes nothing away.
    let v4 = f.ship(&w, &who("v4", json!({}))).await.unwrap();
    assert!(said(&v4, "names no organization roles any more"), "{v4}");
    assert_eq!(
        org_roles(db, project).await["technician"],
        json!(["gates:open", "gates:read"])
    );
    for project in [&w.project, &staging] {
        floor_data::databases::delete(&w.data, project, "test")
            .await
            .unwrap();
    }
    f.end().await;
}
