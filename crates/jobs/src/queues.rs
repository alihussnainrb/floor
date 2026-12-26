//! Job queues: enqueue, claim with a lease, complete, fail with backoff, retry, inspect.

use std::time::Duration;

use floor::api::{Claim, ClaimedJob, Enqueue, Enqueued, FailJob, Job, JobState, Lease, QueueStats};
use floor_core::{Error, Result, projects};
use sqlx::types::Json;
use sqlx::{PgExecutor, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::JobsState;

const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
const DEFAULT_ATTEMPTS: i32 = 5;
const MAX_WAIT_SECS: u32 = 20;
const KEEP_DONE_DAYS: i32 = 7;
const KEEP_FAILED_DAYS: i32 = 30;

/// Lowercase letters, digits, `.`, `_`, `-`; 1-64 chars (e.g. `schedules`, `notify.sms`).
pub fn check_name(what: &str, s: &str) -> Result<()> {
    let ok = (1..=64).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "{what} {s:?} must be 1-64 chars of a-z, 0-9, '.', '_' and '-'"
        )))
    }
}

pub(crate) fn parse_state(s: &str) -> JobState {
    match s {
        "running" => JobState::Running,
        "done" => JobState::Done,
        "failed" => JobState::Failed,
        _ => JobState::Waiting,
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: String,
    queue: String,
    state: String,
    payload: Json<serde_json::Value>,
    attempts: i32,
    max_attempts: i32,
    run_at: OffsetDateTime,
    lease_until: Option<OffsetDateTime>,
    last_error: Option<String>,
    dedupe_key: Option<String>,
    source: String,
    created_at: OffsetDateTime,
    finished_at: Option<OffsetDateTime>,
}

impl From<Row> for Job {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            project: r.project,
            queue: r.queue,
            state: parse_state(&r.state),
            payload: r.payload.0,
            attempts: r.attempts,
            max_attempts: r.max_attempts,
            run_at: r.run_at,
            lease_until: r.lease_until,
            last_error: r.last_error,
            dedupe_key: r.dedupe_key,
            source: r.source,
            created_at: r.created_at,
            finished_at: r.finished_at,
        }
    }
}

macro_rules! select_jobs {
    ($tail:literal) => {
        concat!(
            "SELECT j.id, p.slug AS project, j.queue, j.state, j.payload, j.attempts,
                    j.max_attempts, j.run_at, j.lease_until, j.last_error, j.dedupe_key, j.source,
                    j.created_at, j.finished_at
             FROM jobs.jobs j JOIN core.projects p ON p.id = j.project_id ",
            $tail
        )
    };
}

async fn job(db: &PgPool, slug: &str, id: Uuid) -> Result<Job> {
    let row: Option<Row> = sqlx::query_as(select_jobs!("WHERE p.slug = $1 AND j.id = $2"))
        .bind(slug)
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("no such job in this project"))
}

pub async fn get(s: &JobsState, slug: &str, id: Uuid) -> Result<Job> {
    job(&s.db, slug, id).await
}

/// Jobs a project may have waiting at once.
pub const MAX_WAITING: i64 = 100_000;

/// Add a job; used by the API and by cron (inside its transaction).
pub(crate) async fn insert<'c>(
    e: impl PgExecutor<'c>,
    project_id: Uuid,
    queue: &str,
    input: &Enqueue,
    source: &str,
) -> Result<Option<Uuid>> {
    let id = Uuid::now_v7();
    let delay = input.delay_secs.unwrap_or(0);
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO jobs.jobs (id, project_id, queue, state, payload, max_attempts, run_at,
                                dedupe_key, source)
         VALUES ($1, $2, $3, 'waiting', $4, $5, now() + make_interval(secs => $6), $7, $8)
         ON CONFLICT (project_id, queue, dedupe_key)
            WHERE dedupe_key IS NOT NULL AND state IN ('waiting', 'running')
         DO NOTHING
         RETURNING id",
    )
    .bind(id)
    .bind(project_id)
    .bind(queue)
    .bind(Json(&input.payload))
    .bind(input.max_attempts.unwrap_or(DEFAULT_ATTEMPTS))
    .bind(delay as f64)
    .bind(input.dedupe_key.as_deref())
    .bind(source)
    .fetch_optional(e)
    .await?;
    Ok(inserted)
}

pub(crate) fn check_enqueue(queue: &str, input: &Enqueue) -> Result<()> {
    check_name("queue", queue)?;
    if input.max_attempts.is_some_and(|n| !(1..=50).contains(&n)) {
        return Err(Error::invalid("max_attempts must be 1-50"));
    }
    if input.delay_secs.is_some_and(|d| d > 365 * 24 * 3600) {
        return Err(Error::invalid("delay_secs is at most a year"));
    }
    if input
        .dedupe_key
        .as_ref()
        .is_some_and(|k| k.is_empty() || k.len() > 200)
    {
        return Err(Error::invalid("dedupe_key must be 1-200 bytes"));
    }
    if serde_json::to_vec(&input.payload).map_or(0, |v| v.len()) > MAX_PAYLOAD_BYTES {
        return Err(Error::invalid(
            "payload is larger than 256 KiB; put big data in KV or blob storage and pass its key",
        ));
    }
    Ok(())
}

pub async fn enqueue(s: &JobsState, slug: &str, queue: &str, input: Enqueue) -> Result<Enqueued> {
    enqueue_from(s, slug, queue, input, "api").await
}

pub(crate) async fn enqueue_from(
    s: &JobsState,
    slug: &str,
    queue: &str,
    input: Enqueue,
    source: &str,
) -> Result<Enqueued> {
    check_enqueue(queue, &input)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    // A cap on waiting jobs, so a runaway producer can't fill Floor's database. The count is
    // taken again every 2 s (and whenever the project nears the cap); in between, what this
    // floord enqueued is added to it. Counting stops at the cap.
    let cached = s
        .waiting
        .lock()
        .expect("waiting lock")
        .get(&project_id)
        .copied()
        .filter(|(n, at)| {
            at.elapsed() < std::time::Duration::from_secs(2) && n + 1 < MAX_WAITING * 9 / 10
        })
        .map(|(n, _)| n);
    let waiting = match cached {
        Some(n) => n,
        None => {
            let n: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM (SELECT 1 FROM jobs.jobs
                                         WHERE project_id = $1 AND state = 'waiting' LIMIT $2) w",
            )
            .bind(project_id)
            .bind(MAX_WAITING)
            .fetch_one(&s.db)
            .await?;
            s.waiting
                .lock()
                .expect("waiting lock")
                .insert(project_id, (n, std::time::Instant::now()));
            n
        }
    };
    if waiting >= MAX_WAITING {
        return Err(Error::conflict(format!(
            "this project already has {MAX_WAITING} jobs waiting; let workers catch up first"
        )));
    }
    match insert(&s.db, project_id, queue, &input, source).await? {
        Some(id) => {
            if let Some(e) = s.waiting.lock().expect("waiting lock").get_mut(&project_id) {
                e.0 += 1;
            }
            s.wake();
            Ok(Enqueued {
                job: job(&s.db, slug, id).await?,
                created: true,
            })
        }
        None => {
            let existing: Option<Row> = sqlx::query_as(select_jobs!(
                "WHERE p.slug = $1 AND j.queue = $2 AND j.dedupe_key = $3
                   AND j.state IN ('waiting', 'running')"
            ))
            .bind(slug)
            .bind(queue)
            .bind(input.dedupe_key.as_deref())
            .fetch_optional(&s.db)
            .await?;
            let job = existing.ok_or_else(|| {
                Error::conflict("the matching job finished just now; enqueue again")
            })?;
            Ok(Enqueued {
                job: job.into(),
                created: false,
            })
        }
    }
}

#[derive(sqlx::FromRow)]
struct ClaimRow {
    id: Uuid,
    queue: String,
    payload: Json<serde_json::Value>,
    attempts: i32,
    max_attempts: i32,
    lease_token: Uuid,
    lease_until: OffsetDateTime,
    run_at: OffsetDateTime,
}

async fn claim_once(
    s: &JobsState,
    project_id: Uuid,
    queue: &str,
    limit: i64,
    lease: u32,
) -> Result<Vec<ClaimedJob>> {
    let rows: Vec<ClaimRow> = sqlx::query_as(
        "WITH next AS (
            SELECT id FROM jobs.jobs
            WHERE project_id = $1 AND queue = $2 AND state = 'waiting' AND run_at <= now()
            ORDER BY run_at, id
            LIMIT $3
            FOR UPDATE SKIP LOCKED
         )
         UPDATE jobs.jobs j SET state = 'running', attempts = j.attempts + 1,
                lease_token = gen_random_uuid(),
                lease_until = now() + make_interval(secs => $4),
                started_at = now()
         FROM next WHERE j.id = next.id
         RETURNING j.id, j.queue, j.payload, j.attempts, j.max_attempts, j.lease_token,
                   j.lease_until, j.run_at",
    )
    .bind(project_id)
    .bind(queue)
    .bind(limit)
    .bind(f64::from(lease))
    .fetch_all(&s.db)
    .await?;
    let mut jobs: Vec<ClaimedJob> = rows
        .into_iter()
        .map(|r| ClaimedJob {
            id: r.id,
            queue: r.queue,
            payload: r.payload.0,
            attempt: r.attempts,
            max_attempts: r.max_attempts,
            lease_token: r.lease_token,
            lease_until: r.lease_until,
            run_at: Some(r.run_at),
        })
        .collect();
    jobs.sort_by_key(|j| j.id);
    Ok(jobs)
}

/// Take up to `limit` ready jobs, waiting up to `wait_secs` for one to arrive.
pub async fn claim(
    s: &JobsState,
    slug: &str,
    queue: &str,
    input: Claim,
) -> Result<Vec<ClaimedJob>> {
    check_name("queue", queue)?;
    let limit = input.limit.unwrap_or(1);
    let lease = input.lease_secs.unwrap_or(60);
    let wait = input.wait_secs.unwrap_or(0);
    if !(1..=100).contains(&limit) {
        return Err(Error::invalid("limit must be 1-100"));
    }
    if !(5..=3600).contains(&lease) {
        return Err(Error::invalid("lease_secs must be 5-3600"));
    }
    if wait > MAX_WAIT_SECS {
        return Err(Error::invalid(format!(
            "wait_secs must be 0-{MAX_WAIT_SECS}"
        )));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(u64::from(wait));
    loop {
        // Register interest before looking, so a job enqueued in between still wakes us.
        let notified = s.ready.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let jobs = claim_once(s, project_id, queue, i64::from(limit), lease).await?;
        let now = tokio::time::Instant::now();
        if !jobs.is_empty() || now >= deadline {
            return Ok(jobs);
        }
        // Scheduled jobs and other floord instances don't notify; poll every 2 s as well.
        let nap = (deadline - now).min(Duration::from_secs(2));
        tokio::select! {
            () = notified => {}
            () = tokio::time::sleep(nap) => {}
        }
    }
}

fn check_lease(lease: Option<u32>) -> Result<u32> {
    let l = lease.unwrap_or(60);
    if (5..=3600).contains(&l) {
        Ok(l)
    } else {
        Err(Error::invalid("lease_secs must be 5-3600"))
    }
}

/// Explain why a lease-bound call didn't match a running job.
async fn lease_problem(s: &JobsState, slug: &str, id: Uuid) -> Error {
    match job(&s.db, slug, id).await {
        Err(e) => e,
        Ok(j) if j.state == JobState::Running => Error::conflict(
            "this lease is no longer valid: the job was claimed again after the lease ran out",
        ),
        Ok(j) => Error::conflict(format!(
            "the job is {:?} now, not running; its lease ran out or it was already finished",
            j.state
        )),
    }
}

pub async fn complete(s: &JobsState, slug: &str, id: Uuid, lease: Lease) -> Result<Job> {
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET state = 'done', finished_at = now(), lease_token = NULL,
                lease_until = NULL, last_error = NULL
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'running'
           AND j.lease_token = $3",
    )
    .bind(slug)
    .bind(id)
    .bind(lease.lease_token)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(lease_problem(s, slug, id).await);
    }
    job(&s.db, slug, id).await
}

pub async fn fail(s: &JobsState, slug: &str, id: Uuid, input: FailJob) -> Result<Job> {
    let error: String = input.error.chars().take(2000).collect();
    if input.retry_in_secs.is_some_and(|r| r > 7 * 24 * 3600) {
        return Err(Error::invalid("retry_in_secs is at most 7 days"));
    }
    // Retry with backoff (10 s, 20 s, 40 s … capped at an hour, ±20 %) until out of attempts.
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET
            state = CASE WHEN j.attempts >= j.max_attempts THEN 'failed' ELSE 'waiting' END,
            finished_at = CASE WHEN j.attempts >= j.max_attempts THEN now() END,
            run_at = now() + make_interval(secs => coalesce($4,
                least(3600, 10 * power(2, j.attempts - 1)) * (0.8 + random() * 0.4))),
            last_error = $5, lease_token = NULL, lease_until = NULL
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'running'
           AND j.lease_token = $3",
    )
    .bind(slug)
    .bind(id)
    .bind(input.lease_token)
    .bind(input.retry_in_secs.map(|r| r as f64))
    .bind(&error)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(lease_problem(s, slug, id).await);
    }
    job(&s.db, slug, id).await
}

/// Fail a claimed job for good, whatever attempts it has left: its handler refused it, and would
/// again. It can still be retried by hand.
pub async fn reject(s: &JobsState, slug: &str, id: Uuid, lease: Uuid, why: &str) -> Result<()> {
    let why: String = why.chars().take(2000).collect();
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET state = 'failed', finished_at = now(), last_error = $4,
                lease_token = NULL, lease_until = NULL
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'running'
           AND j.lease_token = $3",
    )
    .bind(slug)
    .bind(id)
    .bind(lease)
    .bind(why)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(lease_problem(s, slug, id).await);
    }
    Ok(())
}

/// Hand a claimed job back as if it hadn't been claimed (nothing could run it): the attempt isn't
/// counted, and it may be claimed again after `after`.
pub async fn release(
    s: &JobsState,
    slug: &str,
    id: Uuid,
    lease: Uuid,
    after: Duration,
    why: &str,
) -> Result<()> {
    let why: String = why.chars().take(2000).collect();
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET state = 'waiting', attempts = greatest(j.attempts - 1, 0),
                run_at = now() + make_interval(secs => $4), last_error = $5,
                lease_token = NULL, lease_until = NULL
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'running'
           AND j.lease_token = $3",
    )
    .bind(slug)
    .bind(id)
    .bind(lease)
    .bind(after.as_secs_f64())
    .bind(why)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(lease_problem(s, slug, id).await);
    }
    Ok(())
}

/// More time for a long job (a heartbeat).
pub async fn extend(s: &JobsState, slug: &str, id: Uuid, lease: Lease) -> Result<Job> {
    let secs = check_lease(lease.lease_secs)?;
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET lease_until = now() + make_interval(secs => $4)
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'running'
           AND j.lease_token = $3",
    )
    .bind(slug)
    .bind(id)
    .bind(lease.lease_token)
    .bind(f64::from(secs))
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(lease_problem(s, slug, id).await);
    }
    job(&s.db, slug, id).await
}

/// Put a failed job back in the queue with a fresh set of attempts.
pub async fn retry(s: &JobsState, slug: &str, id: Uuid) -> Result<Job> {
    let done = sqlx::query(
        "UPDATE jobs.jobs j SET state = 'waiting', attempts = 0, run_at = now(),
                finished_at = NULL
         FROM core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2 AND j.state = 'failed'",
    )
    .bind(slug)
    .bind(id)
    .execute(&s.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.code().as_deref() == Some("23505") => Error::conflict(
            "a job with the same dedupe_key is waiting or running; retry this one after it finishes",
        ),
        _ => Error::from(e),
    })?;
    if done.rows_affected() == 0 {
        let j = job(&s.db, slug, id).await?;
        return Err(Error::conflict(format!(
            "only failed jobs can be retried; this one is {:?}",
            j.state
        )));
    }
    s.wake();
    job(&s.db, slug, id).await
}

pub async fn delete(s: &JobsState, slug: &str, id: Uuid) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM jobs.jobs j USING core.projects p
         WHERE p.id = j.project_id AND p.slug = $1 AND j.id = $2",
    )
    .bind(slug)
    .bind(id)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such job in this project"));
    }
    Ok(())
}

pub async fn list(
    s: &JobsState,
    slug: &str,
    queue: &str,
    state: Option<&str>,
    limit: Option<i64>,
) -> Result<Vec<Job>> {
    check_name("queue", queue)?;
    if let Some(st) = state
        && !matches!(st, "waiting" | "running" | "done" | "failed")
    {
        return Err(Error::invalid(
            "state must be waiting, running, done or failed",
        ));
    }
    projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<Row> = sqlx::query_as(select_jobs!(
        "WHERE p.slug = $1 AND j.queue = $2 AND ($3::text IS NULL OR j.state = $3)
         ORDER BY coalesce(j.finished_at, j.run_at) DESC, j.id DESC LIMIT $4"
    ))
    .bind(slug)
    .bind(queue)
    .bind(state)
    .bind(limit.unwrap_or(50).clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

#[derive(sqlx::FromRow)]
struct StatsRow {
    project: String,
    queue: String,
    waiting: i64,
    scheduled: i64,
    running: i64,
    oldest: Option<i64>,
    done_24h: i64,
    failed: i64,
}

/// Every queue with jobs, optionally for one project.
pub async fn stats(s: &JobsState, slug: Option<&str>) -> Result<Vec<QueueStats>> {
    let rows: Vec<StatsRow> = sqlx::query_as(
        "SELECT p.slug AS project, j.queue,
                count(*) FILTER (WHERE j.state = 'waiting' AND j.run_at <= now()) AS waiting,
                count(*) FILTER (WHERE j.state = 'waiting' AND j.run_at > now()) AS scheduled,
                count(*) FILTER (WHERE j.state = 'running') AS running,
                extract(epoch FROM now() - min(j.run_at)
                    FILTER (WHERE j.state = 'waiting' AND j.run_at <= now()))::bigint AS oldest,
                count(*) FILTER (WHERE j.state = 'done'
                                   AND j.finished_at > now() - interval '24 hours') AS done_24h,
                count(*) FILTER (WHERE j.state = 'failed') AS failed
         FROM jobs.jobs j JOIN core.projects p ON p.id = j.project_id
         WHERE ($1::text IS NULL OR p.slug = $1)
         GROUP BY p.slug, j.queue ORDER BY p.slug, j.queue",
    )
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| QueueStats {
            project: r.project,
            queue: r.queue,
            waiting: r.waiting,
            scheduled: r.scheduled,
            running: r.running,
            oldest_waiting_secs: r.oldest,
            done_24h: r.done_24h,
            failed: r.failed,
        })
        .collect())
}

/// Jobs whose worker went quiet go back to the queue (or fail on their last attempt).
pub async fn expire_leases(s: &JobsState) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE jobs.jobs SET
            state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'waiting' END,
            finished_at = CASE WHEN attempts >= max_attempts THEN now() END,
            run_at = now(),
            last_error = 'lease ran out: the worker stopped, or took longer than its lease without extending it',
            lease_token = NULL, lease_until = NULL
         WHERE state = 'running' AND lease_until < now()",
    )
    .execute(&s.db)
    .await?;
    Ok(done.rows_affected())
}

/// Done jobs are kept 7 days and failed ones 30.
pub async fn remove_old(s: &JobsState) -> Result<u64> {
    let done = sqlx::query(
        "DELETE FROM jobs.jobs
         WHERE (state = 'done' AND finished_at < now() - make_interval(days => $1))
            OR (state = 'failed' AND finished_at < now() - make_interval(days => $2))",
    )
    .bind(KEEP_DONE_DAYS)
    .bind(KEEP_FAILED_DAYS)
    .execute(&s.db)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::check_name;

    #[test]
    fn names() {
        for ok in ["schedules", "notify.sms", "ota_rollout", "a", "2fa-codes"] {
            assert!(check_name("queue", ok).is_ok(), "{ok}");
        }
        for bad in ["", "Upper", "-x", "a b", "a/b", &"q".repeat(65)] {
            assert!(check_name("queue", bad).is_err(), "{bad}");
        }
    }
}
