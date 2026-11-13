//! Reading logs from VictoriaLogs (LogsQL), for the console's log explorer.

use std::collections::BTreeMap;

use floor_api::{LogHits, LogLine};
use floor_core::{Error, Result};
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::OpsState;

#[derive(Debug, Default, Deserialize)]
pub struct LogQuery {
    /// LogsQL, e.g. `project:sl AND "timeout"`; empty matches everything.
    pub query: Option<String>,
    /// Comma-separated levels to keep, e.g. `warn,error`.
    pub levels: Option<String>,
    /// Comma-separated sources to keep.
    pub sources: Option<String>,
    /// Look back this many minutes (default 60, at most 14 days).
    pub minutes: Option<i64>,
    /// Lines to return (default 200, at most 2000).
    pub limit: Option<u32>,
}

fn base(s: &OpsState) -> Result<&str> {
    s.config
        .victorialogs_url
        .as_deref()
        .map(|u| u.trim_end_matches('/'))
        .ok_or_else(|| {
            Error::invalid("logs aren't set up: floord has no observability.victorialogs_url")
        })
}

fn quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

fn list(csv: Option<&str>) -> Vec<String> {
    csv.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The LogsQL filter: the user's query, then the level and source filters.
fn filter(q: &LogQuery, with_levels: bool, with_sources: bool) -> String {
    let mut parts = vec![match q.query.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => format!("({s})"),
        _ => "*".to_owned(),
    }];
    let levels = list(q.levels.as_deref());
    if with_levels && !levels.is_empty() {
        let l: Vec<String> = levels.iter().map(|l| quote(l)).collect();
        parts.push(format!("level:in({})", l.join(",")));
    }
    let sources = list(q.sources.as_deref());
    if with_sources && !sources.is_empty() {
        let s: Vec<String> = sources.iter().map(|s| quote(s)).collect();
        parts.push(format!("source:in({})", s.join(",")));
    }
    parts.join(" AND ")
}

fn window(q: &LogQuery) -> (OffsetDateTime, OffsetDateTime) {
    let minutes = q.minutes.unwrap_or(60).clamp(1, 14 * 24 * 60);
    let end = OffsetDateTime::now_utc();
    (end - time::Duration::minutes(minutes), end)
}

fn rfc(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

async fn select(s: &OpsState, path: &str, params: &[(&str, String)]) -> Result<String> {
    let url = format!("{}{path}", base(s)?);
    let res = s
        .http
        .post(&url)
        .form(params)
        .send()
        .await
        .map_err(|e| Error::Upstream(format!("VictoriaLogs: {e}")))?;
    let status = res.status();
    let body = res
        .text()
        .await
        .map_err(|e| Error::Upstream(format!("VictoriaLogs: {e}")))?;
    if status.as_u16() == 400 {
        return Err(Error::invalid(format!(
            "the query isn't valid LogsQL: {}",
            body.trim()
        )));
    }
    if !status.is_success() {
        return Err(Error::Upstream(format!(
            "VictoriaLogs answered {status}: {}",
            body.trim()
        )));
    }
    Ok(body)
}

/// `floor_webhooks` → `floord.webhooks`; container names lose the compose prefix and suffix.
pub fn source_of(fields: &BTreeMap<String, String>) -> String {
    if let Some(s) = fields.get("source").filter(|s| !s.is_empty()) {
        return s.clone();
    }
    if let Some(c) = fields.get("container_name") {
        let c = c.trim_start_matches('/');
        let c = c.strip_prefix("floor-").unwrap_or(c);
        return c
            .rsplit_once('-')
            .filter(|(_, n)| n.chars().all(|ch| ch.is_ascii_digit()))
            .map(|(name, _)| name)
            .unwrap_or(c)
            .to_owned();
    }
    fields.get("service").cloned().unwrap_or_default()
}

/// `WARNING`, `warn`, `W` → `warn`.
pub fn normalize_level(l: &str) -> String {
    match l.trim().to_ascii_lowercase().as_str() {
        "error" | "err" | "fatal" | "critical" | "crit" | "emergency" | "alert" | "e" => "error",
        "warn" | "warning" | "w" => "warn",
        "info" | "notice" | "i" => "info",
        "debug" | "trace" | "d" => "debug",
        _ => "",
    }
    .to_owned()
}

/// Drop terminal colour codes (`ESC[32m`) some services write into their lines.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            // Parameters, then one final letter.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn value_str(v: serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    }
}

pub async fn query(s: &OpsState, q: &LogQuery) -> Result<Vec<LogLine>> {
    let (start, end) = window(q);
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);
    let logsql = format!(
        "{} | sort by (_time desc) | limit {limit}",
        filter(q, true, true)
    );
    let body = select(
        s,
        "/select/logsql/query",
        &[("query", logsql), ("start", rfc(start)), ("end", rfc(end))],
    )
    .await?;
    let mut out = Vec::new();
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(line)
        else {
            continue;
        };
        let mut fields: BTreeMap<String, String> =
            obj.into_iter().map(|(k, v)| (k, value_str(v))).collect();
        let time = fields
            .remove("_time")
            .and_then(|t| OffsetDateTime::parse(&t, &Rfc3339).ok())
            .unwrap_or(end);
        let message = strip_ansi(&fields.remove("_msg").unwrap_or_default());
        let level = normalize_level(&fields.remove("level").unwrap_or_default());
        let source = source_of(&fields);
        for k in [
            "_stream",
            "_stream_id",
            "source",
            "service",
            "container_name",
            "container_id",
            "image",
            "label",
            "stream",
            "host",
            "timestamp",
            "source_type",
            "container_created_at",
        ] {
            fields.remove(k);
        }
        fields.retain(|k, _| !k.starts_with("label.") && !k.starts_with("_"));
        out.push(LogLine {
            time,
            level,
            source,
            message,
            fields,
        });
    }
    Ok(out)
}

#[derive(Deserialize)]
struct HitsBody {
    #[serde(default)]
    hits: Vec<HitSeries>,
}

#[derive(Deserialize)]
struct HitSeries {
    #[serde(default)]
    fields: BTreeMap<String, String>,
    #[serde(default)]
    timestamps: Vec<String>,
    #[serde(default)]
    values: Vec<u64>,
}

async fn counts_by(
    s: &OpsState,
    q: &LogQuery,
    field: &str,
    with_levels: bool,
    with_sources: bool,
) -> Result<BTreeMap<String, u64>> {
    let (start, end) = window(q);
    let logsql = format!(
        "{} | stats by ({field}) count() hits",
        filter(q, with_levels, with_sources)
    );
    let body = select(
        s,
        "/select/logsql/query",
        &[("query", logsql), ("start", rfc(start)), ("end", rfc(end))],
    )
    .await?;
    let mut out = BTreeMap::new();
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let key = v[field].as_str().unwrap_or_default().to_owned();
        let n = v["hits"]
            .as_str()
            .and_then(|n| n.parse::<u64>().ok())
            .or_else(|| v["hits"].as_u64())
            .unwrap_or(0);
        let key = if field == "level" {
            normalize_level(&key)
        } else {
            key
        };
        *out.entry(key).or_insert(0) += n;
    }
    Ok(out)
}

/// Counts over time by level, and per source and level (each ignoring its own filter, so the
/// filter lists show what unticking would bring back).
pub async fn hits(s: &OpsState, q: &LogQuery) -> Result<LogHits> {
    let (start, end) = window(q);
    let span = (end - start).whole_seconds().max(60) as u64;
    // About 30 bars, on a whole-minute step.
    let step = (span / 30).max(60).div_ceil(60) * 60;
    let body = select(
        s,
        "/select/logsql/hits",
        &[
            ("query", filter(q, true, true)),
            ("start", rfc(start)),
            ("end", rfc(end)),
            ("step", format!("{step}s")),
            ("field", "level".to_owned()),
        ],
    )
    .await?;
    let parsed: HitsBody = serde_json::from_str(&body)
        .map_err(|e| Error::Upstream(format!("VictoriaLogs hits: {e}")))?;
    let first = start.unix_timestamp() - start.unix_timestamp() % step as i64;
    let n = ((end.unix_timestamp() - first) as u64 / step + 1) as usize;
    let buckets: Vec<i64> = (0..n).map(|i| first + (i as u64 * step) as i64).collect();
    let mut levels: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut total = 0;
    for series in parsed.hits {
        let level = normalize_level(
            series
                .fields
                .get("level")
                .map(String::as_str)
                .unwrap_or_default(),
        );
        let row = levels.entry(level).or_insert_with(|| vec![0; n]);
        for (ts, v) in series.timestamps.iter().zip(series.values) {
            let Ok(t) = OffsetDateTime::parse(ts, &Rfc3339) else {
                continue;
            };
            let i = ((t.unix_timestamp() - first).max(0) as u64 / step) as usize;
            if let Some(slot) = row.get_mut(i.min(n - 1)) {
                *slot += v;
                total += v;
            }
        }
    }
    let sources = counts_by(s, q, "source", true, false).await?;
    let level_counts = counts_by(s, q, "level", false, true).await?;
    Ok(LogHits {
        total,
        step_secs: step,
        buckets,
        levels,
        sources,
        level_counts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_quote_values() {
        let q = LogQuery {
            query: Some("project:sl".into()),
            levels: Some("warn,error".into()),
            sources: Some("worker \"x\"".into()),
            ..Default::default()
        };
        assert_eq!(
            filter(&q, true, true),
            r#"(project:sl) AND level:in("warn","error") AND source:in("worker \"x\"")"#
        );
        assert_eq!(filter(&LogQuery::default(), true, true), "*");
    }

    #[test]
    fn colour_codes_go() {
        assert_eq!(
            strip_ansi("\u{1b}[2m2026\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m ok"),
            "2026  INFO ok"
        );
    }

    #[test]
    fn sources_from_containers() {
        let f = |k: &str, v: &str| BTreeMap::from([(k.to_owned(), v.to_owned())]);
        assert_eq!(source_of(&f("container_name", "/floor-emqx-1")), "emqx");
        assert_eq!(source_of(&f("container_name", "floor-openwa-1")), "openwa");
        assert_eq!(
            source_of(&f("source", "floord.webhooks")),
            "floord.webhooks"
        );
    }
}
