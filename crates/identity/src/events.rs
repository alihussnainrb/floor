//! Account activity log shown on the user detail page.

use floor_api::UserEvent;
use floor_core::Result;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

pub async fn record(
    conn: &mut PgConnection,
    user_id: Uuid,
    kind: &str,
    detail: &str,
    actor: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO identity.user_events (user_id, kind, detail, actor) VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(kind)
    .bind(detail)
    .bind(actor)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn list(db: &PgPool, user_id: Uuid, limit: i64) -> Result<Vec<UserEvent>> {
    let rows: Vec<(OffsetDateTime, String, String, String)> = sqlx::query_as(
        "SELECT at, kind, detail, actor FROM identity.user_events
         WHERE user_id = $1 ORDER BY at DESC, id DESC LIMIT $2",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(at, kind, detail, actor)| UserEvent {
            at,
            kind,
            detail,
            actor,
        })
        .collect())
}
