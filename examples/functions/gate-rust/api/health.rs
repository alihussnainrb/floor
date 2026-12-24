//! GET /api/health

use floor::prelude::*;

#[get(public)]
pub async fn get(cx: Cx) -> Result<Json<bool>> {
    sqlx::query("select 1").execute(cx.db()).await?;
    Ok(Json(true))
}
