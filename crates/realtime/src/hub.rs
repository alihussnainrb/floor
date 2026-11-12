//! The hub: one broadcast stream per project. Each connection keeps its own channel patterns and
//! skips everything else, and MQTT messages only enter a project's stream while someone listens.
//!
//! Channels:
//! - `devices`: presence and health changes of the project's devices;
//! - `mqtt:<topic>`: device messages, subscribed with MQTT filters such as `mqtt:sl/+/telemetry`;
//! - `app:<name>`: anything a product's backend publishes.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use floor_core::{Error, Result};
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use tokio::sync::broadcast;

/// Messages a slow client may fall behind by before it skips ahead.
const BUFFER: usize = 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Msg {
    pub channel: String,
    pub data: Value,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

#[derive(Default)]
pub struct Hub {
    projects: Mutex<HashMap<String, broadcast::Sender<Arc<Msg>>>>,
    published: AtomicU64,
}

impl Hub {
    /// Send to everyone in `project` listening on `channel`; returns how many connections got it.
    pub fn publish(&self, project: &str, channel: String, data: Value) -> usize {
        let tx = self
            .projects
            .lock()
            .expect("hub lock")
            .get(project)
            .cloned();
        match tx {
            Some(tx) if tx.receiver_count() > 0 => {
                self.published.fetch_add(1, Ordering::Relaxed);
                tx.send(Arc::new(Msg {
                    channel,
                    data,
                    at: OffsetDateTime::now_utc(),
                }))
                .unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// Whether anyone in `project` is connected (so the bridge can skip building messages).
    pub fn listening(&self, project: &str) -> bool {
        self.projects
            .lock()
            .expect("hub lock")
            .get(project)
            .is_some_and(|tx| tx.receiver_count() > 0)
    }

    pub fn subscribe(&self, project: &str) -> broadcast::Receiver<Arc<Msg>> {
        self.projects
            .lock()
            .expect("hub lock")
            .entry(project.to_owned())
            .or_insert_with(|| broadcast::channel(BUFFER).0)
            .subscribe()
    }

    /// Open connections per project.
    pub fn connections(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = self
            .projects
            .lock()
            .expect("hub lock")
            .iter()
            .map(|(p, tx)| (p.clone(), tx.receiver_count()))
            .filter(|(_, n)| *n > 0)
            .collect();
        out.sort();
        out
    }

    pub fn published(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pattern {
    Exact(String),
    /// `mqtt:` plus an MQTT topic filter.
    Mqtt(String),
}

impl Pattern {
    pub fn matches(&self, channel: &str) -> bool {
        match self {
            Self::Exact(c) => c == channel,
            Self::Mqtt(filter) => channel
                .strip_prefix("mqtt:")
                .is_some_and(|topic| topic_matches(filter, topic)),
        }
    }
}

/// MQTT filter matching: `+` is one level, `#` (last) is any number of levels, including none.
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn valid_filter(f: &str) -> bool {
    let levels: Vec<&str> = f.split('/').collect();
    levels.iter().enumerate().all(|(i, l)| match *l {
        "#" => i == levels.len() - 1,
        "+" => true,
        l => !l.is_empty() && !l.contains(['+', '#']),
    })
}

/// One channel name a client may subscribe to in project `slug`.
pub fn parse_pattern(slug: &str, s: &str) -> Result<Pattern> {
    let s = s.trim();
    if s == "devices" {
        return Ok(Pattern::Exact(s.to_owned()));
    }
    if let Some(name) = s.strip_prefix("app:") {
        if valid_name(name) {
            return Ok(Pattern::Exact(s.to_owned()));
        }
        return Err(Error::invalid(format!(
            "app channel {name:?} must be 1-64 chars of a-z, 0-9, '.', '_' and '-'"
        )));
    }
    if let Some(filter) = s.strip_prefix("mqtt:") {
        let first = filter.split('/').next().unwrap_or("");
        if first != slug {
            return Err(Error::forbidden(format!(
                "MQTT channels must start with this project's prefix, e.g. mqtt:{slug}/+/telemetry"
            )));
        }
        if valid_filter(filter) {
            return Ok(Pattern::Mqtt(filter.to_owned()));
        }
        return Err(Error::invalid(format!(
            "{filter:?} isn't an MQTT topic filter"
        )));
    }
    Err(Error::invalid(format!(
        "unknown channel {s:?}; use devices, app:<name> or mqtt:<topic filter>"
    )))
}

/// A comma-separated list of channels.
pub fn parse_patterns(slug: &str, list: &str) -> Result<Vec<Pattern>> {
    let pats = list
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_pattern(slug, s))
        .collect::<Result<Vec<_>>>()?;
    if pats.len() > 50 {
        return Err(Error::invalid(
            "subscribe to at most 50 channels per connection",
        ));
    }
    Ok(pats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mqtt_filters() {
        assert!(topic_matches("sl/+/telemetry", "sl/SL-GW-0142/telemetry"));
        assert!(!topic_matches("sl/+/telemetry", "sl/SL-GW-0142/health"));
        assert!(topic_matches("sl/#", "sl/SL-GW-0142/app/lamp/3"));
        assert!(topic_matches("sl/SL-GW-0142/#", "sl/SL-GW-0142"));
        assert!(!topic_matches("sl/+", "sl/a/b"));
        assert!(!topic_matches("sl/x", "sl/x/y"));
    }

    #[test]
    fn patterns_stay_in_their_project() {
        assert_eq!(
            parse_pattern("sl", "devices").unwrap(),
            Pattern::Exact("devices".into())
        );
        assert!(parse_pattern("sl", "app:alerts").is_ok());
        assert!(parse_pattern("sl", "mqtt:sl/+/telemetry").is_ok());
        assert!(matches!(
            parse_pattern("sl", "mqtt:sac/#"),
            Err(Error::Forbidden(_))
        ));
        assert!(matches!(
            parse_pattern("sl", "mqtt:#"),
            Err(Error::Forbidden(_))
        ));
        assert!(parse_pattern("sl", "mqtt:sl/#/x").is_err());
        assert!(parse_pattern("sl", "app:Bad Name").is_err());
        assert!(parse_pattern("sl", "everything").is_err());
        let p = parse_pattern("sl", "mqtt:sl/+/health").unwrap();
        assert!(p.matches("mqtt:sl/SL-GW-1/health"));
        assert!(!p.matches("devices"));
    }

    #[tokio::test]
    async fn publishes_only_to_listeners() {
        let hub = Hub::default();
        assert_eq!(hub.publish("sl", "devices".into(), Value::Null), 0);
        let mut rx = hub.subscribe("sl");
        assert!(hub.listening("sl"));
        assert!(!hub.listening("sac"));
        assert_eq!(
            hub.publish("sl", "app:x".into(), serde_json::json!({"a": 1})),
            1
        );
        assert_eq!(rx.recv().await.unwrap().channel, "app:x");
        assert_eq!(hub.connections(), vec![("sl".to_owned(), 1)]);
    }
}
