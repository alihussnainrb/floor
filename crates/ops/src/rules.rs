//! Device rules: when a telemetry field from a device type crosses a line and stays there long
//! enough, fire for that device (an alert, a message, a webhook) and clear once it has been back
//! long enough.
//!
//! A rule is one document. Its TOML (`rules/<name>.toml` in a repo, or the console's file view)
//! and the console's flow editor are two views of it: Floor parses either into the same
//! definition and writes the TOML back from it.
//!
//! The engine listens to typed telemetry as it arrives. Each (rule, device) pair runs a small
//! state machine ([`Machine`]); the same machine replays stored readings for "would have fired"
//! tests, so a test and the live rule never disagree.

// Rows read with sqlx are tuples.
#![allow(clippy::type_complexity)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor::api::{
    AlertSeverity, Channel, CompareOp, RuleAction, RuleChecked, RuleCondition, RuleDefinition,
    RuleDetail, RuleFiring, RuleGroup, RuleInput, RuleSummary, RuleTest, RuleTestResult,
    RuleTrigger, RuleVersion, SendMessage,
};
use floor_core::{Error, Result, projects};
use floor_devices::telemetry::Reading;
use floor_devices::types::parse_duration;
use serde_json::{Value, json};
use sqlx::types::Json;
use time::OffsetDateTime;
use toml::Value as Toml;
use uuid::Uuid;

use crate::OpsState;

const RELOAD_EVERY: Duration = Duration::from_secs(30);
/// Replays read at most this many readings.
const REPLAY_LIMIT: i64 = 2_000_000;

// --- the document -----------------------------------------------------------------------------

pub fn check_name(name: &str) -> Result<()> {
    let ok = (1..=39).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "rule names are 1-39 of a-z, 0-9 and '-', like lamp-under-power, not {name:?}"
        )))
    }
}

fn field_name(what: &str, s: &str) -> Result<()> {
    let ok = (1..=63).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!("{what} {s:?} isn't a field name")))
    }
}

fn op_text(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Lt => "<",
        CompareOp::Le => "<=",
        CompareOp::Gt => ">",
        CompareOp::Ge => ">=",
        CompareOp::Eq => "==",
        CompareOp::Ne => "!=",
        CompareOp::Outside => "outside",
        CompareOp::Inside => "inside",
    }
}

fn num_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// `power_w < 60`, `temp_c outside [-5, 70]`.
fn parse_when(when: &str, field: &str) -> Result<(CompareOp, f64, Option<f64>)> {
    let bad = || {
        Error::invalid(format!(
            "condition.when {when:?} should look like \"{field} < 60\" or \"{field} outside [-5, 70]\""
        ))
    };
    let rest = when
        .trim()
        .strip_prefix(field)
        .ok_or_else(|| {
            Error::invalid(format!(
                "condition.when compares the trigger's field, {field}; it says {when:?}"
            ))
        })?
        .trim();
    for (word, op) in [
        ("outside", CompareOp::Outside),
        ("inside", CompareOp::Inside),
    ] {
        if let Some(r) = rest.strip_prefix(word) {
            let r = r
                .trim()
                .strip_prefix('[')
                .and_then(|r| r.strip_suffix(']'))
                .ok_or_else(bad)?;
            let (a, b) = r.split_once(',').ok_or_else(bad)?;
            let (a, b): (f64, f64) = (
                a.trim().parse().map_err(|_| bad())?,
                b.trim().parse().map_err(|_| bad())?,
            );
            if a > b {
                return Err(bad());
            }
            return Ok((op, a, Some(b)));
        }
    }
    for (sym, op) in [
        ("<=", CompareOp::Le),
        (">=", CompareOp::Ge),
        ("==", CompareOp::Eq),
        ("!=", CompareOp::Ne),
        ("<", CompareOp::Lt),
        (">", CompareOp::Gt),
    ] {
        if let Some(r) = rest.strip_prefix(sym) {
            let v: f64 = r.trim().parse().map_err(|_| bad())?;
            return Ok((op, v, None));
        }
    }
    Err(bad())
}

fn when_text(field: &str, c: &RuleCondition) -> String {
    match (c.op, c.value2) {
        (CompareOp::Outside | CompareOp::Inside, Some(b)) => format!(
            "{field} {} [{}, {}]",
            op_text(c.op),
            num_text(c.value),
            num_text(b)
        ),
        _ => format!("{field} {} {}", op_text(c.op), num_text(c.value)),
    }
}

/// The reading a rule watches: its telemetry field, or devices' side of its geofence.
fn trigger_key(def: &RuleDefinition) -> String {
    match &def.trigger.geofence {
        Some(g) => format!("{}{g}", floor_devices::geo::FIELD_PREFIX),
        None => def.trigger.telemetry.clone(),
    }
}

/// What the condition says: `power_w < 60`, or `inside north-depot`.
fn condition_text(def: &RuleDefinition) -> String {
    match &def.trigger.geofence {
        Some(g) => format!("{} {g}", side_text(&def.condition)),
        None => when_text(&def.trigger.telemetry, &def.condition),
    }
}

fn side_text(c: &RuleCondition) -> &'static str {
    if c.value != 0.0 { "inside" } else { "outside" }
}

fn dur_text(s: u64) -> String {
    if s.is_multiple_of(3600) && s > 0 {
        format!("{}h", s / 3600)
    } else if s.is_multiple_of(60) && s > 0 {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

fn get_str(t: &toml::Table, key: &str, what: &str) -> Result<Option<String>> {
    match t.get(key) {
        None => Ok(None),
        Some(Toml::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(Error::invalid(format!("{what}.{key} is text"))),
    }
}

fn get_dur(t: &toml::Table, key: &str, what: &str) -> Result<Option<u64>> {
    match t.get(key) {
        None => Ok(None),
        Some(Toml::Integer(n)) if *n >= 0 => Ok(Some(*n as u64)),
        Some(Toml::String(s)) => {
            let s = s.trim().trim_start_matches("ignore under").trim();
            parse_duration(s).map(Some).ok_or_else(|| {
                Error::invalid(format!("{what}.{key}: {s:?} isn't a duration like 10m"))
            })
        }
        Some(_) => Err(Error::invalid(format!(
            "{what}.{key} is a duration like \"10m\""
        ))),
    }
}

fn table<'a>(doc: &'a toml::Table, key: &str) -> Result<&'a toml::Table> {
    doc.get(key)
        .and_then(Toml::as_table)
        .ok_or_else(|| Error::invalid(format!("the rule needs a [{key}] table")))
}

fn severity_of(s: &str, what: &str) -> Result<AlertSeverity> {
    match s {
        "critical" => Ok(AlertSeverity::Critical),
        "warning" => Ok(AlertSeverity::Warning),
        other => Err(Error::invalid(format!(
            "{what} is critical or warning, not {other:?}"
        ))),
    }
}

fn severity_text(s: AlertSeverity) -> &'static str {
    match s {
        AlertSeverity::Critical => "critical",
        AlertSeverity::Warning => "warning",
    }
}

fn channel_text(c: Channel) -> &'static str {
    match c {
        Channel::Email => "email",
        Channel::Sms => "sms",
        Channel::Push => "push",
        Channel::Whatsapp => "whatsapp",
    }
}

/// Read a rule file.
pub fn parse(source: &str) -> Result<RuleDefinition> {
    if source.len() > 32_768 {
        return Err(Error::invalid("a rule file is at most 32 KB"));
    }
    let doc: toml::Table = source
        .parse()
        .map_err(|e: toml::de::Error| Error::invalid(format!("not valid TOML: {}", e.message())))?;
    if let Some(k) = doc.keys().find(|k| {
        ![
            "name",
            "enabled",
            "severity",
            "description",
            "trigger",
            "condition",
            "group",
            "action",
            "ui",
        ]
        .contains(&k.as_str())
    }) {
        return Err(Error::invalid(format!(
            "the rule has {k:?}, which Floor doesn't know"
        )));
    }
    let name = get_str(&doc, "name", "the rule")?
        .ok_or_else(|| Error::invalid("the rule needs a name"))?;
    let enabled = match doc.get("enabled") {
        None => true,
        Some(Toml::Boolean(b)) => *b,
        Some(_) => return Err(Error::invalid("enabled is true or false")),
    };
    let severity = match get_str(&doc, "severity", "the rule")? {
        None => AlertSeverity::Warning,
        Some(s) => severity_of(&s, "severity")?,
    };
    let trigger = table(&doc, "trigger")?;
    let geofence = get_str(trigger, "geofence", "trigger")?;
    let telemetry = match (&geofence, get_str(trigger, "telemetry", "trigger")?) {
        (Some(_), Some(_)) => {
            return Err(Error::invalid(
                "a rule starts from trigger.telemetry or trigger.geofence, not both",
            ));
        }
        (Some(_), None) => String::new(),
        (None, Some(t)) => t,
        (None, None) => {
            return Err(Error::invalid(
                "trigger.telemetry names the field that starts the rule (or trigger.geofence a geofence)",
            ));
        }
    };
    if geofence.is_none() {
        field_name("trigger.telemetry", &telemetry)?;
    }
    let device_type = get_str(trigger, "device_type", "trigger")?;
    let cond = table(&doc, "condition")?;
    let when = get_str(cond, "when", "condition")?.ok_or_else(|| {
        Error::invalid(match &geofence {
            Some(_) => "condition.when is \"inside\" or \"outside\" the geofence".to_owned(),
            None => format!("condition.when says what must hold, like \"{telemetry} < 60\""),
        })
    })?;
    let (op, value, value2) = match &geofence {
        Some(_) => match when.trim() {
            "inside" => (CompareOp::Eq, 1.0, None),
            "outside" => (CompareOp::Eq, 0.0, None),
            _ => {
                return Err(Error::invalid(
                    "for a geofence, condition.when is \"inside\" or \"outside\"",
                ));
            }
        },
        None => parse_when(&when, &telemetry)?,
    };
    let only_if = get_str(cond, "only_if", "condition")?;
    if let Some(o) = &only_if {
        field_name("condition.only_if", o.trim_start_matches('!'))?;
    }
    let group = match doc.get("group") {
        None => toml::Table::new(),
        Some(Toml::Table(t)) => t.clone(),
        Some(_) => return Err(Error::invalid("[group] is a table")),
    };
    if let Some(by) = get_str(&group, "by", "group")?
        && by != "device_id"
        && by != "device"
    {
        return Err(Error::invalid(
            "group.by is device_id: one alert per device",
        ));
    }
    let actions = match doc.get("action") {
        None => Vec::new(),
        Some(Toml::Array(a)) => a
            .iter()
            .enumerate()
            .map(|(i, v)| action(v, i))
            .collect::<Result<_>>()?,
        Some(_) => return Err(Error::invalid("actions are [[action]] tables")),
    };
    let def = RuleDefinition {
        name,
        enabled,
        severity,
        description: get_str(&doc, "description", "the rule")?.unwrap_or_default(),
        trigger: RuleTrigger {
            telemetry,
            geofence,
            device_type,
        },
        condition: RuleCondition {
            op,
            value,
            value2,
            for_secs: get_dur(cond, "for", "condition")?.unwrap_or(0),
            only_if,
            gap_secs: get_dur(cond, "gaps", "condition")?,
        },
        group: RuleGroup {
            clear_after_secs: get_dur(&group, "clear_after", "group")?.unwrap_or(300),
        },
        actions,
    };
    validate(&def)?;
    Ok(def)
}

fn action(v: &Toml, i: usize) -> Result<RuleAction> {
    let what = format!("action {}", i + 1);
    let t = v
        .as_table()
        .ok_or_else(|| Error::invalid(format!("{what} is a table")))?;
    let kind = get_str(t, "type", &what)?.ok_or_else(|| {
        Error::invalid(format!(
            "{what} needs a type: open_alert, notify or webhook"
        ))
    })?;
    Ok(match kind.as_str() {
        "open_alert" => RuleAction::OpenAlert {
            severity: get_str(t, "severity", &what)?
                .map(|s| severity_of(&s, &format!("{what}.severity")))
                .transpose()?,
            title: get_str(t, "title", &what)?.unwrap_or_default(),
        },
        "notify" => RuleAction::Notify {
            channel: match get_str(t, "channel", &what)?.as_deref() {
                Some("sms") => Channel::Sms,
                Some("email") => Channel::Email,
                Some("push") => Channel::Push,
                Some("whatsapp") => Channel::Whatsapp,
                _ => {
                    return Err(Error::invalid(format!(
                        "{what}.channel is sms, email, push or whatsapp"
                    )));
                }
            },
            to: get_str(t, "to", &what)?
                .ok_or_else(|| Error::invalid(format!("{what}.to says who gets it")))?,
            template: get_str(t, "template", &what)?,
        },
        "webhook" => RuleAction::Webhook {
            event: get_str(t, "event", &what)?.unwrap_or_else(|| "rule.fired".to_owned()),
        },
        other => {
            return Err(Error::invalid(format!(
                "{what}.type is open_alert, notify or webhook, not {other:?}"
            )));
        }
    })
}

pub fn validate(def: &RuleDefinition) -> Result<()> {
    check_name(&def.name)?;
    match &def.trigger.geofence {
        None => field_name("trigger.telemetry", &def.trigger.telemetry)?,
        Some(g) => {
            let ok = (1..=39).contains(&g.len())
                && g.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !ok {
                return Err(Error::invalid(format!(
                    "trigger.geofence {g:?} isn't a geofence name"
                )));
            }
            if !def.trigger.telemetry.is_empty() {
                return Err(Error::invalid(
                    "a rule starts from trigger.telemetry or trigger.geofence, not both",
                ));
            }
            let c = &def.condition;
            if c.op != CompareOp::Eq || !(c.value == 0.0 || c.value == 1.0) || c.value2.is_some() {
                return Err(Error::invalid(
                    "a geofence rule's condition is inside (1) or outside (0)",
                ));
            }
            if c.only_if.is_some() || c.gap_secs.is_some() {
                return Err(Error::invalid("a geofence rule has no only_if or gaps"));
            }
        }
    }
    if def.description.chars().count() > 300 {
        return Err(Error::invalid("description is at most 300 characters"));
    }
    let c = &def.condition;
    if !c.value.is_finite() || c.value2.is_some_and(|v| !v.is_finite()) {
        return Err(Error::invalid("the condition's values are numbers"));
    }
    if matches!(c.op, CompareOp::Outside | CompareOp::Inside) != c.value2.is_some() {
        return Err(Error::invalid(
            "inside and outside take two values; the others one",
        ));
    }
    if c.for_secs > 7 * 86_400 || def.group.clear_after_secs > 7 * 86_400 {
        return Err(Error::invalid("durations are at most 7 days"));
    }
    if def.actions.len() > 10 {
        return Err(Error::invalid("at most 10 actions"));
    }
    for a in &def.actions {
        match a {
            RuleAction::OpenAlert { title, .. } if title.chars().count() > 200 => {
                return Err(Error::invalid("an alert title is at most 200 characters"));
            }
            RuleAction::Notify { to, .. } if to.is_empty() || to.len() > 200 => {
                return Err(Error::invalid("notify.to is 1-200 characters"));
            }
            RuleAction::Webhook { event } if !event.starts_with("rule.") || event.len() > 64 => {
                return Err(Error::invalid(
                    "webhook events start with rule., like rule.fired",
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn quote(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

/// Write the rule back as TOML, in the order people read it.
pub fn render(def: &RuleDefinition) -> String {
    let c = &def.condition;
    let mut s = String::new();
    let _ = writeln!(s, "name     = {}", quote(&def.name));
    let _ = writeln!(s, "enabled  = {}", def.enabled);
    let _ = writeln!(s, "severity = {}", quote(severity_text(def.severity)));
    if !def.description.is_empty() {
        let _ = writeln!(s, "description = {}", quote(&def.description));
    }
    let _ = writeln!(s, "\n[trigger]");
    match &def.trigger.geofence {
        Some(g) => {
            let _ = writeln!(s, "geofence    = {}", quote(g));
        }
        None => {
            let _ = writeln!(s, "telemetry   = {}", quote(&def.trigger.telemetry));
        }
    }
    if let Some(t) = &def.trigger.device_type {
        let _ = writeln!(s, "device_type = {}", quote(t));
    }
    let _ = writeln!(s, "\n[condition]");
    let _ = writeln!(
        s,
        "when    = {}",
        quote(&match def.trigger.geofence {
            Some(_) => side_text(c).to_owned(),
            None => when_text(&def.trigger.telemetry, c),
        })
    );
    if c.for_secs > 0 {
        let _ = writeln!(s, "for     = {}", quote(&dur_text(c.for_secs)));
    }
    if let Some(o) = &c.only_if {
        let _ = writeln!(s, "only_if = {}", quote(o));
    }
    if let Some(g) = c.gap_secs {
        let _ = writeln!(
            s,
            "gaps    = {}",
            quote(&format!("ignore under {}", dur_text(g)))
        );
    }
    let _ = writeln!(s, "\n[group]");
    let _ = writeln!(s, "by          = \"device_id\"");
    let _ = writeln!(
        s,
        "clear_after = {}",
        quote(&dur_text(def.group.clear_after_secs))
    );
    for a in &def.actions {
        let _ = writeln!(s, "\n[[action]]");
        match a {
            RuleAction::OpenAlert { severity, title } => {
                let _ = writeln!(s, "type     = \"open_alert\"");
                if let Some(sev) = severity {
                    let _ = writeln!(s, "severity = {}", quote(severity_text(*sev)));
                }
                let _ = writeln!(s, "title    = {}", quote(title));
            }
            RuleAction::Notify {
                channel,
                to,
                template,
            } => {
                let _ = writeln!(s, "type     = \"notify\"");
                let _ = writeln!(s, "channel  = {}", quote(channel_text(*channel)));
                let _ = writeln!(s, "to       = {}", quote(to));
                if let Some(t) = template {
                    let _ = writeln!(s, "template = {}", quote(t));
                }
            }
            RuleAction::Webhook { event } => {
                let _ = writeln!(s, "type  = \"webhook\"");
                let _ = writeln!(s, "event = {}", quote(event));
            }
        }
    }
    s
}

fn resolve(input: &RuleInput) -> Result<RuleDefinition> {
    match (&input.source, &input.definition) {
        (Some(src), _) => parse(src),
        (None, Some(def)) => {
            validate(def)?;
            Ok(def.clone())
        }
        (None, None) => Err(Error::invalid(
            "send the rule as source (TOML) or definition",
        )),
    }
}

// --- the state machine ------------------------------------------------------------------------

/// What a reading did to a (rule, device) pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Held long enough: fire, noting since when it held.
    Fire { since: OffsetDateTime },
    /// Was firing; has been back long enough.
    Clear,
}

#[derive(Debug, Clone, Default)]
pub struct Machine {
    since: Option<OffsetDateTime>,
    last: Option<OffsetDateTime>,
    pub firing: bool,
    back_since: Option<OffsetDateTime>,
}

pub fn holds(c: &RuleCondition, v: f64) -> bool {
    match c.op {
        CompareOp::Lt => v < c.value,
        CompareOp::Le => v <= c.value,
        CompareOp::Gt => v > c.value,
        CompareOp::Ge => v >= c.value,
        CompareOp::Eq => (v - c.value).abs() < 1e-9,
        CompareOp::Ne => (v - c.value).abs() >= 1e-9,
        CompareOp::Outside => v < c.value || v > c.value2.unwrap_or(c.value),
        CompareOp::Inside => v >= c.value && v <= c.value2.unwrap_or(c.value),
    }
}

impl Machine {
    pub fn firing() -> Self {
        Self {
            firing: true,
            ..Self::default()
        }
    }

    /// One reading at `ts`: whether the condition holds now (with `only_if` applied).
    pub fn step(
        &mut self,
        def: &RuleDefinition,
        ts: OffsetDateTime,
        now_holds: bool,
    ) -> Option<Step> {
        if self.last.is_some_and(|l| ts < l) {
            return None;
        }
        if let (Some(gap), Some(last)) = (def.condition.gap_secs, self.last)
            && (ts - last).whole_seconds() > gap as i64
        {
            self.since = None;
            self.back_since = None;
        }
        self.last = Some(ts);
        if now_holds {
            self.back_since = None;
            let since = *self.since.get_or_insert(ts);
            if !self.firing && (ts - since).whole_seconds() >= def.condition.for_secs as i64 {
                self.firing = true;
                return Some(Step::Fire { since });
            }
        } else {
            self.since = None;
            if self.firing {
                let back = *self.back_since.get_or_insert(ts);
                if (ts - back).whole_seconds() >= def.group.clear_after_secs as i64 {
                    self.firing = false;
                    self.back_since = None;
                    return Some(Step::Clear);
                }
            }
        }
        None
    }
}

fn truthy(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|n| n != 0.0),
        Value::String(s) => Some(matches!(s.as_str(), "on" | "true" | "yes" | "1")),
        _ => None,
    }
}

/// `only_if` against a reading's values (and the message, for keys the type doesn't store).
fn only_if_ok(c: &RuleCondition, values: &[(String, f64)], message: Option<&Value>) -> bool {
    let Some(o) = &c.only_if else { return true };
    let (want, key) = match o.strip_prefix('!') {
        Some(k) => (false, k),
        None => (true, o.as_str()),
    };
    let is = values
        .iter()
        .find(|(f, _)| f == key)
        .map(|(_, v)| *v != 0.0)
        .or_else(|| message.and_then(|m| m.get(key)).and_then(truthy));
    // Unknown counts as not holding: a lamp that doesn't say it's on isn't judged.
    is == Some(want)
}

/// `{device}`, `{value}`, any field or label.
fn title(
    template: &str,
    device: &str,
    value: f64,
    values: &[(String, f64)],
    labels: &serde_json::Map<String, Value>,
) -> String {
    let mut out = template.replace("{device}", device);
    out = out.replace("{value}", &short(value));
    for (f, v) in values {
        out = out.replace(&format!("{{{f}}}"), &short(*v));
    }
    for (k, v) in labels {
        let text = v
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string());
        out = out.replace(&format!("{{{k}}}"), &text);
    }
    out
}

fn short(v: f64) -> String {
    let s = if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    };
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

// --- the live engine --------------------------------------------------------------------------

struct Loaded {
    id: Uuid,
    alert_rule_id: Uuid,
    project: String,
    def: RuleDefinition,
}

#[derive(Default)]
pub struct Engine {
    rules: Mutex<(Option<Instant>, HashMap<Uuid, Vec<Arc<Loaded>>>)>,
    machines: Mutex<HashMap<(Uuid, Uuid), Machine>>,
}

impl Engine {
    /// Read the rules again on the next reading (after one changed).
    pub fn reload(&self) {
        self.rules.lock().expect("rules lock").0 = None;
    }
}

async fn load(s: &OpsState) -> Result<HashMap<Uuid, Vec<Arc<Loaded>>>> {
    let rows: Vec<(Uuid, Uuid, Uuid, String, Json<RuleDefinition>)> = sqlx::query_as(
        "SELECT r.id, r.alert_rule_id, r.project_id, p.slug, r.definition
         FROM rules.rules r JOIN core.projects p ON p.id = r.project_id WHERE r.enabled",
    )
    .fetch_all(&s.db)
    .await?;
    let mut out: HashMap<Uuid, Vec<Arc<Loaded>>> = HashMap::new();
    for (id, alert_rule_id, project_id, project, def) in rows {
        out.entry(project_id).or_default().push(Arc::new(Loaded {
            id,
            alert_rule_id,
            project,
            def: def.0,
        }));
    }
    Ok(out)
}

async fn rules_for(s: &OpsState, project: Uuid) -> Result<Vec<Arc<Loaded>>> {
    let engine = &s.rules;
    let fresh = {
        let r = engine.rules.lock().expect("rules lock");
        r.0.is_some_and(|t| t.elapsed() < RELOAD_EVERY)
    };
    if !fresh {
        let loaded = load(s).await?;
        // Pairs already firing (before a restart, or for rules just loaded) stay firing.
        let open: Vec<(Uuid, Uuid)> =
            sqlx::query_as("SELECT rule_id, device_id FROM rules.firings WHERE cleared_at IS NULL")
                .fetch_all(&s.db)
                .await?;
        {
            let mut m = engine.machines.lock().expect("rules lock");
            for key in open {
                m.entry(key).or_insert_with(Machine::firing);
            }
            // Forget pairs of rules that are gone or switched off.
            m.retain(|(rule, _), _| loaded.values().flatten().any(|l| l.id == *rule));
        }
        *engine.rules.lock().expect("rules lock") = (Some(Instant::now()), loaded);
    }
    Ok(engine
        .rules
        .lock()
        .expect("rules lock")
        .1
        .get(&project)
        .cloned()
        .unwrap_or_default())
}

/// Listen to telemetry and run the rules on it, until floord stops.
pub fn spawn(s: OpsState, telemetry: floor_devices::telemetry::Telemetry) {
    let mut rx = telemetry.subscribe();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(r) => {
                    if let Err(e) = on_reading(&s, &r).await {
                        tracing::warn!(error = %e, "device rules failed on a reading");
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "device rules fell behind telemetry");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
}

pub async fn on_reading(s: &OpsState, r: &Reading) -> Result<()> {
    let rules = rules_for(s, r.project_id).await?;
    for rule in rules {
        let def = &rule.def;
        let key = trigger_key(def);
        if def
            .trigger
            .device_type
            .as_ref()
            .is_some_and(|t| t != &r.kind)
        {
            continue;
        }
        let Some(v) = r.values.iter().find(|(f, _)| *f == key).map(|(_, v)| *v) else {
            continue;
        };
        let now_holds =
            holds(&def.condition, v) && only_if_ok(&def.condition, &r.values, Some(&r.message));
        let step = s
            .rules
            .machines
            .lock()
            .expect("rules lock")
            .entry((rule.id, r.device_id))
            .or_default()
            .step(def, r.ts, now_holds);
        match step {
            Some(Step::Fire { since }) => fire(s, &rule, r, v, since).await?,
            Some(Step::Clear) => clear(s, &rule, r).await?,
            None => {}
        }
    }
    Ok(())
}

async fn fire(
    s: &OpsState,
    rule: &Loaded,
    r: &Reading,
    value: f64,
    since: OffsetDateTime,
) -> Result<()> {
    let def = &rule.def;
    let alert_title = def
        .actions
        .iter()
        .find_map(|a| match a {
            RuleAction::OpenAlert { title, .. } if !title.is_empty() => Some(title.clone()),
            _ => None,
        })
        .unwrap_or_else(|| format!("{} {}", r.hardware_id, condition_text(def)));
    let text = title(&alert_title, &r.hardware_id, value, &r.values, &r.labels);
    let mut done = Vec::new();
    for a in &def.actions {
        match a {
            RuleAction::OpenAlert { severity, .. } => {
                let labels = json!({
                    "project": rule.project, "device": r.hardware_id, "rule": def.name,
                    "title": text, "severity": severity_text(severity.unwrap_or(def.severity)),
                });
                let fp = r.hardware_id.clone();
                sqlx::query(
                    "INSERT INTO ops.alerts (id, rule_id, fingerprint, labels, value, state,
                                             started_at, fired_at, last_seen_at)
                     VALUES ($1, $2, $3, $4, $5, 'firing', $6, now(), now())
                     ON CONFLICT (rule_id, fingerprint) WHERE state <> 'resolved'
                     DO UPDATE SET value = excluded.value, last_seen_at = now()",
                )
                .bind(Uuid::now_v7())
                .bind(rule.alert_rule_id)
                .bind(&fp)
                .bind(&labels)
                .bind(value)
                .bind(since)
                .execute(&s.db)
                .await?;
                done.push("alert opened".to_owned());
            }
            RuleAction::Notify {
                channel,
                to,
                template,
            } => {
                let outcome = match &s.notify {
                    None => "not sent: messaging is off".to_owned(),
                    Some(n) => {
                        let mut vars = serde_json::Map::new();
                        vars.insert("title".into(), json!(text));
                        vars.insert("device".into(), json!(r.hardware_id));
                        vars.insert("value".into(), json!(short(value)));
                        vars.insert("rule".into(), json!(def.name));
                        let msg = SendMessage {
                            channel: Some(*channel),
                            to: to.clone(),
                            from: None,
                            template: template.clone(),
                            lang: None,
                            vars,
                            subject: template.is_none().then(|| text.clone()),
                            text: template.is_none().then(|| text.clone()),
                            html: None,
                            idempotency_key: Some(format!(
                                "rule:{}:{}:{}",
                                rule.id,
                                r.device_id,
                                since.unix_timestamp()
                            )),
                            data: None,
                        };
                        match floor_notify::messages::send(
                            n,
                            &rule.project,
                            msg,
                            &format!("rule {}", def.name),
                        )
                        .await
                        {
                            Ok(_) => format!("{} sent to {to}", channel_text(*channel)),
                            Err(e) => format!("{} failed: {e}", channel_text(*channel)),
                        }
                    }
                };
                done.push(outcome);
            }
            RuleAction::Webhook { event } => {
                let n = match &s.webhooks {
                    None => 0,
                    Some(w) => {
                        w.emit(
                            &rule.project,
                            event,
                            json!({ "rule": def.name, "device": r.hardware_id, "value": value,
                                    "title": text, "since": since.unix_timestamp(),
                                    "severity": severity_text(def.severity) }),
                        )
                        .await
                    }
                };
                done.push(format!(
                    "{event} to {n} endpoint{}",
                    if n == 1 { "" } else { "s" }
                ));
            }
        }
    }
    sqlx::query(
        "INSERT INTO rules.firings (rule_id, device_id, hardware_id, since, value, title, actions)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (rule_id, device_id) WHERE cleared_at IS NULL DO NOTHING",
    )
    .bind(rule.id)
    .bind(r.device_id)
    .bind(&r.hardware_id)
    .bind(since)
    .bind(value)
    .bind(&text)
    .bind(Json(&done))
    .execute(&s.db)
    .await?;
    Ok(())
}

async fn clear(s: &OpsState, rule: &Loaded, r: &Reading) -> Result<()> {
    sqlx::query(
        "UPDATE rules.firings SET cleared_at = now()
         WHERE rule_id = $1 AND device_id = $2 AND cleared_at IS NULL",
    )
    .bind(rule.id)
    .bind(r.device_id)
    .execute(&s.db)
    .await?;
    sqlx::query(
        "UPDATE ops.alerts SET state = 'resolved', resolved_at = now()
         WHERE rule_id = $1 AND fingerprint = $2 AND state <> 'resolved'",
    )
    .bind(rule.alert_rule_id)
    .bind(&r.hardware_id)
    .execute(&s.db)
    .await?;
    if let Some(w) = &s.webhooks
        && rule
            .def
            .actions
            .iter()
            .any(|a| matches!(a, RuleAction::Webhook { .. }))
    {
        w.emit(
            &rule.project,
            "rule.cleared",
            json!({ "rule": rule.def.name, "device": r.hardware_id }),
        )
        .await;
    }
    Ok(())
}

// --- storage and the API ----------------------------------------------------------------------

async fn devices_watched(s: &OpsState, project: Uuid, def: &RuleDefinition) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM devices.devices
         WHERE project_id = $1 AND status = 'active' AND ($2::text IS NULL OR kind = $2)",
    )
    .bind(project)
    .bind(&def.trigger.device_type)
    .fetch_one(&s.db)
    .await?)
}

pub async fn check(s: &OpsState, slug: &str, input: &RuleInput) -> Result<RuleChecked> {
    let project = projects::id_for_slug(&s.db, slug).await?;
    let def = resolve(input)?;
    if let Some(t) = &def.trigger.device_type {
        let def_type = floor_devices::types::definition(&s.db, slug, t)
            .await
            .map_err(|_| Error::invalid(format!("there's no device type {t} in {slug}")))?;
        let known = |f: &str| def_type.telemetry.iter().any(|x| x.name == f);
        if def.trigger.geofence.is_none() && !known(&def.trigger.telemetry) {
            return Err(Error::invalid(format!(
                "{t} has no telemetry field {}",
                def.trigger.telemetry
            )));
        }
    }
    if let Some(g) = &def.trigger.geofence {
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM geo.geofences WHERE project_id = $1 AND name = $2)",
        )
        .bind(project)
        .bind(g)
        .fetch_one(&s.db)
        .await?;
        if !known {
            return Err(Error::invalid(format!("there's no geofence {g} in {slug}")));
        }
    }
    Ok(RuleChecked {
        devices: devices_watched(s, project, &def).await?,
        source: render(&def),
        definition: def,
    })
}

fn firing(row: FiringRow) -> RuleFiring {
    RuleFiring {
        device: row.0,
        title: row.1,
        value: row.2,
        since: row.3,
        fired_at: row.4,
        cleared_at: row.5,
        actions: row.6.0,
        labels: row.7.map(|l| l.0).unwrap_or_default(),
    }
}

type FiringRow = (
    String,
    String,
    Option<f64>,
    OffsetDateTime,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Json<Vec<String>>,
    Option<Json<serde_json::Map<String, Value>>>,
);

const FIRING_SELECT: &str =
    "SELECT f.hardware_id, f.title, f.value, f.since, f.fired_at, f.cleared_at,
        f.actions, d.labels
   FROM rules.firings f LEFT JOIN devices.devices d ON d.id = f.device_id";

pub async fn list(s: &OpsState, slug: &str) -> Result<Vec<RuleSummary>> {
    let project = projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<(Json<RuleDefinition>, bool, i32, String, OffsetDateTime, i64, i64)> = sqlx::query_as(
        "SELECT r.definition, r.enabled, r.version, r.updated_by, r.updated_at,
                (SELECT count(*) FROM rules.firings f WHERE f.rule_id = r.id AND f.cleared_at IS NULL),
                (SELECT count(*) FROM rules.firings f WHERE f.rule_id = r.id
                  AND f.fired_at > now() - interval '30 days')
         FROM rules.rules r WHERE r.project_id = $1 ORDER BY r.name",
    )
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(d, enabled, version, updated_by, updated_at, firing, fired_30d)| RuleSummary {
                name: d.0.name.clone(),
                enabled,
                severity: d.0.severity,
                description: d.0.description.clone(),
                trigger: d.0.trigger.clone(),
                version,
                firing,
                fired_30d,
                updated_by,
                updated_at,
            },
        )
        .collect())
}

pub async fn get(s: &OpsState, slug: &str, name: &str) -> Result<RuleDetail> {
    let project = projects::id_for_slug(&s.db, slug).await?;
    let row: Option<(
        Uuid,
        Json<RuleDefinition>,
        String,
        Value,
        i32,
        String,
        OffsetDateTime,
    )> = sqlx::query_as(
        "SELECT id, definition, source, layout, version, updated_by, updated_at
             FROM rules.rules WHERE project_id = $1 AND name = $2",
    )
    .bind(project)
    .bind(name)
    .fetch_optional(&s.db)
    .await?;
    let (id, def, source, layout, version, updated_by, updated_at) =
        row.ok_or_else(|| Error::not_found(format!("rule {name}")))?;
    let def = def.0;
    let open: Vec<FiringRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{FIRING_SELECT} WHERE f.rule_id = $1 AND f.cleared_at IS NULL ORDER BY f.fired_at DESC"
    )))
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    let recent: Vec<FiringRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{FIRING_SELECT} WHERE f.rule_id = $1 AND f.fired_at > now() - interval '30 days'
         ORDER BY f.fired_at DESC LIMIT 50"
    )))
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    let fired_30d: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rules.firings WHERE rule_id = $1 AND fired_at > now() - interval '30 days'",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    // For a geofence rule, its crossings.
    let readings_24h: i64 = match &def.trigger.geofence {
        Some(g) => {
            sqlx::query_scalar(
                "SELECT count(*) FROM geo.crossings c JOIN geo.geofences g ON g.id = c.geofence_id
             JOIN devices.devices d ON d.id = c.device_id
             WHERE g.project_id = $1 AND g.name = $2 AND c.at > now() - interval '24 hours'
               AND ($3::text IS NULL OR d.kind = $3)",
            )
            .bind(project)
            .bind(g)
            .bind(&def.trigger.device_type)
            .fetch_one(&s.db)
            .await?
        }
        None => sqlx::query_scalar(
            "SELECT count(*) FROM telemetry.points t JOIN devices.devices d ON d.id = t.device_id
             WHERE t.project_id = $1 AND t.field = $2 AND t.ts > now() - interval '24 hours'
               AND ($3::text IS NULL OR d.kind = $3)",
        )
        .bind(project)
        .bind(&def.trigger.telemetry)
        .bind(&def.trigger.device_type)
        .fetch_one(&s.db)
        .await?,
    };
    let versions: Vec<(i32, String, OffsetDateTime)> = sqlx::query_as(
        "SELECT version, changed_by, changed_at FROM rules.versions WHERE rule_id = $1
         ORDER BY version DESC",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    Ok(RuleDetail {
        devices: devices_watched(s, project, &def).await?,
        definition: def,
        source,
        layout,
        version,
        updated_by,
        updated_at,
        readings_24h,
        firing: open.into_iter().map(firing).collect(),
        recent: recent.into_iter().map(firing).collect(),
        fired_30d,
        versions: versions
            .into_iter()
            .map(|(version, changed_by, changed_at)| RuleVersion {
                version,
                changed_by,
                changed_at,
            })
            .collect(),
    })
}

pub async fn version_source(s: &OpsState, slug: &str, name: &str, version: i32) -> Result<String> {
    let row: Option<String> = sqlx::query_scalar(
        "SELECT v.source FROM rules.versions v JOIN rules.rules r ON r.id = v.rule_id
         JOIN core.projects p ON p.id = r.project_id
         WHERE p.slug = $1 AND r.name = $2 AND v.version = $3",
    )
    .bind(slug)
    .bind(name)
    .bind(version)
    .fetch_optional(&s.db)
    .await?;
    row.ok_or_else(|| Error::not_found(format!("version {version} of {name}")))
}

/// Create or change a rule: a new version, and its alert rule kept in step.
pub async fn put(
    s: &OpsState,
    slug: &str,
    name: &str,
    input: RuleInput,
    by: &str,
) -> Result<RuleDetail> {
    check_name(name)?;
    let checked = check(s, slug, &input).await?;
    if checked.definition.name != name {
        return Err(Error::invalid(format!(
            "the file says name = {:?}; save it as {} or rename it there",
            checked.definition.name, checked.definition.name
        )));
    }
    let project = projects::id_for_slug(&s.db, slug).await?;
    let def = &checked.definition;
    // Keep the file as written (its comments too); a rule drawn in the console gets Floor's.
    let source = input
        .source
        .clone()
        .unwrap_or_else(|| checked.source.clone());
    let mut tx = s.db.begin().await?;
    let existing: Option<(Uuid, Uuid, i32, Value)> = sqlx::query_as(
        "SELECT id, alert_rule_id, version, layout FROM rules.rules
         WHERE project_id = $1 AND name = $2 FOR UPDATE",
    )
    .bind(project)
    .bind(name)
    .fetch_optional(&mut *tx)
    .await?;
    let summary = "{{title}}";
    let expr = format!("device rule: {}", condition_text(def));
    let alert_name = format!("{slug}/{name}");
    let (id, version) = match existing {
        Some((id, alert_rule_id, version, layout)) => {
            sqlx::query(
                "UPDATE ops.alert_rules SET description = $2, expr = $3, severity = $4,
                     enabled = $5, updated_at = now() WHERE id = $1",
            )
            .bind(alert_rule_id)
            .bind(&def.description)
            .bind(&expr)
            .bind(severity_text(def.severity))
            .bind(def.enabled)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE rules.rules SET definition = $2, source = $3, enabled = $4,
                     version = version + 1, layout = $5, updated_by = $6, updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(Json(def))
            .bind(&source)
            .bind(def.enabled)
            .bind(input.layout.clone().unwrap_or(layout))
            .bind(by)
            .execute(&mut *tx)
            .await?;
            (id, version + 1)
        }
        None => {
            let alert_rule_id: Uuid = sqlx::query_scalar(
                "INSERT INTO ops.alert_rules
                    (name, description, expr, for_minutes, severity, summary, notify_ops,
                     notify_webhook, enabled, kind, project_id)
                 VALUES ($1, $2, $3, 0, $4, $5, false, false, $6, 'device', $7) RETURNING id",
            )
            .bind(&alert_name)
            .bind(&def.description)
            .bind(&expr)
            .bind(severity_text(def.severity))
            .bind(summary)
            .bind(def.enabled)
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO rules.rules (project_id, name, enabled, definition, source, layout,
                                          alert_rule_id, updated_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
            )
            .bind(project)
            .bind(name)
            .bind(def.enabled)
            .bind(Json(def))
            .bind(&source)
            .bind(input.layout.clone().unwrap_or_else(|| json!({})))
            .bind(alert_rule_id)
            .bind(by)
            .fetch_one(&mut *tx)
            .await?;
            (id, 1)
        }
    };
    sqlx::query(
        "INSERT INTO rules.versions (rule_id, version, definition, source, changed_by)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(version)
    .bind(Json(def))
    .bind(&source)
    .bind(by)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    s.rules.reload();
    get(s, slug, name).await
}

pub async fn delete(s: &OpsState, slug: &str, name: &str) -> Result<()> {
    let project = projects::id_for_slug(&s.db, slug).await?;
    let gone: Option<Uuid> = sqlx::query_scalar(
        "DELETE FROM ops.alert_rules WHERE id =
            (SELECT alert_rule_id FROM rules.rules WHERE project_id = $1 AND name = $2)
         RETURNING id",
    )
    .bind(project)
    .bind(name)
    .fetch_optional(&s.db)
    .await?;
    if gone.is_none() {
        return Err(Error::not_found(format!("rule {name}")));
    }
    s.rules.reload();
    Ok(())
}

// --- replay -----------------------------------------------------------------------------------

/// Run a rule over stored raw readings, as if it had been on.
pub async fn test(s: &OpsState, slug: &str, t: RuleTest) -> Result<RuleTestResult> {
    let started = Instant::now();
    let hours = t.hours.unwrap_or(24);
    if hours != 24 && hours != 168 {
        return Err(Error::invalid("replay 24 or 168 hours"));
    }
    let checked = check(s, slug, &t.rule).await?;
    let def = checked.definition;
    let project = projects::id_for_slug(&s.db, slug).await?;
    let to = OffsetDateTime::now_utc();
    let from = to - time::Duration::hours(i64::from(hours));
    if let Some(g) = &def.trigger.geofence {
        return test_geofence(s, project, &def, g, hours, from, to, started).await;
    }
    let mut fields = vec![def.trigger.telemetry.clone()];
    if let Some(o) = &def.condition.only_if {
        fields.push(o.trim_start_matches('!').to_owned());
    }
    // Newest first so a cut keeps the latest stretch; replayed oldest first below.
    let mut rows: Vec<(
        Uuid,
        String,
        String,
        OffsetDateTime,
        f64,
        Json<serde_json::Map<String, Value>>,
    )> = sqlx::query_as(
        "SELECT t.device_id, d.hardware_id, t.field, t.ts, t.value, d.labels
             FROM telemetry.points t JOIN devices.devices d ON d.id = t.device_id
             WHERE t.project_id = $1 AND t.field = ANY($2) AND t.ts >= $3
               AND d.status = 'active' AND ($4::text IS NULL OR d.kind = $4)
             ORDER BY t.ts DESC LIMIT $5",
    )
    .bind(project)
    .bind(&fields)
    .bind(from)
    .bind(&def.trigger.device_type)
    .bind(REPLAY_LIMIT + 1)
    .fetch_all(&s.db)
    .await?;
    let truncated = rows.len() as i64 > REPLAY_LIMIT;
    rows.truncate(REPLAY_LIMIT as usize);
    rows.reverse();
    let readings = rows.iter().filter(|r| r.2 == def.trigger.telemetry).count() as i64;

    struct Dev {
        hw: String,
        labels: serde_json::Map<String, Value>,
        m: Machine,
        only: Option<bool>,
        open: Option<usize>,
    }
    let mut devices: HashMap<Uuid, Dev> = HashMap::new();
    let mut fires: Vec<RuleFiring> = Vec::new();
    let only_key = def
        .condition
        .only_if
        .as_deref()
        .map(|o| o.trim_start_matches('!'));
    let want = !def
        .condition
        .only_if
        .as_deref()
        .is_some_and(|o| o.starts_with('!'));
    for (device, hw, field, ts, value, labels) in rows {
        let d = devices.entry(device).or_insert_with(|| Dev {
            hw,
            labels: labels.0,
            m: Machine::default(),
            only: None,
            open: None,
        });
        if Some(field.as_str()) == only_key && field != def.trigger.telemetry {
            d.only = Some(value != 0.0);
            continue;
        }
        if only_key == Some(def.trigger.telemetry.as_str()) {
            d.only = Some(value != 0.0);
        }
        let ok = def.condition.only_if.is_none() || d.only == Some(want);
        match d.m.step(&def, ts, holds(&def.condition, value) && ok) {
            Some(Step::Fire { since }) => {
                let alert = def.actions.iter().find_map(|a| match a {
                    RuleAction::OpenAlert { title, .. } if !title.is_empty() => {
                        Some(title.as_str())
                    }
                    _ => None,
                });
                let vals = vec![(def.trigger.telemetry.clone(), value)];
                d.open = Some(fires.len());
                fires.push(RuleFiring {
                    device: d.hw.clone(),
                    title: alert
                        .map(|a| title(a, &d.hw, value, &vals, &d.labels))
                        .unwrap_or_else(|| {
                            format!(
                                "{} {}",
                                d.hw,
                                when_text(&def.trigger.telemetry, &def.condition)
                            )
                        }),
                    value: Some(value),
                    since,
                    fired_at: ts,
                    cleared_at: None,
                    actions: Vec::new(),
                    labels: d.labels.clone(),
                });
            }
            Some(Step::Clear) => {
                if let Some(i) = d.open.take() {
                    fires[i].cleared_at = Some(ts);
                }
            }
            None => {}
        }
    }
    let timeline = timeline(&fires, from, to);
    fires.reverse();
    Ok(RuleTestResult {
        hours,
        devices: devices.len() as i64,
        readings,
        truncated,
        took_ms: started.elapsed().as_millis() as u64,
        fires,
        timeline,
    })
}

/// A geofence rule over the crossings kept: each device's side, from where it was before the
/// range, at each crossing and once more when a crossing has had the rule's time to hold.
#[allow(clippy::too_many_arguments)]
async fn test_geofence(
    s: &OpsState,
    project: Uuid,
    def: &RuleDefinition,
    geofence: &str,
    hours: u32,
    from: OffsetDateTime,
    to: OffsetDateTime,
    started: Instant,
) -> Result<RuleTestResult> {
    let rows: Vec<(
        Uuid,
        String,
        bool,
        OffsetDateTime,
        Json<serde_json::Map<String, Value>>,
    )> = sqlx::query_as(
        "SELECT c.device_id, c.hardware_id, c.arrived, c.at, d.labels
             FROM geo.crossings c JOIN geo.geofences g ON g.id = c.geofence_id
             JOIN devices.devices d ON d.id = c.device_id
             WHERE g.project_id = $1 AND g.name = $2 AND c.at >= $3
               AND d.status = 'active' AND ($4::text IS NULL OR d.kind = $4)
             ORDER BY c.at",
    )
    .bind(project)
    .bind(geofence)
    .bind(from)
    .bind(&def.trigger.device_type)
    .fetch_all(&s.db)
    .await?;
    let readings = rows.len() as i64;
    let mut by_device: HashMap<
        Uuid,
        (
            String,
            serde_json::Map<String, Value>,
            Vec<(OffsetDateTime, bool)>,
        ),
    > = HashMap::new();
    for (id, hw, arrived, at, labels) in rows {
        by_device
            .entry(id)
            .or_insert_with(|| (hw, labels.0, Vec::new()))
            .2
            .push((at, arrived));
    }
    let wait = time::Duration::seconds(def.condition.for_secs as i64);
    let clear = time::Duration::seconds(def.group.clear_after_secs as i64);
    let mut fires: Vec<RuleFiring> = Vec::new();
    for (hw, labels, events) in by_device.values() {
        let mut steps: Vec<(OffsetDateTime, bool)> = Vec::new();
        for (i, (at, inside)) in events.iter().enumerate() {
            // Before its first crossing in the range, the device was on the other side.
            if i == 0 {
                steps.push((from, !inside));
            }
            steps.push((*at, *inside));
            let next = events.get(i + 1).map_or(to, |e| e.0);
            for extra in [wait, wait + clear] {
                if extra.is_positive() && *at + extra < next {
                    steps.push((*at + extra, *inside));
                }
            }
        }
        let mut m = Machine::default();
        let mut open: Option<usize> = None;
        for (ts, inside) in steps {
            let v = if inside { 1.0 } else { 0.0 };
            match m.step(def, ts, holds(&def.condition, v)) {
                Some(Step::Fire { since }) => {
                    open = Some(fires.len());
                    fires.push(RuleFiring {
                        device: hw.clone(),
                        title: format!("{hw} {}", condition_text(def)),
                        value: Some(v),
                        since,
                        fired_at: ts,
                        cleared_at: None,
                        actions: Vec::new(),
                        labels: labels.clone(),
                    });
                }
                Some(Step::Clear) => {
                    if let Some(i) = open.take() {
                        fires[i].cleared_at = Some(ts);
                    }
                }
                None => {}
            }
        }
    }
    fires.sort_by_key(|f| f.fired_at);
    let timeline = timeline(&fires, from, to);
    fires.reverse();
    Ok(RuleTestResult {
        hours,
        devices: by_device.len() as i64,
        readings,
        truncated: false,
        took_ms: started.elapsed().as_millis() as u64,
        fires,
        timeline,
    })
}

/// Devices firing, per slice of the range (48 slices).
fn timeline(fires: &[RuleFiring], from: OffsetDateTime, to: OffsetDateTime) -> Vec<(i64, i64)> {
    let slices = 48i64;
    let width = (to - from).whole_seconds() / slices;
    (0..slices)
        .map(|i| {
            let a = from + time::Duration::seconds(i * width);
            let b = a + time::Duration::seconds(width);
            let n = fires
                .iter()
                .filter(|f| f.fired_at < b && f.cleared_at.is_none_or(|c| c >= a))
                .count() as i64;
            (a.unix_timestamp(), n)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = r#"
name     = "lamp-under-power"
enabled  = true
severity = "critical"
[trigger]
telemetry   = "power_w"
device_type = "controller-v3"
[condition]
when    = "power_w < 60"
for     = "10m"
only_if = "lamp_on"
gaps    = "ignore under 5m"
[group]
by          = "device_id"
clear_after = "15m"
[[action]]
type     = "open_alert"
severity = "critical"
title    = "Pole {pole} lamp drawing {power_w} W"
[[action]]
type     = "notify"
channel  = "sms"
to       = "+923001234567"
template = "floor_alert_v2"
[[action]]
type   = "webhook"
"#;

    #[test]
    fn parses_and_writes_back_the_same_rule() {
        let def = parse(RULE).unwrap();
        assert_eq!(def.condition.op, CompareOp::Lt);
        assert_eq!(def.condition.for_secs, 600);
        assert_eq!(def.condition.gap_secs, Some(300));
        assert_eq!(def.group.clear_after_secs, 900);
        assert_eq!(def.actions.len(), 3);
        let again = parse(&render(&def)).unwrap();
        assert_eq!(again, def);
    }

    #[test]
    fn refuses_a_condition_on_another_field() {
        assert!(
            parse(&RULE.replace("when    = \"power_w < 60\"", "when = \"temp_c > 70\"")).is_err()
        );
        assert!(parse(&RULE.replace("power_w < 60", "power_w outside [9, 1]")).is_err());
    }

    #[test]
    fn fires_after_holding_and_clears_after_coming_back() {
        let def = parse(RULE).unwrap();
        let t0 = OffsetDateTime::now_utc();
        let at = |m: i64| t0 + time::Duration::minutes(m);
        let mut m = Machine::default();
        assert_eq!(m.step(&def, at(0), true), None);
        assert_eq!(m.step(&def, at(5), true), None);
        assert_eq!(
            m.step(&def, at(10), true),
            Some(Step::Fire { since: at(0) })
        );
        assert_eq!(m.step(&def, at(11), true), None);
        assert_eq!(m.step(&def, at(12), false), None);
        assert_eq!(m.step(&def, at(15), false), None);
        assert_eq!(m.step(&def, at(19), false), None);
        assert_eq!(m.step(&def, at(24), false), None);
        assert_eq!(m.step(&def, at(27), false), Some(Step::Clear));
        // A gap over 5 minutes starts the waiting again.
        assert_eq!(m.step(&def, at(30), true), None);
        assert_eq!(m.step(&def, at(37), true), None);
        assert_eq!(m.step(&def, at(42), true), None);
        assert_eq!(
            m.step(&def, at(47), true),
            Some(Step::Fire { since: at(37) })
        );
    }

    #[test]
    fn parses_a_geofence_rule() {
        let src = r#"
name = "truck-left-depot"
[trigger]
geofence    = "north-depot"
device_type = "refrigerated-truck"
[condition]
when = "outside"
for  = "1m"
[[action]]
type = "webhook"
event = "rule.depot-exit"
"#;
        let def = parse(src).unwrap();
        assert_eq!(def.trigger.geofence.as_deref(), Some("north-depot"));
        assert_eq!(def.condition.value, 0.0);
        assert_eq!(trigger_key(&def), "geofence.north-depot");
        assert_eq!(condition_text(&def), "outside north-depot");
        assert_eq!(parse(&render(&def)).unwrap(), def);
        assert!(parse(&src.replace("\"outside\"", "\"near\"")).is_err());
        assert!(parse(&src.replace("[condition]", "telemetry = \"temp_c\"\n[condition]")).is_err());
    }

    #[test]
    fn only_if_needs_to_know() {
        let def = parse(RULE).unwrap();
        let on = vec![("lamp_on".to_owned(), 1.0)];
        assert!(only_if_ok(&def.condition, &on, None));
        assert!(!only_if_ok(&def.condition, &[], None));
        assert!(only_if_ok(
            &def.condition,
            &[],
            Some(&json!({"lamp_on": true}))
        ));
    }

    #[test]
    fn titles_fill_fields_and_labels() {
        let mut labels = serde_json::Map::new();
        labels.insert("pole".into(), json!("2210"));
        let t = title(
            "Pole {pole} lamp drawing {power_w} W",
            "DHA-2210",
            4.0,
            &[("power_w".into(), 4.0)],
            &labels,
        );
        assert_eq!(t, "Pole 2210 lamp drawing 4 W");
    }
}
