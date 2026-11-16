//! Workers and their versions in Postgres: settings, deploys, activation, invocations and logs.

use std::collections::BTreeMap;

use floor::api::{PutWorker, Worker, WorkerDetail, WorkerInvocation, WorkerLog, WorkerVersion};
use floor_core::{Error, Result, projects};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{MAX_WASM_BYTES, RuntimeState};

/// Versions kept per worker (the active one always is).
const KEEP_VERSIONS: i64 = 20;
const MAX_TIMEOUT_SECS: i32 = 900;
const MAX_CONCURRENCY: i32 = 200;
const MAX_VARS: usize = 64;

#[derive(sqlx::FromRow)]
pub(crate) struct WorkerRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project: String,
    pub name: String,
    pub memory_mb: i32,
    pub timeout_secs: i32,
    pub concurrency: i32,
    #[sqlx(json)]
    pub vars: BTreeMap<String, String>,
    pub queue: Option<String>,
    pub enabled: bool,
    pub active_version: Option<i32>,
}

const ROW: &str =
    "SELECT w.id, w.project_id, p.slug AS project, w.name, w.memory_mb, w.timeout_secs,
        w.concurrency, w.vars, w.queue, w.enabled, w.active_version
   FROM runtime.workers w JOIN core.projects p ON p.id = w.project_id ";

pub(crate) async fn load_row(db: &PgPool, id: Uuid) -> Result<Option<WorkerRow>> {
    Ok(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROW} WHERE w.id = $1")))
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

pub(crate) async fn wasm(db: &PgPool, id: Uuid, version: i32) -> Result<Vec<u8>> {
    sqlx::query_scalar("SELECT wasm FROM runtime.versions WHERE worker_id = $1 AND number = $2")
        .bind(id)
        .bind(version)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::not_found(format!("no version {version}")))
}

/// Lowercase letters, digits and dashes, starting with a letter; up to 63 characters.
pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "worker name {name:?} must be lowercase letters, digits and dashes, starting with a letter"
        )))
    }
}

fn check_vars(vars: &BTreeMap<String, String>) -> Result<()> {
    if vars.len() > MAX_VARS {
        return Err(Error::invalid(format!("at most {MAX_VARS} variables")));
    }
    for (k, v) in vars {
        let ok = !k.is_empty()
            && k.len() <= 64
            && k.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
            && k.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            return Err(Error::invalid(format!(
                "variable names look like API_URL (uppercase, digits, _): {k:?}"
            )));
        }
        if v.len() > 4096 {
            return Err(Error::invalid(format!("{k} is longer than 4096 bytes")));
        }
    }
    Ok(())
}

async fn worker_id(db: &PgPool, slug: &str, name: &str) -> Result<Uuid> {
    sqlx::query_scalar(
        "SELECT w.id FROM runtime.workers w JOIN core.projects p ON p.id = w.project_id
          WHERE p.slug = $1 AND w.name = $2",
    )
    .bind(slug)
    .bind(name)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::not_found(format!("{slug} has no worker named {name}")))
}

#[derive(sqlx::FromRow)]
struct ListRow {
    #[sqlx(flatten)]
    w: WorkerRow,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    exports: Option<Vec<String>>,
    invocations_24h: i64,
    errors_24h: i64,
    last_invocation_at: Option<OffsetDateTime>,
}

fn to_api(state: &RuntimeState, r: ListRow) -> Worker {
    let running = state.get_loaded(r.w.id);
    let problem = state.problem(r.w.id).or_else(|| {
        (r.w.enabled && r.w.active_version.is_some() && running.is_none())
            .then(|| "not loaded yet".to_owned())
    });
    Worker {
        id: r.w.id,
        project: r.w.project,
        name: r.w.name,
        memory_mb: r.w.memory_mb,
        timeout_secs: r.w.timeout_secs,
        concurrency: r.w.concurrency,
        vars: r.w.vars,
        queue: r.w.queue,
        enabled: r.w.enabled,
        active_version: r.w.active_version,
        exports: r.exports.unwrap_or_default(),
        problem,
        created_at: r.created_at,
        updated_at: r.updated_at,
        invocations_24h: r.invocations_24h,
        errors_24h: r.errors_24h,
        last_invocation_at: r.last_invocation_at,
    }
}

async fn list_rows(
    db: &PgPool,
    filter: &str,
    a: Option<&str>,
    b: Option<&str>,
) -> Result<Vec<ListRow>> {
    let sql = format!(
        "SELECT w.id, w.project_id, p.slug AS project, w.name, w.memory_mb, w.timeout_secs,
                w.concurrency, w.vars, w.queue, w.enabled, w.active_version, w.created_at,
                w.updated_at, v.exports,
                coalesce(i.n, 0) AS invocations_24h, coalesce(i.errors, 0) AS errors_24h,
                i.last AS last_invocation_at
           FROM runtime.workers w
           JOIN core.projects p ON p.id = w.project_id
           LEFT JOIN runtime.versions v ON v.worker_id = w.id AND v.number = w.active_version
           LEFT JOIN LATERAL (
                SELECT count(*) AS n, count(*) FILTER (WHERE outcome <> 'ok') AS errors,
                       max(started_at) AS last
                  FROM runtime.invocations
                 WHERE worker_id = w.id AND started_at >= now() - interval '24 hours') i ON true
          WHERE {filter}
          ORDER BY p.slug, w.name"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(a)
        .bind(b)
        .fetch_all(db)
        .await?)
}

pub async fn list(state: &RuntimeState, project: Option<&str>) -> Result<Vec<Worker>> {
    if let Some(p) = project {
        projects::id_for_slug(&state.db, p).await?;
    }
    let rows = list_rows(
        &state.db,
        "($1::text IS NULL OR p.slug = $1) AND ($2::text IS NULL OR true)",
        project,
        None,
    )
    .await?;
    Ok(rows.into_iter().map(|r| to_api(state, r)).collect())
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    number: i32,
    sha256: String,
    size_bytes: i64,
    exports: Vec<String>,
    message: String,
    deployed_by: String,
    created_at: OffsetDateTime,
}

pub async fn get(state: &RuntimeState, slug: &str, name: &str) -> Result<WorkerDetail> {
    let row = list_rows(
        &state.db,
        "p.slug = $1 AND w.name = $2",
        Some(slug),
        Some(name),
    )
    .await?
    .into_iter()
    .next()
    .ok_or_else(|| Error::not_found(format!("{slug} has no worker named {name}")))?;
    let worker = to_api(state, row);
    let rows: Vec<VersionRow> = sqlx::query_as(
        "SELECT number, sha256, size_bytes, exports, message, deployed_by, created_at
           FROM runtime.versions WHERE worker_id = $1 ORDER BY number DESC",
    )
    .bind(worker.id)
    .fetch_all(&state.db)
    .await?;
    let versions = rows
        .into_iter()
        .map(|v| WorkerVersion {
            active: Some(v.number) == worker.active_version,
            number: v.number,
            sha256: v.sha256,
            size_bytes: v.size_bytes,
            exports: v.exports,
            message: v.message,
            deployed_by: v.deployed_by,
            created_at: v.created_at,
        })
        .collect();
    Ok(WorkerDetail { worker, versions })
}

/// Create a worker, or change its settings.
pub async fn put(state: &RuntimeState, slug: &str, name: &str, input: PutWorker) -> Result<Worker> {
    check_name(name)?;
    let project_id = projects::id_for_slug(&state.db, slug).await?;
    if let Some(m) = input.memory_mb
        && !(8..=state.config.max_memory_mb).contains(&m)
    {
        return Err(Error::invalid(format!(
            "memory_mb must be 8-{}",
            state.config.max_memory_mb
        )));
    }
    if let Some(t) = input.timeout_secs
        && !(1..=MAX_TIMEOUT_SECS).contains(&t)
    {
        return Err(Error::invalid(format!(
            "timeout_secs must be 1-{MAX_TIMEOUT_SECS}"
        )));
    }
    if let Some(c) = input.concurrency
        && !(1..=MAX_CONCURRENCY).contains(&c)
    {
        return Err(Error::invalid(format!(
            "concurrency must be 1-{MAX_CONCURRENCY}"
        )));
    }
    if let Some(v) = &input.vars {
        check_vars(v)?;
    }
    let queue = match input.queue.as_deref().map(str::trim) {
        Some("") => Some(None),
        Some(q) => {
            floor_jobs::queues::check_name("queue", q)?;
            Some(Some(q.to_owned()))
        }
        None => None,
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO runtime.workers
             (id, project_id, name, memory_mb, timeout_secs, concurrency, vars, queue, enabled)
         VALUES ($1, $2, $3, coalesce($4, 128), coalesce($5, 30), coalesce($6, 16),
                 coalesce($7, '{}'::jsonb), $8, coalesce($9, true))
         ON CONFLICT (project_id, name) DO UPDATE SET
             memory_mb = coalesce($4, runtime.workers.memory_mb),
             timeout_secs = coalesce($5, runtime.workers.timeout_secs),
             concurrency = coalesce($6, runtime.workers.concurrency),
             vars = coalesce($7, runtime.workers.vars),
             queue = CASE WHEN $10 THEN $8 ELSE runtime.workers.queue END,
             enabled = coalesce($9, runtime.workers.enabled),
             updated_at = now()
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(name)
    .bind(input.memory_mb)
    .bind(input.timeout_secs)
    .bind(input.concurrency)
    .bind(input.vars.map(Json))
    .bind(queue.clone().flatten())
    .bind(input.enabled)
    .bind(queue.is_some())
    .fetch_one(&state.db)
    .await?;
    reload(state, id).await;
    Ok(get(state, slug, name).await?.worker)
}

async fn reload(state: &RuntimeState, id: Uuid) {
    if let Err(e) = state.load(id).await {
        tracing::warn!(worker = %id, error = %e, "worker not loaded");
    }
}

/// Store a new version after checking it compiles and floord can run it; activate it unless
/// told not to. Creates the worker (default settings) on its first deploy.
pub async fn deploy(
    state: &RuntimeState,
    slug: &str,
    name: &str,
    wasm: Vec<u8>,
    message: &str,
    by: &str,
    activate: bool,
) -> Result<WorkerVersion> {
    check_name(name)?;
    let project_id = projects::id_for_slug(&state.db, slug).await?;
    if wasm.len() > MAX_WASM_BYTES {
        return Err(Error::invalid(format!(
            "the component is {} MB; the limit is {} MB",
            wasm.len() / (1024 * 1024),
            MAX_WASM_BYTES / (1024 * 1024)
        )));
    }
    if !wasm.starts_with(b"\0asm") {
        return Err(Error::invalid(
            "that's not WebAssembly; build with cargo build --release --target wasm32-wasip2",
        ));
    }
    let component = state
        .compile(wasm.clone())
        .await
        .map_err(|e| Error::invalid(format!("the component doesn't compile: {e}")))?;
    let (http, jobs) = state
        .exports(&component)
        .map_err(|e| Error::invalid(format!("floord can't run this component: {e}")))?;
    let mut exports = Vec::new();
    if http.is_some() {
        exports.push("http".to_owned());
    }
    if jobs.is_some() {
        exports.push("jobs".to_owned());
    }
    let sha = hex::encode(Sha256::digest(&wasm));
    let size = wasm.len() as i64;

    let mut tx = state.db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO runtime.workers (id, project_id, name) VALUES ($1, $2, $3)
         ON CONFLICT (project_id, name) DO UPDATE SET updated_at = now()
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(name)
    .fetch_one(&mut *tx)
    .await?;
    // Serialise deploys of one worker.
    sqlx::query("SELECT 1 FROM runtime.workers WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let number: i32 = sqlx::query_scalar(
        "SELECT coalesce(max(number), 0) + 1 FROM runtime.versions WHERE worker_id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    let created_at: OffsetDateTime = sqlx::query_scalar(
        "INSERT INTO runtime.versions
             (worker_id, number, wasm, sha256, size_bytes, exports, message, deployed_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING created_at",
    )
    .bind(id)
    .bind(number)
    .bind(&wasm)
    .bind(&sha)
    .bind(size)
    .bind(&exports)
    .bind(message.trim())
    .bind(by)
    .fetch_one(&mut *tx)
    .await?;
    if activate {
        sqlx::query(
            "UPDATE runtime.workers SET active_version = $2, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(number)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "DELETE FROM runtime.versions v USING runtime.workers w
          WHERE v.worker_id = $1 AND w.id = v.worker_id
            AND v.number <= $2 - $3 AND v.number IS DISTINCT FROM w.active_version",
    )
    .bind(id)
    .bind(number)
    .bind(KEEP_VERSIONS as i32)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if activate {
        reload(state, id).await;
    }
    tracing::info!(project = %slug, worker = %name, version = number, %by, activate, "worker deployed");
    Ok(WorkerVersion {
        number,
        sha256: sha,
        size_bytes: size,
        exports,
        message: message.trim().to_owned(),
        deployed_by: by.to_owned(),
        created_at,
        active: activate,
    })
}

/// Make an earlier (or a held-back) version the active one.
pub async fn activate(state: &RuntimeState, slug: &str, name: &str, number: i32) -> Result<Worker> {
    let id = worker_id(&state.db, slug, name).await?;
    let done = sqlx::query(
        "UPDATE runtime.workers SET active_version = $2, updated_at = now()
          WHERE id = $1 AND EXISTS (SELECT 1 FROM runtime.versions WHERE worker_id = $1 AND number = $2)",
    )
    .bind(id)
    .bind(number)
    .execute(&state.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("{name} has no version {number}")));
    }
    state
        .load(id)
        .await
        .map_err(|e| Error::invalid(format!("version {number} can't run: {e}")))?;
    Ok(get(state, slug, name).await?.worker)
}

pub async fn delete(state: &RuntimeState, slug: &str, name: &str) -> Result<()> {
    let id = worker_id(&state.db, slug, name).await?;
    sqlx::query("DELETE FROM runtime.workers WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    state.unload(id);
    Ok(())
}

#[derive(sqlx::FromRow)]
struct InvocationRow {
    id: Uuid,
    version: i32,
    trigger: String,
    outcome: String,
    status: Option<i32>,
    duration_ms: i64,
    error: Option<String>,
    detail: String,
    started_at: OffsetDateTime,
}

pub async fn invocations(
    state: &RuntimeState,
    slug: &str,
    name: &str,
    outcome: Option<&str>,
    limit: i64,
) -> Result<Vec<WorkerInvocation>> {
    let id = worker_id(&state.db, slug, name).await?;
    let rows: Vec<InvocationRow> = sqlx::query_as(
        "SELECT id, version, trigger, outcome, status, duration_ms, error, detail, started_at
           FROM runtime.invocations
          WHERE worker_id = $1 AND ($2::text IS NULL OR outcome = $2
                OR ($2 = 'failed' AND outcome <> 'ok'))
          ORDER BY started_at DESC LIMIT $3",
    )
    .bind(id)
    .bind(outcome)
    .bind(limit.clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| WorkerInvocation {
            id: r.id,
            version: r.version,
            trigger: r.trigger,
            outcome: r.outcome,
            status: r.status,
            duration_ms: r.duration_ms,
            error: r.error,
            detail: r.detail,
            started_at: r.started_at,
        })
        .collect())
}

/// Log lines, newest first.
pub async fn logs(
    state: &RuntimeState,
    slug: &str,
    name: &str,
    invocation: Option<Uuid>,
    limit: i64,
) -> Result<Vec<WorkerLog>> {
    let id = worker_id(&state.db, slug, name).await?;
    let rows: Vec<(OffsetDateTime, String, String, Uuid)> = sqlx::query_as(
        "SELECT at, level, message, invocation_id FROM runtime.logs
          WHERE worker_id = $1 AND ($2::uuid IS NULL OR invocation_id = $2)
          ORDER BY id DESC LIMIT $3",
    )
    .bind(id)
    .bind(invocation)
    .bind(limit.clamp(1, 1000))
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(at, level, message, invocation_id)| WorkerLog {
            at,
            level,
            message,
            invocation_id,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_vars() {
        assert!(check_name("fault-alerts").is_ok());
        for bad in ["", "Fault", "1x", "a_b", "a.b"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        let mut v = BTreeMap::new();
        v.insert("API_URL".to_owned(), "x".to_owned());
        assert!(check_vars(&v).is_ok());
        v.insert("lower".to_owned(), "x".to_owned());
        assert!(check_vars(&v).is_err());
    }
}
