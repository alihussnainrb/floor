//! Files that come in with messages (WhatsApp images and documents), kept for the project.
//!
//! They may be guest lists with people's ID card numbers and phones, so the bytes are sealed
//! under the project's key in Floor's database, never given a URL, read only by the project
//! itself (its API with a project token, or its backend with `cx.media()`), and deleted after
//! `keep_days`. Nothing about a file's contents goes to the log.

use floor::api::MessageMedia;
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;

/// How large a file Floor keeps, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct MediaLimits {
    pub max_bytes: u64,
    pub keep_days: i32,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_bytes: 16 * 1024 * 1024,
            keep_days: 30,
        }
    }
}

/// The most a backend reads in one call over the Floor link (its frames are 4 MiB).
pub const READ_CHUNK: usize = 2 * 1024 * 1024;

fn seal_name(id: Uuid) -> String {
    format!("media:{id}")
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project_id: Uuid,
    message_id: Option<Uuid>,
    mimetype: String,
    filename: Option<String>,
    size: i64,
    created_at: OffsetDateTime,
    expires_at: OffsetDateTime,
}

impl Row {
    fn api(&self) -> MessageMedia {
        MessageMedia {
            id: self.id,
            message_id: self.message_id,
            mimetype: self.mimetype.clone(),
            filename: self.filename.clone(),
            size: self.size,
            created_at: self.created_at,
            expires_at: self.expires_at,
        }
    }
}

/// A file name as it may be shown and downloaded: its last path part, no control characters,
/// at most 200 characters; None when nothing is left.
pub(crate) fn clean_filename(raw: &str) -> Option<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last
        .chars()
        .filter(|c| !c.is_control() && *c != '"')
        .take(200)
        .collect();
    let name = name.trim().trim_start_matches('.').trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// A media type as stored: `type/subtype`, lower-case, without parameters.
pub(crate) fn clean_mimetype(raw: &str) -> String {
    let t = raw
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let ok = t.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && t.len() <= 100
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || "/.+-_".contains(c))
    });
    if ok {
        t
    } else {
        "application/octet-stream".into()
    }
}

/// Keep a file for the project. The caller has checked it against `max_bytes`.
pub(crate) async fn store(
    s: &NotifyState,
    project_id: Uuid,
    message_id: Option<Uuid>,
    mimetype: &str,
    filename: Option<&str>,
    bytes: &[u8],
) -> Result<MessageMedia> {
    let id = Uuid::now_v7();
    let sealed = s.secrets.seal(project_id, &seal_name(id), bytes)?;
    let digest = hex::encode(Sha256::digest(bytes));
    let row: Row = sqlx::query_as(
        "INSERT INTO notify.media
            (id, project_id, message_id, mimetype, filename, size, sha256, key_id, bytes, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now() + make_interval(days => $10))
         RETURNING id, project_id, message_id, mimetype, filename, size, created_at, expires_at",
    )
    .bind(id)
    .bind(project_id)
    .bind(message_id)
    .bind(clean_mimetype(mimetype))
    .bind(filename.and_then(clean_filename))
    .bind(bytes.len() as i64)
    .bind(digest)
    .bind(sealed.key_id)
    .bind(sealed.bytes)
    .bind(s.media.keep_days)
    .fetch_one(&s.db)
    .await?;
    Ok(row.api())
}

async fn row(s: &NotifyState, slug: &str, id: Uuid) -> Result<Row> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    // Another project's file reads the same as no file.
    sqlx::query_as(
        "SELECT id, project_id, message_id, mimetype, filename, size, created_at, expires_at
         FROM notify.media WHERE id = $1 AND project_id = $2 AND expires_at > now()",
    )
    .bind(id)
    .bind(project_id)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| {
        Error::not_found("no such file in this project (files are kept for a while, then deleted)")
    })
}

/// What a file is, without its bytes.
pub async fn info(s: &NotifyState, slug: &str, id: Uuid) -> Result<MessageMedia> {
    Ok(row(s, slug, id).await?.api())
}

/// A file and its bytes, for the project it belongs to.
pub async fn get(s: &NotifyState, slug: &str, id: Uuid) -> Result<(MessageMedia, Vec<u8>)> {
    let r = row(s, slug, id).await?;
    let (key_id, sealed): (i16, Vec<u8>) =
        sqlx::query_as("SELECT key_id, bytes FROM notify.media WHERE id = $1")
            .bind(id)
            .fetch_one(&s.db)
            .await?;
    let bytes = s.secrets.open(
        r.project_id,
        &seal_name(id),
        &Sealed {
            key_id,
            bytes: sealed,
        },
    )?;
    Ok((r.api(), bytes))
}

/// Up to [`READ_CHUNK`] bytes of a file from `offset`, for a backend reading it over the link.
pub async fn read(s: &NotifyState, slug: &str, id: Uuid, offset: u64, len: u64) -> Result<Vec<u8>> {
    let (_, bytes) = get(s, slug, id).await?;
    let start = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    let len = usize::try_from(len).unwrap_or(READ_CHUNK).min(READ_CHUNK);
    let end = start.saturating_add(len).min(bytes.len());
    Ok(bytes[start..end].to_vec())
}

/// Delete files past their time; returns how many went.
pub async fn sweep(s: &NotifyState) -> Result<u64> {
    let done = sqlx::query("DELETE FROM notify.media WHERE expires_at <= now()")
        .execute(&s.db)
        .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_types() {
        assert_eq!(
            clean_filename("C:\\Users\\imran\\guests.xlsx").as_deref(),
            Some("guests.xlsx")
        );
        assert_eq!(
            clean_filename("../../etc/passwd").as_deref(),
            Some("passwd")
        );
        assert_eq!(clean_filename("a\"b\n.csv").as_deref(), Some("ab.csv"));
        assert_eq!(clean_filename("  "), None);
        assert_eq!(clean_filename(".hidden").as_deref(), Some("hidden"));
        assert_eq!(clean_mimetype("Text/CSV; charset=utf-8"), "text/csv");
        assert_eq!(
            clean_mimetype("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        );
        assert_eq!(clean_mimetype("nonsense"), "application/octet-stream");
        assert_eq!(clean_mimetype("text/<script>"), "application/octet-stream");
    }
}
