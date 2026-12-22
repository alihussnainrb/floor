//! Runs projects' functions (docs/functions.md): an instance of a project's live version is
//! started when there's something for it to do, works on many events and requests at once, and is
//! stopped when it has had nothing to do for a while.
//!
//! - **An instance per version**, shared by everything that asks for it: many asking while it
//!   starts wait for the one start.
//! - **In use or idle.** Whoever got an instance holds it ([`Instance::hold`]); it's only stopped
//!   for being idle when nobody does. A replaced one finishes what it has first.
//! - **A budget of memory.** When it's used up, the instance that's been idle longest makes room
//!   for one that's asked for. When none is idle there's no room, and whoever asked waits.
//! - **What doesn't work is left alone for a while.** A version that doesn't start, or ends as
//!   soon as it has, is tried less and less often.
//!
//! How an instance's process runs is in [`runner`], what's in its sandbox in [`sandbox`], and its
//! life in [`instance`].
#![cfg(unix)]

mod instance;
mod logs;
mod outbound;
mod requests;
mod runner;
mod sandbox;
mod sockets;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor_engine::EngineState;
use floor_engine::functions::manifest::Runtime;
use floor_engine::functions::{Instance, Instances, Upstream, Version};
use floor_engine::services::BoxFut;
use futures_util::FutureExt as _;
use futures_util::future::Shared;
use time::OffsetDateTime;
use tokio::sync::{Notify, Semaphore};

use crate::instance::{Dir, Own, Running, Why};
use crate::logs::Log;
use crate::runner::{Child, Launch};

pub use crate::instance::InstanceStatus;
pub use crate::logs::Line;
pub use crate::requests::Requests;
pub use crate::runner::{Gvisor, Runner, Times};

/// An instance that ends this soon after it started didn't really start.
const SHORT_LIFE: Duration = Duration::from_secs(30);
/// Starts that may fail one right after the other, before the next ones wait.
const FREE_FAILURES: u32 = 2;
const MAX_WAIT: Duration = Duration::from_secs(30);
/// The most of an instance's last lines in the reason for a failed start.
const MAX_LAST_WORDS: usize = 2_000;

#[derive(Debug, Clone)]
pub struct Config {
    /// Where instances' folders and sockets are (`/run/floorfn`): a folder of the pool's own,
    /// in memory, that no one but floord can look into.
    pub run_dir: PathBuf,
    pub runner: Runner,
    /// The Bun that runs JavaScript entries.
    pub bun: PathBuf,
    /// The memory all instances may have together. What counts is what each may use at most;
    /// most use far less.
    pub memory_mb: u32,
    /// Instances starting at the same time; the rest wait their turn.
    pub starts: usize,
    pub times: Times,
}

impl Config {
    /// What every sandbox's root is: nearly nothing.
    pub(crate) fn root(&self) -> PathBuf {
        self.run_dir.join("root")
    }

    /// Where `runsc` keeps what it knows of its sandboxes, when floord runs it. One for all of
    /// them: as root it mounts something in it that stays.
    pub(crate) fn state(&self) -> PathBuf {
        self.run_dir.join("state")
    }
}

/// What an instance of a version is made of.
#[derive(Debug, Clone)]
pub struct Release {
    /// Its unpacked files, which nothing changes any more.
    pub dir: PathBuf,
    /// The project's variables and secrets, and what Floor adds to every environment. The names
    /// in docs/functions.md, "What an instance is told", win over the project's own.
    pub env: Vec<(String, String)>,
    /// The project's Postgres, as floord reaches it.
    pub database_url: Option<String>,
    /// Cores it may use.
    pub cpu: f64,
    /// The hosts it may reach; anything on the internet when it doesn't say.
    pub outbound: Option<Vec<String>>,
}

/// Who knows what versions are made of (floord's deploys; a stand-in in tests).
pub trait Releases: Send + Sync + 'static {
    /// Asked at each start, so an instance gets the variables as they are then.
    fn release<'a>(&'a self, version: &'a Version) -> BoxFut<'a, Result<Release, String>>;
}

type Key = (String, String);
type Started = Result<Arc<Running>, String>;
type Start = Shared<std::pin::Pin<Box<dyn Future<Output = Started> + Send>>>;

enum Slot {
    Starting(Start, OffsetDateTime, u32),
    Up(Arc<Running>),
}

/// A version that doesn't start.
struct Trouble {
    failures: u32,
    /// Not tried again before this.
    until: Instant,
    why: String,
}

#[derive(Default)]
struct State {
    /// The instance everything new gets, by project and deployment.
    slots: HashMap<Key, Slot>,
    /// Every instance that's up, also those that are stopping.
    up: HashMap<u32, Arc<Running>>,
    /// Numbers of the folders and units in use.
    places: BTreeSet<u32>,
    reserved_mb: u32,
    trouble: HashMap<Key, Trouble>,
    closed: bool,
}

struct Inner {
    config: Config,
    engine: EngineState,
    releases: Arc<dyn Releases>,
    state: Mutex<State>,
    /// An instance is gone, and its memory free.
    gone: Notify,
    starts: Semaphore,
    logs: Mutex<HashMap<String, Arc<Log>>>,
}

/// Every running function on this floord.
#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

/// A place among the instances, with its memory: given back when it's dropped.
struct Place {
    pool: Pool,
    number: u32,
    memory_mb: u32,
}

impl Drop for Place {
    fn drop(&mut self) {
        {
            let mut st = self.pool.state();
            st.places.remove(&self.number);
            st.up.remove(&self.number);
            st.reserved_mb = st.reserved_mb.saturating_sub(self.memory_mb);
            gauges(&st);
        }
        self.pool.inner.gone.notify_waiters();
    }
}

fn gauges(st: &State) {
    #[allow(clippy::cast_precision_loss)] // a handful of instances
    metrics::gauge!("floor_functions_instances").set(st.places.len() as f64);
    metrics::gauge!("floor_functions_memory_mb").set(f64::from(st.reserved_mb));
}

/// Why there's no instance.
enum Not {
    /// Others have the memory: nothing's wrong with this one.
    Room(String),
    Started(String),
}

impl From<String> for Not {
    fn from(why: String) -> Self {
        Not::Started(why)
    }
}

/// A started instance on its way to its supervisor.
struct Fresh {
    running: Arc<Running>,
    child: Child,
    own: Own,
    place: Place,
}

impl Pool {
    /// Gets the folder ready and cleans up what an earlier floord left. Give the pool to
    /// [`floor_engine::functions::Functions::set_instances`] after.
    pub async fn new(
        config: Config,
        engine: EngineState,
        releases: Arc<dyn Releases>,
    ) -> std::io::Result<Self> {
        if matches!(config.runner, Runner::Systemd) {
            runner::stop_left_units().await;
        }
        let c = config.clone();
        tokio::task::spawn_blocking(move || clean(&c))
            .await
            .map_err(std::io::Error::other)??;
        let starts = Semaphore::new(config.starts.max(1));
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                engine,
                releases,
                state: Mutex::default(),
                gone: Notify::new(),
                starts,
                logs: Mutex::default(),
            }),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().expect("pool lock")
    }

    fn log(&self, project: &str) -> Arc<Log> {
        let mut all = self.inner.logs.lock().expect("logs lock");
        if let Some(l) = all.get(project) {
            return l.clone();
        }
        let l = Arc::new(Log::new(project));
        all.insert(project.to_owned(), l.clone());
        l
    }

    /// The version's instance, started when there's none.
    pub async fn get(&self, v: &Arc<Version>) -> Result<Instance, String> {
        loop {
            let start = {
                let mut st = self.state();
                if st.closed {
                    return Err("Floor is restarting".into());
                }
                let key = (v.project.clone(), v.deployment.clone());
                let start = match st.slots.get(&key) {
                    Some(Slot::Up(r)) => match r.hold() {
                        Some(hold) => {
                            return Ok(Instance {
                                at: r.at.clone(),
                                hold: Box::new(hold),
                            });
                        }
                        // It's stopping: another takes its place.
                        None => None,
                    },
                    Some(Slot::Starting(s, ..)) => Some(s.clone()),
                    None => None,
                };
                match start {
                    Some(s) => s,
                    None => {
                        if let Some(t) = st.trouble.get(&key) {
                            let left = t.until.saturating_duration_since(Instant::now());
                            if !left.is_zero() {
                                return Err(t.why.clone());
                            }
                        }
                        // On a task of its own, so it goes on when whoever asked gives up. It
                        // can't finish before it's in its slot: that takes this lock.
                        let s = self.begin(v.clone());
                        let slot = Slot::Starting(
                            s.clone(),
                            OffsetDateTime::now_utc(),
                            v.manifest.limits.memory_mb,
                        );
                        st.slots.insert(key, slot);
                        s
                    }
                }
            };
            let r = start.await?;
            // Held before anyone else gets to stop it, or, very rarely, not: then again.
            if let Some(hold) = r.hold() {
                return Ok(Instance {
                    at: r.at.clone(),
                    hold: Box::new(hold),
                });
            }
        }
    }

    fn begin(&self, v: Arc<Version>) -> Start {
        let me = self.clone();
        let task = tokio::spawn(async move {
            let began = Instant::now();
            // A bug here must not leave the project without functions for good.
            let r = AssertUnwindSafe(me.start(&v))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| Err(Not::Started("Floor failed to start it".into())));
            me.started(&v, r, began.elapsed())
        });
        task.map(|r| r.unwrap_or_else(|_| Err("Floor is restarting".into())))
            .boxed()
            .shared()
    }

    async fn start(&self, v: &Arc<Version>) -> Result<Fresh, Not> {
        let config = &self.inner.config;
        let place = self.make_room(v.manifest.limits.memory_mb).await?;
        let _turn = self
            .inner
            .starts
            .acquire()
            .await
            .map_err(|e| e.to_string())?;
        let release = self
            .inner
            .releases
            .release(v)
            .await
            .map_err(|e| format!("its release: {e}"))?;

        let internal = |e: std::io::Error| format!("Floor couldn't set it up: {e}");
        let dir = Dir::make(config.run_dir.join(place.number.to_string())).map_err(internal)?;
        let sockets = dir.sockets();
        // The folder as the instance sees it.
        let seen = if config.runner.is_sandbox() {
            sandbox::SOCKETS.to_owned()
        } else {
            sockets.display().to_string()
        };
        let mut env: BTreeMap<String, String> = [
            ("HOME", "/tmp"),
            ("NODE_ENV", "production"),
            // It would only fill /tmp, which is the instance's memory.
            ("BUN_RUNTIME_TRANSPILER_CACHE_PATH", "0"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        env.extend(release.env);
        let database = match &release.database_url {
            Some(url) => {
                let (to, url) = sockets::through_socket(url, &seen)?;
                env.insert("DATABASE_URL".into(), url);
                Some(sockets::forward(&sockets.join(sockets::POSTGRES), to).map_err(internal)?)
            }
            None => None,
        };
        let bindings = self
            .inner
            .engine
            .open_bindings(v, &sockets.join(instance::BINDINGS))
            .map_err(internal)?;
        for (k, value) in [
            ("FLOOR_LISTEN", format!("unix:{seen}/{}", instance::LISTEN)),
            (
                "FLOOR_BINDINGS",
                format!("unix:{seen}/{}", instance::BINDINGS),
            ),
            ("FLOOR_PROJECT", v.project.clone()),
            ("FLOOR_DEPLOYMENT", v.deployment.clone()),
            // Floor signs with each of them; one is enough to check.
            (
                "FLOOR_EVENT_SECRET",
                v.secrets.first().cloned().unwrap_or_default(),
            ),
        ] {
            env.insert(k.into(), value);
        }

        let log = self.log(&v.project);
        let since = OffsetDateTime::now_utc();
        let id = place.number.to_string();
        let launch = Launch {
            id: &id,
            dir: &dir.0,
            app: &release.dir,
            bun: v.manifest.runtime == Runtime::Bun,
            entry: &v.manifest.entry,
            env: env.into_iter().collect(),
            memory_mb: v.manifest.limits.memory_mb,
            cpu: release.cpu,
            outbound: release.outbound,
        };
        let mut child = Child::start(config, launch, &log).await.map_err(internal)?;
        if let Err(why) = instance::ready(&mut child, &dir, &config.times).await {
            child.kill().await;
            let said = log.printed_since(since).unwrap_or_default();
            // Its end says what went wrong; its beginning may be long.
            let from = said.len().saturating_sub(MAX_LAST_WORDS);
            let from = (from..said.len()).find(|i| said.is_char_boundary(*i));
            let said = from.map_or("", |i| &said[i..]);
            return Err(Not::Started(if said.is_empty() {
                why
            } else {
                format!("{why}: {said}")
            }));
        }
        let at = Upstream::Unix(sockets.join(instance::LISTEN));
        Ok(Fresh {
            running: Arc::new(Running::new(place.number, v, at)),
            child,
            own: Own {
                dir,
                _open: (bindings, database),
            },
            place,
        })
    }

    /// A start is over: its slot says so, and an instance gets its supervisor.
    fn started(&self, v: &Arc<Version>, r: Result<Fresh, Not>, took: Duration) -> Started {
        let key = (v.project.clone(), v.deployment.clone());
        let log = self.log(&v.project);
        let outcome = |o: &'static str| {
            metrics::counter!("floor_functions_starts_total",
                "project" => v.project.clone(), "outcome" => o)
            .increment(1);
        };
        let f = match r {
            Ok(f) => f,
            Err(e) => {
                let (Not::Room(why) | Not::Started(why)) = &e;
                log.floor(&format!("It didn't start: {why}"));
                tracing::warn!(project = %v.project, deployment = %v.deployment, why, "a function didn't start");
                let mut st = self.state();
                st.slots.remove(&key);
                match e {
                    Not::Room(why) => {
                        outcome("no_room");
                        return Err(why);
                    }
                    Not::Started(why) => {
                        outcome("failed");
                        trouble(&mut st, key, &why);
                        return Err(why);
                    }
                }
            }
        };
        let running = f.running.clone();
        {
            let mut st = self.state();
            if st.closed {
                st.slots.remove(&key);
                drop(st);
                return Err("Floor is restarting".into());
            }
            st.up.insert(running.place, running.clone());
            st.slots.insert(key, Slot::Up(running.clone()));
        }
        outcome("ok");
        metrics::histogram!("floor_functions_start_seconds", "project" => v.project.clone())
            .record(took.as_secs_f64());
        log.floor(&format!("Started in {took:.0?}"));
        tracing::info!(project = %v.project, deployment = %v.deployment, instance = running.place,
            took_ms = took.as_millis() as u64, "started a function");
        let (me, v) = (self.clone(), v.clone());
        tokio::spawn(async move { me.watch(&v, f, &log).await });
        Ok(running)
    }

    async fn watch(self, v: &Arc<Version>, f: Fresh, log: &Log) {
        let Fresh {
            running: r,
            child,
            own,
            place,
        } = f;
        let began = Instant::now();
        let key = (v.project.clone(), v.deployment.clone());
        let functions = self.inner.engine.functions();
        let idle = || {
            functions
                .live(&v.project)
                .filter(|l| l.deployment == v.deployment)
                .map(|l| l.manifest.limits.idle)
        };
        let closed = |why: Why| {
            let mut st = self.state();
            if matches!(st.slots.get(&key), Some(Slot::Up(x)) if Arc::ptr_eq(x, &r)) {
                st.slots.remove(&key);
            }
            if why == Why::Ended && began.elapsed() < SHORT_LIFE {
                trouble(&mut st, key.clone(), "it ended right after it started");
            } else {
                st.trouble.remove(&key);
            }
        };
        let why =
            instance::supervise(&r, child, own, &self.inner.config.times, log, idle, closed).await;
        metrics::counter!("floor_functions_stops_total",
            "project" => v.project.clone(), "why" => why.name())
        .increment(1);
        if matches!(
            why,
            Why::Idle | Why::MadeRoom | Why::Restarted | Why::Refreshed
        ) {
            log.floor(match why {
                Why::Idle => "Stopped: it had nothing to do",
                Why::MadeRoom => "Stopped to make room for another project's",
                Why::Refreshed => "Stopped: the next one looks up its outbound hosts again",
                _ => "Stopped: the next one has the new variables",
            });
        }
        tracing::info!(project = %v.project, deployment = %v.deployment, instance = r.place,
            why = why.name(), up_s = began.elapsed().as_secs(), "a function stopped");
        drop(place);
    }

    /// A place with `mb` of memory. Instances with nothing to do are stopped for it, the longest
    /// idle first.
    async fn make_room(&self, mb: u32) -> Result<Place, Not> {
        let budget = self.inner.config.memory_mb;
        if mb > budget {
            return Err(Not::Started(format!(
                "it asks for {mb} MB, and functions have {budget} MB on this server"
            )));
        }
        let times = &self.inner.config.times;
        let until = Instant::now() + times.stop_within + Duration::from_secs(3);
        loop {
            let gone = self.inner.gone.notified();
            tokio::pin!(gone);
            gone.as_mut().enable();
            {
                let mut st = self.state();
                if st.reserved_mb + mb <= budget {
                    // Not one whose folder couldn't be removed.
                    let number = (0..)
                        .find(|n| {
                            !st.places.contains(n)
                                && !self.inner.config.run_dir.join(n.to_string()).exists()
                        })
                        .unwrap_or_default();
                    st.places.insert(number);
                    st.reserved_mb += mb;
                    gauges(&st);
                    return Ok(Place {
                        pool: self.clone(),
                        number,
                        memory_mb: mb,
                    });
                }
                let stopping: u32 = st
                    .up
                    .values()
                    .filter(|r| r.status().state == "stopping")
                    .map(|r| r.memory_mb)
                    .sum();
                let mut idle: Vec<(Instant, &Arc<Running>)> = st
                    .up
                    .values()
                    .filter_map(|r| r.idle_since().map(|t| (t, r)))
                    .filter(|(t, _)| t.elapsed() >= times.make_room_after)
                    .collect();
                idle.sort_by_key(|(t, _)| *t);
                let mut coming = stopping;
                let mut close = Vec::new();
                for (_, r) in idle {
                    if st.reserved_mb - coming + mb <= budget {
                        break;
                    }
                    coming += r.memory_mb;
                    close.push(r);
                }
                if st.reserved_mb - coming + mb > budget {
                    return Err(Not::Room(format!(
                        "no room: functions in use have {} of the {budget} MB",
                        st.reserved_mb
                    )));
                }
                for r in close {
                    r.close(Why::MadeRoom);
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if tokio::time::timeout(left, gone).await.is_err() {
                return Err(Not::Room(
                    "no room: functions that should make some take long to stop".into(),
                ));
            }
        }
    }

    /// Has the project's next events and requests go to a new instance, one with the variables
    /// as they are now. Running ones finish what they have.
    pub fn restart(&self, project: &str) {
        let mut st = self.state();
        st.trouble.retain(|(p, _), _| p != project);
        for r in st.up.values().filter(|r| r.project == project) {
            r.close(Why::Restarted);
        }
    }

    /// The project's instances, oldest first.
    pub fn status(&self, project: &str) -> Vec<InstanceStatus> {
        let st = self.state();
        let mut all: Vec<InstanceStatus> = st
            .up
            .values()
            .filter(|r| r.project == project)
            .map(|r| r.status())
            .collect();
        all.extend(st.slots.iter().filter_map(|((p, deployment), s)| match s {
            Slot::Starting(_, since, memory_mb) if p == project => Some(InstanceStatus {
                deployment: deployment.clone(),
                state: "starting",
                since: *since,
                in_use: 0,
                memory_mb: *memory_mb,
            }),
            _ => None,
        }));
        all.sort_by_key(|i| i.since);
        all
    }

    /// What the project's functions printed lately, and what Floor did with them.
    pub fn logs(&self, project: &str) -> Vec<Line> {
        self.inner
            .logs
            .lock()
            .expect("logs lock")
            .get(project)
            .map(|l| l.lines())
            .unwrap_or_default()
    }

    /// Stops them all; from now on none is started. For floord's own end.
    pub async fn stop_all(&self) {
        {
            let mut st = self.state();
            st.closed = true;
            for r in st.up.values() {
                r.close(Why::Shutdown);
            }
        }
        let all_gone = async {
            loop {
                let gone = self.inner.gone.notified();
                tokio::pin!(gone);
                gone.as_mut().enable();
                if self.state().places.is_empty() {
                    return;
                }
                gone.await;
            }
        };
        let within = self.inner.config.times.stop_within + Duration::from_secs(2);
        if tokio::time::timeout(within, all_gone).await.is_err() {
            tracing::warn!("some functions didn't stop in time");
        }
        if matches!(self.inner.config.runner, Runner::Systemd) {
            runner::stop_left_units().await;
        }
    }
}

impl Instances for Pool {
    fn acquire<'a>(&'a self, version: &'a Arc<Version>) -> BoxFut<'a, Result<Instance, String>> {
        Box::pin(self.get(version))
    }
}

/// Another failed start (or as good as one) of a version.
fn trouble(st: &mut State, key: Key, why: &str) {
    let t = st.trouble.entry(key).or_insert(Trouble {
        failures: 0,
        until: Instant::now(),
        why: String::new(),
    });
    t.failures += 1;
    why.clone_into(&mut t.why);
    let wait = match t.failures.checked_sub(FREE_FAILURES) {
        None | Some(0) => Duration::ZERO,
        Some(n) => Duration::from_secs(1 << n.min(5)).min(MAX_WAIT),
    };
    t.until = Instant::now() + wait;
}

/// Makes the folder and the sandboxes' root, and removes instances' folders an earlier floord
/// left: those with a number for a name.
fn clean(config: &Config) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

    let run = &config.run_dir;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(run)?;
    std::fs::set_permissions(run, std::fs::Permissions::from_mode(0o700))?;
    for e in std::fs::read_dir(run)?.flatten() {
        let number = e
            .file_name()
            .to_str()
            .is_some_and(|n| n.parse::<u32>().is_ok());
        if number && e.file_type().is_ok_and(|t| t.is_dir()) {
            drop(Dir(e.path()));
        }
    }
    if matches!(config.runner, Runner::Gvisor(_)) {
        let state = config.state();
        std::fs::create_dir_all(&state)?;
        // A sandbox of an earlier floord would be in the way of a new one with its number.
        for e in std::fs::read_dir(&state)?.flatten() {
            let _ = std::fs::remove_file(e.path());
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    sandbox::make_root(&config.root(), &sandbox::servers_name_servers(), &[])
}
