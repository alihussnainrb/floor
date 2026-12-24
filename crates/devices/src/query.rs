//! Telemetry queries: one field across devices, bucketed over a range and grouped by type,
//! device or a label. Short ranges read raw readings; a day reads 5-minute rollups; longer ones
//! hourly rollups. Each device's value per bucket comes first (its average, minimum…), then the
//! group's (the average of its devices' averages, the lowest of their minimums…), so a device
//! that reports twice as often doesn't count twice.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use floor::api::{
    Aggregate, CatalogField, CatalogType, GroupNow, TelemetryCatalog, TelemetryGroup,
    TelemetryQuery, TelemetryResult,
};
use floor_core::{Error, Result, projects};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

const MAX_GROUPS: usize = 20;

struct Plan {
    tier: &'static str,
    table: &'static str,
    time: &'static str,
    bucket_secs: i64,
    range: time::Duration,
}

fn plan(range: &str) -> Result<Plan> {
    let (tier, table, time, bucket_secs, hours) = match range {
        "1h" => ("raw", "telemetry.points", "ts", 60, 1),
        "6h" => ("raw", "telemetry.points", "ts", 300, 6),
        "24h" => ("5m", "telemetry.rollup_5m", "bucket", 300, 24),
        "7d" => ("1h", "telemetry.rollup_1h", "bucket", 3600, 24 * 7),
        "30d" => ("1h", "telemetry.rollup_1h", "bucket", 4 * 3600, 24 * 30),
        other => {
            return Err(Error::invalid(format!(
                "range is 1h, 6h, 24h, 7d or 30d, not {other:?}"
            )));
        }
    };
    Ok(Plan {
        tier,
        table,
        time,
        bucket_secs,
        range: time::Duration::hours(hours),
    })
}

/// Per device per bucket, from raw readings or rollups.
fn device_expr(agg: Aggregate, raw: bool) -> &'static str {
    match (agg, raw) {
        (Aggregate::Avg, true) => "avg(r.value)",
        (Aggregate::Min, true) => "min(r.value)",
        (Aggregate::Max, true) => "max(r.value)",
        (Aggregate::Sum, true) => "sum(r.value)",
        (Aggregate::Count, true) => "count(*)::float8",
        (Aggregate::Avg, false) => "sum(r.sum) / nullif(sum(r.n), 0)",
        (Aggregate::Min, false) => "min(r.min)",
        (Aggregate::Max, false) => "max(r.max)",
        (Aggregate::Sum, false) => "sum(r.sum)",
        (Aggregate::Count, false) => "sum(r.n)::float8",
    }
}

fn group_expr(agg: Aggregate) -> &'static str {
    match agg {
        Aggregate::Avg => "avg(v)",
        Aggregate::Min => "min(v)",
        Aggregate::Max => "max(v)",
        Aggregate::Sum | Aggregate::Count => "sum(v)",
    }
}

/// The group key, as SQL over `d` (devices.devices); `$5` is a label key when grouping by one.
fn key_expr(group_by: Option<&str>) -> Result<(&'static str, Option<String>)> {
    Ok(match group_by {
        None | Some("") | Some("none") => ("'all'", None),
        Some("type") => ("d.kind", None),
        Some("device") => ("d.hardware_id", None),
        Some(g) => match g.strip_prefix("label:") {
            Some(k) if (1..=64).contains(&k.len()) => {
                ("coalesce(d.labels ->> $5, '(none)')", Some(k.to_owned()))
            }
            _ => {
                return Err(Error::invalid(
                    "group_by is type, device or label:<key>, like label:area",
                ));
            }
        },
    })
}

struct Filters {
    project: Uuid,
    field: String,
    kind: Option<String>,
    labels: Value,
    devices: Vec<String>,
    label_key: Option<String>,
}

const DEVICE_FILTER: &str = "d.project_id = $1 AND d.status = 'active'
           AND ($3::text IS NULL OR d.kind = $3) AND d.labels @> $4::jsonb
           AND (cardinality($6::text[]) = 0 OR d.hardware_id = ANY($6))";

/// `named`: the query names its devices (`$6`). Their readings then come from the index that
/// leads with the device, so one device's chart doesn't read the whole fleet's.
fn series_sql(plan: &Plan, agg: Aggregate, key: &str, named: bool) -> String {
    let raw = plan.tier == "raw";
    let only = if named {
        format!(
            "
             AND r.device_id = ANY(ARRAY(SELECT d.id FROM devices.devices d WHERE {DEVICE_FILTER}))"
        )
    } else {
        String::new()
    };
    format!(
        "WITH per_device AS (
           SELECT date_bin(make_interval(secs => $7), r.{time}, timestamptz '2000-01-01 00:00:00+00') AS b,
                  r.device_id, {dev} AS v
           FROM {table} r
           WHERE r.project_id = $1 AND r.field = $2 AND r.{time} >= $8 AND r.{time} < $9{only}
           GROUP BY 1, 2)
         SELECT {key} AS key, extract(epoch FROM pd.b)::int8 AS t, {grp} AS value
         FROM per_device pd JOIN devices.devices d ON d.id = pd.device_id
         WHERE {DEVICE_FILTER} AND pd.v IS NOT NULL
         GROUP BY 1, 2 ORDER BY 1, 2",
        time = plan.time,
        table = plan.table,
        dev = device_expr(agg, raw),
        grp = group_expr(agg),
    )
}

async fn series(
    db: &PgPool,
    plan: &Plan,
    agg: Aggregate,
    key: &str,
    f: &Filters,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> Result<Vec<(String, i64, f64)>> {
    let sql = series_sql(plan, agg, key, !f.devices.is_empty());
    let rows: Vec<(String, i64, Option<f64>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(f.project)
        .bind(&f.field)
        .bind(&f.kind)
        .bind(Json(&f.labels))
        .bind(&f.label_key)
        .bind(&f.devices)
        .bind(plan.bucket_secs as f64)
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(k, t, v)| v.map(|v| (k, t, v)))
        .collect())
}

/// The SQL with its values written in, for people to read and copy.
fn readable(plan: &Plan, agg: Aggregate, f: &Filters, q: &TelemetryQuery) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let raw = plan.tier == "raw";
    let (key_sql, key_name) = match q.group_by.as_deref() {
        Some("type") => ("d.kind".to_owned(), "type".to_owned()),
        Some("device") => ("d.hardware_id".to_owned(), "device".to_owned()),
        Some(g) if g.starts_with("label:") => {
            let k = &g["label:".len()..];
            (format!("d.labels ->> {}", quote(k)), k.to_owned())
        }
        _ => ("'all'".to_owned(), "fleet".to_owned()),
    };
    let mut wheres = vec!["d.status = 'active'".to_owned()];
    if let Some(k) = &f.kind {
        wheres.push(format!("d.kind = {}", quote(k)));
    }
    if f.labels.as_object().is_some_and(|m| !m.is_empty()) {
        wheres.push(format!("d.labels @> {}", quote(&f.labels.to_string())));
    }
    if !f.devices.is_empty() {
        let list: Vec<String> = f.devices.iter().map(|d| quote(d)).collect();
        wheres.push(format!("d.hardware_id IN ({})", list.join(", ")));
    }
    format!(
        "-- Floor reads {tier} for a {range} range
with per_device as (
  select date_bin('{secs} seconds', r.{time}, '2000-01-01') as bucket,
         r.device_id,
         {dev} as v
  from {table} r
  where r.field = {field}
    and r.{time} > now() - interval '{range}'
  group by 1, 2
)
select pd.bucket,
       {key_sql} as {key_name},
       {grp_fn}(pd.v) as {field_name}
from per_device pd
join devices d on d.id = pd.device_id
where {wheres}
group by 1, 2
order by 1;",
        tier = match plan.tier {
            "raw" => "raw readings",
            "5m" => "5-minute rollups",
            _ => "hourly rollups",
        },
        range = q.range,
        secs = plan.bucket_secs,
        time = plan.time,
        dev = device_expr(agg, raw),
        table = plan.table,
        field = quote(&f.field),
        grp_fn = match agg {
            Aggregate::Avg => "avg",
            Aggregate::Min => "min",
            Aggregate::Max => "max",
            Aggregate::Sum | Aggregate::Count => "sum",
        },
        field_name = f.field,
        wheres = wheres.join("\n  and "),
    )
}

pub async fn run(db: &PgPool, slug: &str, q: TelemetryQuery) -> Result<TelemetryResult> {
    let started = Instant::now();
    let project = projects::id_for_slug(db, slug).await?;
    if q.field.is_empty() || q.field.len() > 63 {
        return Err(Error::invalid("pick a field"));
    }
    if q.devices.len() > 500 {
        return Err(Error::invalid("at most 500 devices at once"));
    }
    let plan = plan(&q.range)?;
    let (key, label_key) = key_expr(q.group_by.as_deref())?;
    let f = Filters {
        project,
        field: q.field.clone(),
        kind: q.kind.clone().filter(|k| !k.is_empty()),
        labels: Value::Object(q.labels.clone()),
        devices: q.devices.clone(),
        label_key,
    };
    let to = OffsetDateTime::now_utc();
    let from = to - plan.range;
    let rows = series(db, &plan, q.agg, key, &f, from, to).await?;

    let mut by_group: BTreeMap<String, Vec<(i64, f64)>> = BTreeMap::new();
    for (k, t, v) in rows {
        by_group.entry(k).or_default().push((t, v));
    }
    // The busiest groups when there are too many to draw.
    let mut keys: Vec<String> = by_group.keys().cloned().collect();
    if keys.len() > MAX_GROUPS {
        keys.sort_by_key(|k| std::cmp::Reverse(by_group[k].len()));
        keys.truncate(MAX_GROUPS);
        keys.sort();
    }

    // The usual: the same buckets on each of the 7 stretches before, shifted onto this one.
    let mut usual: HashMap<String, BTreeMap<i64, (f64, u32)>> = HashMap::new();
    let mut usual_total: HashMap<String, (f64, u32)> = HashMap::new();
    if q.compare_usual && plan.range <= time::Duration::hours(24) {
        let len = plan.range.whole_seconds();
        let before = series(db, &plan, q.agg, key, &f, from - plan.range * 7, from).await?;
        for (k, t, v) in before {
            let shift = ((from.unix_timestamp() - t) as f64 / len as f64).ceil() as i64 * len;
            let e = usual
                .entry(k.clone())
                .or_default()
                .entry(t + shift)
                .or_default();
            e.0 += v;
            e.1 += 1;
            let tot = usual_total.entry(k).or_default();
            tot.0 += v;
            tot.1 += 1;
        }
    }

    let nows = now_by_group(db, key, &f).await?;
    let groups = keys
        .into_iter()
        .map(|k| {
            let points = by_group.remove(&k).unwrap_or_default();
            let u = usual.get(&k).map(|m| {
                m.iter()
                    .map(|(t, (sum, n))| (*t, sum / f64::from(*n)))
                    .collect::<Vec<_>>()
            });
            let vs_usual = usual_total.get(&k).and_then(|(sum, n)| {
                let base = sum / f64::from(*n);
                let mean = points.iter().map(|p| p.1).sum::<f64>() / points.len().max(1) as f64;
                (base.abs() > f64::EPSILON && !points.is_empty()).then_some(mean / base - 1.0)
            });
            TelemetryGroup {
                now: nows.get(&k).cloned().unwrap_or(GroupNow {
                    devices: 0,
                    reporting: 0,
                    avg: None,
                    min: None,
                    min_device: None,
                    max: None,
                    max_device: None,
                }),
                key: k,
                points,
                usual: u,
                vs_usual,
            }
        })
        .collect();

    let unit: Option<String> = sqlx::query_scalar(
        "SELECT f ->> 'unit' FROM devices.types t
         JOIN devices.type_versions v ON v.type_id = t.id AND v.version = t.version,
              jsonb_array_elements(v.definition -> 'telemetry') f
         WHERE t.project_id = $1 AND f ->> 'name' = $2 AND ($3::text IS NULL OR t.slug = $3)
         LIMIT 1",
    )
    .bind(project)
    .bind(&f.field)
    .bind(&f.kind)
    .fetch_optional(db)
    .await?
    .flatten();

    Ok(TelemetryResult {
        sql: readable(&plan, q.agg, &f, &q),
        field: q.field,
        unit,
        agg: q.agg,
        tier: plan.tier.to_owned(),
        bucket_secs: plan.bucket_secs,
        from,
        to,
        groups,
        took_ms: started.elapsed().as_millis() as u64,
    })
}

/// Each group's devices by their newest reading of the field.
async fn now_by_group(db: &PgPool, key: &str, f: &Filters) -> Result<HashMap<String, GroupNow>> {
    let sql = format!(
        "SELECT {key} AS key, count(*) AS devices,
                count(l.ts) FILTER (WHERE l.ts > now() - interval '30 minutes') AS reporting,
                avg(l.value), min(l.value), max(l.value),
                (array_agg(d.hardware_id ORDER BY l.value ASC) FILTER (WHERE l.value IS NOT NULL))[1],
                (array_agg(d.hardware_id ORDER BY l.value DESC) FILTER (WHERE l.value IS NOT NULL))[1]
         FROM devices.devices d
         LEFT JOIN telemetry.latest l ON l.device_id = d.id AND l.field = $2
              AND l.ts > now() - interval '1 day'
         WHERE {DEVICE_FILTER}
         GROUP BY 1"
    );
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        String,
        i64,
        i64,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(f.project)
        .bind(&f.field)
        .bind(&f.kind)
        .bind(Json(&f.labels))
        .bind(&f.label_key)
        .bind(&f.devices)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.0,
                GroupNow {
                    devices: r.1,
                    reporting: r.2,
                    avg: r.3,
                    min: r.4,
                    max: r.5,
                    min_device: r.6,
                    max_device: r.7,
                },
            )
        })
        .collect())
}

pub async fn catalog(db: &PgPool, slug: &str) -> Result<TelemetryCatalog> {
    let project = projects::id_for_slug(db, slug).await?;
    let defs = crate::types::definitions(db, project).await?;
    let names: Vec<(String, String)> =
        sqlx::query_as("SELECT slug, name FROM devices.types WHERE project_id = $1 ORDER BY name")
            .bind(project)
            .fetch_all(db)
            .await?;
    let mut fields: Vec<CatalogField> = Vec::new();
    for (slug, def) in &defs {
        for f in &def.telemetry {
            match fields.iter_mut().find(|c| c.name == f.name) {
                Some(c) => c.types.push(slug.clone()),
                None => fields.push(CatalogField {
                    name: f.name.clone(),
                    unit: f.unit.clone(),
                    kind: f.kind,
                    types: vec![slug.clone()],
                }),
            }
        }
    }
    fields.sort_by(|a, b| b.types.len().cmp(&a.types.len()).then(a.name.cmp(&b.name)));
    let label_keys: Vec<String> = sqlx::query_scalar(
        "SELECT k FROM devices.devices d, jsonb_object_keys(d.labels) k
         WHERE d.project_id = $1 AND d.status <> 'revoked'
         GROUP BY k ORDER BY count(*) DESC, k LIMIT 30",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(TelemetryCatalog {
        fields,
        types: names
            .into_iter()
            .map(|(slug, name)| CatalogType { slug, name })
            .collect(),
        label_keys,
    })
}
