//! Cameras: a project's streams, with their live status from MediaMTX.

use floor::api::{Camera, CameraStatus, CreateCamera, MediaOverview, UpdateCamera};
use floor_core::{Error, Result, projects};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::MediaState;

#[derive(sqlx::FromRow)]
pub(crate) struct CameraRow {
    pub id: Uuid,
    pub project: String,
    pub name: String,
    pub label: String,
    pub device: String,
    pub stream: String,
    pub on_demand: bool,
    pub record: bool,
    pub record_days: i32,
    pub created_at: OffsetDateTime,
    pub leases: i64,
}

impl CameraRow {
    pub fn path(&self) -> String {
        format!("{}/{}/{}", self.project, self.device, self.stream)
    }
}

const SELECT: &str = "SELECT c.id, p.slug AS project, c.name, c.label, d.hardware_id AS device,
        c.stream, c.on_demand, c.record, c.record_days, c.created_at,
        (SELECT count(*) FROM media.lease_cameras lc JOIN media.leases l ON l.id = lc.lease_id
          WHERE lc.camera_id = c.id AND l.ended_at IS NULL
            AND (l.pinned OR l.expires_at > now())) AS leases
   FROM media.cameras c
   JOIN core.projects p ON p.id = c.project_id
   JOIN devices.devices d ON d.id = c.device_id ";

pub(crate) async fn rows(
    s: &MediaState,
    project: Option<&str>,
    name: Option<&str>,
) -> Result<Vec<CameraRow>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1) AND ($2::text IS NULL OR c.name = $2)
          ORDER BY p.slug, c.name"
    )))
    .bind(project)
    .bind(name)
    .fetch_all(&s.db)
    .await?)
}

pub(crate) async fn row(s: &MediaState, slug: &str, name: &str) -> Result<CameraRow> {
    rows(s, Some(slug), Some(name))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Error::not_found(format!("{slug} has no camera named {name}")))
}

fn to_api(s: &MediaState, r: CameraRow) -> Camera {
    let path = r.path();
    let (status, p) = s.status_of(r.id, &path);
    Camera {
        id: r.id,
        project: r.project,
        name: r.name,
        label: r.label,
        device: r.device,
        stream: r.stream,
        path,
        on_demand: r.on_demand,
        record: r.record,
        record_days: r.record_days,
        status,
        bitrate_kbps: if p.ready { p.kbps } else { None },
        readers: p.readers,
        leases: r.leases,
        tracks: p.tracks,
        live_since: p.since,
        created_at: r.created_at,
    }
}

pub async fn list(s: &MediaState, project: Option<&str>) -> Result<Vec<Camera>> {
    if let Some(p) = project {
        projects::id_for_slug(&s.db, p).await?;
    }
    Ok(rows(s, project, None)
        .await?
        .into_iter()
        .map(|r| to_api(s, r))
        .collect())
}

pub async fn get(s: &MediaState, slug: &str, name: &str) -> Result<Camera> {
    Ok(to_api(s, row(s, slug, name).await?))
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "camera name {name:?} must be lowercase letters, digits and dashes"
        )))
    }
}

fn check_stream(stream: &str) -> Result<()> {
    let ok = !stream.is_empty()
        && stream.len() <= 64
        && stream.starts_with(|c: char| c.is_ascii_alphanumeric())
        && stream
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "stream {stream:?} must be letters, digits, dots, dashes and underscores (e.g. cam1)"
        )))
    }
}

fn check_days(days: i32) -> Result<()> {
    if (1..=365).contains(&days) {
        Ok(())
    } else {
        Err(Error::invalid("record_days must be 1-365"))
    }
}

pub async fn create(s: &MediaState, slug: &str, input: CreateCamera) -> Result<Camera> {
    check_name(&input.name)?;
    check_stream(&input.stream)?;
    if let Some(d) = input.record_days {
        check_days(d)?;
    }
    if input.label.len() > 100 {
        return Err(Error::invalid("label is at most 100 characters"));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let device_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM devices.devices WHERE project_id = $1 AND hardware_id = $2",
    )
    .bind(project_id)
    .bind(&input.device)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::invalid(format!("{slug} has no device {}", input.device)))?;
    sqlx::query(
        "INSERT INTO media.cameras
             (id, project_id, device_id, name, label, stream, on_demand, record, record_days)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, coalesce($9, 7))",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(device_id)
    .bind(&input.name)
    .bind(input.label.trim())
    .bind(&input.stream)
    .bind(input.on_demand)
    .bind(input.record)
    .bind(input.record_days)
    .execute(&s.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => Error::conflict(format!(
            "{slug} already has a camera named {} or on {}/{}",
            input.name, input.device, input.stream
        )),
        _ => e.into(),
    })?;
    s.wake.notify_one();
    get(s, slug, &input.name).await
}

pub async fn update(s: &MediaState, slug: &str, name: &str, input: UpdateCamera) -> Result<Camera> {
    let current = row(s, slug, name).await?;
    if let Some(d) = input.record_days {
        check_days(d)?;
    }
    if input.label.as_ref().is_some_and(|l| l.len() > 100) {
        return Err(Error::invalid("label is at most 100 characters"));
    }
    sqlx::query(
        "UPDATE media.cameras
            SET label = coalesce($2, label), on_demand = coalesce($3, on_demand),
                record = coalesce($4, record), record_days = coalesce($5, record_days),
                updated_at = now()
          WHERE id = $1",
    )
    .bind(current.id)
    .bind(input.label.as_deref().map(str::trim))
    .bind(input.on_demand)
    .bind(input.record)
    .bind(input.record_days)
    .execute(&s.db)
    .await?;
    s.wake.notify_one();
    get(s, slug, name).await
}

pub async fn delete(s: &MediaState, slug: &str, name: &str) -> Result<()> {
    let current = row(s, slug, name).await?;
    sqlx::query("DELETE FROM media.cameras WHERE id = $1")
        .bind(current.id)
        .execute(&s.db)
        .await?;
    s.wake.notify_one();
    // Its recordings go with it (their rows went with the camera, so nothing else would find
    // them). In the background: a camera can have weeks of video.
    if let Some(data) = s.data.clone() {
        let (slug, prefix) = (slug.to_owned(), format!("media/recordings/{name}/"));
        let (db, name) = (s.db.clone(), name.to_owned());
        tokio::spawn(async move {
            // A camera made again with the same name meanwhile keeps its new recordings.
            let again: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM media.cameras c JOIN core.projects p ON p.id = c.project_id
                                 WHERE p.slug = $1 AND c.name = $2)",
            )
            .bind(&slug)
            .bind(&name)
            .fetch_one(&db)
            .await
            .unwrap_or(true);
            if again {
                tracing::info!(project = %slug, camera = %name, "a camera of this name exists again; keeping the recordings");
                return;
            }
            match floor_data::blob::delete_prefix(&data, &slug, &prefix).await {
                Ok(n) => {
                    tracing::info!(project = %slug, %prefix, files = n, "deleted a camera's recordings")
                }
                Err(e) => {
                    tracing::warn!(project = %slug, %prefix, error = %e, "deleting a camera's recordings failed")
                }
            }
        });
    }
    Ok(())
}

pub async fn overview(s: &MediaState) -> Result<MediaOverview> {
    let cams = list(s, None).await?;
    let count = |st: CameraStatus| cams.iter().filter(|c| c.status == st).count() as i64;
    let (leases, recordings_bytes): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM media.leases WHERE ended_at IS NULL
                   AND (pinned OR expires_at > now())),
                (SELECT coalesce(sum(size_bytes), 0)::bigint FROM media.recordings)",
    )
    .fetch_one(&s.db)
    .await?;
    Ok(MediaOverview {
        mediamtx: s.mediamtx_reachable(),
        needed: s.config.unit.is_none() || !cams.is_empty(),
        cameras: cams.len() as i64,
        live: count(CameraStatus::Live),
        weak: count(CameraStatus::Weak),
        idle: count(CameraStatus::Idle),
        offline: count(CameraStatus::Offline),
        readers: cams.iter().map(|c| c.readers).sum(),
        leases,
        in_kbps: cams.iter().filter_map(|c| c.bitrate_kbps).sum(),
        recording: cams.iter().filter(|c| c.record).count() as i64,
        recordings_bytes,
    })
}
