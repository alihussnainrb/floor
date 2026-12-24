//! `.floor/manifest.json` (docs/functions.md, "The manifest"): what the app is, for floord. The
//! binary writes its own, since only it knows what the build registered.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::App;
use crate::app::Auth;
use crate::link::TriggerSpec;

/// One of the app's event handlers, by its place in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum On {
    Mqtt(usize),
    Batch(usize),
    Device(usize),
    Event(usize),
    Job(usize),
    Cron(usize),
    Every(usize),
}

/// An event handler as the manifest has it.
#[derive(Debug, Clone)]
pub(crate) struct Handler {
    /// `<name>` in `/_floor/events/<name>`.
    pub name: String,
    pub on: On,
    /// What it hears, without its name.
    spec: Value,
}

/// A name the protocol takes: `+/telemetry/#` is `telemetry.all`.
fn plain(parts: &[&str]) -> String {
    let mut out = String::new();
    for word in parts.iter().flat_map(|p| p.split(['/', '.'])) {
        let word: String = match word {
            "+" | "" => continue,
            "#" | "*" => "all".into(),
            w => w
                .chars()
                .map(|c| match c.to_ascii_lowercase() {
                    c @ ('a'..='z' | '0'..='9' | '_' | '-') => c,
                    _ => '-',
                })
                .collect(),
        };
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(&word);
    }
    out.truncate(120);
    out
}

/// An `#[every]` as a schedule. Cron counts in minutes from the hour and the day, so only what
/// divides them comes out even.
fn schedule(millis: u64) -> Option<String> {
    let minutes = Some(millis / 60_000).filter(|m| *m > 0 && millis.is_multiple_of(60_000))?;
    let hours = minutes / 60;
    match minutes {
        1 => Some("* * * * *".into()),
        60 => Some("0 * * * *".into()),
        1440 => Some("0 0 * * *".into()),
        2..60 if 60 % minutes == 0 => Some(format!("*/{minutes} * * * *")),
        _ if minutes % 60 == 0 && hours < 24 && 24 % hours == 0 => {
            Some(format!("0 */{hours} * * *"))
        }
        _ => None,
    }
}

/// Every event handler with its name, or why the app can't be functions.
pub(crate) fn handlers(app: &App) -> Result<Vec<Handler>, String> {
    let mut out = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut add = |name: String, on: On, spec: Value| {
        // Two on one filter: the second is `mqtt.events-2`.
        let n = names.entry(name.clone()).or_default();
        *n += 1;
        let name = if *n == 1 { name } else { format!("{name}-{n}") };
        out.push(Handler { name, on, spec });
    };
    for (i, (filter, _)) in app.mqtt.iter().enumerate() {
        add(
            plain(&["mqtt", filter]),
            On::Mqtt(i),
            json!({ "mqtt": filter }),
        );
    }
    for (i, b) in app.mqtt_batches.iter().enumerate() {
        let spec = json!({
            "mqtt": b.filter, "batch": { "max": b.max, "window_ms": b.window_ms }
        });
        add(plain(&["batch", b.filter]), On::Batch(i), spec);
    }
    for (i, (events, _)) in app.device.iter().enumerate() {
        let mut name = vec!["device"];
        name.extend(events.iter().map(String::as_str));
        add(plain(&name), On::Device(i), json!({ "device": events }));
    }
    for (i, (patterns, _)) in app.events.iter().enumerate() {
        let mut name = vec!["event"];
        name.extend(patterns.iter().map(String::as_str));
        add(plain(&name), On::Event(i), json!({ "events": patterns }));
    }
    for (i, (queue, concurrency, _)) in app.jobs.iter().enumerate() {
        let spec = json!({ "queue": queue, "concurrency": concurrency });
        add(plain(&["job", queue]), On::Job(i), spec);
    }
    for (i, (name, schedule, timezone, _)) in app.cron.iter().enumerate() {
        let mut spec = json!({ "cron": schedule });
        if let Some(tz) = timezone {
            spec["timezone"] = json!(tz);
        }
        // Its own name as it is: its runs' queue has it, so what waited for the backend goes to
        // the function.
        add(plain(&[name]), On::Cron(i), spec);
    }
    for (i, (name, millis, _)) in app.every.iter().enumerate() {
        let cron = schedule(*millis).ok_or_else(|| {
            format!(
                "#[every] {name:?} runs every {} s, and functions run on whole minutes that divide \
                 an hour, or hours that divide a day (1m, 5m, 1h, 6h): change it, or keep this \
                 app a [backend]",
                *millis as f64 / 1000.0
            )
        })?;
        // UTC has no change of clocks, where a run would be missed or come twice.
        let spec = json!({ "cron": cron, "timezone": "UTC" });
        add(plain(&["every", name]), On::Every(i), spec);
    }
    Ok(out)
}

/// What a linked backend has and a function can't: an instance stops when nothing calls it.
fn needs_a_backend(app: &App) -> Result<(), String> {
    let because = "functions stop when nothing calls them. Keep this app a [backend], or";
    if let Some(w) = app.sockets.first() {
        return Err(format!(
            "#[ws] {} needs a process that stays: {because} publish on a realtime channel, whose \
             connections are Floor's",
            w.path
        ));
    }
    if let Some((name, _)) = app.background.first() {
        return Err(format!(
            "#[background] {name:?} needs a process that stays: {because} make it a #[cron] or a \
             #[job]"
        ));
    }
    let rust = app.migrations.iter().find_map(|m| m.rust.first());
    if let Some(m) = rust {
        return Err(format!(
            "db/migrations has a Rust migration ({}_{}), and functions' migrations are SQL: Floor \
             runs them before it starts the new version. Write it as SQL, or as a #[job] to run \
             once",
            m.version, m.description
        ));
    }
    Ok(())
}

/// The manifest, with the release's `entry` as the binary; or why the app can't be functions.
pub(crate) fn manifest(app: &App, entry: &str) -> Result<Value, String> {
    app.check()?;
    needs_a_backend(app)?;
    let routes: Vec<Value> = app
        .routes
        .iter()
        .map(|r| {
            let access = match r.auth {
                Auth::Public => json!({ "public": true }),
                Auth::SignedIn => json!({ "signedIn": true }),
                Auth::Roles(roles) => json!({ "roles": roles }),
                Auth::Can(p) => json!({ "can": p }),
                Auth::Device => json!({ "device": true }),
            };
            json!({
                "method": r.method.as_str(), "path": r.path, "access": access,
                "body_bytes": r.limits.body(),
                "timeout_ms": r.limits.timeout().as_millis() as u64,
            })
        })
        .collect();
    let events: Vec<Value> = handlers(app)?
        .into_iter()
        .map(|h| {
            let mut e = h.spec;
            e["name"] = json!(h.name);
            e
        })
        .collect();
    let channels: Vec<Value> = app
        .triggers()
        .into_iter()
        .filter_map(|t| match t {
            TriggerSpec::Channel {
                name,
                roles,
                permission,
                org,
            } => {
                let mut c = json!({ "name": name, "roles": roles, "org": org });
                if let Some(p) = permission {
                    c["permission"] = json!(p);
                }
                Some(c)
            }
            _ => None,
        })
        .collect();
    let permissions: Map<String, Value> = app
        .permissions
        .entries()
        .map(|(p, roles)| {
            let mut v = json!({ "roles": roles });
            if app.permissions.is_limited(p) {
                let limited = app.permissions.limited(p);
                v["limited"] = limited
                    .map(|(r, l)| (r.to_owned(), json!(l)))
                    .collect::<Map<_, _>>()
                    .into();
            }
            let org_roles = app.permissions.org_roles(p);
            if !org_roles.is_empty() {
                v["org_roles"] = json!(org_roles);
            }
            (p.to_owned(), v)
        })
        .collect();
    Ok(json!({
        "protocol": 1,
        "runtime": "native",
        "entry": entry,
        "routes": routes,
        "events": events,
        "channels": channels,
        "permissions": permissions,
    }))
}
