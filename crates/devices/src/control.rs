//! Device configuration (desired vs reported) and commands with acks.
//!
//! - Floor publishes the desired config, retained, on `<project>/<device>/config` as
//!   `{"version": 14, "config": {...}}`; a device gets it on every connect.
//! - The device publishes what it is actually running on `<project>/<device>/state`, either the
//!   settings object itself or `{"version": 14, "config": {...}}`.
//! - Commands go out on `<project>/<device>/cmd` as `{"id", "name", "args", "expires_at"}`; the
//!   device answers on `<project>/<device>/cmd/ack` with `{"id", "ok", "result"?, "error"?}`.
//!   Without an answer within the command's timeout it counts as timed out.
//!
//! This module keeps the records; floord's MQTT bridge does the publishing.

use floor::api::{Command, CommandStatus, ConfigSetting, DeviceConfig, PatchConfig, SendCommand};
use floor_core::{Error, Result};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

const MAX_CONFIG_BYTES: usize = 64 * 1024;
const MAX_ARGS_BYTES: usize = 16 * 1024;
const DEFAULT_TIMEOUT: u32 = 30;
const KEEP_DAYS: i32 = 30;

/// A settings object as stored.
type Settings = Json<Map<String, Value>>;

pub fn config_topic(project: &str, hw: &str) -> String {
    format!("{project}/{hw}/config")
}

pub fn command_topic(project: &str, hw: &str) -> String {
    format!("{project}/{hw}/cmd")
}

/// What Floor publishes (retained) for a device's desired config.
pub fn config_message(version: i32, desired: &Map<String, Value>) -> Value {
    json!({ "version": version, "config": desired })
}

#[derive(sqlx::FromRow)]
struct ConfigRow {
    hardware_id: String,
    desired_version: i32,
    desired: Json<Map<String, Value>>,
    desired_at: Option<OffsetDateTime>,
    desired_by: Option<String>,
    reported: Option<Json<Map<String, Value>>>,
    reported_at: Option<OffsetDateTime>,
}

fn build(r: ConfigRow) -> DeviceConfig {
    let desired = r.desired.0;
    let reported = r.reported.map(|j| j.0);
    let mut keys: Vec<&String> = desired.keys().collect();
    if let Some(rep) = &reported {
        keys.extend(rep.keys().filter(|k| !desired.contains_key(*k)));
    }
    let settings: Vec<ConfigSetting> = keys
        .into_iter()
        .map(|k| {
            let d = desired.get(k).cloned();
            let rep = reported.as_ref().and_then(|m| m.get(k)).cloned();
            ConfigSetting {
                in_sync: d.is_none() || d == rep,
                key: k.clone(),
                desired: d,
                reported: rep,
            }
        })
        .collect();
    let behind = settings.iter().any(|s| !s.in_sync);
    DeviceConfig {
        device: r.hardware_id,
        version: r.desired_version,
        pending_since: if behind { r.desired_at } else { None },
        desired,
        reported,
        desired_at: r.desired_at,
        desired_by: r.desired_by,
        reported_at: r.reported_at,
        settings,
    }
}

macro_rules! select_config {
    ($tail:literal) => {
        concat!(
            "SELECT d.hardware_id, d.desired_version, d.desired, d.desired_at, d.desired_by,
                    d.reported, d.reported_at
             FROM devices.devices d JOIN core.projects p ON p.id = d.project_id ",
            $tail
        )
    };
}

pub async fn config(db: &PgPool, slug: &str, hw: &str) -> Result<DeviceConfig> {
    let row: Option<ConfigRow> =
        sqlx::query_as(select_config!("WHERE p.slug = $1 AND d.hardware_id = $2"))
            .bind(slug)
            .bind(hw)
            .fetch_optional(db)
            .await?;
    row.map(build)
        .ok_or_else(|| Error::not_found(format!("no device {hw:?} in project {slug:?}")))
}

fn check_key(k: &str) -> Result<()> {
    if (1..=64).contains(&k.len()) && !k.chars().any(char::is_control) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "setting names are 1-64 characters with no control characters, not {k:?}"
        )))
    }
}

/// Apply `patch` to the desired config; returns the new config and the message to publish.
pub async fn patch_config(
    db: &PgPool,
    slug: &str,
    hw: &str,
    patch: PatchConfig,
    actor: &str,
) -> Result<(DeviceConfig, Value)> {
    for k in patch.set.keys().chain(patch.remove.iter()) {
        check_key(k)?;
    }
    let mut tx = db.begin().await?;
    let current: Option<(Uuid, String, Settings)> = sqlx::query_as(
        "SELECT d.id, d.status, d.desired FROM devices.devices d
         JOIN core.projects p ON p.id = d.project_id
         WHERE p.slug = $1 AND d.hardware_id = $2 FOR UPDATE OF d",
    )
    .bind(slug)
    .bind(hw)
    .fetch_optional(&mut *tx)
    .await?;
    let (id, status, Json(mut desired)) =
        current.ok_or_else(|| Error::not_found(format!("no device {hw:?} in project {slug:?}")))?;
    if status == "revoked" {
        return Err(Error::conflict("this device is revoked"));
    }
    for k in &patch.remove {
        desired.remove(k);
    }
    desired.extend(patch.set);
    if serde_json::to_vec(&desired).map_or(0, |v| v.len()) > MAX_CONFIG_BYTES {
        return Err(Error::invalid("a device's config is at most 64 KiB"));
    }
    let version: i32 = sqlx::query_scalar(
        "UPDATE devices.devices SET desired = $2, desired_version = desired_version + 1,
                desired_at = now(), desired_by = $3
         WHERE id = $1 RETURNING desired_version",
    )
    .bind(id)
    .bind(Json(&desired))
    .bind(actor)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(device = %hw, project = %slug, version, %actor, "desired config changed");
    let message = config_message(version, &desired);
    Ok((config(db, slug, hw).await?, message))
}

/// Every device's desired config as (topic, message), to publish again after the broker restarts
/// (the broker keeps them too, but desired config is the source of truth).
pub async fn all_desired(db: &PgPool) -> Result<Vec<(String, Value)>> {
    let rows: Vec<(String, String, i32, Settings)> = sqlx::query_as(
        "SELECT p.slug, d.hardware_id, d.desired_version, d.desired
         FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
         WHERE d.desired_version > 0 AND d.status <> 'revoked'",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slug, hw, v, Json(d))| (config_topic(&slug, &hw), config_message(v, &d)))
        .collect())
}

/// The device reported the config it runs. Returns its id when the device exists.
pub async fn set_reported(
    db: &PgPool,
    slug: &str,
    hw: &str,
    state: &Value,
    at: OffsetDateTime,
) -> Result<Option<Uuid>> {
    // Either the settings object, or {"version": n, "config": {...}}.
    let settings = match state.get("config") {
        Some(Value::Object(c)) => c.clone(),
        _ => match state {
            Value::Object(o) => o.clone(),
            _ => return Ok(None),
        },
    };
    if serde_json::to_vec(&settings).map_or(0, |v| v.len()) > MAX_CONFIG_BYTES {
        return Ok(None);
    }
    Ok(sqlx::query_scalar(
        "UPDATE devices.devices d SET reported = $3, reported_at = $4
         FROM core.projects p
         WHERE p.id = d.project_id AND p.slug = $1 AND d.hardware_id = $2
         RETURNING d.id",
    )
    .bind(slug)
    .bind(hw)
    .bind(Json(&settings))
    .bind(at)
    .fetch_optional(db)
    .await?)
}

#[derive(sqlx::FromRow)]
struct CommandRow {
    id: Uuid,
    hardware_id: String,
    name: String,
    args: Json<Value>,
    status: String,
    timeout_secs: i32,
    sent_at: OffsetDateTime,
    sent_by: String,
    answered_at: Option<OffsetDateTime>,
    result: Option<Json<Value>>,
    error: Option<String>,
}

impl From<CommandRow> for Command {
    fn from(r: CommandRow) -> Self {
        Self {
            id: r.id,
            device: r.hardware_id,
            name: r.name,
            args: r.args.0,
            status: match r.status.as_str() {
                "acked" => CommandStatus::Acked,
                "failed" => CommandStatus::Failed,
                "timed_out" => CommandStatus::TimedOut,
                _ => CommandStatus::Sent,
            },
            timeout_secs: r.timeout_secs,
            sent_at: r.sent_at,
            sent_by: r.sent_by,
            answered_at: r.answered_at,
            result: r.result.map(|j| j.0),
            error: r.error,
        }
    }
}

macro_rules! select_commands {
    ($tail:literal) => {
        concat!(
            "SELECT c.id, d.hardware_id, c.name, c.args, c.status, c.timeout_secs, c.sent_at,
                    c.sent_by, c.answered_at, c.result, c.error
             FROM devices.commands c JOIN devices.devices d ON d.id = c.device_id
             JOIN core.projects p ON p.id = d.project_id ",
            $tail
        )
    };
}

fn check_name(name: &str) -> Result<()> {
    let ok = (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "command names are 1-64 chars of a-z, 0-9, '.', '_' and '-', not {name:?}"
        )))
    }
}

/// Record a command to send; returns it with the topic and message to publish. Refuses devices
/// that aren't active and online (the command would only time out).
pub async fn create_command(
    db: &PgPool,
    slug: &str,
    hw: &str,
    input: SendCommand,
    actor: &str,
) -> Result<(Command, String, Value)> {
    check_name(&input.name)?;
    let timeout = input.timeout_secs.unwrap_or(DEFAULT_TIMEOUT);
    if !(1..=3600).contains(&timeout) {
        return Err(Error::invalid("timeout_secs must be 1-3600"));
    }
    let args = if input.args.is_null() {
        json!({})
    } else {
        input.args
    };
    if serde_json::to_vec(&args).map_or(0, |v| v.len()) > MAX_ARGS_BYTES {
        return Err(Error::invalid("command args are at most 16 KiB"));
    }
    let device: Option<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT d.id, d.status, d.online FROM devices.devices d
         JOIN core.projects p ON p.id = d.project_id WHERE p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(slug)
    .bind(hw)
    .fetch_optional(db)
    .await?;
    let (device_id, status, online) =
        device.ok_or_else(|| Error::not_found(format!("no device {hw:?} in project {slug:?}")))?;
    if status != "active" {
        return Err(Error::conflict(format!(
            "the device is {status}, not active"
        )));
    }
    if !online {
        return Err(Error::conflict(
            "the device is offline; send the command when it is connected",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO devices.commands (id, device_id, name, args, status, timeout_secs, sent_by)
         VALUES ($1, $2, $3, $4, 'sent', $5, $6)",
    )
    .bind(id)
    .bind(device_id)
    .bind(&input.name)
    .bind(Json(&args))
    .bind(i32::try_from(timeout).unwrap_or(30))
    .bind(actor)
    .execute(db)
    .await?;
    let cmd = command(db, id).await?;
    let expires = cmd.sent_at + time::Duration::seconds(i64::from(timeout));
    let message = json!({
        "id": id, "name": cmd.name, "args": cmd.args,
        "sent_at": cmd.sent_at.unix_timestamp(), "expires_at": expires.unix_timestamp(),
    });
    tracing::info!(device = %hw, project = %slug, command = %cmd.name, %actor, "command sent");
    Ok((cmd, command_topic(slug, hw), message))
}

async fn command(db: &PgPool, id: Uuid) -> Result<Command> {
    let row: CommandRow = sqlx::query_as(select_commands!("WHERE c.id = $1"))
        .bind(id)
        .fetch_one(db)
        .await?;
    Ok(row.into())
}

/// The command couldn't be published; it won't be answered.
pub async fn mark_unsent(db: &PgPool, id: Uuid, why: &str) -> Result<()> {
    sqlx::query(
        "UPDATE devices.commands SET status = 'failed', answered_at = now(), error = $2
         WHERE id = $1 AND status = 'sent'",
    )
    .bind(id)
    .bind(why)
    .execute(db)
    .await?;
    Ok(())
}

/// The device answered on `cmd/ack`. Returns the updated command when it matched one of this
/// device's commands still waiting.
pub async fn ack(
    db: &PgPool,
    slug: &str,
    hw: &str,
    payload: &Value,
    at: OffsetDateTime,
) -> Result<Option<Command>> {
    let Some(id) = payload["id"].as_str().and_then(|s| s.parse::<Uuid>().ok()) else {
        return Ok(None);
    };
    let ok = payload["ok"]
        .as_bool()
        .unwrap_or(payload.get("error").is_none());
    let error: Option<String> = payload["error"]
        .as_str()
        .map(|e| e.chars().take(2000).collect())
        .or_else(|| (!ok).then(|| "the device reported a failure".to_owned()));
    let result = payload.get("result").cloned();
    let updated: Option<Uuid> = sqlx::query_scalar(
        "UPDATE devices.commands c SET status = $4, answered_at = $5, result = $6, error = $7
         FROM devices.devices d, core.projects p
         WHERE c.device_id = d.id AND p.id = d.project_id AND p.slug = $1 AND d.hardware_id = $2
           AND c.id = $3 AND c.status = 'sent'
         RETURNING c.id",
    )
    .bind(slug)
    .bind(hw)
    .bind(id)
    .bind(if ok { "acked" } else { "failed" })
    .bind(at)
    .bind(result.map(Json))
    .bind(error)
    .fetch_optional(db)
    .await?;
    match updated {
        Some(id) => Ok(Some(command(db, id).await?)),
        None => Ok(None),
    }
}

pub async fn commands(
    db: &PgPool,
    slug: &str,
    hw: &str,
    limit: Option<i64>,
) -> Result<Vec<Command>> {
    config(db, slug, hw).await?;
    let rows: Vec<CommandRow> = sqlx::query_as(select_commands!(
        "WHERE p.slug = $1 AND d.hardware_id = $2 ORDER BY c.sent_at DESC LIMIT $3"
    ))
    .bind(slug)
    .bind(hw)
    .bind(limit.unwrap_or(20).clamp(1, 200))
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Commands nobody answered in time; returns them (with project) so they can be announced.
pub async fn expire_commands(db: &PgPool) -> Result<Vec<(String, Command)>> {
    // One statement: expire, then read them back together (not one query per command).
    let ids: Vec<(Uuid, String)> = sqlx::query_as(
        "UPDATE devices.commands c SET status = 'timed_out', answered_at = now()
         FROM devices.devices d, core.projects p
         WHERE c.device_id = d.id AND p.id = d.project_id AND c.status = 'sent'
           AND c.sent_at + make_interval(secs => c.timeout_secs) < now()
         RETURNING c.id, p.slug",
    )
    .fetch_all(db)
    .await?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let wanted: Vec<Uuid> = ids.iter().map(|(id, _)| *id).collect();
    let rows: Vec<CommandRow> = sqlx::query_as(select_commands!("WHERE c.id = ANY($1)"))
        .bind(&wanted)
        .fetch_all(db)
        .await?;
    let slugs: std::collections::HashMap<Uuid, String> = ids.into_iter().collect();
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let c: Command = r.into();
            slugs.get(&c.id).map(|s| (s.clone(), c))
        })
        .collect())
}

/// Drop commands older than 30 days.
pub async fn prune(db: &PgPool) -> Result<u64> {
    let done = sqlx::query(
        "DELETE FROM devices.commands WHERE sent_at < now() - make_interval(days => $1)",
    )
    .bind(KEEP_DAYS)
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(desired: Value, reported: Option<Value>) -> ConfigRow {
        let obj = |v: Value| match v {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        ConfigRow {
            hardware_id: "SL-GW-1".into(),
            desired_version: 14,
            desired: Json(obj(desired)),
            desired_at: Some(OffsetDateTime::UNIX_EPOCH),
            desired_by: None,
            reported: reported.map(|r| Json(obj(r))),
            reported_at: None,
        }
    }

    #[test]
    fn settings_compare_desired_and_reported() {
        let c = build(row(
            json!({ "telemetry_interval_s": 60, "schedule_version": 14 }),
            Some(json!({ "telemetry_interval_s": 60, "schedule_version": 13, "lora.sf": 10 })),
        ));
        assert_eq!(c.settings.len(), 3);
        let by = |k: &str| c.settings.iter().find(|s| s.key == k).unwrap().in_sync;
        assert!(by("telemetry_interval_s"));
        assert!(!by("schedule_version"));
        assert!(by("lora.sf"), "reported-only settings aren't pending");
        assert!(c.pending_since.is_some());

        let c = build(row(json!({ "a": 1 }), None));
        assert!(!c.settings[0].in_sync, "nothing reported yet");
        let c = build(row(json!({}), None));
        assert!(c.pending_since.is_none());
    }

    #[test]
    fn command_names() {
        assert!(check_name("relay.set").is_ok());
        assert!(check_name("reboot").is_ok());
        assert!(check_name("Reboot").is_err());
        assert!(check_name("").is_err());
    }
}
