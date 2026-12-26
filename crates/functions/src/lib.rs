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
mod room;
mod runner;
mod sandbox;
mod sockets;
mod usage;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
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
use crate::room::{Held, Numbers, Place};
use crate::runner::{Child, Launch};

pub use crate::instance::InstanceStatus;
pub use crate::logs::Line;
pub use crate::requests::Requests;
pub use crate::room::Share;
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

    /// What the version's team may have of the memory; none when that's all of it.
    fn share<'a>(&'a self, version: &'a Version) -> BoxFut<'a, Result<Option<Share>, String>> {
        let _ = version;
        Box::pin(async { Ok(None) })
    }
}

type Key = (String, String);
type Started = Result<Arc<Running>, String>;
type Start = Shared<std::pin::Pin<Box<dyn Future<Output = Started> + Send>>>;

enum Slot {
    /// Its start, since when, the memory it may have, and how many wait for it.
    Starting(Start, OffsetDateTime, u32, Arc<AtomicU32>),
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
    /// Who has which place and what memory, by the number of its folder and unit.
    places: BTreeMap<u32, Held>,
    trouble: HashMap<Key, Trouble>,
    /// What was starting at a [`Pool::restart`]: it may have the variables from before.
    outdated: HashSet<Key>,
    closed: bool,
}

struct Inner {
    config: Config,
    engine: EngineState,
    releases: Arc<dyn Releases>,
    state: Mutex<State>,
    numbers: Arc<Numbers>,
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
                numbers: Arc::default(),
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
        let calls = self.inner.engine.functions().calls().cloned();
        let l = Arc::new(Log::new(project, calls));
        all.insert(project.to_owned(), l.clone());
        l
    }

    /// The version's instance, started when there's none.
    pub async fn get(&self, v: &Arc<Version>) -> Result<Instance, String> {
        loop {
            let (start, waiting) = {
                let mut st = self.state();
                if st.closed {
                    return Err("Floor is restarting".into());
                }
                let key = (v.project.clone(), v.deployment.clone());
                let start = match st.slots.get(&key) {
                    Some(Slot::Up(r)) => match r.hold() {
                        Some(hold) => {
                            return Ok(instance(r, hold, None));
                        }
                        // It's stopping: another takes its place.
                        None => None,
                    },
                    Some(Slot::Starting(s, _, _, waiting)) => {
                        waiting.fetch_add(1, Ordering::Relaxed);
                        Some((s.clone(), waiting.clone()))
                    }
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
                        let waiting = Arc::new(AtomicU32::new(1));
                        let slot = Slot::Starting(
                            s.clone(),
                            OffsetDateTime::now_utc(),
                            v.manifest.limits.memory_mb,
                            waiting.clone(),
                        );
                        st.slots.insert(key, slot);
                        (s, waiting)
                    }
                }
            };
            let r = start.await?;
            // Held before anyone else gets to stop it, or, very rarely, not: then again.
            if let Some(hold) = r.hold() {
                let others = waiting.load(Ordering::Relaxed).saturating_sub(1);
                return Ok(instance(&r, hold, Some(others)));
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
        let share = self
            .inner
            .releases
            .share(v)
            .await
            .map_err(|e| format!("its team: {e}"))?;
        let place = self.make_room(v, share).await?;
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
        let dir = Dir::make(config.run_dir.join(place.number.n.to_string())).map_err(internal)?;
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
        let launch = Launch {
            number: place.number.n,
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
            running: Arc::new(Running::new(place.number.clone(), v, at)),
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
                let outdated = st.outdated.remove(&key);
                match e {
                    Not::Room(why) => {
                        outcome("no_room");
                        return Err(why);
                    }
                    Not::Started(why) => {
                        outcome("failed");
                        // What changed meanwhile may have fixed it.
                        if !outdated {
                            trouble(&mut st, key, &why);
                        }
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
            st.up.insert(running.number.n, running.clone());
            if st.outdated.remove(&key) {
                // Whoever waited for it finds it closed, and starts another.
                running.close(Why::Restarted);
                st.slots.remove(&key);
            } else {
                st.slots.insert(key, Slot::Up(running.clone()));
            }
        }
        outcome("ok");
        floor_core::meter::add(&v.project, floor_core::meter::FUNCTION_STARTS, 1);
        metrics::histogram!("floor_functions_start_seconds", "project" => v.project.clone())
            .record(took.as_secs_f64());
        log.floor(&format!("Started in {took:.0?}"));
        tracing::info!(project = %v.project, deployment = %v.deployment, instance = running.number.n,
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
        tracing::info!(project = %v.project, deployment = %v.deployment, instance = r.number.n,
            why = why.name(), up_s = began.elapsed().as_secs(), "a function stopped");
        drop(place);
    }

    /// Has the project's next events and requests go to a new instance, one with the variables
    /// and the database as they are now. Running ones finish what they have.
    pub fn restart(&self, project: &str) {
        let mut st = self.state();
        st.trouble.retain(|(p, _), _| p != project);
        let starting: Vec<Key> = st
            .slots
            .iter()
            .filter(|((p, _), slot)| p == project && matches!(slot, Slot::Starting(..)))
            .map(|(key, _)| key.clone())
            .collect();
        st.outdated.extend(starting);
        for r in st.up.values().filter(|r| r.project == project) {
            r.close(Why::Restarted);
        }
    }

    /// A deleted project: ends its instances with whatever they're doing, and lets go of what it
    /// printed. True once none is left.
    pub async fn forget(&self, project: &str) -> bool {
        let none_left = self.until_gone(Why::Deleted, |p| p == project).await;
        self.state().trouble.retain(|(p, _), _| p != project);
        self.inner.logs.lock().expect("logs lock").remove(project);
        if let Some(c) = self.inner.engine.functions().calls() {
            c.forget(project);
        }
        none_left
    }

    /// Closes the instances of projects that `whose` picks, also those that are only starting,
    /// and waits for them to end. False when some take too long.
    async fn until_gone(&self, why: Why, whose: impl Fn(&str) -> bool) -> bool {
        let all_gone = async {
            loop {
                let gone = self.inner.gone.notified();
                tokio::pin!(gone);
                gone.as_mut().enable();
                {
                    let st = self.state();
                    if !st.places.values().any(|h| whose(&h.project)) {
                        return;
                    }
                    for r in st.up.values().filter(|r| whose(&r.project)) {
                        r.close(why);
                    }
                }
                // One that was starting is up by the next look.
                let _ = tokio::time::timeout(Duration::from_millis(200), gone).await;
            }
        };
        let within = self.inner.config.times.stop_within + Duration::from_secs(2);
        tokio::time::timeout(within, all_gone).await.is_ok()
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
            Slot::Starting(_, since, memory_mb, _) if p == project => Some(InstanceStatus {
                deployment: deployment.clone(),
                state: "starting",
                since: *since,
                in_use: 0,
                memory_mb: *memory_mb,
                memory_used_mb: None,
                cpu_ms: None,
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
        self.state().closed = true;
        if !self.until_gone(Why::Shutdown, |_| true).await {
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

fn instance(r: &Running, hold: instance::Hold, waited_with: Option<u32>) -> Instance {
    Instance {
        at: r.at.clone(),
        number: r.number.n,
        since: r.since,
        waited_with,
        hold: Box::new(hold),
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
