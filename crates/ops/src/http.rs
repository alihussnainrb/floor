//! Ops routes, mounted by floord under `/v1`, for operators only.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{
    Alert, AlertRule, AlertsOverview, AuditEvent, LogHits, LogLine, PutAlertRule, SilenceAlert,
};
use floor_core::Result;
use floor_identity::Principal;
use uuid::Uuid;

use crate::audit::{self, AuditQuery};
use crate::logs::{self, LogQuery};
use crate::metrics::{self, InstantQuery, RangeQuery};
use crate::{OpsState, alerts};

pub fn operator_router(state: OpsState) -> Router {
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

async fn alert_silence(
    State(s): State<OpsState>,
    Path(id): Path<Uuid>,
    Json(body): Json<SilenceAlert>,
) -> Result<Json<Alert>> {
    Ok(Json(alerts::silence(&s, id, body.minutes).await?))
}
