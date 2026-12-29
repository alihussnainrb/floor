//! The engine against backends on in-memory links, with fake services: no database or broker.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use floor::link::{Call, Client, Error, Hello, Incoming, Reply, Trigger, TriggerSpec, VERSION};
use floor_core::SecretBox;
use floor_engine::services::BoxFut;
use floor_engine::{ClaimedJob, EngineConfig, EngineState, JobRef, ProjectEvent, Services, Who};
use sqlx::postgres::PgPoolOptions;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(String, Call)>>,
    devices: Mutex<HashMap<String, mpsc::UnboundedReceiver<(String, String)>>>,
    events: Mutex<HashMap<String, mpsc::UnboundedReceiver<ProjectEvent>>>,
    /// Jobs waiting in the fake queue, and how each finished: (id, error).
    jobs: Mutex<VecDeque<ClaimedJob>>,
    finished: Mutex<Vec<(Uuid, Option<String>)>>,
    /// Jobs handed back without having run.
    released: Mutex<Vec<Uuid>>,
    realtime: Mutex<HashMap<String, tokio::sync::broadcast::Sender<Arc<floor_realtime::hub::Msg>>>>,
    channels: Mutex<Vec<(String, Vec<floor_engine::ChannelSpec>)>>,
    /// Projects deleted since their tokens were made.
    deleted: Mutex<Vec<Uuid>>,
}

impl Fake {
    fn hub(&self, project: &str) -> tokio::sync::broadcast::Sender<Arc<floor_realtime::hub::Msg>> {
        self.realtime
            .lock()
            .unwrap()
            .entry(project.to_owned())
            .or_insert_with(|| tokio::sync::broadcast::channel(64).0)
            .clone()
    }

    fn publish(&self, project: &str, channel: &str, org: Option<&str>, data: serde_json::Value) {
        let _ = self.hub(project).send(Arc::new(floor_realtime::hub::Msg {
            channel: channel.into(),
            data,
            at: time::OffsetDateTime::now_utc(),
            org: org.map(Arc::from),
        }));
    }
}

impl Services for Fake {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((who.project.clone(), call.clone()));
            match call {
                Call::RealtimePublish { .. } => Ok(Reply::Delivered(3)),
                Call::Secret { name } if name == "missing" => Err("no such secret".into()),
                _ => Ok(Reply::Done),
            }
        })
    }

    fn is_project<'a>(&'a self, _project: &'a str, id: Uuid) -> BoxFut<'a, Result<bool, String>> {
        Box::pin(async move { Ok(!self.deleted.lock().unwrap().contains(&id)) })
    }

    fn sync_channels<'a>(
        &'a self,
        project: &'a str,
        channels: &'a [floor_engine::ChannelSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            self.channels
                .lock()
                .unwrap()
                .push((project.to_owned(), channels.to_vec()));
            Ok(())
        })
    }

    fn realtime(
        &self,
        project: &str,
    ) -> Option<tokio::sync::broadcast::Receiver<Arc<floor_realtime::hub::Msg>>> {
        Some(self.hub(project).subscribe())
    }

    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>> {
        self.devices.lock().unwrap().remove(project)
    }

    fn project_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<ProjectEvent>> {
        self.events.lock().unwrap().remove(project)
    }

    fn claim_jobs<'a>(
        &'a self,
        _project: &'a str,
        _queue: &'a str,
        limit: u32,
    ) -> BoxFut<'a, Result<Vec<ClaimedJob>, String>> {
        Box::pin(async move {
            let taken: Vec<ClaimedJob> = {
                let mut q = self.jobs.lock().unwrap();
                let n = (limit as usize).min(q.len());
                q.drain(..n).collect()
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
        Box::pin(async move { self.finished.lock().unwrap().push((job.id, error)) })
    }

    fn release_job<'a>(
        &'a self,
        _project: &'a str,
        job: JobRef,
        _after: Duration,
        _why: String,
    ) -> BoxFut<'a, ()> {
        Box::pin(async move { self.released.lock().unwrap().push(job.id) })
    }
}

fn job(n: u32) -> ClaimedJob {
    ClaimedJob {
        job: JobRef {
            id: Uuid::now_v7(),
            lease: Uuid::now_v7(),
            queue: "receipts".into(),
        },
        json: format!(r#"{{"n":{n}}}"#),
        attempt: 1,
        last: false,
        tries: 5,
        due: None,
    }
}

struct World {
    engine: EngineState,
    fake: Arc<Fake>,
    project_id: Uuid,
}

fn world(max_inflight: usize) -> World {
    let secrets =
        SecretBox::from_base64(&base64::engine::general_purpose::STANDARD.encode([7u8; 32]))
            .unwrap();
    // Never connected: the engine's own logic doesn't touch the database.
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://nobody@127.0.0.1:1/none")
        .unwrap();
    let fake = Arc::new(Fake::default());
    let mut config = EngineConfig::new("127.0.0.1:0");
    config.max_inflight = max_inflight;
    let engine = EngineState::new(db, secrets, fake.clone(), config);
    World {
        engine,
        fake,
        project_id: Uuid::now_v7(),
    }
}

impl World {
    fn token(&self, project: &str, deployment: Option<&str>) -> String {
        self.engine
            .issue_token(project, self.project_id, deployment)
            .unwrap()
    }

    async fn backend(
        &self,
        token: String,
        triggers: Vec<TriggerSpec>,
        name: &str,
    ) -> Result<(Client, mpsc::Receiver<Incoming>), Error> {
        let (a, b) = tokio::io::duplex(1 << 20);
        tokio::spawn(floor_engine::handle(self.engine.clone(), b));
        Client::start(
            a,
            Hello {
                version: VERSION,
                token,
                triggers,
                name: name.into(),
                pid: 1,
            },
        )
        .await
    }

    /// A backend for `sac` that hears `sac/+/events`, connected and ready.
    async fn ready_backend(&self, name: &str) -> (Client, mpsc::Receiver<Incoming>) {
        let (c, rx) = self
            .backend(
                self.token("sac", Some(name)),
                vec![TriggerSpec::Mqtt {
                    filter: "+/events".into(),
                }],
                name,
            )
            .await
            .unwrap();
        c.ready().await.unwrap();
        settle().await;
        (c, rx)
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(30)).await;
}

async fn next(rx: &mut mpsc::Receiver<Incoming>) -> Incoming {
    tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("nothing arrived")
        .expect("link closed")
}

async fn nothing(rx: &mut mpsc::Receiver<Incoming>) {
    if let Ok(Some(m)) = tokio::time::timeout(Duration::from_millis(150), rx.recv()).await {
        panic!("expected nothing, got {m:?}");
    }
}

fn mqtt(topic: &str, payload: &str) -> Trigger {
    Trigger::Mqtt {
        topic: topic.into(),
        payload: payload.as_bytes().to_vec(),
        retain: false,
    }
}

#[tokio::test]
async fn mqtt_messages_reach_the_live_backend_inside_its_project() {
    let w = world(256);
    let (a, mut rx) = w.ready_backend("a").await;
    assert_eq!(a.welcome.project, "sac");

    w.engine.on_mqtt("sac/dev-1/events", b"e1", false);
    let Incoming::Trigger { id, trigger } = next(&mut rx).await else {
        panic!()
    };
    assert_eq!(trigger, mqtt("sac/dev-1/events", "e1"));
    a.ack(id, Ok(())).await.unwrap();

    // Another project's topic, and a topic outside the filter: not for it.
    w.engine.on_mqtt("sl/dev-1/events", b"x", false);
    w.engine.on_mqtt("sac/dev-1/status", b"x", false);
    nothing(&mut rx).await;

    let s = w.engine.status("sac");
    assert_eq!(s.backends.len(), 1);
    assert_eq!(s.backends[0].state, "live");
    assert_eq!(
        (
            s.backends[0].delivered,
            s.backends[0].acked,
            s.backends[0].in_flight
        ),
        (1, 1, 0)
    );
    assert_eq!(s.backends[0].triggers, vec!["mqtt sac/+/events"]);
}

#[tokio::test]
async fn bad_tokens_and_filters_are_refused() {
    let w = world(256);
    let e = w
        .backend("fl1_forged".into(), vec![], "x")
        .await
        .err()
        .unwrap();
    assert!(matches!(e, Error::Refused(_)), "{e:?}");
    let e = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Mqtt {
                filter: "$SYS/#".into(),
            }],
            "x",
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(e, Error::Refused(_)), "{e:?}");
    let e = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Every {
                name: "t".into(),
                millis: 10,
            }],
            "x",
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(e, Error::Refused(_)), "{e:?}");

    // A token ends with its project, whoever has the project's name now.
    w.fake.deleted.lock().unwrap().push(w.project_id);
    let e = w
        .backend(w.token("sac", None), vec![], "x")
        .await
        .err()
        .unwrap();
    assert!(matches!(e, Error::Refused(_)), "{e:?}");
}

#[tokio::test]
async fn a_deleted_projects_backends_are_cut_off() {
    let w = world(256);
    let (_sac, mut rx) = w.ready_backend("a").await;
    let (sl, mut other) = w.backend(w.token("sl", None), vec![], "b").await.unwrap();
    sl.ready().await.unwrap();
    w.engine.on_mqtt("sac/dev-1/events", b"unacked", false);
    next(&mut rx).await;

    w.fake.deleted.lock().unwrap().push(w.project_id);
    w.engine.forget_project("sac");
    settle().await;

    assert!(rx.recv().await.is_none(), "its link is closed");
    let s = w.engine.status("sac");
    assert_eq!((s.backends.len(), s.waiting), (0, 0));
    // Nothing waits for a backend that will never come.
    w.engine.on_mqtt("sac/dev-1/events", b"late", false);
    assert_eq!(w.engine.status("sac").waiting, 0);
    // Another project's goes on.
    nothing(&mut other).await;
    assert_eq!(w.engine.status("sl").backends.len(), 1);
}

/// The agent on a device opens a shell to whatever address a ring names, so only Floor rings.
#[tokio::test]
async fn a_connect_ring_is_not_heard_by_backends() {
    let w = world(256);
    let (client, mut rx) = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Mqtt { filter: "#".into() }],
            "x",
        )
        .await
        .unwrap();
    client.ready().await.unwrap();
    settle().await;
    w.engine
        .on_mqtt("sac/lamp-1/connect/ring", br#"{"ticket":"t"}"#, false);
    nothing(&mut rx).await;
    w.engine.on_mqtt("sac/lamp-1/events", b"{}", false);
    next(&mut rx).await;
}

#[tokio::test]
async fn a_backend_that_drops_hands_its_triggers_to_the_next() {
    let w = world(256);
    let (a, mut rx_a) = w.ready_backend("a").await;
    w.engine.on_mqtt("sac/dev-1/events", b"t1", false);
    let Incoming::Trigger { .. } = next(&mut rx_a).await else {
        panic!()
    };
    // It crashes before acking.
    drop(a);
    drop(rx_a);
    settle().await;
    // A message while nothing is live waits.
    w.engine.on_mqtt("sac/dev-2/events", b"t2", false);
    assert_eq!(w.engine.status("sac").waiting, 2);

    let (b, mut rx_b) = w.ready_backend("b").await;
    let Incoming::Trigger {
        id: id1,
        trigger: t1,
    } = next(&mut rx_b).await
    else {
        panic!()
    };
    let Incoming::Trigger {
        id: id2,
        trigger: t2,
    } = next(&mut rx_b).await
    else {
        panic!()
    };
    // In order: the redelivered one first.
    assert_eq!(t1, mqtt("sac/dev-1/events", "t1"));
    assert_eq!(t2, mqtt("sac/dev-2/events", "t2"));
    b.ack(id1, Ok(())).await.unwrap();
    b.ack(id2, Ok(())).await.unwrap();
    settle().await;
    let s = w.engine.status("sac");
    assert_eq!((s.waiting, s.redelivered, s.dropped), (0, 1, 0));
    assert_eq!(s.backends[0].acked, 2);
}

#[tokio::test]
async fn a_new_version_takes_over_and_the_old_one_drains() {
    let w = world(256);
    let (a, mut rx_a) = w.ready_backend("v1").await;
    w.engine.on_mqtt("sac/dev-1/events", b"before", false);
    let Incoming::Trigger { id: in_flight, .. } = next(&mut rx_a).await else {
        panic!()
    };

    let (b, mut rx_b) = w.ready_backend("v2").await;
    assert_eq!(next(&mut rx_a).await, Incoming::Drain);
    w.engine.on_mqtt("sac/dev-1/events", b"after", false);
    let Incoming::Trigger { id, trigger } = next(&mut rx_b).await else {
        panic!()
    };
    assert_eq!(trigger, mqtt("sac/dev-1/events", "after"));
    nothing(&mut rx_a).await;

    // The old version's ack for what it had still counts.
    a.ack(in_flight, Ok(())).await.unwrap();
    b.ack(id, Ok(())).await.unwrap();
    settle().await;
    let s = w.engine.status("sac");
    let states: Vec<_> = s
        .backends
        .iter()
        .map(|b| (b.name.as_str(), b.state, b.acked))
        .collect();
    assert_eq!(states, vec![("v1", "draining", 1), ("v2", "live", 1)]);

    // The old one stops: nothing is redelivered, nothing lost.
    drop(a);
    drop(rx_a);
    settle().await;
    let s = w.engine.status("sac");
    assert_eq!((s.backends.len(), s.redelivered, s.waiting), (1, 0, 0));
}

#[tokio::test]
async fn ticks_run_one_at_a_time() {
    let w = world(256);
    let (c, mut rx) = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Every {
                name: "sweep".into(),
                millis: 100,
            }],
            "ticker",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();

    // A slow handler: 450 ms per tick, so ticks due meanwhile are skipped.
    let start = tokio::time::Instant::now();
    let mut got = 0;
    while start.elapsed() < Duration::from_millis(1000) {
        if let Ok(Some(Incoming::Trigger { id, trigger })) =
            tokio::time::timeout(Duration::from_millis(50), rx.recv()).await
        {
            assert_eq!(
                trigger,
                Trigger::Tick {
                    name: "sweep".into()
                }
            );
            got += 1;
            tokio::time::sleep(Duration::from_millis(450)).await;
            c.ack(id, Ok(())).await.unwrap();
        }
    }
    assert!((1..=3).contains(&got), "{got} ticks");
    assert!(w.engine.status("sac").skipped_ticks >= 3);

    // A quick handler gets roughly one every 100 ms.
    let start = tokio::time::Instant::now();
    let mut quick = 0;
    while start.elapsed() < Duration::from_millis(600) {
        if let Ok(Some(Incoming::Trigger { id, .. })) =
            tokio::time::timeout(Duration::from_millis(50), rx.recv()).await
        {
            quick += 1;
            c.ack(id, Ok(())).await.unwrap();
        }
    }
    assert!((4..=8).contains(&quick), "{quick} ticks");
}

#[tokio::test]
async fn calls_go_to_floor_for_the_backends_own_project() {
    let w = world(256);
    let (c, _rx) = w.ready_backend("a").await;
    let r = c
        .call(Call::RealtimePublish {
            channel: "app:lanes".into(),
            json: "{}".into(),
        })
        .await
        .unwrap();
    assert_eq!(r, Reply::Delivered(3));
    let e = c
        .call(Call::Secret {
            name: "missing".into(),
        })
        .await
        .err()
        .unwrap();
    assert!(
        matches!(e, Error::Call(ref m) if m == "no such secret"),
        "{e:?}"
    );
    let calls = w.fake.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|(p, _)| p == "sac"));
}

#[tokio::test]
async fn device_events_arrive_for_the_events_asked_for() {
    let w = world(256);
    let (tx, rx_dev) = mpsc::unbounded_channel();
    w.fake.devices.lock().unwrap().insert("sac".into(), rx_dev);
    let (c, mut rx) = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Device {
                events: vec!["online".into()],
            }],
            "d",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();
    settle().await;

    tx.send(("health".into(), r#"{"type":"device.health"}"#.into()))
        .unwrap();
    tx.send((
        "online".into(),
        r#"{"type":"device.online","device":"dev-1"}"#.into(),
    ))
    .unwrap();
    let Incoming::Trigger { trigger, .. } = next(&mut rx).await else {
        panic!()
    };
    assert_eq!(
        trigger,
        Trigger::Device {
            event: "online".into(),
            json: r#"{"type":"device.online","device":"dev-1"}"#.into()
        }
    );
    nothing(&mut rx).await;
}

#[tokio::test]
async fn project_events_arrive_for_the_types_asked_for() {
    let w = world(256);
    let (tx, rx_ev) = mpsc::unbounded_channel();
    w.fake.events.lock().unwrap().insert("sac".into(), rx_ev);
    let (c, mut rx) = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Event {
                patterns: vec!["message.*".into()],
            }],
            "e",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();
    settle().await;

    let event = |kind: &str, data: serde_json::Value| {
        ProjectEvent::new(Uuid::now_v7(), kind, time::OffsetDateTime::now_utc(), &data)
    };
    tx.send(event("alert.fired", serde_json::json!({ "rule": "cpu" })))
        .unwrap();
    tx.send(event(
        "message.received",
        serde_json::json!({ "channel": "sms", "text": "hi" }),
    ))
    .unwrap();
    let Incoming::Trigger { trigger, .. } = next(&mut rx).await else {
        panic!()
    };
    assert_eq!(
        trigger,
        Trigger::Event {
            kind: "message.received".into(),
            json: r#"{"channel":"sms","text":"hi"}"#.into()
        }
    );
    nothing(&mut rx).await;
}

#[tokio::test]
async fn a_busy_backend_gets_more_as_it_acks() {
    let w = world(2);
    let (c, mut rx) = w.ready_backend("a").await;
    for i in 0..5 {
        w.engine
            .on_mqtt("sac/dev-1/events", format!("m{i}").as_bytes(), false);
    }
    // Two in flight; three wait.
    let Incoming::Trigger { id: first, .. } = next(&mut rx).await else {
        panic!()
    };
    let Incoming::Trigger { .. } = next(&mut rx).await else {
        panic!()
    };
    nothing(&mut rx).await;
    assert_eq!(w.engine.status("sac").waiting, 3);
    c.ack(first, Ok(())).await.unwrap();
    let Incoming::Trigger { trigger, .. } = next(&mut rx).await else {
        panic!()
    };
    assert_eq!(trigger, mqtt("sac/dev-1/events", "m2"));
}

#[tokio::test]
async fn jobs_run_up_to_their_concurrency_and_finish_on_their_queue() {
    let w = world(256);
    let jobs: Vec<ClaimedJob> = (1..=3).map(job).collect();
    let ids: Vec<Uuid> = jobs.iter().map(|j| j.job.id).collect();
    w.fake.jobs.lock().unwrap().extend(jobs);
    let (c, mut rx) = w
        .backend(
            w.token("sac", None),
            vec![TriggerSpec::Job {
                queue: "receipts".into(),
                concurrency: 2,
            }],
            "j",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();

    // Two at a time.
    let Incoming::Trigger { id: a, trigger: ta } = next(&mut rx).await else {
        panic!()
    };
    let Incoming::Trigger { id: b, .. } = next(&mut rx).await else {
        panic!()
    };
    assert_eq!(
        ta,
        Trigger::Job {
            id: ids[0].to_string(),
            queue: "receipts".into(),
            json: r#"{"n":1}"#.into(),
            attempt: 1
        }
    );
    nothing(&mut rx).await;

    // One done, one failed: the third comes, and the queue hears how each went.
    c.ack(a, Ok(())).await.unwrap();
    c.ack(b, Err("printer jammed".into())).await.unwrap();
    let Incoming::Trigger { trigger, .. } = next(&mut rx).await else {
        panic!()
    };
    assert!(matches!(trigger, Trigger::Job { ref id, .. } if *id == ids[2].to_string()));

    // The backend goes away with the third in flight: it goes back to its queue at once.
    drop(c);
    drop(rx);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut finished = w.fake.finished.lock().unwrap().clone();
    finished.sort_by_key(|(id, _)| *id);
    assert_eq!(
        finished,
        vec![
            (ids[0], None),
            (ids[1], Some("printer jammed".into())),
            (ids[2], Some("the backend went away".into())),
        ]
    );
    // Jobs are never parked for the next backend: their queue has them.
    assert_eq!(w.engine.status("sac").waiting, 0);
}

/// Takes and acks what arrives until nothing has for `quiet`: each trigger, and when it came.
async fn drain(
    c: &Client,
    rx: &mut mpsc::Receiver<Incoming>,
    quiet: Duration,
) -> Vec<(Trigger, std::time::Instant)> {
    let mut got = Vec::new();
    while let Ok(Some(Incoming::Trigger { id, trigger })) =
        tokio::time::timeout(quiet, rx.recv()).await
    {
        got.push((trigger, std::time::Instant::now()));
        c.ack(id, Ok(())).await.unwrap();
    }
    got
}

/// What billing holds back (`floor_core::meter`): a slowed team's triggers and jobs all run, a
/// few a second; a stopped one's jobs stay in their queue. One test, because the gates are the
/// whole process's.
#[tokio::test]
async fn slowed_teams_run_a_few_a_second_and_stopped_ones_wait() {
    use floor_core::meter::{FUNCTION_CALLS, Gate, SLOWED_PER_SECOND, set_gates};
    let slowed = Gate {
        slowed: true,
        ..Gate::default()
    };
    let stopped = Gate {
        stopped: [FUNCTION_CALLS.to_owned()].into(),
        ..Gate::default()
    };
    set_gates(HashMap::from([
        ("slow-mqtt".to_owned(), slowed.clone()),
        ("slow-jobs".to_owned(), slowed),
        ("stopped".to_owned(), stopped),
    ]));
    let hears = vec![TriggerSpec::Mqtt {
        filter: "+/events".into(),
    }];
    let works = vec![TriggerSpec::Job {
        queue: "receipts".into(),
        concurrency: 64,
    }];
    let quiet = Duration::from_millis(1500);
    let n = SLOWED_PER_SECOND as usize * 2 + 5;

    // Slowed, 25 messages at once: every one arrives, in order, over more than two seconds.
    let w = world(256);
    let (c, mut rx) = w
        .backend(w.token("slow-mqtt", None), hears, "m")
        .await
        .unwrap();
    c.ready().await.unwrap();
    settle().await;
    for i in 0..n {
        w.engine
            .on_mqtt("slow-mqtt/dev-1/events", format!("m{i}").as_bytes(), false);
    }
    let messages = async {
        let got = drain(&c, &mut rx, quiet).await;
        let want: Vec<Trigger> = (0..n)
            .map(|i| mqtt("slow-mqtt/dev-1/events", &format!("m{i}")))
            .collect();
        assert_eq!(got.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(), want);
        assert!(got[n - 1].1 - got[0].1 > Duration::from_millis(1500));
        assert_eq!(w.engine.status("slow-mqtt").waiting, 0);
    };

    // Slowed, 25 jobs: every one runs, none is bounced.
    let j = world(256);
    j.fake.jobs.lock().unwrap().extend((0..n as u32).map(job));
    let (jc, mut jrx) = j
        .backend(j.token("slow-jobs", None), works.clone(), "j")
        .await
        .unwrap();
    jc.ready().await.unwrap();
    let jobs = async {
        let got = drain(&jc, &mut jrx, quiet).await;
        assert_eq!(got.len(), n);
        assert!(got[n - 1].1 - got[0].1 > Duration::from_millis(1500));
        settle().await;
        let finished = j.fake.finished.lock().unwrap().clone();
        assert_eq!(finished.len(), n);
        assert!(finished.iter().all(|(_, e)| e.is_none()), "{finished:?}");
        assert!(j.fake.released.lock().unwrap().is_empty());
    };

    // Stopped: jobs stay in their queue, no attempt used.
    let s = world(256);
    s.fake.jobs.lock().unwrap().extend((0..5).map(job));
    let (sc, mut srx) = s
        .backend(s.token("stopped", None), works, "s")
        .await
        .unwrap();
    sc.ready().await.unwrap();
    let held = async {
        tokio::time::sleep(quiet).await;
        nothing(&mut srx).await;
        assert_eq!(s.fake.jobs.lock().unwrap().len(), 5);
        assert!(s.fake.finished.lock().unwrap().is_empty());
    };
    tokio::join!(messages, jobs, held);

    // Open again: they run.
    set_gates(HashMap::new());
    assert_eq!(drain(&sc, &mut srx, quiet).await.len(), 5);
}

#[tokio::test]
async fn mqtt_batches_fill_up_or_time_out() {
    let w = world(256);
    let (c, mut rx) = w
        .backend(
            w.token("sac", Some("a")),
            vec![TriggerSpec::MqttBatch {
                filter: "+/telemetry".into(),
                max: 3,
                window_ms: 200,
            }],
            "a",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();
    settle().await;

    // Three messages fill a batch: one trigger at once.
    for i in 0..3 {
        w.engine
            .on_mqtt(&format!("sac/gw-{i}/telemetry"), b"{}", false);
    }
    w.engine.on_mqtt("sac/gw-1/events", b"{}", false);
    let Incoming::Trigger { id, trigger } = next(&mut rx).await else {
        panic!()
    };
    let Trigger::MqttBatch { filter, messages } = trigger else {
        panic!("{trigger:?}")
    };
    assert_eq!(filter, "sac/+/telemetry");
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].topic, "sac/gw-0/telemetry", "oldest first");
    c.ack(id, Ok(())).await.unwrap();

    // One message waits for its window.
    w.engine.on_mqtt("sac/gw-9/telemetry", b"{}", false);
    nothing(&mut rx).await;
    let Incoming::Trigger { id, trigger } = next(&mut rx).await else {
        panic!()
    };
    assert!(matches!(&trigger, Trigger::MqttBatch { messages, .. } if messages.len() == 1));
    c.ack(id, Ok(())).await.unwrap();
    settle().await;

    let s = w.engine.status("sac");
    assert_eq!(s.batches_sent, 2);
    assert_eq!(s.batched_messages, 4);
    assert_eq!(
        s.backends[0].triggers,
        vec!["mqtt sac/+/telemetry, batches of 3 or 200 ms"]
    );

    let e = w
        .backend(
            w.token("sac", Some("b")),
            vec![TriggerSpec::MqttBatch {
                filter: "+/t".into(),
                max: 0,
                window_ms: 200,
            }],
            "b",
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(e, Error::Refused(_)), "{e:?}");
}

#[tokio::test]
async fn backends_subscribe_to_realtime_and_declare_channels() {
    let w = world(256);
    let (c, _rx) = w
        .backend(
            w.token("sac", Some("a")),
            vec![TriggerSpec::Channel {
                name: "gates".into(),
                roles: vec!["admin".into()],
                permission: Some("gates:read".into()),
                org: true,
            }],
            "a",
        )
        .await
        .unwrap();
    c.ready().await.unwrap();
    settle().await;
    let channels = w.fake.channels.lock().unwrap().clone();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].0, "sac");
    assert_eq!(channels[0].1[0].name, "gates");

    let (_, mut all) = c
        .subscribe(vec!["app:gates".into(), "mqtt:sac/+/health".into()], None)
        .await
        .unwrap();
    let (_, mut org_a) = c
        .subscribe(vec!["app:gates".into()], Some("org-a".into()))
        .await
        .unwrap();
    settle().await;
    w.fake.publish(
        "sac",
        "app:gates",
        Some("org-b"),
        serde_json::json!({ "n": 1 }),
    );
    w.fake.publish(
        "sac",
        "app:gates",
        Some("org-a"),
        serde_json::json!({ "n": 2 }),
    );
    w.fake
        .publish("sac", "app:other", None, serde_json::json!({ "n": 3 }));
    w.fake.publish(
        "sac",
        "mqtt:sac/gw-1/health",
        None,
        serde_json::json!({ "n": 4 }),
    );
    let recv = |rx: &mut mpsc::Receiver<floor::link::RealtimeMessage>| {
        let m = rx.try_recv().ok();
        m.map(|m| serde_json::from_str::<serde_json::Value>(&m.json).unwrap()["n"].clone())
    };
    settle().await;
    assert_eq!(recv(&mut all), Some(1.into()));
    assert_eq!(recv(&mut all), Some(2.into()));
    assert_eq!(recv(&mut all), Some(4.into()));
    assert_eq!(recv(&mut all), None);
    assert_eq!(recv(&mut org_a), Some(2.into()), "only its organization's");
    assert_eq!(recv(&mut org_a), None);

    // A pattern outside the project is refused.
    assert!(c.subscribe(vec!["mqtt:sl/#".into()], None).await.is_err());
}
