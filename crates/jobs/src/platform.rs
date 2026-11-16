//! A log of Floor's own background tasks, shown next to cron entries in the console.

use std::future::Future;
use std::time::Instant;

use floor::api::PlatformTask;
use floor_core::Result;
use sqlx::PgPool;
use time::OffsetDateTime;

/// Run one pass of a background task and record how it went. The task returns an optional
/// note (what it did); errors are logged and recorded, never propagated.
pub async fn run<F>(db: &PgPool, name: &str, every: &str, task: F)
where
    F: Future<Output = Result<Option<String>>>,
{
    let started = OffsetDateTime::now_utc();
    let clock = Instant::now();
    let outcome = task.await;
    let ms = i64::try_from(clock.elapsed().as_millis()).unwrap_or(i64::MAX);
    let (ok, note) = match outcome {
        Ok(note) => (true, note),
        Err(e) => {
            tracing::warn!(task = %name, error = %e, "platform task failed");
            let why = match e {
                floor_core::Error::Internal(err) => format!("{err:#}"),
                other => other.to_string(),
            };
            (false, Some(why))
        }
    };
    let saved = sqlx::query(
        "INSERT INTO jobs.platform_tasks
            (name, every, last_started_at, last_finished_at, last_duration_ms, ok, note)
         VALUES ($1, $2, $3, now(), $4, $5, $6)
         ON CONFLICT (name) DO UPDATE SET
            every = EXCLUDED.every, last_started_at = EXCLUDED.last_started_at,
            last_finished_at = now(), last_duration_ms = EXCLUDED.last_duration_ms,
            ok = EXCLUDED.ok,
            -- Keep the last useful note when a pass had nothing to say.
            note = CASE WHEN EXCLUDED.ok AND EXCLUDED.note IS NULL AND platform_tasks.ok
                        THEN platform_tasks.note ELSE EXCLUDED.note END",
    )
    .bind(name)
    .bind(every)
    .bind(started)
    .bind(ms)
    .bind(ok)
    .bind(note)
    .execute(db)
    .await;
    if let Err(e) = saved {
        tracing::warn!(task = %name, error = %e, "recording platform task failed");
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    every: String,
    last_finished_at: Option<OffsetDateTime>,
    last_duration_ms: Option<i64>,
    ok: Option<bool>,
    note: Option<String>,
}

pub async fn list(db: &PgPool) -> Result<Vec<PlatformTask>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT name, every, last_finished_at, last_duration_ms, ok, note
         FROM jobs.platform_tasks ORDER BY name",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| PlatformTask {
            name: r.name,
            every: r.every,
            last_finished_at: r.last_finished_at,
            last_duration_ms: r.last_duration_ms,
            ok: r.ok,
            note: r.note,
        })
        .collect())
}
