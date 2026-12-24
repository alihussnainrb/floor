//! POST /api/gates/{lane}/open: a guard's "Open" button.

use floor::prelude::*;
use serde_json::json;

#[post(can = "gates:open")]
pub async fn post(cx: Cx, Path(lane): Path<i32>) -> Result<Json<bool>> {
    let device: String =
        sqlx::query_scalar("select device from lanes where id = $1 and organization = $2")
            .bind(lane)
            .bind(cx.org()?)
            .fetch_optional(cx.db())
            .await?
            .or_not_found()?;
    let by = &cx.user()?.sub;
    let open = json!({ "lane": lane, "open": true, "by": by });
    cx.mqtt_publish(&format!("{device}/barrier"), open.to_string(), false)
        .await?;
    Ok(Json(true))
}
