//! floord's own metrics store, in Postgres: what VictoriaMetrics did, at the size Floor needs.
//!
//! Every 30 s floord samples its counters, the platform's state and the machine (see `host`),
//! and writes them as one row: the values of every series, in the order of a layout (the
//! series ids, ascending), so a sampling of a few hundred series is a single small row. Rows
//! older than the retention (7 days by default) are deleted every hour. Queries are PromQL (see
//! `promql`), evaluated here.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use floor_core::Result;
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use tokio::sync::Mutex;

use crate::promql::{Labels, Selector, Series};

/// One value of one series at a sampling, `__name__` among the labels.
pub type Point = (Labels, f64);

/// A time floord wrote no samples in: it was stopped, or cut off from its database.
pub type Away = (OffsetDateTime, OffsetDateTime);

/// Samplings further apart than this (they are 30 s apart) mean floord was away between them.
const AWAY_AFTER: time::Duration = time::Duration::minutes(2);

/// `heard`, moved forward by the time floord was away since. Nothing could report to it then, so
/// that time says nothing about who has gone quiet.
pub fn heard_since(heard: OffsetDateTime, away: &[Away]) -> OffsetDateTime {
    away.iter().fold(heard, |t, (from, to)| {
        let missed = *to - (*from).max(heard);
        t + missed.max(time::Duration::ZERO)
    })
}

type SeriesRow = (i32, String, Json<BTreeMap<String, String>>);

#[derive(Default)]
struct Registry {
    loaded: bool,
    /// `name{labels}` → id.
    ids: HashMap<String, i32>,
    /// id → labels, `__name__` included.
    labels: HashMap<i32, Arc<Labels>>,
    /// The layout the last sampling used.
    current: Option<(i32, Arc<Vec<i32>>)>,
    layouts: HashMap<i32, Arc<Vec<i32>>>,
    /// When the last sampling was written.
    last: Option<OffsetDateTime>,
    /// When floord was away, over the retention.
    away: Vec<Away>,
}

impl Registry {
    fn add(&mut self, (id, name, labels): SeriesRow) {
        self.ids.insert(key(&name, &labels.0), id);
        let mut l = labels.0;
        l.insert("__name__".into(), name);
        self.labels.insert(id, Arc::new(l));
    }
}

pub struct Tsdb {
    db: PgPool,
    retention_days: i32,
    reg: Mutex<Registry>,
}

fn key(name: &str, labels: &BTreeMap<String, String>) -> String {
    let mut k = name.to_owned();
    for (l, v) in labels {
        k.push('\u{1}');
        k.push_str(l);
        k.push('\u{2}');
        k.push_str(v);
    }
    k
}

/// The time between two samplings, if it is one floord was away in.
fn gap(last: OffsetDateTime, at: OffsetDateTime) -> Option<Away> {
    (at - last > AWAY_AFTER).then_some((last, at))
}

fn unix(t: OffsetDateTime) -> f64 {
    t.unix_timestamp_nanos() as f64 / 1e9
}

impl Tsdb {
    pub fn new(db: PgPool, retention_days: i32) -> Self {
        Self {
            db,
            retention_days: retention_days.clamp(1, 90),
            reg: Mutex::new(Registry::default()),
        }
    }

    pub fn retention_days(&self) -> i32 {
        self.retention_days
    }

    async fn load(&self, reg: &mut Registry) -> Result<()> {
        if reg.loaded {
            return Ok(());
        }
        // Series no layout uses any more (a device that went away) are forgotten.
        sqlx::query(
            "DELETE FROM ops.series s WHERE NOT EXISTS
                 (SELECT 1 FROM ops.layouts l WHERE s.id = ANY (l.ids))",
        )
        .execute(&self.db)
        .await?;
        let rows: Vec<SeriesRow> = sqlx::query_as("SELECT id, name, labels FROM ops.series")
            .fetch_all(&self.db)
            .await?;
        for row in rows {
            reg.add(row);
        }
        reg.last = sqlx::query_scalar("SELECT max(time) FROM ops.samples")
            .fetch_one(&self.db)
            .await?;
        reg.away = sqlx::query_as(
            "SELECT before, time FROM
                 (SELECT time, lag(time) OVER (ORDER BY time) AS before FROM ops.samples) s
             WHERE time - before > make_interval(secs => $1) ORDER BY time",
        )
        .bind(AWAY_AFTER.as_seconds_f64())
        .fetch_all(&self.db)
        .await?;
        reg.loaded = true;
        Ok(())
    }

    /// When floord was away, up to `now`: what it is coming back from too, before the first
    /// sampling since.
    pub async fn away(&self, now: OffsetDateTime) -> Result<Vec<Away>> {
        let mut reg = self.reg.lock().await;
        self.load(&mut reg).await?;
        let mut away = reg.away.clone();
        away.extend(reg.last.and_then(|last| gap(last, now)));
        Ok(away)
    }

    /// Write one sampling. Series seen for the first time are registered.
    pub async fn record(&self, at: OffsetDateTime, points: Vec<Point>) -> Result<()> {
        let mut reg = self.reg.lock().await;
        self.load(&mut reg).await?;
        let mut keyed = Vec::with_capacity(points.len());
        let mut new: BTreeMap<String, (String, Labels)> = BTreeMap::new();
        for (mut labels, value) in points {
            let name = labels.remove("__name__").unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let k = key(&name, &labels);
            if !reg.ids.contains_key(&k) {
                new.insert(k.clone(), (name, labels));
            }
            keyed.push((k, value));
        }
        if !new.is_empty() {
            let (names, labels): (Vec<String>, Vec<Json<Labels>>) =
                new.into_values().map(|(n, l)| (n, Json(l))).unzip();
            let rows: Vec<SeriesRow> = sqlx::query_as(
                "INSERT INTO ops.series (name, labels)
                 SELECT * FROM unnest($1::text[], $2::jsonb[])
                 ON CONFLICT (name, labels) DO UPDATE SET name = excluded.name
                 RETURNING id, name, labels",
            )
            .bind(&names)
            .bind(&labels)
            .fetch_all(&self.db)
            .await?;
            for row in rows {
                reg.add(row);
            }
        }
        let mut pairs: Vec<(i32, f64)> = keyed
            .into_iter()
            .filter_map(|(k, v)| reg.ids.get(&k).map(|&id| (id, v)))
            .collect();
        pairs.sort_by_key(|p| p.0);
        pairs.dedup_by_key(|p| p.0);
        let ids: Vec<i32> = pairs.iter().map(|p| p.0).collect();
        let vals: Vec<f64> = pairs.iter().map(|p| p.1).collect();
        let layout = match &reg.current {
            Some((id, current)) if **current == ids => *id,
            _ => {
                let id: i32 =
                    sqlx::query_scalar("INSERT INTO ops.layouts (ids) VALUES ($1) RETURNING id")
                        .bind(&ids)
                        .fetch_one(&self.db)
                        .await?;
                let ids = Arc::new(ids);
                reg.layouts.insert(id, ids.clone());
                reg.current = Some((id, ids));
                id
            }
        };
        sqlx::query(
            "INSERT INTO ops.samples (time, layout, vals) VALUES ($1, $2, $3)
             ON CONFLICT (time) DO NOTHING",
        )
        .bind(at)
        .bind(layout)
        .bind(&vals)
        .execute(&self.db)
        .await?;
        if let Some(back) = reg.last.and_then(|last| gap(last, at)) {
            tracing::warn!(
                from = %back.0, minutes = (back.1 - back.0).whole_minutes(),
                "floord was away; devices aren't counted as quiet for that time"
            );
            let kept = at - time::Duration::days(i64::from(self.retention_days));
            reg.away.retain(|(_, to)| *to > kept);
            reg.away.push(back);
        }
        reg.last = reg.last.max(Some(at));
        Ok(())
    }

    /// The series matching any of `selectors`, with their samples in the windows
    /// `(t - window, t]` for each evaluation time `t`.
    pub async fn fetch(
        &self,
        selectors: &[&Selector],
        times: &[f64],
        window: f64,
    ) -> Result<Vec<Series>> {
        let (wanted, mut layouts) = {
            let mut reg = self.reg.lock().await;
            self.load(&mut reg).await?;
            let wanted: Vec<(i32, Arc<Labels>)> = reg
                .labels
                .iter()
                .filter(|(_, l)| selectors.iter().any(|s| s.matches(l)))
                .map(|(id, l)| (*id, l.clone()))
                .collect();
            (wanted, reg.layouts.clone())
        };
        let (Some(&first), Some(&last)) = (times.first(), times.last()) else {
            return Ok(Vec::new());
        };
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let step = if times.len() > 1 {
            times[1] - times[0]
        } else {
            f64::INFINITY
        };
        let rows: Vec<(f64, i32, Vec<f64>)> = if step <= window {
            // The windows overlap: everything from the first one's start.
            sqlx::query_as(
                "SELECT extract(epoch FROM time)::float8, layout, vals FROM ops.samples
                 WHERE time > to_timestamp($1) AND time <= to_timestamp($2) ORDER BY time",
            )
            .bind(first - window)
            .bind(last)
            .fetch_all(&self.db)
            .await?
        } else {
            sqlx::query_as(
                "SELECT extract(epoch FROM s.time)::float8, s.layout, s.vals
                 FROM unnest($1::float8[]) w(t)
                 JOIN LATERAL (SELECT time, layout, vals FROM ops.samples
                               WHERE time > to_timestamp(w.t - $2) AND time <= to_timestamp(w.t))
                      s ON true
                 ORDER BY 1",
            )
            .bind(times)
            .bind(window)
            .fetch_all(&self.db)
            .await?
        };
        let missing: Vec<i32> = rows
            .iter()
            .map(|r| r.1)
            .filter(|l| !layouts.contains_key(l))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if !missing.is_empty() {
            let found: Vec<(i32, Vec<i32>)> =
                sqlx::query_as("SELECT id, ids FROM ops.layouts WHERE id = ANY ($1)")
                    .bind(&missing)
                    .fetch_all(&self.db)
                    .await?;
            let mut reg = self.reg.lock().await;
            for (id, ids) in found {
                let ids = Arc::new(ids);
                reg.layouts.insert(id, ids.clone());
                layouts.insert(id, ids);
            }
        }
        // Where each wanted series sits in each layout.
        let mut positions: HashMap<i32, Vec<(usize, usize)>> = HashMap::new();
        let mut out: Vec<Series> = wanted
            .iter()
            .map(|(_, l)| Series {
                labels: (**l).clone(),
                points: Vec::new(),
            })
            .collect();
        for (t, layout, vals) in rows {
            let Some(ids) = layouts.get(&layout) else {
                continue;
            };
            let pos = positions.entry(layout).or_insert_with(|| {
                wanted
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (id, _))| ids.binary_search(id).ok().map(|p| (i, p)))
                    .collect()
            });
            for &(i, p) in pos.iter() {
                if let Some(&v) = vals.get(p) {
                    out[i].points.push((t, v));
                }
            }
        }
        out.retain(|s| !s.points.is_empty());
        Ok(out)
    }

    /// Delete samplings past the retention, and the layouts nothing uses any more.
    pub async fn prune(&self) -> Result<()> {
        sqlx::query("DELETE FROM ops.samples WHERE time < now() - make_interval(days => $1)")
            .bind(self.retention_days)
            .execute(&self.db)
            .await?;
        let current = self.reg.lock().await.current.as_ref().map(|c| c.0);
        let gone: Vec<i32> = sqlx::query_scalar(
            "DELETE FROM ops.layouts l WHERE l.id <> coalesce($1, -1)
               AND NOT EXISTS (SELECT 1 FROM ops.samples s WHERE s.layout = l.id)
             RETURNING id",
        )
        .bind(current)
        .fetch_all(&self.db)
        .await?;
        if !gone.is_empty() {
            let mut reg = self.reg.lock().await;
            for id in gone {
                reg.layouts.remove(&id);
            }
        }
        Ok(())
    }

    /// Prune every hour; call inside the tokio runtime.
    pub fn spawn_prune(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = me.prune().await {
                    tracing::warn!(error = %e, "pruning old metrics failed");
                }
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
    }
}

/// Now, as unix seconds.
pub fn now() -> f64 {
    unix(OffsetDateTime::now_utc())
}

/// Prometheus' text format (what `metrics-exporter-prometheus` renders) as points; comments,
/// timestamps and lines it can't read are skipped.
pub fn parse_exposition(text: &str) -> Vec<Point> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(p) = parse_line(line) {
            out.push(p);
        }
    }
    out
}

fn parse_value(s: &str) -> Option<f64> {
    match s {
        "NaN" => Some(f64::NAN),
        "+Inf" | "Inf" => Some(f64::INFINITY),
        "-Inf" => Some(f64::NEG_INFINITY),
        s => s.parse().ok(),
    }
}

fn parse_line(line: &str) -> Option<Point> {
    let name_end = line.find(|c: char| c == '{' || c.is_whitespace())?;
    let name = &line[..name_end];
    let mut labels = Labels::new();
    let mut rest = &line[name_end..];
    if rest.starts_with('{') {
        let mut chars = rest[1..].char_indices();
        let mut label = String::new();
        loop {
            let (_, c) = chars.next()?;
            match c {
                '}' => break,
                ',' | ' ' => {}
                '=' => {
                    let (_, q) = chars.next()?;
                    if q != '"' {
                        return None;
                    }
                    let mut value = String::new();
                    loop {
                        let (_, c) = chars.next()?;
                        match c {
                            '"' => break,
                            '\\' => match chars.next()?.1 {
                                'n' => value.push('\n'),
                                other => value.push(other),
                            },
                            other => value.push(other),
                        }
                    }
                    labels.insert(std::mem::take(&mut label), value);
                }
                other => label.push(other),
            }
        }
        let consumed = chars.next().map(|(i, _)| i + 1).unwrap_or(rest.len());
        rest = &rest[consumed.min(rest.len())..];
    }
    let value = parse_value(rest.split_whitespace().next()?)?;
    labels.insert("__name__".into(), name.to_owned());
    Some((labels, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_away_is_not_silence() {
        let at = |m: i64| OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(m);
        let away = [(at(10), at(20)), (at(100), at(400))];
        assert_eq!(heard_since(at(410), &away), at(410));
        // Heard just before the outage, and in the middle of what counts as one.
        assert_eq!(heard_since(at(99), &away), at(399));
        assert_eq!(heard_since(at(150), &away), at(400));
        // Quiet long before: only what it was quiet for while floord listened.
        assert_eq!(heard_since(at(5), &away), at(5 + 10 + 300));
        assert_eq!(gap(at(0), at(2)), None);
        assert_eq!(gap(at(0), at(3)), Some((at(0), at(3))));
    }

    #[test]
    fn exposition_lines() {
        let text = r#"# HELP floor_http_requests_total x
# TYPE floor_http_requests_total counter
floor_http_requests_total{method="GET",route="/v1/projects",status="200"} 42
floor_build_info{version="0.1.0"} 1
floor_up 1 1700000000000
d_bucket{le="+Inf"} 7
odd{v="a \"b\"\\c"} NaN
"#;
        let p = parse_exposition(text);
        assert_eq!(p.len(), 5);
        assert_eq!(p[0].0["route"], "/v1/projects");
        assert_eq!(p[0].0["__name__"], "floor_http_requests_total");
        assert_eq!(p[0].1, 42.0);
        assert_eq!(p[2].0["__name__"], "floor_up");
        assert_eq!(p[3].0["le"], "+Inf");
        assert_eq!(p[4].0["v"], "a \"b\"\\c");
        assert!(p[4].1.is_nan());
    }
}
