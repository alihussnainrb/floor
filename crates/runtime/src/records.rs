//! Invocations and log lines, written to Postgres in batches (every second) and to floord's log
//! (target `floor_runtime::worker`), kept 7 days.

use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use uuid::Uuid;

const KEEP_DAYS: i32 = 7;
const BATCH: usize = 500;

pub(crate) struct Record {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub project: String,
    pub worker: String,
    pub version: i32,
    pub trigger: &'static str,
    pub outcome: &'static str,
    pub status: Option<i32>,
    pub duration_ms: i64,
    pub error: Option<String>,
    pub detail: String,
    pub started_at: OffsetDateTime,
    pub logs: Vec<(OffsetDateTime, &'static str, String)>,
}

impl Record {
    /// Log it and count it now; Postgres gets it with the next batch.
    pub fn emit(self, sink: &mpsc::UnboundedSender<Record>) {
        for (_, level, message) in &self.logs {
            match *level {
                "error" => {
                    tracing::error!(target: "floor_runtime::worker", project = %self.project, worker = %self.worker, invocation = %self.id, "{message}")
                }
                "warn" => {
                    tracing::warn!(target: "floor_runtime::worker", project = %self.project, worker = %self.worker, invocation = %self.id, "{message}")
                }
                "debug" => {
                    tracing::debug!(target: "floor_runtime::worker", project = %self.project, worker = %self.worker, invocation = %self.id, "{message}")
                }
                _ => {
                    tracing::info!(target: "floor_runtime::worker", project = %self.project, worker = %self.worker, invocation = %self.id, "{message}")
                }
            }
        }
        if self.outcome != "ok" {
            tracing::warn!(
                project = %self.project, worker = %self.worker, trigger = self.trigger,
                outcome = self.outcome, error = self.error.as_deref().unwrap_or(""),
                "worker invocation failed"
            );
        }
        metrics::counter!(
            "floor_worker_invocations_total",
            "project" => self.project.clone(),
            "worker" => self.worker.clone(),
            "trigger" => self.trigger,
            "outcome" => self.outcome,
        )
        .increment(1);
        metrics::histogram!(
            "floor_worker_duration_seconds",
            "project" => self.project.clone(),
            "worker" => self.worker.clone(),
        )
        .record(self.duration_ms as f64 / 1000.0);
        let _ = sink.send(self);
    }
}

pub(crate) fn spawn_writer(db: PgPool, mut rx: mpsc::UnboundedReceiver<Record>) {
    tokio::spawn(async move {
        let mut batch = Vec::with_capacity(BATCH);
        loop {
            let first = rx.recv().await;
            let Some(first) = first else { return };
            batch.push(first);
            // Gather what else arrives within a second.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
            while batch.len() < BATCH {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(Some(r)) => batch.push(r),
                    Ok(None) | Err(_) => break,
                }
            }
            if let Err(e) = write(&db, &batch).await {
                tracing::warn!(error = %e, "writing worker invocations failed");
            }
            batch.clear();
        }
    });
}

/// Write records now (also used by tests through `RuntimeState::flush`).
pub(crate) async fn write(db: &PgPool, batch: &[Record]) -> anyhow::Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for r in batch {
        // The worker may have been deleted meanwhile.
        sqlx::query(
            "INSERT INTO runtime.invocations
                 (id, worker_id, version, trigger, outcome, status, duration_ms, error, detail,
                  started_at)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10
              WHERE EXISTS (SELECT 1 FROM runtime.workers WHERE id = $2)",
        )
        .bind(r.id)
        .bind(r.worker_id)
        .bind(r.version)
        .bind(r.trigger)
        .bind(r.outcome)
        .bind(r.status)
        .bind(r.duration_ms)
        .bind(&r.error)
        .bind(&r.detail)
        .bind(r.started_at)
        .execute(&mut *tx)
        .await?;
        if r.logs.is_empty() {
            continue;
        }
        let ats: Vec<OffsetDateTime> = r.logs.iter().map(|l| l.0).collect();
        let levels: Vec<&str> = r.logs.iter().map(|l| l.1).collect();
        let messages: Vec<&str> = r.logs.iter().map(|l| l.2.as_str()).collect();
        sqlx::query(
            "INSERT INTO runtime.logs (worker_id, invocation_id, at, level, message)
             SELECT $1, $2, a, l, m FROM unnest($3::timestamptz[], $4::text[], $5::text[]) AS x(a, l, m)
              WHERE EXISTS (SELECT 1 FROM runtime.workers WHERE id = $1)",
        )
        .bind(r.worker_id)
        .bind(r.id)
        .bind(&ats)
        .bind(&levels)
        .bind(&messages)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    // The same lines as events (target `floor_worker`), which floord ships to VictoriaLogs.
    for r in batch {
        for (_, level, message) in &r.logs {
            let (project, worker, invocation) = (&r.project, &r.worker, r.id);
            match *level {
                "error" => {
                    tracing::error!(target: "floor_worker", %project, %worker, %invocation, "{message}")
                }
                "warn" => {
                    tracing::warn!(target: "floor_worker", %project, %worker, %invocation, "{message}")
                }
                "debug" => {
                    tracing::debug!(target: "floor_worker", %project, %worker, %invocation, "{message}")
                }
                _ => {
                    tracing::info!(target: "floor_worker", %project, %worker, %invocation, "{message}")
                }
            }
        }
    }
    Ok(())
}

pub(crate) async fn prune(db: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM runtime.invocations WHERE started_at < now() - make_interval(days => $1)",
    )
    .bind(KEEP_DAYS)
    .execute(db)
    .await?;
    sqlx::query("DELETE FROM runtime.logs WHERE at < now() - make_interval(days => $1)")
        .bind(KEEP_DAYS)
        .execute(db)
        .await?;
    Ok(())
}
