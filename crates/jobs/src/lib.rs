//! Floor jobs module: job queues for every project, cron schedules that feed them, and a log of
//! Floor's own background tasks.
//!
//! Queues live in Postgres. A product's worker claims jobs (`FOR UPDATE SKIP LOCKED`) with a
//! lease, then completes or fails each one; failures retry with backoff until `max_attempts`,
//! and a job whose lease runs out goes back to the queue. Cron entries enqueue a job into a
//! queue at each scheduled time, in the entry's time zone.

pub mod cron;
pub mod http;
pub mod platform;
pub mod queues;

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use tokio::sync::Notify;

#[derive(Clone)]
pub struct JobsState {
    pub db: PgPool,
    /// Wakes long-polling claims when a job becomes ready in this floord.
    ready: Arc<Notify>,
    /// Jobs waiting per project, as last counted and since added here: counting a long
    /// backlog on every enqueue would cost more than the enqueue.
    pub(crate) waiting:
        Arc<std::sync::Mutex<std::collections::HashMap<uuid::Uuid, (i64, std::time::Instant)>>>,
}

impl JobsState {
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            ready: Arc::default(),
            waiting: Arc::default(),
        }
    }

    fn wake(&self) {
        self.ready.notify_waiters();
    }

    /// Start the background work: lease expiry, cron, retention of finished jobs.
    pub fn spawn_workers(&self) {
        let s = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            loop {
                tick.tick().await;
                match queues::expire_leases(&s).await {
                    Ok(n) if n > 0 => s.wake(),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "returning expired job leases failed"),
                }
                match cron::run_due(&s).await {
                    Ok(n) if n > 0 => s.wake(),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "running due cron entries failed"),
                }
            }
        });
        let s = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(3600));
            loop {
                tick.tick().await;
                platform::run(&s.db, "jobs.retention", "hourly", async {
                    let n = queues::remove_old(&s).await?;
                    Ok((n > 0).then(|| format!("{n} finished jobs removed")))
                })
                .await;
            }
        });
    }
}
