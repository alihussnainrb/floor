//! Viewer leases: who is watching which cameras. A lease is renewed every 30 s and lapses
//! after 60 (pinned ones last until ended); each renewal hands out a fresh viewer token that
//! MediaMTX accepts for reading those cameras' paths only.

use floor::api::{CreateLease, LeaseCamera, ViewerLease};
use floor_core::{Error, Result, projects};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{MediaState, cameras};

/// Viewer tokens last this long: enough to open the stream after any renewal.
const TOKEN_TTL: i64 = 10 * 60;
const MAX_CAMERAS: usize = 64;

#[derive(sqlx::FromRow)]
struct LeaseRow {
    id: Uuid,
    project: String,
    viewer: String,
    held_by: String,
    pinned: bool,
    expires_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
struct LeaseCameraRow {
    lease_id: Uuid,
    name: String,
    label: String,
    path: String,
}

/// A token MediaMTX accepts for reading (live and playback) `paths`.
pub(crate) async fn viewer_token(
    s: &MediaState,
    subject: &str,
    project: &str,
    paths: &[String],
) -> Result<(String, OffsetDateTime)> {
    let key = floor_identity::keys::active(&s.db, &s.secrets).await?;
    let now = OffsetDateTime::now_utc();
    let exp = now + time::Duration::seconds(TOKEN_TTL);
    let perms: Vec<_> = paths
        .iter()
        .flat_map(|p| {
            [
                json!({ "action": "read", "path": p }),
                json!({ "action": "playback", "path": p }),
            ]
        })
        .collect();
    let token = floor_identity::keys::sign(
        &key,
        &json!({
            "iss": s.issuer, "sub": subject, "aud": "floor-media",
            "iat": now.unix_timestamp(), "exp": exp.unix_timestamp(), "jti": Uuid::now_v7(),
            "token_use": "viewer", "project": project, "mediamtx_permissions": perms,
        }),
    )?;
    Ok((token, exp))
}

async fn build(s: &MediaState, rows: Vec<LeaseRow>, with_token: bool) -> Result<Vec<ViewerLease>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let cams: Vec<LeaseCameraRow> = sqlx::query_as(
        "SELECT lc.lease_id, c.name, c.label, p.slug || '/' || d.hardware_id || '/' || c.stream AS path
           FROM media.lease_cameras lc
           JOIN media.cameras c ON c.id = lc.camera_id
           JOIN devices.devices d ON d.id = c.device_id
           JOIN core.projects p ON p.id = c.project_id
          WHERE lc.lease_id = ANY($1) ORDER BY c.name",
    )
    .bind(&ids)
    .fetch_all(&s.db)
    .await?;
    let base = s.config.whep_base.trim_end_matches('/');
    let mut out = Vec::new();
    for r in rows {
        let mine: Vec<LeaseCamera> = cams
            .iter()
            .filter(|c| c.lease_id == r.id)
            .map(|c| LeaseCamera {
                name: c.name.clone(),
                label: c.label.clone(),
                path: c.path.clone(),
                whep_url: format!("{base}/{}/whep", c.path),
            })
            .collect();
        let (token, token_expires_at) = if with_token {
            let paths: Vec<String> = mine.iter().map(|c| c.path.clone()).collect();
            viewer_token(s, &format!("viewer:{}", r.id), &r.project, &paths).await?
        } else {
            (String::new(), OffsetDateTime::now_utc())
        };
        out.push(ViewerLease {
            id: r.id,
            project: r.project,
            viewer: r.viewer,
            held_by: r.held_by,
            pinned: r.pinned,
            cameras: mine,
            token,
            token_expires_at,
            expires_at: r.expires_at,
            renew_every_secs: (s.config.lease_ttl.as_secs() / 2).max(1),
            created_at: r.created_at,
        });
    }
    Ok(out)
}

const SELECT: &str = "SELECT l.id, p.slug AS project, l.viewer, l.held_by, l.pinned, l.expires_at,
        l.created_at
   FROM media.leases l JOIN core.projects p ON p.id = l.project_id
  WHERE l.ended_at IS NULL AND (l.pinned OR l.expires_at > now()) ";

/// Open leases (without tokens).
pub async fn list(s: &MediaState, project: Option<&str>) -> Result<Vec<ViewerLease>> {
    let rows: Vec<LeaseRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} AND ($1::text IS NULL OR p.slug = $1) ORDER BY l.created_at"
    )))
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    build(s, rows, false).await
}

async fn one(s: &MediaState, slug: &str, id: Uuid) -> Result<ViewerLease> {
    let rows: Vec<LeaseRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} AND p.slug = $1 AND l.id = $2"
    )))
    .bind(slug)
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    build(s, rows, true)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Error::not_found("no such lease, or it has lapsed; open a new one"))
}

pub async fn create(
    s: &MediaState,
    slug: &str,
    input: CreateLease,
    by: &str,
) -> Result<ViewerLease> {
    if input.cameras.is_empty() || input.cameras.len() > MAX_CAMERAS {
        return Err(Error::invalid(format!(
            "a lease names 1-{MAX_CAMERAS} cameras"
        )));
    }
    if input.viewer.len() > 100 {
        return Err(Error::invalid("viewer is at most 100 characters"));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let mut ids = Vec::new();
    for name in &input.cameras {
        ids.push(cameras::row(s, slug, name).await?.id);
    }
    ids.sort();
    ids.dedup();
    let id = Uuid::now_v7();
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO media.leases (id, project_id, viewer, held_by, pinned, expires_at)
         VALUES ($1, $2, $3, $4, $5, CASE WHEN $5 THEN NULL ELSE now() + make_interval(secs => $6) END)",
    )
    .bind(id)
    .bind(project_id)
    .bind(input.viewer.trim())
    .bind(by)
    .bind(input.pinned)
    .bind(s.config.lease_ttl.as_secs_f64())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO media.lease_cameras (lease_id, camera_id) SELECT $1, unnest($2::uuid[])",
    )
    .bind(id)
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // Cameras start pushing now, not at the next poll.
    s.reconcile().await.ok();
    one(s, slug, id).await
}

pub async fn renew(s: &MediaState, slug: &str, id: Uuid) -> Result<ViewerLease> {
    sqlx::query(
        "UPDATE media.leases l SET expires_at = now() + make_interval(secs => $3)
           FROM core.projects p
          WHERE l.id = $1 AND p.id = l.project_id AND p.slug = $2
            AND l.ended_at IS NULL AND NOT l.pinned AND l.expires_at > now()",
    )
    .bind(id)
    .bind(slug)
    .bind(s.config.lease_ttl.as_secs_f64())
    .execute(&s.db)
    .await?;
    one(s, slug, id).await
}

pub async fn end(s: &MediaState, slug: &str, id: Uuid) -> Result<()> {
    let done = sqlx::query(
        "UPDATE media.leases l SET ended_at = now()
           FROM core.projects p
          WHERE l.id = $1 AND p.id = l.project_id AND p.slug = $2 AND l.ended_at IS NULL",
    )
    .bind(id)
    .bind(slug)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such open lease"));
    }
    s.wake.notify_one();
    Ok(())
}

/// Mark lapsed leases ended, and forget ended ones after a day.
pub(crate) async fn expire(s: &MediaState) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE media.leases SET ended_at = expires_at
          WHERE ended_at IS NULL AND NOT pinned AND expires_at <= now()",
    )
    .execute(&s.db)
    .await?;
    sqlx::query("DELETE FROM media.leases WHERE ended_at < now() - interval '1 day'")
        .execute(&s.db)
        .await?;
    Ok(())
}

/// A short internal lease, e.g. to wake an idle camera for a snapshot.
pub(crate) async fn internal(s: &MediaState, slug: &str, camera: &str, why: &str) -> Result<Uuid> {
    let lease = create(
        s,
        slug,
        CreateLease {
            cameras: vec![camera.to_owned()],
            viewer: why.to_owned(),
            pinned: false,
        },
        "floor media",
    )
    .await?;
    Ok(lease.id)
}
