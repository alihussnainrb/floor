//! POST /api/gates/{lane}/open: a guard opens a lane's barrier by hand.

use floor::prelude::*;

#[derive(Serialize, Type)]
pub struct Opened {
    command: String,
}

#[post(can = "gates:open")]
pub async fn post(cx: Cx, Path(lane): Path<i64>) -> Result<Created<Opened>> {
    // Checked when it builds: floor dev against the dev database, else .sqlx/ (floor prepare).
    let device = sqlx::query_scalar!(
        "select device from lanes where id = $1 and organization = $2",
        lane,
        cx.org()?
    )
    .fetch_optional(cx.db())
    .await?
    .or_not_found()?;
    let by = cx.user()?.sub.clone();
    let command = cx
        .command(
            &device,
            "open_gate",
            &serde_json::json!({ "lane": lane, "by": by }),
        )
        .await?;
    Ok(Created(Opened { command }))
}
