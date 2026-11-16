//! Devices routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    ClaimCode, ConnectionHistory, CreateClaimCodes, CreatedClaimCodes, Device, DeviceClaim,
    DeviceClaimResponse, DeviceToken, DeviceTokenRequest, UpdateDevice,
};
use floor_core::Result;
use floor_identity::{IdentityState, Principal};
use serde::Deserialize;
use uuid::Uuid;

use crate::{codes, presence, protocol, registry};

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: IdentityState) -> Router {
    Router::new()
        .route("/devices", get(list_devices))
        .route(
            "/devices/{id}",
            get(get_device).patch(update_device).delete(delete_device),
        )
        .route("/devices/{id}/approve", post(approve))
        .route("/devices/{id}/connection", get(connection))
        .route("/devices/{id}/revoke", post(revoke))
        .route(
            "/projects/{slug}/claim-codes",
            get(list_codes).post(create_codes),
        )
        .route("/projects/{slug}/claim-codes/{id}", delete(delete_code))
        .with_state(state)
}

/// What devices call, without an operator token.
pub fn device_router(state: IdentityState) -> Router {
    Router::new()
        .route("/devices/claim", post(claim))
        .route("/devices/token", post(token))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct ListParams {
    project: Option<String>,
    status: Option<String>,
}

async fn list_devices(
    State(s): State<IdentityState>,
    Query(q): Query<ListParams>,
) -> Result<Json<Vec<Device>>> {
    Ok(Json(
        registry::list(&s.db, q.project.as_deref(), q.status.as_deref()).await?,
    ))
}

async fn get_device(State(s): State<IdentityState>, Path(id): Path<Uuid>) -> Result<Json<Device>> {
    Ok(Json(registry::get(&s.db, id).await?))
}

async fn update_device(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateDevice>,
) -> Result<Json<Device>> {
    Ok(Json(registry::update(&s.db, id, body).await?))
}

async fn delete_device(State(s): State<IdentityState>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    registry::delete(&s.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
struct ApproveDevice {
    /// The key fingerprint the operator compared with the device.
    fingerprint: Option<String>,
}

async fn approve(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    body: Option<Json<Option<ApproveDevice>>>,
) -> Result<Json<Device>> {
    let fingerprint = body
        .as_ref()
        .and_then(|Json(b)| b.as_ref())
        .and_then(|b| b.fingerprint.as_deref());
    Ok(Json(
        registry::approve(&s.db, id, fingerprint, &p.actor()).await?,
    ))
}

async fn revoke(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> Result<Json<Device>> {
    Ok(Json(registry::revoke(&s.db, id, &p.actor()).await?))
}

async fn list_codes(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<ClaimCode>>> {
    Ok(Json(codes::list(&s.db, &slug).await?))
}

async fn create_codes(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateClaimCodes>,
) -> Result<(StatusCode, Json<CreatedClaimCodes>)> {
    Ok((
        StatusCode::CREATED,
        Json(codes::create(&s.db, &slug, body, &p.actor()).await?),
    ))
}

async fn delete_code(
    State(s): State<IdentityState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    codes::delete(&s.db, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn claim(
    State(s): State<IdentityState>,
    Json(body): Json<DeviceClaim>,
) -> Result<Json<DeviceClaimResponse>> {
    Ok(Json(protocol::claim(&s.db, body).await?))
}

async fn token(
    State(s): State<IdentityState>,
    Json(body): Json<DeviceTokenRequest>,
) -> Result<Json<DeviceToken>> {
    Ok(Json(protocol::token(&s, body).await?))
}

#[derive(Debug, Deserialize)]
struct HistoryParams {
    hours: Option<i64>,
}

/// Online and offline stretches, for the connection bar (default the last 24 hours).
async fn connection(
    State(s): State<IdentityState>,
    Path(id): Path<Uuid>,
    Query(q): Query<HistoryParams>,
) -> Result<Json<ConnectionHistory>> {
    Ok(Json(
        presence::history(&s.db, id, q.hours.unwrap_or(24)).await?,
    ))
}
