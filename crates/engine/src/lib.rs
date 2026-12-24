//! Floor engine: runs product backends serverless-style (docs/engine.md, docs/framework-plan.md).
//!
//! A backend is a native process, deployed as an app (`floor-app@` on a Floor server). It
//! connects to the engine over the Floor link ([`floor::link`]) with a token naming its project,
//! says what it wants to hear, and says when it's ready. From then on the engine:
//!
//! - **feeds it triggers**: MQTT messages on its filters (always inside its project's prefix),
//!   device events from the realtime hub, and ticks (one run at a time);
//! - **delivers at least once**: a trigger stays in flight until the backend acks it; if the
//!   backend drops, its unacked triggers go to the next one. While no version is live (a
//!   restart, a crash), triggers wait in a bounded queue;
//! - **swaps versions**: the newest backend that says it's ready becomes the project's live one,
//!   and the one before is told to drain (it finishes what it has; its acks still count);
//! - **answers its calls** in process, for its own project only: realtime, MQTT publish, device
//!   commands, KV, queues, secrets ([`services`]).
//!
//! Functions (docs/functions.md) get the same triggers as signed HTTP requests and make the same
//! calls over a socket of their own: [`functions`].

pub(crate) mod conn;
pub mod functions;
pub mod http;
pub mod services;
mod token;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor::link::{ToBackend, Trigger, TriggerSpec};
use floor_core::{SecretBox, meter};
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use uuid::Uuid;

pub use conn::{handle, serve};
pub use functions::ProjectEvent;
pub use services::{ClaimedJob, FloorServices, Services};

/// Triggers a backend may have in flight before more wait.
const DEFAULT_MAX_INFLIGHT: usize = 256;
/// Triggers kept per project while no version is live; the oldest go first.
const DEFAULT_MAX_PARKED: usize = 10_000;
/// The shortest tick.
pub const MIN_TICK: Duration = Duration::from_millis(100);
/// How often ticks are checked.
const TICK_CHECK: Duration = Duration::from_millis(20);
/// How often waiting triggers are looked at again (sooner when a backend acks or gets ready).
const WAITING_CHECK: Duration = Duration::from_millis(100);
/// How often a job loop looks again while its team's function calls are stopped.
const STOPPED_CHECK: Duration = Duration::from_secs(1);
/// How long a job handed back to its queue waits there before it can be claimed again.
const RELEASED_FOR: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Where backends connect: `unix:/run/floor/link.sock`, or `127.0.0.1:7811` on a laptop.
    pub listen: String,
    pub max_inflight: usize,
    pub max_parked: usize,
    pub functions: functions::FunctionsConfig,
}

impl EngineConfig {
    pub fn new(listen: impl Into<String>) -> Self {
        Self {
            listen: listen.into(),
            max_inflight: DEFAULT_MAX_INFLIGHT,
            max_parked: DEFAULT_MAX_PARKED,
            functions: functions::FunctionsConfig::default(),
        }
    }
}

/// A connected backend's identity, from its token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub project: String,
    pub project_id: Uuid,
    pub deployment: Option<String>,
    /// The engine connection, once it's connected (`engine:<floord boot>:<connection>`): what
    /// holds its locks and subscriptions. Empty before.
    pub link: String,
}

/// A backend's trigger spec, checked and made absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spec {
    Mqtt(String),
    Device(Vec<String>),
    /// The project's events: types, `prefix.*` or `*`; none means all.
    Event(Vec<String>),
    Every {
        name: String,
        every: Duration,
    },
    Job {
        queue: String,
        concurrency: usize,
    },
    /// Kept as the cron entry `floor.<name>`; its runs come as jobs on `floor.cron.<name>`
    /// (a `Job` spec next to it).
    Cron(CronSpec),
    /// Who may listen on a realtime `app:` channel; nothing is delivered for it.
    Channel(ChannelSpec),
    /// MQTT messages on an absolute filter, in batches of up to `max` or `window`.
    MqttBatch {
        filter: String,
        max: usize,
        window: Duration,
    },
}

/// A declared realtime channel's access, as the live backend sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSpec {
    pub name: String,
    pub roles: Vec<String>,
    pub permission: Option<String>,
    pub org: bool,
}

/// The most messages in one batch, and its most bytes (a link frame is 4 MiB).
pub const MAX_BATCH: usize = 5_000;
const MAX_BATCH_BYTES: usize = 2 * 1024 * 1024;
/// Batch windows: 10 ms to 60 s.
const MIN_BATCH_WINDOW: Duration = Duration::from_millis(10);
const MAX_BATCH_WINDOW: Duration = Duration::from_secs(60);

/// MQTT messages gathering for one batched filter.
#[derive(Default)]
struct Batch {
    messages: Vec<floor::link::MqttMessage>,
    bytes: usize,
    /// Bumped at each flush, so a window's timer flushes only the batch it was started for.
    generation: u64,
}

/// A backend's cron trigger, as Floor's cron entry for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSpec {
    pub name: String,
    pub schedule: String,
    pub timezone: Option<String>,
}

impl CronSpec {
    /// The project's cron entry for it.
    pub fn entry(&self) -> String {
        format!("floor.{}", self.name)
    }
}

/// A claimed queue job: what finishing it needs.
#[derive(Debug, Clone)]
pub struct JobRef {
    pub id: Uuid,
    pub lease: Uuid,
    pub queue: String,
}

#[derive(Debug, Clone)]
struct Pending {
    trigger: Trigger,
    /// A tick's name: ticks are never queued or sent twice.
    tick: Option<String>,
    /// A queue job: never queued here or sent twice (the queue retries it).
    job: Option<JobRef>,
    attempts: u32,
}

struct Conn {
    tx: mpsc::Sender<ToBackend>,
    /// Ends the link.
    close: Arc<tokio::sync::Notify>,
    name: String,
    pid: u32,
    deployment: Option<String>,
    specs: Vec<Spec>,
    ready: bool,
    draining: bool,
    connected_at: OffsetDateTime,
    inflight: HashMap<u64, Pending>,
    /// When each in-flight trigger went out: its handler time is metered at the ack.
    sent: HashMap<u64, Instant>,
    delivered: u64,
    acked: u64,
    failed: u64,
}

struct Tick {
    due: Instant,
    every: Duration,
    busy: bool,
}

#[derive(Default)]
struct Slot {
    /// What the live version wants; kept when it drops, so its triggers wait for the next.
    specs: Vec<Spec>,
    live: Option<u64>,
    conns: HashMap<u64, Conn>,
    parked: VecDeque<Pending>,
    ticks: HashMap<String, Tick>,
    devices_listening: bool,
    events_listening: bool,
    /// Queues whose jobs are being claimed for this project.
    job_loops: HashSet<String>,
    /// Batched MQTT filters' messages, gathering.
    batches: HashMap<String, Batch>,
    redelivered: u64,
    dropped: u64,
    skipped_ticks: u64,
    /// Batches sent, and the messages in them.
    batches_sent: u64,
    batched_messages: u64,
}

struct Inner {
    db: PgPool,
    secrets: SecretBox,
    services: Arc<dyn Services>,
    config: EngineConfig,
    projects: Mutex<HashMap<String, Slot>>,
    next_conn: AtomicU64,
    /// This floord's run, in lock holders' names (`engine:<boot>:<connection>`).
    boot: String,
    next_trigger: AtomicU64,
    /// Told of each trigger for a project (idle backends sleep and wake).
    activity: std::sync::RwLock<Option<TriggerActivity>>,
    functions: functions::Functions,
    /// Held while a project's schedules and channels are written: the last writer has read
    /// what's live last.
    syncing: tokio::sync::Mutex<()>,
}

/// A trigger (not a tick) for this project's backend: note it. A future comes back when the
/// backend must start first (it was stopped for being idle); the trigger waits parked meanwhile.
pub type TriggerActivity = Arc<
    dyn Fn(&str) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct EngineState {
    inner: Arc<Inner>,
}

impl EngineState {
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        services: Arc<dyn Services>,
        config: EngineConfig,
    ) -> Self {
        let functions = functions::Functions::new(services.clone(), config.functions.clone());
        let me = Self {
            inner: Arc::new(Inner {
                functions,
                syncing: tokio::sync::Mutex::default(),
                db,
                secrets,
                services,
                config,
                projects: Mutex::default(),
                next_conn: AtomicU64::new(1),
                boot: Uuid::now_v7().simple().to_string(),
                next_trigger: AtomicU64::new(1),
                activity: std::sync::RwLock::default(),
            }),
        };
        // Locks held by an earlier floord's connections: those backends are gone.
        let (services, boot) = (me.inner.services.clone(), me.inner.boot.clone());
        tokio::spawn(async move { services.engine_started(&boot).await });
        let weak = Arc::downgrade(&me.inner);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(TICK_CHECK);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                EngineState { inner }.run_ticks();
            }
        });
        let weak = Arc::downgrade(&me.inner);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(WAITING_CHECK);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                EngineState { inner }.run_waiting();
            }
        });
        me
    }

    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Who hears of triggers for backends (floord's deploys, for idle backends).
    pub fn set_activity(&self, f: TriggerActivity) {
        *self.inner.activity.write().expect("activity lock") = Some(f);
    }

    pub(crate) fn db(&self) -> &PgPool {
        &self.inner.db
    }

    pub(crate) fn services(&self) -> &Arc<dyn Services> {
        &self.inner.services
    }

    /// The name a connection holds locks and subscriptions under.
    pub(crate) fn link_name(&self, conn: u64) -> String {
        format!("engine:{}:{conn}", self.inner.boot)
    }

    /// A link token for a backend of `project` (and its deployment, when it's one).
    pub fn issue_token(
        &self,
        project: &str,
        project_id: Uuid,
        deployment: Option<&str>,
    ) -> anyhow::Result<String> {
        token::issue(&self.inner.secrets, project, project_id, deployment)
    }

    pub(crate) fn verify_token(&self, token: &str) -> Result<Who, String> {
        token::verify(&self.inner.secrets, token)
    }

    /// The broker's hooks with the engine listening too: every message also goes to the
    /// backends that asked for it.
    pub fn wrap_hooks(&self, hooks: floor_mqtt::Hooks) -> floor_mqtt::Hooks {
        let me = self.clone();
        let before = hooks.message.clone();
        floor_mqtt::Hooks {
            message: Some(Arc::new(move |m: &floor_mqtt::Message| {
                if let Some(h) = &before {
                    h(m);
                }
                me.on_mqtt(&m.topic, &m.payload, m.retain);
            })),
            ..hooks
        }
    }

    /// Whether `n` more messages on `topic` can wait for the project's backend and its functions
    /// without pushing others out. True when nothing there wants them one by one, and when no
    /// backend is up (they wait, and the oldest go, as ever).
    pub fn has_mqtt_room(&self, topic: &str, n: usize) -> bool {
        if !self.inner.functions.has_mqtt_room(topic, n) {
            return false;
        }
        let Some(project) = topic.split('/').next() else {
            return true;
        };
        let projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get(project) else {
            return true;
        };
        slot.live.is_none()
            || !slot
                .specs
                .iter()
                .any(|s| matches!(s, Spec::Mqtt(f) if floor_mqtt::topic::matches(f, topic)))
            || slot.parked.len() + n <= self.inner.config.max_parked
    }

    /// An MQTT message: to the project's live backend if one of its filters matches, and to its
    /// functions.
    pub fn on_mqtt(&self, topic: &str, payload: &[u8], retain: bool) {
        if floor_realtime::connect::is_ring(topic) {
            return;
        }
        self.inner.functions.on_mqtt(topic, payload, retain);
        let Some(project) = topic.split('/').next() else {
            return;
        };
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        let wanted = slot
            .specs
            .iter()
            .any(|s| matches!(s, Spec::Mqtt(f) if floor_mqtt::topic::matches(f, topic)));
        if wanted {
            let p = Pending {
                trigger: Trigger::Mqtt {
                    topic: topic.to_owned(),
                    payload: payload.to_vec(),
                    retain,
                },
                tick: None,
                job: None,
                attempts: 0,
            };
            self.offer(project, slot, p);
        }
        let batched: Vec<(String, usize, Duration)> = slot
            .specs
            .iter()
            .filter_map(|s| match s {
                Spec::MqttBatch {
                    filter,
                    max,
                    window,
                } if floor_mqtt::topic::matches(filter, topic) => {
                    Some((filter.clone(), *max, *window))
                }
                _ => None,
            })
            .collect();
        for (filter, max, window) in batched {
            let b = slot.batches.entry(filter.clone()).or_default();
            let first = b.messages.is_empty();
            b.bytes += topic.len() + payload.len() + 16;
            b.messages.push(floor::link::MqttMessage {
                topic: topic.to_owned(),
                payload: payload.to_vec(),
                retain,
            });
            if b.messages.len() >= max || b.bytes >= MAX_BATCH_BYTES {
                self.flush_batch(project, slot, &filter);
            } else if first {
                // The window starts with the batch's first message.
                let generation = b.generation;
                let me = self.clone();
                let (project, filter) = (project.to_owned(), filter.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(window).await;
                    let mut projects = me.inner.projects.lock().expect("engine lock");
                    if let Some(slot) = projects.get_mut(&project)
                        && slot
                            .batches
                            .get(&filter)
                            .is_some_and(|b| b.generation == generation)
                    {
                        me.flush_batch(&project, slot, &filter);
                    }
                });
            }
        }
    }

    /// Sends what gathered for `filter` as one trigger (or parks it like any other).
    fn flush_batch(&self, project: &str, slot: &mut Slot, filter: &str) {
        let Some(b) = slot.batches.get_mut(filter) else {
            return;
        };
        b.generation += 1;
        b.bytes = 0;
        let messages = std::mem::take(&mut b.messages);
        if messages.is_empty() {
            return;
        }
        slot.batches_sent += 1;
        slot.batched_messages += messages.len() as u64;
        metrics::histogram!("floor_engine_batch_size", "project" => project.to_owned())
            .record(messages.len() as f64);
        let p = Pending {
            trigger: Trigger::MqttBatch {
                filter: filter.to_owned(),
                messages,
            },
            tick: None,
            job: None,
            attempts: 0,
        };
        self.offer(project, slot, p);
    }

    /// A device event from the realtime hub (`online`, `offline`, …).
    pub(crate) fn on_device(&self, project: &str, event: &str, json: String) {
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        let wanted = slot.specs.iter().any(
            |s| matches!(s, Spec::Device(evs) if evs.is_empty() || evs.iter().any(|e| e == event)),
        );
        if wanted {
            let p = Pending {
                trigger: Trigger::Device {
                    event: event.to_owned(),
                    json,
                },
                tick: None,
                job: None,
                attempts: 0,
            };
            self.offer(project, slot, p);
        }
    }

    /// One of the project's events (what its webhooks get).
    pub(crate) fn on_event(&self, project: &str, kind: &str, json: String) {
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        let wanted = slot
            .specs
            .iter()
            .any(|s| matches!(s, Spec::Event(ps) if floor::link::event_matches(ps, kind)));
        if wanted {
            let p = Pending {
                trigger: Trigger::Event {
                    kind: kind.to_owned(),
                    json,
                },
                tick: None,
                job: None,
                attempts: 0,
            };
            self.offer(project, slot, p);
        }
    }

    /// Sends `p` to the live backend, or keeps it until there's room or a live one. A job that
    /// can't go now comes back, for the caller to hand back to its queue; its turn under a
    /// slowed team's limit was waited for before ([`Self::job_turn`]).
    fn offer(&self, project: &str, slot: &mut Slot, p: Pending) -> Option<Pending> {
        // A Free team at its cap of function calls: nothing runs until the month starts over.
        if meter::stopped(project, meter::FUNCTION_CALLS) {
            if p.job.is_some() {
                return Some(p);
            }
            if let Some(name) = &p.tick
                && let Some(t) = slot.ticks.get_mut(name)
            {
                t.busy = false;
            }
            count(project, kind(&p.trigger), "refused");
            return None;
        }
        // Ticks don't keep an idle backend up; everything else does, and wakes it.
        if p.tick.is_none() {
            self.note_activity(project);
        }
        let queued = p.tick.is_none() && p.job.is_none();
        let p = if queued && !slot.parked.is_empty() {
            // Others are waiting already: it goes behind them, so they stay in order.
            p
        } else if self.has_room(slot)
            && (p.job.is_some() || meter::admit(project, meter::FUNCTION_CALLS))
        {
            self.send(project, slot, p)?
        } else {
            p
        };
        if p.job.is_some() {
            return Some(p);
        }
        if let Some(name) = &p.tick {
            // A tick that can't go now is skipped, not queued.
            if let Some(t) = slot.ticks.get_mut(name) {
                t.busy = false;
            }
            slot.skipped_ticks += 1;
            return None;
        }
        if slot.parked.len() >= self.inner.config.max_parked {
            slot.parked.pop_front();
            slot.dropped += 1;
            count(project, "any", "dropped");
        }
        slot.parked.push_back(p);
        self.pump(project, slot);
        None
    }

    /// Tells floord's deploys that `project`'s backend has something to do, and starts it when
    /// it was stopped for being idle.
    fn note_activity(&self, project: &str) {
        if let Some(hook) = self.inner.activity.read().expect("activity lock").clone()
            && let Some(waking) = hook(project)
        {
            tokio::spawn(waking);
        }
    }

    /// Whether the live backend can take one more trigger now.
    fn has_room(&self, slot: &Slot) -> bool {
        slot.live
            .and_then(|id| slot.conns.get(&id))
            .is_some_and(|c| {
                c.inflight.len() < self.inner.config.max_inflight
                    && !c.tx.is_closed()
                    && c.tx.capacity() > 0
            })
    }

    /// Hands `p` to the live backend; it comes back when that didn't work.
    fn send(&self, project: &str, slot: &mut Slot, p: Pending) -> Option<Pending> {
        let Some(conn) = slot.live.and_then(|id| slot.conns.get_mut(&id)) else {
            return Some(p);
        };
        let id = self.inner.next_trigger.fetch_add(1, Ordering::Relaxed);
        if conn
            .tx
            .try_send(ToBackend::Trigger {
                id,
                trigger: p.trigger.clone(),
            })
            .is_err()
        {
            return Some(p);
        }
        conn.delivered += 1;
        count(
            project,
            kind(&p.trigger),
            if p.attempts > 0 {
                "redelivered"
            } else {
                "delivered"
            },
        );
        conn.inflight.insert(id, p);
        conn.sent.insert(id, Instant::now());
        None
    }

    /// Moves waiting triggers to the live backend while it has room. A slowed team's go one at
    /// a time from [`Self::run_waiting`] instead, so its jobs and ticks get their share.
    fn pump(&self, project: &str, slot: &mut Slot) {
        if !meter::slowed(project) {
            self.send_waiting(project, slot, usize::MAX);
        }
    }

    /// Sends up to `most` waiting triggers, oldest first.
    fn send_waiting(&self, project: &str, slot: &mut Slot, most: usize) {
        let stopped = meter::stopped(project, meter::FUNCTION_CALLS);
        let mut sent = 0;
        while sent < most && self.has_room(slot) {
            let Some(p) = slot.parked.pop_front() else {
                break;
            };
            if stopped {
                count(project, kind(&p.trigger), "refused");
                continue;
            }
            if !meter::admit(project, meter::FUNCTION_CALLS) {
                slot.parked.push_front(p);
                break;
            }
            if let Some(p) = self.send(project, slot, p) {
                slot.parked.push_front(p);
                break;
            }
            sent += 1;
        }
        if sent > 0 {
            self.note_activity(project);
        }
    }

    /// Every [`WAITING_CHECK`]: what's parked for a slowed team goes at its pace, and what
    /// waited while a team was slowed or stopped goes once it isn't.
    fn run_waiting(&self) {
        let mut projects = self.inner.projects.lock().expect("engine lock");
        for (project, slot) in projects.iter_mut() {
            if !slot.parked.is_empty() {
                let most = if meter::slowed(project) {
                    1
                } else {
                    usize::MAX
                };
                self.send_waiting(project, slot, most);
            }
        }
    }

    /// A backend said hello and was welcomed. Returns its connection id.
    pub(crate) fn connect(
        &self,
        who: &Who,
        name: String,
        pid: u32,
        specs: Vec<Spec>,
        tx: mpsc::Sender<ToBackend>,
        close: Arc<tokio::sync::Notify>,
    ) -> u64 {
        let id = self.inner.next_conn.fetch_add(1, Ordering::Relaxed);
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let slot = projects.entry(who.project.clone()).or_default();
        slot.conns.insert(
            id,
            Conn {
                tx,
                close,
                name,
                pid,
                deployment: who.deployment.clone(),
                specs,
                ready: false,
                draining: false,
                connected_at: OffsetDateTime::now_utc(),
                inflight: HashMap::new(),
                sent: HashMap::new(),
                delivered: 0,
                acked: 0,
                failed: 0,
            },
        );
        metrics::gauge!("floor_engine_backends").increment(1.0);
        id
    }

    /// The backend is ready: it becomes the live one, the one before it drains.
    pub(crate) fn ready(&self, project: &str, conn: u64) {
        let (start_devices, start_events, new_queues) = {
            let mut projects = self.inner.projects.lock().expect("engine lock");
            let Some(slot) = projects.get_mut(project) else {
                return;
            };
            let Some(c) = slot.conns.get_mut(&conn) else {
                return;
            };
            c.ready = true;
            let specs = c.specs.clone();
            if let Some(old) = slot.live.filter(|old| *old != conn)
                && let Some(o) = slot.conns.get_mut(&old)
            {
                o.draining = true;
                let _ = o.tx.try_send(ToBackend::Drain);
            }
            slot.live = Some(conn);
            // Ticks: keep the timing of ones that carry on, start new ones a period from now.
            let now = Instant::now();
            let mut ticks = HashMap::new();
            for s in &specs {
                if let Spec::Every { name, every } = s {
                    let t = slot
                        .ticks
                        .remove(name)
                        .map(|t| Tick { every: *every, ..t })
                        .unwrap_or(Tick {
                            due: now + *every,
                            every: *every,
                            busy: false,
                        });
                    ticks.insert(name.clone(), t);
                }
            }
            slot.ticks = ticks;
            let wants_devices = specs.iter().any(|s| matches!(s, Spec::Device(_)));
            let wants_events = specs.iter().any(|s| matches!(s, Spec::Event(_)));
            let mut new_queues = Vec::new();
            for s in &specs {
                if let Spec::Job { queue, .. } = s
                    && slot.job_loops.insert(queue.clone())
                {
                    new_queues.push(queue.clone());
                }
            }
            // The live version's schedules and channels become the project's.
            self.sync_declared(project);
            slot.specs = specs;
            self.pump(project, slot);
            let start = wants_devices && !slot.devices_listening;
            if start {
                slot.devices_listening = true;
            }
            let start_events = wants_events && !slot.events_listening;
            if start_events {
                slot.events_listening = true;
            }
            (start, start_events, new_queues)
        };
        for queue in new_queues {
            tokio::spawn(self.clone().job_loop(project.to_owned(), queue));
        }
        if start_devices && let Some(mut rx) = self.inner.services.device_events(project) {
            let me = self.clone();
            let project = project.to_owned();
            tokio::spawn(async move {
                while let Some((event, json)) = rx.recv().await {
                    me.on_device(&project, &event, json);
                }
            });
        }
        if start_events && let Some(mut rx) = self.inner.services.project_events(project) {
            let me = self.clone();
            let project = project.to_owned();
            tokio::spawn(async move {
                while let Some(e) = rx.recv().await {
                    me.on_event(&project, &e.kind, e.json);
                }
            });
        }
    }

    /// Makes the project's schedules and channels what its live backend and functions declare:
    /// new ones added, changed ones updated, ones they dropped removed.
    pub(crate) fn sync_declared(&self, project: &str) {
        let (me, project) = (self.clone(), project.to_owned());
        tokio::spawn(async move {
            let _one = me.inner.syncing.lock().await;
            let (mut crons, mut channels) = me.inner.functions.declared(&project);
            if let Some(slot) = me.inner.projects.lock().expect("engine lock").get(&project) {
                for s in &slot.specs {
                    match s {
                        Spec::Cron(c) if crons.iter().all(|o| o.name != c.name) => {
                            crons.push(c.clone());
                        }
                        Spec::Channel(c) if channels.iter().all(|o| o.name != c.name) => {
                            channels.push(c.clone());
                        }
                        _ => {}
                    }
                }
            }
            let services = &me.inner.services;
            if let Err(e) = services.sync_cron(&project, &crons).await {
                tracing::warn!(%project, error = %e, "keeping the backend's cron entries failed");
            }
            if let Err(e) = services.sync_channels(&project, &channels).await {
                tracing::warn!(%project, error = %e, "keeping the backend's realtime channels failed");
            }
        });
    }

    pub(crate) fn ack(&self, project: &str, conn: u64, id: u64, error: Option<String>) {
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        let Some(c) = slot.conns.get_mut(&conn) else {
            return;
        };
        let Some(p) = c.inflight.remove(&id) else {
            return;
        };
        // Wall time: from the trigger going out to its ack, at least 1 ms a call (not billed).
        if let Some(at) = c.sent.remove(&id) {
            let ms = at.elapsed().as_millis().clamp(1, i64::MAX as u128) as i64;
            meter::add(project, meter::FUNCTION_WALL_MS, ms);
        }
        match &error {
            None => {
                c.acked += 1;
                count(project, kind(&p.trigger), "ok");
            }
            Some(e) => {
                c.failed += 1;
                count(project, kind(&p.trigger), "error");
                tracing::warn!(project, backend = %c.name, trigger = kind(&p.trigger), error = %e, "a backend's handler failed");
            }
        }
        if let Some(name) = &p.tick
            && let Some(t) = slot.ticks.get_mut(name)
        {
            t.busy = false;
        }
        if let Some(job) = p.job {
            self.finish_job(project, job, error);
        }
        self.pump(project, slot);
    }

    /// Completes a job, or fails it so its queue retries it.
    fn finish_job(&self, project: &str, job: JobRef, error: Option<String>) {
        let services = self.inner.services.clone();
        let project = project.to_owned();
        tokio::spawn(async move { services.finish_job(&project, job, error).await });
    }

    /// Hands a job that never reached a backend back to its queue, its attempt unused.
    fn release_job(&self, project: &str, job: JobRef) {
        let services = self.inner.services.clone();
        let project = project.to_owned();
        tokio::spawn(async move {
            let why = "no backend could take it".to_owned();
            services.release_job(&project, job, RELEASED_FOR, why).await
        });
    }

    /// Waits until one more function call may run for `project`: at once, unless its team is
    /// slowed. `false` when its calls are stopped.
    async fn job_turn(&self, project: &str) -> bool {
        loop {
            if meter::stopped(project, meter::FUNCTION_CALLS) {
                return false;
            }
            if meter::admit(project, meter::FUNCTION_CALLS) {
                return true;
            }
            tokio::time::sleep(WAITING_CHECK).await;
        }
    }

    /// Claims the project's jobs on `queue` while its live backend wants them and has room.
    async fn job_loop(self, project: String, queue: String) {
        loop {
            // Nothing is claimed that can't run: a claim uses up one of the job's attempts.
            if meter::stopped(&project, meter::FUNCTION_CALLS) {
                tokio::time::sleep(STOPPED_CHECK).await;
                continue;
            }
            let free = {
                let projects = self.inner.projects.lock().expect("engine lock");
                let Some(slot) = projects.get(&project) else {
                    return;
                };
                let want = slot.specs.iter().find_map(|s| match s {
                    Spec::Job {
                        queue: q,
                        concurrency,
                    } if *q == queue => Some(*concurrency),
                    _ => None,
                });
                match (want, slot.live.and_then(|id| slot.conns.get(&id))) {
                    (Some(n), Some(c)) => {
                        let busy = c
                            .inflight
                            .values()
                            .filter(|p| p.job.as_ref().is_some_and(|j| j.queue == queue))
                            .count();
                        n.saturating_sub(busy).min(c.tx.capacity()).min(100)
                    }
                    _ => 0,
                }
            };
            // A slowed team's jobs go one at a time, each after its turn.
            let free = if meter::slowed(&project) {
                free.min(1)
            } else {
                free
            };
            if free == 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
            let claimed = match self
                .inner
                .services
                .claim_jobs(&project, &queue, free as u32)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(project, queue, error = %e, "claiming jobs for a backend failed");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };
            for j in claimed {
                if !self.job_turn(&project).await {
                    self.release_job(&project, j.job);
                    continue;
                }
                let p = Pending {
                    trigger: Trigger::Job {
                        id: j.job.id.to_string(),
                        queue: queue.clone(),
                        json: j.json,
                        attempt: j.attempt,
                    },
                    tick: None,
                    job: Some(j.job),
                    attempts: 0,
                };
                let back = {
                    let mut projects = self.inner.projects.lock().expect("engine lock");
                    match projects.get_mut(&project) {
                        Some(slot) => self.offer(&project, slot, p),
                        None => Some(p),
                    }
                };
                if let Some(p) = back
                    && let Some(job) = p.job
                {
                    self.release_job(&project, job);
                }
            }
        }
    }

    /// The backend's link closed: what it had in flight goes to the next one.
    pub(crate) fn disconnect(&self, project: &str, conn: u64) {
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        let Some(c) = slot.conns.remove(&conn) else {
            return;
        };
        metrics::gauge!("floor_engine_backends").decrement(1.0);
        let mut unacked: Vec<(u64, Pending)> = c.inflight.into_iter().collect();
        unacked.sort_by_key(|(id, _)| *id);
        for (_, mut p) in unacked.into_iter().rev() {
            if let Some(job) = p.job.take() {
                self.finish_job(project, job, Some("the backend went away".into()));
                continue;
            }
            if let Some(name) = &p.tick {
                if let Some(t) = slot.ticks.get_mut(name) {
                    t.busy = false;
                }
                continue;
            }
            p.attempts += 1;
            slot.redelivered += 1;
            slot.parked.push_front(p);
        }
        while slot.parked.len() > self.inner.config.max_parked {
            slot.parked.pop_front();
            slot.dropped += 1;
            count(project, "any", "dropped");
        }
        if slot.live == Some(conn) {
            slot.live = None;
            if !c.draining {
                tracing::warn!(project, backend = %c.name, "the live backend went away; its triggers wait for the next");
            }
        }
        self.pump(project, slot);
    }

    /// A deleted project: ends its backends' links (they're refused when they come back) and
    /// lets go of what waits for them.
    pub fn forget_project(&self, project: &str) {
        self.inner.functions.end_devs(project);
        let mut projects = self.inner.projects.lock().expect("engine lock");
        // The slot itself stays: tasks that listen for this project go by it, and would be
        // started a second time if its team used the name again.
        let Some(slot) = projects.get_mut(project) else {
            return;
        };
        slot.specs.clear();
        slot.parked.clear();
        slot.ticks.clear();
        slot.batches.clear();
        slot.live = None;
        for c in slot.conns.values_mut() {
            c.inflight.clear();
            c.close.notify_one();
        }
    }

    fn run_ticks(&self) {
        let now = Instant::now();
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let names: Vec<String> = projects.keys().cloned().collect();
        for project in names {
            let Some(slot) = projects.get_mut(&project) else {
                continue;
            };
            if slot.live.is_none() {
                continue;
            }
            let mut due = Vec::new();
            for (name, t) in slot.ticks.iter_mut() {
                if now >= t.due {
                    // Missed periods are skipped, not caught up.
                    while t.due <= now {
                        t.due += t.every;
                    }
                    if t.busy {
                        due.push((name.clone(), false));
                    } else {
                        t.busy = true;
                        due.push((name.clone(), true));
                    }
                }
            }
            for (name, send) in due {
                if send {
                    let p = Pending {
                        trigger: Trigger::Tick { name: name.clone() },
                        tick: Some(name),
                        job: None,
                        attempts: 0,
                    };
                    self.offer(&project, slot, p);
                } else {
                    slot.skipped_ticks += 1;
                }
            }
        }
    }

    /// What's connected for `project`, for the console and the CLI.
    pub fn status(&self, project: &str) -> ProjectBackends {
        let functions = self.inner.functions.status(project);
        let projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get(project) else {
            return ProjectBackends {
                project: project.to_owned(),
                max_waiting: self.inner.config.max_parked,
                functions,
                ..Default::default()
            };
        };
        let mut backends: Vec<BackendStatus> = slot
            .conns
            .iter()
            .map(|(id, c)| BackendStatus {
                connection: *id,
                name: c.name.clone(),
                pid: c.pid,
                deployment: c.deployment.clone(),
                state: if slot.live == Some(*id) {
                    "live"
                } else if c.draining {
                    "draining"
                } else if c.ready {
                    "ready"
                } else {
                    "starting"
                },
                connected_at: c.connected_at,
                in_flight: c.inflight.len(),
                delivered: c.delivered,
                acked: c.acked,
                failed: c.failed,
                triggers: c.specs.iter().map(spec_text).collect(),
            })
            .collect();
        backends.sort_by_key(|b| b.connection);
        ProjectBackends {
            project: project.to_owned(),
            backends,
            waiting: slot.parked.len(),
            redelivered: slot.redelivered,
            dropped: slot.dropped,
            skipped_ticks: slot.skipped_ticks,
            batches_sent: slot.batches_sent,
            batched_messages: slot.batched_messages,
            gathering: slot.batches.values().map(|b| b.messages.len()).sum(),
            max_waiting: self.inner.config.max_parked,
            functions,
        }
    }
}

fn kind(t: &Trigger) -> &'static str {
    match t {
        Trigger::Mqtt { .. } => "mqtt",
        Trigger::Device { .. } => "device",
        Trigger::Tick { .. } => "tick",
        Trigger::Job { .. } => "job",
        Trigger::Event { .. } => "event",
        Trigger::MqttBatch { .. } => "mqtt_batch",
    }
}

fn count(project: &str, kind: &'static str, outcome: &'static str) {
    // A trigger the backend ran, whatever came of it, is a function call the project pays for.
    if outcome == "ok" || outcome == "error" {
        meter::add(project, meter::FUNCTION_CALLS, 1);
    }
    metrics::counter!("floor_engine_triggers_total", "project" => project.to_owned(), "kind" => kind, "outcome" => outcome)
        .increment(1);
}

fn spec_text(s: &Spec) -> String {
    match s {
        Spec::Mqtt(f) => format!("mqtt {f}"),
        Spec::Device(e) if e.is_empty() => "device events".into(),
        Spec::Device(e) => format!("device {}", e.join(", ")),
        Spec::Event(e) if e.is_empty() => "events".into(),
        Spec::Event(e) => format!("events {}", e.join(", ")),
        Spec::Every { name, every } => format!("every {} ms: {name}", every.as_millis()),
        Spec::Job { queue, concurrency } => format!("jobs on {queue}, {concurrency} at a time"),
        Spec::Cron(c) => format!(
            "cron {}: {} ({})",
            c.name,
            c.schedule,
            c.timezone.as_deref().unwrap_or("the project's time zone")
        ),
        Spec::Channel(c) => format!("channel app:{}", c.name),
        Spec::MqttBatch {
            filter,
            max,
            window,
        } => format!(
            "mqtt {filter}, batches of {max} or {} ms",
            window.as_millis()
        ),
    }
}

/// Checks a hello's specs and makes MQTT filters absolute in `project`'s prefix.
pub(crate) fn check_specs(project: &str, specs: Vec<TriggerSpec>) -> Result<Vec<Spec>, String> {
    if specs.len() > 64 {
        return Err("at most 64 triggers".into());
    }
    let mut out = Vec::with_capacity(specs.len());
    let mut cron_jobs = Vec::new();
    for s in specs {
        out.push(match s {
            TriggerSpec::Mqtt { filter } => {
                let filter = filter
                    .strip_prefix(&format!("{project}/"))
                    .unwrap_or(&filter)
                    .to_owned();
                if filter.is_empty() || filter.starts_with('/') || filter.starts_with('$') {
                    return Err(format!("{filter:?} isn't a filter inside the project"));
                }
                let abs = format!("{project}/{filter}");
                if !floor_mqtt::topic::valid_filter(&abs) {
                    return Err(format!("{filter:?} isn't an MQTT filter"));
                }
                Spec::Mqtt(abs)
            }
            TriggerSpec::Device { events } => {
                for e in &events {
                    if !["online", "offline", "health", "config", "command"].contains(&e.as_str()) {
                        return Err(format!("{e:?} isn't a device event"));
                    }
                }
                Spec::Device(events)
            }
            TriggerSpec::Event { patterns } => {
                if patterns.len() > 50 {
                    return Err("at most 50 event types in one trigger".into());
                }
                if let Some(bad) = patterns
                    .iter()
                    .find(|p| !floor::link::valid_event_pattern(p))
                {
                    return Err(format!(
                        "{bad:?} isn't an event type like message.status, a prefix like message.*, or *"
                    ));
                }
                Spec::Event(patterns)
            }
            TriggerSpec::Every { name, millis } => {
                if name.is_empty() || name.len() > 100 {
                    return Err("a tick needs a name of 1-100 characters".into());
                }
                let every = Duration::from_millis(millis);
                if every < MIN_TICK {
                    return Err(format!(
                        "tick {name:?}: every {millis} ms is under {} ms",
                        MIN_TICK.as_millis()
                    ));
                }
                Spec::Every { name, every }
            }
            TriggerSpec::Job { queue, concurrency } => {
                floor_jobs::queues::check_name("queue", &queue).map_err(|e| e.to_string())?;
                if !(1..=64).contains(&concurrency) {
                    return Err(format!("jobs on {queue:?}: concurrency must be 1-64"));
                }
                Spec::Job {
                    queue,
                    concurrency: usize::from(concurrency),
                }
            }
            TriggerSpec::Cron {
                name,
                schedule,
                timezone,
            } => {
                let spec = CronSpec {
                    name,
                    schedule,
                    timezone,
                };
                floor_jobs::queues::check_name("cron entry", &spec.entry())
                    .map_err(|e| format!("cron {:?}: {e}", spec.name))?;
                let queue = floor::link::cron_queue(&spec.name);
                floor_jobs::queues::check_name("queue", &queue).map_err(|e| e.to_string())?;
                floor_jobs::cron::parse(&spec.schedule)
                    .map_err(|e| format!("cron {:?}: {e}", spec.name))?;
                cron_jobs.push(Spec::Job {
                    queue,
                    concurrency: 1,
                });
                Spec::Cron(spec)
            }
            TriggerSpec::Channel {
                name,
                roles,
                permission,
                org,
            } => {
                let ok = (1..=64).contains(&name.len())
                    && name.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
                    });
                if !ok {
                    return Err(format!("channel {name:?}: names are 1-64 of a-z, 0-9, . _ -"));
                }
                if roles.len() > 50 || roles.iter().any(|r| r.is_empty() || r.len() > 100) {
                    return Err(format!("channel {name:?}: at most 50 roles of 1-100 characters"));
                }
                if permission.as_ref().is_some_and(|p| p.len() > 200) {
                    return Err(format!("channel {name:?}: the permission is too long"));
                }
                Spec::Channel(ChannelSpec {
                    name,
                    roles,
                    permission,
                    org,
                })
            }
            TriggerSpec::MqttBatch {
                filter,
                max,
                window_ms,
            } => {
                let filter = filter
                    .strip_prefix(&format!("{project}/"))
                    .unwrap_or(&filter)
                    .to_owned();
                if filter.is_empty() || filter.starts_with('/') || filter.starts_with('$') {
                    return Err(format!("{filter:?} isn't a filter inside the project"));
                }
                let abs = format!("{project}/{filter}");
                if !floor_mqtt::topic::valid_filter(&abs) {
                    return Err(format!("{filter:?} isn't an MQTT filter"));
                }
                let max = max as usize;
                if !(1..=MAX_BATCH).contains(&max) {
                    return Err(format!("mqtt {filter:?}: batches are 1-{MAX_BATCH} messages"));
                }
                let window = Duration::from_millis(window_ms);
                if !(MIN_BATCH_WINDOW..=MAX_BATCH_WINDOW).contains(&window) {
                    return Err(format!("mqtt {filter:?}: a batch window is 10 ms to 60 s"));
                }
                Spec::MqttBatch {
                    filter: abs,
                    max,
                    window,
                }
            }
        });
    }
    out.extend(cron_jobs);
    if out.len() > 64 {
        return Err("at most 64 triggers".into());
    }
    Ok(out)
}

#[derive(Debug, Default, Serialize)]
pub struct ProjectBackends {
    pub project: String,
    pub backends: Vec<BackendStatus>,
    /// Triggers waiting for a live backend.
    pub waiting: usize,
    pub redelivered: u64,
    /// Triggers dropped because too many were waiting (the oldest go first).
    pub dropped: u64,
    pub skipped_ticks: u64,
    /// MQTT batches sent to batched handlers, and the messages in them.
    pub batches_sent: u64,
    pub batched_messages: u64,
    /// Messages gathering into batches not sent yet.
    pub gathering: usize,
    /// How many may wait before the oldest are dropped.
    pub max_waiting: usize,
    /// The project's functions, when it has any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub functions: Option<functions::FunctionsStatus>,
}

#[derive(Debug, Serialize)]
pub struct BackendStatus {
    pub connection: u64,
    pub name: String,
    pub pid: u32,
    pub deployment: Option<String>,
    /// `starting`, `ready`, `live` or `draining`.
    pub state: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    pub connected_at: OffsetDateTime,
    pub in_flight: usize,
    pub delivered: u64,
    pub acked: u64,
    pub failed: u64,
    pub triggers: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_stay_inside_the_project() {
        let s = check_specs(
            "sac",
            vec![TriggerSpec::Mqtt {
                filter: "+/events".into(),
            }],
        )
        .unwrap();
        assert_eq!(s, vec![Spec::Mqtt("sac/+/events".into())]);
        // A filter that already names the project isn't doubled.
        let s = check_specs(
            "sac",
            vec![TriggerSpec::Mqtt {
                filter: "sac/#".into(),
            }],
        )
        .unwrap();
        assert_eq!(s, vec![Spec::Mqtt("sac/#".into())]);
        // `#` alone is the whole project, never the whole broker.
        let s = check_specs("sac", vec![TriggerSpec::Mqtt { filter: "#".into() }]).unwrap();
        assert_eq!(s, vec![Spec::Mqtt("sac/#".into())]);
        for bad in ["", "/x", "$SYS/#", "a/#/b"] {
            assert!(
                check_specs("sac", vec![TriggerSpec::Mqtt { filter: bad.into() }]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn ticks_and_device_events_are_checked() {
        assert!(
            check_specs(
                "sac",
                vec![TriggerSpec::Every {
                    name: "t".into(),
                    millis: 50
                }]
            )
            .is_err()
        );
        assert!(
            check_specs(
                "sac",
                vec![TriggerSpec::Every {
                    name: "t".into(),
                    millis: 100
                }]
            )
            .is_ok()
        );
        assert!(
            check_specs(
                "sac",
                vec![TriggerSpec::Device {
                    events: vec!["exploded".into()]
                }]
            )
            .is_err()
        );
        assert!(check_specs("sac", vec![TriggerSpec::Device { events: vec![] }]).is_ok());
    }
}
