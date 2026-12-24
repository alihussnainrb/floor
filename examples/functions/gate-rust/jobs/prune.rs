//! After 30 days no device resends an event, so its id can go.

use floor::prelude::*;

#[cron("15 3 * * *", tz = "Asia/Karachi")]
pub async fn prune(cx: Cx) -> Result<()> {
    sqlx::query("delete from edge_events where at < now() - interval '30 days'")
        .execute(cx.db())
        .await?;
    Ok(())
}
