//! GET /api/visits/{id}: one visit, if it's the caller's organization's.

use floor::prelude::*;

use crate::model::{VISIT_COLUMNS, Visit};

#[get(can = "visits:read")]
pub async fn get(cx: Cx, Path(id): Path<i64>) -> Result<Json<Visit>> {
    let visit: Visit = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select {VISIT_COLUMNS} from visits where id = $1 and organization = $2"
    )))
    .bind(id)
    .bind(cx.org()?)
    .fetch_optional(cx.db())
    .await?
    .or_not_found()?;
    Ok(Json(visit))
}
