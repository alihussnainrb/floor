//! Routes for device types and telemetry, mounted by floord under `/v1` for operators.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    DeviceType, DeviceTypeDetail, PublishType, TelemetryCatalog, TelemetryQuery, TelemetryResult,
    TelemetryRetention, TypeCheck,
};
use floor_core::Result;
use floor_identity::Principal;
use sqlx::PgPool;

use crate::telemetry::Telemetry;
use crate::{query, telemetry, types};

#[derive(Clone)]
pub struct IotState {
    pub db: PgPool,
    pub telemetry: Telemetry,
}

pub fn operator_router(state: IotState) -> Router {
    Router::new()
        .route("/projects/{slug}/device-types", get(list_types))
        .route(
            "/projects/{slug}/device-types/{kind}",
            get(get_type).put(publish_type).delete(delete_type),
        )
        .route(
            "/projects/{slug}/device-types/{kind}/check",
            post(check_type),
        )
        .route(
            "/projects/{slug}/device-types/{kind}/versions/{version}",
            get(type_source),
        )
        .route("/projects/{slug}/telemetry/catalog", get(catalog))
        .route("/projects/{slug}/telemetry/query", post(run_query))
        .route(
            "/projects/{slug}/telemetry/retention",
            get(get_retention).put(put_retention),
        )
        .merge(crate::geo_http::routes())
        .with_state(state)
}

async fn list_types(
    State(s): State<IotState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<DeviceType>>> {
    Ok(Json(types::list(&s.db, &slug).await?))
}

async fn get_type(
    State(s): State<IotState>,
    Path((slug, kind)): Path<(String, String)>,
) -> Result<Json<DeviceTypeDetail>> {
    Ok(Json(types::get(&s.db, &slug, &kind).await?))
}

async fn check_type(
    State(s): State<IotState>,
    Path((slug, kind)): Path<(String, String)>,
    Json(body): Json<PublishType>,
) -> Result<Json<TypeCheck>> {
    Ok(Json(types::check(&s.db, &slug, &kind, &body.source).await?))
}

async fn publish_type(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path((slug, kind)): Path<(String, String)>,
    Json(body): Json<PublishType>,
) -> Result<Json<DeviceTypeDetail>> {
    let out = types::publish(&s.db, &slug, &kind, &body.source, &p.actor()).await?;
    s.telemetry.forget_types();
    Ok(Json(out))
}

async fn delete_type(
    State(s): State<IotState>,
    Path((slug, kind)): Path<(String, String)>,
) -> Result<StatusCode> {
    types::delete(&s.db, &slug, &kind).await?;
    s.telemetry.forget_types();
    Ok(StatusCode::NO_CONTENT)
}

async fn type_source(
    State(s): State<IotState>,
    Path((slug, kind, version)): Path<(String, String, i32)>,
) -> Result<Json<PublishType>> {
    Ok(Json(PublishType {
        source: types::source(&s.db, &slug, &kind, version).await?,
    }))
}

async fn catalog(
    State(s): State<IotState>,
    Path(slug): Path<String>,
) -> Result<Json<TelemetryCatalog>> {
    Ok(Json(query::catalog(&s.db, &slug).await?))
}

async fn run_query(
    State(s): State<IotState>,
    Path(slug): Path<String>,
    Json(q): Json<TelemetryQuery>,
) -> Result<Json<TelemetryResult>> {
    Ok(Json(query::run(&s.db, &slug, q).await?))
}

async fn get_retention(
    State(s): State<IotState>,
    Path(slug): Path<String>,
) -> Result<Json<TelemetryRetention>> {
    Ok(Json(telemetry::retention(&s.db, &slug).await?))
}

async fn put_retention(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<TelemetryRetention>,
) -> Result<Json<TelemetryRetention>> {
    Ok(Json(
        telemetry::set_retention(&s.db, &slug, body, &p.actor()).await?,
    ))
}
