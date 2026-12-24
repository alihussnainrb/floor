//! GET /api/visits: the caller's organization's visits, newest first.

use floor::prelude::*;

use crate::model::Visit;

#[derive(Deserialize, Type)]
pub struct Page {
    #[serde(default)]
    before: Option<i32>,
}

#[get(can = "visits:read")]
pub async fn get(cx: Cx, Query(page): Query<Page>) -> Result<Json<Vec<Visit>>> {
    let visits = sqlx::query_as(
        "select id, lane_id, plate, status from visits
         where organization = $1 and ($2::int is null or id < $2)
         order by id desc limit 50",
    )
    .bind(cx.org()?)
    .bind(page.before)
    .fetch_all(cx.db())
    .await?;
    Ok(Json(visits))
}
