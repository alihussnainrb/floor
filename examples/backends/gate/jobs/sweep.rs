//! Visits still inside after 12 hours are closed as expired: a missed exit read.

use floor::prelude::*;

#[every("30s")]
pub async fn sweep(cx: Cx) -> Result<()> {
    let n = sqlx::query(
        "update visits set status = 'expired', seen_at = now()
         where status = 'inside' and entry_at < now() - interval '12 hours'",
    )
    .execute(cx.db())
    .await?
    .rows_affected();
    if n > 0 {
        eprintln!("closed {n} stale visits");
    }
    Ok(())
}
