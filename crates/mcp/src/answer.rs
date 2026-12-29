//! How Floor's answers are written for a model: compact, cut at whole items, and saying what was
//! left out.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use floor::api::{
    Alert, AlertSeverity, AlertState, AlertsOverview, ConnectOutput, ConnectShell, Device,
    DevicePage, DeviceStatus, FleetCount, FleetCounts, LogLine, SqlResult, SqlTable,
};
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// `text`, at most `max` bytes of it.
pub fn cut(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n… (cut: ask for less, e.g. with a limit)");
    }
    text
}

/// `text` in at most about `max` bytes: its start and its end, since a command's last lines tell
/// as much as its first.
fn ends(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let (mut head, mut tail) = (max / 2, text.len() - max / 2);
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!(
        "{}\n[… {} bytes left out here: ask for less, e.g. with head, tail or grep …]\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

/// How a command on a device went: its output, its errors, then how it ended.
pub fn output(r: &ConnectOutput, max: usize) -> String {
    let mut out = ends(&r.stdout, max / 4 * 3);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !r.stderr.is_empty() {
        let _ = writeln!(out, "[errors]\n{}", ends(&r.stderr, max / 4).trim_end());
    }
    let secs = r.duration_ms as f64 / 1000.0;
    let _ = match (&r.stopped, r.exit_code) {
        (Some(why), _) => write!(out, "[stopped after {secs:.1} s: {why}]"),
        (None, Some(code)) => write!(out, "[exit code {code} after {secs:.1} s]"),
        (None, None) => write!(out, "[ended after {secs:.1} s without an exit code]"),
    };
    out
}

/// What a shell on a device printed, and whether it's still open.
pub fn shell(r: &ConnectShell, max: usize) -> String {
    let mut out = String::new();
    if r.left_out > 0 {
        let _ = writeln!(out, "[… {} older bytes left out …]", r.left_out);
    }
    out.push_str(&ends(&r.output, max));
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    let _ = match &r.ended {
        Some(why) => write!(out, "[shell {} is closed: {why}]", r.session),
        None if r.output.is_empty() => write!(
            out,
            "[shell {} is open; it printed nothing new yet]",
            r.session
        ),
        None => write!(out, "[shell {} is open]", r.session),
    };
    out
}

/// JSON without the spacing. A list that is too long keeps the items that fit whole, so what's
/// left still parses, and says how many there were.
pub fn json(v: &Value, max: usize) -> String {
    let text = v.to_string();
    if text.len() <= max {
        return text;
    }
    let Value::Array(items) = v else {
        return cut(text, max);
    };
    let mut out = String::from("[");
    let mut shown = 0;
    for item in items {
        let item = item.to_string();
        if out.len() + item.len() + 2 > max {
            break;
        }
        if shown > 0 {
            out.push(',');
        }
        out.push_str(&item);
        shown += 1;
    }
    if shown == 0 {
        return cut(text, max);
    }
    let _ = write!(
        out,
        "]\n… (the first {shown} of {}: ask for less, e.g. with a limit)",
        items.len()
    );
    out
}

/// Log lines as text, one entry per line: time, level, source, message, then the other fields
/// as `name=value`. A value the source or message already shows isn't repeated.
pub fn log_lines(lines: &[LogLine], max: usize) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let mut entry = format!(
            "{} {} {}: {}",
            l.time
                .replace_nanosecond(l.time.millisecond() as u32 * 1_000_000)
                .unwrap_or(l.time)
                .format(&Rfc3339)
                .unwrap_or_default(),
            if l.level.is_empty() { "-" } else { &l.level },
            l.source,
            l.message.trim_end()
        );
        for (name, value) in &l.fields {
            if name == "unit" || value.is_empty() || l.source == *value {
                continue;
            }
            if value.len() > 3 && l.message.contains(value.as_str()) {
                continue;
            }
            if value.contains(char::is_whitespace) {
                let _ = write!(entry, " {name}={value:?}");
            } else {
                let _ = write!(entry, " {name}={value}");
            }
        }
        if out.len() + entry.len() + 1 > max {
            if i == 0 {
                return cut(entry, max);
            }
            let _ = write!(
                out,
                "… (the newest {i} of {}: narrow the search or the time)",
                lines.len()
            );
            return out;
        }
        out.push_str(&entry);
        out.push('\n');
    }
    out
}

/// How a project's functions do, as JSON, then the newest `lines` of what they printed as text.
pub fn functions(mut status: Value, lines: usize, max: usize) -> String {
    let printed = match status.as_object_mut().and_then(|s| s.remove("lines")) {
        Some(Value::Array(printed)) => printed,
        _ => Vec::new(),
    };
    let live = |what: &str| status.get(what).is_some_and(|v| !v.is_null());
    let mut out = if live("live") || live("events") {
        cut(status.to_string(), max / 2)
    } else {
        "No functions are live in this project. list_deployments shows what it runs.".into()
    };
    // From the newest back, as many as fit.
    let mut shown = Vec::new();
    let mut left = max.saturating_sub(out.len() + 100);
    for line in printed.iter().rev().take(lines) {
        let text = |name: &str| line.get(name).and_then(Value::as_str).unwrap_or_default();
        let line = format!(
            "{} {}: {}",
            text("at"),
            text("from"),
            text("text").trim_end()
        );
        if line.len() + 1 > left {
            break;
        }
        left -= line.len() + 1;
        shown.push(line);
    }
    if !shown.is_empty() {
        let _ = write!(
            out,
            "\n\nPrinted lately, the newest {} of {} lines, oldest first:",
            shown.len(),
            printed.len()
        );
        for line in shown.iter().rev() {
            out.push('\n');
            out.push_str(line);
        }
    }
    out
}

/// Calls of a project's functions, a line each, then how to get the next page:
/// `2026-12-26T14:32:06.511Z job outage.check · zone 6: dropped 500, try 5 of 5, 30012 ms (timed out) id 01a2…`.
pub fn function_calls(page: &Value, max: usize) -> String {
    let empty = Vec::new();
    let calls = page["calls"].as_array().unwrap_or(&empty);
    let mut out = String::new();
    for c in calls {
        let text = |name: &str| c[name].as_str().unwrap_or_default();
        let n = |name: &str| c[name].as_i64().unwrap_or_default();
        let mut line = format!("{} {} ", text("at"), text("kind"));
        if let Some(method) = c["method"].as_str() {
            let _ = write!(line, "{method} ");
        }
        line.push_str(text("what"));
        if let Some(about) = c["about"].as_str() {
            let _ = write!(line, " · {about}");
        }
        let _ = write!(line, ": {}", text("result"));
        if let Some(status) = c["status"].as_i64() {
            let _ = write!(line, " {status}");
        }
        if n("max_attempts") > 1 {
            let _ = write!(line, ", try {} of {}", n("attempt"), n("max_attempts"));
        }
        let _ = write!(line, ", {} ms", n("took_ms"));
        if let Some(start) = c["start_ms"].as_i64() {
            let _ = write!(line, " of which {start} ms for a cold start");
        }
        if let Some(why) = c["why"].as_str() {
            let _ = write!(line, " ({why})");
        }
        let _ = writeln!(line, " id {}", text("id"));
        if out.len() + line.len() + 200 > max {
            let _ = write!(out, "… cut here: ask for fewer with `limit`, or filter.");
            return out;
        }
        out.push_str(&line);
    }
    if calls.is_empty() {
        out.push_str("No calls match in the last 24 hours. Floor keeps each for that long.\n");
    }
    if let Some(next) = page["next"].as_str() {
        let _ = writeln!(out, "More: before = \"{next}\".");
    }
    if let Some(n @ 1..) = page["left_out"].as_i64() {
        let _ = writeln!(
            out,
            "{n} more calls weren't kept: the project had more than its share."
        );
    }
    out
}

/// Tables, one per line: `public.orders (about 1200 rows): id bigint primary key, note text null`.
pub fn tables(tables: Vec<SqlTable>, max: usize) -> String {
    if tables.is_empty() {
        return "The database has no tables yet.".into();
    }
    let mut out = String::new();
    for t in tables {
        let _ = write!(out, "{}.{}", t.schema, t.name);
        if t.kind != "table" {
            let _ = write!(out, " [{}]", t.kind);
        }
        if let Some(rows) = t.rows_estimate {
            let _ = write!(out, " (about {rows} rows)");
        }
        let columns: Vec<String> = t
            .columns
            .iter()
            .map(|c| {
                let more = match (c.primary_key, c.nullable) {
                    (true, _) => " primary key",
                    (false, true) => " null",
                    (false, false) => "",
                };
                format!("{} {}{more}", c.name, c.type_name)
            })
            .collect();
        let _ = writeln!(out, ": {}", columns.join(", "));
    }
    cut(out, max)
}

/// What a statement read: the columns' names, then each row as a JSON list, whole rows only.
pub fn sql(r: &SqlResult, max: usize) -> String {
    if let Some(e) = &r.error {
        let mut out = format!("Postgres refused it: {}", e.message);
        if let Some(code) = &e.code {
            let _ = write!(out, " ({code})");
        }
        if let Some(line) = e.line {
            let _ = write!(out, " at line {line}");
        }
        return out;
    }
    let names: Vec<&str> = r.columns.iter().map(|c| c.name.as_str()).collect();
    let mut out = serde_json::to_string(&names).unwrap_or_default();
    let mut shown = 0;
    for row in &r.rows {
        let row = serde_json::to_string(row).unwrap_or_default();
        if out.len() + row.len() + 1 > max {
            break;
        }
        out.push('\n');
        out.push_str(&row);
        shown += 1;
    }
    let more = if r.more { "more than " } else { "" };
    if shown as u64 == r.row_count && !r.more {
        let _ = write!(out, "\n({shown} rows)");
    } else {
        let _ = write!(
            out,
            "\n(the first {shown} of {more}{} rows: ask for less, e.g. with LIMIT)",
            r.row_count
        );
    }
    out
}

/// How many alerts of one rule are listed one by one.
const ALERTS_EACH: usize = 10;

/// Alerts by rule: a thousand gateways offline read as one rule with a count and a few of them.
#[derive(Debug, Serialize)]
pub struct Alerts {
    active: Vec<AlertGroup>,
    /// How many resolved in the last 24 hours, and the newest of them.
    resolved_in_24_hours: i64,
    newest_resolved: Vec<AlertGroup>,
    rules: Vec<Rule>,
    /// Whether the metrics the rules watch could be read last time.
    metrics_ok: bool,
}

#[derive(Debug, Serialize)]
struct AlertGroup {
    rule: String,
    severity: AlertSeverity,
    state: AlertState,
    count: usize,
    /// The first of them, in the order Floor gives.
    alerts: Vec<AlertLine>,
}

#[derive(Debug, Serialize)]
struct AlertLine {
    id: uuid::Uuid,
    summary: String,
    started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolved_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    acknowledged_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    silenced_until: Option<String>,
}

#[derive(Debug, Serialize)]
struct Rule {
    name: String,
    description: String,
    expr: String,
    for_minutes: i32,
    severity: AlertSeverity,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

fn grouped(alerts: Vec<Alert>) -> Vec<AlertGroup> {
    let mut groups: Vec<AlertGroup> = Vec::new();
    for a in alerts {
        let at = groups
            .iter()
            .position(|g| g.rule == a.rule && g.state == a.state)
            .unwrap_or_else(|| {
                groups.push(AlertGroup {
                    rule: a.rule.clone(),
                    severity: a.severity,
                    state: a.state,
                    count: 0,
                    alerts: Vec::new(),
                });
                groups.len() - 1
            });
        let group = &mut groups[at];
        group.count += 1;
        if group.alerts.len() < ALERTS_EACH {
            group.alerts.push(AlertLine {
                id: a.id,
                summary: a.summary,
                started_at: seconds(a.started_at),
                resolved_at: a.resolved_at.map(seconds),
                acknowledged_by: a.acknowledged_by,
                silenced_until: a.silenced_until.map(seconds),
            });
        }
    }
    groups
}

pub fn alerts(o: AlertsOverview) -> Alerts {
    Alerts {
        active: grouped(o.active),
        resolved_in_24_hours: o.recent_total,
        newest_resolved: grouped(o.recent),
        rules: o
            .rules
            .into_iter()
            .map(|r| Rule {
                name: r.name,
                description: r.description,
                expr: r.expr,
                for_minutes: r.for_minutes,
                severity: r.severity,
                enabled: r.enabled,
                problem: r.problem,
            })
            .collect(),
        metrics_ok: o.metrics_ok,
    }
}

/// A time to the second.
fn seconds(t: OffsetDateTime) -> String {
    t.replace_nanosecond(0)
        .unwrap_or(t)
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// A device's state in one word: an approved device is `online` or `offline`.
fn state(d: &Device) -> &'static str {
    match d.status {
        DeviceStatus::Pending => "pending",
        DeviceStatus::Revoked => "revoked",
        DeviceStatus::Active if d.online => "online",
        DeviceStatus::Active => "offline",
    }
}

/// The matching devices: how many there are, by state, type, firmware version and organization,
/// and a page of them, a few words each.
#[derive(Debug, Serialize)]
pub struct Fleet {
    matching: i64,
    by_state: BTreeMap<&'static str, i64>,
    by_type: BTreeMap<String, i64>,
    by_firmware: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    by_org: BTreeMap<String, i64>,
    devices: Vec<FleetDevice>,
    /// The next page's `cursor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

#[derive(Debug, Serialize)]
struct FleetDevice {
    hardware_id: String,
    name: String,
    kind: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    firmware: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    org: Option<String>,
    #[serde(skip_serializing_if = "serde_json::Map::is_empty")]
    labels: serde_json::Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_seen: Option<String>,
}

pub fn fleet(counts: FleetCounts, page: DevicePage) -> Fleet {
    let by = |groups: Vec<FleetCount>| groups.into_iter().map(|g| (g.name, g.devices)).collect();
    Fleet {
        matching: counts.total,
        by_state: [
            ("online", counts.online),
            ("offline", counts.offline),
            ("pending", counts.pending),
            ("revoked", counts.revoked),
        ]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .collect(),
        by_type: by(counts.kinds),
        by_firmware: by(counts.firmware),
        by_org: by(counts.orgs),
        next: page.next,
        devices: page
            .devices
            .into_iter()
            .map(|d| FleetDevice {
                state: state(&d),
                last_seen: d.last_seen_at.map(seconds),
                hardware_id: d.hardware_id,
                name: d.name,
                kind: d.kind,
                firmware: d.firmware_version,
                org: d.org,
                labels: d.labels,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::macros::datetime;

    use super::*;

    #[test]
    fn a_long_output_keeps_its_ends_and_how_it_ended() {
        let r = ConnectOutput {
            session: uuid::Uuid::nil(),
            exit_code: None,
            stopped: Some("it ran longer than 30 seconds".into()),
            stdout: format!("first{}last", "é".repeat(5000)),
            stderr: "x".repeat(5000),
            cut: false,
            duration_ms: 30_040,
        };
        let text = output(&r, 1000);
        assert!(text.len() < 1300, "{}", text.len());
        assert!(text.starts_with("firsté") && text.contains("élast\n[errors]\nxx"));
        assert!(text.contains("bytes left out here"));
        assert!(text.ends_with("[stopped after 30.0 s: it ran longer than 30 seconds]"));
    }

    #[test]
    fn a_long_list_is_cut_between_items() {
        let list = Value::Array((0..100).map(|n| json!({ "n": n })).collect());
        assert_eq!(json(&list, 10_000), list.to_string());
        let short = json(&list, 60);
        let (items, note) = short.split_once('\n').unwrap();
        let items: Vec<Value> = serde_json::from_str(items).unwrap();
        assert!(!items.is_empty() && items.len() < 100);
        assert!(note.contains(&format!("the first {} of 100", items.len())));
        // One item too long for the answer is cut like any text.
        assert!(json(&json!(["é".repeat(100)]), 21).contains("cut:"));
    }

    #[test]
    fn functions_show_how_they_do_and_their_newest_lines() {
        let lines: Vec<Value> = (0..50)
            .map(|n| json!({ "at": "2026-12-24T07:19:04Z", "from": "function", "text": format!("line {n}\n") }))
            .collect();
        let status = json!({
            "live": { "deployment": "d1", "runtime": "bun" },
            "events": { "deployment": "d1", "waiting": 2 },
            "instances": [],
            "lines": lines
        });
        let text = functions(status.clone(), 2, 10_000);
        let (json, printed) = text.split_once("\n\n").unwrap();
        let json: Value = serde_json::from_str(json).unwrap();
        assert_eq!(json["events"]["waiting"], 2);
        assert!(json.get("lines").is_none());
        assert_eq!(
            printed,
            "Printed lately, the newest 2 of 50 lines, oldest first:\n\
             2026-12-24T07:19:04Z function: line 48\n2026-12-24T07:19:04Z function: line 49"
        );
        assert!(!functions(status.clone(), 0, 10_000).contains("Printed"));
        // The newest stay when there isn't room for all.
        let short = functions(status, 50, 600);
        assert!(short.len() <= 600 && short.ends_with("line 49"), "{short}");

        let none = json!({ "live": null, "events": null, "instances": [], "lines": [] });
        assert!(functions(none, 100, 10_000).starts_with("No functions are live"));
    }

    #[test]
    fn calls_are_a_line_each() {
        let call = |more: Value| {
            let mut c = json!({
                "id": "01a2", "at": "2026-12-26T14:32:06.511Z", "kind": "job", "what": "outage.check",
                "about": "zone 6", "method": null, "result": "dropped", "status": 500,
                "why": "timed out", "attempt": 5, "max_attempts": 5, "took_ms": 30012, "start_ms": null
            });
            c.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            c
        };
        let request = json!({
            "kind": "request", "method": "GET", "what": "/api/zones", "about": null, "result": "ok",
            "status": 200, "why": null, "attempt": 1, "max_attempts": 1, "took_ms": 940, "start_ms": 820
        });
        let page =
            json!({ "calls": [call(json!({})), call(request)], "next": "01a1", "left_out": 3 });
        assert_eq!(
            function_calls(&page, 10_000),
            "2026-12-26T14:32:06.511Z job outage.check · zone 6: dropped 500, try 5 of 5, 30012 ms (timed out) id 01a2\n\
             2026-12-26T14:32:06.511Z request GET /api/zones: ok 200, 940 ms of which 820 ms for a cold start id 01a2\n\
             More: before = \"01a1\".\n\
             3 more calls weren't kept: the project had more than its share.\n"
        );
        assert!(function_calls(&page, 320).contains("… cut here"));
        let none = json!({ "calls": [], "next": null, "left_out": 0 });
        assert!(function_calls(&none, 10_000).starts_with("No calls match"));
    }

    #[test]
    fn log_lines_read_like_a_log() {
        let line = |message: &str, fields: &[(&str, &str)]| LogLine {
            time: datetime!(2026-12-22 07:19:04.219328 UTC),
            level: "info".into(),
            source: "floor-app-api".into(),
            message: message.into(),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        let lines = [
            line(
                "tick alerts.sweep ok",
                &[
                    ("container", "floor-app-api"),
                    ("ms", "2.7"),
                    ("trigger", "tick alerts.sweep"),
                    ("unit", "floor-app@01a2.service"),
                ],
            ),
            line(
                "GET /api/sites",
                &[("error", "no such site"), ("status", "404")],
            ),
        ];
        assert_eq!(
            log_lines(&lines, 1000),
            "2026-12-22T07:19:04.219Z info floor-app-api: tick alerts.sweep ok ms=2.7\n\
             2026-12-22T07:19:04.219Z info floor-app-api: GET /api/sites error=\"no such site\" status=404\n"
        );
        assert!(
            log_lines(&lines, 100).ends_with("(the newest 1 of 2: narrow the search or the time)")
        );
    }

    #[test]
    fn many_alerts_of_one_rule_are_one_entry() {
        let alert = |n: u32, rule: &str, state: &str| {
            json!({
                "id": format!("00000000-0000-0000-0000-{n:012}"),
                "rule": rule,
                "severity": "warning",
                "summary": format!("SL-GW-{n:04} has not reported"),
                "labels": { "project": "sl" },
                "value": 1.0,
                "state": state,
                "started_at": "2026-12-22T07:00:00.5Z"
            })
        };
        let mut active: Vec<Value> = (0..1000)
            .map(|n| alert(n, "Device offline", "firing"))
            .collect();
        active.push(alert(1000, "Queue stuck", "pending"));
        let o: AlertsOverview = serde_json::from_value(json!({
            "active": active,
            "recent": [],
            "recent_total": 1200,
            "rules": [],
            "recipients": [],
            "notify_project": null,
            "metrics_ok": true
        }))
        .unwrap();
        let v = serde_json::to_value(alerts(o)).unwrap();
        assert_eq!(v["active"].as_array().unwrap().len(), 2);
        assert_eq!(v["active"][0]["count"], 1000);
        assert_eq!(v["active"][0]["alerts"].as_array().unwrap().len(), 10);
        assert_eq!(
            v["active"][0]["alerts"][0]["started_at"],
            "2026-12-22T07:00:00Z"
        );
        assert_eq!(v["resolved_in_24_hours"], 1200);
        assert_eq!(v["active"][1]["rule"], "Queue stuck");
        assert_eq!(v["active"][1]["state"], "pending");
    }

    fn device(n: u32, online: bool, firmware: &str, org: &str) -> Device {
        serde_json::from_value(json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "project": "sl",
            "hardware_id": format!("SL-GW-{n:04}"),
            "name": format!("Gateway {n}"),
            "kind": "ESP32 gateway",
            "status": if n == 9 { "pending" } else { "active" },
            "key_fingerprint": "",
            "labels": { "site": if n.is_multiple_of(2) { "Clifton" } else { "Saddar" } },
            "claim_code_hint": null,
            "claim_code_registered": false,
            "firmware_version": firmware,
            "claimed_at": "2026-12-01T00:00:00Z",
            "approved_at": null,
            "approved_by": null,
            "last_token_at": null,
            "token_count": 0,
            "mqtt_topics": "",
            "online": online,
            "connected_at": null,
            "last_seen_at": "2026-12-22T07:00:00.123Z",
            "client_ip": null,
            "health": null,
            "health_at": null,
            "type_version": null,
            "org_id": null,
            "org": org
        }))
        .unwrap()
    }

    #[test]
    fn a_fleet_is_counted_and_short() {
        let group = |name: &str, devices| FleetCount {
            name: name.into(),
            devices,
        };
        let counts = FleetCounts {
            total: 10,
            online: 7,
            offline: 2,
            pending: 1,
            revoked: 0,
            kinds: vec![group("ESP32 gateway", 10)],
            firmware: vec![group("1.4.2", 9), group("1.4.1", 1)],
            orgs: vec![],
        };
        let page = DevicePage {
            devices: vec![
                device(8, false, "1.4.2", "metro"),
                device(9, false, "1.4.1", "metro"),
            ],
            next: Some("abc".into()),
        };
        let v = serde_json::to_value(fleet(counts, page)).unwrap();
        assert_eq!(v["matching"], 10);
        assert_eq!(
            v["by_state"],
            json!({ "online": 7, "offline": 2, "pending": 1 })
        );
        assert_eq!(v["by_firmware"], json!({ "1.4.1": 1, "1.4.2": 9 }));
        assert!(v.get("by_org").is_none());
        assert_eq!(v["next"], "abc");
        assert_eq!(v["devices"][0]["state"], "offline");
        assert_eq!(v["devices"][0]["last_seen"], "2026-12-22T07:00:00Z");
        assert_eq!(v["devices"][1]["state"], "pending");
    }
}
