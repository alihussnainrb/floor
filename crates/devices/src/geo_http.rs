//! Routes for device positions, geofences and the project's map (operators and the project's
//! team), merged into the IoT router.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use floor::api::{
    Crossing, Geofence, GeofenceInput, MapSettings, ProjectMap, SetPosition, TrailPoint,
    TypePosition, TypePositionDetail,
};
use floor_core::Result;
use floor_identity::Principal;
use serde::Deserialize;

use crate::iot::IotState;

pub fn routes() -> Router<IotState> {
    Router::new()
        .route("/projects/{slug}/map", get(map))
        .route(
            "/projects/{slug}/map/settings",
            get(settings).put(put_settings),
        )
        .route(
            "/projects/{slug}/device-types/{kind}/position",
            get(type_position).put(put_type_position),
        )
        // `{hw}` is the device's id or hardware id, like the other device routes.
        .route(
            "/projects/{slug}/devices/{hw}/position",
            axum::routing::put(set_position).delete(clear_position),
        )
        .route("/projects/{slug}/devices/{hw}/trail", get(trail))
        .route(
            "/projects/{slug}/geofences",
            get(geofences).post(create_geofence),
        )
        .route("/projects/{slug}/geofences/crossings", get(crossings))
        .route(
            "/projects/{slug}/geofences/{name}",
            get(geofence).put(put_geofence).delete(delete_geofence),
        )
}

async fn map(State(s): State<IotState>, Path(slug): Path<String>) -> Result<Json<ProjectMap>> {
    Ok(Json(s.telemetry.geo().map(&slug).await?))
}

async fn settings(
    State(s): State<IotState>,
    Path(slug): Path<String>,
) -> Result<Json<MapSettings>> {
    Ok(Json(s.telemetry.geo().settings(&slug).await?))
}

async fn put_settings(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<MapSettings>,
) -> Result<Json<MapSettings>> {
    Ok(Json(
        s.telemetry
            .geo()
            .put_settings(&slug, body, &p.actor())
            .await?,
    ))
}

async fn type_position(
    State(s): State<IotState>,
    Path((slug, kind)): Path<(String, String)>,
) -> Result<Json<TypePositionDetail>> {
    Ok(Json(s.telemetry.geo().type_position(&slug, &kind).await?))
}

async fn put_type_position(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path((slug, kind)): Path<(String, String)>,
    Json(body): Json<TypePosition>,
) -> Result<Json<TypePositionDetail>> {
    Ok(Json(
        s.telemetry
            .geo()
            .put_type_position(&slug, &kind, body, &p.actor())
            .await?,
    ))
}

async fn set_position(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<SetPosition>,
) -> Result<StatusCode> {
    let sides = s
        .telemetry
        .geo()
        .set_position(&slug, &hw, body, &p.actor())
        .await?;
    s.telemetry.announce(sides);
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_position(
    State(s): State<IotState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<StatusCode> {
    s.telemetry.geo().clear_position(&slug, &hw).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TrailParams {
    hours: Option<i32>,
}

async fn trail(
    State(s): State<IotState>,
    Path((slug, hw)): Path<(String, String)>,
    Query(q): Query<TrailParams>,
) -> Result<Json<Vec<TrailPoint>>> {
    Ok(Json(
        s.telemetry
            .geo()
            .trail(&slug, &hw, q.hours.unwrap_or(2))
            .await?,
    ))
}

async fn geofences(
    State(s): State<IotState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Geofence>>> {
    Ok(Json(s.telemetry.geo().geofences(&slug).await?))
}

async fn geofence(
    State(s): State<IotState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<Geofence>> {
    Ok(Json(s.telemetry.geo().geofence(&slug, &name).await?))
}

async fn create_geofence(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<GeofenceInput>,
) -> Result<(StatusCode, Json<Geofence>)> {
    let g = s
        .telemetry
        .geo()
        .put_geofence(&slug, None, body, &p.actor())
        .await?;
    Ok((StatusCode::CREATED, Json(g)))
}

async fn put_geofence(
    State(s): State<IotState>,
    Extension(p): Extension<Principal>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<GeofenceInput>,
) -> Result<Json<Geofence>> {
    Ok(Json(
        s.telemetry
            .geo()
            .put_geofence(&slug, Some(&name), body, &p.actor())
            .await?,
    ))
}

async fn delete_geofence(
    State(s): State<IotState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    s.telemetry.geo().delete_geofence(&slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CrossingParams {
    geofence: Option<String>,
    limit: Option<i64>,
}

async fn crossings(
    State(s): State<IotState>,
    Path(slug): Path<String>,
    Query(q): Query<CrossingParams>,
) -> Result<Json<Vec<Crossing>>> {
    Ok(Json(
        s.telemetry
            .geo()
            .crossings(&slug, q.geofence.as_deref(), q.limit.unwrap_or(50))
            .await?,
    ))
}
