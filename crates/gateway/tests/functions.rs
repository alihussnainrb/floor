//! Requests to a project's functions through the gateway: a real listener, a real Unix socket,
//! and a stand-in for who starts instances.
#![cfg(unix)]

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode};
use axum::routing::{any, get};
use floor::api::{CreateProject, CreateRoute, RouteKind};
use floor_core::{MIGRATOR, SecretBox};
use floor_gateway::functions::{Asked, Functions, Hold, Open, Refused};
use floor_gateway::{GatewayConfig, GatewayState, routes};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

/// One instance, already running.
struct Stand {
    socket: PathBuf,
    within: Duration,
    opened: AtomicUsize,
    in_use: Arc<AtomicUsize>,
    refuse: Mutex<Option<Refused>>,
    asked: Mutex<Vec<String>>,
    went: Arc<Mutex<Vec<String>>>,
}

impl Stand {
    /// How the last one went.
    fn last(&self) -> String {
        self.went.lock().unwrap().last().cloned().unwrap()
    }
}

struct Use {
    in_use: Arc<AtomicUsize>,
    went: Arc<Mutex<Vec<String>>>,
    how: String,
}

impl Hold for Use {
    fn answered(&mut self, status: StatusCode) {
        self.how = status.as_u16().to_string();
    }

    fn failed(&mut self, status: StatusCode, why: &str) {
        self.how = format!("{} {why}", status.as_u16());
    }
}

impl Drop for Use {
    fn drop(&mut self) {
        self.went
            .lock()
            .unwrap()
            .push(std::mem::take(&mut self.how));
        self.in_use.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Functions for Stand {
    fn open<'a>(
        &'a self,
        _: Uuid,
        asked: Asked<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<Open, Refused>> + Send + 'a>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(format!(
                "{} {} {} {}",
                asked.method,
                asked.path,
                asked.token.unwrap_or("-"),
                asked.agent.unwrap_or("-")
            ));
            self.opened.fetch_add(1, Ordering::SeqCst);
            if let Some(r) = self.refuse.lock().unwrap().clone() {
                return Err(r);
            }
            self.in_use.fetch_add(1, Ordering::SeqCst);
            Ok(Open {
                socket: self.socket.clone(),
                within: self.within,
                header: Some((
                    HeaderName::from_static("x-floor-call"),
                    HeaderValue::from_static("call-1"),
                )),
                hold: Box::new(Use {
                    in_use: self.in_use.clone(),
                    went: self.went.clone(),
                    how: "left".into(),
                }),
            })
        })
    }
}

/// What the function does.
fn function(more: Arc<tokio::sync::Notify>) -> Router {
    async fn echo(req: Request<Body>) -> axum::Json<Value> {
        let h: &HeaderMap = req.headers();
        let headers: serde_json::Map<String, Value> = h
            .iter()
            .map(|(k, v)| (k.to_string(), json!(v.to_str().unwrap())))
            .collect();
        let (method, path) = (req.method().to_string(), req.uri().to_string());
        let body = axum::body::to_bytes(req.into_body(), 1 << 20)
            .await
            .unwrap();
        axum::Json(json!({
            "method": method, "path": path, "headers": headers, "body": body.len(),
        }))
    }
    let stream = move || {
        let more = more.clone();
        async move {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(1);
            tokio::spawn(async move {
                let _ = tx.send(Ok("one ".into())).await;
                more.notified().await;
                let _ = tx.send(Ok("two".into())).await;
            });
            Body::from_stream(futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx)))
        }
    };
    Router::new()
        .route("/stream", get(stream))
        .route(
            "/slow",
            get(|| async { tokio::time::sleep(Duration::from_secs(30)).await }),
        )
        .fallback(any(echo))
}

async fn is(n: usize, in_use: &AtomicUsize) {
    for _ in 0..200 {
        if in_use.load(Ordering::SeqCst) == n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{} in use, not {n}", in_use.load(Ordering::SeqCst));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_request_holds_the_instance_until_its_answer_is_sent(db: PgPool) {
    let input = CreateProject {
        slug: "gate".into(),
        name: "Gate".into(),
        hostnames: vec!["gate.test".into()],
    };
    floor_core::projects::create(&db, input).await.unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut config = GatewayConfig::off("http://127.0.0.1:9".into());
    config.http = Some(port);
    config.redirect_http = false;
    let gw = GatewayState::new(db, SecretBox::from_base64(KEY).unwrap(), config).unwrap();
    let route = routes::create(
        &gw,
        CreateRoute {
            hostname: "gate.test".into(),
            path_prefix: "/".into(),
            project: Some("gate".into()),
            kind: RouteKind::Functions,
            upstreams: vec![],
            redirect_to: None,
            strip_prefix: false,
            rate_limit: None,
            note: String::new(),
        },
    )
    .await
    .unwrap();
    // Nobody runs functions here yet: the route says so.
    assert!(route.problem.unwrap().contains("functions are off"));

    let dir = std::env::temp_dir().join(format!("floor-gw-{}", Uuid::now_v7().simple()));
    std::fs::create_dir(&dir).unwrap();
    let socket = dir.join("fn.sock");
    let more = Arc::new(tokio::sync::Notify::new());
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let app = function(more.clone());
    let serving = tokio::spawn(async move { axum::serve(listener, app).await });
    let stand = Arc::new(Stand {
        socket,
        within: Duration::from_millis(500),
        opened: AtomicUsize::new(0),
        in_use: Arc::default(),
        refuse: Mutex::default(),
        asked: Mutex::default(),
        went: Arc::default(),
    });
    gw.set_functions(stand.clone());
    let list = routes::list(&gw, None).await.unwrap();
    assert_eq!(list[0].problem, None);

    let (stop, stopped) = tokio::sync::watch::channel(false);
    let server = tokio::spawn(gw.clone().serve(stopped));
    let c = reqwest::Client::builder()
        .no_proxy()
        .resolve("gate.test", port)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = |path: &str| format!("http://gate.test:{}{path}", port.port());
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(port).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // As it came, with who's asking and without what only Floor may say. An upgrade isn't passed
    // on: the function sees an ordinary request.
    let r = c
        .post(url("/api/visits?lane=2"))
        .header("authorization", "Bearer x")
        .header("user-agent", "curl/8")
        .header("x-floor-org", "somebody-elses")
        .header("x-floor-call", "somebody-elses")
        .header("x-forwarded-for", "6.6.6.6")
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .body("12345")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let id = r.headers()["x-request-id"].to_str().unwrap().to_owned();
    let seen: Value = r.json().await.unwrap();
    assert_eq!(seen["method"], "POST");
    assert_eq!(seen["path"], "/api/visits?lane=2");
    assert_eq!(seen["body"], 5);
    let h = &seen["headers"];
    assert_eq!(h["authorization"], "Bearer x");
    assert_eq!(h["host"], format!("gate.test:{}", port.port()));
    assert_eq!(h["x-request-id"], id.as_str());
    assert_eq!(h["x-forwarded-for"], "127.0.0.1");
    for gone in ["x-floor-org", "upgrade"] {
        assert_eq!(h[gone], Value::Null, "{gone}");
    }
    is(0, &stand.in_use).await;
    // Which call it is only Floor says; and its query stays out of what's told about it.
    assert_eq!(h["x-floor-call"], "call-1");
    assert_eq!(stand.asked.lock().unwrap()[0], "POST /api/visits x curl/8");
    assert_eq!(stand.last(), "200");

    // Floor's own side of it doesn't even start it.
    let before = stand.opened.load(Ordering::SeqCst);
    for path in ["/_floor/events/x", "//%5Ffloor/events/x"] {
        let r = c.post(url(path)).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(stand.opened.load(Ordering::SeqCst), before);

    // A stream: in use until it ends, and past the time its answer had to start in.
    let mut r = c.get(url("/stream")).send().await.unwrap();
    assert_eq!(r.chunk().await.unwrap().unwrap(), "one ");
    tokio::time::sleep(Duration::from_millis(600)).await;
    is(1, &stand.in_use).await;
    more.notify_one();
    assert_eq!(r.chunk().await.unwrap().unwrap(), "two");
    assert_eq!(r.chunk().await.unwrap(), None);
    is(0, &stand.in_use).await;
    // Or until the caller leaves.
    let r = c.get(url("/stream")).send().await.unwrap();
    is(1, &stand.in_use).await;
    drop(r);
    is(0, &stand.in_use).await;
    // (Leaving a stream is how one ends.)
    assert_eq!(stand.last(), "200");

    // Too slow.
    let r = c.get(url("/slow")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::GATEWAY_TIMEOUT);
    is(0, &stand.in_use).await;
    assert_eq!(stand.last(), "504 no answer within 0 s");
    // The caller didn't wait for it.
    let hasty = c.get(url("/slow")).timeout(Duration::from_millis(100));
    assert!(hasty.send().await.unwrap_err().is_timeout());
    is(0, &stand.in_use).await;
    assert_eq!(stand.last(), "left");

    // Refused, with what the caller can do about it.
    *stand.refuse.lock().unwrap() = Some(Refused {
        status: StatusCode::TOO_MANY_REQUESTS,
        code: "too_many",
        message: "Too many requests.",
        retry_after: Some(1),
    });
    let r = c.get(url("/")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(r.headers()["retry-after"], "1");
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"]["code"], "too_many");
    *stand.refuse.lock().unwrap() = None;

    // The instance is gone, and its place not taken yet.
    serving.abort();
    let _ = serving.await;
    std::fs::remove_dir_all(&dir).unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    let r = c.get(url("/")).send().await.unwrap();
    assert!(r.status().is_server_error(), "{}", r.status());
    is(0, &stand.in_use).await;
    assert!(
        stand.last().starts_with(r.status().as_str()),
        "{}",
        stand.last()
    );

    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}
