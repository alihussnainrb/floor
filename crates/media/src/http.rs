//! Media routes, mounted by floord under `/v1`. Project routes are open to the project's service
//! clients (a product's backend opens leases for its viewers).

use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    Camera, CreateCamera, CreateLease, MediaOverview, Recording, UpdateCamera, ViewerLease,
};
use floor_core::Result;
use floor_identity::Principal;
use serde::Deserialize;
use uuid::Uuid;

use crate::{MediaState, cameras, leases, recordings, snapshot};

pub fn operator_router(state: MediaState) -> Router {
    Router::new()
        .route("/media", get(overview))
        .route("/media/cameras", get(all_cameras))
        .route("/media/leases", get(all_leases))
        .with_state(state)
}

pub fn project_router(state: MediaState) -> Router {
    Router::new()
        .route("/projects/{slug}/media/cameras", get(list).post(create))
        .route(
            "/projects/{slug}/media/cameras/{name}",
            get(get_one).patch(update).delete(delete),
        )
        .route("/projects/{slug}/media/cameras/{name}/snapshot", get(snap))
        .route(
            "/projects/{slug}/media/cameras/{name}/recordings",
            get(recs),
        )
        .route(
            "/projects/{slug}/media/leases",
            get(leases_list).post(lease_create),
        )
        .route(
            "/projects/{slug}/media/leases/{id}",
            axum::routing::delete(lease_end),
        )
        .route(
            "/projects/{slug}/media/leases/{id}/renew",
            post(lease_renew),
        )
        .with_state(state)
}

async fn overview(State(s): State<MediaState>) -> Result<Json<MediaOverview>> {
    Ok(Json(cameras::overview(&s).await?))
}

async fn all_cameras(State(s): State<MediaState>) -> Result<Json<Vec<Camera>>> {
    Ok(Json(cameras::list(&s, None).await?))
}

async fn all_leases(State(s): State<MediaState>) -> Result<Json<Vec<ViewerLease>>> {
    Ok(Json(leases::list(&s, None).await?))
}

async fn list(State(s): State<MediaState>, Path(slug): Path<String>) -> Result<Json<Vec<Camera>>> {
    Ok(Json(cameras::list(&s, Some(&slug)).await?))
}

async fn create(
    State(s): State<MediaState>,
    Path(slug): Path<String>,
    Json(input): Json<CreateCamera>,
) -> Result<(StatusCode, Json<Camera>)> {
    Ok((
        StatusCode::CREATED,
        Json(cameras::create(&s, &slug, input).await?),
    ))
}

async fn get_one(
    State(s): State<MediaState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<Camera>> {
    Ok(Json(cameras::get(&s, &slug, &name).await?))
}

async fn update(
    State(s): State<MediaState>,
    Path((slug, name)): Path<(String, String)>,
    Json(input): Json<UpdateCamera>,
) -> Result<Json<Camera>> {
    Ok(Json(cameras::update(&s, &slug, &name, input).await?))
}

async fn delete(
    State(s): State<MediaState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    cameras::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct SnapParams {
    /// Seconds; a snapshot this fresh is served again (default 10).
    max_age: Option<u64>,
}

async fn snap(
    State(s): State<MediaState>,
    Path((slug, name)): Path<(String, String)>,
    Query(p): Query<SnapParams>,
) -> Result<impl IntoResponse> {
    let max_age = p
        .max_age
        .map(Duration::from_secs)
        .unwrap_or(snapshot::DEFAULT_MAX_AGE);
    let jpeg = snapshot::take(&s, &slug, &name, max_age).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        jpeg,
    ))
}

#[derive(Debug, Deserialize)]
struct RecParams {
    limit: Option<i64>,
}

async fn recs(
    State(s): State<MediaState>,
    Path((slug, name)): Path<(String, String)>,
    Query(p): Query<RecParams>,
) -> Result<Json<Vec<Recording>>> {
    Ok(Json(
        recordings::list(&s, &slug, &name, p.limit.unwrap_or(50)).await?,
    ))
}

async fn leases_list(
    State(s): State<MediaState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<ViewerLease>>> {
    Ok(Json(leases::list(&s, Some(&slug)).await?))
}

async fn lease_create(
    State(s): State<MediaState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(input): Json<CreateLease>,
) -> Result<(StatusCode, Json<ViewerLease>)> {
    Ok((
        StatusCode::CREATED,
        Json(leases::create(&s, &slug, input, &who.actor()).await?),
    ))
}

async fn lease_renew(
    State(s): State<MediaState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<ViewerLease>> {
    Ok(Json(leases::renew(&s, &slug, id).await?))
}

async fn lease_end(
    State(s): State<MediaState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    leases::end(&s, &slug, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
