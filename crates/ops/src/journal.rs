//! Reading the system journal, where everything on a Floor server logs: floord (its JSON lines,
//! workers' included), the daemons (Postgres, Valkey, MediaMTX) and Podman's containers. There
//! is no log store besides journald, so nothing ships logs anywhere: the console's log explorer
//! reads entries straight from `journalctl` (see `logs`).

use std::collections::BTreeMap;

use floor::api::LogLine;
use serde_json::{Map, Value};
use time::OffsetDateTime;

use crate::logs::{WORKER_TARGET, normalize_level, strip_ansi};

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        // journald gives non-UTF-8 (or binary) fields as byte arrays.
        Value::Array(bytes) => {
            let b: Vec<u8> = bytes
                .iter()
                .filter_map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect();
            Some(String::from_utf8_lossy(&b).into_owned())
        }
        _ => None,
    }
}

fn value_str(v: Value) -> String {
    match v {
        Value::String(s) => s,
        other => other.to_string(),
    }
}

/// `floor_webhooks::deliver` → `floord.webhooks`, `tower_http::trace` → `floord.http`.
pub fn source_for(target: &str) -> String {
    let first = target.split("::").next().unwrap_or(target);
    match first {
        "floord" => "floord".to_owned(),
        "tower_http" => "floord.http".to_owned(),
        t => match t.strip_prefix("floor_") {
            Some(m) => format!("floord.{m}"),
            None => format!("floord.{t}"),
        },
    }
}

/// The service an entry is from: its container's name, else its syslog identifier, else its unit.
pub fn source_of_entry(e: &Map<String, Value>) -> String {
    let field = |k: &str| e.get(k).and_then(text).filter(|s| !s.is_empty());
    if let Some(c) = field("CONTAINER_NAME") {
        // Quadlet names a unit's container `systemd-<unit>` unless told otherwise.
        return c.strip_prefix("systemd-").unwrap_or(&c).to_owned();
    }
    if let Some(s) = field("SYSLOG_IDENTIFIER") {
        return s;
    }
    if let Some(u) = field("_SYSTEMD_UNIT") {
        let u = u.strip_suffix(".service").unwrap_or(&u);
        return u.split('@').next().unwrap_or(u).to_owned();
    }
    field("_COMM").unwrap_or_else(|| "journal".to_owned())
}

/// The first level word in a plain-text line (`ERROR:`, `[warn]`, `level=info`).
fn level_word(msg: &str) -> Option<&'static str> {
    msg.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .take(40)
        .find_map(|w| match w.to_ascii_lowercase().as_str() {
            "error" | "fatal" | "panic" | "panicked" | "critical" => Some("error"),
            "warn" | "warning" => Some("warn"),
            "info" | "notice" | "log" => Some("info"),
            "debug" | "trace" => Some("debug"),
            _ => None,
        })
}

fn priority_level(p: &str) -> &'static str {
    match p {
        "0" | "1" | "2" | "3" => "error",
        "4" => "warn",
        "7" => "debug",
        _ => "info",
    }
}

/// One journal entry (`journalctl --output=json`) as a log line; `None` for empty ones.
pub fn line_of(e: &Map<String, Value>) -> Option<LogLine> {
    let msg = e.get("MESSAGE").and_then(text)?;
    if msg.trim().is_empty() {
        return None;
    }
    let unit = e.get("_SYSTEMD_UNIT").and_then(text).unwrap_or_default();
    let mut source = source_of_entry(e);
    let mut fields = BTreeMap::new();
    let mut message = msg.clone();
    let mut level = String::new();
    // JSON lines (floord's own, most apps) keep their fields; their own message is the
    // line's text.
    if msg.starts_with('{')
        && let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(&msg)
    {
        for (k, v) in parsed {
            match (k.as_str(), v) {
                ("message" | "msg", Value::String(s)) if !s.is_empty() => message = s,
                ("level", v) => level = normalize_level(&value_str(v)),
                // The span floord was in (a request): its fields, such as the request id.
                ("span", Value::Object(span)) => {
                    for (k, v) in span {
                        if k != "name" && !v.is_null() {
                            fields.entry(k).or_insert_with(|| value_str(v));
                        }
                    }
                }
                ("timestamp" | "time" | "span" | "spans" | "_msg" | "_time", _) => {}
                (_, Value::Null) => {}
                (_, v) => {
                    fields.insert(k, value_str(v));
                }
            }
        }
    }
    if unit == "floord.service" || source == "floord" {
        source = match fields.get("target").map(String::as_str) {
            Some(WORKER_TARGET) => {
                format!(
                    "worker {}",
                    fields.get("worker").map_or("?", String::as_str)
                )
            }
            Some(t) => source_for(t),
            None => "floord".to_owned(),
        };
    }
    if level.is_empty() {
        level = level_word(&message)
            .unwrap_or_else(|| {
                priority_level(&e.get("PRIORITY").and_then(text).unwrap_or_default())
            })
            .to_owned();
    }
    let time = e
        .get("__REALTIME_TIMESTAMP")
        .and_then(text)
        .and_then(|us| us.parse::<i128>().ok())
        .and_then(|us| OffsetDateTime::from_unix_timestamp_nanos(us * 1000).ok())
        .unwrap_or_else(OffsetDateTime::now_utc);
    if !unit.is_empty() {
        fields.insert("unit".into(), unit);
    }
    if let Some(c) = e.get("CONTAINER_NAME").and_then(text) {
        fields.insert("container".into(), c);
    }
    Some(LogLine {
        time,
        level,
        source,
        message: strip_ansi(&message),
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(v: Value) -> LogLine {
        line_of(v.as_object().unwrap()).unwrap()
    }

    #[test]
    fn postgres_over_syslog() {
        let l = line(json!({
            "MESSAGE": "[7-1] 2026-11-14 17:53:15.643 UTC [9168] postgres@floor ERROR:  relation \"x\" does not exist",
            "SYSLOG_IDENTIFIER": "postgres",
            "_SYSTEMD_UNIT": "postgresql@17-main.service",
            "PRIORITY": "4",
            "__REALTIME_TIMESTAMP": "1794650400000000",
        }));
        assert_eq!(l.source, "postgres");
        assert_eq!(l.level, "error");
        assert_eq!(l.time.unix_timestamp(), 1_794_650_400);
        assert_eq!(l.fields["unit"], "postgresql@17-main.service");
    }

    #[test]
    fn floord_lines_and_workers() {
        let l = line(json!({
            "MESSAGE": "{\"timestamp\":\"x\",\"level\":\"WARN\",\"message\":\"delivery failed\",\"target\":\"floor_webhooks::deliver\",\"project\":\"sl\",\"attempt\":3}",
            "_SYSTEMD_UNIT": "floord.service",
            "SYSLOG_IDENTIFIER": "floord",
            "PRIORITY": "6",
        }));
        assert_eq!(l.source, "floord.webhooks");
        assert_eq!(l.level, "warn");
        assert_eq!(l.message, "delivery failed");
        assert_eq!(l.fields["project"], "sl");
        assert_eq!(l.fields["attempt"], "3");
        assert!(!l.fields.contains_key("timestamp"));
        let w = line(json!({
            "MESSAGE": "{\"level\":\"INFO\",\"message\":\"hi\",\"target\":\"floor_worker\",\"worker\":\"alerts\"}",
            "_SYSTEMD_UNIT": "floord.service",
        }));
        assert_eq!(w.source, "worker alerts");
    }

    #[test]
    fn containers_and_priorities() {
        let l = line(json!({
            "MESSAGE": "{\"level\":\"WARN\",\"message\":\"session closed\",\"session\":\"main\"}",
            "CONTAINER_NAME": "systemd-garage",
            "SYSLOG_IDENTIFIER": "conmon",
            "PRIORITY": "6",
        }));
        assert_eq!(l.source, "garage");
        assert_eq!(l.level, "warn");
        assert_eq!(l.fields["session"], "main");
        let p = line(
            json!({ "MESSAGE": "disk is slow", "_SYSTEMD_UNIT": "mediamtx.service", "PRIORITY": "4" }),
        );
        assert_eq!(p.source, "mediamtx");
        assert_eq!(p.level, "warn");
    }

    #[test]
    fn binary_and_empty() {
        let l = line(json!({ "MESSAGE": [104, 105, 0xff], "SYSLOG_IDENTIFIER": "valkey" }));
        assert_eq!(l.message, "hi\u{fffd}");
        let none = |v: Value| line_of(v.as_object().unwrap()).is_none();
        assert!(none(json!({ "MESSAGE": "  ", "SYSLOG_IDENTIFIER": "a" })));
        assert!(none(json!({ "SYSLOG_IDENTIFIER": "a" })));
    }

    #[test]
    fn sources_from_targets() {
        assert_eq!(source_for("floor_webhooks::deliver"), "floord.webhooks");
        assert_eq!(source_for("floord::server"), "floord");
        assert_eq!(source_for("tower_http::trace::on_response"), "floord.http");
    }
}
