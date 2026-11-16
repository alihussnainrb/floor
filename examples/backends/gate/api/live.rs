//! /api/live, a WebSocket for guards: how many cars are inside now, and again on "refresh".
//! A browser passes its token as `?access_token=…`.

use floor::prelude::*;
use serde_json::json;

async fn inside(cx: &Cx, org: &str) -> Result<i64> {
    Ok(
        sqlx::query_scalar("select count(*) from visits where organization = $1 and status = 'inside'")
            .bind(org)
            .fetch_one(cx.db())
            .await?,
    )
}

#[ws(can = "visits:read")]
pub async fn live(cx: Cx, mut socket: Socket) -> Result<()> {
    let org = cx.org()?.to_owned();
    socket.send_json(&json!({ "inside": inside(&cx, &org).await? })).await?;
    while let Some(m) = socket.recv().await {
        match m {
            Message::Text(t) if t == "refresh" => {
                socket.send_json(&json!({ "inside": inside(&cx, &org).await? })).await?;
            }
            _ => socket.send_text("send \"refresh\"").await?,
        }
    }
    Ok(())
}
