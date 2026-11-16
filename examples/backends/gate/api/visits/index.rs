//! GET /api/visits: the caller's organization's visits, newest first.

use floor::prelude::*;

use crate::model::{VISIT_COLUMNS, Visit};

#[derive(Deserialize, Type)]
pub struct Page {
    #[serde(default)]
    before: Option<i64>,
    #[serde(default = "fifty")]
    limit: i64,
}

fn fifty() -> i64 {
    50
}

#[derive(Serialize, Type)]
pub struct Visits {
    items: Vec<Visit>,
    next: Option<i64>,
}

#[get(can = "visits:read")]
pub async fn get(cx: Cx, Query(page): Query<Page>) -> Result<Json<Visits>> {
    let items: Vec<Visit> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select {VISIT_COLUMNS} from visits
         where organization = $1 and ($2::int8 is null or id < $2::int8)
         order by id desc limit $3"
    )))
    .bind(cx.org()?)
    .bind(page.before)
    .bind(page.limit.clamp(1, 200))
    .fetch_all(cx.db())
    .await?;
    let next = items.last().map(|v| v.id);
    Ok(Json(Visits { items, next }))
}
