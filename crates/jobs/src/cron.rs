//! Cron: each entry enqueues a job into one of its project's queues at every scheduled time,
//! read in the entry's time zone, or the project's when the entry names none. A run missed while floord was down happens once on restart;
//! older misses are skipped.

use std::str::FromStr;

use croner::Cron;
use floor::api::{CronEntry, CronOverview, Enqueue, Enqueued, PutCron};
use floor_core::{Error, Result, projects, validate};
use jiff::tz::TimeZone;
use sqlx::PgConnection;
use sqlx::types::Json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::queues::{self, check_enqueue, check_name};
use crate::{JobsState, platform};

pub fn parse(schedule: &str) -> Result<Cron> {
    Cron::from_str(schedule.trim()).map_err(|e| {
        Error::invalid(format!(
            "schedule {schedule:?} isn't a cron expression ({e}); use five fields like '*/5 * * * *' or '15 2 * * *', or @hourly / @daily"
        ))
    })
}

fn zone(name: &str) -> Result<TimeZone> {
    TimeZone::get(name).map_err(|_| validate::unknown_zone(name))
}

/// Whether `name` is a time zone cron knows (IANA names).
pub fn check_timezone(name: &str) -> Result<()> {
    zone(name).map(|_| ())
}

/// The first scheduled time strictly after `after`.
pub fn next_after(cron: &Cron, tz: &TimeZone, after: OffsetDateTime) -> Result<OffsetDateTime> {
    let ts = jiff::Timestamp::from_second(after.unix_timestamp())
        .map_err(|e| Error::Internal(e.into()))?;
    let next = cron
        .find_next_occurrence(&ts.to_zoned(tz.clone()), false)
        .map_err(|e| Error::invalid(format!("the schedule never runs: {e}")))?;
    OffsetDateTime::from_unix_timestamp(next.timestamp().as_second())
        .map_err(|e| Error::Internal(e.into()))
}

#[derive(sqlx::FromRow)]
struct Row {
    project: String,
    name: String,
    schedule: String,
    timezone: String,
    follows_project: bool,
    queue: String,
    payload: Json<serde_json::Value>,
    enabled: bool,
    next_run_at: Option<OffsetDateTime>,
    last_run_at: Option<OffsetDateTime>,
    last_job_state: Option<String>,
    last_job_error: Option<String>,
}

impl From<Row> for CronEntry {
    fn from(r: Row) -> Self {
        Self {
            project: r.project,
            name: r.name,
            schedule: r.schedule,
            timezone: r.timezone,
            follows_project: r.follows_project,
            queue: r.queue,
            payload: r.payload.0,
            enabled: r.enabled,
            next_run_at: r.next_run_at,
            last_run_at: r.last_run_at,
            last_job_state: r.last_job_state.as_deref().map(queues::parse_state),
            last_job_error: r.last_job_error,
        }
    }
}

macro_rules! select_cron {
    ($tail:literal) => {
        concat!(
            "SELECT p.slug AS project, c.name, c.schedule,
                    CASE WHEN c.follows_project THEN p.timezone ELSE c.timezone END AS timezone,
                    c.follows_project, c.queue, c.payload, c.enabled, c.next_run_at,
                    c.last_run_at, j.state AS last_job_state,
                    j.last_error AS last_job_error
             FROM jobs.cron c JOIN core.projects p ON p.id = c.project_id
             LEFT JOIN jobs.jobs j ON j.id = c.last_job_id ",
            $tail
        )
    };
}

pub async fn list(s: &JobsState, slug: Option<&str>) -> Result<Vec<CronEntry>> {
    if let Some(slug) = slug {
        projects::id_for_slug(&s.db, slug).await?;
    }
    let rows: Vec<Row> = sqlx::query_as(select_cron!(
        "WHERE ($1::text IS NULL OR p.slug = $1) ORDER BY p.slug, c.name"
    ))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Every project's entries plus Floor's own tasks.
pub async fn overview(s: &JobsState) -> Result<CronOverview> {
    Ok(CronOverview {
        entries: list(s, None).await?,
        platform: platform::list(&s.db).await?,
    })
}

pub async fn get(s: &JobsState, slug: &str, name: &str) -> Result<CronEntry> {
    let row: Option<Row> = sqlx::query_as(select_cron!("WHERE p.slug = $1 AND c.name = $2"))
        .bind(slug)
        .bind(name)
        .fetch_optional(&s.db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("no cron entry {name:?} in this project")))
}

/// Create or replace an entry; its next run is computed from now. Putting the same schedule again
/// keeps the run it has coming, even one that's due this moment: a backend puts its entries at
/// each deploy, and a run that falls during one must still happen.
pub async fn put(s: &JobsState, slug: &str, name: &str, input: PutCron) -> Result<CronEntry> {
    check_name("cron entry", name)?;
    let cron = parse(&input.schedule)?;
    let project = projects::get(&s.db, slug).await?;
    let tz_name = match &input.timezone {
        Some(name) => validate::timezone(name)?,
        None => project.timezone,
    };
    let tz = zone(&tz_name)?;
    check_enqueue(
        &input.queue,
        &Enqueue {
            payload: input.payload.clone(),
            ..Enqueue::default()
        },
    )?;
    let next = if input.enabled {
        Some(next_after(&cron, &tz, OffsetDateTime::now_utc())?)
    } else {
        None
    };
    sqlx::query(
        "INSERT INTO jobs.cron (project_id, name, schedule, timezone, follows_project, queue,
                                payload, enabled, next_run_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (project_id, name) DO UPDATE SET
            schedule = EXCLUDED.schedule, timezone = EXCLUDED.timezone,
            follows_project = EXCLUDED.follows_project, queue = EXCLUDED.queue,
            payload = EXCLUDED.payload, enabled = EXCLUDED.enabled,
            next_run_at = CASE
                WHEN jobs.cron.schedule = EXCLUDED.schedule
                 AND jobs.cron.timezone = EXCLUDED.timezone
                 AND jobs.cron.enabled AND EXCLUDED.enabled
                THEN coalesce(jobs.cron.next_run_at, EXCLUDED.next_run_at)
                ELSE EXCLUDED.next_run_at END,
            updated_at = now()",
    )
    .bind(project.id)
    .bind(name)
    .bind(input.schedule.trim())
    .bind(&tz_name)
    .bind(input.timezone.is_none())
    .bind(&input.queue)
    .bind(Json(&input.payload))
    .bind(input.enabled)
    .bind(next)
    .execute(&s.db)
    .await?;
    get(s, slug, name).await
}

pub async fn delete(s: &JobsState, slug: &str, name: &str) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM jobs.cron c USING core.projects p
         WHERE p.id = c.project_id AND p.slug = $1 AND c.name = $2",
    )
    .bind(slug)
    .bind(name)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!(
            "no cron entry {name:?} in this project"
        )));
    }
    Ok(())
}

/// Enqueue the entry's job now, without changing its schedule.
pub async fn run_now(s: &JobsState, slug: &str, name: &str) -> Result<Enqueued> {
    let entry = get(s, slug, name).await?;
    let enqueued = queues::enqueue_from(
        s,
        slug,
        &entry.queue,
        Enqueue {
            payload: entry.payload,
            ..Enqueue::default()
        },
        &format!("cron:{name} (run now)"),
    )
    .await?;
    sqlx::query(
        "UPDATE jobs.cron c SET last_run_at = now(), last_job_id = $3
         FROM core.projects p WHERE p.id = c.project_id AND p.slug = $1 AND c.name = $2",
    )
    .bind(slug)
    .bind(name)
    .bind(enqueued.job.id)
    .execute(&s.db)
    .await?;
    Ok(enqueued)
}

#[derive(sqlx::FromRow)]
struct Due {
    project_id: Uuid,
    name: String,
    schedule: String,
    timezone: String,
    queue: String,
    payload: Json<serde_json::Value>,
    next_run_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
struct Moved {
    project_id: Uuid,
    name: String,
    schedule: String,
    timezone: String,
}

/// Entries read in their project's zone, once that zone has changed: their next run moves with
/// it. (Kept here, not in the change of the project, so every way to change one is covered.)
async fn follow_projects(tx: &mut PgConnection) -> Result<()> {
    let moved: Vec<Moved> = sqlx::query_as(
        "SELECT c.project_id, c.name, c.schedule, p.timezone
         FROM jobs.cron c JOIN core.projects p ON p.id = c.project_id
         WHERE c.follows_project AND c.timezone <> p.timezone
         FOR UPDATE OF c SKIP LOCKED",
    )
    .fetch_all(&mut *tx)
    .await?;
    let now = OffsetDateTime::now_utc();
    for m in moved {
        let next = parse(&m.schedule)
            .and_then(|c| next_after(&c, &zone(&m.timezone)?, now))
            .ok();
        sqlx::query(
            "UPDATE jobs.cron SET timezone = $3, updated_at = now(),
                    next_run_at = CASE WHEN enabled THEN $4 END
             WHERE project_id = $1 AND name = $2",
        )
        .bind(m.project_id)
        .bind(&m.name)
        .bind(&m.timezone)
        .bind(next)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Enqueue every entry whose time has come; returns how many ran.
pub async fn run_due(s: &JobsState) -> Result<usize> {
    let mut tx = s.db.begin().await?;
    follow_projects(&mut tx).await?;
    let due: Vec<Due> = sqlx::query_as(
        "SELECT project_id, name, schedule, timezone, queue, payload, next_run_at
         FROM jobs.cron WHERE enabled AND next_run_at <= now()
         ORDER BY next_run_at LIMIT 100
         FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut *tx)
    .await?;
    let now = OffsetDateTime::now_utc();
    for d in &due {
        let mut payload = d.payload.0.clone();
        // A backend's own entry (`floor.<name>`): its handler is told which run this is.
        if d.name.starts_with("floor.")
            && let Ok(due) = d.next_run_at.format(&Rfc3339)
        {
            if payload.is_null() {
                payload = serde_json::json!({});
            }
            if let Some(p) = payload.as_object_mut() {
                p.insert("scheduled_at".into(), due.into());
            }
        }
        // One job per scheduled time, even if two floord instances get here.
        let job = Enqueue {
            payload,
            dedupe_key: Some(format!(
                "cron:{}:{}",
                d.name,
                d.next_run_at.unix_timestamp()
            )),
            ..Enqueue::default()
        };
        let id = queues::insert(
            &mut *tx,
            d.project_id,
            &d.queue,
            &job,
            &format!("cron:{}", d.name),
        )
        .await?;
        // A broken schedule (it parsed when saved, so only a tzdata change) pauses the entry.
        let next = parse(&d.schedule)
            .and_then(|c| next_after(&c, &zone(&d.timezone)?, now))
            .ok();
        sqlx::query(
            "UPDATE jobs.cron SET last_run_at = now(), last_job_id = coalesce($3, last_job_id),
                    next_run_at = $4, enabled = $4 IS NOT NULL
             WHERE project_id = $1 AND name = $2",
        )
        .bind(d.project_id)
        .bind(&d.name)
        .bind(id)
        .bind(next)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(due.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_runs_follow_the_time_zone() {
        let cron = parse("15 2 * * *").unwrap();
        let pkt = zone("Asia/Karachi").unwrap();
        // 2026-11-06 00:00 UTC is 05:00 in Karachi, so 02:15 PKT next is the 7th, 21:15 UTC on the 6th.
        let after = OffsetDateTime::from_unix_timestamp(1_793_923_200).unwrap();
        let next = next_after(&cron, &pkt, after).unwrap();
        assert_eq!(
            next.unix_timestamp() - after.unix_timestamp(),
            21 * 3600 + 15 * 60
        );
        assert!(parse("@hourly").is_ok());
        assert!(parse("every five minutes").is_err());
        assert!(zone("Mars/Olympus").is_err());
    }
}
