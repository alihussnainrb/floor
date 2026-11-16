//! Workers end to end against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs),
//! with `tests/fixtures/hello.wasm`: the example in examples/workers/hello, built with
//! `cargo build --release --target wasm32-wasip2` (rebuild it when the example or the SDK
//! changes).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_runtime::{RuntimeConfig, RuntimeState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const HELLO: &[u8] = include_bytes!("fixtures/hello.wasm");

fn secrets() -> SecretBox {
    SecretBox::from_base64(KEY).unwrap()
}

fn app(db: PgPool, rt: RuntimeState) -> Router {
    let identity = IdentityState::new(db, AdminToken::new(ADMIN), secrets(), "http://floor.test");
    let project = floor_runtime::http::project_router(rt.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_runtime::http::operator_router(rt)
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project);
    Router::new()
        .nest("/v1", v1)
        .layer(axum::extract::DefaultBodyLimit::max(1024 * 1024))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Body,
    ct: &str,
) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", ct)
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(body)
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

async fn json(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let (s, b) = call(
        app,
        method,
        uri,
        Body::from(body.to_string()),
        "application/json",
    )
    .await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn invoke(app: &Router, method: Method, path: &str, body: &str) -> (StatusCode, String) {
    let (s, b) = call(
        app,
        method,
        &format!("/v1/projects/sl/workers/hello/invoke{path}"),
        Body::from(body.to_owned()),
        "text/plain",
    )
    .await;
    (s, String::from_utf8_lossy(&b).into_owned())
}

/// Poll until `f` is true (records reach Postgres in batches each second).
async fn eventually<F, Fut>(what: &str, mut f: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..100 {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

struct Setup {
    app: Router,
    rt: RuntimeState,
    data: floor_data::DataState,
    jobs: floor_jobs::JobsState,
    hub: Arc<floor_realtime::hub::Hub>,
}

async fn setup(db: &PgPool) -> Setup {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec!["sl.test".into()],
        },
    )
    .await
    .unwrap();
    let url = std::env::var("DATABASE_URL").unwrap();
    let data = floor_data::DataState::new(
        db.clone(),
        secrets(),
        floor_data::DataConfig {
            postgres_url: &url,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: None,
            backup_repository: None,
        },
    )
    .unwrap();
    let jobs = floor_jobs::JobsState::new(db.clone());
    let hub = Arc::new(floor_realtime::hub::Hub::default());
    let rt = RuntimeState::new(db.clone(), secrets(), RuntimeConfig::default())
        .unwrap()
        .with_data(data.clone())
        .with_jobs(jobs.clone())
        .with_hub(hub.clone());
    rt.start().await.unwrap();
    Setup {
        app: app(db.clone(), rt.clone()),
        rt,
        data,
        jobs,
        hub,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn deploy_invoke_limits_and_jobs(db: PgPool) {
    let s = setup(&db).await;
    let app = &s.app;

    // Not WebAssembly; then the real thing.
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/projects/sl/workers/hello/versions",
        Body::from("nope"),
        "application/wasm",
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/projects/sl/workers/hello/versions?message=first",
        Body::from(HELLO),
        "application/wasm",
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["number"], 1);
    assert_eq!(v["exports"], json!(["http", "jobs"]));
    assert_eq!(v["deployed_by"], "admin token");

    // HTTP, config (variables then secrets), KV.
    assert_eq!(
        invoke(app, Method::GET, "/", "").await,
        (StatusCode::OK, "Hello from sl/hello".into())
    );
    let (status, w) = json(
        app,
        Method::PUT,
        "/v1/projects/sl/workers/hello",
        json!({"vars": {"GREETING": "Salaam"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(
        invoke(app, Method::GET, "/", "").await.1,
        "Salaam from sl/hello"
    );
    floor_core::secrets::put(&db, &secrets(), "sl", "API_TOKEN", "s3cret")
        .await
        .unwrap();
    assert_eq!(
        invoke(app, Method::GET, "/config?name=API_TOKEN", "")
            .await
            .1,
        "s3cret"
    );
    assert_eq!(
        invoke(app, Method::GET, "/config?name=NOPE", "").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        invoke(app, Method::POST, "/kv?key=greeting", "hi there")
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        invoke(app, Method::GET, "/kv?key=greeting", "").await.1,
        "hi there"
    );
    let stored = floor_data::kv::get(&s.data, "sl", "greeting")
        .await
        .unwrap();
    assert_eq!(stored.value, b"hi there");

    // Realtime: a dashboard listening on app:alerts gets the message.
    let mut rx = s.hub.subscribe("sl");
    let (status, out) = invoke(
        app,
        Method::POST,
        "/publish?channel=app:alerts",
        r#"{"fault":"SL-1"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out, r#"{"listeners":1}"#);
    let msg = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(msg.channel, "app:alerts");
    assert_eq!(msg.data["fault"], "SL-1");
    assert_eq!(
        invoke(app, Method::POST, "/publish?channel=devices", "{}")
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Outbound HTTP to a private address is refused.
    let (status, out) = invoke(app, Method::GET, "/fetch?url=http://127.0.0.1:9/", "").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(out.contains("DestinationIpProhibited"), "{out}");

    // Standard output and error land in the log.
    assert_eq!(
        invoke(app, Method::GET, "/print", "").await.0,
        StatusCode::OK
    );

    // Limits: time, memory; and a panic.
    json(
        app,
        Method::PUT,
        "/v1/projects/sl/workers/hello",
        json!({"timeout_secs": 1, "memory_mb": 16}),
    )
    .await;
    let started = std::time::Instant::now();
    let (status, out) = invoke(app, Method::GET, "/spin", "").await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT, "{out}");
    assert!(out.contains("longer than 1 s"), "{out}");
    assert!(started.elapsed() < Duration::from_secs(5));
    let (status, out) = invoke(app, Method::GET, "/grow", "").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{out}");
    assert!(out.contains("16 MB"), "{out}");
    assert_eq!(
        invoke(app, Method::GET, "/panic", "").await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    // Still serving after all that.
    assert_eq!(invoke(app, Method::GET, "/", "").await.0, StatusCode::OK);

    // Jobs from a queue, enqueued by the worker itself; a failing one is retried.
    json(
        app,
        Method::PUT,
        "/v1/projects/sl/workers/hello",
        json!({"queue": "hello", "timeout_secs": 10}),
    )
    .await;
    let (status, out) = invoke(app, Method::POST, "/enqueue?queue=hello", r#"{"n":1}"#).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let data = s.data.clone();
    eventually("the job to run", || {
        let data = data.clone();
        async move {
            floor_data::kv::get(&data, "sl", "hello:last-job")
                .await
                .is_ok_and(|e| e.value == br#"{"n":1}"#)
        }
    })
    .await;
    let (_, out) = invoke(
        app,
        Method::POST,
        "/enqueue?queue=hello",
        r#"{"fail":true}"#,
    )
    .await;
    let failing: Value = serde_json::from_str(&out).unwrap();
    let id: uuid::Uuid = failing["job"].as_str().unwrap().parse().unwrap();
    let jobs = s.jobs.clone();
    eventually("the failing job to be retried", || {
        let jobs = jobs.clone();
        async move {
            floor_jobs::queues::get(&jobs, "sl", id)
                .await
                .is_ok_and(|j| {
                    j.last_error
                        .as_deref()
                        .is_some_and(|e| e.contains("asked to fail"))
                })
        }
    })
    .await;

    // What was recorded.
    let app2 = app.clone();
    eventually("invocations to be recorded", || {
        let app = app2.clone();
        async move {
            let (_, list) = json(
                &app,
                Method::GET,
                "/v1/projects/sl/workers/hello/invocations?limit=100",
                Value::Null,
            )
            .await;
            let list = list.as_array().cloned().unwrap_or_default();
            let has = |o: &str| list.iter().any(|i| i["outcome"] == o);
            has("ok")
                && has("timeout")
                && has("memory")
                && has("error")
                && list.iter().any(|i| i["trigger"] == "job")
        }
    })
    .await;
    let (_, failed) = json(
        app,
        Method::GET,
        "/v1/projects/sl/workers/hello/invocations?outcome=failed",
        Value::Null,
    )
    .await;
    assert!(
        failed
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["outcome"] != "ok")
    );
    let (_, logs) = json(
        app,
        Method::GET,
        "/v1/projects/sl/workers/hello/logs?limit=500",
        Value::Null,
    )
    .await;
    let text: Vec<String> = logs
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            format!(
                "{} {}",
                l["level"].as_str().unwrap(),
                l["message"].as_str().unwrap()
            )
        })
        .collect();
    for want in [
        "info GET /",
        "info to standard output",
        "warn to standard error",
        "asked to panic",
        "attempt 1",
    ] {
        assert!(
            text.iter().any(|t| t.contains(want)),
            "no {want:?} in {text:?}"
        );
    }

    // Versions: hold one back, roll forward and back.
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/projects/sl/workers/hello/versions?activate=false&message=second",
        Body::from(HELLO),
        "application/wasm",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["active"],
        false
    );
    let (_, detail) = json(
        app,
        Method::GET,
        "/v1/projects/sl/workers/hello",
        Value::Null,
    )
    .await;
    assert_eq!(detail["active_version"], 1);
    assert_eq!(detail["versions"].as_array().unwrap().len(), 2);
    let (status, w) = json(
        app,
        Method::POST,
        "/v1/projects/sl/workers/hello/versions/2/activate",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(w["active_version"], 2);
    assert_eq!(w["problem"], Value::Null);
    let (status, _) = json(
        app,
        Method::POST,
        "/v1/projects/sl/workers/hello/versions/9/activate",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Through the gateway: a worker route.
    gateway_route(&db, &s.rt).await;

    // The operator list, then removal.
    let (_, all) = json(app, Method::GET, "/v1/workers", Value::Null).await;
    assert_eq!(all[0]["name"], "hello");
    assert_eq!(all[0]["exports"], json!(["http", "jobs"]));
    let (status, _) = call(
        app,
        Method::DELETE,
        "/v1/projects/sl/workers/hello",
        Body::empty(),
        "text/plain",
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        invoke(app, Method::GET, "/", "").await.0,
        StatusCode::NOT_FOUND
    );
}

fn free_port() -> SocketAddr {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

async fn gateway_route(db: &PgPool, rt: &RuntimeState) {
    let https = free_port();
    let mut cfg = floor_gateway::GatewayConfig::off("http://127.0.0.1:9".into());
    cfg.https = Some(https);
    let gw = floor_gateway::GatewayState::new(db.clone(), secrets(), cfg)
        .unwrap()
        .with_workers(Arc::new(rt.clone()));
    floor_gateway::routes::create(
        &gw,
        floor::api::CreateRoute {
            hostname: "sl.test".into(),
            path_prefix: "/w".into(),
            project: Some("sl".into()),
            kind: floor::api::RouteKind::Worker,
            upstreams: vec![],
            redirect_to: None,
            worker: Some("hello".into()),
            strip_prefix: true,
            rate_limit: None,
            note: String::new(),
        },
    )
    .await
    .unwrap();
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    gw.spawn_workers();
    let server = tokio::spawn(gw.clone().serve(stop_rx));
    let c = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .resolve("sl.test", https)
        .build()
        .unwrap();
    let url = format!("https://sl.test:{}/w/echo?x=1", https.port());
    let mut answer = None;
    for _ in 0..100 {
        if let Ok(r) = c.get(&url).send().await {
            answer = Some(r);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let r = answer.expect("the gateway answered");
    assert_eq!(r.status(), StatusCode::OK);
    let seen: Value = r.json().await.unwrap();
    assert_eq!(seen["query"], "x=1");
    assert_eq!(seen["forwarded_for"], "127.0.0.1");
    assert!(seen["host"].as_str().unwrap().starts_with("sl.test"));
    let missing = c
        .get(format!("https://sl.test:{}/other", https.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    stop_tx.send(true).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
}
