//! Receipts for paid visits, one job each; a failure is retried by the queue.

use floor::prelude::*;

#[derive(Deserialize)]
pub struct Receipt {
    visit: i64,
}

#[job(queue = "receipts", concurrency = 2)]
pub async fn send(cx: Cx, job: Job<Receipt>) -> Result<()> {
    let exists: Option<i64> = sqlx::query_scalar("select id from visits where id = $1")
        .bind(job.body.visit)
        .fetch_optional(cx.db())
        .await?;
    if exists.is_none() {
        return Err(Error::not_found(format!(
            "visit {} is gone",
            job.body.visit
        )));
    }
    cx.kv_set(
        &format!("receipt:{}", job.body.visit),
        job.id.into_bytes(),
        None,
    )
    .await
}
