//! Ops routes, mounted by floord under `/v1`, for operators only.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{
    Alert, AlertRule, AlertsOverview, AuditEvent, LogHits, LogLine, PutAlertRule, SilenceAlert,
};
use floor::api::{RuleChecked, RuleDetail, RuleInput, RuleSummary, RuleTest, RuleTestResult};
use floor_core::Result;
use floor_identity::Principal;
use uuid::Uuid;

use crate::audit::{self, AuditQuery};
use crate::logs::{self, LogQuery};
use crate::metrics::{self, InstantQuery, RangeQuery};
use crate::{OpsState, alerts, rules};
/// This Floor's own logs, metrics, alerts and audit log: super users only (`/v1/admin`).
pub fn admin_router(state: OpsState) -> Router {
    Router::new()
        .route("/audit", get(audit_list))
        .route("/audit/actors", get(audit_actors))
        .route("/logs", get(logs_query))
        .route("/logs/hits", get(logs_hits))
        .route("/metrics/query", get(metrics_instant))
        .route("/metrics/query_range", get(metrics_range))
        .route("/alerts", get(alerts_overview))
        .route("/alerts/rules/{name}", put(rule_put).delete(rule_delete))
        .route("/alerts/{id}/acknowledge", post(alert_ack))
        .route("/alerts/{id}/silence", post(alert_silence))
        .with_state(state)
}

pub fn operator_router(state: OpsState) -> Router {
    Router::new()
        // One project's logs and alerts, for its team: the project filter always applies.
        .route("/projects/{slug}/logs", get(project_logs))
        .route("/projects/{slug}/logs/hits", get(project_log_hits))
        .route("/projects/{slug}/alerts", get(project_alerts))
        .route(
            "/projects/{slug}/alerts/{id}/acknowledge",
            post(project_alert_ack),
        )
        .route(
            "/projects/{slug}/alerts/{id}/silence",
            post(project_alert_silence),
        )
        .route("/projects/{slug}/rules", get(device_rules))
        .route("/projects/{slug}/rules/check", post(device_rule_check))
        .route("/projects/{slug}/rules/test", post(device_rule_test))
        .route(
            "/projects/{slug}/rules/{name}",
            get(device_rule)
                .put(device_rule_put)
                .patch(device_rule_patch)
                .delete(device_rule_delete),
        )
        .route(
            "/projects/{slug}/rules/{name}/versions/{version}",
            get(device_rule_version),
        )
        .with_state(state)
}

async fn device_rules(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<RuleSummary>>> {
    Ok(Json(rules::list(&s, &slug).await?))
}

async fn device_rule(
    State(s): State<OpsState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<RuleDetail>> {
    Ok(Json(rules::get(&s, &slug, &name).await?))
}

async fn device_rule_check(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
    Json(body): Json<RuleInput>,
) -> Result<Json<RuleChecked>> {
    Ok(Json(rules::check(&s, &slug, &body).await?))
}

async fn device_rule_test(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
    Json(body): Json<RuleTest>,
) -> Result<Json<RuleTestResult>> {
    Ok(Json(rules::test(&s, &slug, body).await?))
}

async fn device_rule_put(
    State(s): State<OpsState>,
    Path((slug, name)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
    Json(body): Json<RuleInput>,
) -> Result<Json<RuleDetail>> {
    Ok(Json(
        rules::put(&s, &slug, &name, body, &who.actor()).await?,
    ))
}

#[derive(serde::Deserialize)]
struct RulePatch {
    enabled: bool,
}

/// Switch a rule on or off: a new version with only that changed.
async fn device_rule_patch(
    State(s): State<OpsState>,
    Path((slug, name)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
    Json(body): Json<RulePatch>,
) -> Result<Json<RuleDetail>> {
    let mut def = rules::get(&s, &slug, &name).await?.definition;
    def.enabled = body.enabled;
    let input = RuleInput {
        definition: Some(def),
        ..RuleInput::default()
    };
    Ok(Json(
        rules::put(&s, &slug, &name, input, &who.actor()).await?,
    ))
}

async fn device_rule_delete(
    State(s): State<OpsState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    rules::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Serialize)]
struct VersionSource {
    version: i32,
    source: String,
}

async fn device_rule_version(
    State(s): State<OpsState>,
    Path((slug, name, version)): Path<(String, String, i32)>,
) -> Result<Json<VersionSource>> {
    let source = rules::version_source(&s, &slug, &name, version).await?;
    Ok(Json(VersionSource { version, source }))
}

async fn audit_list(
    State(s): State<OpsState>,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Vec<AuditEvent>>> {
    Ok(Json(audit::list(&s.db, &q).await?))
}

async fn audit_actors(State(s): State<OpsState>) -> Result<Json<Vec<String>>> {
    Ok(Json(audit::actors(&s.db).await?))
}

async fn logs_query(
    State(s): State<OpsState>,
    Query(q): Query<LogQuery>,
) -> Result<Json<Vec<LogLine>>> {
    Ok(Json(logs::query(&s, &q).await?))
}

async fn logs_hits(State(s): State<OpsState>, Query(q): Query<LogQuery>) -> Result<Json<LogHits>> {
    Ok(Json(logs::hits(&s, &q).await?))
}

async fn project_logs(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
    Query(mut q): Query<LogQuery>,
) -> Result<Json<Vec<LogLine>>> {
    q.project = Some(slug);
    Ok(Json(logs::query(&s, &q).await?))
}

async fn project_log_hits(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
    Query(mut q): Query<LogQuery>,
) -> Result<Json<LogHits>> {
    q.project = Some(slug);
    Ok(Json(logs::hits(&s, &q).await?))
}

/// The alerts whose series carry this project, and the rules that can open one about it
/// (read-only here). The built-in rules that watch the server itself (its disk, its backups)
/// are Floor's own business, and so is who the ops messages go to: both are left out.
async fn project_alerts(
    State(s): State<OpsState>,
    Path(slug): Path<String>,
) -> Result<Json<AlertsOverview>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let mut o = alerts::overview(&s).await?;
    let theirs = |a: &Alert| a.labels.get("project") == Some(&slug);
    o.active.retain(theirs);
    o.recent.retain(theirs);
    o.rules
        .retain(|r| !r.builtin || r.summary.contains("{{project}}"));
    o.recipients.clear();
    o.notify_project = None;
    Ok(Json(o))
}

async fn metrics_instant(
    State(s): State<OpsState>,
    Query(q): Query<InstantQuery>,
) -> Result<Json<serde_json::Value>> {
    Ok(Json(metrics::instant(&s, &q.query).await?))
}

async fn metrics_range(
    State(s): State<OpsState>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<serde_json::Value>> {
    Ok(Json(metrics::range(&s, &q).await?))
}

async fn alerts_overview(State(s): State<OpsState>) -> Result<Json<AlertsOverview>> {
    Ok(Json(alerts::overview(&s).await?))
}

async fn rule_put(
    State(s): State<OpsState>,
    Path(name): Path<String>,
    Json(body): Json<PutAlertRule>,
) -> Result<Json<AlertRule>> {
    Ok(Json(alerts::put_rule(&s, &name, body).await?))
}

async fn rule_delete(State(s): State<OpsState>, Path(name): Path<String>) -> Result<StatusCode> {
    alerts::delete_rule(&s, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn alert_ack(
    State(s): State<OpsState>,
    Path(id): Path<Uuid>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Alert>> {
    Ok(Json(alerts::acknowledge(&s, id, &who.actor()).await?))
}

/// A project's team acknowledges its own alerts (the project route is what lets them in).
async fn project_alert_ack(
    State(s): State<OpsState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Alert>> {
    alerts::of_project(&s, id, &slug).await?;
    Ok(Json(alerts::acknowledge(&s, id, &who.actor()).await?))
}

async fn project_alert_silence(
    State(s): State<OpsState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<SilenceAlert>,
) -> Result<Json<Alert>> {
    alerts::of_project(&s, id, &slug).await?;
    Ok(Json(alerts::silence(&s, id, body.minutes).await?))
}

async fn alert_silence(
    State(s): State<OpsState>,
    Path(id): Path<Uuid>,
    Json(body): Json<SilenceAlert>,
) -> Result<Json<Alert>> {
    Ok(Json(alerts::silence(&s, id, body.minutes).await?))
}
