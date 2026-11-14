//! Ships floord's own log events (and workers' log lines) to VictoriaLogs, so they can be
//! searched next to the daemons' container logs wherever floord runs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::mpsc;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

/// Events from workers use this target, with `project` and `worker` fields.
pub const WORKER_TARGET: &str = "floor_worker";

const QUEUE: usize = 20_000;
const BATCH: usize = 1_000;

/// A tracing layer that queues each event for VictoriaLogs. Events are dropped, never awaited,
/// when the queue is full (VictoriaLogs down for a long time).
pub struct ShipLayer {
    tx: mpsc::Sender<String>,
}

/// Start shipping to `url` (`http://victorialogs:9428`); call inside the tokio runtime.
pub fn layer(url: &str) -> ShipLayer {
    ShipLayer { tx: sender(url) }
}

/// A queue of JSON lines (with `_msg`, `_time` and `service`) sent to VictoriaLogs at `url` in
/// batches; call inside the tokio runtime.
pub fn sender(url: &str) -> mpsc::Sender<String> {
    let (tx, rx) = mpsc::channel(QUEUE);
    let endpoint = format!(
        "{}/insert/jsonline?_stream_fields=service&_msg_field=_msg&_time_field=_time",
        url.trim_end_matches('/')
    );
    tokio::spawn(send(endpoint, rx));
    tx
}

async fn send(endpoint: String, mut rx: mpsc::Receiver<String>) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let mut failing = false;
    while let Some(first) = rx.recv().await {
        let mut body = first;
        body.push('\n');
        let mut n = 1;
        // Gather what else arrives within a second, up to a batch.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
        while n < BATCH {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(line)) => {
                    body.push_str(&line);
                    body.push('\n');
                    n += 1;
                }
                _ => break,
            }
        }
        let ok = http
            .post(&endpoint)
            .body(body)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success());
        // Say so once, to standard error only (a log event would loop back here).
        if !ok && !failing {
            eprintln!("floord: shipping logs to VictoriaLogs failed; retrying with the next batch");
        }
        failing = !ok;
    }
}

#[derive(Default)]
struct Fields(BTreeMap<String, serde_json::Value>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let mut s = String::new();
        let _ = write!(s, "{value:?}");
        self.0
            .insert(field.name().to_owned(), serde_json::Value::String(s));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), value.into());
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

impl<S: Subscriber> Layer<S> for ShipLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let target = meta.target();
        // The HTTP client's own events would describe shipping itself.
        if ["hyper", "reqwest", "h2", "rustls", "tokio_util"]
            .iter()
            .any(|p| target.starts_with(p))
        {
            return;
        }
        let mut f = Fields::default();
        event.record(&mut f);
        let mut obj = f.0;
        let msg = match obj.remove("message") {
            Some(serde_json::Value::String(s)) => s,
            Some(v) => v.to_string(),
            None => String::new(),
        };
        let source = if target == WORKER_TARGET {
            let w = obj.get("worker").and_then(|v| v.as_str()).unwrap_or("?");
            format!("worker {w}")
        } else {
            source_for(target)
        };
        obj.insert("_msg".into(), msg.into());
        obj.insert(
            "_time".into(),
            OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_default()
                .into(),
        );
        obj.insert(
            "level".into(),
            meta.level().as_str().to_ascii_lowercase().into(),
        );
        obj.insert("source".into(), source.into());
        obj.insert("service".into(), "floord".into());
        obj.insert("target".into(), target.into());
        if let Ok(line) = serde_json::to_string(&obj) {
            let _ = self.tx.try_send(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_from_targets() {
        assert_eq!(source_for("floor_webhooks::deliver"), "floord.webhooks");
        assert_eq!(source_for("floord::server"), "floord");
        assert_eq!(source_for("tower_http::trace::on_response"), "floord.http");
    }
}
