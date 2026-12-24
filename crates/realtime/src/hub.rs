//! The hub: one broadcast stream per project. Each connection keeps its own channel patterns and
//! skips everything else, and MQTT messages only enter a project's stream while someone listens.
//!
//! Channels:
//! - `devices`: presence and health changes of the project's devices;
//! - `mqtt:<topic>`: device messages, subscribed with MQTT filters such as `mqtt:sl/+/telemetry`;
//! - `app:<name>`: anything a product's backend publishes.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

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
    /// The organization (Auth org id) the message belongs to: the device's, for `devices` and
    /// `mqtt:` messages; the one an `app:` message was published into. Signed-in users hear a
    /// message with an org only when it's their active one. Never sent to listeners.
    #[serde(skip)]
    pub org: Option<Arc<str>>,
}

/// Who may listen on a declared `app:` channel (`floor::channel!(…, can = "…", scope = org)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelRule {
    /// Project roles that may listen (from the backend's permissions); none means any role.
    pub roles: Vec<String>,
    /// The permission, for users whose active organization's role allows it.
    pub permission: Option<String>,
    /// Messages are published into one organization and only its members hear them.
    pub org: bool,
    /// Declared in the project's settings, not by its live backend.
    pub from_settings: bool,
}

/// What a project's signed-in users may hear on `devices` and `mqtt:` channels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeviceChannels {
    /// Everything (projects from before organizations).
    #[default]
    All,
    /// Only their active organization's devices.
    Org,
    /// Nothing: the dashboard goes through the backend.
    None,
}

impl DeviceChannels {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "org" => Some(Self::Org),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Org => "org",
            Self::None => "none",
        }
    }
}

/// A project's realtime access settings and declared channels, as the hub enforces them.
#[derive(Debug, Clone, Default)]
pub struct Access {
    pub device_channels: DeviceChannels,
    /// Undeclared `app:` channels refused to signed-in users.
    pub declared_only: bool,
    pub channels: HashMap<String, ChannelRule>,
}

#[derive(Default)]
pub struct Hub {
    projects: Mutex<HashMap<String, broadcast::Sender<Arc<Msg>>>>,
    published: AtomicU64,
    /// project → hardware id → organization id, for devices that have one.
    device_orgs: RwLock<HashMap<String, HashMap<String, Arc<str>>>>,
    /// Whether they've been read once: until then, a device without one may have one.
    device_orgs_read: AtomicBool,
    /// project → its access settings, once loaded.
    access: RwLock<HashMap<String, Arc<Access>>>,
}

impl Hub {
    /// Send to everyone in `project` listening on `channel`; returns how many connections got it.
    /// A `devices` or `mqtt:` message carries its device's organization.
    pub fn publish(&self, project: &str, channel: String, data: Value) -> usize {
        let org = self.org_of_device_message(project, &channel, &data);
        self.send(project, channel, data, org)
    }

    /// Send into one organization: only its members (and operators, service tokens and
    /// backends) hear it.
    pub fn publish_in(&self, project: &str, channel: String, org: &str, data: Value) -> usize {
        self.send(project, channel, data, Some(Arc::from(org)))
    }

    fn send(&self, project: &str, channel: String, data: Value, org: Option<Arc<str>>) -> usize {
        let tx = self
            .projects
            .lock()
            .expect("hub lock")
            .get(project)
            .cloned();
        match tx {
            Some(tx) if tx.receiver_count() > 0 => {
                // A slowed team (past its spend limit's grace) sends a few a second.
                if !floor_core::meter::admit(project, floor_core::meter::REALTIME_MESSAGES) {
                    return 0;
                }
                self.published.fetch_add(1, Ordering::Relaxed);
                floor_core::meter::add(project, floor_core::meter::REALTIME_MESSAGES, 1);
                tx.send(Arc::new(Msg {
                    channel,
                    data,
                    at: OffsetDateTime::now_utc(),
                    org,
                }))
                .unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// The device a `devices` or `mqtt:` message is about: `data.device`, a command's
    /// `hardware_id`, or the topic's second level.
    fn org_of_device_message(
        &self,
        project: &str,
        channel: &str,
        data: &Value,
    ) -> Option<Arc<str>> {
        let hw = if channel == "devices" {
            data["device"]
                .as_str()
                .or_else(|| data["command"]["hardware_id"].as_str())
                .or_else(|| data["command"]["device"].as_str())
        } else if let Some(topic) = channel.strip_prefix("mqtt:") {
            topic.split('/').nth(1)
        } else {
            None
        }?;
        self.device_org(project, hw)
    }

    /// The device's organization, as last loaded.
    pub fn device_org(&self, project: &str, hardware_id: &str) -> Option<Arc<str>> {
        self.device_orgs
            .read()
            .expect("hub device orgs")
            .get(project)?
            .get(hardware_id)
            .cloned()
    }

    /// Replaces every device's organization (the periodic reload).
    pub fn set_device_orgs(&self, all: HashMap<String, HashMap<String, Arc<str>>>) {
        *self.device_orgs.write().expect("hub device orgs") = all;
        self.device_orgs_read.store(true, Ordering::Release);
    }

    /// Whether [`Hub::device_org`]'s "none" means the device has no organization.
    pub fn knows_device_orgs(&self) -> bool {
        self.device_orgs_read.load(Ordering::Acquire)
    }

    /// One device moved (or left its organization, with `None`): heard at once.
    pub fn set_device_org(&self, project: &str, hardware_id: &str, org: Option<&str>) {
        let mut all = self.device_orgs.write().expect("hub device orgs");
        match org {
            Some(o) => {
                all.entry(project.to_owned())
                    .or_default()
                    .insert(hardware_id.to_owned(), Arc::from(o));
            }
            None => {
                if let Some(p) = all.get_mut(project) {
                    p.remove(hardware_id);
                }
            }
        }
    }

    /// The project's access settings, if loaded.
    pub fn access(&self, project: &str) -> Option<Arc<Access>> {
        self.access
            .read()
            .expect("hub access")
            .get(project)
            .cloned()
    }

    pub fn set_access(&self, project: &str, access: Access) {
        self.access
            .write()
            .expect("hub access")
            .insert(project.to_owned(), Arc::new(access));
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

pub use floor_core::mqtt::topic_matches;
use floor_core::mqtt::valid_filter;

fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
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
