//! Floor engine: runs product backends serverless-style (docs/engine.md, docs/framework-plan.md).
//!
//! A backend is a native process, deployed as an app (`floor-app@` on a Floor server). It
//! connects to the engine over the Floor link ([`floor_link`]) with a token naming its project,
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

mod conn;
pub mod http;
pub mod services;
mod token;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor_core::SecretBox;
use floor_link::{ToBackend, Trigger, TriggerSpec};
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use uuid::Uuid;

pub use conn::{handle, serve};
pub use services::{FloorServices, Services};

/// Triggers a backend may have in flight before more wait.
const DEFAULT_MAX_INFLIGHT: usize = 256;
/// Triggers kept per project while no version is live; the oldest go first.
const DEFAULT_MAX_PARKED: usize = 10_000;
/// The shortest tick.
pub const MIN_TICK: Duration = Duration::from_millis(100);
/// How often ticks are checked.
const TICK_CHECK: Duration = Duration::from_millis(20);

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Where backends connect: `unix:/run/floor/link.sock`, or `127.0.0.1:7811` on a laptop.
    pub listen: String,
    pub max_inflight: usize,
    pub max_parked: usize,
}

impl EngineConfig {
    pub fn new(listen: impl Into<String>) -> Self {
        Self {
            listen: listen.into(),
            max_inflight: DEFAULT_MAX_INFLIGHT,
            max_parked: DEFAULT_MAX_PARKED,
        }
    }
}

/// A connected backend's identity, from its token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub project: String,
    pub project_id: Uuid,
    pub deployment: Option<String>,
}

/// A backend's trigger spec, checked and made absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spec {
    Mqtt(String),
    Device(Vec<String>),
    Every { name: String, every: Duration },
}

#[derive(Debug, Clone)]
struct Pending {
    trigger: Trigger,
    /// A tick's name: ticks are never queued or sent twice.
    tick: Option<String>,
    attempts: u32,
}

struct Conn {
    tx: mpsc::Sender<ToBackend>,
    name: String,
    pid: u32,
    deployment: Option<String>,
    specs: Vec<Spec>,
    ready: bool,
    draining: bool,
    connected_at: OffsetDateTime,
    inflight: HashMap<u64, Pending>,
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
    redelivered: u64,
    dropped: u64,
    skipped_ticks: u64,
}

struct Inner {
    db: PgPool,
    secrets: SecretBox,
    services: Arc<dyn Services>,
    config: EngineConfig,
    projects: Mutex<HashMap<String, Slot>>,
    next_conn: AtomicU64,
    next_trigger: AtomicU64,
}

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
        let me = Self {
            inner: Arc::new(Inner {
                db,
                secrets,
                services,
                config,
                projects: Mutex::default(),
                next_conn: AtomicU64::new(1),
                next_trigger: AtomicU64::new(1),
            }),
        };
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
        me
    }

    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    pub(crate) fn db(&self) -> &PgPool {
        &self.inner.db
    }

    pub(crate) fn services(&self) -> &Arc<dyn Services> {
        &self.inner.services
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

    /// An MQTT message: to the project's live backend if one of its filters matches.
    pub fn on_mqtt(&self, topic: &str, payload: &[u8], retain: bool) {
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
                attempts: 0,
            };
            self.offer(project, slot, p);
        }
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
                attempts: 0,
            };
            self.offer(project, slot, p);
        }
    }

    /// Sends `p` to the live backend, or keeps it until there's room or a live one.
    fn offer(&self, project: &str, slot: &mut Slot, p: Pending) {
        let max = self.inner.config.max_inflight;
        if let Some(conn) = slot.live.and_then(|id| slot.conns.get_mut(&id))
            && conn.inflight.len() < max
        {
            let id = self.inner.next_trigger.fetch_add(1, Ordering::Relaxed);
            if conn
                .tx
                .try_send(ToBackend::Trigger {
                    id,
                    trigger: p.trigger.clone(),
                })
                .is_ok()
            {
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
                return;
            }
        }
        if let Some(name) = &p.tick {
            // A tick that can't go now is skipped, not queued.
            if let Some(t) = slot.ticks.get_mut(name) {
                t.busy = false;
            }
            slot.skipped_ticks += 1;
            return;
        }
        if slot.parked.len() >= self.inner.config.max_parked {
            slot.parked.pop_front();
            slot.dropped += 1;
            count(project, "any", "dropped");
        }
        slot.parked.push_back(p);
    }

    /// Moves waiting triggers to the live backend while it has room.
    fn pump(&self, project: &str, slot: &mut Slot) {
        let max = self.inner.config.max_inflight;
        // At most one pass over what's waiting: a trigger that can't go goes back to the end.
        for _ in 0..slot.parked.len() {
            let Some(conn) = slot.live.and_then(|id| slot.conns.get(&id)) else {
                break;
            };
            if conn.inflight.len() >= max || conn.tx.is_closed() || conn.tx.capacity() == 0 {
                break;
            }
            let Some(p) = slot.parked.pop_front() else {
                break;
            };
            self.offer(project, slot, p);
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
    ) -> u64 {
        let id = self.inner.next_conn.fetch_add(1, Ordering::Relaxed);
        let mut projects = self.inner.projects.lock().expect("engine lock");
        let slot = projects.entry(who.project.clone()).or_default();
        slot.conns.insert(
            id,
            Conn {
                tx,
                name,
                pid,
                deployment: who.deployment.clone(),
                specs,
                ready: false,
                draining: false,
                connected_at: OffsetDateTime::now_utc(),
                inflight: HashMap::new(),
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
        let start_devices = {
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
            slot.specs = specs;
            self.pump(project, slot);
            let start = wants_devices && !slot.devices_listening;
            if start {
                slot.devices_listening = true;
            }
            start
        };
        if start_devices && let Some(mut rx) = self.inner.services.device_events(project) {
            let me = self.clone();
            let project = project.to_owned();
            tokio::spawn(async move {
                while let Some((event, json)) = rx.recv().await {
                    me.on_device(&project, &event, json);
                }
            });
        }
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
        self.pump(project, slot);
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
        }
        if slot.live == Some(conn) {
            slot.live = None;
            if !c.draining {
                tracing::warn!(project, backend = %c.name, "the live backend went away; its triggers wait for the next");
            }
        }
        self.pump(project, slot);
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
        let projects = self.inner.projects.lock().expect("engine lock");
        let Some(slot) = projects.get(project) else {
            return ProjectBackends {
                project: project.to_owned(),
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
        }
    }
}

fn kind(t: &Trigger) -> &'static str {
    match t {
        Trigger::Mqtt { .. } => "mqtt",
        Trigger::Device { .. } => "device",
        Trigger::Tick { .. } => "tick",
    }
}

fn count(project: &str, kind: &'static str, outcome: &'static str) {
    metrics::counter!("floor_engine_triggers_total", "project" => project.to_owned(), "kind" => kind, "outcome" => outcome)
        .increment(1);
}

fn spec_text(s: &Spec) -> String {
    match s {
        Spec::Mqtt(f) => format!("mqtt {f}"),
        Spec::Device(e) if e.is_empty() => "device events".into(),
        Spec::Device(e) => format!("device {}", e.join(", ")),
        Spec::Every { name, every } => format!("every {} ms: {name}", every.as_millis()),
    }
}

/// Checks a hello's specs and makes MQTT filters absolute in `project`'s prefix.
pub(crate) fn check_specs(project: &str, specs: Vec<TriggerSpec>) -> Result<Vec<Spec>, String> {
    if specs.len() > 64 {
        return Err("at most 64 triggers".into());
    }
    let mut out = Vec::with_capacity(specs.len());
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
        });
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
    pub dropped: u64,
    pub skipped_ticks: u64,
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
