//! A receipt for a finished visit. A failure is retried by the queue.

use std::time::Duration;

use floor::prelude::*;

use crate::model::Receipt;

#[job(queue = "receipts", concurrency = 2)]
pub async fn send(cx: Cx, job: Job<Receipt>) -> Result<()> {
    let Receipt { visit, to } = job.body;
    let plate: String = sqlx::query_scalar("select plate from visits where id = $1")
        .bind(visit)
        .fetch_optional(cx.db())
        .await?
        .or_not_found()?;
    // Once per visit, however often the job runs.
    let week = Duration::from_secs(7 * 86_400);
    if cx.kv_set_nx(&format!("receipt:{visit}"), to, Some(week)).await? {
        floor::tracing::info!("receipt for visit {visit}: {plate}");
    }
    Ok(())
}
