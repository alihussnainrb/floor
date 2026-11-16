//! A Rust migration: every vehicle's `plate_loose` as `model::loose` computes it now. SQL
//! can't call the backend's own rules; a Rust migration can. It runs once, in its own
//! transaction, between 0001 and any later SQL file.

use floor::Result;
use sqlx::PgConnection;

use crate::model::loose;

pub async fn up(db: &mut PgConnection) -> Result<()> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as("select id, plate, plate_loose from vehicles")
        .fetch_all(&mut *db)
        .await?;
    for (id, plate, old) in rows {
        let new = loose(&plate);
        if new != old {
            sqlx::query("update vehicles set plate_loose = $2 where id = $1")
                .bind(id)
                .bind(new)
                .execute(&mut *db)
                .await?;
        }
    }
    Ok(())
}
