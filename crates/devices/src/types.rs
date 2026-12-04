//! Device types: TOML files that say what a kind of device reports (telemetry fields with units
//! and healthy ranges), what Floor can set on it (settings) and which commands it takes.
//!
//! Publishing a definition makes a new, immutable version. Floor compares it with the one before:
//! adding things is compatible; removing, renaming or retyping them is breaking, because devices
//! on the older version still send or expect the old shape. A field renamed with `renamed_from`
//! keeps reading devices that send the old name.

use floor::api::{
    ArgKind, CommandArg, CommandDef, DeviceType, DeviceTypeDetail, FieldKind, FieldNow, SettingDef,
    SettingKind, TelemetryField, TypeChange, TypeCheck, TypeDefinition, TypeVersion,
};
use floor_core::{Error, Result, projects};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use toml::Value as Toml;
use uuid::Uuid;

/// Names Floor fills itself in a telemetry message.
const RESERVED: &[&str] = &["ts", "v", "device", "type"];
const MAX_ITEMS: usize = 100;

// --- durations ----------------------------------------------------------------------------------

/// `30s`, `10m`, `1h`, `2d` or plain seconds, in seconds.
pub fn parse_duration(s: &str) -> Option<u64> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (n, unit) = s.split_at(split);
    let n: u64 = n.parse().ok()?;
    let mult = match unit.trim() {
        "" | "s" | "sec" | "secs" => 1,
        "m" | "min" | "mins" => 60,
        "h" | "hr" | "hrs" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => return None,
    };
    n.checked_mul(mult)
}

fn duration_of(v: &Toml, what: &str) -> Result<u64> {
    match v {
        Toml::Integer(n) if *n >= 0 => Ok(*n as u64),
        Toml::String(s) => parse_duration(s).ok_or_else(|| {
            Error::invalid(format!(
                "{what}: {s:?} isn't a duration like 30s, 10m or 1h"
            ))
        }),
        _ => Err(Error::invalid(format!("{what} is a duration like \"30s\""))),
    }
}

// --- parsing ------------------------------------------------------------------------------------

fn check_name(what: &str, name: &str) -> Result<()> {
    let ok = (1..=63).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "{what} {name:?}: use 1-63 of a-z, 0-9 and '_', starting with a letter"
        )))
    }
}

/// Type slugs: the file name, `controller-v3` for `types/controller-v3.toml`.
pub fn check_slug(slug: &str) -> Result<()> {
    let ok = (1..=40).contains(&slug.len())
        && slug.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "type names are 1-40 of a-z, 0-9 and '-', like controller-v3, not {slug:?}"
        )))
    }
}

fn table<'a>(v: &'a Toml, what: &str) -> Result<&'a toml::Table> {
    v.as_table()
        .ok_or_else(|| Error::invalid(format!("{what} is a table, like [{what}]")))
}

fn text(t: &toml::Table, key: &str, what: &str) -> Result<Option<String>> {
    match t.get(key) {
        None => Ok(None),
        Some(Toml::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(Error::invalid(format!("{what}.{key} is text"))),
    }
}

fn number(v: &Toml) -> Option<f64> {
    match v {
        Toml::Integer(n) => Some(*n as f64),
        Toml::Float(f) => Some(*f),
        _ => None,
    }
}

fn opt_number(t: &toml::Table, key: &str, what: &str) -> Result<Option<f64>> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => number(v)
            .map(Some)
            .ok_or_else(|| Error::invalid(format!("{what}.{key} is a number"))),
    }
}

fn range(t: &toml::Table, key: &str, what: &str) -> Result<Option<[f64; 2]>> {
    let Some(v) = t.get(key) else {
        return Ok(None);
    };
    let bad = || {
        Error::invalid(format!(
            "{what}.{key} is [lowest, highest], like [210, 240]"
        ))
    };
    let a = v.as_array().ok_or_else(bad)?;
    if a.len() != 2 {
        return Err(bad());
    }
    let (lo, hi) = (
        number(&a[0]).ok_or_else(bad)?,
        number(&a[1]).ok_or_else(bad)?,
    );
    if lo > hi {
        return Err(Error::invalid(format!("{what}.{key}: {lo} is above {hi}")));
    }
    Ok(Some([lo, hi]))
}

fn only_keys(t: &toml::Table, allowed: &[&str], what: &str) -> Result<()> {
    if let Some(k) = t.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(Error::invalid(format!(
            "{what} has {k:?}, which Floor doesn't know; it takes {}",
            allowed.join(", ")
        )));
    }
    Ok(())
}

fn field(name: &str, v: &Toml) -> Result<TelemetryField> {
    let what = format!("telemetry.{name}");
    check_name("telemetry field", name)?;
    if RESERVED.contains(&name) {
        return Err(Error::invalid(format!(
            "{name:?} is filled by Floor; pick another field name"
        )));
    }
    let t = table(v, &what)?;
    only_keys(
        t,
        &[
            "unit",
            "type",
            "expect",
            "expect_on",
            "expect_off",
            "alert_over",
            "alert_under",
            "alert_for",
            "from",
            "mul",
            "div",
            "renamed_from",
            "note",
        ],
        &what,
    )?;
    let kind = match text(t, "type", &what)?.as_deref() {
        Some("float") | None => FieldKind::Float,
        Some("int") => FieldKind::Int,
        Some("counter") => FieldKind::Counter,
        Some("bool") => FieldKind::Bool,
        Some(other) => {
            return Err(Error::invalid(format!(
                "{what}.type is float, int, counter or bool, not {other:?}"
            )));
        }
    };
    let alert_for_secs = t
        .get("alert_for")
        .map(|v| duration_of(v, &format!("{what}.alert_for")))
        .transpose()?;
    let div = opt_number(t, "div", &what)?;
    if div == Some(0.0) {
        return Err(Error::invalid(format!("{what}.div can't be 0")));
    }
    let renamed_from = text(t, "renamed_from", &what)?;
    if let Some(r) = &renamed_from {
        check_name("renamed_from", r)?;
    }
    Ok(TelemetryField {
        name: name.to_owned(),
        unit: text(t, "unit", &what)?,
        kind,
        expect: range(t, "expect", &what)?,
        expect_on: range(t, "expect_on", &what)?,
        expect_off: range(t, "expect_off", &what)?,
        alert_over: opt_number(t, "alert_over", &what)?,
        alert_under: opt_number(t, "alert_under", &what)?,
        alert_for_secs,
        from: text(t, "from", &what)?,
        mul: opt_number(t, "mul", &what)?,
        div,
        renamed_from,
        note: text(t, "note", &what)?,
    })
}

fn to_json(v: &Toml) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn setting(name: &str, v: &Toml) -> Result<SettingDef> {
    let what = format!("settings.{name}");
    check_name("setting", name)?;
    let t = table(v, &what)?;
    only_keys(t, &["type", "default", "range", "values", "note"], &what)?;
    let kind = match text(t, "type", &what)?.as_deref() {
        Some("bool") => SettingKind::Bool,
        Some("int") => SettingKind::Int,
        Some("float") => SettingKind::Float,
        Some("string") | None => SettingKind::String,
        Some("duration") => SettingKind::Duration,
        Some("schedule") => SettingKind::Schedule,
        Some("enum") => SettingKind::Enum,
        Some(other) => {
            return Err(Error::invalid(format!(
                "{what}.type is bool, int, float, string, duration, schedule or enum, not {other:?}"
            )));
        }
    };
    let values: Vec<String> = match t.get("values") {
        None => Vec::new(),
        Some(Toml::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| Error::invalid(format!("{what}.values is a list of text")))?,
        Some(_) => return Err(Error::invalid(format!("{what}.values is a list of text"))),
    };
    if kind == SettingKind::Enum && values.is_empty() {
        return Err(Error::invalid(format!(
            "{what} is an enum; list its values"
        )));
    }
    let range = match t.get("range") {
        None => None,
        Some(Toml::Array(a)) if a.len() == 2 => {
            if kind == SettingKind::Duration {
                let lo = duration_of(&a[0], &format!("{what}.range"))?;
                let hi = duration_of(&a[1], &format!("{what}.range"))?;
                if lo > hi {
                    return Err(Error::invalid(format!(
                        "{what}.range goes from high to low"
                    )));
                }
            } else if let (Some(lo), Some(hi)) = (number(&a[0]), number(&a[1])) {
                if lo > hi {
                    return Err(Error::invalid(format!(
                        "{what}.range goes from high to low"
                    )));
                }
            } else {
                return Err(Error::invalid(format!("{what}.range is [lowest, highest]")));
            }
            Some([to_json(&a[0]), to_json(&a[1])])
        }
        Some(_) => return Err(Error::invalid(format!("{what}.range is [lowest, highest]"))),
    };
    let default = t.get("default").map(to_json);
    if let Some(d) = &default {
        let fits = match kind {
            SettingKind::Bool => d.is_boolean(),
            SettingKind::Int => d.is_i64() || d.is_u64(),
            SettingKind::Float => d.is_number(),
            SettingKind::String | SettingKind::Schedule => d.is_string(),
            SettingKind::Duration => d
                .as_str()
                .map(|s| parse_duration(s).is_some())
                .unwrap_or_else(|| d.is_u64()),
            SettingKind::Enum => d.as_str().is_some_and(|s| values.iter().any(|v| v == s)),
        };
        if !fits {
            return Err(Error::invalid(format!(
                "{what}.default doesn't fit its type"
            )));
        }
    }
    Ok(SettingDef {
        name: name.to_owned(),
        kind,
        default,
        range,
        values,
        note: text(t, "note", &what)?,
    })
}

/// `level: int 0..100`, `delay_s: int`, `on: bool`.
fn arg(s: &str, what: &str) -> Result<CommandArg> {
    let bad = || {
        Error::invalid(format!(
            "{what}: {s:?} should look like \"level: int 0..100\""
        ))
    };
    let (name, rest) = s.split_once(':').ok_or_else(bad)?;
    let name = name.trim();
    check_name("argument", name)?;
    let mut parts = rest.split_whitespace();
    let kind = match parts.next() {
        Some("int") => ArgKind::Int,
        Some("float") => ArgKind::Float,
        Some("bool") => ArgKind::Bool,
        Some("string") => ArgKind::String,
        Some("duration") => ArgKind::Duration,
        _ => return Err(bad()),
    };
    let (mut min, mut max) = (None, None);
    if let Some(r) = parts.next() {
        let (lo, hi) = r.split_once("..").ok_or_else(bad)?;
        min = Some(lo.parse::<f64>().map_err(|_| bad())?);
        max = Some(hi.parse::<f64>().map_err(|_| bad())?);
        if min > max {
            return Err(bad());
        }
    }
    if parts.next().is_some() {
        return Err(bad());
    }
    Ok(CommandArg {
        name: name.to_owned(),
        kind,
        min,
        max,
    })
}

fn command(name: &str, v: &Toml) -> Result<CommandDef> {
    let what = format!("commands.{name}");
    check_name("command", name)?;
    let t = table(v, &what)?;
    only_keys(t, &["args", "timeout", "retries", "confirm", "note"], &what)?;
    let args = match t.get("args") {
        None => Vec::new(),
        Some(Toml::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| Error::invalid(format!("{what}.args is a list of text")))
                    .and_then(|s| arg(s, &format!("{what}.args")))
            })
            .collect::<Result<_>>()?,
        Some(_) => return Err(Error::invalid(format!("{what}.args is a list of text"))),
    };
    let timeout_secs = t
        .get("timeout")
        .map(|v| duration_of(v, &format!("{what}.timeout")))
        .transpose()?
        .map(|s| u32::try_from(s.clamp(1, 3600)).unwrap_or(3600));
    let retries = match t.get("retries") {
        None => None,
        Some(Toml::Integer(n)) if (0..=10).contains(n) => Some(*n as u32),
        Some(_) => return Err(Error::invalid(format!("{what}.retries is 0-10"))),
    };
    let confirm = match t.get("confirm") {
        None => false,
        Some(Toml::Boolean(b)) => *b,
        Some(_) => return Err(Error::invalid(format!("{what}.confirm is true or false"))),
    };
    Ok(CommandDef {
        name: name.to_owned(),
        args,
        timeout_secs,
        retries,
        confirm,
        note: text(t, "note", &what)?,
    })
}

/// Read a type file.
pub fn parse(source: &str) -> Result<TypeDefinition> {
    if source.len() > 65_536 {
        return Err(Error::invalid("a type file is at most 64 KB"));
    }
    let doc: toml::Table = source
        .parse()
        .map_err(|e: toml::de::Error| Error::invalid(format!("not valid TOML: {}", e.message())))?;
    only_keys(
        &doc,
        &[
            "name",
            "version",
            "description",
            "telemetry",
            "settings",
            "commands",
        ],
        "the type file",
    )?;
    let name = text(&doc, "name", "the type file")?
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty() && n.chars().count() <= 80)
        .ok_or_else(|| Error::invalid("name is 1-80 characters, like name = \"Controller v3\""))?;
    let version = match doc.get("version") {
        Some(Toml::Integer(n)) if (1..=1_000_000).contains(n) => *n as i32,
        _ => {
            return Err(Error::invalid(
                "version is a whole number from 1, like version = 1",
            ));
        }
    };
    let description = text(&doc, "description", "the type file")?.unwrap_or_default();
    if description.chars().count() > 300 {
        return Err(Error::invalid("description is at most 300 characters"));
    }
    let section = |key: &str| -> Result<Vec<(String, Toml)>> {
        match doc.get(key) {
            None => Ok(Vec::new()),
            Some(Toml::Table(t)) => {
                if t.len() > MAX_ITEMS {
                    return Err(Error::invalid(format!("at most {MAX_ITEMS} {key}")));
                }
                Ok(t.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            }
            Some(_) => Err(Error::invalid(format!(
                "{key} is a table, like [{key}.name]"
            ))),
        }
    };
    let telemetry: Vec<TelemetryField> = section("telemetry")?
        .iter()
        .map(|(k, v)| field(k, v))
        .collect::<Result<_>>()?;
    for f in &telemetry {
        if let Some(old) = &f.renamed_from
            && telemetry.iter().any(|g| &g.name == old)
        {
            return Err(Error::invalid(format!(
                "{} is renamed from {old}, but {old} is still a field",
                f.name
            )));
        }
    }
    Ok(TypeDefinition {
        name,
        version,
        description,
        telemetry,
        settings: section("settings")?
            .iter()
            .map(|(k, v)| setting(k, v))
            .collect::<Result<_>>()?,
        commands: section("commands")?
            .iter()
            .map(|(k, v)| command(k, v))
            .collect::<Result<_>>()?,
    })
}

// --- compatibility ------------------------------------------------------------------------------

fn kind_word(k: FieldKind) -> &'static str {
    match k {
        FieldKind::Float => "float",
        FieldKind::Int => "int",
        FieldKind::Counter => "counter",
        FieldKind::Bool => "bool",
    }
}

/// What changed from `old` to `new`, and whether devices on `old` still fit.
pub fn compare(old: &TypeDefinition, new: &TypeDefinition) -> (TypeChange, Vec<String>) {
    let mut breaking = false;
    let mut out = Vec::new();
    if old.name != new.name {
        out.push(format!("Renamed the type to {}", new.name));
    }
    if old.description != new.description {
        out.push("Changed the description".to_owned());
    }
    for f in &new.telemetry {
        match old.telemetry.iter().find(|o| o.name == f.name) {
            Some(o) => {
                if o.kind != f.kind {
                    breaking = true;
                    out.push(format!(
                        "Changed {} from {} to {}",
                        f.name,
                        kind_word(o.kind),
                        kind_word(f.kind)
                    ));
                } else if o.unit != f.unit {
                    breaking = true;
                    out.push(format!(
                        "Changed {}'s unit from {} to {}",
                        f.name,
                        o.unit.as_deref().unwrap_or("none"),
                        f.unit.as_deref().unwrap_or("none")
                    ));
                } else if o.from != f.from || o.mul != f.mul || o.div != f.div {
                    out.push(format!("Changed where {} is read from", f.name));
                } else if o != f {
                    out.push(format!("Changed the expected values of {}", f.name));
                }
            }
            None => match f
                .renamed_from
                .as_ref()
                .filter(|r| old.telemetry.iter().any(|o| &o.name == *r))
            {
                Some(r) => {
                    breaking = true;
                    out.push(format!("Renamed {r} to {}", f.name));
                }
                None => out.push(format!("Added the field {}", f.name)),
            },
        }
    }
    for o in &old.telemetry {
        let kept = new
            .telemetry
            .iter()
            .any(|f| f.name == o.name || f.renamed_from.as_ref() == Some(&o.name));
        if !kept {
            breaking = true;
            out.push(format!("Removed the field {}", o.name));
        }
    }
    for s in &new.settings {
        match old.settings.iter().find(|o| o.name == s.name) {
            None => out.push(format!("Added the setting {}", s.name)),
            Some(o) if o.kind != s.kind || o.values.iter().any(|v| !s.values.contains(v)) => {
                breaking = true;
                out.push(format!("Changed what the setting {} takes", s.name));
            }
            Some(o) if o.default != s.default => {
                out.push(format!("Changed the default of {}", s.name));
            }
            Some(o) if o != s => out.push(format!("Changed the setting {}", s.name)),
            Some(_) => {}
        }
    }
    for o in &old.settings {
        if !new.settings.iter().any(|s| s.name == o.name) {
            breaking = true;
            out.push(format!("Removed the setting {}", o.name));
        }
    }
    for c in &new.commands {
        match old.commands.iter().find(|o| o.name == c.name) {
            None => out.push(format!("Added the command {}", c.name)),
            Some(o) if o.args != c.args => {
                breaking = true;
                out.push(format!("Changed the arguments of {}", c.name));
            }
            Some(o) if o != c => out.push(format!("Changed the command {}", c.name)),
            Some(_) => {}
        }
    }
    for o in &old.commands {
        if !new.commands.iter().any(|c| c.name == o.name) {
            breaking = true;
            out.push(format!("Removed the command {}", o.name));
        }
    }
    let change = if breaking {
        TypeChange::Breaking
    } else {
        TypeChange::Compatible
    };
    (change, out)
}

fn change_str(c: TypeChange) -> &'static str {
    match c {
        TypeChange::First => "first",
        TypeChange::Compatible => "compatible",
        TypeChange::Breaking => "breaking",
    }
}

fn parse_change(s: &str) -> TypeChange {
    match s {
        "first" => TypeChange::First,
        "breaking" => TypeChange::Breaking,
        _ => TypeChange::Compatible,
    }
}

// --- storage ------------------------------------------------------------------------------------

/// The current definition of every type in a project, for ingest and rules.
pub async fn definitions(db: &PgPool, project_id: Uuid) -> Result<Vec<(String, TypeDefinition)>> {
    let rows: Vec<(String, Json<TypeDefinition>)> = sqlx::query_as(
        "SELECT t.slug, v.definition FROM devices.types t
         JOIN devices.type_versions v ON v.type_id = t.id AND v.version = t.version
         WHERE t.project_id = $1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(s, d)| (s, d.0)).collect())
}

/// One type's current definition.
pub async fn definition(db: &PgPool, slug: &str, kind: &str) -> Result<TypeDefinition> {
    let row: Option<Json<TypeDefinition>> = sqlx::query_scalar(
        "SELECT v.definition FROM devices.types t
         JOIN core.projects p ON p.id = t.project_id
         JOIN devices.type_versions v ON v.type_id = t.id AND v.version = t.version
         WHERE p.slug = $1 AND t.slug = $2",
    )
    .bind(slug)
    .bind(kind)
    .fetch_optional(db)
    .await?;
    row.map(|d| d.0)
        .ok_or_else(|| Error::not_found(format!("device type {kind}")))
}

#[derive(sqlx::FromRow)]
struct TypeRow {
    slug: String,
    name: String,
    description: String,
    version: i32,
    definition: Json<TypeDefinition>,
    published_at: OffsetDateTime,
    published_by: String,
    devices: i64,
}

pub async fn list(db: &PgPool, slug: &str) -> Result<Vec<DeviceType>> {
    let project = projects::id_for_slug(db, slug).await?;
    let rows: Vec<TypeRow> = sqlx::query_as(
        "SELECT t.slug, t.name, t.description, t.version, v.definition, v.published_at,
                v.published_by,
                (SELECT count(*) FROM devices.devices d
                 WHERE d.project_id = t.project_id AND d.kind = t.slug
                   AND d.status <> 'revoked') AS devices
         FROM devices.types t
         JOIN devices.type_versions v ON v.type_id = t.id AND v.version = t.version
         WHERE t.project_id = $1
         ORDER BY devices DESC, t.name",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| DeviceType {
            slug: r.slug,
            name: r.name,
            description: r.description,
            version: r.version,
            fields: r.definition.telemetry.len(),
            settings: r.definition.settings.len(),
            commands: r.definition.commands.len(),
            devices: r.devices,
            published_at: r.published_at,
            published_by: r.published_by,
        })
        .collect())
}

/// The fleet's median of each field, from each device's latest report.
async fn medians(db: &PgPool, project: Uuid, kind: &str) -> Result<Vec<FieldNow>> {
    let rows: Vec<(String, f64, i64)> = sqlx::query_as(
        "SELECT l.field, percentile_cont(0.5) WITHIN GROUP (ORDER BY l.value), count(*)
         FROM telemetry.latest l
         JOIN devices.devices d ON d.id = l.device_id
         WHERE d.project_id = $1 AND d.kind = $2 AND d.status = 'active'
           AND l.ts > now() - interval '1 day'
         GROUP BY l.field",
    )
    .bind(project)
    .bind(kind)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(field, median, devices)| FieldNow {
            field,
            median,
            devices,
        })
        .collect())
}

pub async fn get(db: &PgPool, slug: &str, kind: &str) -> Result<DeviceTypeDetail> {
    let project = projects::id_for_slug(db, slug).await?;
    let row: Option<(Uuid, i32)> =
        sqlx::query_as("SELECT id, version FROM devices.types WHERE project_id = $1 AND slug = $2")
            .bind(project)
            .bind(kind)
            .fetch_optional(db)
            .await?;
    let (type_id, current) = row.ok_or_else(|| Error::not_found(format!("device type {kind}")))?;
    #[allow(clippy::type_complexity)]
    let versions: Vec<(i32, String, Json<Vec<String>>, String, OffsetDateTime, i64)> =
        sqlx::query_as(
            "SELECT v.version, v.change, v.changes, v.published_by, v.published_at,
                    (SELECT count(*) FROM devices.devices d
                     WHERE d.project_id = $2 AND d.kind = $3 AND d.status <> 'revoked'
                       AND d.type_version = v.version)
             FROM devices.type_versions v WHERE v.type_id = $1 ORDER BY v.version DESC",
        )
        .bind(type_id)
        .bind(project)
        .bind(kind)
        .fetch_all(db)
        .await?;
    let (definition, source): (Json<TypeDefinition>, String) = sqlx::query_as(
        "SELECT definition, source FROM devices.type_versions WHERE type_id = $1 AND version = $2",
    )
    .bind(type_id)
    .bind(current)
    .fetch_one(db)
    .await?;
    let (devices, unversioned): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE type_version IS NULL)
         FROM devices.devices WHERE project_id = $1 AND kind = $2 AND status <> 'revoked'",
    )
    .bind(project)
    .bind(kind)
    .fetch_one(db)
    .await?;
    Ok(DeviceTypeDetail {
        slug: kind.to_owned(),
        definition: definition.0,
        source,
        versions: versions
            .into_iter()
            .map(|v| TypeVersion {
                version: v.0,
                change: parse_change(&v.1),
                changes: v.2.0,
                published_by: v.3,
                published_at: v.4,
                devices: v.5,
            })
            .collect(),
        devices,
        devices_unversioned: unversioned,
        now: medians(db, project, kind).await?,
    })
}

/// One published version's TOML.
pub async fn source(db: &PgPool, slug: &str, kind: &str, version: i32) -> Result<String> {
    let row: Option<String> = sqlx::query_scalar(
        "SELECT v.source FROM devices.type_versions v
         JOIN devices.types t ON t.id = v.type_id
         JOIN core.projects p ON p.id = t.project_id
         WHERE p.slug = $1 AND t.slug = $2 AND v.version = $3",
    )
    .bind(slug)
    .bind(kind)
    .bind(version)
    .fetch_optional(db)
    .await?;
    row.ok_or_else(|| Error::not_found(format!("version {version} of {kind}")))
}

/// What publishing `source` as `kind` would do, without doing it.
pub async fn check(db: &PgPool, slug: &str, kind: &str, source: &str) -> Result<TypeCheck> {
    check_slug(kind)?;
    let project = projects::id_for_slug(db, slug).await?;
    let def = parse(source)?;
    let current: Option<(i32, Json<TypeDefinition>)> = sqlx::query_as(
        "SELECT t.version, v.definition FROM devices.types t
         JOIN devices.type_versions v ON v.type_id = t.id AND v.version = t.version
         WHERE t.project_id = $1 AND t.slug = $2",
    )
    .bind(project)
    .bind(kind)
    .fetch_optional(db)
    .await?;
    let (change, changes, behind) = match current {
        None => {
            if def.version != 1 {
                return Err(Error::invalid(format!(
                    "{kind} is a new type, so its first version is 1, not {}",
                    def.version
                )));
            }
            (TypeChange::First, vec!["First version".to_owned()], 0)
        }
        Some((v, old)) => {
            if def.version != v + 1 {
                return Err(Error::invalid(format!(
                    "{kind} is on version {v}; publish this as version = {}",
                    v + 1
                )));
            }
            let (change, changes) = compare(&old.0, &def);
            if changes.is_empty() {
                return Err(Error::invalid(format!("nothing changed since version {v}")));
            }
            let behind: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM devices.devices
                 WHERE project_id = $1 AND kind = $2 AND status <> 'revoked'",
            )
            .bind(project)
            .bind(kind)
            .fetch_one(db)
            .await?;
            (change, changes, behind)
        }
    };
    Ok(TypeCheck {
        definition: def,
        change,
        changes,
        devices_behind: behind,
    })
}

/// Publish `source` as the next version of `kind` (creating the type at version 1).
pub async fn publish(
    db: &PgPool,
    slug: &str,
    kind: &str,
    source: &str,
    by: &str,
) -> Result<DeviceTypeDetail> {
    let checked = check(db, slug, kind, source).await?;
    let project = projects::id_for_slug(db, slug).await?;
    let def = &checked.definition;
    let mut tx = db.begin().await?;
    let type_id: Uuid = if checked.change == TypeChange::First {
        sqlx::query_scalar(
            "INSERT INTO devices.types (project_id, slug, name, description, version)
             VALUES ($1, $2, $3, $4, 1) RETURNING id",
        )
        .bind(project)
        .bind(kind)
        .bind(&def.name)
        .bind(&def.description)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                Error::conflict(format!("{kind} was just published by someone else"))
            }
            e => e.into(),
        })?
    } else {
        // Only moves forward from the version `check` compared against.
        let id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE devices.types SET version = $3, name = $4, description = $5, updated_at = now()
             WHERE project_id = $1 AND slug = $2 AND version = $3 - 1 RETURNING id",
        )
        .bind(project)
        .bind(kind)
        .bind(def.version)
        .bind(&def.name)
        .bind(&def.description)
        .fetch_optional(&mut *tx)
        .await?;
        id.ok_or_else(|| Error::conflict(format!("{kind} changed while you were editing it")))?
    };
    sqlx::query(
        "INSERT INTO devices.type_versions
            (type_id, version, definition, source, change, changes, published_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(type_id)
    .bind(def.version)
    .bind(Json(def))
    .bind(source)
    .bind(change_str(checked.change))
    .bind(Json(&checked.changes))
    .bind(by)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    get(db, slug, kind).await
}

/// Delete a type no device uses.
pub async fn delete(db: &PgPool, slug: &str, kind: &str) -> Result<()> {
    let project = projects::id_for_slug(db, slug).await?;
    let used: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM devices.devices
         WHERE project_id = $1 AND kind = $2 AND status <> 'revoked'",
    )
    .bind(project)
    .bind(kind)
    .fetch_one(db)
    .await?;
    if used > 0 {
        return Err(Error::conflict(format!(
            "{used} devices are {kind}; move them to another type first"
        )));
    }
    let gone = sqlx::query("DELETE FROM devices.types WHERE project_id = $1 AND slug = $2")
        .bind(project)
        .bind(kind)
        .execute(db)
        .await?
        .rows_affected();
    if gone == 0 {
        return Err(Error::not_found(format!("device type {kind}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = r#"
name = "Controller v3"
version = 1
[telemetry.lamp_w]
unit = "W"
type = "float"
expect_on = [80, 95]
[telemetry.temp_c]
unit = "°C"
alert_over = 70
alert_for = "10m"
[settings.report_every]
type = "duration"
default = "300s"
range = ["30s", "1h"]
[commands.reboot]
args = ["delay_s: int 0..600"]
timeout = "5m"
confirm = true
"#;

    #[test]
    fn parses_in_file_order() {
        let d = parse(V1).unwrap();
        assert_eq!(d.telemetry[0].name, "lamp_w");
        assert_eq!(d.telemetry[1].alert_for_secs, Some(600));
        assert_eq!(d.settings[0].kind, SettingKind::Duration);
        assert_eq!(d.commands[0].args[0].max, Some(600.0));
        assert_eq!(d.commands[0].timeout_secs, Some(300));
        assert!(d.commands[0].confirm);
    }

    #[test]
    fn renaming_is_breaking_and_adding_is_not() {
        let old = parse(V1).unwrap();
        let renamed = parse(&V1.replace("version = 1", "version = 2").replace(
            "[telemetry.lamp_w]",
            "[telemetry.power_w]\nrenamed_from = \"lamp_w\"",
        ))
        .unwrap();
        let (c, changes) = compare(&old, &renamed);
        assert_eq!(c, TypeChange::Breaking);
        assert_eq!(changes, vec!["Renamed lamp_w to power_w".to_owned()]);
        let added = parse(&format!("{V1}\n[telemetry.rssi_dbm]\ntype = \"int\"\n")).unwrap();
        assert_eq!(
            compare(&old, &added),
            (
                TypeChange::Compatible,
                vec!["Added the field rssi_dbm".to_owned()]
            )
        );
    }

    #[test]
    fn refuses_unknown_keys_and_bad_args() {
        assert!(parse(&V1.replace("unit = \"W\"", "units = \"W\"")).is_err());
        assert!(parse(&V1.replace("delay_s: int 0..600", "delay_s int")).is_err());
        assert!(parse(&V1.replace("[telemetry.temp_c]", "[telemetry.ts]")).is_err());
    }
}
