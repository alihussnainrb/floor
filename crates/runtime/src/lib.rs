//! Floor runtime: projects' workers, written in Rust (any language that builds WASI 0.2
//! components works) and run inside floord on Wasmtime.
//!
//! - **Triggers**: HTTP through a gateway `worker` route (or `…/workers/{name}/invoke` on the
//!   API), and jobs from a project queue (cron schedules enqueue into queues).
//! - **What workers use**: `inlights:floor` (wit/floor.wit: log, KV, config and secrets,
//!   realtime, queues) and outbound `wasi:http`. No files, sockets or environment.
//! - **Limits per invocation**: memory (`memory_mb`), wall-clock time (`timeout_secs`, enforced
//!   with epoch interruption, yielding to other tasks every 10 ms), and `concurrency`.
//! - **Deploys**: each upload is a numbered version, compiled and checked before it is stored;
//!   activating one swaps it in for new invocations while running ones finish on the old.
//! - **Observability**: every invocation and log line is kept 7 days, logged and counted.
//!
//! Embedded Wasmtime rather than Spin: workers live in floord next to Floor's KV, secrets,
//! queues and gateway, with Floor's own tenancy, instead of in another daemon (docs/workers.md).

mod host;
pub mod http;
mod invoke;
mod records;
pub mod workers;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use floor_core::SecretBox;
use sqlx::PgPool;
use tokio::sync::{Semaphore, mpsc};
use uuid::Uuid;
use wasmtime::component::{Component, Linker};
use wasmtime::{Config, Engine};
use wasmtime_wasi_http::p2::bindings::ProxyPre;

use crate::host::{Ctx, Identity, JobWorkerPre};

/// How often the epoch ticks: the granularity of timeouts and of yielding.
/// What a component can be called for: HTTP, jobs.
pub(crate) type Exports = (Option<ProxyPre<Ctx>>, Option<JobWorkerPre<Ctx>>);

const TICK: Duration = Duration::from_millis(10);
/// Largest component accepted.
pub const MAX_WASM_BYTES: usize = 25 * 1024 * 1024;

/// Wasmtime's errors aren't `std::error::Error`; keep their whole chain as text.
pub(crate) fn wt(e: wasmtime::Error) -> anyhow::Error {
    anyhow::anyhow!("{e:#}")
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    /// Most memory a worker may ask for.
    pub max_memory_mb: i32,
    /// Let workers call private and loopback addresses over HTTP (off: they can't reach
    /// floord's internal services).
    pub allow_private_http: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_memory_mb: 512,
            allow_private_http: false,
        }
    }
}

/// A worker's active version, compiled and ready to instantiate.
pub(crate) struct Loaded {
    pub id: Uuid,
    pub version: i32,
    pub timeout: Duration,
    pub memory_mb: i32,
    pub queue: Option<String>,
    pub who: Arc<Identity>,
    pub component: Component,
    pub http: Option<ProxyPre<Ctx>>,
    pub jobs: Option<JobWorkerPre<Ctx>>,
    pub permits: Arc<Semaphore>,
    /// Set when a newer version or setting replaced this one (its queue poller stops).
    pub retired: AtomicBool,
}

#[derive(Clone)]
pub struct RuntimeState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<RuntimeConfig>,
    pub(crate) data: Option<floor_data::DataState>,
    pub(crate) jobs: Option<floor_jobs::JobsState>,
    pub(crate) hub: Option<Arc<floor_realtime::hub::Hub>>,
    engine: Engine,
    linker: Arc<Linker<Ctx>>,
    loaded: Arc<RwLock<HashMap<Uuid, Arc<Loaded>>>>,
    /// One load at a time per worker: a slow compile that started first must not land after a
    /// later load (a rollback) and leave the wrong version serving.
    loading: Arc<Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>>,
    /// Why a worker that should run doesn't (it didn't compile at startup, …).
    problems: Arc<RwLock<HashMap<Uuid, String>>>,
    sink: mpsc::Sender<records::Record>,
    receiver: Arc<Mutex<Option<mpsc::Receiver<records::Record>>>>,
}

impl RuntimeState {
    pub fn new(db: PgPool, secrets: SecretBox, config: RuntimeConfig) -> anyhow::Result<Self> {
        let mut cfg = Config::new();
        cfg.wasm_component_model(true);
        cfg.epoch_interruption(true);
        let engine = Engine::new(&cfg).map_err(wt)?;
        let linker = host::linker(&engine)?;
        // One ticker for every store: deadlines are checked each tick.
        let weak = engine.weak();
        std::thread::Builder::new()
            .name("floor-runtime-epoch".into())
            .spawn(move || {
                while let Some(engine) = weak.upgrade() {
                    engine.increment_epoch();
                    drop(engine);
                    std::thread::sleep(TICK);
                }
            })?;
        let (sink, receiver) = mpsc::channel(10_000);
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            data: None,
            jobs: None,
            hub: None,
            engine,
            linker: Arc::new(linker),
            loaded: Arc::default(),
            loading: Arc::default(),
            problems: Arc::default(),
            sink,
            receiver: Arc::new(Mutex::new(Some(receiver))),
        })
    }

    /// Workers' KV.
    pub fn with_data(mut self, data: floor_data::DataState) -> Self {
        self.data = Some(data);
        self
    }

    /// Workers' queues and the queue trigger.
    pub fn with_jobs(mut self, jobs: floor_jobs::JobsState) -> Self {
        self.jobs = Some(jobs);
        self
    }

    /// Workers' realtime publishing.
    pub fn with_hub(mut self, hub: Arc<floor_realtime::hub::Hub>) -> Self {
        self.hub = Some(hub);
        self
    }

    /// Load every enabled worker, then write records and prune old ones in the background.
    pub async fn start(&self) -> anyhow::Result<()> {
        if let Some(rx) = self.receiver.lock().expect("receiver lock").take() {
            records::spawn_writer(self.db.clone(), rx);
        }
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM runtime.workers WHERE enabled AND active_version IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?;
        for id in ids {
            if let Err(e) = self.load(id).await {
                tracing::warn!(worker = %id, error = %e, "worker not loaded");
            }
        }
        let db = self.db.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(3600));
            loop {
                tick.tick().await;
                if let Err(e) = records::prune(&db).await {
                    tracing::warn!(error = %e, "pruning worker invocations failed");
                }
            }
        });
        Ok(())
    }

    pub(crate) fn get_loaded(&self, id: Uuid) -> Option<Arc<Loaded>> {
        self.loaded.read().expect("loaded lock").get(&id).cloned()
    }

    pub(crate) fn find(&self, project: &str, name: &str) -> Option<Arc<Loaded>> {
        self.loaded
            .read()
            .expect("loaded lock")
            .values()
            .find(|l| l.who.project == project && l.who.worker == name)
            .cloned()
    }

    pub(crate) fn problem(&self, id: Uuid) -> Option<String> {
        self.problems
            .read()
            .expect("problems lock")
            .get(&id)
            .cloned()
    }

    fn set_problem(&self, id: Uuid, problem: Option<String>) {
        let mut p = self.problems.write().expect("problems lock");
        match problem {
            Some(s) => p.insert(id, s),
            None => p.remove(&id),
        };
    }

    /// Compile a component off the async threads.
    pub(crate) async fn compile(&self, wasm: Vec<u8>) -> anyhow::Result<Component> {
        let engine = self.engine.clone();
        tokio::task::spawn_blocking(move || Component::new(&engine, &wasm))
            .await?
            .map_err(wt)
    }

    /// What a compiled component exports, after checking floord can satisfy its imports.
    pub(crate) fn exports(&self, component: &Component) -> anyhow::Result<Exports> {
        let pre = self.linker.instantiate_pre(component).map_err(wt)?;
        let http = ProxyPre::new(pre.clone()).ok();
        let jobs = JobWorkerPre::new(pre).ok();
        if http.is_none() && jobs.is_none() {
            anyhow::bail!(
                "the component exports neither wasi:http/incoming-handler nor inlights:floor/jobs"
            );
        }
        Ok((http, jobs))
    }

    /// (Re)load a worker from the database: its settings and active version. Running
    /// invocations finish on what they started with.
    pub(crate) async fn load(&self, id: Uuid) -> anyhow::Result<()> {
        let lock = self
            .loading
            .lock()
            .expect("loading lock")
            .entry(id)
            .or_default()
            .clone();
        let _loading = lock.lock().await;
        // Read under the lock: whatever was decided last is what loads.
        let row = workers::load_row(&self.db, id).await?;
        let Some(row) = row.filter(|r| r.enabled && r.active_version.is_some()) else {
            self.unload(id);
            return Ok(());
        };
        let version = row.active_version.unwrap_or_default();
        let previous = self.get_loaded(id);
        let component = match &previous {
            Some(p) if p.version == version => p.component.clone(),
            _ => {
                let wasm = workers::wasm(&self.db, id, version).await?;
                match self.compile(wasm).await {
                    Ok(c) => c,
                    Err(e) => {
                        self.set_problem(
                            id,
                            Some(format!("version {version} doesn't compile: {e}")),
                        );
                        return Err(e);
                    }
                }
            }
        };
        let (http, jobs) = match self.exports(&component) {
            Ok(x) => x,
            Err(e) => {
                self.set_problem(id, Some(format!("version {version} can't run: {e}")));
                return Err(e);
            }
        };
        let problem = match (&row.queue, &jobs) {
            (Some(q), None) => Some(format!(
                "it takes jobs from the {q} queue, but version {version} doesn't export inlights:floor/jobs"
            )),
            _ => None,
        };
        self.set_problem(id, problem);
        let memory_mb = row.memory_mb.min(self.config.max_memory_mb);
        let loaded = Arc::new(Loaded {
            id,
            version,
            timeout: Duration::from_secs(row.timeout_secs.max(1) as u64),
            memory_mb,
            queue: row.queue.clone(),
            who: Arc::new(Identity {
                project: row.project.clone(),
                project_id: row.project_id,
                worker: row.name.clone(),
                vars: Arc::new(row.vars.clone().into_iter().collect()),
            }),
            component,
            http,
            jobs,
            permits: Arc::new(Semaphore::new(row.concurrency.max(1) as usize)),
            retired: AtomicBool::new(false),
        });
        // Deleted, disabled or switched to another version while compiling: don't serve this.
        let now = workers::load_row(&self.db, id).await?;
        if !now
            .as_ref()
            .is_some_and(|r| r.enabled && r.active_version == Some(version))
        {
            loaded.retired.store(true, Ordering::Relaxed);
            return Ok(());
        }
        if let Some(p) = self
            .loaded
            .write()
            .expect("loaded lock")
            .insert(id, loaded.clone())
        {
            p.retired.store(true, Ordering::Relaxed);
        }
        if loaded.queue.is_some() && loaded.jobs.is_some() {
            invoke::spawn_queue(self.clone(), loaded);
        }
        tracing::info!(project = %row.project, worker = %row.name, version, "worker loaded");
        Ok(())
    }

    pub(crate) fn unload(&self, id: Uuid) {
        if let Some(p) = self.loaded.write().expect("loaded lock").remove(&id) {
            p.retired.store(true, Ordering::Relaxed);
        }
        self.set_problem(id, None);
    }
}

/// `worker` routes in the gateway run here.
impl floor_gateway::WorkerHandler for RuntimeState {
    fn handle(
        &self,
        project: String,
        worker: String,
        https: bool,
        req: ::http::Request<hyper::body::Incoming>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = ::http::Response<floor_gateway::ProxyBody>> + Send>,
    > {
        let state = self.clone();
        Box::pin(async move {
            match state.find(&project, &worker) {
                Some(l) => invoke::http(&state, l, "http", https, req).await,
                None => invoke::plain(
                    404,
                    &format!("{project} has no running worker named {worker}."),
                ),
            }
        })
    }
}
