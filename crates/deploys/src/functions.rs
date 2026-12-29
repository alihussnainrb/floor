//! Functions: an app target whose release says what to run in `.floor/manifest.json`
//! (docs/functions.md), instead of a program that runs all the time.
//!
//! A deploy checks the manifest, runs the release's `db/migrations`, and starts an instance to see
//! that it answers; then the target's route goes to the new version, and in production so do the
//! project's events. If any of it fails, the version before serves on. From there on instances
//! come and go by themselves (`floor_functions`), each with the project's variables as they are
//! when it starts.
//!
//! What serves is in `deploys.active`, as for apps; here is only what this floord has of it.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use floor_core::{Error, Result, meter};
use floor_data::capped;
use floor_engine::EngineState;
use floor_engine::functions::calls::{CallDetail, Calls, Filter, Page};
use floor_engine::functions::manifest::{Access, Manifest, Runtime};
use floor_engine::functions::{FunctionsStatus, Version};
use floor_engine::services::BoxFut;
use floor_functions::{
    Config, Gvisor, InstanceStatus, Line, Pool, Release, Releases, Requests, Runner, Share, Times,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::migrate::{Migrate as _, MigrateError, MigrationType, Migrator};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::apps::{inside, read};
use crate::deployments::event;
use crate::{DeploysState, FunctionsConfig, apps, quotas, variables};

/// Where a release's build says what it is.
const MANIFEST: &str = ".floor/manifest.json";
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;
const MIGRATIONS: &str = "db/migrations";
const MAX_MIGRATIONS: u64 = 32 * 1024 * 1024;
/// How long a release's migrations may take, as for apps.
const MIGRATE_WITHIN: Duration = Duration::from_secs(600);
/// What Postgres may send back while they run: nothing reads it, and it comes through floord's
/// memory, a row at a time.
const MAX_ANSWERS: u64 = 16 * 1024 * 1024;
/// The most of a reason that's kept in the deployment's log.
const MAX_WHY: usize = 2_000;

/// This floord's functions.
pub struct Functions {
    engine: EngineState,
    pool: Pool,
    requests: Requests,
    /// One version per deployment for as long as anything has it: an instance checks its events
    /// with the key of the version it was started for.
    versions: Mutex<HashMap<Uuid, Weak<Version>>>,
    /// What serves, by deployment.
    serving: Mutex<HashMap<Uuid, Serving>>,
}

struct Serving {
    version: Arc<Version>,
    /// None when it has no address.
    route: Option<Uuid>,
}

/// What a deployment of functions is for.
pub(crate) struct Place<'a> {
    pub deployment: Uuid,
    pub project: &'a str,
    pub project_id: Uuid,
    pub target: Uuid,
    pub environment: &'a str,
    /// `host` or `host/path`.
    pub hostname: Option<&'a str>,
    pub settings: &'a Value,
}

fn internal(e: impl Into<anyhow::Error>) -> Error {
    Error::Internal(e.into())
}

impl DeploysState {
    /// Runs functions here, events and requests both. `Err` says why this server can't.
    pub async fn with_functions(
        mut self,
        engine: EngineState,
        config: FunctionsConfig,
    ) -> anyhow::Result<Self> {
        let config = pool_config(config).map_err(anyhow::Error::msg)?;
        let files = Arc::new(Files(self.clone()));
        let calls = Calls::new(self.db.clone(), &self.identity.issuer);
        engine.functions().set_calls(calls);
        let pool = Pool::new(config, engine.clone(), files).await?;
        engine.functions().set_instances(Arc::new(pool.clone()));
        let p = pool.clone();
        self.data
            .on_database_change(Arc::new(move |project| p.restart(project)));
        self.functions = Some(Arc::new(Functions {
            engine,
            requests: Requests::new(pool.clone()),
            pool,
            versions: Mutex::default(),
            serving: Mutex::default(),
        }));
        Ok(self)
    }

    pub(crate) fn functions(&self) -> Result<&Arc<Functions>> {
        self.functions
            .as_ref()
            .ok_or_else(|| Error::conflict("functions are off on this Floor (see floord's log)"))
    }

    /// Serves the functions that served before. Before devices connect and backends link: events
    /// for functions nobody has heard of are nobody's, and a backend's link would take away the
    /// schedules that only the functions declare.
    pub async fn start_functions(&self) -> Result<()> {
        let Some(f) = &self.functions else {
            return Ok(());
        };
        for r in active(self).await? {
            let place = r.place();
            let v = match f.version(self, &place).await {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!(project = %r.project, deployment = %r.deployment, error = %e,
                        "functions that serve can't run any more; deploy them again");
                    continue;
                }
            };
            if let Some(route) = r.route {
                f.requests.serve(route, v.clone());
            }
            f.went_live(&place, r.route, v);
        }
        self.gateway.set_functions(Arc::new(f.requests.clone()));
        Ok(())
    }

    /// Stops every instance, for floord's own end. What they were doing they may finish.
    pub async fn stop_functions(&self) {
        if let Some(f) = &self.functions {
            f.pool.stop_all().await;
            if let Some(c) = f.engine.functions().calls() {
                c.finish().await;
            }
        }
    }
}

/// Whether a target's settings say it's functions.
pub(crate) fn is(settings: &Value) -> bool {
    settings["functions"] == true
}

fn pool_config(c: FunctionsConfig) -> std::result::Result<Config, String> {
    let gvisor = Gvisor {
        runsc: c.runsc,
        passt: Some(c.passt),
    };
    let runner = Runner::detect(c.runner.as_deref(), gvisor)?;
    let memory_mb = c.memory_mb.unwrap_or_else(most_memory);
    tracing::info!(?runner, memory_mb, "functions run here");
    Ok(Config {
        run_dir: c.run_dir,
        runner,
        bun: on_path(c.bun),
        memory_mb,
        starts: c.starts,
        times: Times::default(),
    })
}

/// `bun` as the shell would find it: instances don't get floord's `PATH`.
fn on_path(program: PathBuf) -> PathBuf {
    if program.components().count() != 1 {
        return program;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(&program))
        .find(|p| p.is_file())
        .unwrap_or(program)
}

/// 60% of the machine's memory, as `floorfn.slice` allows them.
fn most_memory() -> u32 {
    let total_kb: Option<u64> = std::fs::read_to_string("/proc/meminfo").ok().and_then(|m| {
        let line = m.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
        line.split_whitespace().next()?.parse().ok()
    });
    total_kb
        .and_then(|kb| u32::try_from(kb / 1024 * 6 / 10).ok())
        .unwrap_or(2048)
}

// --- a deployment ----------------------------------------------------------------------------

/// Reads and checks deployment `id`'s manifest, with floor.toml's limits over its own.
pub(crate) async fn manifest(
    s: &DeploysState,
    id: Uuid,
    project: &str,
    settings: &Value,
) -> Result<Manifest> {
    let dir = apps::dir(s, id);
    let (project, settings) = (project.to_owned(), settings.clone());
    tokio::task::spawn_blocking(move || {
        if !dir.is_dir() {
            return Err(Error::conflict(
                "this release's files aren't kept any more: deploy it again",
            ));
        }
        let bytes = read(&dir, MANIFEST, MAX_MANIFEST)
            .map_err(|e| Error::invalid(format!("{MANIFEST} in the release: {e}")))?;
        let mut m = Manifest::parse(&project, &bytes).map_err(Error::invalid)?;
        if inside(&dir, &m.entry).is_err() {
            return Err(Error::invalid(format!(
                "the release has no {}, the manifest's entry",
                m.entry
            )));
        }
        if let Some(mb) = settings["memory_mb"].as_u64() {
            m.limits.memory_mb = u32::try_from(mb).unwrap_or(m.limits.memory_mb);
        }
        if let Some(secs) = settings["idle_secs"].as_u64() {
            m.limits.idle = Duration::from_secs(secs);
        }
        Ok(m)
    })
    .await
    .map_err(internal)?
}

impl Functions {
    /// The deployment's version: the one something still has, or a new one.
    async fn version(&self, s: &DeploysState, p: &Place<'_>) -> Result<Arc<Version>> {
        let known = |all: &HashMap<Uuid, Weak<Version>>| all.get(&p.deployment)?.upgrade();
        if let Some(v) = known(&self.versions.lock().expect("versions lock")) {
            return Ok(v);
        }
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| internal(anyhow::anyhow!("os rng: {e}")))?;
        let v = Arc::new(Version {
            project: p.project.to_owned(),
            project_id: p.project_id,
            deployment: p.deployment.to_string(),
            manifest: manifest(s, p.deployment, p.project, p.settings).await?,
            secrets: vec![format!("fnsec_{}", hex::encode(secret))],
        });
        let mut all = self.versions.lock().expect("versions lock");
        // Somebody else may have been first.
        if let Some(v) = known(&all) {
            return Ok(v);
        }
        all.retain(|_, v| v.strong_count() > 0);
        all.insert(p.deployment, Arc::downgrade(&v));
        Ok(v)
    }

    /// Has a route's requests go to this version, from now on.
    pub(crate) fn serve(&self, route: Uuid, v: &Arc<Version>) {
        self.requests.serve(route, v.clone());
    }

    /// It serves, so in production it gets the project's events too.
    pub(crate) fn went_live(&self, p: &Place<'_>, route: Option<Uuid>, v: Arc<Version>) {
        self.serving.lock().expect("serving lock").insert(
            p.deployment,
            Serving {
                version: v.clone(),
                route,
            },
        );
        if p.environment == "production" {
            self.engine.activate_functions(v);
        }
    }

    /// The deployment doesn't serve any more. (Something else may, on its route.)
    fn gone(&self, deployment: Uuid) {
        let was = self
            .serving
            .lock()
            .expect("serving lock")
            .remove(&deployment);
        let Some(Serving { version, route }) = was else {
            return;
        };
        let its = |v: Option<Arc<Version>>| v.is_some_and(|v| Arc::ptr_eq(&v, &version));
        if let Some(r) = route
            && its(self.requests.version(r))
        {
            self.requests.unserve(r);
        }
        if its(self.engine.functions().live(&version.project)) {
            self.engine.deactivate_functions(&version.project);
        }
    }
}

/// See [`Functions::gone`]; for a deployment that may have been something else.
pub(crate) fn gone(s: &DeploysState, deployment: Uuid) {
    if let Some(f) = &s.functions {
        f.gone(deployment);
    }
}

/// A deleted project: none of its `deployments` serves any more, and its instances end.
pub(crate) async fn forget(s: &DeploysState, project: &str, deployments: &[Uuid]) -> Result<()> {
    let Some(f) = &s.functions else {
        return Ok(());
    };
    for id in deployments {
        f.gone(*id);
    }
    if f.pool.forget(project).await {
        Ok(())
    } else {
        Err(Error::Internal(anyhow::anyhow!(
            "{project}'s functions don't stop"
        )))
    }
}

/// The project's variables changed: what starts from now on has the new ones, and running
/// instances make place for it.
pub(crate) fn changed(s: &DeploysState, project: &str) {
    if let Some(f) = &s.functions {
        f.pool.restart(project);
    }
}

/// Gets a deployment ready to serve: its database migrated, and an instance started to see that
/// it does.
pub(crate) async fn prepare(s: &DeploysState, p: &Place<'_>) -> Result<Arc<Version>> {
    let f = s.functions()?;
    let v = f.version(s, p).await?;
    if p.environment == "production" {
        only_ones(s, p).await?;
    }
    if let Some(address) = p.hostname {
        let missed = out_of_reach(&v.manifest, address)?;
        if !missed.is_empty() {
            event(
                s,
                p.deployment,
                "warn",
                format!(
                    "Requests come from {address}, so none reaches {}: start their paths with it",
                    missed.join(", ")
                ),
            )
            .await;
        }
    } else if !v.manifest.routes.is_empty() {
        event(
            s,
            p.deployment,
            "warn",
            "It has routes and no address, so no request reaches them: set `mount` in floor.toml",
        )
        .await;
    }
    migrate(s, p).await?;
    let started = Instant::now();
    let instance = f
        .pool
        .get(&v)
        .await
        .map_err(|e| Error::invalid(format!("it doesn't start: {e}")))?;
    drop(instance);
    let l = &v.manifest.limits;
    event(
        s,
        p.deployment,
        "info",
        format!(
            "Started in {} ms: {} routes, {} event handlers, at most {} MB",
            started.elapsed().as_millis(),
            v.manifest.routes.len(),
            v.manifest.handlers.len(),
            l.memory_mb
        ),
    )
    .await;
    Ok(v)
}

/// A project's events go to one version, so one of its targets may be functions.
async fn only_ones(s: &DeploysState, p: &Place<'_>) -> Result<()> {
    let other: Option<String> = sqlx::query_scalar(
        "SELECT t.name FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN deploys.deployments d ON d.id = a.deployment_id
          WHERE t.project_id = $1 AND t.id <> $2 AND a.environment = $3
            AND coalesce(d.settings, t.settings) @> '{\"functions\": true}'
          LIMIT 1",
    )
    .bind(p.project_id)
    .bind(p.target)
    .bind(p.environment)
    .fetch_optional(&s.db)
    .await?;
    match other {
        Some(t) => Err(Error::conflict(format!(
            "{}'s functions are its target {t} already: put them in one, or retire {t} first",
            p.project
        ))),
        None => Ok(()),
    }
}

/// The routes no request can get to: they aren't under the path the target is mounted at.
fn out_of_reach(m: &Manifest, address: &str) -> Result<Vec<String>> {
    let (_, prefix) = crate::routing::split_mount(address)?;
    if prefix == "/" {
        return Ok(Vec::new());
    }
    let under = |path: &str| {
        path.strip_prefix(prefix.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let mut missed: Vec<String> = m
        .routes
        .iter()
        .filter(|r| !under(&r.path))
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    let more = missed.len().saturating_sub(5);
    missed.truncate(5);
    if more > 0 {
        missed.push(format!("{more} more"));
    }
    Ok(missed)
}

// --- migrations ------------------------------------------------------------------------------

/// Runs the release's `db/migrations/*.sql` on the project's database: the ones it hasn't had.
///
/// Floor runs them itself, as the project's own database user: a function has no moment of its
/// own for it. The files, their order and the bookkeeping (`_sqlx_migrations`) are those of the
/// Rust framework, so a backend that becomes functions carries on where it was.
async fn migrate(s: &DeploysState, p: &Place<'_>) -> Result<()> {
    let dir = apps::dir(s, p.deployment);
    let Some(folder) = tokio::task::spawn_blocking(move || migrations(&dir))
        .await
        .map_err(internal)??
    else {
        return Ok(());
    };
    let own = variables::resolve(s, p.project_id, p.environment).await?;
    if own.iter().any(|(k, _)| k == "DATABASE_URL") {
        // Not a server the project names: floord could reach one that the project can't.
        return Err(Error::invalid(format!(
            "{MIGRATIONS} is for the project's Floor database, and its variable DATABASE_URL \
             names another: migrate that one in CI, or remove the variable"
        )));
    }
    let url = match floor_data::databases::reveal(&s.data, p.project).await {
        Ok(c) => c.url,
        Err(Error::NotFound(_)) => {
            return Err(Error::invalid(format!(
                "the release has {MIGRATIONS}, and {} has no database: make one first",
                p.project
            )));
        }
        Err(e) => return Err(e),
    };
    let migrator = Migrator::new(folder.as_path())
        .await
        .map_err(|e| Error::invalid(format!("{MIGRATIONS}: {e}")))?;
    let applied = tokio::time::timeout(MIGRATE_WITHIN, apply(&url, &migrator))
        .await
        .map_err(|_| {
            Error::invalid(format!(
                "migrating took longer than {} s",
                MIGRATE_WITHIN.as_secs()
            ))
        })?;
    let (done, failed) = applied;
    for m in &done {
        event(s, p.deployment, "info", format!("Migrated {m}")).await;
    }
    failed.map_or(Ok(()), |why| {
        Err(Error::invalid(format!(
            "migrating failed: {why}. The version before serves on"
        )))
    })
}

/// The folder of migrations, when the release has any. Floord reads it, so there's nothing in it
/// but plain files.
fn migrations(dir: &Path) -> Result<Option<PathBuf>> {
    let folder = match inside(dir, MIGRATIONS) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::invalid(format!("{MIGRATIONS}: {e}"))),
    };
    let bad = |e: io::Error| Error::invalid(format!("{MIGRATIONS}: {e}"));
    let (mut some, mut bytes) = (false, 0);
    for e in std::fs::read_dir(&folder).map_err(bad)? {
        let e = e.map_err(bad)?;
        let name = e.file_name().to_string_lossy().into_owned();
        let meta = std::fs::symlink_metadata(e.path()).map_err(bad)?;
        if meta.is_symlink() {
            return Err(Error::invalid(format!("{MIGRATIONS}/{name} is a link")));
        }
        if name.ends_with(".rs") {
            return Err(Error::invalid(format!(
                "{MIGRATIONS}/{name}: functions' migrations are SQL files"
            )));
        }
        some |= name.ends_with(".sql");
        bytes += meta.len();
    }
    if bytes > MAX_MIGRATIONS {
        return Err(Error::invalid(format!(
            "{MIGRATIONS} is over {} MB",
            MAX_MIGRATIONS >> 20
        )));
    }
    Ok(some.then_some(folder))
}

/// What was applied, and what went wrong after that.
async fn apply(url: &str, migrator: &Migrator) -> (Vec<String>, Option<String>) {
    let mut done = Vec::new();
    let r = async {
        let opts = PgConnectOptions::from_str(url)
            .map_err(|e| e.to_string())?
            // floord's log isn't for a customer's SQL.
            .disable_statement_logging();
        let (mut db, over) = capped::connect(&opts, MAX_ANSWERS)
            .await
            .map_err(|e| e.to_string())?;
        let r = apply_on(&mut db, migrator, &mut done).await;
        if over.is() {
            return Err(format!(
                "the database answered with over {} MB: migrations shouldn't select rows",
                MAX_ANSWERS >> 20
            ));
        }
        // It's let go with the connection, too.
        let _ = db.unlock().await;
        let _ = db.close().await;
        r
    }
    .await;
    // An error's text is as long as the SQL that raised it wants.
    (done, r.err().map(|why| cut(&why)))
}

fn cut(why: &str) -> String {
    match why.char_indices().nth(MAX_WHY) {
        Some((end, _)) => format!("{}…", &why[..end]),
        None => why.to_owned(),
    }
}

async fn apply_on(
    db: &mut PgConnection,
    migrator: &Migrator,
    done: &mut Vec<String>,
) -> std::result::Result<(), String> {
    const TABLE: &str = "_sqlx_migrations";
    let say = |e: MigrateError| e.to_string();
    db.lock().await.map_err(say)?;
    db.ensure_migrations_table(TABLE).await.map_err(say)?;
    if let Some(v) = db.dirty_version(TABLE).await.map_err(say)? {
        return Err(format!(
            "migration {v} failed part way earlier: fix the database by hand, then delete its row \
             from {TABLE}"
        ));
    }
    let had: HashMap<i64, Vec<u8>> = db
        .list_applied_migrations(TABLE)
        .await
        .map_err(say)?
        .into_iter()
        .map(|m| (m.version, m.checksum.to_vec()))
        .collect();
    // Ones the database had that this release doesn't know are a rollback's: they stay.
    for m in migrator.iter() {
        if m.migration_type == MigrationType::ReversibleDown {
            continue;
        }
        let name = format!("{:04} {}", m.version, m.description);
        match had.get(&m.version) {
            Some(sum) if *sum == *m.checksum => {}
            Some(_) => {
                return Err(format!(
                    "{name} changed after it ran: add a new migration instead"
                ));
            }
            None => {
                let started = Instant::now();
                db.apply(TABLE, m)
                    .await
                    .map_err(|e| format!("{name}: {e}"))?;
                done.push(format!("{name} ({} ms)", started.elapsed().as_millis()));
            }
        }
    }
    Ok(())
}

// --- starts ----------------------------------------------------------------------------------

/// What instances are made of. (Its state is from before it had functions.)
struct Files(DeploysState);

impl Releases for Files {
    fn release<'a>(&'a self, v: &'a Version) -> BoxFut<'a, std::result::Result<Release, String>> {
        Box::pin(async move { release(&self.0, v).await.map_err(|e| e.to_string()) })
    }

    fn share<'a>(
        &'a self,
        v: &'a Version,
    ) -> BoxFut<'a, std::result::Result<Option<Share>, String>> {
        Box::pin(async move {
            let s = &self.0;
            let most = quotas::functions_memory(&s.db, &s.config.team_limits, v.project_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(most.map(|(of, mb)| Share {
                of,
                memory_mb: u32::try_from(mb).unwrap_or(0),
            }))
        })
    }
}

async fn release(s: &DeploysState, v: &Version) -> Result<Release> {
    let id: Uuid = v.deployment.parse().map_err(internal)?;
    let dir = apps::dir(s, id);
    if !dir.is_dir() {
        return Err(Error::conflict(
            "its files aren't kept any more: deploy it again",
        ));
    }
    let row: Option<(String, Value, String)> = sqlx::query_as(
        "SELECT d.environment, coalesce(d.settings, t.settings), p.environment
           FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    let (environment, settings, named) =
        row.ok_or_else(|| Error::not_found("the deployment is gone"))?;
    let mut env = variables::resolve(s, v.project_id, &environment).await?;
    let named = if environment == "production" {
        named
    } else {
        environment
    };
    let keys = floor_identity::keys::jwks(&s.db).await?;
    env.extend([
        ("FLOOR_ENV".to_owned(), named),
        ("FLOOR_JWKS".to_owned(), keys.to_string()),
        ("FLOOR_ISSUER".to_owned(), s.identity.issuer.clone()),
    ]);
    let database_url = if env.iter().any(|(k, _)| k == "DATABASE_URL") {
        // A database of its own, which it reaches as anybody would.
        None
    } else {
        match floor_data::databases::reveal(&s.data, &v.project).await {
            Ok(c) => Some(c.url),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(e),
        }
    };
    Ok(Release {
        dir,
        env,
        database_url,
        cpu: cpu(&settings),
        outbound: apps::outbound_hosts(&settings),
    })
}

// --- what serves -----------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct Active {
    deployment: Uuid,
    project: String,
    project_id: Uuid,
    target: Uuid,
    environment: String,
    route: Option<Uuid>,
    settings: Value,
}

impl Active {
    fn place(&self) -> Place<'_> {
        Place {
            deployment: self.deployment,
            project: &self.project,
            project_id: self.project_id,
            target: self.target,
            environment: &self.environment,
            hostname: None,
            settings: &self.settings,
        }
    }
}

async fn active(s: &DeploysState) -> Result<Vec<Active>> {
    Ok(sqlx::query_as(
        "SELECT d.id AS deployment, p.slug AS project, p.id AS project_id, t.id AS target,
                a.environment, a.route_id AS route, coalesce(d.settings, t.settings) AS settings
           FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE coalesce(d.settings, t.settings) @> '{\"functions\": true}'",
    )
    .fetch_all(&s.db)
    .await?)
}

// --- status ----------------------------------------------------------------------------------

/// A project's functions, for the console and the CLI.
#[derive(Debug, Serialize)]
pub struct Status {
    /// The version that's live; nothing below without one.
    pub live: Option<Live>,
    /// Set while the team's plan holds calls back: `stopped` (none runs) or `slowed` (a few a
    /// second do).
    pub held_back: Option<&'static str>,
    /// How its event handlers do.
    pub events: Option<FunctionsStatus>,
    /// Instances now; none when there's nothing to do.
    pub instances: Vec<InstanceStatus>,
    /// What they used on each of the last days that they ran, today first. Days are UTC's, and
    /// the last minute isn't in yet.
    pub usage: Vec<DayUsage>,
    /// What they printed lately and what Floor did with them, oldest first.
    pub lines: Vec<Line>,
}

/// A project's functions on one day.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DayUsage {
    /// `2026-12-24`.
    pub day: String,
    /// Requests, events, jobs and scheduled runs.
    pub calls: i64,
    /// How often an instance was started.
    pub starts: i64,
    /// Processor time, starts and sandboxes included.
    pub cpu_ms: i64,
    /// Memory used, times how long: 256 MB for a minute is 15,360.
    pub memory_mb_s: i64,
}

/// How many days [`Status::usage`] goes back, today included.
const USAGE_DAYS: i32 = 7;

async fn usage(s: &DeploysState, project: &str) -> Result<Vec<DayUsage>> {
    Ok(sqlx::query_as(
        "SELECT u.day::text AS day,
                coalesce(sum(quantity) FILTER (WHERE meter = $3), 0)::bigint AS calls,
                coalesce(sum(quantity) FILTER (WHERE meter = $4), 0)::bigint AS starts,
                coalesce(sum(quantity) FILTER (WHERE meter = $5), 0)::bigint AS cpu_ms,
                coalesce(sum(quantity) FILTER (WHERE meter = $6), 0)::bigint AS memory_mb_s
           FROM billing.usage u
           JOIN core.projects p ON p.slug = u.project AND p.org_id IS NOT DISTINCT FROM u.org_id
          WHERE u.project = $1 AND u.meter = ANY(ARRAY[$3, $4, $5, $6])
            AND u.day > (now() AT TIME ZONE 'UTC')::date - $2
          GROUP BY u.day ORDER BY u.day DESC",
    )
    .bind(project)
    .bind(USAGE_DAYS)
    .bind(meter::FUNCTION_CALLS)
    .bind(meter::FUNCTION_STARTS)
    .bind(meter::FUNCTION_CPU_MS)
    .bind(meter::FUNCTION_MEMORY_MB_S)
    .fetch_all(&s.db)
    .await?)
}

#[derive(Debug, Serialize)]
pub struct Live {
    pub deployment: String,
    /// The target it's a version of.
    pub target: String,
    pub commit_sha: String,
    /// Since when it serves.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Where its requests come from, with the path they start with; none without an address.
    pub url: Option<String>,
    /// `bun` or `native`.
    pub runtime: &'static str,
    pub routes: Vec<RouteStatus>,
    pub memory_mb: u32,
    /// Cores an instance may use.
    pub cpu: f64,
    /// The hosts it may reach; none said means any.
    pub outbound: Option<Vec<String>>,
    /// Events worked on at once.
    pub concurrency: usize,
    /// How long an instance stays with nothing to do.
    pub idle_secs: u64,
}

#[derive(Debug, Serialize)]
pub struct RouteStatus {
    pub method: String,
    pub path: String,
    /// As the manifest says it: `{"can": "visits:read"}`.
    pub access: Value,
    pub body_bytes: u64,
    pub timeout_secs: u64,
}

/// A project's functions. `lines` for what they printed lately too.
pub async fn status(s: &DeploysState, project: &str, lines: bool) -> Result<Status> {
    floor_core::projects::id_for_slug(&s.db, project).await?;
    let Some(f) = &s.functions else {
        return Ok(Status {
            live: None,
            held_back: None,
            events: None,
            instances: Vec::new(),
            usage: Vec::new(),
            lines: Vec::new(),
        });
    };
    let functions = f.engine.functions();
    let live = match functions.live(project) {
        Some(v) => live(s, &v).await?,
        None => None,
    };
    Ok(Status {
        live,
        held_back: if meter::stopped(project, meter::FUNCTION_CALLS) {
            Some("stopped")
        } else if meter::slowed(project) {
            Some("slowed")
        } else {
            None
        },
        events: functions.status(project),
        instances: f.pool.status(project),
        usage: usage(s, project).await?,
        lines: if lines {
            f.pool.logs(project)
        } else {
            Vec::new()
        },
    })
}

/// What the live version is, as deployed. None in the moment after it's gone.
async fn live(s: &DeploysState, v: &Version) -> Result<Option<Live>> {
    let m = &v.manifest;
    let id = Uuid::try_parse(&v.deployment).map_err(internal)?;
    let row: Option<(String, String, Value, Option<String>, OffsetDateTime)> = sqlx::query_as(
        "SELECT t.name, d.commit_sha, coalesce(d.settings, t.settings),
                nullif(coalesce(d.hostname, t.hostname), ''),
                coalesce(a.since, d.ready_at, d.created_at)
           FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           LEFT JOIN deploys.active a ON a.deployment_id = d.id AND a.environment = 'production'
          WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    let Some((target, commit_sha, settings, address, since)) = row else {
        return Ok(None);
    };
    Ok(Some(Live {
        deployment: v.deployment.clone(),
        target,
        commit_sha,
        since,
        url: address.map(|a| format!("{}://{a}", s.config.scheme)),
        runtime: match m.runtime {
            Runtime::Bun => "bun",
            Runtime::Native => "native",
        },
        routes: m
            .routes
            .iter()
            .map(|r| RouteStatus {
                method: r.method.clone(),
                path: r.path.clone(),
                access: match &r.access {
                    Access::Public => json!({ "public": true }),
                    Access::SignedIn => json!({ "signedIn": true }),
                    Access::Roles(roles) => json!({ "roles": roles }),
                    Access::Can(what) => json!({ "can": what }),
                    Access::Device => json!({ "device": true }),
                },
                body_bytes: r.body_bytes,
                timeout_secs: r.timeout.as_secs(),
            })
            .collect(),
        memory_mb: m.limits.memory_mb,
        cpu: cpu(&settings),
        outbound: apps::outbound_hosts(&settings),
        concurrency: m.limits.concurrency,
        idle_secs: m.limits.idle.as_secs(),
    }))
}

/// Cores floor.toml gives each instance.
fn cpu(settings: &Value) -> f64 {
    settings["cpu"].as_f64().unwrap_or(1.0)
}

// --- calls -----------------------------------------------------------------------------------

/// One call, and the version that ran it.
#[derive(Debug, Serialize)]
pub struct CallStatus {
    #[serde(flatten)]
    pub call: CallDetail,
    /// The commit its version was made from; none for a `floor dev`'s.
    pub commit_sha: Option<String>,
}

const CALL_GONE: &str = "call (Floor keeps each for 24 hours)";

/// The project's calls of the last day, newest first.
pub async fn calls(s: &DeploysState, project: &str, f: &Filter) -> Result<Page> {
    const KINDS: [&str; 6] = ["request", "mqtt", "device", "event", "job", "cron"];
    const RESULTS: [&str; 7] = [
        "running", "ok", "rejected", "failed", "retried", "dropped", "left",
    ];
    let one_of = |what: &str, given: &Option<String>, all: &[&str]| match given {
        Some(g) if !all.contains(&g.as_str()) => Err(Error::invalid(format!(
            "{what} is one of {}, not {g}",
            all.join(", ")
        ))),
        _ => Ok(()),
    };
    one_of("kind", &f.kind, &KINDS)?;
    one_of("result", &f.result, &RESULTS)?;
    let id = floor_core::projects::id_for_slug(&s.db, project).await?;
    let kept = s.functions.as_ref().and_then(|x| {
        let calls = x.engine.functions().calls();
        calls.cloned()
    });
    match kept {
        Some(c) => Ok(c.list(project, id, f).await?),
        None => Ok(Page {
            calls: Vec::new(),
            next: None,
            left_out: 0,
        }),
    }
}

pub async fn call(s: &DeploysState, project: &str, id: Uuid) -> Result<CallStatus> {
    let project_id = floor_core::projects::id_for_slug(&s.db, project).await?;
    let gone = || Error::not_found(CALL_GONE);
    let calls = s.functions.as_ref().map(|f| f.engine.functions().calls());
    let calls = calls.flatten().ok_or_else(gone)?;
    let call = calls.one(project, project_id, id).await?.ok_or_else(gone)?;
    let commit_sha = match Uuid::try_parse(&call.deployment) {
        Ok(d) => {
            sqlx::query_scalar("SELECT commit_sha FROM deploys.deployments WHERE id = $1")
                .bind(d)
                .fetch_optional(&s.db)
                .await?
        }
        Err(_) => None,
    };
    Ok(CallStatus { call, commit_sha })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("floor-{name}-{}", Uuid::now_v7()));
        std::fs::create_dir_all(dir.join(MIGRATIONS)).unwrap();
        dir
    }

    #[test]
    fn floord_follows_no_link_in_a_release() {
        let dir = folder("links");
        std::fs::write(dir.join("server.js"), "x").unwrap();
        assert!(inside(&dir, "server.js").is_ok());
        std::os::unix::fs::symlink("/etc", dir.join("dist")).unwrap();
        assert!(inside(&dir, "dist/passwd").is_err());
        assert!(inside(&dir, "nothing").is_err());

        assert!(migrations(&dir).unwrap().is_none());
        std::fs::write(dir.join("db/migrations/0001_a.sql"), "SELECT 1").unwrap();
        assert!(migrations(&dir).unwrap().is_some());
        // Its first line would come back in the database's error.
        std::os::unix::fs::symlink("/etc/passwd", dir.join("db/migrations/0002_b.sql")).unwrap();
        let why = migrations(&dir).unwrap_err().to_string();
        assert!(why.contains("0002_b.sql is a link"), "{why}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn routes_outside_the_mount_are_named() {
        let route =
            |path: &str| json!({ "method": "GET", "path": path, "access": { "public": true } });
        let m = json!({
            "protocol": 1, "runtime": "bun", "entry": "dist/server.js",
            "routes": [route("/api/visits"), route("/api"), route("/apis"), route("/")],
        });
        let m = Manifest::parse("gate", m.to_string().as_bytes()).unwrap();
        assert!(out_of_reach(&m, "gate.example.com").unwrap().is_empty());
        assert_eq!(
            out_of_reach(&m, "gate.example.com/api").unwrap(),
            ["GET /apis", "GET /"]
        );
    }
}
