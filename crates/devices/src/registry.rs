//! The device registry: list, inspect, approve, revoke, label.

use floor::api::{Device, DeviceStatus, UpdateDevice};
use floor_core::{Error, Result};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

/// Colon-separated SHA-256 of the SEC1 public key: `3B:91:F0:…`.
pub fn fingerprint(sec1: &[u8]) -> String {
    Sha256::digest(sec1)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

pub(crate) fn parse_status(s: &str) -> DeviceStatus {
    match s {
        "active" => DeviceStatus::Active,
        "revoked" => DeviceStatus::Revoked,
        _ => DeviceStatus::Pending,
    }
}

#[derive(sqlx::FromRow)]
struct DeviceRow {
    id: Uuid,
    project: String,
    hardware_id: String,
    name: String,
    kind: String,
    status: String,
    public_key: Vec<u8>,
    labels: Json<serde_json::Map<String, serde_json::Value>>,
    claim_code_hint: Option<String>,
    claim_code_registered: bool,
    firmware_version: Option<String>,
    claimed_at: OffsetDateTime,
    approved_at: Option<OffsetDateTime>,
    approved_by: Option<String>,
    last_token_at: Option<OffsetDateTime>,
    token_count: i64,
    online: bool,
    connected_at: Option<OffsetDateTime>,
    last_seen_at: Option<OffsetDateTime>,
    client_ip: Option<String>,
    health: Option<Json<serde_json::Value>>,
    health_at: Option<OffsetDateTime>,
    type_version: Option<i32>,
}

impl From<DeviceRow> for Device {
    fn from(r: DeviceRow) -> Self {
        let mqtt_topics = format!("{}/{}/#", r.project, r.hardware_id);
        Self {
            id: r.id,
            key_fingerprint: fingerprint(&r.public_key),
            project: r.project,
            hardware_id: r.hardware_id,
            name: r.name,
            kind: r.kind,
            status: parse_status(&r.status),
            labels: r.labels.0,
            claim_code_hint: r.claim_code_hint,
            claim_code_registered: r.claim_code_registered,
            firmware_version: r.firmware_version,
            claimed_at: r.claimed_at,
            approved_at: r.approved_at,
            approved_by: r.approved_by,
            last_token_at: r.last_token_at,
            token_count: r.token_count,
            mqtt_topics,
            online: r.online,
            connected_at: r.connected_at,
            last_seen_at: r.last_seen_at,
            client_ip: r.client_ip,
            health: r.health.map(|h| h.0),
            health_at: r.health_at,
            type_version: r.type_version,
        }
    }
}

macro_rules! select_devices {
    ($tail:literal) => {
        concat!(
            "SELECT d.id, p.slug AS project, d.hardware_id, d.name, d.kind, d.status, d.public_key,
                    d.labels, d.claim_code_hint, d.claim_code_id IS NOT NULL AS claim_code_registered,
                    d.firmware_version, d.claimed_at, d.approved_at, d.approved_by, d.last_token_at,
                    d.token_count, d.online, d.connected_at, d.last_seen_at, d.client_ip,
                    d.health, d.health_at, d.type_version
             FROM devices.devices d JOIN core.projects p ON p.id = d.project_id ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool, project: Option<&str>, status: Option<&str>) -> Result<Vec<Device>> {
    if let Some(s) = status
        && !matches!(s, "pending" | "active" | "revoked")
    {
        return Err(Error::invalid("status must be pending, active or revoked"));
    }
    let rows: Vec<DeviceRow> = sqlx::query_as(select_devices!(
        "WHERE ($1::text IS NULL OR p.slug = $1) AND ($2::text IS NULL OR d.status = $2)
         ORDER BY p.slug, d.hardware_id"
    ))
    .bind(project)
    .bind(status)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<Device> {
    let row: Option<DeviceRow> = sqlx::query_as(select_devices!("WHERE d.id = $1"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("device not found"))
}

pub async fn update(db: &PgPool, id: Uuid, input: UpdateDevice) -> Result<Device> {
    if input.name.as_ref().is_some_and(|n| n.chars().count() > 100) {
        return Err(Error::invalid("name must be at most 100 characters"));
    }
    if input.kind.as_ref().is_some_and(|k| k.chars().count() > 40) {
        return Err(Error::invalid("type must be at most 40 characters"));
    }
    let done = sqlx::query(
        "UPDATE devices.devices SET name = COALESCE($2, name), kind = COALESCE($3, kind),
                labels = COALESCE($4, labels)
         WHERE id = $1",
    )
    .bind(id)
    .bind(input.name.as_deref().map(str::trim))
    .bind(input.kind.as_deref().map(str::trim))
    .bind(input.labels.map(Json))
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("device not found"));
    }
    get(db, id).await
}

/// Approve a pending device. With `fingerprint` (what the operator compared with the device),
/// only while the device still has that key, so a key swapped in meanwhile isn't approved.
pub async fn approve(
    db: &PgPool,
    id: Uuid,
    fingerprint: Option<&str>,
    actor: &str,
) -> Result<Device> {
    // Checked in the same statement as the approval, so nothing can change the key in between.
    let expected = fingerprint.map(|f| f.trim().replace(':', "").to_ascii_lowercase());
    let done = sqlx::query(
        "UPDATE devices.devices SET status = 'active', approved_at = now(), approved_by = $2,
                revoked_at = NULL
         WHERE id = $1 AND status = 'pending'
           AND ($3::text IS NULL OR encode(sha256(public_key), 'hex') = $3)",
    )
    .bind(id)
    .bind(actor)
    .bind(expected.as_deref())
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        let d = get(db, id).await?;
        if fingerprint.is_some() && d.status == floor::api::DeviceStatus::Pending {
            return Err(Error::conflict(
                "the device's key changed since you looked; check the new fingerprint before approving",
            ));
        }
        return Err(Error::conflict(format!(
            "only pending devices can be approved; this one is {:?}",
            d.status
        )));
    }
    tracing::info!(device = %id, %actor, "device approved");
    let (project_id, hardware_id): (Uuid, String) =
        sqlx::query_as("SELECT project_id, hardware_id FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_one(db)
            .await?;
    let mut conn = db.acquire().await?;
    crate::provisioning::log(
        &mut conn,
        crate::provisioning::Event {
            project_id,
            hardware_id: &hardware_id,
            device_id: Some(id),
            group_id: None,
            outcome: floor::api::EnrollmentOutcome::Approved,
            detail: "Approved after checking its key fingerprint.",
            actor: Some(actor),
        },
    )
    .await?;
    drop(conn);
    get(db, id).await
}

/// Told the MQTT username (`<project>:<hardware_id>`) of a device revoked or deleted, so its
/// connection ends at once rather than when its token expires.
type Removed = Box<dyn Fn(&str) + Send + Sync>;
static ON_REMOVED: std::sync::OnceLock<Removed> = std::sync::OnceLock::new();

/// Set (once) what happens to a revoked or deleted device's connection.
pub fn on_removed(f: impl Fn(&str) + Send + Sync + 'static) {
    let _ = ON_REMOVED.set(Box::new(f));
}

fn removed(project: &str, hardware_id: &str) {
    if let Some(f) = ON_REMOVED.get() {
        f(&format!("{project}:{hardware_id}"));
    }
}

/// Reject a pending claim or revoke an active device. It can't get new tokens, and is
/// disconnected from MQTT at once.
pub async fn revoke(db: &PgPool, id: Uuid, actor: &str) -> Result<Device> {
    let done = sqlx::query(
        "UPDATE devices.devices SET status = 'revoked', revoked_at = now() WHERE id = $1",
    )
    .bind(id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("device not found"));
    }
    tracing::info!(device = %id, %actor, "device revoked");
    let d = get(db, id).await?;
    removed(&d.project, &d.hardware_id);
    Ok(d)
}

pub async fn delete(db: &PgPool, id: Uuid) -> Result<()> {
    let gone: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM devices.devices d USING core.projects p
          WHERE d.id = $1 AND p.id = d.project_id
         RETURNING p.slug, d.hardware_id",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let (project, hardware_id) = gone.ok_or_else(|| Error::not_found("device not found"))?;
    removed(&project, &hardware_id);
    Ok(())
}
