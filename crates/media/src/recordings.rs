//! Recordings: MediaMTX writes segments of recorded cameras under
//! `<recordings>/<project>/<device>/<stream>/<start>.mp4`; once a segment is finished (untouched
//! for a minute) Floor uploads it to the project's blob storage as
//! `media/recordings/<camera>/<date>/<file>`, removes the local file, and deletes uploads older
//! than the camera's `record_days`.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use floor::api::{DownloadUrlRequest, Recording, UploadUrlRequest};
use floor_core::Result;
use time::OffsetDateTime;
use time::macros::format_description;
use uuid::Uuid;

use crate::{MediaState, cameras};

/// A segment untouched this long is finished.
const SETTLED: Duration = Duration::from_secs(60);

struct Segment {
    file: PathBuf,
    path: String,
    name: String,
    size: u64,
}

/// Finished segments under `dir`, as (MediaMTX path, file).
fn finished(dir: &Path) -> Vec<Segment> {
    let mut out = Vec::new();
    let now = SystemTime::now();
    let walk = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten();
    for project in walk(dir) {
        for device in walk(&project.path()) {
            for stream in walk(&device.path()) {
                for f in walk(&stream.path()) {
                    let p = f.path();
                    if p.extension().and_then(|e| e.to_str()) != Some("mp4") {
                        continue;
                    }
                    let Ok(meta) = f.metadata() else { continue };
                    let settled = meta
                        .modified()
                        .ok()
                        .and_then(|m| now.duration_since(m).ok())
                        .is_some_and(|age| age >= SETTLED);
                    if !settled {
                        continue;
                    }
                    let path = format!(
                        "{}/{}/{}",
                        project.file_name().to_string_lossy(),
                        device.file_name().to_string_lossy(),
                        stream.file_name().to_string_lossy()
                    );
                    out.push(Segment {
                        name: f.file_name().to_string_lossy().into_owned(),
                        file: p,
                        path,
                        size: meta.len(),
                    });
                }
            }
        }
    }
    out
}

/// `2026-11-13_06-10-00-123456.mp4` → when the segment started (UTC).
fn started_at(file: &str) -> Option<OffsetDateTime> {
    let stem = file.strip_suffix(".mp4")?;
    let (main, _) = stem.rsplit_once('-')?;
    let fmt = format_description!("[year]-[month]-[day]_[hour]-[minute]-[second]");
    time::PrimitiveDateTime::parse(main, fmt)
        .ok()
        .map(|t| t.assume_utc())
}

pub(crate) async fn upload_finished(s: &MediaState) -> anyhow::Result<()> {
    let (Some(dir), Some(data)) = (s.config.recordings_dir.clone(), s.data.clone()) else {
        return Ok(());
    };
    let segments = tokio::task::spawn_blocking(move || finished(&dir)).await?;
    for seg in segments {
        let cam: Option<(Uuid, String, String)> = sqlx::query_as(
            "SELECT c.id, p.slug, c.name FROM media.cameras c
               JOIN devices.devices d ON d.id = c.device_id
               JOIN core.projects p ON p.id = c.project_id
              WHERE p.slug || '/' || d.hardware_id || '/' || c.stream = $1",
        )
        .bind(&seg.path)
        .fetch_optional(&s.db)
        .await?;
        let Some((camera_id, slug, name)) = cam else {
            continue; // not a camera (any more): MediaMTX's own retention cleans it up
        };
        let started = started_at(&seg.name).unwrap_or_else(OffsetDateTime::now_utc);
        let date = started.date();
        let key = format!("media/recordings/{name}/{date}/{}", seg.name);
        let body = tokio::fs::read(&seg.file).await?;
        let signed = match floor_data::blob::upload_url(
            &data,
            &slug,
            UploadUrlRequest {
                key: key.clone(),
                size: Some(body.len() as u64),
                content_type: Some("video/mp4".into()),
                expires_in: Some(3600),
            },
        )
        .await
        {
            Ok(u) => u,
            // No blob storage at all: nothing to upload to, for anyone.
            Err(e) if data.blob.is_none() => {
                tracing::debug!(error = %e, "recordings stay on MediaMTX's disk: no blob storage");
                return Ok(());
            }
            // One project full (or its storage refusing): its segments wait, the rest go on.
            Err(e) => {
                tracing::warn!(project = %slug, camera = %name, error = %e, "a recording segment can't be uploaded yet");
                continue;
            }
        };
        let mut req = s.http.put(&signed.url).timeout(Duration::from_secs(600));
        for (k, v) in &signed.headers {
            req = req.header(k, v);
        }
        let res = req.body(body).send().await?;
        if !res.status().is_success() {
            anyhow::bail!("storage refused {key}: {}", res.status());
        }
        sqlx::query(
            "INSERT INTO media.recordings (id, camera_id, started_at, size_bytes, key)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (key) DO NOTHING",
        )
        .bind(Uuid::now_v7())
        .bind(camera_id)
        .bind(started)
        .bind(seg.size as i64)
        .bind(&key)
        .execute(&s.db)
        .await?;
        tokio::fs::remove_file(&seg.file).await?;
        tracing::info!(project = %slug, camera = %name, %key, bytes = seg.size, "recording uploaded");
    }
    Ok(())
}

/// Delete uploads older than their camera's `record_days`.
pub(crate) async fn sweep(s: &MediaState) -> anyhow::Result<()> {
    let Some(data) = s.data.clone() else {
        return Ok(());
    };
    let old: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT r.id, p.slug, r.key FROM media.recordings r
           JOIN media.cameras c ON c.id = r.camera_id
           JOIN core.projects p ON p.id = c.project_id
          WHERE r.started_at < now() - make_interval(days => c.record_days)
          LIMIT 500",
    )
    .fetch_all(&s.db)
    .await?;
    for (id, slug, key) in old {
        if let Err(e) = floor_data::blob::delete(&data, &slug, &key, "floor media").await {
            tracing::warn!(%key, error = %e, "deleting an old recording failed");
            continue;
        }
        sqlx::query("DELETE FROM media.recordings WHERE id = $1")
            .bind(id)
            .execute(&s.db)
            .await?;
    }
    Ok(())
}

pub async fn list(s: &MediaState, slug: &str, name: &str, limit: i64) -> Result<Vec<Recording>> {
    let cam = cameras::row(s, slug, name).await?;
    let rows: Vec<(Uuid, OffsetDateTime, i64, String)> = sqlx::query_as(
        "SELECT id, started_at, size_bytes, key FROM media.recordings
          WHERE camera_id = $1 ORDER BY started_at DESC LIMIT $2",
    )
    .bind(cam.id)
    .bind(limit.clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    let mut out = Vec::new();
    for (id, started_at, size_bytes, key) in rows {
        let url = match &s.data {
            Some(d) => floor_data::blob::download_url(
                d,
                slug,
                DownloadUrlRequest {
                    key: key.clone(),
                    expires_in: Some(3600),
                    filename: None,
                },
            )
            .await
            .ok()
            .map(|u| u.url),
            None => None,
        };
        out.push(Recording {
            id,
            camera: name.to_owned(),
            started_at,
            size_bytes,
            key,
            url,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_names() {
        let t = started_at("2026-11-13_06-10-05-123456.mp4").unwrap();
        assert_eq!(t.to_string(), "2026-11-13 6:10:05.0 +00:00:00");
        assert!(started_at("notes.txt").is_none());
    }
}
