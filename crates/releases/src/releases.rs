//! Releases: announced by CI with the file's hash and signature, uploaded straight to blob
//! storage through a signed URL, then verified by Floor (hash, size and signature, read back from
//! storage) before anything can roll out.

use base64::Engine;
use floor::api::{
    CreateRelease, CreatedRelease, DeviceUpdate, DownloadUrlRequest, Release, ReleaseDetail,
    ReleaseEvent, ReleaseKind, ReleaseStatus, RolloutDevice, UploadUrlRequest,
};
use floor_core::{Error, Result, projects};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{ReleasesState, keys, rollout};

/// Largest artifact (a Jetson bundle is a few hundred MB).
pub const MAX_BYTES: i64 = 4 * 1024 * 1024 * 1024;

#[derive(sqlx::FromRow)]
pub(crate) struct ReleaseRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project: String,
    pub target: String,
    pub kind: String,
    pub version: String,
    pub channel: String,
    pub notes: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub signature: Vec<u8>,
    pub blob_key: String,
    pub status: String,
    pub problem: Option<String>,
    pub signed_by: Option<String>,
    pub uploaded_by: String,
    pub created_at: OffsetDateTime,
}

const SELECT: &str = "SELECT r.id, r.project_id, p.slug AS project, r.target, r.kind, r.version,
        r.channel, r.notes, r.size_bytes, r.sha256, r.signature, r.blob_key, r.status, r.problem,
        k.name AS signed_by, r.uploaded_by, r.created_at
   FROM releases.releases r
   JOIN core.projects p ON p.id = r.project_id
   LEFT JOIN releases.signing_keys k ON k.id = r.key_id ";

pub(crate) async fn row(s: &ReleasesState, slug: &str, id: Uuid) -> Result<ReleaseRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE p.slug = $1 AND r.id = $2"
    )))
    .bind(slug)
    .bind(id)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such release"))
}

pub(crate) fn kind_str(k: ReleaseKind) -> &'static str {
    match k {
        ReleaseKind::Firmware => "firmware",
        ReleaseKind::Model => "model",
    }
}

async fn to_api(s: &ReleasesState, r: ReleaseRow) -> Result<Release> {
    let rollout = rollout::summary(s, r.id).await?;
    Ok(Release {
        id: r.id,
        project: r.project,
        target: r.target,
        kind: if r.kind == "model" {
            ReleaseKind::Model
        } else {
            ReleaseKind::Firmware
        },
        version: r.version,
        channel: r.channel,
        notes: r.notes,
        size_bytes: r.size_bytes,
        sha256: r.sha256,
        status: match r.status.as_str() {
            "verified" => ReleaseStatus::Verified,
            "rejected" => ReleaseStatus::Rejected,
            _ => ReleaseStatus::Pending,
        },
        problem: r.problem,
        signed_by: r.signed_by,
        uploaded_by: r.uploaded_by,
        created_at: r.created_at,
        rollout,
    })
}

pub async fn list(s: &ReleasesState, project: Option<&str>) -> Result<Vec<Release>> {
    let rows: Vec<ReleaseRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1) ORDER BY r.created_at DESC"
    )))
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(to_api(s, r).await?);
    }
    Ok(out)
}

#[derive(sqlx::FromRow)]
struct DeviceRow {
    device: String,
    name: String,
    ring: i32,
    state: String,
    progress: Option<i32>,
    from_version: Option<String>,
    error: Option<String>,
    updated_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
struct UpdateRow {
    release: Uuid,
    version: String,
    kind: String,
    state: String,
    progress: Option<i32>,
    from_version: Option<String>,
    error: Option<String>,
    updated_at: OffsetDateTime,
}

pub async fn detail(s: &ReleasesState, slug: &str, id: Uuid) -> Result<ReleaseDetail> {
    let release = to_api(s, row(s, slug, id).await?).await?;
    let devices: Vec<DeviceRow> = sqlx::query_as(
        "SELECT d.hardware_id AS device, d.name, t.ring, t.state, t.progress, t.from_version,
                t.error, t.updated_at
           FROM releases.targets t JOIN devices.devices d ON d.id = t.device_id
          WHERE t.release_id = $1 ORDER BY t.ring, d.hardware_id",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    let timeline: Vec<(OffsetDateTime, String, Option<String>)> = sqlx::query_as(
        "SELECT at, message, actor FROM releases.events WHERE release_id = $1 ORDER BY id DESC LIMIT 200",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    Ok(ReleaseDetail {
        release,
        devices: devices
            .into_iter()
            .map(|d| RolloutDevice {
                device: d.device,
                name: d.name,
                ring: d.ring,
                state: d.state,
                progress: d.progress,
                from_version: d.from_version,
                error: d.error,
                updated_at: d.updated_at,
            })
            .collect(),
        timeline: timeline
            .into_iter()
            .map(|(at, message, actor)| ReleaseEvent { at, message, actor })
            .collect(),
    })
}

/// The releases whose rollouts covered this device (by hardware ID or record ID), newest first.
pub async fn for_device(s: &ReleasesState, slug: &str, device: &str) -> Result<Vec<DeviceUpdate>> {
    let found: Option<Uuid> = sqlx::query_scalar(
        "SELECT d.id FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE p.slug = $1 AND (d.hardware_id = $2 OR d.id::text = $2)",
    )
    .bind(slug)
    .bind(device)
    .fetch_optional(&s.db)
    .await?;
    let id = found.ok_or_else(|| Error::not_found("no such device"))?;
    let rows: Vec<UpdateRow> = sqlx::query_as(
        "SELECT r.id AS release, r.version, r.kind, t.state, t.progress, t.from_version, t.error,
                t.updated_at
           FROM releases.targets t JOIN releases.releases r ON r.id = t.release_id
          WHERE t.device_id = $1 ORDER BY t.updated_at DESC, r.created_at DESC LIMIT 20",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| DeviceUpdate {
            release: r.release,
            version: r.version,
            kind: r.kind,
            state: r.state,
            progress: r.progress,
            from_version: r.from_version,
            error: r.error,
            updated_at: r.updated_at,
        })
        .collect())
}

pub(crate) async fn event(s: &ReleasesState, id: Uuid, message: &str, actor: Option<&str>) {
    let r =
        sqlx::query("INSERT INTO releases.events (release_id, message, actor) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(message)
            .bind(actor)
            .execute(&s.db)
            .await;
    if let Err(e) = r {
        tracing::warn!(release = %id, error = %e, "recording a release event failed");
    }
}

fn check_token(what: &str, v: &str, max: usize, extra: &[char]) -> Result<()> {
    let ok = !v.is_empty()
        && v.len() <= max
        && v.starts_with(|c: char| c.is_ascii_alphanumeric())
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c));
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!("{what} {v:?} isn't valid")))
    }
}

pub async fn create(
    s: &ReleasesState,
    slug: &str,
    input: CreateRelease,
    by: &str,
) -> Result<CreatedRelease> {
    let target = input.target.trim().to_owned();
    check_token("target", &target, 40, &['.', '_', '-'])?;
    if target.chars().any(|c| c.is_ascii_uppercase()) {
        return Err(Error::invalid(
            "target is the device type in lowercase, e.g. sl-gateway",
        ));
    }
    let version = input.version.trim().to_owned();
    check_token("version", &version, 64, &['.', '_', '+', '-'])?;
    if !matches!(input.channel.as_str(), "stable" | "beta") {
        return Err(Error::invalid("channel is stable or beta"));
    }
    if !(1..=MAX_BYTES).contains(&input.size_bytes) {
        return Err(Error::invalid("size_bytes is the file's size, up to 4 GB"));
    }
    let sha = input.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::invalid("sha256 is the file's SHA-256 in hex"));
    }
    let sig = base64::engine::general_purpose::STANDARD
        .decode(input.signature.trim())
        .map_err(|_| Error::invalid("signature must be base64"))?;
    let parsed = keys::signature(&sig)
        .ok_or_else(|| Error::invalid("signature isn't an ECDSA P-256 signature (DER or r||s)"))?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let active = keys::active(&s.db, project_id).await?;
    if active.is_empty() {
        return Err(Error::invalid(format!(
            "{slug} has no signing key; add one with `floor releases keys add`"
        )));
    }
    // Catch a wrong key or hash now, before the upload.
    let digest = hex::decode(&sha).expect("checked hex");
    if !active
        .iter()
        .any(|(_, _, k)| keys::verifies(k, &digest, &parsed))
    {
        return Err(Error::invalid(format!(
            "the signature doesn't match the SHA-256 under any of {slug}'s signing keys"
        )));
    }
    let Some(data) = &s.data else {
        return Err(Error::invalid("releases need blob storage (data.blob)"));
    };
    let kind = kind_str(input.kind);
    let id = Uuid::now_v7();
    let blob_key = format!("releases/{target}/{kind}/{version}/{id}");
    sqlx::query(
        "INSERT INTO releases.releases
             (id, project_id, target, kind, version, channel, notes, size_bytes, sha256, signature,
              blob_key, uploaded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(id)
    .bind(project_id)
    .bind(&target)
    .bind(kind)
    .bind(&version)
    .bind(&input.channel)
    .bind(input.notes.trim())
    .bind(input.size_bytes)
    .bind(&sha)
    .bind(&sig)
    .bind(&blob_key)
    .bind(by)
    .execute(&s.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict(format!("{target} {kind} {version} already exists"))
        }
        _ => e.into(),
    })?;
    let upload = match floor_data::blob::upload_url(
        data,
        slug,
        UploadUrlRequest {
            key: blob_key,
            // The announced size: the store takes no other.
            size: Some(u64::try_from(input.size_bytes).unwrap_or(0)),
            content_type: None,
            expires_in: Some(6 * 3600),
        },
    )
    .await
    {
        Ok(u) => u,
        Err(e) => {
            // No URL (the project's storage is full, say): the release isn't left announced
            // with nothing able to fill it, holding its version.
            let _ = sqlx::query("DELETE FROM releases.releases WHERE id = $1")
                .bind(id)
                .execute(&s.db)
                .await;
            return Err(e);
        }
    };
    event(
        s,
        id,
        &format!("Announced {target} {version} ({kind}, {})", input.channel),
        Some(by),
    )
    .await;
    Ok(CreatedRelease {
        release: to_api(s, row(s, slug, id).await?).await?,
        upload,
    })
}

/// Read the upload back from storage and check size, hash and signature. A large file can take
/// longer than a request may: after 20 seconds this answers with the release as it is (still
/// pending) and the check carries on; ask again for the result.
pub async fn verify(s: &ReleasesState, slug: &str, id: Uuid) -> Result<Release> {
    let r = row(s, slug, id).await?;
    if r.status == "verified" {
        return to_api(s, r).await;
    }
    let first = {
        let mut g = s.verifying.lock().expect("verifying lock");
        g.insert(id)
    };
    if !first {
        return to_api(s, r).await;
    }
    let (s2, slug2) = (s.clone(), slug.to_owned());
    let task = tokio::spawn(async move {
        // Taken off the list however the check ends, a panic included.
        struct Done(ReleasesState, Uuid);
        impl Drop for Done {
            fn drop(&mut self) {
                if let Ok(mut g) = self.0.verifying.lock() {
                    g.remove(&self.1);
                }
            }
        }
        let _done = Done(s2.clone(), id);
        verify_now(&s2, &slug2, id).await
    });
    match tokio::time::timeout(std::time::Duration::from_secs(20), task).await {
        Ok(joined) => {
            joined.map_err(|e| Error::Internal(anyhow::anyhow!("verifying stopped: {e}")))?
        }
        Err(_) => to_api(s, row(s, slug, id).await?).await,
    }
}

async fn verify_now(s: &ReleasesState, slug: &str, id: Uuid) -> Result<Release> {
    let r = row(s, slug, id).await?;
    let Some(data) = &s.data else {
        return Err(Error::invalid("releases need blob storage (data.blob)"));
    };
    let url = floor_data::blob::download_url(
        data,
        slug,
        DownloadUrlRequest {
            key: r.blob_key.clone(),
            expires_in: Some(3600),
            filename: None,
        },
    )
    .await?;
    let mut res = s
        .http
        .get(&url.url)
        .send()
        .await
        .map_err(|e| Error::Internal(anyhow::anyhow!("reading the upload: {e}")))?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(Error::Conflict(
            "nothing has been uploaded yet; PUT the file to the upload URL".into(),
        ));
    }
    if !res.status().is_success() {
        return Err(Error::Internal(anyhow::anyhow!(
            "storage answered {}",
            res.status()
        )));
    }
    let etag = res
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut hasher = Sha256::new();
    let mut size: i64 = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|e| Error::Internal(anyhow::anyhow!("reading the upload: {e}")))?
    {
        size += chunk.len() as i64;
        hasher.update(&chunk);
    }
    let digest = hasher.finalize();
    let problem = if size != r.size_bytes {
        Some(format!(
            "the upload is {size} bytes, not the announced {}",
            r.size_bytes
        ))
    } else if hex::encode(digest) != r.sha256 {
        Some("the upload's SHA-256 doesn't match the announced one".to_owned())
    } else {
        None
    };
    let signer = match (&problem, keys::signature(&r.signature)) {
        (None, Some(sig)) => keys::active(&s.db, r.project_id)
            .await?
            .into_iter()
            .find(|(_, _, k)| keys::verifies(k, &digest, &sig))
            .map(|(id, name, _)| (id, name)),
        _ => None,
    };
    let problem = problem.or_else(|| {
        signer
            .is_none()
            .then(|| "the signature doesn't match under any active signing key".to_owned())
    });
    match (&problem, &signer) {
        (None, Some((key_id, name))) => {
            sqlx::query(
                "UPDATE releases.releases SET status = 'verified', problem = NULL, key_id = $2,
                        verified_at = now(), etag = $3 WHERE id = $1",
            )
            .bind(id)
            .bind(key_id)
            .bind(&etag)
            .execute(&s.db)
            .await?;
            event(s, id, &format!("Verified: signed by {name}"), None).await;
        }
        _ => {
            let p = problem.unwrap_or_default();
            sqlx::query(
                "UPDATE releases.releases SET status = 'rejected', problem = $2 WHERE id = $1",
            )
            .bind(id)
            .bind(&p)
            .execute(&s.db)
            .await?;
            event(s, id, &format!("Rejected: {p}"), None).await;
        }
    }
    to_api(s, row(s, slug, id).await?).await
}

/// Delete a release that isn't rolling out (its file too).
pub async fn delete(s: &ReleasesState, slug: &str, id: Uuid, by: &str) -> Result<()> {
    let r = row(s, slug, id).await?;
    if let Some(ro) = rollout::summary(s, id).await?
        && matches!(
            ro.state,
            floor::api::RolloutState::Rolling | floor::api::RolloutState::Paused
        )
    {
        return Err(Error::conflict("abort the rollout first"));
    }
    if let Some(data) = &s.data {
        let _ = floor_data::blob::delete(data, slug, &r.blob_key, by).await;
    }
    sqlx::query("DELETE FROM releases.releases WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok(())
}
