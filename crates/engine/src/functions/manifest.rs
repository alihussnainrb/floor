//! The manifest a build writes into its release (`.floor/manifest.json`, docs/functions.md):
//! read and checked at deploy, so a bad one is refused with its reason and never runs.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use floor::link::TriggerSpec;
use serde::{Deserialize, Serialize};

use crate::{ChannelSpec, CronSpec, Spec, check_specs};

/// The protocol this floord speaks (docs/functions.md).
pub const PROTOCOL: u32 = 1;
const MAX_ROUTES: usize = 1_000;
const MAX_HANDLERS: usize = 64;
const MAX_PERMISSIONS: usize = 500;
/// Events a project's functions handle at once, unless the manifest says.
const DEFAULT_CONCURRENCY: usize = 32;
const MAX_CONCURRENCY: usize = 1_000;
const DEFAULT_MEMORY_MB: u32 = 256;
const DEFAULT_IDLE: Duration = Duration::from_secs(60);

/// What runs the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    /// A JavaScript bundle, run by Bun.
    Bun,
    /// A binary that serves HTTP itself (Rust).
    Native,
}

/// A checked manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub runtime: Runtime,
    /// The bundle or binary, relative to the release's folder.
    pub entry: String,
    pub routes: Vec<Route>,
    pub handlers: Vec<Handler>,
    pub channels: Vec<ChannelSpec>,
    /// Which project roles may do what.
    pub permissions: BTreeMap<String, Grants>,
    pub limits: Limits,
}

/// Who has one permission. The function checks it; unknown keys are refused, since ignoring one
/// would show the wrong people as having it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grants {
    /// The project roles that have it on every record.
    pub roles: Vec<String>,
    /// By role: only on records inside one of these limits (`own`, or one of the app's).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limited: BTreeMap<String, Vec<String>>,
    /// The organization roles that have it. Floor gives it to them when the release goes live.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub org_roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub memory_mb: u32,
    /// Events handled at once.
    pub concurrency: usize,
    /// How long an instance stays up with nothing to do.
    pub idle: Duration,
}

/// A route, for the gateway's limits and the console. The function itself checks who calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub method: String,
    pub path: String,
    pub access: Access,
    pub body_bytes: u64,
    pub timeout: Duration,
}

/// Who a route is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    Public,
    SignedIn,
    /// Users with one of these project roles.
    Roles(Vec<String>),
    /// Users who hold this permission.
    Can(String),
    Device,
}

/// An event handler: its name in `/_floor/events/<name>`, and what it hears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    pub name: Arc<str>,
    pub on: On,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    /// MQTT messages on a filter (absolute, inside the project's prefix).
    Mqtt {
        filter: String,
        batch: Option<BatchOf>,
    },
    /// Device events; none named means all.
    Device(Vec<String>),
    /// The project's events (what its webhooks get); none named means all.
    Event(Vec<String>),
    Job {
        queue: String,
        concurrency: usize,
    },
    Cron(CronSpec),
}

/// Up to `max` messages at once, or what arrived within `window` of the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchOf {
    pub max: usize,
    pub window: Duration,
}

impl On {
    /// The queue its jobs come from, and how many it takes at once.
    pub(super) fn queue(&self) -> Option<(String, usize)> {
        match self {
            On::Job { queue, concurrency } => Some((queue.clone(), *concurrency)),
            On::Cron(c) => Some((floor::link::cron_queue(&c.name), 1)),
            _ => None,
        }
    }

    /// Its kind in metrics and the console.
    pub fn kind(&self) -> &'static str {
        match self {
            On::Mqtt { .. } => "mqtt",
            On::Device(_) => "device",
            On::Event(_) => "event",
            On::Job { .. } => "job",
            On::Cron(_) => "cron",
        }
    }
}

// --- as it's written -------------------------------------------------------------------------

#[derive(Deserialize)]
struct Written {
    protocol: u32,
    runtime: Runtime,
    entry: String,
    #[serde(default)]
    routes: Vec<WrittenRoute>,
    #[serde(default)]
    events: Vec<WrittenEvent>,
    #[serde(default)]
    channels: Vec<WrittenChannel>,
    #[serde(default)]
    permissions: BTreeMap<String, Grants>,
    #[serde(default)]
    limits: WrittenLimits,
}

#[derive(Deserialize)]
struct WrittenRoute {
    method: String,
    path: String,
    access: WrittenAccess,
    #[serde(default)]
    body_bytes: Option<u64>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// Unknown keys are refused here and in events: ignoring one would change who may call, or
/// what a handler hears, without a word.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenAccess {
    #[serde(default)]
    public: Option<bool>,
    #[serde(default, rename = "signedIn")]
    signed_in: Option<bool>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    roles: Option<Vec<String>>,
    #[serde(default)]
    can: Option<String>,
    #[serde(default)]
    device: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenEvent {
    name: String,
    #[serde(default)]
    mqtt: Option<String>,
    #[serde(default)]
    batch: Option<WrittenBatch>,
    #[serde(default)]
    device: Option<Vec<String>>,
    #[serde(default)]
    events: Option<Vec<String>>,
    #[serde(default)]
    queue: Option<String>,
    #[serde(default)]
    concurrency: Option<u16>,
    #[serde(default)]
    cron: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenBatch {
    max: u32,
    window_ms: u64,
}

#[derive(Deserialize)]
struct WrittenChannel {
    name: String,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    permission: Option<String>,
    #[serde(default)]
    org: bool,
}

#[derive(Default, Deserialize)]
struct WrittenLimits {
    #[serde(default)]
    memory_mb: Option<u32>,
    #[serde(default)]
    concurrency: Option<usize>,
    #[serde(default)]
    idle: Option<String>,
}

/// `60s`, `5m`, `1h`.
fn duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit())?);
    let n: u64 = n.parse().ok()?;
    let secs = match unit {
        "s" => n,
        "m" => n.checked_mul(60)?,
        "h" => n.checked_mul(3600)?,
        _ => return None,
    };
    Some(Duration::from_secs(secs))
}

fn access(a: WrittenAccess) -> Result<Access, String> {
    let WrittenAccess {
        public,
        signed_in,
        role,
        roles,
        can,
        device,
    } = a;
    let mut said = Vec::new();
    for (name, on, is) in [
        ("public", public, Access::Public),
        ("signedIn", signed_in, Access::SignedIn),
        ("device", device, Access::Device),
    ] {
        match on {
            Some(true) => said.push(is),
            // `public: false` reads as "not public", which says nothing about who may call.
            Some(false) => return Err(format!("access.{name} is true or left out")),
            None => {}
        }
    }
    let named = |roles: Vec<String>| {
        if roles.is_empty() || roles.len() > 50 || roles.iter().any(|r| r.is_empty()) {
            Err("access.roles is 1-50 role names".to_owned())
        } else {
            Ok(Access::Roles(roles))
        }
    };
    if let Some(r) = role {
        said.push(named(vec![r])?);
    }
    if let Some(r) = roles {
        said.push(named(r)?);
    }
    if let Some(p) = can {
        if p.is_empty() || p.len() > 200 {
            return Err("access.can names a permission like visits:read".into());
        }
        said.push(Access::Can(p));
    }
    match (said.pop(), said.is_empty()) {
        (Some(a), true) => Ok(a),
        _ => {
            Err("access is exactly one of public, signedIn, role, roles, can or device".to_owned())
        }
    }
}

fn route(r: WrittenRoute) -> Result<Route, String> {
    let what = format!("{} {}", r.method, r.path);
    if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].contains(&r.method.as_str()) {
        return Err(format!("route {what:?}: {:?} isn't a method", r.method));
    }
    if !r.path.starts_with('/') || r.path.len() > 500 || r.path.chars().any(char::is_control) {
        return Err(format!("route {what:?}: a path starts with /"));
    }
    if r.path == "/_floor" || r.path.starts_with("/_floor/") {
        return Err(format!("route {what:?}: paths under /_floor are Floor's"));
    }
    let access = access(r.access).map_err(|e| format!("route {what:?}: {e}"))?;
    let body_bytes = r.body_bytes.unwrap_or(1 << 20);
    if !(1 << 10..=1 << 30).contains(&body_bytes) {
        return Err(format!("route {what:?}: body_bytes is 1 KiB to 1 GiB"));
    }
    let timeout = Duration::from_millis(r.timeout_ms.unwrap_or(60_000));
    if !(Duration::from_secs(1)..=Duration::from_secs(1800)).contains(&timeout) {
        return Err(format!("route {what:?}: timeout_ms is 1 s to 30 min"));
    }
    Ok(Route {
        method: r.method,
        path: r.path,
        access,
        body_bytes,
        timeout,
    })
}

fn handler(project: &str, e: WrittenEvent) -> Result<Handler, String> {
    let ok = (1..=128).contains(&e.name.len())
        && e.name
            .starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && e.name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !ok {
        return Err(format!(
            "event {:?}: names are 1-128 of a-z, 0-9, . _ -",
            e.name
        ));
    }
    let name = e.name;
    let kinds = [
        e.mqtt.is_some(),
        e.device.is_some(),
        e.events.is_some(),
        e.queue.is_some(),
        e.cron.is_some(),
    ];
    if kinds.iter().filter(|k| **k).count() != 1 {
        return Err(format!(
            "event {name:?}: exactly one of mqtt, device, events, queue or cron"
        ));
    }
    // An option of another kind would be ignored without a word.
    for (key, given, of) in [
        ("batch", e.batch.is_some(), e.mqtt.is_some()),
        ("concurrency", e.concurrency.is_some(), e.queue.is_some()),
        ("timezone", e.timezone.is_some(), e.cron.is_some()),
    ] {
        if given && !of {
            return Err(format!(
                "event {name:?}: {key} isn't for this kind of event"
            ));
        }
    }
    let spec = if let Some(filter) = e.mqtt {
        match e.batch {
            Some(b) => TriggerSpec::MqttBatch {
                filter,
                max: b.max,
                window_ms: b.window_ms,
            },
            None => TriggerSpec::Mqtt { filter },
        }
    } else if let Some(events) = e.device {
        TriggerSpec::Device { events }
    } else if let Some(patterns) = e.events {
        TriggerSpec::Event { patterns }
    } else if let Some(queue) = e.queue {
        TriggerSpec::Job {
            queue,
            concurrency: e.concurrency.unwrap_or(1),
        }
    } else {
        TriggerSpec::Cron {
            name: name.clone(),
            schedule: e.cron.unwrap_or_default(),
            timezone: e.timezone,
        }
    };
    // The link's own rules: one place says what a filter, a queue or a schedule may be.
    let checked =
        check_specs(project, vec![spec]).map_err(|why| format!("event {name:?}: {why}"))?;
    let on = match checked.into_iter().next() {
        Some(Spec::Mqtt(filter)) => On::Mqtt {
            filter,
            batch: None,
        },
        Some(Spec::MqttBatch {
            filter,
            max,
            window,
        }) => On::Mqtt {
            filter,
            batch: Some(BatchOf { max, window }),
        },
        Some(Spec::Device(events)) => On::Device(events),
        Some(Spec::Event(patterns)) => On::Event(patterns),
        Some(Spec::Job { queue, concurrency }) => On::Job { queue, concurrency },
        Some(Spec::Cron(c)) => {
            // Refused now rather than a schedule that quietly never runs.
            if let Some(tz) = &c.timezone {
                floor_jobs::cron::check_timezone(tz).map_err(|e| format!("event {name:?}: {e}"))?;
            }
            On::Cron(c)
        }
        _ => return Err(format!("event {name:?}: not something functions handle")),
    };
    Ok(Handler {
        name: Arc::from(name),
        on,
    })
}

impl Manifest {
    /// Reads and checks `project`'s manifest; the refusal says what to fix.
    pub fn parse(project: &str, json: &[u8]) -> Result<Self, String> {
        // The protocol first, so a newer manifest is refused for that and not for a new field.
        #[derive(Deserialize)]
        struct Version {
            protocol: u32,
        }
        let v: Version = serde_json::from_slice(json).map_err(|e| format!("the manifest: {e}"))?;
        if v.protocol != PROTOCOL {
            return Err(format!(
                "the manifest is for functions protocol {}, and this Floor speaks {PROTOCOL}",
                v.protocol
            ));
        }
        let w: Written = serde_json::from_slice(json).map_err(|e| format!("the manifest: {e}"))?;
        debug_assert_eq!(w.protocol, PROTOCOL);

        let inside = !w.entry.is_empty()
            && w.entry.len() <= 500
            && !w.entry.starts_with('/')
            && !w.entry.contains(['\\', '\0'])
            && w.entry.split('/').all(|s| !matches!(s, "" | "." | ".."));
        if !inside {
            return Err(format!(
                "entry {:?} must be a file inside the release, like dist/server.js",
                w.entry
            ));
        }
        if w.routes.len() > MAX_ROUTES {
            return Err(format!("at most {MAX_ROUTES} routes"));
        }
        if w.events.len() > MAX_HANDLERS {
            return Err(format!("at most {MAX_HANDLERS} event handlers"));
        }
        let routes = w
            .routes
            .into_iter()
            .map(route)
            .collect::<Result<Vec<_>, _>>()?;
        let handlers = w
            .events
            .into_iter()
            .map(|e| handler(project, e))
            .collect::<Result<Vec<_>, _>>()?;
        let mut names = HashSet::new();
        let mut queues = HashSet::new();
        for h in &handlers {
            if !names.insert(h.name.clone()) {
                return Err(format!("two event handlers are named {:?}", h.name));
            }
            // Each job goes to one handler: with two, which one would be chance.
            if let Some((q, _)) = h.on.queue()
                && !queues.insert(q.clone())
            {
                return Err(format!("two event handlers take jobs from {q:?}"));
            }
        }

        let mut channels = Vec::with_capacity(w.channels.len());
        for c in w.channels {
            let checked = check_specs(
                project,
                vec![TriggerSpec::Channel {
                    name: c.name,
                    roles: c.roles,
                    permission: c.permission,
                    org: c.org,
                }],
            )?;
            let Some(Spec::Channel(c)) = checked.into_iter().next() else {
                continue;
            };
            if channels.iter().any(|o: &ChannelSpec| o.name == c.name) {
                return Err(format!("channel {:?} is declared twice", c.name));
            }
            channels.push(c);
        }
        if channels.len() > 200 {
            return Err("at most 200 channels".into());
        }
        if w.permissions.len() > MAX_PERMISSIONS {
            return Err(format!("at most {MAX_PERMISSIONS} permissions"));
        }
        for (name, g) in &w.permissions {
            if let Some((role, _)) = g.limited.iter().find(|(_, l)| l.is_empty()) {
                return Err(format!(
                    "permission {name:?} limits {role:?} to nothing: name a limit, or leave \
                     the role out"
                ));
            }
        }
        // Everyone who may listen hears every message.
        if let Some((c, p)) = channels.iter().find_map(|c| {
            let p = c.permission.as_ref()?;
            let limited = !w.permissions.get(p)?.limited.is_empty();
            limited.then_some((&c.name, p))
        }) {
            return Err(format!(
                "channel {c:?} needs {p:?}, which some roles have only on certain records: give \
                 it a permission of its own"
            ));
        }

        let memory_mb = w.limits.memory_mb.unwrap_or(DEFAULT_MEMORY_MB);
        if !(64..=8192).contains(&memory_mb) {
            return Err("limits.memory_mb is 64 to 8192".into());
        }
        let concurrency = w.limits.concurrency.unwrap_or(DEFAULT_CONCURRENCY);
        if !(1..=MAX_CONCURRENCY).contains(&concurrency) {
            return Err(format!("limits.concurrency is 1 to {MAX_CONCURRENCY}"));
        }
        let idle = match w.limits.idle.as_deref() {
            None => DEFAULT_IDLE,
            Some(s) => duration(s)
                .filter(|d| (10..=86_400).contains(&d.as_secs()))
                .ok_or_else(|| format!("limits.idle {s:?} is like 60s or 5m, 10 s to 24 h"))?,
        };
        Ok(Self {
            runtime: w.runtime,
            entry: w.entry,
            routes,
            handlers,
            channels,
            permissions: w.permissions,
            limits: Limits {
                memory_mb,
                concurrency,
                idle,
            },
        })
    }

    pub(super) fn crons(&self) -> impl Iterator<Item = &CronSpec> {
        self.handlers.iter().filter_map(|h| match &h.on {
            On::Cron(c) => Some(c),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn base() -> Value {
        json!({ "protocol": 1, "runtime": "bun", "entry": "dist/server.js" })
    }

    fn with(key: &str, v: Value) -> Result<Manifest, String> {
        let mut m = base();
        m[key] = v;
        Manifest::parse("gate", m.to_string().as_bytes())
    }

    #[test]
    fn reads_what_the_docs_show() {
        let m = json!({
            "protocol": 1, "runtime": "bun", "entry": "dist/server.js",
            "routes": [{ "method": "GET", "path": "/api/visits/{id}",
                "access": { "can": "visits:read" }, "body_bytes": 1_048_576, "timeout_ms": 60_000 }],
            "events": [
                { "name": "mqtt.events", "mqtt": "+/events" },
                { "name": "mqtt.telemetry", "mqtt": "+/telemetry/#",
                  "batch": { "max": 500, "window_ms": 200 } },
                { "name": "presence", "device": ["online", "offline"] },
                { "name": "prune", "cron": "15 3 * * *", "timezone": "Asia/Karachi" },
                { "name": "receipts", "queue": "receipts", "concurrency": 2 },
                { "name": "alerts", "events": ["alert.*"] }
            ],
            "channels": [{ "name": "lanes", "roles": ["admin", "guard"], "org": true }],
            "permissions": {
                "visits:read": { "roles": ["admin", "guard"] },
                "visits:edit": { "roles": ["admin"], "limited": { "user": ["own"] } }
            },
            "limits": { "memory_mb": 256, "concurrency": 32, "idle": "60s" }
        });
        let m = Manifest::parse("gate", m.to_string().as_bytes()).unwrap();
        assert_eq!(m.routes[0].access, Access::Can("visits:read".into()));
        assert_eq!(
            m.handlers[0].on,
            On::Mqtt {
                filter: "gate/+/events".into(),
                batch: None
            }
        );
        assert_eq!(
            m.handlers[1].on,
            On::Mqtt {
                filter: "gate/+/telemetry/#".into(),
                batch: Some(BatchOf {
                    max: 500,
                    window: Duration::from_millis(200)
                })
            }
        );
        assert_eq!(
            m.handlers[3].on.queue(),
            Some(("floor.cron.prune".into(), 1))
        );
        assert_eq!(m.handlers[4].on.queue(), Some(("receipts".into(), 2)));
        assert!(m.channels[0].org);
        assert_eq!(m.permissions["visits:read"].roles, ["admin", "guard"]);
        assert!(m.permissions["visits:read"].limited.is_empty());
        assert_eq!(m.permissions["visits:edit"].limited["user"], ["own"]);
        assert_eq!(m.limits.idle, Duration::from_secs(60));
    }

    #[test]
    fn defaults_are_small() {
        let m = Manifest::parse("gate", base().to_string().as_bytes()).unwrap();
        assert_eq!(m.limits.memory_mb, 256);
        assert_eq!(m.limits.concurrency, 32);
        assert_eq!(m.limits.idle, Duration::from_secs(60));
    }

    #[test]
    fn refusals_name_what_to_fix() {
        let ev = |v: Value| with("events", json!([v]));
        let acc = |v: Value| {
            with(
                "routes",
                json!([{ "method": "GET", "path": "/x", "access": v }]),
            )
        };
        for (got, says) in [
            (with("protocol", json!(2)), "protocol 2"),
            (with("runtime", json!("node")), "node"),
            (
                with("entry", json!("../other/server.js")),
                "inside the release",
            ),
            (with("entry", json!("/etc/passwd")), "inside the release"),
            (ev(json!({ "name": "a", "mqtt": "$SYS/#" })), "\"a\""),
            (
                ev(json!({ "name": "a", "mqtt": "/x" })),
                "inside the project",
            ),
            (ev(json!({ "name": "A b", "mqtt": "x" })), "names are"),
            (ev(json!({ "name": "a" })), "exactly one of"),
            (
                ev(json!({ "name": "a", "mqtt": "x", "queue": "q" })),
                "exactly one of",
            ),
            (
                ev(json!({ "name": "a", "queue": "q", "timezone": "UTC" })),
                "timezone isn't for",
            ),
            (ev(json!({ "name": "a", "mqqt": "x" })), "mqqt"),
            (ev(json!({ "name": "a", "cron": "every day" })), "\"a\""),
            (
                ev(json!({ "name": "a", "cron": "@daily", "timezone": "Mars/Olympus" })),
                "Mars/Olympus",
            ),
            (
                ev(json!({ "name": "a", "device": ["exploded"] })),
                "exploded",
            ),
            (
                ev(json!({ "name": "a", "mqtt": "x", "batch": { "max": 0, "window_ms": 50 } })),
                "batches are",
            ),
            (
                with(
                    "events",
                    json!([{ "name": "a", "queue": "q" }, { "name": "b", "queue": "q" }]),
                ),
                "two event handlers take jobs",
            ),
            (
                with(
                    "events",
                    json!([{ "name": "a", "mqtt": "x" }, { "name": "a", "mqtt": "y" }]),
                ),
                "are named",
            ),
            (acc(json!({})), "exactly one of"),
            (
                acc(json!({ "public": true, "role": "admin" })),
                "exactly one of",
            ),
            (acc(json!({ "public": false })), "true or left out"),
            (acc(json!({ "roles": [] })), "role names"),
            (acc(json!({ "rol": "admin" })), "rol"),
            (
                with(
                    "routes",
                    json!([{ "method": "GET", "path": "/_floor/events/x", "access": { "public": true } }]),
                ),
                "are Floor's",
            ),
            // The form before limits, a misspelt key, and a limit that names nothing.
            (
                with("permissions", json!({ "a:b": ["admin"] })),
                "expected a sequence",
            ),
            (
                with(
                    "permissions",
                    json!({ "a:b": { "roles": [], "limit": { "user": ["own"] } } }),
                ),
                "limit",
            ),
            (
                with(
                    "permissions",
                    json!({ "a:b": { "roles": [], "limited": { "user": [] } } }),
                ),
                "limits \"user\" to nothing",
            ),
            (with("limits", json!({ "idle": "1s" })), "limits.idle"),
            (
                with("limits", json!({ "concurrency": 0 })),
                "limits.concurrency",
            ),
        ] {
            let why = got.expect_err(says);
            assert!(why.contains(says), "{why:?} should say {says:?}");
        }
    }

    #[test]
    fn a_channel_cant_use_a_limited_permission() {
        let mut v = base();
        v["channels"] = json!([{ "name": "vehicles", "permission": "vehicles:read" }]);
        v["permissions"] = json!({ "vehicles:read": { "roles": ["admin"] } });
        Manifest::parse("gate", v.to_string().as_bytes()).unwrap();
        v["permissions"]["vehicles:read"]["limited"] = json!({ "user": ["own"] });
        let why = Manifest::parse("gate", v.to_string().as_bytes()).unwrap_err();
        assert!(why.contains("a permission of its own"), "{why}");
    }
}
