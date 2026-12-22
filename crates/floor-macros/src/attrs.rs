//! The framework's attributes and what each takes.
//!
//! ```text
//! #[get(public)]  #[get(signed_in)]  #[post(device)]  #[get(role = "admin")]  #[get(roles = "admin, guard")]
//! #[get(can = "visits:read")]        (also post, put, patch, delete)
//! #[get(signed_in, org, audit)]      org: an active organization is needed; audit: each call is logged
//! #[mqtt("+/events")]                MQTT messages inside the project's prefix
//! #[mqtt("+/telemetry", batch = 500, window = "1s")]   the same, in batches
//! #[before] #[after(prefix = "/api/admin")]            hooks around routes (hooks.rs)
//! #[every("30s")]                    a tick: ms, s, m or h; 100 ms or more
//! #[cron("0 2 * * *")]               a schedule in the project's time zone; tz = "UTC" for another zone
//! #[device(online, offline)]         device events; no list means all
//! #[event("message.received")]       the project's events (what its webhooks get); none means all
//! #[job(queue = "receipts", concurrency = 4)]
//! #[background]                      a long-running task in the live version
//! ```

use proc_macro2::TokenStream;
use syn::parse::Parser;
use syn::{LitInt, LitStr};

const METHODS: &[&str] = &["get", "post", "put", "patch", "delete"];
const DEVICE_EVENTS: &[&str] = &["online", "offline", "health", "config", "command"];

/// Who may call a route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    Public,
    SignedIn,
    Roles(Vec<String>),
    /// `resource:action`, from `permissions.rs`.
    Can(String),
    /// The project's devices, by their Floor device tokens.
    Device,
}

/// A route's request limits beyond the defaults (1 MiB, 60 s).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// The largest request body, in bytes (`body = "10mb"`).
    pub body: Option<u64>,
    /// How long the handler may take (`timeout = "2m"`).
    pub timeout_ms: Option<u64>,
    /// `org`: the caller must have an active organization (a device must be in one).
    pub org: bool,
    /// `audit`: every call is written to the project's audit log.
    pub audit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Route {
        method: String,
        auth: Auth,
        limits: Limits,
    },
    /// A WebSocket on the file's path, for whoever `auth` lets in.
    Ws {
        auth: Auth,
    },
    Mqtt(String),
    MqttBatch {
        filter: String,
        max: u32,
        window_ms: u64,
    },
    /// A hook before every route (under `prefix`), or after each response.
    Before(Option<String>),
    After(Option<String>),
    /// Milliseconds.
    Every(u64),
    Cron {
        schedule: String,
        tz: Option<String>,
    },
    Device(Vec<String>),
    /// Event types, `prefix.*` or `*`.
    Event(Vec<String>),
    Job {
        queue: String,
        concurrency: u16,
    },
    Background,
}

/// `message.received`, `message.*` or `*`: lowercase words joined by dots.
fn event_pattern_ok(p: &str) -> bool {
    p == "*"
        || p.strip_suffix(".*").unwrap_or(p).split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

fn err(msg: impl std::fmt::Display) -> syn::Error {
    syn::Error::new(proc_macro2::Span::call_site(), msg)
}

/// Parses `#[name(tokens)]`.
pub fn parse(name: &str, tokens: TokenStream) -> syn::Result<Kind> {
    if METHODS.contains(&name) {
        let (auth, limits) = route_spec(tokens)?;
        return Ok(Kind::Route {
            method: name.to_owned(),
            auth,
            limits,
        });
    }
    match name {
        "ws" => {
            let (auth, limits) = route_spec(tokens)?;
            if limits.org || limits.audit {
                return Err(err(
                    "a WebSocket takes no org or audit flag: check cx.org_id() in its handler",
                ));
            }
            if limits != Limits::default() {
                return Err(err(
                    "a WebSocket takes no body or timeout: it lasts as long as the caller stays",
                ));
            }
            Ok(Kind::Ws { auth })
        }
        "mqtt" => {
            let hint = "write #[mqtt(\"+/events\")] or #[mqtt(\"+/telemetry\", batch = 500, window = \"1s\")]";
            let parser = |input: syn::parse::ParseStream| -> syn::Result<(String, Option<u32>, Option<u64>)> {
                let filter: LitStr = input.parse().map_err(|_| err(hint))?;
                let (mut batch, mut window) = (None, None);
                while input.parse::<Option<syn::Token![,]>>()?.is_some() && !input.is_empty() {
                    let key: syn::Ident = input.parse()?;
                    input.parse::<syn::Token![=]>()?;
                    if key == "batch" {
                        batch = Some(input.parse::<LitInt>()?.base10_parse()?);
                    } else if key == "window" {
                        let v = input.parse::<LitStr>()?.value();
                        window = Some(duration_ms(&v).map_err(|e| syn::Error::new(key.span(), e))?);
                    } else {
                        return Err(syn::Error::new(key.span(), hint));
                    }
                }
                if !input.is_empty() {
                    return Err(input.error(hint));
                }
                Ok((filter.value(), batch, window))
            };
            let (f, batch, window) = parser.parse2(tokens)?;
            if f.is_empty() || f.starts_with('/') || f.starts_with('$') {
                return Err(err(format!("{f:?} isn't a filter inside the project")));
            }
            match (batch, window) {
                (None, None) => Ok(Kind::Mqtt(f)),
                (None, Some(_)) => Err(err("a window goes with batch = n")),
                (Some(max), window) => {
                    if !(1..=5000).contains(&max) {
                        return Err(err("batch is 1 to 5000 messages"));
                    }
                    let window_ms = window.unwrap_or(1000);
                    if !(10..=60_000).contains(&window_ms) {
                        return Err(err("window is 10ms to 60s"));
                    }
                    Ok(Kind::MqttBatch {
                        filter: f,
                        max,
                        window_ms,
                    })
                }
            }
        }
        "before" | "after" => {
            let mut prefix = None;
            syn::meta::parser(|m| {
                if m.path.is_ident("prefix") {
                    let p = m.value()?.parse::<LitStr>()?.value();
                    if !p.starts_with('/') {
                        return Err(m.error("a prefix starts with /, like \"/api/admin\""));
                    }
                    prefix = Some(p);
                    Ok(())
                } else {
                    Err(m.error(format!("#[{name}] takes prefix = \"/api/…\" or nothing")))
                }
            })
            .parse2(tokens)?;
            Ok(if name == "before" {
                Kind::Before(prefix)
            } else {
                Kind::After(prefix)
            })
        }
        "every" => {
            let d: LitStr = syn::parse2(tokens).map_err(|_| err("write #[every(\"30s\")]"))?;
            let ms = duration_ms(&d.value()).map_err(err)?;
            if ms < 100 {
                return Err(err("ticks are 100 ms or more"));
            }
            Ok(Kind::Every(ms))
        }
        "cron" => {
            let hint = "write #[cron(\"0 2 * * *\")] or #[cron(\"@daily\", tz = \"UTC\")]";
            let parser = |input: syn::parse::ParseStream| -> syn::Result<(String, Option<String>)> {
                let schedule: LitStr = input.parse().map_err(|_| err(hint))?;
                let mut tz = None;
                if input.parse::<Option<syn::Token![,]>>()?.is_some() && !input.is_empty() {
                    let key: syn::Ident = input.parse()?;
                    if key != "tz" {
                        return Err(syn::Error::new(key.span(), hint));
                    }
                    input.parse::<syn::Token![=]>()?;
                    tz = Some(input.parse::<LitStr>()?.value());
                    input.parse::<Option<syn::Token![,]>>()?;
                }
                if !input.is_empty() {
                    return Err(input.error(hint));
                }
                Ok((schedule.value(), tz))
            };
            let (schedule, tz) = parser.parse2(tokens)?;
            check_cron(&schedule).map_err(err)?;
            Ok(Kind::Cron { schedule, tz })
        }
        "device" => {
            let mut events = Vec::new();
            syn::meta::parser(|m| {
                let e = m
                    .path
                    .get_ident()
                    .map(|i| i.to_string())
                    .unwrap_or_default();
                if !DEVICE_EVENTS.contains(&e.as_str()) {
                    return Err(m.error(format!(
                        "{e:?} isn't a device event ({})",
                        DEVICE_EVENTS.join(", ")
                    )));
                }
                events.push(e);
                Ok(())
            })
            .parse2(tokens)?;
            Ok(Kind::Device(events))
        }
        "event" => {
            let patterns = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated
                .parse2(tokens)?;
            let mut out = Vec::new();
            for p in patterns {
                let v = p.value();
                if !event_pattern_ok(&v) {
                    return Err(syn::Error::new(
                        p.span(),
                        format!(
                            "{v:?} isn't an event type like \"message.received\", a prefix like \"message.*\", or \"*\""
                        ),
                    ));
                }
                out.push(v);
            }
            Ok(Kind::Event(out))
        }
        "job" => {
            let (mut queue, mut concurrency) = (None, 1u16);
            syn::meta::parser(|m| {
                if m.path.is_ident("queue") {
                    queue = Some(m.value()?.parse::<LitStr>()?.value());
                    Ok(())
                } else if m.path.is_ident("concurrency") {
                    concurrency = m.value()?.parse::<LitInt>()?.base10_parse()?;
                    Ok(())
                } else {
                    Err(m.error("#[job] takes queue = \"…\" and concurrency = n"))
                }
            })
            .parse2(tokens)?;
            let queue = queue.ok_or_else(|| err("#[job] needs queue = \"…\""))?;
            if !(1..=64).contains(&concurrency) {
                return Err(err("concurrency is 1-64"));
            }
            Ok(Kind::Job { queue, concurrency })
        }
        "background" => {
            if !tokens.is_empty() {
                return Err(err("#[background] takes nothing"));
            }
            Ok(Kind::Background)
        }
        other => Err(err(format!("#[{other}] isn't a Floor attribute"))),
    }
}

/// Five fields (minute hour day month weekday), or `@hourly`, `@daily`, `@weekly`, `@monthly`,
/// `@yearly`. Floor checks the fields themselves when the backend starts.
fn check_cron(s: &str) -> Result<(), String> {
    let s = s.trim();
    if let Some(alias) = s.strip_prefix('@') {
        return if [
            "hourly", "daily", "midnight", "weekly", "monthly", "yearly", "annually",
        ]
        .contains(&alias)
        {
            Ok(())
        } else {
            Err(format!(
                "{s:?} isn't a cron alias (@hourly, @daily, @weekly, @monthly, @yearly)"
            ))
        };
    }
    let fields = s.split_whitespace().count();
    if fields == 5 {
        Ok(())
    } else {
        Err(format!(
            "{s:?} has {fields} fields; a cron schedule has five: minute hour day month weekday"
        ))
    }
}

/// `"512kb"`, `"10mb"`, `"1gb"` or a number of bytes.
pub fn size_bytes(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_lowercase();
    let (num, unit) = t.split_at(t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len()));
    let n: u64 = num
        .parse()
        .map_err(|_| format!("{s:?} isn't a size like 10mb"))?;
    let mul = match unit.trim() {
        "" | "b" => 1,
        "kb" | "k" => 1 << 10,
        "mb" | "m" => 1 << 20,
        "gb" | "g" => 1 << 30,
        _ => return Err(format!("{s:?} isn't a size like 10mb (kb, mb or gb)")),
    };
    Ok(n * mul)
}

/// Who may call a route, and its limits: `can = "files:write", body = "20mb", timeout = "2m"`.
fn route_spec(tokens: TokenStream) -> syn::Result<(Auth, Limits)> {
    let mut auth = None;
    let mut limits = Limits::default();
    syn::meta::parser(|m| {
        if m.path.is_ident("body") {
            let v = m.value()?.parse::<LitStr>()?.value();
            let b = size_bytes(&v).map_err(|e| m.error(e))?;
            if !(1024..=1 << 30).contains(&b) {
                return Err(m.error("body is 1kb to 1gb"));
            }
            limits.body = Some(b);
            return Ok(());
        }
        if m.path.is_ident("timeout") {
            let v = m.value()?.parse::<LitStr>()?.value();
            let ms = duration_ms(&v).map_err(|e| m.error(e))?;
            if !(1_000..=30 * 60_000).contains(&ms) {
                return Err(m.error("timeout is 1s to 30m"));
            }
            limits.timeout_ms = Some(ms);
            return Ok(());
        }
        if m.path.is_ident("org") {
            limits.org = true;
            return Ok(());
        }
        if m.path.is_ident("audit") {
            limits.audit = true;
            return Ok(());
        }
        let a = if m.path.is_ident("public") {
            Auth::Public
        } else if m.path.is_ident("signed_in") {
            Auth::SignedIn
        } else if m.path.is_ident("device") {
            Auth::Device
        } else if m.path.is_ident("role") || m.path.is_ident("roles") {
            let list = m.value()?.parse::<LitStr>()?.value();
            let roles: Vec<String> = list
                .split(',')
                .map(|r| r.trim().to_owned())
                .filter(|r| !r.is_empty())
                .collect();
            if roles.is_empty() {
                return Err(m.error("name at least one role"));
            }
            Auth::Roles(roles)
        } else if m.path.is_ident("can") {
            let p = m.value()?.parse::<LitStr>()?.value();
            match p.split_once(':') {
                Some((r, a)) if !r.is_empty() && !a.is_empty() && !a.contains(':') => Auth::Can(p),
                _ => return Err(m.error(format!("{p:?} isn't resource:action"))),
            }
        } else {
            return Err(m.error(
                "say who may call it: public, signed_in, device, role = \"…\" or can = \"resource:action\"",
            ));
        };
        if auth.replace(a).is_some() {
            return Err(m.error("say who may call it once"));
        }
        Ok(())
    })
    .parse2(tokens)?;
    let auth = auth.ok_or_else(|| {
        err("say who may call it: public, signed_in, device, role = \"…\" or can = \"resource:action\"")
    })?;
    Ok((auth, limits))
}

/// `500ms`, `30s`, `5m`, `1h` in milliseconds.
pub fn duration_ms(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = num
        .parse()
        .map_err(|_| format!("{s:?} isn't a duration like 30s"))?;
    let mul = match unit {
        "ms" => 1,
        "s" => 1000,
        "m" => 60_000,
        "h" => 3_600_000,
        _ => return Err(format!("{s:?} isn't a duration like 30s (ms, s, m or h)")),
    };
    Ok(n * mul)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn ts(s: &str) -> TokenStream {
        TokenStream::from_str(s).unwrap()
    }

    #[test]
    fn routes() {
        assert_eq!(
            parse("get", ts("public")).unwrap(),
            Kind::Route {
                method: "get".into(),
                auth: Auth::Public,
                limits: Limits::default(),
            }
        );
        assert_eq!(
            parse("post", ts("roles = \"admin, guard\"")).unwrap(),
            Kind::Route {
                method: "post".into(),
                auth: Auth::Roles(vec!["admin".into(), "guard".into()]),
                limits: Limits::default(),
            }
        );
        assert_eq!(
            parse("post", ts("device")).unwrap(),
            Kind::Route {
                method: "post".into(),
                auth: Auth::Device,
                limits: Limits::default(),
            }
        );
        assert_eq!(
            parse(
                "post",
                ts("can = \"files:write\", body = \"20mb\", timeout = \"2m\"")
            )
            .unwrap(),
            Kind::Route {
                method: "post".into(),
                auth: Auth::Can("files:write".into()),
                limits: Limits {
                    body: Some(20 << 20),
                    timeout_ms: Some(120_000),
                    ..Limits::default()
                },
            }
        );
        assert!(parse("post", ts("public, body = \"2tb\"")).is_err());
        assert!(parse("post", ts("public, timeout = \"2h\"")).is_err());
        assert!(
            parse("post", ts("body = \"2mb\"")).is_err(),
            "still says who may call it"
        );
        assert!(parse("get", ts("")).is_err());
        assert!(parse("get", ts("public, signed_in")).is_err());
        assert!(parse("get", ts("can = \"nope\"")).is_err());
    }

    #[test]
    fn triggers() {
        assert_eq!(parse("every", ts("\"2s\"")).unwrap(), Kind::Every(2000));
        assert_eq!(
            parse("job", ts("queue = \"r\"")).unwrap(),
            Kind::Job {
                queue: "r".into(),
                concurrency: 1
            }
        );
        assert_eq!(parse("device", ts("")).unwrap(), Kind::Device(vec![]));
        assert_eq!(
            parse("event", ts("\"message.received\", \"alert.*\"")).unwrap(),
            Kind::Event(vec!["message.received".into(), "alert.*".into()])
        );
        assert_eq!(parse("event", ts("")).unwrap(), Kind::Event(vec![]));
        assert!(parse("event", ts("\"Message\"")).is_err());
        assert_eq!(parse("background", ts("")).unwrap(), Kind::Background);
        assert_eq!(
            parse("cron", ts("\"0 2 * * *\"")).unwrap(),
            Kind::Cron {
                schedule: "0 2 * * *".into(),
                tz: None
            }
        );
        assert_eq!(
            parse("cron", ts("\"@daily\", tz = \"UTC\"")).unwrap(),
            Kind::Cron {
                schedule: "@daily".into(),
                tz: Some("UTC".into())
            }
        );
        assert!(parse("cron", ts("\"0 2 * *\"")).is_err());
        assert!(parse("cron", ts("\"@sometimes\"")).is_err());
        assert!(parse("cron", ts("")).is_err());
        assert!(parse("mqtt", ts("\"$SYS/#\"")).is_err());
        assert_eq!(
            parse("mqtt", ts("\"+/telemetry\", batch = 500, window = \"2s\"")).unwrap(),
            Kind::MqttBatch {
                filter: "+/telemetry".into(),
                max: 500,
                window_ms: 2000
            }
        );
        assert_eq!(
            parse("mqtt", ts("\"+/telemetry\", batch = 10")).unwrap(),
            Kind::MqttBatch {
                filter: "+/telemetry".into(),
                max: 10,
                window_ms: 1000
            }
        );
        assert!(parse("mqtt", ts("\"+/t\", window = \"1s\"")).is_err());
        assert!(parse("mqtt", ts("\"+/t\", batch = 0")).is_err());
        assert!(parse("mqtt", ts("\"+/t\", batch = 10, window = \"5ms\"")).is_err());
        assert!(parse("mqtt", ts("\"+/t\", batch = 10, window = \"2m\"")).is_err());
        assert_eq!(parse("before", ts("")).unwrap(), Kind::Before(None));
        assert_eq!(
            parse("after", ts("prefix = \"/api/admin\"")).unwrap(),
            Kind::After(Some("/api/admin".into()))
        );
        assert!(parse("before", ts("prefix = \"api\"")).is_err());
        assert_eq!(
            parse("post", ts("signed_in, org, audit")).unwrap(),
            Kind::Route {
                method: "post".into(),
                auth: Auth::SignedIn,
                limits: Limits {
                    org: true,
                    audit: true,
                    ..Limits::default()
                },
            }
        );
        assert!(parse("ws", ts("signed_in, org")).is_err());
        assert!(parse("job", ts("concurrency = 2")).is_err());
        assert_eq!(duration_ms("500ms").unwrap(), 500);
        assert_eq!(duration_ms("1h").unwrap(), 3_600_000);
        assert!(duration_ms("5").is_err());
    }
}
