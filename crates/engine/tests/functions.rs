//! Functions' events, against a stand-in function served over HTTP and with fake services: no
//! database, broker or sandbox.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use base64::Engine as _;
use floor::link::{Call, Reply};
use floor_core::SecretBox;
use floor_engine::functions::manifest::Manifest;
use floor_engine::functions::{FunctionsConfig, FunctionsStatus, Instance, Instances, Upstream};
use floor_engine::functions::{HandlerCounts, Version};
use floor_engine::services::BoxFut;
use floor_engine::{ChannelSpec, ClaimedJob, CronSpec, EngineConfig, EngineState, JobRef};
use floor_engine::{ProjectEvent, Services, Who};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use uuid::Uuid;

const SECRET: &str = "whsec_test";

/// What became of a job: `done`, or how it went back.
#[derive(Debug, Clone, PartialEq)]
enum Over {
    Done,
    Failed(String),
    Rejected(String),
    Released(String),
}

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(Who, Call)>>,
    devices: Mutex<HashMap<String, mpsc::UnboundedReceiver<(String, String)>>>,
    events: Mutex<HashMap<String, mpsc::UnboundedReceiver<ProjectEvent>>>,
    orgs: Mutex<HashMap<String, String>>,
    jobs: Mutex<VecDeque<ClaimedJob>>,
    /// What became of each.
    over: Mutex<Vec<(Uuid, Over)>>,
    crons: Mutex<Vec<Vec<String>>>,
    channels: Mutex<Vec<Vec<String>>>,
    closed: Mutex<Vec<Who>>,
}

impl Fake {
    fn over(&self, id: Uuid, how: Over) {
        self.over.lock().unwrap().push((id, how));
    }
}

impl Services for Fake {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((who.clone(), call.clone()));
            match call {
                Call::Secret { name } if name == "missing" => {
                    Err("not_found: no such secret".into())
                }
                Call::RealtimePublish { .. } => Ok(Reply::Delivered(3)),
                _ => Ok(Reply::Done),
            }
        })
    }

    fn is_project<'a>(&'a self, _: &'a str, _: Uuid) -> BoxFut<'a, Result<bool, String>> {
        Box::pin(async { Ok(true) })
    }

    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>> {
        self.devices.lock().unwrap().remove(project)
    }

    fn project_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<ProjectEvent>> {
        self.events.lock().unwrap().remove(project)
    }

    fn device_orgs<'a>(
        &'a self,
        _who: &'a Who,
        devices: &'a [String],
    ) -> BoxFut<'a, Result<HashMap<String, String>, String>> {
        Box::pin(async move {
            let orgs = self.orgs.lock().unwrap();
            Ok(devices
                .iter()
                .filter_map(|d| Some((d.clone(), orgs.get(d)?.clone())))
                .collect())
        })
    }

    fn claim_jobs<'a>(
        &'a self,
        _project: &'a str,
        queue: &'a str,
        limit: u32,
    ) -> BoxFut<'a, Result<Vec<ClaimedJob>, String>> {
        Box::pin(async move {
            let taken: Vec<ClaimedJob> = {
                let mut q = self.jobs.lock().unwrap();
                let (mine, rest): (VecDeque<_>, _) =
                    q.drain(..).partition(|j| j.job.queue == queue);
                *q = rest;
                let mut mine = mine;
                let n = (limit as usize).min(mine.len());
                let taken = mine.drain(..n).collect();
                q.extend(mine);
                taken
            };
            if taken.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok(taken)
        })
    }

    fn finish_job<'a>(
        &'a self,
        _project: &'a str,
        job: JobRef,
        error: Option<String>,
    ) -> BoxFut<'a, ()> {
        Box::pin(async move { self.over(job.id, error.map_or(Over::Done, Over::Failed)) })
    }

    fn reject_job<'a>(&'a self, _project: &'a str, job: JobRef, why: String) -> BoxFut<'a, ()> {
        Box::pin(async move { self.over(job.id, Over::Rejected(why)) })
    }

    fn release_job<'a>(
        &'a self,
        _project: &'a str,
        job: JobRef,
        _after: Duration,
        why: String,
    ) -> BoxFut<'a, ()> {
        Box::pin(async move { self.over(job.id, Over::Released(why)) })
    }

    fn sync_cron<'a>(
        &'a self,
        _project: &'a str,
        crons: &'a [CronSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let names = crons.iter().map(|c| c.name.clone()).collect();
            self.crons.lock().unwrap().push(names);
            Ok(())
        })
    }

    fn sync_channels<'a>(
        &'a self,
        _project: &'a str,
        channels: &'a [ChannelSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let names = channels.iter().map(|c| c.name.clone()).collect();
            self.channels.lock().unwrap().push(names);
            Ok(())
        })
    }

    fn link_closed<'a>(&'a self, who: &'a Who) -> BoxFut<'a, ()> {
        Box::pin(async move { self.closed.lock().unwrap().push(who.clone()) })
    }
}

/// An event as the function got it.
#[derive(Debug, Clone)]
struct Got {
    handler: String,
    id: String,
    kind: String,
    attempt: u32,
    body: Value,
}

impl Got {
    /// An MQTT message's text.
    fn text(&self) -> &str {
        self.body["text"].as_str().unwrap_or_default()
    }
}

type Answers = Arc<Mutex<Box<dyn Fn(&Got) -> (u16, Duration) + Send>>>;

/// The function: checks each event's signature, records it, and answers as it's told to.
struct Function {
    at: std::net::SocketAddr,
    got: mpsc::UnboundedReceiver<Got>,
    answers: Answers,
    /// Events being handled now, and the most there have been.
    running: Arc<(AtomicUsize, AtomicUsize)>,
    server: tokio::task::JoinHandle<()>,
}

fn signed(headers: &HeaderMap, handler: &str, body: &[u8]) -> bool {
    let h = |n: &str| headers.get(n).unwrap().to_str().unwrap();
    let sig = h("floor-signature");
    let (t, v1) = sig
        .strip_prefix("t=")
        .and_then(|s| s.split_once(",v1="))
        .unwrap();
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(
        format!(
            "{t}\n{}\n{handler}\n{}\n{}\n",
            h("floor-event-id"),
            h("floor-event-type"),
            h("floor-attempt")
        )
        .as_bytes(),
    );
    mac.update(body);
    let fresh = (OffsetDateTime::now_utc().unix_timestamp() - t.parse::<i64>().unwrap()).abs() < 5;
    fresh && hex::encode(mac.finalize().into_bytes()) == v1
}

async fn function() -> Function {
    let (tx, got) = mpsc::unbounded_channel();
    let answers: Answers = Arc::new(Mutex::new(Box::new(|_| (200, Duration::ZERO))));
    let running = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let (a, r) = (answers.clone(), running.clone());
    let app = axum::Router::new().route(
        "/_floor/events/{name}",
        axum::routing::post(
            move |axum::extract::Path(name): axum::extract::Path<String>,
                  headers: HeaderMap,
                  body: bytes::Bytes| async move {
                if !signed(&headers, &name, &body) {
                    return (StatusCode::UNAUTHORIZED, "bad signature".to_owned());
                }
                let h = |n: &str| headers.get(n).unwrap().to_str().unwrap().to_owned();
                let got = Got {
                    handler: name,
                    id: h("floor-event-id"),
                    kind: h("floor-event-type"),
                    attempt: h("floor-attempt").parse().unwrap(),
                    body: serde_json::from_slice(&body).unwrap(),
                };
                let (status, takes) = (a.lock().unwrap())(&got);
                tx.send(got).unwrap();
                let now = r.0.fetch_add(1, Ordering::SeqCst) + 1;
                r.1.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(takes).await;
                r.0.fetch_sub(1, Ordering::SeqCst);
                (
                    StatusCode::from_u16(status).unwrap(),
                    format!("answered {status}"),
                )
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Function {
        at,
        got,
        answers,
        running,
        server,
    }
}

impl Function {
    fn answer(&self, f: impl Fn(&Got) -> (u16, Duration) + Send + 'static) {
        *self.answers.lock().unwrap() = Box::new(f);
    }

    async fn next(&mut self) -> Got {
        tokio::time::timeout(Duration::from_secs(3), self.got.recv())
            .await
            .expect("no event came")
            .unwrap()
    }

    async fn nothing(&mut self) {
        if let Ok(Some(g)) = tokio::time::timeout(Duration::from_millis(150), self.got.recv()).await
        {
            panic!("expected nothing, got {g:?}");
        }
    }

    async fn texts(&mut self, n: usize) -> Vec<String> {
        let mut all = vec![];
        for _ in 0..n {
            all.push(self.next().await.text().to_owned());
        }
        all
    }
}

/// Starts nothing: points each deployment at a function that already runs, or can't.
#[derive(Default)]
struct Pointed {
    to: Mutex<HashMap<String, Result<Upstream, String>>>,
    asked: AtomicUsize,
    held: Arc<AtomicUsize>,
}

struct Held(Arc<AtomicUsize>);
impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Instances for Pointed {
    fn acquire<'a>(&'a self, v: &'a Arc<Version>) -> BoxFut<'a, Result<Instance, String>> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let at = self
                .to
                .lock()
                .unwrap()
                .get(&v.deployment)
                .cloned()
                .unwrap_or_else(|| Err("no such deployment".into()))?;
            self.held.fetch_add(1, Ordering::SeqCst);
            Ok(Instance {
                at,
                number: 1,
                since: time::OffsetDateTime::now_utc(),
                waited_with: None,
                hold: Box::new(Held(self.held.clone())),
            })
        })
    }
}

struct World {
    engine: EngineState,
    fake: Arc<Fake>,
    instances: Arc<Pointed>,
    project: &'static str,
    project_id: Uuid,
}

fn quick() -> FunctionsConfig {
    FunctionsConfig {
        retry_after: vec![Duration::from_millis(100), Duration::from_millis(100)],
        start_backoff: Duration::from_millis(100),
        event_timeout: Duration::from_millis(500),
        ..FunctionsConfig::default()
    }
}

fn world(functions: FunctionsConfig) -> World {
    let secrets =
        SecretBox::from_base64(&base64::engine::general_purpose::STANDARD.encode([7u8; 32]))
            .unwrap();
    // Never connected: the engine's own logic doesn't touch the database.
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://nobody@127.0.0.1:1/none")
        .unwrap();
    let fake = Arc::new(Fake::default());
    let mut config = EngineConfig::new("127.0.0.1:0");
    config.functions = functions;
    let engine = EngineState::new(db, secrets, fake.clone(), config);
    let instances = Arc::new(Pointed::default());
    engine.functions().set_instances(instances.clone());
    World {
        engine,
        fake,
        instances,
        project: "sac",
        project_id: Uuid::now_v7(),
    }
}

impl World {
    fn version(&self, deployment: &str, handlers: Value, more: Value) -> Version {
        let mut m = json!({
            "protocol": 1, "runtime": "bun", "entry": "dist/server.js", "events": handlers,
        });
        for (k, v) in more.as_object().into_iter().flatten() {
            m[k] = v.clone();
        }
        Version {
            project: self.project.into(),
            project_id: self.project_id,
            deployment: deployment.into(),
            manifest: Manifest::parse(self.project, m.to_string().as_bytes()).unwrap(),
            secrets: vec![SECRET.into()],
        }
    }

    fn point(&self, deployment: &str, to: Result<Upstream, &str>) {
        self.instances
            .to
            .lock()
            .unwrap()
            .insert(deployment.into(), to.map_err(str::to_owned));
    }

    /// `v1` is live with `handlers`, served by a new stand-in.
    async fn live(&self, handlers: Value) -> Function {
        self.live_with(handlers, json!({})).await
    }

    async fn live_with(&self, handlers: Value, more: Value) -> Function {
        let f = function().await;
        self.point("v1", Ok(Upstream::Tcp(f.at)));
        self.engine
            .activate_functions(self.version("v1", handlers, more));
        f
    }

    fn mqtt(&self, topic: &str, payload: &str) {
        self.engine.on_mqtt(topic, payload.as_bytes(), false);
    }

    fn status(&self) -> FunctionsStatus {
        self.engine.functions().status(self.project).unwrap()
    }

    fn counts(&self, handler: &str) -> HandlerCounts {
        let s = self.status();
        s.handlers
            .into_iter()
            .find(|h| h.name == handler)
            .unwrap()
            .counts
    }

    /// Waits until nothing is waiting or being handled.
    async fn idle(&self) {
        for _ in 0..300 {
            let s = self.status();
            if s.waiting == 0 && s.in_flight == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("still busy: {:?}", self.status());
    }

    async fn overs(&self, n: usize) -> Vec<(Uuid, Over)> {
        for _ in 0..300 {
            let o = self.fake.over.lock().unwrap().clone();
            if o.len() >= n {
                return o;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("only {:?}", self.fake.over.lock().unwrap());
    }

    fn enqueue(&self, queue: &str, payload: Value) -> Uuid {
        let id = Uuid::now_v7();
        self.fake.jobs.lock().unwrap().push_back(ClaimedJob {
            job: JobRef {
                id,
                lease: Uuid::now_v7(),
                queue: queue.into(),
            },
            json: payload.to_string(),
            attempt: 1,
            last: false,
            tries: 5,
            due: None,
        });
        id
    }
}

fn gate_events() -> Value {
    json!([{ "name": "mqtt.events", "mqtt": "+/events" }])
}

#[tokio::test]
async fn an_mqtt_message_is_one_signed_request_with_its_device_and_org() {
    let w = world(quick());
    w.fake
        .orgs
        .lock()
        .unwrap()
        .insert("dev-1".into(), "north".into());
    let mut f = w.live(gate_events()).await;
    w.mqtt("sac/dev-1/events", r#"{"plate":"ABC"}"#);
    let g = f.next().await;
    assert_eq!(
        (g.handler.as_str(), g.kind.as_str(), g.attempt),
        ("mqtt.events", "mqtt.message", 1)
    );
    assert!(!g.id.is_empty());
    assert_eq!(g.body["topic"], "sac/dev-1/events");
    assert_eq!(g.body["device"], "dev-1");
    assert_eq!(g.body["org"], "north");
    assert_eq!(g.text(), r#"{"plate":"ABC"}"#);
    // Not text: base64. And a device in no organization has none.
    w.engine.on_mqtt("sac/dev-2/events", &[0xff, 0x00], true);
    let g = f.next().await;
    assert_eq!(
        (&g.body["payload_b64"], &g.body["org"], &g.body["retain"]),
        (&json!("/wA="), &Value::Null, &json!(true))
    );

    // Another project's, and one the filter doesn't want.
    w.mqtt("sl/dev-1/events", "x");
    w.mqtt("sac/dev-1/status", "x");
    f.nothing().await;
    w.idle().await;
    assert_eq!(w.counts("mqtt.events").ok, 2);
    // An instance in use is held, and let go after.
    assert_eq!(w.instances.held.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn one_device_in_order_and_devices_side_by_side() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|_| (200, Duration::from_millis(40)));
    for n in 0..5 {
        for d in 0..4 {
            w.mqtt(&format!("sac/dev-{d}/events"), &n.to_string());
        }
    }
    let mut seen: HashMap<String, Vec<String>> = HashMap::new();
    for _ in 0..20 {
        let g = f.next().await;
        seen.entry(g.body["device"].as_str().unwrap().into())
            .or_default()
            .push(g.text().into());
    }
    for (d, texts) in seen {
        assert_eq!(texts, ["0", "1", "2", "3", "4"], "{d}");
    }
    // Four devices, so four at a time and never more.
    assert_eq!(f.running.1.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn no_more_run_at_once_than_the_manifest_says() {
    let w = world(quick());
    let mut f = w
        .live_with(gate_events(), json!({ "limits": { "concurrency": 3 } }))
        .await;
    f.answer(|_| (200, Duration::from_millis(30)));
    for d in 0..12 {
        w.mqtt(&format!("sac/dev-{d}/events"), "x");
    }
    f.texts(12).await;
    w.idle().await;
    assert_eq!(f.running.1.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_failed_event_is_tried_again_before_its_devices_next() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|g| match (g.text(), g.attempt) {
        ("a", 1) => (503, Duration::ZERO),
        _ => (200, Duration::ZERO),
    });
    w.mqtt("sac/dev-1/events", "a");
    w.mqtt("sac/dev-1/events", "b");
    w.mqtt("sac/dev-2/events", "other");
    let first = f.next().await;
    assert_eq!(first.text(), "a");
    // The other device doesn't wait for it.
    assert_eq!(f.next().await.text(), "other");
    let again = f.next().await;
    assert_eq!(
        (again.text(), again.attempt, &again.id),
        ("a", 2, &first.id),
        "the same event, before b"
    );
    assert_eq!(f.next().await.text(), "b");
    w.idle().await;
    let s = w.status();
    assert_eq!(s.failures.len(), 1);
    assert_eq!(s.failures[0].outcome, "retried");
    assert!(
        s.failures[0].why.contains("answered 503"),
        "{}",
        s.failures[0].why
    );
}

#[tokio::test]
async fn after_the_last_try_an_event_is_dropped_and_counted() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|g| match g.text() {
        "poison" => (500, Duration::ZERO),
        _ => (200, Duration::ZERO),
    });
    w.mqtt("sac/dev-1/events", "poison");
    w.mqtt("sac/dev-1/events", "next");
    assert_eq!(f.texts(4).await, ["poison", "poison", "poison", "next"]);
    w.idle().await;
    let c = w.counts("mqtt.events");
    assert_eq!((c.ok, c.retried, c.dropped, c.rejected), (1, 2, 1, 0));
}

#[tokio::test]
async fn a_refused_event_is_not_tried_again() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|_| (422, Duration::ZERO));
    w.mqtt("sac/dev-1/events", "bad");
    f.next().await;
    f.nothing().await;
    let c = w.counts("mqtt.events");
    assert_eq!((c.retried, c.dropped, c.rejected), (0, 0, 1));
    // 429 is "not now", not "no".
    f.answer(|g| (if g.attempt == 1 { 429 } else { 200 }, Duration::ZERO));
    w.mqtt("sac/dev-1/events", "busy");
    assert_eq!(f.texts(2).await, ["busy", "busy"]);
}

#[tokio::test]
async fn a_handler_that_takes_too_long_is_tried_again() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|g| {
        let slow = Duration::from_secs(if g.attempt == 1 { 5 } else { 0 });
        (200, slow)
    });
    w.mqtt("sac/dev-1/events", "a");
    assert_eq!(f.next().await.attempt, 1);
    assert_eq!(f.next().await.attempt, 2);
    w.idle().await;
    let s = w.status();
    assert!(
        s.failures[0].why.contains("no answer within"),
        "{}",
        s.failures[0].why
    );
}

#[tokio::test]
async fn an_instance_that_dies_under_an_event_is_tried_again() {
    let w = world(quick());
    let mut f = w.live(gate_events()).await;
    f.answer(|_| (200, Duration::from_secs(5)));
    w.mqtt("sac/dev-1/events", "a");
    let first = f.next().await;
    // The process is gone, and another is up at a new address.
    let mut g = function().await;
    w.point("v1", Ok(Upstream::Tcp(g.at)));
    f.server.abort();
    let again = g.next().await;
    assert_eq!((again.attempt, again.id), (2, first.id));
}

#[tokio::test]
async fn events_wait_for_an_instance_that_cannot_start_and_lose_no_tries() {
    let w = world(quick());
    let mut f = function().await;
    w.point("v1", Err("out of memory"));
    w.engine
        .activate_functions(w.version("v1", gate_events(), json!({})));
    for n in 0..3 {
        w.mqtt("sac/dev-1/events", &n.to_string());
        w.mqtt("sac/dev-2/events", &n.to_string());
    }
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let s = w.status();
    assert_eq!((s.waiting, s.in_flight), (6, 0));
    assert_eq!(s.not_running.as_deref(), Some("out of memory"));
    // Two found out at first; then one at a time, less and less often (100, 200, 400 ms).
    let asked = w.instances.asked.load(Ordering::SeqCst);
    assert!((4..=6).contains(&asked), "{asked} starts");

    w.point("v1", Ok(Upstream::Tcp(f.at)));
    let mut one = vec![];
    for _ in 0..6 {
        let g = f.next().await;
        assert_eq!(g.attempt, 1);
        if g.body["device"] == "dev-1" {
            one.push(g.text().to_owned());
        }
    }
    assert_eq!(one, ["0", "1", "2"]);
    w.idle().await;
    assert_eq!(w.status().not_running, None);
}

#[tokio::test]
async fn nothing_listening_counts_as_not_started() {
    let w = world(quick());
    let mut f = function().await;
    // A port nobody listens on any more.
    let gone = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    w.point("v1", Ok(Upstream::Tcp(gone)));
    w.engine
        .activate_functions(w.version("v1", gate_events(), json!({})));
    w.mqtt("sac/dev-1/events", "a");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(w.status().not_running.is_some());
    w.point("v1", Ok(Upstream::Tcp(f.at)));
    assert_eq!(f.next().await.attempt, 1);
}

#[tokio::test]
async fn too_many_waiting_drop_the_oldest() {
    let w = world(FunctionsConfig {
        max_waiting: 20,
        ..quick()
    });
    w.point("v1", Err("down"));
    let two = json!({ "limits": { "concurrency": 2 } });
    w.engine
        .activate_functions(w.version("v1", gate_events(), two));
    for n in 0..50 {
        w.mqtt(&format!("sac/dev-{n}/events"), &n.to_string());
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.status().waiting, 20);
    assert_eq!(w.counts("mqtt.events").dropped, 30);
    // So a device's batch of readings waits, unless nobody there hears them.
    assert!(!w.engine.has_mqtt_room("sac/dev-99/events", 1));
    assert!(w.engine.has_mqtt_room("sac/dev-99/other", 500));
    assert!(w.engine.has_mqtt_room("sl/dev-99/events", 500));
    let mut f = function().await;
    w.point("v1", Ok(Upstream::Tcp(f.at)));
    let mut got: Vec<u32> = f
        .texts(20)
        .await
        .iter()
        .map(|t| t.parse().unwrap())
        .collect();
    got.sort_unstable();
    // The two being tried when the queue filled up stay; the rest are the newest.
    assert_eq!(got, [0, 1].into_iter().chain(32..50).collect::<Vec<_>>());
}

#[tokio::test]
async fn batches_fill_up_or_time_out() {
    let w = world(quick());
    let mut f = w
        .live(json!([{
            "name": "telemetry", "mqtt": "+/telemetry",
            "batch": { "max": 3, "window_ms": 200 },
        }]))
        .await;
    for d in 0..3 {
        w.mqtt(&format!("sac/gw-{d}/telemetry"), "{}");
    }
    let g = f.next().await;
    assert_eq!(g.kind, "mqtt.batch");
    let messages = g.body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["device"], "gw-0", "oldest first");
    w.mqtt("sac/gw-9/telemetry", "{}");
    f.nothing().await;
    assert_eq!(f.next().await.body["messages"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn device_and_project_events_reach_the_handlers_that_want_them() {
    let w = world(quick());
    let (dev, rx) = mpsc::unbounded_channel();
    w.fake.devices.lock().unwrap().insert("sac".into(), rx);
    let (ev, rx) = mpsc::unbounded_channel();
    w.fake.events.lock().unwrap().insert("sac".into(), rx);
    w.fake
        .orgs
        .lock()
        .unwrap()
        .insert("dev-1".into(), "north".into());
    let mut f = w
        .live(json!([
            { "name": "status", "device": ["online"] },
            { "name": "alerts", "events": ["alert.*"] },
        ]))
        .await;
    dev.send(("health".into(), r#"{"device":"dev-1"}"#.into()))
        .unwrap();
    dev.send((
        "online".into(),
        r#"{"type":"device.online","device":"dev-1"}"#.into(),
    ))
    .unwrap();
    let g = f.next().await;
    assert_eq!(
        (g.handler.as_str(), g.kind.as_str()),
        ("status", "device.online")
    );
    assert_eq!(
        (&g.body["event"], &g.body["device"], &g.body["org"]),
        (&json!("online"), &json!("dev-1"), &json!("north"))
    );

    let id = Uuid::now_v7();
    let now = OffsetDateTime::now_utc();
    ev.send(ProjectEvent::new(id, "job.failed", now, &json!({})))
        .unwrap();
    ev.send(ProjectEvent::new(
        id,
        "alert.fired",
        now,
        &json!({ "rule": "cpu" }),
    ))
    .unwrap();
    let g = f.next().await;
    assert_eq!(
        (g.handler.as_str(), g.kind.as_str(), &g.body["data"]),
        ("alerts", "event", &json!({ "rule": "cpu" }))
    );
    // The same id its webhook carries, so both can be told to be one event.
    assert_eq!(g.body["id"], json!(id));
    f.nothing().await;
}

#[tokio::test]
async fn jobs_finish_on_their_queue_by_what_the_function_said() {
    let w = world(quick());
    let mut f = w
        .live(json!([
            { "name": "receipts", "queue": "receipts", "concurrency": 2 },
        ]))
        .await;
    f.answer(|g| {
        let n = g.body["payload"]["n"].as_u64().unwrap();
        ([200, 500, 400, 200][n as usize], Duration::from_millis(60))
    });
    let ids: Vec<Uuid> = (0..4)
        .map(|n| w.enqueue("receipts", json!({ "n": n })))
        .collect();
    let g = f.next().await;
    assert_eq!((g.kind.as_str(), g.attempt), ("job", 1));
    assert_eq!(g.body["id"], json!(ids[0]));
    // The event's id comes from the job's, so a retry by its queue is the same event.
    assert_eq!(g.id, format!("evt_{}", ids[0].simple()));
    assert_eq!(g.body["queue"], "receipts");
    let mut over: HashMap<Uuid, Over> = w.overs(4).await.into_iter().collect();
    assert_eq!(over.remove(&ids[0]), Some(Over::Done));
    assert!(matches!(over.remove(&ids[1]), Some(Over::Failed(w)) if w.contains("500")));
    assert!(matches!(over.remove(&ids[2]), Some(Over::Rejected(w)) if w.contains("400")));
    assert_eq!(over.remove(&ids[3]), Some(Over::Done));
    assert_eq!(f.running.1.load(Ordering::SeqCst), 2, "its concurrency");
}

#[tokio::test]
async fn a_job_nothing_can_run_goes_back_uncounted_and_the_rest_stay_queued() {
    let w = world(quick());
    w.point("v1", Err("out of memory"));
    w.engine.activate_functions(w.version(
        "v1",
        json!([{ "name": "receipts", "queue": "receipts", "concurrency": 1 }]),
        json!({}),
    ));
    for n in 0..20 {
        w.enqueue("receipts", json!({ "n": n }));
    }
    tokio::time::sleep(Duration::from_millis(700)).await;
    let over = w.fake.over.lock().unwrap().clone();
    // One at a time finds out whether it starts, less and less often.
    assert!((2..=5).contains(&over.len()), "{over:?}");
    assert!(
        over.iter()
            .all(|(_, o)| *o == Over::Released("out of memory".into())),
        "{over:?}"
    );
    // It starts again without a deploy or an event to try with: a job is.
    let mut f = function().await;
    w.point("v1", Ok(Upstream::Tcp(f.at)));
    f.next().await;
}

/// What billing holds back (`floor_core::meter`): a slowed team's events and jobs all run, a few
/// a second and in order; a stopped one's events are let go and its jobs stay in their queue.
/// One test, because the gates are the whole process's.
#[tokio::test]
async fn slowed_teams_run_a_few_a_second_and_stopped_ones_do_not() {
    use floor_core::meter::{FUNCTION_CALLS, Gate, SLOWED_PER_SECOND, set_gates};
    let stopped = Gate {
        stopped: [FUNCTION_CALLS.to_owned()].into(),
        ..Gate::default()
    };
    let slowed = Gate {
        slowed: true,
        ..Gate::default()
    };
    set_gates(HashMap::from([
        ("slow-events".to_owned(), slowed.clone()),
        ("slow-jobs".to_owned(), slowed),
        ("stopped".to_owned(), stopped.clone()),
    ]));
    let at = |project| World {
        project,
        ..world(quick())
    };
    let n = SLOWED_PER_SECOND as usize * 2 + 5;
    let long_enough = Duration::from_millis(1500);
    let receipts = json!([
        { "name": "receipts", "queue": "receipts", "concurrency": 5 },
        { "name": "mqtt.events", "mqtt": "+/events" },
    ]);

    let events = async {
        let w = at("slow-events");
        let mut f = w.live(gate_events()).await;
        let began = std::time::Instant::now();
        for i in 0..n {
            w.mqtt("slow-events/dev-1/events", &format!("m{i:02}"));
        }
        let want: Vec<String> = (0..n).map(|i| format!("m{i:02}")).collect();
        assert_eq!(f.texts(n).await, want);
        assert!(began.elapsed() > long_enough, "{:?}", began.elapsed());
        w.idle().await;
        assert_eq!(w.counts("mqtt.events").ok, n as u64);
    };
    let jobs = async {
        let w = at("slow-jobs");
        let _f = w.live(receipts.clone()).await;
        let began = std::time::Instant::now();
        for i in 0..n {
            w.enqueue("receipts", json!({ "n": i }));
        }
        let over = w.overs(n).await;
        assert!(over.iter().all(|(_, o)| *o == Over::Done), "{over:?}");
        assert!(began.elapsed() > long_enough, "{:?}", began.elapsed());
    };
    let held = async {
        let w = at("stopped");
        let mut f = w.live(receipts.clone()).await;
        w.enqueue("receipts", json!({}));
        w.mqtt("stopped/dev-1/events", "gone");
        f.nothing().await;
        assert_eq!(w.fake.jobs.lock().unwrap().len(), 1, "it stays queued");
        assert_eq!(w.status().waiting, 0);
        (w, f)
    };
    let (_, _, (w, mut f)) = tokio::join!(events, jobs, held);

    // The month starts over, and reaches its cap again with events waiting.
    set_gates(HashMap::new());
    assert_eq!(f.next().await.kind, "job");
    f.answer(|_| (200, Duration::from_millis(200)));
    w.mqtt("stopped/dev-1/events", "runs");
    w.mqtt("stopped/dev-1/events", "waits");
    assert_eq!(f.next().await.text(), "runs");
    set_gates(HashMap::from([("stopped".to_owned(), stopped)]));
    w.idle().await;
    f.nothing().await;
    assert_eq!(w.counts("mqtt.events").ok, 1);
    set_gates(HashMap::new());
}

#[tokio::test]
async fn a_cron_run_says_when_it_was_due() {
    let w = world(quick());
    let mut f = w
        .live(json!([
            { "name": "nightly", "cron": "0 2 * * *", "timezone": "Asia/Karachi" },
        ]))
        .await;
    w.enqueue(
        "floor.cron.nightly",
        json!({ "scheduled_at": "2026-12-20T21:00:00Z" }),
    );
    let g = f.next().await;
    assert_eq!((g.handler.as_str(), g.kind.as_str()), ("nightly", "cron"));
    assert_eq!(
        g.body,
        json!({ "name": "nightly", "scheduled_at": "2026-12-20T21:00:00Z" })
    );
    assert_eq!(w.overs(1).await[0].1, Over::Done);
    assert_eq!(w.fake.crons.lock().unwrap().last().unwrap(), &["nightly"]);
}

#[tokio::test]
async fn a_deploy_takes_over_what_waits_and_the_old_version_finishes_what_it_has() {
    let w = world(quick());
    let mut old = w.live(gate_events()).await;
    old.answer(|_| (200, Duration::from_millis(200)));
    w.mqtt("sac/dev-1/events", "1");
    w.mqtt("sac/dev-1/events", "2");
    assert_eq!(old.next().await.text(), "1");
    let mut new = function().await;
    w.point("v2", Ok(Upstream::Tcp(new.at)));
    w.engine.activate_functions(w.version(
        "v2",
        gate_events(),
        json!({ "channels": [{ "name": "gates" }] }),
    ));
    // In order still: 2 waits for the old version to be done with 1.
    new.nothing().await;
    assert_eq!(new.next().await.text(), "2");
    old.nothing().await;
    assert_eq!(w.status().deployment, "v2");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.fake.channels.lock().unwrap().last().unwrap(), &["gates"]);

    // Taken away: nothing more is delivered, and its declarations go.
    w.engine.deactivate_functions("sac");
    w.mqtt("sac/dev-1/events", "3");
    new.nothing().await;
    assert!(w.engine.functions().status("sac").is_none());
    assert!(w.fake.channels.lock().unwrap().last().unwrap().is_empty());
}

#[cfg(unix)]
mod bindings {
    use super::*;
    use http_body_util::{BodyExt as _, Full};
    use hyper_util::rt::TokioIo;

    async fn call(
        path: &std::path::Path,
        method: &str,
        uri: &str,
        body: Value,
    ) -> std::io::Result<(u16, Value)> {
        let s = tokio::net::UnixStream::connect(path).await?;
        let (mut c, conn) = hyper::client::conn::http1::handshake(TokioIo::new(s))
            .await
            .map_err(std::io::Error::other)?;
        tokio::spawn(conn);
        let r = c
            .send_request(
                hyper::Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("host", "floor")
                    .header("content-type", "application/json")
                    .body(Full::new(bytes::Bytes::from(body.to_string())))
                    .unwrap(),
            )
            .await
            .map_err(std::io::Error::other)?;
        let status = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        Ok((status, serde_json::from_slice(&b).unwrap_or(Value::Null)))
    }

    #[tokio::test]
    async fn a_socket_is_its_project_and_closes_with_the_instance() {
        let w = world(quick());
        let dir = std::env::temp_dir().join(format!("floor-bind-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("floor.sock");
        let v = w.version(
            "v1",
            json!([]),
            json!({ "channels": [{ "name": "gates", "org": true }, { "name": "lobby" }] }),
        );
        let open = w.engine.open_bindings(&v, &path).unwrap();

        let (status, r) = call(
            &path,
            "POST",
            "/v1/realtime/publish",
            json!({ "channel": "lobby", "data": { "n": 1 } }),
        )
        .await
        .unwrap();
        assert_eq!((status, r["delivered"].as_u64()), (200, Some(3)), "{r}");
        let (who, _) = w.fake.calls.lock().unwrap()[0].clone();
        assert_eq!(
            (who.project.as_str(), who.project_id),
            ("sac", w.project_id)
        );
        assert_eq!(who.deployment.as_deref(), Some("v1"));

        // A channel each organization has its own of can't be sent to everybody by mistake.
        let (status, r) = call(
            &path,
            "POST",
            "/v1/realtime/publish",
            json!({ "channel": "gates", "data": 1 }),
        )
        .await
        .unwrap();
        assert_eq!(status, 400, "{r}");
        assert!(
            r["error"]["message"].as_str().unwrap().contains("org"),
            "{r}"
        );

        let (status, r) = call(&path, "GET", "/v1/secrets/missing", Value::Null)
            .await
            .unwrap();
        assert_eq!((status, &r["error"]["code"]), (404, &json!("not_found")));
        let (status, r) = call(&path, "GET", "/v1/nope", Value::Null).await.unwrap();
        assert_eq!((status, &r["error"]["code"]), (404, &json!("no_such_call")));
        let (status, r) = call(&path, "GET", "/v1/jwks", Value::Null).await.unwrap();
        assert_eq!((status, r), (200, json!({ "keys": [] })));

        assert!(w.fake.closed.lock().unwrap().is_empty());
        drop(open);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(call(&path, "GET", "/v1/jwks", Value::Null).await.is_err());
        // Its locks are let go, under the name it took them with.
        assert_eq!(w.fake.closed.lock().unwrap()[0].link, who.link);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One of the link's calls, as the Rust framework sends it.
    async fn linked(path: &std::path::Path, c: &Call) -> Result<Reply, (u16, Value)> {
        let s = tokio::net::UnixStream::connect(path).await.unwrap();
        let (mut h, conn) = hyper::client::conn::http1::handshake(TokioIo::new(s))
            .await
            .unwrap();
        tokio::spawn(conn);
        let body = bytes::Bytes::from(floor::link::to_bytes(c).unwrap());
        let req = hyper::Request::post("/v1/call").header("host", "floor");
        let r = h.send_request(req.body(Full::new(body)).unwrap()).await;
        let r = r.unwrap();
        let status = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        match status {
            200 => Ok(floor::link::decode(&b).unwrap()),
            _ => Err((status, serde_json::from_slice(&b).unwrap())),
        }
    }

    #[tokio::test]
    async fn the_links_calls_go_over_it_under_the_same_rules() {
        let w = world(quick());
        let dir = std::env::temp_dir().join(format!("floor-bind-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("floor.sock");
        let channels = json!({ "channels": [{ "name": "gates", "org": true }] });
        let v = w.version("v1", json!([]), channels);
        let _open = w.engine.open_bindings(&v, &path).unwrap();
        let publish = |channel: &str| Call::RealtimePublish {
            channel: channel.into(),
            json: "1".into(),
        };

        let r = linked(&path, &publish("app:lobby")).await;
        assert!(matches!(r, Ok(Reply::Delivered(3))), "{r:?}");
        let (who, _) = w.fake.calls.lock().unwrap()[0].clone();
        assert_eq!(
            (who.project.as_str(), who.project_id),
            ("sac", w.project_id)
        );

        // Not to every organization by mistake, here either.
        let (status, e) = linked(&path, &publish("app:gates")).await.unwrap_err();
        assert_eq!(
            (status, &e["error"]["code"]),
            (400, &json!("invalid")),
            "{e}"
        );
        // A refusal keeps its kind.
        let c = Call::Secret {
            name: "missing".into(),
        };
        let (status, e) = linked(&path, &c).await.unwrap_err();
        assert_eq!(
            (status, &e["error"]["code"]),
            (404, &json!("not_found")),
            "{e}"
        );
        // What needs a link.
        let c = Call::Subscribe {
            sub: 1,
            channels: vec!["app:lobby".into()],
            org: None,
        };
        assert_eq!(linked(&path, &c).await.unwrap_err().0, 400);
        // A call from a framework newer than this Floor.
        let (status, e) = call(&path, "POST", "/v1/call", json!("?")).await.unwrap();
        assert_eq!((status, &e["error"]["code"]), (404, &json!("no_such_call")));
        assert_eq!(w.fake.calls.lock().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// `floor dev`: the functions run on somebody's machine.
mod dev {
    use super::*;
    use floor::api::{FromDev, ToDev};
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;

    type Socket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// floord's API, as far as `floor dev` needs it.
    async fn api(w: &World) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let routes = floor_engine::http::public_router(w.engine.clone());
        let app = axum::Router::new().nest("/v1", routes);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("{at}/v1/functions/dev")
    }

    fn token(w: &World, id: Uuid) -> String {
        w.engine.issue_token(w.project, id, None).unwrap()
    }

    fn manifest(handlers: &Value, channels: &[&str]) -> Value {
        let channels: Vec<Value> = channels.iter().map(|c| json!({ "name": c })).collect();
        json!({
            "protocol": 1, "runtime": "bun", "entry": "dist/server.js",
            "events": handlers, "channels": channels,
        })
    }

    struct Laptop {
        ws: Socket,
        session: String,
        deployed: bool,
    }

    struct Event {
        id: u64,
        attempt: u32,
        body: Value,
    }

    impl Laptop {
        async fn hello(at: &str, m: FromDev) -> Socket {
            let url = format!("ws://{at}");
            let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
            let hello = serde_json::to_string(&m).unwrap();
            ws.send(Message::Text(hello.into())).await.unwrap();
            ws
        }

        async fn start(w: &World, at: &str, manifest: Value, take_events: bool) -> Self {
            let hello = FromDev::Hello {
                token: token(w, w.project_id),
                name: "laptop".into(),
                manifest,
                take_events,
            };
            let ws = Self::hello(at, hello).await;
            let mut me = Self {
                ws,
                session: String::new(),
                deployed: false,
            };
            match me.next().await {
                ToDev::Welcome {
                    session,
                    jwks,
                    deployed,
                    ..
                } => {
                    assert_eq!(jwks, json!({ "keys": [] }));
                    (me.session, me.deployed) = (session, deployed);
                }
                other => panic!("{other:?}"),
            }
            me
        }

        async fn next(&mut self) -> ToDev {
            said(&mut self.ws).await
        }

        async fn say(&mut self, m: FromDev) {
            let m = serde_json::to_string(&m).unwrap();
            self.ws.send(Message::Text(m.into())).await.unwrap();
        }

        async fn events_here(&mut self) -> bool {
            match self.next().await {
                ToDev::Events { here } => here,
                other => panic!("{other:?}"),
            }
        }

        async fn event(&mut self) -> Event {
            match self.next().await {
                ToDev::Event {
                    id,
                    handler,
                    kind,
                    attempt,
                    body,
                    ..
                } => {
                    assert_eq!((handler.as_str(), kind.as_str()), GATE);
                    let body = serde_json::from_str(&body).unwrap();
                    Event { id, attempt, body }
                }
                other => panic!("{other:?}"),
            }
        }

        async fn answer(&mut self, e: &Event, status: u16) {
            let (id, body) = (e.id, format!("answered {status}"));
            self.say(FromDev::Answer { id, status, body }).await;
        }
    }

    const GATE: (&str, &str) = ("mqtt.events", "mqtt.message");

    async fn said(ws: &mut Socket) -> ToDev {
        loop {
            let m = tokio::time::timeout(Duration::from_secs(3), ws.next()).await;
            match m.expect("nothing was said").unwrap().unwrap() {
                Message::Text(t) => return serde_json::from_str(&t).unwrap(),
                Message::Close(_) => panic!("closed"),
                _ => {}
            }
        }
    }

    #[tokio::test]
    async fn events_go_to_the_machine_and_its_answers_count() {
        let w = world(quick());
        let at = api(&w).await;
        let mut l = Laptop::start(&w, &at, manifest(&gate_events(), &["gates"]), false).await;
        assert!(!l.deployed);
        assert!(l.events_here().await);
        assert_eq!(w.status().dev.as_deref(), Some("laptop"));
        // It isn't a deployment.
        assert!(w.engine.functions().live("sac").is_none());

        w.mqtt("sac/dev-1/events", "1");
        let e = l.event().await;
        assert_eq!((e.attempt, &e.body["text"]), (1, &json!("1")));
        l.answer(&e, 500).await;
        let e = l.event().await;
        assert_eq!((e.attempt, &e.body["text"]), (2, &json!("1")));
        l.answer(&e, 200).await;

        w.mqtt("sac/dev-1/events", "2");
        let e = l.event().await;
        l.answer(&e, 422).await;
        w.idle().await;
        let c = w.counts("mqtt.events");
        assert_eq!((c.ok, c.retried, c.rejected), (1, 1, 1));
        assert_eq!(w.status().failures[0].why, "422: answered 422");

        // While it's built again nothing can run: the event waits, and loses no try.
        w.mqtt("sac/dev-1/events", "3");
        let e = l.event().await;
        let (id, why) = (e.id, "it's starting".to_owned());
        l.say(FromDev::NotRunning { id, why }).await;
        let e = l.event().await;
        assert_eq!((e.attempt, &e.body["text"]), (1, &json!("3")));
        l.answer(&e, 200).await;
        w.idle().await;

        l.ws.close(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(w.engine.functions().status("sac").is_none());
        assert!(w.fake.channels.lock().unwrap().last().unwrap().is_empty());
    }

    #[tokio::test]
    async fn deployed_functions_keep_their_events_unless_dev_takes_them() {
        let w = world(quick());
        let at = api(&w).await;
        let nightly = json!([{ "name": "nightly", "cron": "0 2 * * *" }]);
        let mut f = w.live(gate_events()).await;
        let mut quiet = Laptop::start(&w, &at, manifest(&nightly, &["trial"]), false).await;
        assert!(quiet.deployed);
        assert!(!quiet.events_here().await);
        w.mqtt("sac/dev-1/events", "1");
        assert_eq!(f.next().await.text(), "1");
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Its pages can listen to its channels; its schedules don't run next to the deployed ones.
        assert_eq!(w.fake.channels.lock().unwrap().last().unwrap(), &["trial"]);
        assert!(w.fake.crons.lock().unwrap().last().unwrap().is_empty());

        let mut l = Laptop::start(&w, &at, manifest(&gate_events(), &[]), true).await;
        assert!(l.events_here().await);
        w.mqtt("sac/dev-1/events", "2");
        let unanswered = l.event().await;
        assert_eq!(unanswered.body["text"], json!("2"));
        // A deploy meanwhile is the project's version, and doesn't take the events.
        let mut new = function().await;
        w.point("v2", Ok(Upstream::Tcp(new.at)));
        w.engine
            .activate_functions(w.version("v2", gate_events(), json!({})));
        let live = w.engine.functions().live("sac").unwrap();
        assert_eq!(live.deployment, "v2");
        w.mqtt("sac/dev-2/events", "3");
        let e = l.event().await;
        assert_eq!(e.body["text"], json!("3"));
        l.answer(&e, 200).await;

        // The machine goes away: the deployed version gets them again, what it left included.
        drop(l);
        let e = new.next().await;
        assert_eq!((e.text(), e.attempt), ("2", 2));
        w.mqtt("sac/dev-1/events", "4");
        assert_eq!(new.next().await.text(), "4");
        f.nothing().await;
        assert_eq!(w.status().dev, None);
    }

    #[tokio::test]
    async fn a_new_build_takes_over_what_waits() {
        let w = world(quick());
        let at = api(&w).await;
        let mut l = Laptop::start(&w, &at, manifest(&gate_events(), &[]), false).await;
        assert!(l.events_here().await);
        w.mqtt("sac/dev-1/events", "1");
        w.mqtt("sac/dev-1/events", "2");
        let e = l.event().await;
        let bad = json!({ "protocol": 1, "runtime": "cobol" });
        l.say(FromDev::Manifest { manifest: bad }).await;
        assert!(matches!(l.next().await, ToDev::BadManifest { .. }));
        let mut more = gate_events();
        let list = more.as_array_mut().unwrap();
        list.push(json!({ "name": "receipts", "queue": "receipts" }));
        let more = manifest(&more, &["gates"]);
        l.say(FromDev::Manifest { manifest: more }).await;
        l.answer(&e, 200).await;
        let e = l.event().await;
        assert_eq!(e.body["text"], json!("2"));
        l.answer(&e, 200).await;
        w.idle().await;
        assert_eq!(w.status().handlers.len(), 2);
        assert_eq!(w.fake.channels.lock().unwrap().last().unwrap(), &["gates"]);
    }

    #[tokio::test]
    async fn its_calls_need_the_projects_token_and_a_running_dev() {
        let w = world(quick());
        let at = api(&w).await;
        let mut l = Laptop::start(&w, &at, manifest(&json!([]), &[]), false).await;
        assert!(l.events_here().await);
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{at}/{}/v1", l.session);
        let mine = token(&w, w.project_id);
        let get = async |path: &str, token: &str| {
            let r = http.get(format!("{base}{path}")).bearer_auth(token);
            r.send().await.unwrap().status().as_u16()
        };
        assert_eq!(get("/jwks", &mine).await, 200);
        assert_eq!(get("/nope", &mine).await, 404);
        assert_eq!(get("/jwks", "fl1_nope").await, 401);
        assert_eq!(get("/jwks", &token(&w, Uuid::now_v7())).await, 409);

        // A key's slash stays in it.
        let put = http.put(format!("{base}/kv/lane%2F1")).bearer_auth(&mine);
        let r = put.json(&json!({ "value": 1 })).send().await.unwrap();
        assert!(r.status().is_success(), "{r:?}");
        let (who, call) = w.fake.calls.lock().unwrap().last().unwrap().clone();
        assert!(format!("{call:?}").contains("\"lane/1\""), "{call:?}");
        assert_eq!(who.deployment.as_deref(), Some("dev"));

        l.ws.close(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(get("/jwks", &mine).await, 409);
        // Its locks are let go.
        assert_eq!(w.fake.closed.lock().unwrap()[0].link, who.link);
    }

    #[tokio::test]
    async fn a_bad_token_or_manifest_is_refused_and_a_deleted_project_ends() {
        let w = world(quick());
        let at = api(&w).await;
        let hello = |token: String, manifest: Value| FromDev::Hello {
            token,
            name: "laptop".into(),
            manifest,
            take_events: false,
        };
        let good = manifest(&gate_events(), &[]);
        let mut ws = Laptop::hello(&at, hello("fl1_nope".into(), good.clone())).await;
        assert!(matches!(said(&mut ws).await, ToDev::Refused { why } if why.contains("token")));
        let mut ws = Laptop::hello(&at, hello(token(&w, w.project_id), json!({}))).await;
        assert!(matches!(said(&mut ws).await, ToDev::Refused { .. }));
        assert!(w.engine.functions().status("sac").is_none());

        let mut l = Laptop::start(&w, &at, good, false).await;
        assert!(l.events_here().await);
        w.engine.forget_project("sac");
        assert!(matches!(l.next().await, ToDev::Refused { why } if why.contains("deleted")));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(w.engine.functions().status("sac").is_none());
    }
}
