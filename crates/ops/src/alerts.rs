//! Alerts: rules are PromQL queries over Floor's metrics, evaluated every 30 s. Each series a
//! rule returns is an alert: pending until it has matched for the rule's `for_minutes`, then
//! firing, then resolved once the series has stopped matching for 2 minutes. Each series sends
//! webhooks to the project it is about; the ops recipients get one message per rule for what
//! changed, at most every 10 minutes, through Floor's own messaging.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Duration;

use floor::api::{
    Alert, AlertRule, AlertSeverity, AlertState, AlertsOverview, Channel, PutAlertRule, SendMessage,
};
use floor_core::{Error, Result};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::OpsState;
use crate::metrics::{self, Sample};

type RuleRow = (
    Uuid,
    String,
    String,
    String,
    i32,
    String,
    String,
    bool,
    bool,
    bool,
    bool,
    Option<String>,
    OffsetDateTime,
);

const RULE_COLS: &str = "id, name, description, expr, for_minutes, severity, summary, notify_ops,
    notify_webhook, enabled, builtin, problem, updated_at";

fn severity(s: &str) -> AlertSeverity {
    if s == "critical" {
        AlertSeverity::Critical
    } else {
        AlertSeverity::Warning
    }
}

fn severity_str(s: AlertSeverity) -> &'static str {
    match s {
        AlertSeverity::Critical => "critical",
        AlertSeverity::Warning => "warning",
    }
}

fn rule(r: RuleRow) -> AlertRule {
    AlertRule {
        id: r.0,
        name: r.1,
        description: r.2,
        expr: r.3,
        for_minutes: r.4,
        severity: severity(&r.5),
        summary: r.6,
        notify_ops: r.7,
        notify_webhook: r.8,
        enabled: r.9,
        builtin: r.10,
        problem: r.11,
        updated_at: r.12,
    }
}

pub async fn rules(s: &OpsState) -> Result<Vec<AlertRule>> {
    let rows: Vec<RuleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {RULE_COLS} FROM ops.alert_rules WHERE kind = 'metrics' ORDER BY builtin DESC, name"
    )))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(rule).collect())
}

/// Create or change the rule called `name`. The query is tried once first when metrics are set up.
pub async fn put_rule(s: &OpsState, name: &str, input: PutAlertRule) -> Result<AlertRule> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("a rule's name is 1 to 80 characters"));
    }
    if input.expr.trim().is_empty() {
        return Err(Error::invalid(
            "expr is a PromQL query; every series it returns is an alert",
        ));
    }
    if !(0..=1440).contains(&input.for_minutes) {
        return Err(Error::invalid("for_minutes is 0 to 1440"));
    }
    let kind: Option<String> =
        sqlx::query_scalar("SELECT kind FROM ops.alert_rules WHERE name = $1")
            .bind(name)
            .fetch_optional(&s.db)
            .await?;
    if kind.as_deref() == Some("device") {
        return Err(Error::conflict(
            "a device rule has that name; change it under Watch → Rules",
        ));
    }
    metrics::instant(s, input.expr.trim()).await?;
    let row: RuleRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO ops.alert_rules
            (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (name) DO UPDATE SET
            description = $2, expr = $3, for_minutes = $4, severity = $5, summary = $6,
            notify_ops = $7, notify_webhook = $8, enabled = $9, problem = NULL, updated_at = now()
         RETURNING {RULE_COLS}"
    )))
    .bind(name)
    .bind(input.description.trim())
    .bind(input.expr.trim())
    .bind(input.for_minutes)
    .bind(severity_str(input.severity))
    .bind(input.summary.trim())
    .bind(input.notify_ops)
    .bind(input.notify_webhook)
    .bind(input.enabled)
    .fetch_one(&s.db)
    .await?;
    if !input.enabled {
        // Turning a rule off ends its alerts quietly.
        sqlx::query(
            "UPDATE ops.alerts SET state = 'resolved', resolved_at = now()
              WHERE rule_id = $1 AND state <> 'resolved'",
        )
        .bind(row.0)
        .execute(&s.db)
        .await?;
    }
    Ok(rule(row))
}

pub async fn delete_rule(s: &OpsState, name: &str) -> Result<()> {
    let builtin: Option<bool> = sqlx::query_scalar(
        "SELECT builtin FROM ops.alert_rules WHERE name = $1 AND kind = 'metrics'",
    )
    .bind(name)
    .fetch_optional(&s.db)
    .await?;
    match builtin {
        None => Err(Error::not_found("no such alert rule")),
        Some(true) => Err(Error::conflict(
            "rules that ship with Floor can't be deleted; turn it off instead",
        )),
        Some(false) => {
            sqlx::query("DELETE FROM ops.alert_rules WHERE name = $1")
                .bind(name)
                .execute(&s.db)
                .await?;
            Ok(())
        }
    }
}

/// `{{device}} is offline` with the series' labels; `{{value}}` and `{{value_pct}}` too.
pub fn render(template: &str, labels: &BTreeMap<String, String>, value: Option<f64>) -> String {
    let mut out = template.to_owned();
    if let Some(v) = value {
        out = out.replace("{{value_pct}}", &format!("{:.0}%", v * 100.0));
        out = out.replace("{{value}}", &short(v));
    }
    for (k, v) in labels {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// 3 significant digits, without a trailing `.0`.
fn short(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let a = v.abs();
    let s = if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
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

fn fingerprint(labels: &BTreeMap<String, String>) -> String {
    serde_json::to_string(labels).unwrap_or_default()
}

type AlertRow = (
    Uuid,
    String,
    String,
    String,
    serde_json::Value,
    Option<f64>,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
    Option<String>,
    Option<OffsetDateTime>,
);

const ALERT_SELECT: &str = "SELECT a.id, r.name, r.severity, r.summary, a.labels, a.value, a.state,
        a.started_at, a.fired_at, a.resolved_at, a.acknowledged_by, a.silenced_until
   FROM ops.alerts a JOIN ops.alert_rules r ON r.id = a.rule_id";

fn alert(r: AlertRow) -> Alert {
    let labels: BTreeMap<String, String> = serde_json::from_value(r.4).unwrap_or_default();
    let summary = if r.3.is_empty() {
        r.1.clone()
    } else {
        render(&r.3, &labels, r.5)
    };
    Alert {
        id: r.0,
        rule: r.1,
        severity: severity(&r.2),
        summary,
        labels,
        value: r.5,
        state: match r.6.as_str() {
            "pending" => AlertState::Pending,
            "firing" => AlertState::Firing,
            _ => AlertState::Resolved,
        },
        started_at: r.7,
        fired_at: r.8,
        resolved_at: r.9,
        acknowledged_by: r.10,
        silenced_until: r.11,
    }
}

fn recipients(s: &OpsState) -> Vec<String> {
    let a = &s.config.alerts;
    let mut out: Vec<String> = a.sms_to.iter().map(|n| format!("SMS {n}")).collect();
    out.extend(a.email_to.iter().map(|e| {
        if a.email_critical_only {
            format!("email {e} (critical only)")
        } else {
            format!("email {e}")
        }
    }));
    out
}

/// Every alert, or one project's (its `project` label).
pub async fn overview(s: &OpsState, project: Option<&str>) -> Result<AlertsOverview> {
    let active: Vec<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ALERT_SELECT} WHERE a.state <> 'resolved'
            AND ($1::text IS NULL OR a.labels->>'project' = $1)
          ORDER BY a.state = 'firing' DESC, r.severity = 'critical' DESC, a.started_at"
    )))
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let resolved = "a.state = 'resolved' AND a.resolved_at > now() - interval '24 hours'
            AND a.fired_at IS NOT NULL
            AND ($1::text IS NULL OR a.labels->>'project' = $1)";
    let recent: Vec<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ALERT_SELECT} WHERE {resolved} ORDER BY a.resolved_at DESC LIMIT 50"
    )))
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let recent_total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM ops.alerts a WHERE {resolved}"
    )))
    .bind(project)
    .fetch_one(&s.db)
    .await?;
    Ok(AlertsOverview {
        active: active.into_iter().map(alert).collect(),
        recent: recent.into_iter().map(alert).collect(),
        recent_total,
        rules: rules(s).await?,
        recipients: recipients(s),
        notify_project: s.config.alerts.project.clone(),
        metrics_ok: s.metrics_ok.load(Ordering::Relaxed),
    })
}

pub async fn acknowledge(s: &OpsState, id: Uuid, by: &str) -> Result<Alert> {
    let n = sqlx::query(
        "UPDATE ops.alerts SET acknowledged_by = $2, acknowledged_at = now()
          WHERE id = $1 AND state <> 'resolved'",
    )
    .bind(id)
    .bind(by)
    .execute(&s.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(Error::not_found("no open alert with that id"));
    }
    get(s, id).await
}

pub async fn silence(s: &OpsState, id: Uuid, minutes: i64) -> Result<Alert> {
    if !(1..=10_080).contains(&minutes) {
        return Err(Error::invalid("silence for 1 to 10080 minutes"));
    }
    let n = sqlx::query(
        "UPDATE ops.alerts SET silenced_until = now() + make_interval(mins => $2)
          WHERE id = $1 AND state <> 'resolved'",
    )
    .bind(id)
    .bind(minutes as i32)
    .execute(&s.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(Error::not_found("no open alert with that id"));
    }
    get(s, id).await
}

/// An alert about project `slug` (its `project` label): another project's, or Floor's own, is
/// "not found" to that project's team.
pub async fn of_project(s: &OpsState, id: Uuid, slug: &str) -> Result<Alert> {
    let a = get(s, id).await?;
    if a.labels.get("project").map(String::as_str) != Some(slug) {
        return Err(Error::not_found("no such alert"));
    }
    Ok(a)
}

async fn get(s: &OpsState, id: Uuid) -> Result<Alert> {
    let row: AlertRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ALERT_SELECT} WHERE a.id = $1"
    )))
    .bind(id)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such alert"))?;
    Ok(alert(row))
}

pub fn spawn(s: OpsState) {
    let every = if s.config.alerts.every.is_zero() {
        Duration::from_secs(30)
    } else {
        s.config.alerts.every
    };
    tokio::spawn(async move {
        // Let floord's first samples be written before judging anything.
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            if let Err(e) = evaluate(&s).await {
                tracing::warn!(error = %e, "evaluating alert rules failed");
            }
            tokio::time::sleep(every).await;
        }
    });
}

/// One pass over every enabled rule.
pub async fn evaluate(s: &OpsState) -> Result<()> {
    let enabled: Vec<AlertRule> = rules(s).await?.into_iter().filter(|r| r.enabled).collect();
    let mut reachable = true;
    for r in enabled {
        match metrics::samples(s, &r.expr).await {
            Ok(samples) => {
                if r.problem.is_some() {
                    set_problem(s, r.id, None).await?;
                }
                apply(s, &r, samples).await?;
            }
            Err(Error::Invalid(msg)) => set_problem(s, r.id, Some(&msg)).await?,
            // Metrics unreadable (the database busy or down): change nothing, so no false
            // resolves or fires.
            Err(e) => {
                reachable = false;
                tracing::warn!(rule = %r.name, error = %e, "alert rule not evaluated");
            }
        }
    }
    s.metrics_ok.store(reachable, Ordering::Relaxed);
    Ok(())
}

async fn set_problem(s: &OpsState, id: Uuid, problem: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE ops.alert_rules SET problem = $2 WHERE id = $1")
        .bind(id)
        .bind(problem)
        .execute(&s.db)
        .await?;
    Ok(())
}

type OpenRow = (
    Uuid,
    String,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    OffsetDateTime,
);

/// A firing series must be missing this long before its alert resolves, so a flapping series
/// doesn't fire and resolve on every pass.
const RESOLVE_AFTER: time::Duration = time::Duration::minutes(2);
/// Ops messages per rule at most this often; what changes in between goes in the next one.
const MESSAGE_EVERY: Duration = Duration::from_secs(600);
/// Series named in one message; the rest are counted.
const LISTED: usize = 10;

/// What a rule has to tell the ops recipients that hasn't gone out yet.
#[derive(Default)]
struct Outbox {
    last: Option<std::time::Instant>,
    fired: Vec<String>,
    resolved: Vec<String>,
}

static OUTBOX: std::sync::LazyLock<std::sync::Mutex<HashMap<Uuid, Outbox>>> =
    std::sync::LazyLock::new(Default::default);

async fn apply(s: &OpsState, r: &AlertRule, samples: Vec<Sample>) -> Result<()> {
    let now = OffsetDateTime::now_utc();
    let open: Vec<OpenRow> = sqlx::query_as(
        "SELECT id, fingerprint, state, started_at, silenced_until, last_seen_at FROM ops.alerts
          WHERE rule_id = $1 AND state <> 'resolved'",
    )
    .bind(r.id)
    .fetch_all(&s.db)
    .await?;
    let silenced = |until: &Option<OffsetDateTime>| until.is_some_and(|t| t > now);
    let (mut fired, mut resolved) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    for sample in samples {
        let mut labels = sample.labels;
        labels.remove("__name__");
        let fp = fingerprint(&labels);
        seen.insert(fp.clone());
        let value = sample.value.is_finite().then_some(sample.value);
        let existing = open.iter().find(|o| o.1 == fp);
        let due = |started: OffsetDateTime| {
            now - started >= time::Duration::minutes(i64::from(r.for_minutes))
        };
        match existing {
            Some((id, _, state, started, until, _)) => {
                let fire = state == "pending" && due(*started);
                sqlx::query(
                    "UPDATE ops.alerts SET last_seen_at = $2, value = $3,
                            state = CASE WHEN $4 THEN 'firing' ELSE state END,
                            fired_at = CASE WHEN $4 THEN $2 ELSE fired_at END
                      WHERE id = $1",
                )
                .bind(id)
                .bind(now)
                .bind(value)
                .bind(fire)
                .execute(&s.db)
                .await?;
                if fire {
                    webhook(s, r, *id, &labels, value, true).await;
                    if !silenced(until) {
                        fired.push(summary(r, &labels, value));
                    }
                }
            }
            None => {
                let id = Uuid::now_v7();
                let fire = r.for_minutes == 0;
                sqlx::query(
                    "INSERT INTO ops.alerts
                        (id, rule_id, fingerprint, labels, value, state, started_at, fired_at, last_seen_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $7)",
                )
                .bind(id)
                .bind(r.id)
                .bind(&fp)
                .bind(serde_json::to_value(&labels).unwrap_or_default())
                .bind(value)
                .bind(if fire { "firing" } else { "pending" })
                .bind(now)
                .bind(fire.then_some(now))
                .execute(&s.db)
                .await?;
                if fire {
                    webhook(s, r, id, &labels, value, true).await;
                    fired.push(summary(r, &labels, value));
                }
            }
        }
    }
    for (id, fp, state, _, until, last_seen) in &open {
        if seen.contains(fp) {
            continue;
        }
        let firing = state == "firing";
        // A pending series that stops matching just goes; a firing one waits a while.
        if firing && now - *last_seen < RESOLVE_AFTER {
            continue;
        }
        sqlx::query("UPDATE ops.alerts SET state = 'resolved', resolved_at = $2 WHERE id = $1")
            .bind(id)
            .bind(now)
            .execute(&s.db)
            .await?;
        if firing {
            let labels: BTreeMap<String, String> = serde_json::from_str(fp).unwrap_or_default();
            webhook(s, r, *id, &labels, None, false).await;
            if !silenced(until) {
                resolved.push(summary(r, &labels, None));
            }
        }
    }
    message_ops(s, r, fired, resolved).await;
    Ok(())
}

fn summary(r: &AlertRule, labels: &BTreeMap<String, String>, value: Option<f64>) -> String {
    if r.summary.is_empty() {
        r.name.clone()
    } else {
        render(&r.summary, labels, value)
    }
}

/// Tell the project the alert is about, per series, by webhook.
async fn webhook(
    s: &OpsState,
    r: &AlertRule,
    id: Uuid,
    labels: &BTreeMap<String, String>,
    value: Option<f64>,
    fired: bool,
) {
    let summary = summary(r, labels, value);
    tracing::info!(rule = %r.name, %summary, fired, "alert {}", if fired { "fired" } else { "resolved" });
    if r.notify_webhook
        && let (Some(w), Some(project)) = (&s.webhooks, labels.get("project"))
    {
        w.emit(
            project,
            if fired {
                "alert.fired"
            } else {
                "alert.resolved"
            },
            serde_json::json!({
                "id": id, "rule": r.name, "severity": severity_str(r.severity),
                "summary": summary, "labels": labels, "value": value,
            }),
        )
        .await;
    }
}

/// The text of one ops message for a rule: what fired and what resolved, the first few by name.
fn ops_text(r: &AlertRule, fired: &[String], resolved: &[String]) -> String {
    let list = |items: &[String]| {
        let mut out: Vec<String> = items
            .iter()
            .take(LISTED)
            .map(|i| format!("- {i}"))
            .collect();
        if items.len() > LISTED {
            out.push(format!("…and {} more", items.len() - LISTED));
        }
        out.join("\n")
    };
    let level = if r.severity == AlertSeverity::Critical {
        "Critical"
    } else {
        "Warning"
    };
    let mut parts = Vec::new();
    match fired {
        [] => {}
        [one] => parts.push(format!("[{level}] {}: {one}", r.name)),
        many => parts.push(format!(
            "[{level}] {}: {} firing\n{}",
            r.name,
            many.len(),
            list(many)
        )),
    }
    match resolved {
        [] => {}
        [one] => parts.push(format!("[Resolved] {}: {one}", r.name)),
        many => parts.push(format!(
            "[Resolved] {}: {} resolved\n{}",
            r.name,
            many.len(),
            list(many)
        )),
    }
    parts.join("\n\n")
}

/// Message the ops recipients about a rule: one message for everything that changed, and at
/// most one per rule every 10 minutes (a power cut is one message, not one per light).
async fn message_ops(s: &OpsState, r: &AlertRule, fired: Vec<String>, resolved: Vec<String>) {
    let (Some(notify), Some(project)) = (&s.notify, &s.config.alerts.project) else {
        return;
    };
    if !r.notify_ops {
        return;
    }
    let (fired, resolved) = {
        let mut boxes = OUTBOX.lock().expect("alert outbox lock");
        let b = boxes.entry(r.id).or_default();
        b.fired.extend(fired);
        b.resolved.extend(resolved);
        if (b.fired.is_empty() && b.resolved.is_empty())
            || b.last.is_some_and(|t| t.elapsed() < MESSAGE_EVERY)
        {
            return;
        }
        b.last = Some(std::time::Instant::now());
        (
            std::mem::take(&mut b.fired),
            std::mem::take(&mut b.resolved),
        )
    };
    let text = ops_text(r, &fired, &resolved);
    let critical = r.severity == AlertSeverity::Critical;
    let cfg = &s.config.alerts;
    let mut sends: Vec<(Channel, &String)> = cfg.sms_to.iter().map(|n| (Channel::Sms, n)).collect();
    if critical || !cfg.email_critical_only {
        sends.extend(cfg.email_to.iter().map(|e| (Channel::Email, e)));
    }
    let batch = Uuid::now_v7();
    for (channel, to) in sends {
        let msg = SendMessage {
            channel: Some(channel),
            to: to.clone(),
            from: None,
            template: None,
            lang: None,
            vars: serde_json::Map::new(),
            subject: (channel == Channel::Email)
                .then(|| text.lines().next().unwrap_or_default().to_owned()),
            text: Some(text.clone()),
            html: None,
            idempotency_key: Some(format!("alert-{}-{batch}-{to}", r.id)),
            data: None,
        };
        if let Err(e) = floor_notify::messages::send(notify, project, msg, "floord alerts").await {
            tracing::warn!(rule = %r.name, %to, error = %e, "sending an alert failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_fill_in_labels_and_values() {
        let labels = BTreeMap::from([("device".to_owned(), "SL-GW-0217".to_owned())]);
        assert_eq!(
            render("{{device}} offline", &labels, None),
            "SL-GW-0217 offline"
        );
        assert_eq!(
            render("p99 {{value}} s", &labels, Some(0.08412)),
            "p99 0.08 s"
        );
        assert_eq!(
            render("{{value_pct}} full", &labels, Some(0.834)),
            "83% full"
        );
        assert_eq!(render("{{value}} kbps", &labels, Some(180.0)), "180 kbps");
    }
}
