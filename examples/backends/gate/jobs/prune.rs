//! Edge event ids are kept so a resent event isn't counted twice; after 30 days no device
//! resends, so they go, every night at 03:15 (Asia/Karachi).

use floor::prelude::*;

#[cron("15 3 * * *")]
pub async fn prune(cx: Cx) -> Result<()> {
    let n = sqlx::query("delete from edge_events where at < now() - interval '30 days'")
        .execute(cx.db())
        .await?
        .rows_affected();
    if n > 0 {
        floor::tracing::info!(events = n, "pruned old edge events");
    }
    Ok(())
}
