//! /api/notes in Rust: write one (and tell the `notes` channel), list them.

use floor::prelude::*;

use crate::Note;
use crate::channels::Notes;

#[derive(Deserialize, Type)]
pub struct NewNote {
    text: String,
}

#[post(can = "notes:write")]
pub async fn post(cx: Cx, Json(n): Json<NewNote>) -> Result<Created<Note>> {
    let id: i64 = sqlx::query_scalar("insert into notes (organization, text) values ($1, $2) returning id")
        .bind(cx.org()?)
        .bind(&n.text)
        .fetch_one(cx.db())
        .await?;
    let note = Note { id, text: n.text };
    cx.publish(Notes, &note).await?;
    Ok(Created(note))
}

#[get(can = "notes:read")]
pub async fn get(cx: Cx) -> Result<Json<Vec<Note>>> {
    let rows: Vec<(i64, String)> = sqlx::query_as("select id, text from notes where organization = $1 order by id")
        .bind(cx.org()?)
        .fetch_all(cx.db())
        .await?;
    Ok(Json(rows.into_iter().map(|(id, text)| Note { id, text }).collect()))
}
