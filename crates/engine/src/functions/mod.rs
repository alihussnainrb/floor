//! Functions: a project's code as an HTTP server Floor starts when there's something to do
//! (docs/functions.md). This module gives them their events.
//!
//! - **One request per event**, signed; the answer is the ack. 2xx is done, 429 and 5xx (and no
//!   answer) are tried again, any other answer means the function doesn't want it.
//! - **In order per device.** One device's events for one handler go one at a time; devices and
//!   handlers side by side, up to the manifest's concurrency ([`queue`]).
//! - **Events wait while nothing can run them.** An instance that can't start doesn't use up an
//!   event's tries: they wait (capped, the oldest go first) while the start is retried with
//!   backoff, one event at a time.
//! - **Jobs keep their queue's rules**: a failed one is retried by its queue, and one that never
//!   reached the function goes back as if it hadn't been claimed.
//! - **Billing's holds apply** (`floor_core::meter`): a slowed team's events go a few a second; a
//!   stopped one's are let go, and its jobs stay in their queues.
//!
//! Who runs instances is somebody else's business ([`Instances`]); what a function calls back is
//! in [`bindings`].

pub mod bindings;
pub mod calls;
mod deliver;
pub(crate) mod dev;
pub mod manifest;
mod queue;

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use bytes::Bytes;
use floor_core::meter;
use futures_util::FutureExt as _;
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use self::calls::{Began, Call, Calls, Went};
use self::deliver::{Answer, Http, Post};
use self::manifest::{Manifest, On};
use self::queue::{Caps, Claimed, Item, Message, Queue, Shape, Timer, Work};
use crate::services::{BoxFut, JOB_LEASE_SECS, Services};
use crate::{ChannelSpec, CronSpec, EngineState, Who};

pub use deliver::Upstream;

/// Failures kept for the console.
const KEEP_FAILURES: usize = 20;
/// The longest wait between tries to start an instance.
const MAX_START_BACKOFF: Duration = Duration::from_secs(60);
/// How often dropped events are logged, per project.
const LOG_DROPS_EVERY: Duration = Duration::from_secs(60);
/// How often a slowed team's waiting events are looked at: the next may go.
const SLOWED_CHECK: Duration = Duration::from_millis(100);
/// How often a queue is looked at again while its team's function calls are stopped.
const STOPPED_CHECK: Duration = Duration::from_secs(1);
/// What finishing a job may take after its handler's time is up.
const LEASE_MARGIN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct FunctionsConfig {
    /// Events that may wait per project (MQTT and device events; jobs wait in their queues).
    pub max_waiting: usize,
    /// Their bytes per project.
    pub max_waiting_bytes: usize,
    /// How long after each failed try an event is tried again. After the last, it's dropped.
    pub retry_after: Vec<Duration>,
    /// How long a handler has for an event.
    pub event_timeout: Duration,
    /// How long a handler has for a job or a cron run: inside the job's lease.
    pub job_timeout: Duration,
    /// The first wait after an instance couldn't start; it doubles up to a minute.
    pub start_backoff: Duration,
}

impl Default for FunctionsConfig {
    fn default() -> Self {
        Self {
            max_waiting: 10_000,
            max_waiting_bytes: 64 * 1024 * 1024,
            retry_after: vec![Duration::from_secs(5), Duration::from_secs(25)],
            event_timeout: Duration::from_secs(60),
            job_timeout: Duration::from_secs(280),
            start_backoff: Duration::from_secs(1),
        }
    }
}

/// A deployed version of a project's functions.
#[derive(Debug)]
pub struct Version {
    pub project: String,
    pub project_id: Uuid,
    pub deployment: String,
    pub manifest: Manifest,
    /// Keys for event signatures (`FLOOR_EVENT_SECRET`): one, or two while one replaces the
    /// other.
    pub secrets: Vec<String>,
}

/// Who runs functions' instances (floord's deploys; a stand-in in tests).
pub trait Instances: Send + Sync + 'static {
    /// The version's instance, started first when none runs. Many ask at once while it starts:
    /// one start serves them all.
    fn acquire<'a>(&'a self, version: &'a Arc<Version>) -> BoxFut<'a, Result<Instance, String>>;
}

/// A running instance, for as long as this is held: an instance in use isn't stopped for being
/// idle.
pub struct Instance {
    pub at: Upstream,
    /// Its number among those that run.
    pub number: u32,
    /// Since when it runs.
    pub since: OffsetDateTime,
    /// Whoever asked waited for it to start: with how many others. None when it ran already.
    pub waited_with: Option<u32>,
    pub hold: Box<dyn std::any::Any + Send + Sync>,
}

/// One of the project's events, the ones its webhooks get.
#[derive(Debug, Clone)]
pub struct ProjectEvent {
    pub id: Uuid,
    pub kind: String,
    pub at: OffsetDateTime,
    /// Its data, as JSON.
    pub json: String,
    device: Option<String>,
}

impl ProjectEvent {
    pub fn new(id: Uuid, kind: impl Into<String>, at: OffsetDateTime, data: &Value) -> Self {
        Self {
            id,
            kind: kind.into(),
            at,
            json: data.to_string(),
            device: data["device"].as_str().map(str::to_owned),
        }
    }

    /// The device it's about, when it's about one: those events stay in order.
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }
}

/// Why nothing is delivered for now: the instance doesn't start.
struct Down {
    until: Instant,
    failures: u32,
    why: String,
}

#[derive(Default, Clone, Serialize)]
pub struct HandlerCounts {
    /// Events it finished.
    pub ok: u64,
    /// Failed tries that are tried again.
    pub retried: u64,
    /// Events given up on: too many failed tries, or too many waiting.
    pub dropped: u64,
    /// Events it refused.
    pub rejected: u64,
}

/// An event a handler failed, refused or never got, for the console.
#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub handler: String,
    pub event: String,
    pub attempt: u32,
    /// `retried`, `dropped` or `rejected`.
    pub outcome: &'static str,
    /// The start of the function's answer, or what went wrong.
    pub why: String,
}

struct State {
    /// The one that gets the events: the deployed one, or somebody's `floor dev`.
    version: Option<Arc<Version>>,
    deployed: Option<Arc<Version>>,
    devs: Vec<dev::Running>,
    queue: Queue,
    inflight: usize,
    down: Option<Down>,
    /// The team is slowed: what waits is looked at again in a moment.
    slowed: bool,
    /// Queues being claimed from.
    job_loops: HashSet<String>,
    /// Jobs claimed and not over yet, per queue.
    jobs: HashMap<String, usize>,
    device_listener: bool,
    event_listener: bool,
    http: Option<Http>,
    counts: HashMap<Arc<str>, HandlerCounts>,
    failures: VecDeque<Failure>,
    /// Since when `counts` counts.
    counted_since: OffsetDateTime,
    /// Dropped since they were last logged, and when that was.
    unlogged: (u64, Option<Instant>),
}

struct Project {
    name: String,
    state: Mutex<State>,
    /// A job is over, so its queue may be claimed from again.
    job_over: tokio::sync::Notify,
    limits: bindings::Limits,
}

struct Inner {
    services: Arc<dyn Services>,
    config: FunctionsConfig,
    instances: RwLock<Option<Arc<dyn Instances>>>,
    projects: RwLock<HashMap<String, Arc<Project>>>,
    /// Every `floor dev`, by its session.
    devs: Mutex<HashMap<String, Arc<dev::Dev>>>,
    /// Where each call is kept, when it is.
    calls: OnceLock<Calls>,
}

/// Every project's functions on this floord.
#[derive(Clone)]
pub struct Functions {
    inner: Arc<Inner>,
}

/// How a delivery went.
enum Outcome {
    /// What it said, and how long that took once an instance had it.
    Answered(Answer, Duration),
    /// It never got to the function: not a try.
    NotStarted(String),
    /// A job that waited so long that its lease is nearly over: its queue gives it out again.
    Expired,
}

impl Functions {
    pub(crate) fn new(services: Arc<dyn Services>, config: FunctionsConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                services,
                config,
                instances: RwLock::default(),
                projects: RwLock::default(),
                devs: Mutex::default(),
                calls: OnceLock::new(),
            }),
        }
    }

    /// Who starts instances. Until this is called, events wait.
    pub fn set_instances(&self, i: Arc<dyn Instances>) {
        *self.inner.instances.write().expect("functions lock") = Some(i);
    }

    /// Where each call is kept from now on. Only the first counts.
    pub fn set_calls(&self, calls: Calls) {
        let _ = self.inner.calls.set(calls);
    }

    /// Every call of the last day, where they're kept.
    pub fn calls(&self) -> Option<&Calls> {
        self.inner.calls.get()
    }

    fn project(&self, name: &str) -> Option<Arc<Project>> {
        self.inner
            .projects
            .read()
            .expect("functions lock")
            .get(name)
            .cloned()
    }

    fn project_or_new(&self, name: &str) -> Arc<Project> {
        if let Some(p) = self.project(name) {
            return p;
        }
        self.inner
            .projects
            .write()
            .expect("functions lock")
            .entry(name.to_owned())
            .or_insert_with(|| {
                Arc::new(Project {
                    name: name.to_owned(),
                    state: Mutex::new(State {
                        version: None,
                        deployed: None,
                        devs: Vec::new(),
                        queue: Queue::new(Caps {
                            items: self.inner.config.max_waiting,
                            bytes: self.inner.config.max_waiting_bytes,
                        }),
                        inflight: 0,
                        down: None,
                        slowed: false,
                        job_loops: HashSet::new(),
                        jobs: HashMap::new(),
                        device_listener: false,
                        event_listener: false,
                        http: None,
                        counts: HashMap::new(),
                        failures: VecDeque::new(),
                        counted_since: OffsetDateTime::now_utc(),
                        unlogged: (0, None),
                    }),
                    job_over: tokio::sync::Notify::new(),
                    limits: bindings::Limits::default(),
                })
            })
            .clone()
    }

    /// Makes `version` the project's deployed one: events go to it from now on, unless a `floor
    /// dev` takes them. Those waiting for a handler it still has go to it too.
    fn activate(&self, v: Arc<Version>) {
        let p = self.project_or_new(&v.project);
        self.change(&p, |st| st.deployed = Some(v));
    }

    /// Stops delivering to the project's functions; what waits is let go.
    fn deactivate(&self, project: &str) {
        if let Some(p) = self.project(project) {
            self.change(&p, |st| st.deployed = None);
        }
    }

    /// Changes what runs the project's functions, and with it who gets the events.
    fn change(&self, p: &Arc<Project>, f: impl FnOnce(&mut State)) {
        let mut st = p.state.lock().expect("project lock");
        f(&mut st);
        let asks = st.devs.iter().rev().find(|r| r.dev.takes_events);
        let next = match (asks, &st.deployed) {
            (Some(r), _) => Some(r.version.clone()),
            (None, Some(v)) => Some(v.clone()),
            (None, None) => st.devs.last().map(|r| r.version.clone()),
        };
        for r in &mut st.devs {
            let here = next.as_ref().is_some_and(|v| Arc::ptr_eq(v, &r.version));
            if r.told.replace(here) != Some(here) {
                r.dev.tell(floor::api::ToDev::Events { here });
            }
        }
        let same = match (&st.version, &next) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.go_live(p, &mut st, next);
        }
    }

    fn go_live(&self, p: &Arc<Project>, st: &mut State, version: Option<Arc<Version>>) {
        let shapes: Vec<Shape> = version
            .iter()
            .flat_map(|v| &v.manifest.handlers)
            .map(|h| Shape {
                name: h.name.clone(),
                kind: match &h.on {
                    // Jobs of another queue aren't this handler's.
                    On::Job { queue, .. } => format!("job:{queue}"),
                    on => on.kind().to_owned(),
                },
                batch: match &h.on {
                    On::Mqtt { batch, .. } => *batch,
                    _ => None,
                },
            })
            .collect();
        let has = |st: &State, want: fn(&On) -> bool| {
            st.version
                .as_ref()
                .is_some_and(|v| v.manifest.handlers.iter().any(|h| want(&h.on)))
        };
        st.version = version;
        // A new version may start where the last couldn't.
        st.down = None;
        st.counts.retain(|n, _| shapes.iter().any(|s| s.name == *n));
        let (gone, timers) = st.queue.set_handlers(&shapes, Instant::now());
        let mut dropped = 0;
        for item in gone {
            match item {
                Item::Job(j) => self.job_released(p, st, *j, "its handler is gone"),
                _ => dropped += 1,
            }
        }
        if dropped > 0 {
            tracing::warn!(project = %p.name, dropped, "a deploy left events with no handler: dropped");
            count(&p.name, "any", "dropped", dropped);
        }
        for t in timers {
            self.look_again(p, t);
        }
        let queues: Vec<String> = st
            .version
            .iter()
            .flat_map(|v| v.manifest.handlers.iter())
            .filter_map(|h| h.on.queue().map(|(q, _)| q))
            .collect();
        for q in queues {
            if st.job_loops.insert(q.clone()) {
                tokio::spawn(self.clone().claim_loop(p.clone(), q));
            }
        }
        if !st.device_listener
            && has(st, |on| matches!(on, On::Device(_)))
            && let Some(mut rx) = self.inner.services.device_events(&p.name)
        {
            st.device_listener = true;
            let (me, p) = (self.clone(), p.clone());
            tokio::spawn(async move {
                while let Some((event, json)) = rx.recv().await {
                    me.on_device(&p, &event, &json);
                }
                p.state.lock().expect("project lock").device_listener = false;
            });
        }
        if !st.event_listener
            && has(st, |on| matches!(on, On::Event(_)))
            && let Some(mut rx) = self.inner.services.project_events(&p.name)
        {
            st.event_listener = true;
            let (me, p) = (self.clone(), p.clone());
            tokio::spawn(async move {
                while let Some(e) = rx.recv().await {
                    me.on_event(&p, e);
                }
                p.state.lock().expect("project lock").event_listener = false;
            });
        }
        self.pump(p, st);
    }

    /// The project's deployed version, when it has functions.
    pub fn live(&self, project: &str) -> Option<Arc<Version>> {
        self.project(project)?
            .state
            .lock()
            .expect("project lock")
            .deployed
            .clone()
    }

    /// The schedules of the version that gets the events, and the channels of every one there
    /// is: a `floor dev`'s pages listen to its own too.
    pub(crate) fn declared(&self, project: &str) -> (Vec<CronSpec>, Vec<ChannelSpec>) {
        let Some(p) = self.project(project) else {
            return Default::default();
        };
        let st = p.state.lock().expect("project lock");
        let crons = st.version.iter().flat_map(|v| v.manifest.crons().cloned());
        let devs = st.devs.iter().rev().map(|r| &r.version);
        let mut channels: Vec<ChannelSpec> = Vec::new();
        for v in st.version.iter().chain(&st.deployed).chain(devs) {
            for c in &v.manifest.channels {
                if channels.iter().all(|o| o.name != c.name) {
                    channels.push(c.clone());
                }
            }
        }
        (crons.collect(), channels)
    }

    // --- events in ---------------------------------------------------------------------------

    /// An MQTT message anywhere on the broker.
    pub(crate) fn on_mqtt(&self, topic: &str, payload: &[u8], retain: bool) {
        let Some(p) = topic.split('/').next().and_then(|name| self.project(name)) else {
            return;
        };
        let mut st = p.state.lock().expect("project lock");
        let Some(v) = st.version.clone() else { return };
        let mut message = None;
        for h in &v.manifest.handlers {
            if let On::Mqtt { filter, .. } = &h.on
                && floor_mqtt::topic::matches(filter, topic)
            {
                let m: &Arc<Message> = message.get_or_insert_with(|| {
                    Arc::new(Message {
                        topic: topic.to_owned(),
                        payload: Bytes::copy_from_slice(payload),
                        retain,
                        at: OffsetDateTime::now_utc(),
                    })
                });
                self.push(&p, &mut st, &h.name, Item::Mqtt(m.clone()));
            }
        }
        if message.is_some() {
            self.pump(&p, &mut st);
        }
    }

    /// Whether `n` more messages on `topic` can wait for the functions that hear it without
    /// pushing others out.
    pub(crate) fn has_mqtt_room(&self, topic: &str, n: usize) -> bool {
        let mut levels = topic.split('/');
        let Some(p) = levels.next().and_then(|name| self.project(name)) else {
            return true;
        };
        let device = levels.next().unwrap_or_default();
        let st = p.state.lock().expect("project lock");
        let Some(v) = &st.version else { return true };
        let hear: Vec<&Arc<str>> = v
            .manifest
            .handlers
            .iter()
            .filter(|h| matches!(&h.on, On::Mqtt { filter, .. } if floor_mqtt::topic::matches(filter, topic)))
            .map(|h| &h.name)
            .collect();
        st.queue.has_room(&hear, device, n)
    }

    fn on_device(&self, p: &Arc<Project>, event: &str, json: &str) {
        let mut st = p.state.lock().expect("project lock");
        let Some(v) = st.version.clone() else { return };
        let mut item = None;
        for h in &v.manifest.handlers {
            if let On::Device(events) = &h.on
                && (events.is_empty() || events.iter().any(|e| e == event))
            {
                let item = item.get_or_insert_with(|| {
                    let data: Value = serde_json::from_str(json).unwrap_or_default();
                    let device = data["device"]
                        .as_str()
                        .or_else(|| data["command"]["hardware_id"].as_str())
                        .or_else(|| data["command"]["device"].as_str())
                        .unwrap_or_default();
                    Item::Device {
                        event: event.to_owned(),
                        device: device.to_owned(),
                        json: Arc::from(json),
                        at: OffsetDateTime::now_utc(),
                    }
                });
                self.push(p, &mut st, &h.name, item.clone());
            }
        }
        if item.is_some() {
            self.pump(p, &mut st);
        }
    }

    fn on_event(&self, p: &Arc<Project>, e: ProjectEvent) {
        let mut st = p.state.lock().expect("project lock");
        let Some(v) = st.version.clone() else { return };
        let e = Arc::new(e);
        for h in &v.manifest.handlers {
            if let On::Event(patterns) = &h.on
                && floor::link::event_matches(patterns, &e.kind)
            {
                self.push(p, &mut st, &h.name, Item::Event(e.clone()));
            }
        }
        self.pump(p, &mut st);
    }

    fn push(&self, p: &Arc<Project>, st: &mut State, handler: &Arc<str>, item: Item) {
        // (A stopped team's jobs go back to their queue instead, in `pump`.)
        if !matches!(item, Item::Job(_)) && meter::stopped(&p.name, meter::FUNCTION_CALLS) {
            count(&p.name, "any", "refused", 1);
            return;
        }
        let pushed = st.queue.push(handler, item, Instant::now());
        if let Some(t) = pushed.timer {
            self.look_again(p, t);
        }
        if pushed.dropped.is_empty() {
            return;
        }
        for h in &pushed.dropped {
            st.counts.entry(h.clone()).or_default().dropped += 1;
        }
        let n = pushed.dropped.len() as u64;
        count(&p.name, "any", "dropped", n);
        st.unlogged.0 += n;
        if st.unlogged.1.is_none_or(|t| t.elapsed() >= LOG_DROPS_EVERY) {
            tracing::warn!(project = %p.name, dropped = st.unlogged.0, waiting = st.queue.len(),
                "too many events wait for this project's functions: the oldest are dropped");
            st.unlogged = (0, Some(Instant::now()));
        }
    }

    /// Looks at a gathering batch again when its window ends.
    fn look_again(&self, p: &Arc<Project>, t: Timer) {
        let (me, p) = (self.clone(), p.clone());
        tokio::spawn(async move {
            tokio::time::sleep(t.after).await;
            let mut st = p.state.lock().expect("project lock");
            if let Some(t) = st.queue.gathered(&t.handler, &t.lane, Instant::now()) {
                me.look_again(&p, t);
            }
            me.pump(&p, &mut st);
        });
    }

    // --- jobs --------------------------------------------------------------------------------

    /// Claims jobs from `queue` while the live version has a handler for it.
    async fn claim_loop(self, p: Arc<Project>, queue: String) {
        loop {
            // Nothing is claimed that can't run.
            if meter::stopped(&p.name, meter::FUNCTION_CALLS) {
                tokio::time::sleep(STOPPED_CHECK).await;
                continue;
            }
            let over = p.job_over.notified();
            tokio::pin!(over);
            over.as_mut().enable();
            let (free, look_in) = {
                let mut st = p.state.lock().expect("project lock");
                let Some((_, most)) = handler_of(&st, &queue) else {
                    // The next version that wants it starts another loop.
                    st.job_loops.remove(&queue);
                    return;
                };
                let busy = st.jobs.get(&queue).copied().unwrap_or(0);
                // A slowed team's go a few a second: no use holding more than one.
                let most = if meter::slowed(&p.name) { 1 } else { most };
                match &st.down {
                    // Nothing can run it: leave jobs in their queue, but try with one when
                    // it's time and there's no event to try with.
                    Some(d) => {
                        let left = d.until.saturating_duration_since(Instant::now());
                        let one = left.is_zero() && st.inflight == 0 && busy == 0;
                        (usize::from(one), left.max(Duration::from_millis(100)))
                    }
                    None => (most.saturating_sub(busy).min(100), Duration::from_secs(5)),
                }
            };
            if free == 0 {
                let _ = tokio::time::timeout(look_in, over).await;
                continue;
            }
            let claimed = match self
                .inner
                .services
                .claim_jobs(&p.name, &queue, free as u32)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(project = %p.name, queue, error = %e, "claiming jobs for functions failed");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };
            if claimed.is_empty() {
                continue;
            }
            let until = Instant::now() + Duration::from_secs(u64::from(JOB_LEASE_SECS));
            let mut st = p.state.lock().expect("project lock");
            for j in claimed {
                *st.jobs.entry(queue.clone()).or_default() += 1;
                let c = Claimed {
                    job: j.job,
                    json: j.json,
                    attempt: j.attempt,
                    last: j.last,
                    tries: j.tries,
                    waited: j.due.map_or(Duration::ZERO, |t| {
                        (OffsetDateTime::now_utc() - t)
                            .try_into()
                            .unwrap_or_default()
                    }),
                    until,
                };
                match handler_of(&st, &queue) {
                    Some((name, _)) => self.push(&p, &mut st, &name, Item::Job(Box::new(c))),
                    None => self.job_released(&p, &mut st, c, "its handler is gone"),
                }
            }
            self.pump(&p, &mut st);
        }
    }

    fn job_over(&self, p: &Project, st: &mut State, queue: &str) {
        if let Some(n) = st.jobs.get_mut(queue) {
            *n = n.saturating_sub(1);
        }
        p.job_over.notify_waiters();
    }

    /// Hands a job back to its queue as if it hadn't been claimed.
    fn job_released(&self, p: &Arc<Project>, st: &mut State, j: Claimed, why: &str) {
        self.job_over(p, st, &j.job.queue);
        let after = st
            .down
            .as_ref()
            .map_or(Duration::ZERO, |d| {
                d.until.saturating_duration_since(Instant::now())
            })
            .max(Duration::from_secs(1));
        let (services, project, why) =
            (self.inner.services.clone(), p.name.clone(), why.to_owned());
        tokio::spawn(async move { services.release_job(&project, j.job, after, why).await });
    }

    // --- deliveries --------------------------------------------------------------------------

    /// Starts as many deliveries as may run.
    fn pump(&self, p: &Arc<Project>, st: &mut State) {
        let Some(v) = st.version.clone() else { return };
        // A Free team at its cap of function calls: nothing runs until the month starts over.
        if meter::stopped(&p.name, meter::FUNCTION_CALLS) {
            self.refuse_waiting(p, st);
            return;
        }
        loop {
            if st.inflight >= v.manifest.limits.concurrency {
                return;
            }
            // While it can't start, one event at a time finds out whether it can again.
            if let Some(d) = &st.down
                && (st.inflight > 0 || Instant::now() < d.until)
            {
                return;
            }
            let Some(work) = st.queue.next() else { return };
            if !meter::admit(&p.name, meter::FUNCTION_CALLS) {
                // Slowed: it keeps its place until the team may do one more.
                st.queue.put_back(work);
                self.wait_slowed(p, st);
                return;
            }
            st.inflight += 1;
            let (me, p, v) = (self.clone(), p.clone(), v.clone());
            let running = st.devs.iter().find(|r| Arc::ptr_eq(&r.version, &v));
            let dev = running.map(|r| r.dev.clone());
            tokio::spawn(async move {
                let mut call = None;
                // A bug here must not take one of the project's places for good.
                let outcome =
                    AssertUnwindSafe(me.attempt(&p, &v, dev.as_deref(), &work, &mut call))
                        .catch_unwind()
                        .await
                        .unwrap_or_else(|_| {
                            let why = Answer::Failed(None, "Floor failed to deliver it".into());
                            Outcome::Answered(why, Duration::ZERO)
                        });
                me.settle(&p, work, outcome, dev.is_some(), call);
            });
        }
    }

    /// Looks again soon at what waits for a slowed team.
    fn wait_slowed(&self, p: &Arc<Project>, st: &mut State) {
        if std::mem::replace(&mut st.slowed, true) {
            return;
        }
        let (me, p) = (self.clone(), p.clone());
        tokio::spawn(async move {
            tokio::time::sleep(SLOWED_CHECK).await;
            let mut st = p.state.lock().expect("project lock");
            st.slowed = false;
            me.pump(&p, &mut st);
        });
    }

    /// Lets go of what waits for a stopped team; its jobs go back to their queues.
    fn refuse_waiting(&self, p: &Arc<Project>, st: &mut State) {
        while let Some(w) = st.queue.next() {
            st.queue.done(&w, Instant::now());
            match w.job().cloned() {
                Some(j) => self.job_released(p, st, j, "its team's function calls are stopped"),
                None => count(&p.name, kind_of(&w), "refused", w.items.len() as u64),
            }
        }
    }

    async fn attempt(
        &self,
        p: &Project,
        v: &Arc<Version>,
        dev: Option<&dev::Dev>,
        w: &Work,
        call: &mut Option<Call>,
    ) -> Outcome {
        let within = match w.job() {
            Some(j) => {
                let left = j
                    .until
                    .saturating_duration_since(Instant::now())
                    .saturating_sub(LEASE_MARGIN);
                if left < Duration::from_secs(10) {
                    return Outcome::Expired;
                }
                left.min(self.inner.config.job_timeout)
            }
            None => self.inner.config.event_timeout,
        };
        let (kind, body) = match self.body(v, w).await {
            Ok(b) => b,
            Err(e) => return Outcome::NotStarted(format!("reading the event's device: {e}")),
        };
        let body = Bytes::from(body);
        *call = self
            .calls()
            .map(|c| c.begin(&v.project, v.project_id, self.began(v, w, &body)));
        let post = Post {
            handler: &w.handler,
            id: &w.id,
            kind: &kind,
            attempt: w.job().map_or(w.attempt, |j| j.attempt),
            call: call.as_ref().map(Call::id),
            body,
        };
        if let Some(dev) = dev {
            if let Some(c) = call {
                c.runs_in_dev();
            }
            let started = Instant::now();
            return match dev.post(post, within).await {
                Answer::Unreachable(why) => Outcome::NotStarted(why),
                a => Outcome::Answered(a, started.elapsed()),
            };
        }
        let instances = self.inner.instances.read().expect("functions lock").clone();
        let Some(instances) = instances else {
            return Outcome::NotStarted("functions don't run on this Floor".into());
        };
        let instance = match instances.acquire(v).await {
            Ok(i) => i,
            Err(e) => return Outcome::NotStarted(e),
        };
        let http = {
            let mut st = p.state.lock().expect("project lock");
            match &st.http {
                Some(h) if *h.to() == instance.at => h.clone(),
                _ => st.http.insert(Http::new(instance.at.clone())).clone(),
            }
        };
        if let Some(c) = call {
            c.runs_on(&instance);
        }
        let started = Instant::now();
        let answer = http.post(post, &v.secrets, within).await;
        drop(instance.hold);
        match answer {
            Answer::Unreachable(why) => Outcome::NotStarted(why),
            a => Outcome::Answered(a, started.elapsed()),
        }
    }

    /// What this delivery is, for the project's calls.
    fn began(&self, v: &Version, w: &Work, body: &Bytes) -> Began {
        let job = w.job();
        let about = match w.items.first() {
            Some(Item::Mqtt(_)) if w.batch => match w.items.len() {
                1 => Some("1 message".to_owned()),
                n => Some(format!("{n} messages")),
            },
            Some(Item::Mqtt(m)) => Some(m.device().to_owned()),
            Some(Item::Device { event, device, .. }) => Some(format!("{device} {event}")),
            Some(Item::Event(e)) => Some(e.kind.clone()),
            Some(Item::Job(j)) if kind_of(w) == "job" => calls::in_short(&j.json),
            _ => None,
        };
        Began {
            kind: kind_of(w),
            what: w.handler.to_string(),
            about: about.filter(|a| !a.is_empty()),
            method: None,
            deployment: v.deployment.clone(),
            event: job
                .map(|j| j.job.id)
                .or_else(|| Uuid::try_parse(w.id.strip_prefix("evt_")?).ok()),
            attempt: job.map_or(w.attempt, |j| j.attempt),
            tries: job.map_or(self.inner.config.retry_after.len() as u32 + 1, |j| j.tries),
            queued: w.since.elapsed() + job.map_or(Duration::ZERO, |j| j.waited),
            body: Some(body.clone()),
            token: None,
            agent: None,
        }
    }

    /// The event's type and JSON.
    async fn body(&self, v: &Version, w: &Work) -> Result<(String, String), String> {
        let mut devices: Vec<String> = w
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Mqtt(m) => Some(m.device().to_owned()),
                Item::Device { device, .. } => Some(device.clone()),
                _ => None,
            })
            .filter(|d| !d.is_empty())
            .collect();
        devices.sort_unstable();
        devices.dedup();
        // Read at each try: a device may have moved to another organization since.
        let orgs = if devices.is_empty() {
            HashMap::new()
        } else {
            let who = Who {
                project: v.project.clone(),
                project_id: v.project_id,
                deployment: Some(v.deployment.clone()),
                link: String::new(),
            };
            self.inner.services.device_orgs(&who, &devices).await?
        };
        let raw = |json: &str| serde_json::from_str::<Value>(json).unwrap_or(Value::Null);
        let message = |m: &Message| {
            let mut b = json!({
                "topic": m.topic,
                "device": m.device(),
                "org": orgs.get(m.device()),
                "retain": m.retain,
                "at": rfc3339(m.at),
            });
            match std::str::from_utf8(&m.payload) {
                Ok(text) => b["text"] = Value::from(text),
                Err(_) => {
                    b["payload_b64"] =
                        Value::from(base64::engine::general_purpose::STANDARD.encode(&m.payload));
                }
            }
            b
        };
        let on = v
            .manifest
            .handlers
            .iter()
            .find(|h| h.name == w.handler)
            .map(|h| &h.on);
        let (kind, body) = match w.items.first() {
            Some(Item::Mqtt(_)) if w.batch => {
                let messages: Vec<Value> = w
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Mqtt(m) => Some(message(m)),
                        _ => None,
                    })
                    .collect();
                let filter = match on {
                    Some(On::Mqtt { filter, .. }) => filter.as_str(),
                    _ => "",
                };
                (
                    "mqtt.batch".to_owned(),
                    json!({ "filter": filter, "messages": messages }),
                )
            }
            Some(Item::Mqtt(m)) => ("mqtt.message".to_owned(), message(m)),
            Some(Item::Device {
                event,
                device,
                json,
                at,
            }) => (
                format!("device.{event}"),
                json!({
                    "event": event, "device": device, "org": orgs.get(device),
                    "at": rfc3339(*at), "data": raw(json),
                }),
            ),
            Some(Item::Event(e)) => (
                "event".to_owned(),
                json!({
                    "id": e.id, "type": e.kind, "created_at": rfc3339(e.at), "data": raw(&e.json),
                }),
            ),
            Some(Item::Job(j)) => {
                let payload = raw(&j.json);
                match on {
                    Some(On::Cron(c)) => {
                        // A run asked for by hand has no due time: it's due now.
                        let due = payload["scheduled_at"]
                            .as_str()
                            .map_or_else(|| rfc3339(OffsetDateTime::now_utc()), str::to_owned);
                        (
                            "cron".to_owned(),
                            json!({ "name": c.name, "scheduled_at": due }),
                        )
                    }
                    _ => (
                        "job".to_owned(),
                        json!({
                            "queue": j.job.queue, "id": j.job.id, "payload": payload,
                            "attempt": j.attempt,
                        }),
                    ),
                }
            }
            None => return Err("nothing to deliver".into()),
        };
        Ok((kind, body.to_string()))
    }

    /// A delivery is over: what it means for the event, its lane and the project.
    fn settle(
        &self,
        p: &Arc<Project>,
        w: Work,
        outcome: Outcome,
        in_dev: bool,
        call: Option<Call>,
    ) {
        let mut st = p.state.lock().expect("project lock");
        st.inflight = st.inflight.saturating_sub(1);
        let kind = kind_of(&w);
        let (answer, took) = match outcome {
            Outcome::NotStarted(why) => {
                if let Some(c) = call {
                    c.never_was();
                }
                self.not_started(p, &mut st, w, &why);
                return;
            }
            Outcome::Expired => {
                if let Some(j) = w.job().cloned() {
                    self.job_released(p, &mut st, j, "it waited too long for its handler");
                }
                st.queue.done(&w, Instant::now());
                self.pump(p, &mut st);
                return;
            }
            Outcome::Answered(a, took) => (a, took),
        };
        st.down = None;
        // Whatever came of it, the function ran: the project pays for that, unless it ran on
        // somebody's own machine.
        if !in_dev {
            meter::add(&p.name, meter::FUNCTION_CALLS, 1);
            // Wall time, at least 1 ms a call (not billed).
            let ms = took.as_millis().clamp(1, i64::MAX as u128) as i64;
            meter::add(&p.name, meter::FUNCTION_WALL_MS, ms);
        }
        metrics::histogram!("floor_functions_event_seconds",
            "project" => p.name.clone(), "type" => kind)
        .record(took.as_secs_f64());

        let tries = self.inner.config.retry_after.len() as u32 + 1;
        let last = w.job().map_or(w.attempt >= tries, |j| j.last);
        let again = if last { Went::Dropped } else { Went::Retried };
        let (went, status, why) = match answer {
            Answer::Done => (Went::Ok, None, None),
            Answer::Rejected(status, body) => {
                (Went::Rejected, Some(status).filter(|s| *s > 0), Some(body))
            }
            Answer::Failed(status, why) => (again, status, Some(why)),
            Answer::Unreachable(why) => (again, None, Some(why)),
        };
        if let Some(c) = call {
            c.over(went, status, why.as_deref());
        }
        let outcome = went.name();
        let why = why.map(|why| match status {
            Some(s) => format!("{s}: {why}"),
            None => why,
        });
        count(&p.name, kind, outcome, 1);
        {
            let c = st.counts.entry(w.handler.clone()).or_default();
            *match outcome {
                "ok" => &mut c.ok,
                "retried" => &mut c.retried,
                "dropped" => &mut c.dropped,
                _ => &mut c.rejected,
            } += 1;
        }
        if let Some(why) = &why {
            let attempt = w.job().map_or(w.attempt, |j| j.attempt);
            tracing::warn!(project = %p.name, handler = %w.handler, event = %w.id, attempt, outcome,
                why = %why, "a function didn't take an event");
            if st.failures.len() >= KEEP_FAILURES {
                st.failures.pop_front();
            }
            st.failures.push_back(Failure {
                at: OffsetDateTime::now_utc(),
                handler: w.handler.to_string(),
                event: w.id.clone(),
                attempt,
                outcome,
                why: why.clone(),
            });
        }

        if let Some(j) = w.job() {
            // Its queue decides when it's tried again.
            let (services, project, job) =
                (self.inner.services.clone(), p.name.clone(), j.job.clone());
            self.job_over(p, &mut st, &j.job.queue);
            let rejected = outcome == "rejected";
            tokio::spawn(async move {
                match why {
                    Some(why) if rejected => services.reject_job(&project, job, why).await,
                    why => services.finish_job(&project, job, why).await,
                }
            });
        } else if outcome == "retried" {
            let after = self.inner.config.retry_after[w.attempt as usize - 1];
            let (handler, lane) = (w.handler.clone(), w.lane.clone());
            if st.queue.hold(w).is_none() {
                let (me, p) = (self.clone(), p.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(after).await;
                    let mut st = p.state.lock().expect("project lock");
                    st.queue.release(&handler, &lane, Instant::now());
                    me.pump(&p, &mut st);
                });
            }
            self.pump(p, &mut st);
            return;
        }
        if let Some(t) = st.queue.done(&w, Instant::now()) {
            self.look_again(p, t);
        }
        self.pump(p, &mut st);
    }

    /// Nothing could run `w`: it keeps its place, and the start is tried again later.
    fn not_started(&self, p: &Arc<Project>, st: &mut State, w: Work, why: &str) {
        let now = Instant::now();
        // Events that were waiting on the same start fail with it: that's one failure.
        if st.down.as_ref().is_none_or(|d| now >= d.until) {
            let failures = st.down.as_ref().map_or(0, |d| d.failures) + 1;
            let wait = self
                .inner
                .config
                .start_backoff
                .saturating_mul(1 << (failures - 1).min(10))
                .min(MAX_START_BACKOFF);
            if failures == 1 || st.down.as_ref().is_some_and(|d| d.why != why) {
                tracing::warn!(project = %p.name, why, "functions can't run: events wait");
            }
            metrics::counter!("floor_functions_start_failures_total", "project" => p.name.clone())
                .increment(1);
            st.down = Some(Down {
                until: now + wait,
                failures,
                why: why.to_owned(),
            });
            let (me, p) = (self.clone(), p.clone());
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let mut st = p.state.lock().expect("project lock");
                me.pump(&p, &mut st);
                p.job_over.notify_waiters();
            });
        }
        match w.job() {
            // Its lease runs while it waits here: better back in its queue.
            Some(j) => {
                let j = j.clone();
                st.queue.done(&w, now);
                self.job_released(p, st, j, why);
            }
            None => {
                if st.queue.put_back(w).is_some() {
                    count(&p.name, "any", "dropped", 1);
                }
            }
        }
    }

    // --- status ------------------------------------------------------------------------------

    /// The project's functions, for the console and the CLI; none when it has none.
    pub fn status(&self, project: &str) -> Option<FunctionsStatus> {
        let p = self.project(project)?;
        let st = p.state.lock().expect("project lock");
        let v = st.version.as_ref()?;
        Some(FunctionsStatus {
            deployment: v.deployment.clone(),
            dev: st
                .devs
                .iter()
                .find(|r| Arc::ptr_eq(&r.version, v))
                .map(|r| r.dev.name.clone()),
            in_flight: st.inflight,
            waiting: st.queue.len(),
            max_waiting: self.inner.config.max_waiting,
            not_running: st.down.as_ref().map(|d| d.why.clone()),
            counted_since: st.counted_since,
            handlers: v
                .manifest
                .handlers
                .iter()
                .map(|h| HandlerStatus {
                    name: h.name.to_string(),
                    kind: h.on.kind(),
                    waiting: st.queue.waiting(&h.name),
                    counts: st.counts.get(&h.name).cloned().unwrap_or_default(),
                })
                .collect(),
            failures: st.failures.iter().rev().cloned().collect(),
        })
    }
}

/// The live handler of `queue`'s jobs, and how many it takes at once.
fn handler_of(st: &State, queue: &str) -> Option<(Arc<str>, usize)> {
    st.version.as_ref()?.manifest.handlers.iter().find_map(|h| {
        h.on.queue()
            .filter(|(q, _)| q == queue)
            .map(|(_, most)| (h.name.clone(), most))
    })
}

fn kind_of(w: &Work) -> &'static str {
    match w.items.first() {
        Some(Item::Mqtt(_)) => "mqtt",
        Some(Item::Device { .. }) => "device",
        Some(Item::Event(_)) => "event",
        Some(Item::Job(j)) if j.job.queue.starts_with("floor.cron.") => "cron",
        Some(Item::Job(_)) => "job",
        None => "any",
    }
}

fn count(project: &str, kind: &'static str, outcome: &'static str, n: u64) {
    metrics::counter!("floor_functions_events_total",
        "project" => project.to_owned(), "type" => kind, "outcome" => outcome)
    .increment(n);
}

fn rfc3339(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

impl EngineState {
    /// This floord's functions.
    pub fn functions(&self) -> &Functions {
        &self.inner.functions
    }

    /// Makes `version` its project's live functions, with its schedules and channels.
    pub fn activate_functions(&self, version: impl Into<Arc<Version>>) {
        let version = version.into();
        let project = version.project.clone();
        self.inner.functions.activate(version);
        self.sync_declared(&project);
    }

    /// Takes the project's functions away.
    pub fn deactivate_functions(&self, project: &str) {
        self.inner.functions.deactivate(project);
        self.sync_declared(project);
    }
}

#[derive(Debug, Serialize)]
pub struct FunctionsStatus {
    pub deployment: String,
    /// The machine whose `floor dev` gets the events for now, in place of the deployed ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dev: Option<String>,
    /// Events being handled.
    pub in_flight: usize,
    /// Events waiting for a handler.
    pub waiting: usize,
    /// How many may wait before the oldest are dropped.
    pub max_waiting: usize,
    /// Why no instance runs, while events wait for one that doesn't start.
    pub not_running: Option<String>,
    /// Since when the handlers' counts count: since Floor started, or later.
    #[serde(with = "time::serde::rfc3339")]
    pub counted_since: OffsetDateTime,
    pub handlers: Vec<HandlerStatus>,
    /// The latest events that weren't taken, newest first.
    pub failures: Vec<Failure>,
}

#[derive(Debug, Serialize)]
pub struct HandlerStatus {
    pub name: String,
    /// `mqtt`, `device`, `event`, `job` or `cron`.
    pub kind: &'static str,
    pub waiting: usize,
    #[serde(flatten)]
    pub counts: HandlerCounts,
}

impl std::fmt::Debug for HandlerCounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ok, {} retried, {} dropped, {} rejected",
            self.ok, self.retried, self.dropped, self.rejected
        )
    }
}
