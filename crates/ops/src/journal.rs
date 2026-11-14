//! Ships the system journal to VictoriaLogs, in place of a log agent (Vector). On a Floor server
//! the daemons (Postgres, Valkey, MediaMTX, VictoriaMetrics and VictoriaLogs, Podman's containers)
//! log to journald; floord follows it with `journalctl` and sends each entry on in the shape of its
//! own lines (`source`, `level`, `_msg`), so the console's log filters work unchanged.
//!
//! Where it got to is kept in a cursor file, so a restart neither loses nor repeats entries.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// What to follow.
#[derive(Debug, Clone)]
pub struct JournalConfig {
    /// Only these units (`postgresql@17-main.service`); empty: the whole system journal.
    pub units: Vec<String>,
    /// Where the last shipped entry's cursor is kept.
    pub cursor_file: PathBuf,
}

/// Follow the journal and ship it to VictoriaLogs at `url`; call inside the tokio runtime.
pub fn follow(url: &str, cfg: JournalConfig) {
    let tx = crate::ship::sender(url);
    tokio::spawn(async move {
        let mut warned = false;
        loop {
            match run(&cfg, &tx).await {
                Ok(()) => {}
                Err(e) if !warned => {
                    tracing::warn!(error = %e, "can't follow the system journal; retrying every minute");
                    warned = true;
                }
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(if warned { 60 } else { 5 })).await;
        }
    });
}

async fn run(cfg: &JournalConfig, tx: &tokio::sync::mpsc::Sender<String>) -> std::io::Result<()> {
    let mut cmd = Command::new("journalctl");
    cmd.args([
        "--follow",
        "--output=json",
        "--all",
        "--quiet",
        "--no-pager",
    ]);
    match read_cursor(&cfg.cursor_file) {
        Some(c) => cmd.arg(format!("--after-cursor={c}")),
        // The first time: from now on, not the machine's whole history.
        None => cmd.arg("--lines=0"),
    };
    for u in &cfg.units {
        cmd.arg(format!("--unit={u}"));
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("no stdout"))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut cursor = None::<String>;
    let mut saved = tokio::time::Instant::now();
    while let Some(line) = lines.next_line().await? {
        let Ok(Value::Object(entry)) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(c) = entry.get("__CURSOR").and_then(Value::as_str) {
            cursor = Some(c.to_owned());
        }
        if let Some(out) = entry_line(&entry) {
            // Wait rather than drop: journald keeps entries while VictoriaLogs catches up.
            if tx.send(out).await.is_err() {
                break;
            }
        }
        if saved.elapsed() > Duration::from_secs(5)
            && let Some(c) = &cursor
        {
            write_cursor(&cfg.cursor_file, c);
            saved = tokio::time::Instant::now();
        }
    }
    if let Some(c) = &cursor {
        write_cursor(&cfg.cursor_file, c);
    }
    let status = child.wait().await?;
    Err(std::io::Error::other(format!(
        "journalctl exited: {status}"
    )))
}

fn read_cursor(path: &Path) -> Option<String> {
    let c = std::fs::read_to_string(path).ok()?;
    let c = c.trim();
    (!c.is_empty()).then(|| c.to_owned())
}

fn write_cursor(path: &Path, cursor: &str) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, cursor).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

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
            "error" | "fatal" | "panic" | "critical" => Some("error"),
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

/// One journal entry as a VictoriaLogs JSON line; `None` for entries not worth shipping (floord's
/// own, which it ships itself with more fields, and empty ones).
pub fn entry_line(e: &Map<String, Value>) -> Option<String> {
    let msg = e.get("MESSAGE").and_then(text)?;
    if msg.trim().is_empty() {
        return None;
    }
    let unit = e.get("_SYSTEMD_UNIT").and_then(text).unwrap_or_default();
    let source = source_of_entry(e);
    if unit == "floord.service" || source == "floord" {
        return None;
    }
    let mut out = Map::new();
    let mut text_of = msg.clone();
    // JSON lines (VictoriaMetrics, OpenWA, most apps) keep their fields; their own message is
    // the line's text.
    if msg.starts_with('{')
        && let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(&msg)
    {
        for (k, v) in parsed {
            match (k.as_str(), &v) {
                ("message" | "msg", Value::String(s)) if !s.is_empty() => text_of = s.clone(),
                ("_msg" | "_time" | "source" | "service", _) => {}
                _ => {
                    out.insert(k, v);
                }
            }
        }
    }
    let level = out
        .get("level")
        .and_then(Value::as_str)
        .map(crate::logs::normalize_level)
        .filter(|l| !l.is_empty())
        .or_else(|| level_word(&msg).map(str::to_owned))
        .unwrap_or_else(|| {
            priority_level(&e.get("PRIORITY").and_then(text).unwrap_or_default()).to_owned()
        });
    let time = e
        .get("__REALTIME_TIMESTAMP")
        .and_then(text)
        .and_then(|us| us.parse::<i128>().ok())
        .and_then(|us| OffsetDateTime::from_unix_timestamp_nanos(us * 1000).ok())
        .unwrap_or_else(OffsetDateTime::now_utc);
    out.insert("_msg".into(), crate::logs::strip_ansi(&text_of).into());
    out.insert(
        "_time".into(),
        time.format(&Rfc3339).unwrap_or_default().into(),
    );
    out.insert("level".into(), level.into());
    out.insert("service".into(), source.clone().into());
    out.insert("source".into(), source.into());
    if !unit.is_empty() {
        out.insert("unit".into(), unit.into());
    }
    if let Some(h) = e.get("_HOSTNAME").and_then(text) {
        out.insert("host".into(), h.into());
    }
    serde_json::to_string(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn shipped(v: Value) -> Value {
        serde_json::from_str(&entry_line(&entry(v)).unwrap()).unwrap()
    }

    #[test]
    fn postgres_over_syslog() {
        let v = shipped(json!({
            "MESSAGE": "[7-1] 2026-11-14 17:53:15.643 UTC [9168] postgres@floor ERROR:  relation \"x\" does not exist",
            "SYSLOG_IDENTIFIER": "postgres",
            "_SYSTEMD_UNIT": "postgresql@17-main.service",
            "PRIORITY": "4",
            "__REALTIME_TIMESTAMP": "1794650400000000",
        }));
        assert_eq!(v["source"], "postgres");
        assert_eq!(v["level"], "error");
        assert_eq!(v["_time"], "2026-11-14T10:00:00Z");
        assert_eq!(v["unit"], "postgresql@17-main.service");
    }

    #[test]
    fn container_json_lines_keep_their_fields() {
        let v = shipped(json!({
            "MESSAGE": "{\"level\":\"WARN\",\"message\":\"session closed\",\"session\":\"main\"}",
            "CONTAINER_NAME": "systemd-openwa",
            "SYSLOG_IDENTIFIER": "conmon",
            "PRIORITY": "6",
        }));
        assert_eq!(v["source"], "openwa");
        assert_eq!(v["level"], "warn");
        assert_eq!(v["session"], "main");
        assert_eq!(v["_msg"], "session closed");
    }

    #[test]
    fn priority_when_nothing_else_says() {
        let v = shipped(
            json!({ "MESSAGE": "disk is slow", "_SYSTEMD_UNIT": "mediamtx.service", "PRIORITY": "4" }),
        );
        assert_eq!(v["source"], "mediamtx");
        assert_eq!(v["level"], "warn");
    }

    #[test]
    fn binary_messages_and_skips() {
        let v = shipped(json!({ "MESSAGE": [104, 105, 0xff], "SYSLOG_IDENTIFIER": "valkey" }));
        assert_eq!(v["_msg"], "hi\u{fffd}");
        assert!(
            entry_line(&entry(
                json!({ "MESSAGE": "x", "_SYSTEMD_UNIT": "floord.service" })
            ))
            .is_none()
        );
        assert!(entry_line(&entry(json!({ "MESSAGE": "  ", "SYSLOG_IDENTIFIER": "a" }))).is_none());
        assert!(entry_line(&entry(json!({ "SYSLOG_IDENTIFIER": "a" }))).is_none());
    }
}
