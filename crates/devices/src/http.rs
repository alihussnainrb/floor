//! Devices routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Extension, Json, Router};
use floor::api::{
    AdmitDevice, CertificateAuthority, ClaimCode, ConnectionHistory, CreateCertificateAuthority,
    CreateClaimCodes, CreateEnrollmentGroup, CreatedClaimCodes, Device, DeviceClaim,
    DeviceClaimResponse, DeviceToken, DeviceTokenRequest, EnrollmentEvent, EnrollmentGroup,
    QuarantinedDevice, RejectDevice, UpdateCertificateAuthority, UpdateDevice,
    UpdateEnrollmentGroup,
};
use floor_core::{ProjectAddress, Result};
use floor_identity::{IdentityState, Principal};
use serde::Deserialize;
use uuid::Uuid;

use crate::list::{self, DeviceQuery};
use crate::{codes, presence, protocol, provisioning, registry};

/// Every project's devices: super users only (`/v1/admin`).
pub fn admin_router(state: IdentityState) -> Router {
    Router::new()
        .route("/devices", get(list_devices))
        .route(
            "/devices/{id}",
            get(get_device).patch(update_device).delete(delete_device),
        )
        .route("/devices/{id}/approve", post(approve))
        .route("/devices/{id}/connection", get(connection))
        .route("/devices/{id}/revoke", post(revoke))
        .route("/devices/{id}/admit", post(admit))
        .route("/devices/{id}/reject", post(reject))
        .with_state(state)
}

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: IdentityState) -> Router {
    Router::new()
        // The same, for one project: what its team's console and CLI use. `{hw}` is the device's
        // hardware id (as in realtime's routes) or its Floor id; each handler answers 404 for a
        // device of another project.
        .route("/projects/{slug}/devices", get(project_devices))
        .route("/projects/{slug}/fleet/online", get(fleet_online))
        .route("/projects/{slug}/fleet/counts", get(fleet_counts))
        .route(
            "/projects/{slug}/devices/{hw}",
            get(project_get)
                .patch(project_update)
                .delete(project_delete),
        )
        .route(
            "/projects/{slug}/devices/{hw}/approve",
            post(project_approve),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connection",
            get(project_connection),
        )
        .route(
            "/projects/{slug}/devices/{hw}/neighbors",
            get(project_neighbors),
        )
        .route("/projects/{slug}/devices/{hw}/revoke", post(project_revoke))
        .route("/projects/{slug}/devices/{hw}/admit", post(project_admit))
        .route("/projects/{slug}/devices/{hw}/reject", post(project_reject))
        .route(
            "/projects/{slug}/claim-codes",
            get(list_codes).post(create_codes),
        )
        .route("/projects/{slug}/claim-codes/{id}", delete(delete_code))
        .route("/projects/{slug}/quarantine", get(quarantine))
        .route("/projects/{slug}/enrollments", get(enrollments))
        .route(
            "/projects/{slug}/certificate-authorities",
            get(list_cas).post(create_ca),
        )
        .route(
            "/projects/{slug}/certificate-authorities/{id}",
            patch(update_ca).delete(delete_ca),
        )
        .route(
            "/projects/{slug}/enrollment-groups",
            get(list_groups).post(create_group),
        )
        .route(
            "/projects/{slug}/enrollment-groups/{id}",
            patch(update_group).delete(delete_group),
        )
        .with_state(state)
}

/// What devices call, without an operator token.
pub fn device_router(state: IdentityState) -> Router {
    Router::new()
        .route("/devices/claim", post(claim))
        .route("/devices/token", post(token))
        .with_state(state)
}

/// With `limit` or `cursor`, a page and where the next one starts. Without, every device as a
/// plain list: what this answered before there were pages, for the CLIs and apps from then.
async fn answer(s: &IdentityState, q: &DeviceQuery) -> Result<Response> {
    if q.paged() {
        return Ok(Json(list::page(&s.db, q).await?).into_response());
    }
    Ok(Json(list::all(&s.db, q).await?).into_response())
}

async fn list_devices(
    State(s): State<IdentityState>,
    Query(q): Query<DeviceQuery>,
) -> Result<Response> {
    answer(&s, &q).await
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

// ---- One project's devices ------------------------------------------------------------------

async fn project_devices(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Query(q): Query<DeviceQuery>,
) -> Result<Response> {
    let project = Some(slug);
    answer(&s, &DeviceQuery { project, ..q }).await
}

/// How many devices match the list's filters, without the devices.
async fn fleet_counts(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Query(q): Query<DeviceQuery>,
) -> Result<Json<floor::api::FleetCounts>> {
    let project = Some(slug);
    Ok(Json(
        list::counts(&s.db, &DeviceQuery { project, ..q }).await?,
    ))
}

/// The devices before and after this one in the console's list; `null` while it waits to join.
async fn project_neighbors(
    State(s): State<IdentityState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<Option<floor::api::DeviceNeighbors>>> {
    let project = floor_core::projects::id_for_slug(&s.db, &slug).await?;
    let id = owned(&s, &slug, &hw).await?;
    Ok(Json(list::neighbors(&s.db, project, id).await?))
}

/// How many devices were online over the last `hours` (default 24), for the project's home.
async fn fleet_online(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Query(q): Query<HistoryParams>,
) -> Result<Json<floor::api::FleetOnline>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(
        presence::fleet_online(&s.db, &slug, q.hours.unwrap_or(24)).await?,
    ))
}

/// `slug`'s device named `hw`, by its id or its hardware id: another project's answers like one
/// that doesn't exist.
async fn owned(s: &IdentityState, slug: &str, hw: &str) -> Result<Uuid> {
    registry::id_in_project(&s.db, slug, hw).await
}

async fn project_get(
    State(s): State<IdentityState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<Device>> {
    let id = owned(&s, &slug, &hw).await?;
    Ok(Json(registry::get(&s.db, id).await?))
}

async fn project_update(
    State(s): State<IdentityState>,
    Path((slug, hw)): Path<(String, String)>,
    body: Json<UpdateDevice>,
) -> Result<Json<Device>> {
    update_device(State(s.clone()), Path(owned(&s, &slug, &hw).await?), body).await
}

async fn project_delete(
    State(s): State<IdentityState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<StatusCode> {
    delete_device(State(s.clone()), Path(owned(&s, &slug, &hw).await?)).await
}

async fn project_approve(
    State(s): State<IdentityState>,
    p: Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    body: Option<Json<Option<ApproveDevice>>>,
) -> Result<Json<Device>> {
    approve(
        State(s.clone()),
        p,
        Path(owned(&s, &slug, &hw).await?),
        body,
    )
    .await
}

async fn project_revoke(
    State(s): State<IdentityState>,
    p: Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<Device>> {
    revoke(State(s.clone()), p, Path(owned(&s, &slug, &hw).await?)).await
}

async fn project_connection(
    State(s): State<IdentityState>,
    Path((slug, hw)): Path<(String, String)>,
    q: Query<HistoryParams>,
) -> Result<Json<ConnectionHistory>> {
    connection(State(s.clone()), Path(owned(&s, &slug, &hw).await?), q).await
}

async fn project_admit(
    State(s): State<IdentityState>,
    p: Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    body: Option<Json<Option<AdmitDevice>>>,
) -> Result<Json<Device>> {
    admit(
        State(s.clone()),
        p,
        Path(owned(&s, &slug, &hw).await?),
        body,
    )
    .await
}

async fn project_reject(
    State(s): State<IdentityState>,
    p: Extension<Principal>,
    Path((slug, hw)): Path<(String, String)>,
    body: Option<Json<Option<RejectDevice>>>,
) -> Result<Json<Device>> {
    reject(
        State(s.clone()),
        p,
        Path(owned(&s, &slug, &hw).await?),
        body,
    )
    .await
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
    at: Option<Extension<ProjectAddress>>,
    Json(body): Json<DeviceClaim>,
) -> Result<Json<DeviceClaimResponse>> {
    if let Some(Extension(at)) = at
        && at.project != body.project
    {
        return Err(floor_core::Error::invalid(format!(
            "{} is another project's address; claim at {:?}'s own",
            at.hostname, body.project
        )));
    }
    Ok(Json(protocol::claim(&s.db, body).await?))
}

async fn token(
    State(s): State<IdentityState>,
    at: Option<Extension<ProjectAddress>>,
    Json(body): Json<DeviceTokenRequest>,
) -> Result<Json<DeviceToken>> {
    Ok(Json(match at {
        Some(Extension(at)) => protocol::token_at(&s, body, &at).await?,
        None => protocol::token(&s, body).await?,
    }))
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

// ---- Provisioning ---------------------------------------------------------------------------

async fn admit(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    body: Option<Json<Option<AdmitDevice>>>,
) -> Result<Json<Device>> {
    let input = body.and_then(|Json(b)| b).unwrap_or_default();
    Ok(Json(
        provisioning::admit_device(&s.db, id, input, &p.actor()).await?,
    ))
}

async fn reject(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    body: Option<Json<Option<RejectDevice>>>,
) -> Result<Json<Device>> {
    let input = body.and_then(|Json(b)| b).unwrap_or_default();
    Ok(Json(
        provisioning::reject_device(&s.db, id, input, &p.actor()).await?,
    ))
}

async fn quarantine(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<QuarantinedDevice>>> {
    Ok(Json(provisioning::quarantine(&s.db, &slug).await?))
}

#[derive(Debug, Deserialize)]
struct EventParams {
    limit: Option<i64>,
}

async fn enrollments(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
    Query(q): Query<EventParams>,
) -> Result<Json<Vec<EnrollmentEvent>>> {
    Ok(Json(
        provisioning::events(&s.db, &slug, q.limit.unwrap_or(50)).await?,
    ))
}

async fn list_cas(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<CertificateAuthority>>> {
    Ok(Json(provisioning::list_cas(&s.db, &slug).await?))
}

async fn create_ca(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateCertificateAuthority>,
) -> Result<(StatusCode, Json<CertificateAuthority>)> {
    Ok((
        StatusCode::CREATED,
        Json(provisioning::create_ca(&s.db, &slug, body, &p.actor()).await?),
    ))
}

async fn update_ca(
    State(s): State<IdentityState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<UpdateCertificateAuthority>,
) -> Result<Json<CertificateAuthority>> {
    Ok(Json(provisioning::update_ca(&s.db, &slug, id, body).await?))
}

async fn delete_ca(
    State(s): State<IdentityState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    provisioning::delete_ca(&s.db, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_groups(
    State(s): State<IdentityState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<EnrollmentGroup>>> {
    Ok(Json(provisioning::list_groups(&s.db, &slug).await?))
}

async fn create_group(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateEnrollmentGroup>,
) -> Result<(StatusCode, Json<EnrollmentGroup>)> {
    Ok((
        StatusCode::CREATED,
        Json(provisioning::create_group(&s.db, &slug, body, &p.actor()).await?),
    ))
}

async fn update_group(
    State(s): State<IdentityState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<UpdateEnrollmentGroup>,
) -> Result<Json<EnrollmentGroup>> {
    Ok(Json(
        provisioning::update_group(&s.db, &slug, id, body).await?,
    ))
}

async fn delete_group(
    State(s): State<IdentityState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    provisioning::delete_group(&s.db, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
