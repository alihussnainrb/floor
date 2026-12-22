//! Telemetry ingest: rules that turn MQTT messages into rows in a project's own database.
//!
//! A rule names a topic filter in the project's prefix (`sl/+/telemetry`), a table, and the
//! columns to fill from the JSON payload. Floor creates the table owned by the project's role,
//! as a TimescaleDB hypertable (with an optional retention policy) when the extension is
//! installed there. Every row gets `time` (the payload's time field, or when Floor received it)
//! and `device` (the topic's second level).
//!
//! floord's MQTT bridge offers each message here; matching rows wait in memory and are written
//! once a second in one `INSERT … SELECT FROM jsonb_to_recordset(…)` per rule.
//!
//! Across a restart nothing floord has taken is lost: the rules are loaded ([`load`]) before the
//! broker takes connections, and [`shutdown`] writes what's waiting after the broker has closed
//! them. While the project's database is unreachable rows keep waiting (within the same limits)
//! instead of being dropped, and are written once it's back.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use floor::api::{IngestColumn, IngestRule, PutIngestRule, TestIngest};
use floor_core::mqtt::{topic_matches, valid_filter};
use floor_core::{Error, Result, projects};
use serde_json::{Map, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::types::Json;
use sqlx::{Connection as _, PgConnection, PgPool};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::DataState;
use crate::sql::{exec, ident};

const FLUSH_EVERY: Duration = Duration::from_secs(1);
const RELOAD_EVERY: Duration = Duration::from_secs(10);
/// Rows a rule may hold in memory before new ones are dropped (the database is falling behind).
const MAX_BUFFERED: usize = 20_000;
/// … and at most this many bytes per rule.
const MAX_BUFFERED_BYTES: usize = 16 * 1024 * 1024;
/// The longest text or JSON value stored in one column.
const MAX_VALUE_BYTES: usize = 16 * 1024;
const RESERVED: &[&str] = &["time", "device"];

/// Postgres type for each column kind.
fn sql_type(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "double" => "double precision",
        "bigint" => "bigint",
        "integer" => "integer",
        "boolean" => "boolean",
        "text" => "text",
        "jsonb" => "jsonb",
        "timestamptz" => "timestamptz",
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct Compiled {
    project: String,
    name: String,
    topic: String,
    table: String,
    columns: Vec<IngestColumn>,
    time_field: Option<String>,
    database: String,
}

#[derive(Default)]
struct Pending {
    rows: Vec<Value>,
    /// About how many bytes `rows` hold: the buffer is bounded by size too, not only count.
    bytes: usize,
    rejected: u64,
    last_error: Option<String>,
}

/// How long a batch may wait for a rule's rows to be written before going on without room
/// (and losing its rows to the rule, counted).
const WAIT_FOR_ROOM: Duration = Duration::from_secs(30);

impl Pending {
    /// Keep a row, or drop it (counted) when the rule already holds as much as it may.
    fn push(&mut self, row: Value) {
        let size = row.to_string().len();
        if self.rows.len() < MAX_BUFFERED && self.bytes + size <= MAX_BUFFERED_BYTES {
            self.bytes += size;
            self.rows.push(row);
        } else {
            self.rejected += 1;
            self.last_error = Some("dropped: the database is falling behind".into());
        }
    }
}

#[derive(Default)]
pub struct Ingest {
    /// Enabled rules by project.
    rules: RwLock<HashMap<String, Vec<Compiled>>>,
    loaded: Mutex<Option<Instant>>,
    pending: Mutex<HashMap<(String, String), Pending>>,
    /// Rules without room, and since when ([`wait_for_room`]).
    stuck: Mutex<HashMap<(String, String), Instant>>,
    /// One flush at a time, so the last one at shutdown waits for a write already under way.
    flushing: tokio::sync::Mutex<()>,
    /// One small pool per project database, logged in as the project's role. Keyed with the
    /// sealed password too, so a rotated password gets a new pool.
    pools: Mutex<HashMap<String, (Vec<u8>, PgPool)>>,
}

// --- rules -----------------------------------------------------------------------------------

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
            "rule names are 1-64 chars of a-z, 0-9, '.', '_' and '-', not {name:?}"
        )))
    }
}

fn check_ident(what: &str, s: &str) -> Result<()> {
    let ok = (1..=63).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "{what} {s:?} must be 1-63 chars of a-z, 0-9 and '_', starting with a letter or '_'"
        )))
    }
}

fn check_rule(slug: &str, input: &PutIngestRule) -> Result<()> {
    if input.topic.len() > 200 {
        return Err(Error::invalid("topic is at most 200 characters"));
    }
    if input
        .time_field
        .as_ref()
        .is_some_and(|f| f.is_empty() || f.len() > 100)
    {
        return Err(Error::invalid("time_field is 1-100 characters"));
    }
    if input.topic.split('/').next() != Some(slug) || !valid_filter(&input.topic) {
        return Err(Error::invalid(format!(
            "topic must be an MQTT filter in the project's prefix, e.g. {slug}/+/telemetry"
        )));
    }
    if input.topic.split('/').count() < 3 && !input.topic.ends_with('#') {
        return Err(Error::invalid(
            "topic needs the device as its second level, e.g. <project>/+/telemetry",
        ));
    }
    check_ident("table", &input.table)?;
    if input.columns.is_empty() || input.columns.len() > 100 {
        return Err(Error::invalid("a rule fills 1-100 columns"));
    }
    let mut seen = Vec::new();
    for c in &input.columns {
        check_ident("column", &c.name)?;
        if RESERVED.contains(&c.name.as_str()) {
            return Err(Error::invalid(format!(
                "{:?} is filled by Floor; every row already has time and device",
                c.name
            )));
        }
        if seen.contains(&&c.name) {
            return Err(Error::invalid(format!(
                "column {:?} is listed twice",
                c.name
            )));
        }
        seen.push(&c.name);
        if sql_type(&c.kind).is_none() {
            return Err(Error::invalid(format!(
                "column {:?} has type {:?}; use double, bigint, integer, boolean, text, jsonb or timestamptz",
                c.name, c.kind
            )));
        }
        if c.field
            .as_ref()
            .is_some_and(|f| f.is_empty() || f.len() > 100)
        {
            return Err(Error::invalid("fields are 1-100 characters"));
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct RuleRow {
    project: String,
    name: String,
    topic: String,
    table_name: String,
    columns: Json<Vec<IngestColumn>>,
    time_field: Option<String>,
    retention_days: Option<i32>,
    enabled: bool,
    rows: i64,
    last_row_at: Option<OffsetDateTime>,
    rejected: i64,
    last_error: Option<String>,
    last_error_at: Option<OffsetDateTime>,
}

impl From<RuleRow> for IngestRule {
    fn from(r: RuleRow) -> Self {
        Self {
            project: r.project,
            name: r.name,
            topic: r.topic,
            table: r.table_name,
            columns: r.columns.0,
            time_field: r.time_field,
            retention_days: r.retention_days,
            enabled: r.enabled,
            rows: r.rows,
            last_row_at: r.last_row_at,
            rejected: r.rejected,
            last_error: r.last_error,
            last_error_at: r.last_error_at,
        }
    }
}

macro_rules! select_rules {
    ($tail:literal) => {
        concat!(
            "SELECT p.slug AS project, r.name, r.topic, r.table_name, r.columns, r.time_field,
                    r.retention_days, r.enabled, r.rows, r.last_row_at, r.rejected, r.last_error,
                    r.last_error_at
             FROM data.ingest_rules r JOIN core.projects p ON p.id = r.project_id ",
            $tail
        )
    };
}

pub async fn list(s: &DataState, slug: Option<&str>) -> Result<Vec<IngestRule>> {
    if let Some(slug) = slug {
        projects::id_for_slug(&s.db, slug).await?;
    }
    let rows: Vec<RuleRow> = sqlx::query_as(select_rules!(
        "WHERE ($1::text IS NULL OR p.slug = $1) ORDER BY p.slug, r.name"
    ))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(s: &DataState, slug: &str, name: &str) -> Result<IngestRule> {
    let row: Option<RuleRow> = sqlx::query_as(select_rules!("WHERE p.slug = $1 AND r.name = $2"))
        .bind(slug)
        .bind(name)
        .fetch_optional(&s.db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("no ingest rule {name:?} in project {slug:?}")))
}

/// The project's database, and how to connect to it as the project's role.
async fn project_database(s: &DataState, slug: &str) -> Result<(String, PgConnectOptions)> {
    projects::id_for_slug(&s.db, slug).await?;
    let row: Option<(Uuid, String, String, i16, Vec<u8>)> = sqlx::query_as(
        "SELECT d.project_id, d.name, d.role_name, d.key_id, d.password FROM data.databases d
         JOIN core.projects p ON p.id = d.project_id WHERE p.slug = $1",
    )
    .bind(slug)
    .fetch_optional(&s.db)
    .await?;
    let (project_id, name, role, key_id, sealed) = row.ok_or_else(|| {
        Error::conflict(format!(
            "project {slug:?} has no database yet; create one in Data first"
        ))
    })?;
    let opts = crate::databases::role_options(s, project_id, &name, &role, key_id, sealed)?;
    Ok((name, opts))
}

/// `public.<table>`: the table ingest writes, never resolved through search_path.
fn qualified(table: &str) -> String {
    format!("public.{}", ident(table))
}

/// Create (or extend) the table, as a hypertable when possible. All of it runs logged in as
/// the project's role, which owns the table (and may call TimescaleDB's functions on it).
async fn ensure_table(opts: &PgConnectOptions, input: &PutIngestRule) -> Result<()> {
    let mut conn = PgConnection::connect_with(opts).await?;
    let table = qualified(&input.table);
    exec(
        &mut conn,
        format!(
            "CREATE TABLE IF NOT EXISTS {table} (time timestamptz NOT NULL, device text NOT NULL)"
        ),
    )
    .await?;
    // A table the product made itself may lack these; `time` has to be there already.
    exec(
        &mut conn,
        format!("ALTER TABLE {table} ADD COLUMN IF NOT EXISTS device text"),
    )
    .await?;
    for c in &input.columns {
        let ty = sql_type(&c.kind).unwrap_or("text");
        exec(
            &mut conn,
            format!(
                "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {} {ty}",
                ident(&c.name)
            ),
        )
        .await?;
    }
    exec(
        &mut conn,
        format!(
            "CREATE INDEX IF NOT EXISTS {} ON {table} (device, time DESC)",
            ident(&format!("{}_device_time_idx", input.table))
        ),
    )
    .await?;
    let timescale: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'timescaledb')",
    )
    .fetch_one(&mut conn)
    .await?;
    if timescale {
        let regclass = crate::sql::literal(&table);
        exec(
            &mut conn,
            format!("SELECT create_hypertable({regclass}, 'time', if_not_exists => true, migrate_data => true)"),
        )
        .await?;
        exec(
            &mut conn,
            format!("SELECT remove_retention_policy({regclass}, if_exists => true)"),
        )
        .await?;
        if let Some(days) = input.retention_days {
            exec(
                &mut conn,
                format!("SELECT add_retention_policy({regclass}, INTERVAL '{days} days')"),
            )
            .await?;
        }
    } else if input.retention_days.is_some() {
        return Err(Error::invalid(
            "retention needs TimescaleDB in the project's database; add the extension in Data",
        ));
    }
    conn.close().await?;
    Ok(())
}

/// Create or replace a rule, creating its table first.
pub async fn put(
    s: &DataState,
    slug: &str,
    name: &str,
    input: PutIngestRule,
    actor: &str,
) -> Result<IngestRule> {
    check_name(name)?;
    check_rule(slug, &input)?;
    if input
        .retention_days
        .is_some_and(|d| !(1..=36_500).contains(&d))
    {
        return Err(Error::invalid("retention_days must be 1-36500"));
    }
    let (database, opts) = project_database(s, slug).await?;
    ensure_table(&opts, &input).await.map_err(|e| match e {
        // The project's own table didn't fit (wrong owner, missing `time`, …): say so.
        Error::Internal(err) => Error::invalid(format!(
            "couldn't prepare table {:?} in the {database} database: {}",
            input.table,
            err.root_cause()
        )),
        other => other,
    })?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    sqlx::query(
        "INSERT INTO data.ingest_rules
            (project_id, name, topic, table_name, columns, time_field, retention_days, enabled,
             created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (project_id, name) DO UPDATE SET
            topic = EXCLUDED.topic, table_name = EXCLUDED.table_name, columns = EXCLUDED.columns,
            time_field = EXCLUDED.time_field, retention_days = EXCLUDED.retention_days,
            enabled = EXCLUDED.enabled, updated_at = now()",
    )
    .bind(project_id)
    .bind(name)
    .bind(&input.topic)
    .bind(&input.table)
    .bind(Json(&input.columns))
    .bind(input.time_field.as_deref())
    .bind(input.retention_days)
    .bind(input.enabled)
    .bind(actor)
    .execute(&s.db)
    .await?;
    tracing::info!(project = %slug, rule = %name, table = %input.table, %actor, "ingest rule saved");
    s.ingest.invalidate();
    get(s, slug, name).await
}

/// Stop ingesting; the table and its rows stay.
pub async fn delete(s: &DataState, slug: &str, name: &str) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM data.ingest_rules r USING core.projects p
         WHERE p.id = r.project_id AND p.slug = $1 AND r.name = $2",
    )
    .bind(slug)
    .bind(name)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!(
            "no ingest rule {name:?} in project {slug:?}"
        )));
    }
    s.ingest.invalidate();
    Ok(())
}

/// The row a payload would become, without writing it.
pub async fn test(s: &DataState, slug: &str, name: &str, input: TestIngest) -> Result<Value> {
    let r = get(s, slug, name).await?;
    if !topic_matches(&r.topic, &input.topic) {
        return Err(Error::invalid(format!(
            "topic {:?} doesn't match the rule's {:?}",
            input.topic, r.topic
        )));
    }
    let rule = Compiled {
        project: r.project,
        name: r.name,
        topic: r.topic,
        table: r.table,
        columns: r.columns,
        time_field: r.time_field,
        database: String::new(),
    };
    build_row(
        &rule,
        &input.topic,
        &input.payload,
        OffsetDateTime::now_utc(),
    )
    .map_err(Error::invalid)
}

// --- rows ------------------------------------------------------------------------------------

/// `a.b.c` in a JSON object.
fn path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |v, k| v.get(k))
}

fn to_time(v: &Value) -> Option<OffsetDateTime> {
    match v {
        Value::Number(n) => {
            let x = n.as_f64()?;
            // Seconds until 2286; larger numbers are milliseconds.
            let secs = if x > 1e11 { x / 1000.0 } else { x };
            OffsetDateTime::from_unix_timestamp_nanos((secs * 1e9) as i128).ok()
        }
        Value::String(s) => OffsetDateTime::parse(s, &Rfc3339).ok(),
        _ => None,
    }
}

fn coerce(kind: &str, v: &Value) -> Value {
    match (kind, v) {
        ("double", Value::Number(n)) => n.as_f64().map_or(Value::Null, Value::from),
        ("double", Value::String(s)) => s.trim().parse::<f64>().map_or(Value::Null, Value::from),
        ("bigint" | "integer", Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
            .map_or(Value::Null, Value::from),
        ("bigint" | "integer", Value::String(s)) => {
            s.trim().parse::<i64>().map_or(Value::Null, Value::from)
        }
        ("boolean", Value::Bool(b)) => Value::Bool(*b),
        ("boolean", Value::Number(n)) => n.as_i64().map_or(Value::Null, |i| Value::Bool(i != 0)),
        ("boolean", Value::String(s)) => match s.to_ascii_lowercase().as_str() {
            "true" | "on" | "1" | "yes" => Value::Bool(true),
            "false" | "off" | "0" | "no" => Value::Bool(false),
            _ => Value::Null,
        },
        ("text", Value::String(s)) => Value::String(clip(s)),
        ("text", Value::Null) => Value::Null,
        ("text", other) => Value::String(clip(&other.to_string())),
        // An oversized JSON value is left out rather than cut (cut JSON isn't JSON).
        ("jsonb", other) if other.to_string().len() > MAX_VALUE_BYTES => Value::Null,
        ("jsonb", other) => other.clone(),
        ("timestamptz", other) => to_time(other)
            .and_then(|t| t.format(&Rfc3339).ok())
            .map_or(Value::Null, Value::String),
        _ => Value::Null,
    }
}

/// The row for one message: `time`, `device`, then the rule's columns (null when missing or of
/// the wrong type).
/// Text cut to `MAX_VALUE_BYTES`, on a character boundary.
fn clip(s: &str) -> String {
    if s.len() <= MAX_VALUE_BYTES {
        return s.to_owned();
    }
    let mut end = MAX_VALUE_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn build_row(
    rule: &Compiled,
    topic: &str,
    payload: &Value,
    received: OffsetDateTime,
) -> std::result::Result<Value, String> {
    if !payload.is_object() {
        return Err("the payload isn't a JSON object".into());
    }
    let device = topic
        .split('/')
        .nth(1)
        .filter(|d| !d.is_empty())
        .ok_or("the topic has no device level")?;
    let time = rule
        .time_field
        .as_deref()
        .and_then(|f| path(payload, f))
        .and_then(to_time)
        .unwrap_or(received);
    let mut row = Map::new();
    row.insert(
        "time".into(),
        Value::String(time.format(&Rfc3339).map_err(|e| e.to_string())?),
    );
    row.insert("device".into(), Value::String(device.to_owned()));
    for c in &rule.columns {
        let field = c.field.as_deref().unwrap_or(&c.name);
        let v = path(payload, field).map_or(Value::Null, |v| coerce(&c.kind, v));
        row.insert(c.name.clone(), v);
    }
    Ok(Value::Object(row))
}

// --- the pipeline ----------------------------------------------------------------------------

impl Ingest {
    fn invalidate(&self) {
        *self.loaded.lock().expect("ingest lock") = None;
    }

    /// Put rows the database couldn't take back in front of those that arrived since, within
    /// the same limits (the newest are dropped, and counted, past them).
    fn requeue(&self, key: &(String, String), rows: Vec<Value>) {
        let mut p = self.pending.lock().expect("ingest lock");
        let e = p.entry(key.clone()).or_default();
        let newer = std::mem::take(&mut e.rows);
        e.bytes = 0;
        for row in rows.into_iter().chain(newer) {
            e.push(row);
        }
    }

    fn reject(&self, rule: &Compiled, why: String) {
        let mut p = self.pending.lock().expect("ingest lock");
        let e = p
            .entry((rule.project.clone(), rule.name.clone()))
            .or_default();
        e.rejected += 1;
        e.last_error = Some(why);
    }
}

/// Wait until every rule that `topic` matches has room for `n` more rows, so a backlog comes in
/// as fast as the project's database takes it instead of being dropped. A rule that has had no
/// room for [`WAIT_FOR_ROOM`] (its database is away) isn't waited for again until it has: one
/// broken database doesn't hold up everything else devices send.
pub async fn wait_for_room(s: &DataState, project: &str, topic: &str, n: usize) {
    let end = Instant::now() + WAIT_FOR_ROOM;
    loop {
        let rules: Vec<String> = s
            .ingest
            .rules
            .read()
            .expect("ingest lock")
            .get(project)
            .into_iter()
            .flatten()
            .filter(|r| topic_matches(&r.topic, topic))
            .map(|r| r.name.clone())
            .collect();
        if rules.is_empty() {
            return;
        }
        let full = {
            let pending = s.ingest.pending.lock().expect("ingest lock");
            let mut stuck = s.ingest.stuck.lock().expect("ingest lock");
            rules.into_iter().any(|name| {
                let key = (project.to_owned(), name);
                let full = pending.get(&key).is_some_and(|p| {
                    p.rows.len() + n > MAX_BUFFERED || p.bytes > MAX_BUFFERED_BYTES / 4 * 3
                });
                if !full {
                    stuck.remove(&key);
                    return false;
                }
                stuck.entry(key).or_insert_with(Instant::now).elapsed() < WAIT_FOR_ROOM
            })
        };
        if !full || Instant::now() > end {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A message from the broker: queue a row for every enabled rule it matches.
pub fn offer(s: &DataState, project: &str, topic: &str, payload: &[u8], received: OffsetDateTime) {
    let rules = s.ingest.rules.read().expect("ingest lock");
    let Some(list) = rules.get(project) else {
        return;
    };
    let mut parsed: Option<std::result::Result<Value, String>> = None;
    for rule in list.iter().filter(|r| topic_matches(&r.topic, topic)) {
        let value = parsed
            .get_or_insert_with(|| {
                serde_json::from_slice(payload).map_err(|e| format!("not JSON: {e}"))
            })
            .clone();
        match value.and_then(|v| build_row(rule, topic, &v, received)) {
            Ok(row) => {
                let mut p = s.ingest.pending.lock().expect("ingest lock");
                p.entry((rule.project.clone(), rule.name.clone()))
                    .or_default()
                    .push(row);
            }
            Err(why) => s.ingest.reject(rule, why),
        }
    }
}

#[derive(sqlx::FromRow)]
struct ActiveRule {
    project: String,
    name: String,
    topic: String,
    table_name: String,
    columns: Json<Vec<IngestColumn>>,
    time_field: Option<String>,
    database: String,
}

/// Load the enabled rules now. floord calls this before its broker takes connections, so the
/// first messages after a restart (devices resending what wasn't acknowledged) aren't missed.
pub async fn load(s: &DataState) -> Result<()> {
    reload(s).await
}

async fn reload(s: &DataState) -> Result<()> {
    let rows: Vec<ActiveRule> = sqlx::query_as(
        "SELECT p.slug AS project, r.name, r.topic, r.table_name, r.columns, r.time_field,
                d.name AS database
         FROM data.ingest_rules r JOIN core.projects p ON p.id = r.project_id
         JOIN data.databases d ON d.project_id = r.project_id
         WHERE r.enabled",
    )
    .fetch_all(&s.db)
    .await?;
    let mut by_project: HashMap<String, Vec<Compiled>> = HashMap::new();
    for r in rows {
        by_project
            .entry(r.project.clone())
            .or_default()
            .push(Compiled {
                project: r.project,
                name: r.name,
                topic: r.topic,
                table: r.table_name,
                columns: r.columns.0,
                time_field: r.time_field,
                database: r.database,
            });
    }
    *s.ingest.rules.write().expect("ingest lock") = by_project;
    *s.ingest.loaded.lock().expect("ingest lock") = Some(Instant::now());
    Ok(())
}

/// The pool for a project database, logged in as its role (a new one after the password was
/// rotated).
async fn pool(s: &DataState, database: &str) -> Result<PgPool> {
    let row: Option<(Uuid, String, i16, Vec<u8>)> = sqlx::query_as(
        "SELECT project_id, role_name, key_id, password FROM data.databases WHERE name = $1",
    )
    .bind(database)
    .fetch_optional(&s.db)
    .await?;
    let (project_id, role, key_id, sealed) =
        row.ok_or_else(|| Error::conflict(format!("the database {database} is gone")))?;
    if let Some((key, pool)) = s.ingest.pools.lock().expect("ingest lock").get(database)
        && *key == sealed
    {
        return Ok(pool.clone());
    }
    let opts =
        crate::databases::role_options(s, project_id, database, &role, key_id, sealed.clone())?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy_with(opts);
    s.ingest
        .pools
        .lock()
        .expect("ingest lock")
        .insert(database.to_owned(), (sealed, pool.clone()));
    Ok(pool)
}

async fn write(s: &DataState, rule: &Compiled, rows: &[Value]) -> Result<()> {
    let mut cols = vec!["time".to_owned(), "device".to_owned()];
    let mut defs = vec!["time timestamptz".to_owned(), "device text".to_owned()];
    for c in &rule.columns {
        cols.push(ident(&c.name));
        defs.push(format!(
            "{} {}",
            ident(&c.name),
            sql_type(&c.kind).unwrap_or("text")
        ));
    }
    let list = cols.join(", ");
    let sql = format!(
        "INSERT INTO {} ({list}) SELECT {list} FROM jsonb_to_recordset($1) AS r({})",
        qualified(&rule.table),
        defs.join(", ")
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(Json(rows))
        .execute(&pool(s, &rule.database).await?)
        .await?;
    Ok(())
}

/// Write everything buffered, and record counts and errors on the rules. Rows the database
/// couldn't take for a passing reason (it's restarting, unreachable) wait for the next flush.
pub async fn flush(s: &DataState) -> Result<usize> {
    let _turn = s.ingest.flushing.lock().await;
    let due = s
        .ingest
        .loaded
        .lock()
        .expect("ingest lock")
        .is_none_or(|t| t.elapsed() > RELOAD_EVERY);
    if due {
        reload(s).await?;
    }
    let batch: Vec<((String, String), Pending)> = s
        .ingest
        .pending
        .lock()
        .expect("ingest lock")
        .drain()
        .collect();
    let rules: HashMap<(String, String), Compiled> = s
        .ingest
        .rules
        .read()
        .expect("ingest lock")
        .values()
        .flatten()
        .map(|r| ((r.project.clone(), r.name.clone()), r.clone()))
        .collect();
    let mut written = 0;
    for (key, mut p) in batch {
        let Some(rule) = rules.get(&key) else {
            continue;
        };
        let mut ok_rows = 0i64;
        if !p.rows.is_empty() {
            match write(s, rule, &p.rows).await {
                Ok(()) => {
                    ok_rows = p.rows.len() as i64;
                    written += p.rows.len();
                }
                Err(e) => {
                    let message = match &e {
                        Error::Internal(err) => format!("{err:#}"),
                        other => other.to_string(),
                    };
                    if e.is_transient() {
                        tracing::warn!(project = %rule.project, rule = %rule.name, rows = p.rows.len(), error = %message, "ingest: the database is unreachable; the rows wait");
                        s.ingest.requeue(&key, std::mem::take(&mut p.rows));
                        p.last_error = Some(format!("waiting for the database: {message}"));
                    } else {
                        tracing::warn!(project = %rule.project, rule = %rule.name, error = %message, "ingest write failed");
                        p.rejected += p.rows.len() as u64;
                        p.last_error = Some(message);
                    }
                }
            }
        }
        if let Err(e) = sqlx::query(
            "UPDATE data.ingest_rules r SET
                rows = r.rows + $3,
                last_row_at = CASE WHEN $3 > 0 THEN now() ELSE r.last_row_at END,
                rejected = r.rejected + $4,
                last_error = coalesce($5, r.last_error),
                last_error_at = CASE WHEN $5 IS NOT NULL THEN now() ELSE r.last_error_at END
             FROM core.projects p
             WHERE p.id = r.project_id AND p.slug = $1 AND r.name = $2",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(ok_rows)
        .bind(i64::try_from(p.rejected).unwrap_or(i64::MAX))
        .bind(
            p.last_error
                .map(|e| e.chars().take(2000).collect::<String>()),
        )
        .execute(&s.db)
        .await
        {
            // The rows are written (or counted as rejected) already; carry on with the other
            // rules rather than dropping their rows.
            tracing::warn!(project = %key.0, rule = %key.1, error = %e, "ingest: recording counts failed");
        }
    }
    Ok(written)
}

/// The last flush, once floord's broker has closed its connections and nothing more arrives.
/// Rows still waiting afterwards (the database is down) are lost, and logged.
pub async fn shutdown(s: &DataState) {
    match flush(s).await {
        Ok(n) if n > 0 => tracing::info!(rows = n, "ingest: wrote the rows waiting at shutdown"),
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "ingest: the last flush failed"),
    }
    let left: usize = s
        .ingest
        .pending
        .lock()
        .expect("ingest lock")
        .values()
        .map(|p| p.rows.len())
        .sum();
    if left > 0 {
        tracing::warn!(
            rows = left,
            "ingest: rows not written before shutdown (the database is unreachable)"
        );
    }
}

pub fn spawn_writer(s: DataState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = flush(&s).await {
                tracing::warn!(error = %e, "ingest flush failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule() -> Compiled {
        Compiled {
            project: "sl".into(),
            name: "telemetry".into(),
            topic: "sl/+/telemetry".into(),
            table: "readings".into(),
            columns: vec![
                IngestColumn {
                    name: "lux".into(),
                    kind: "double".into(),
                    field: None,
                },
                IngestColumn {
                    name: "lamps_on".into(),
                    kind: "integer".into(),
                    field: None,
                },
                IngestColumn {
                    name: "temp_c".into(),
                    kind: "double".into(),
                    field: Some("sensors.temp".into()),
                },
                IngestColumn {
                    name: "door".into(),
                    kind: "boolean".into(),
                    field: None,
                },
            ],
            time_field: Some("ts".into()),
            database: "sl".into(),
        }
    }

    #[test]
    fn rows_from_payloads() {
        let received = OffsetDateTime::from_unix_timestamp(1_794_000_000).unwrap();
        let row = build_row(
            &rule(),
            "sl/SL-GW-0142/telemetry",
            &json!({ "lux": "34.5", "lamps_on": 3, "sensors": { "temp": 41.2 }, "door": "on", "ts": 1_793_999_990_000_i64 }),
            received,
        )
        .unwrap();
        assert_eq!(row["device"], "SL-GW-0142");
        assert_eq!(row["lux"], 34.5);
        assert_eq!(row["lamps_on"], 3);
        assert_eq!(row["temp_c"], 41.2);
        assert_eq!(row["door"], true);
        assert_eq!(row["time"], "2026-11-06T21:19:50Z");

        // Missing and wrongly typed fields become null; no time field means received time.
        let mut r = rule();
        r.time_field = None;
        let row = build_row(&r, "sl/X/telemetry", &json!({ "lux": "dark" }), received).unwrap();
        assert_eq!(row["lux"], Value::Null);
        assert_eq!(row["lamps_on"], Value::Null);
        assert_eq!(row["time"], "2026-11-06T21:20:00Z");

        assert!(build_row(&r, "sl/X/telemetry", &json!([1, 2]), received).is_err());
    }

    #[test]
    fn rules_are_checked() {
        let base = PutIngestRule {
            topic: "sl/+/telemetry".into(),
            table: "readings".into(),
            columns: vec![IngestColumn {
                name: "lux".into(),
                kind: "double".into(),
                field: None,
            }],
            time_field: None,
            retention_days: Some(400),
            enabled: true,
        };
        assert!(check_rule("sl", &base).is_ok());
        let bad = |f: fn(&mut PutIngestRule)| {
            let mut r = base.clone();
            f(&mut r);
            check_rule("sl", &r).is_err()
        };
        assert!(bad(|r| r.topic = "sac/+/telemetry".into()));
        assert!(bad(|r| r.topic = "sl/telemetry".into()));
        assert!(bad(|r| r.table = "Readings; DROP".into()));
        assert!(bad(|r| r.columns[0].name = "time".into()));
        assert!(bad(|r| r.columns[0].kind = "money".into()));
        assert!(bad(|r| r.columns.clear()));
    }
}
