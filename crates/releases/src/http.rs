//! Release routes, mounted by floord under `/v1`. Project routes are open to the project's
//! service clients so CI can upload and roll out.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use floor::api::{
    AddSigningKey, CreateRelease, CreatedRelease, DeviceUpdate, PauseRollout, Release,
    ReleaseDetail, Rollout, SigningKey, StartRollout,
};
use floor_core::Result;
use floor_identity::Principal;
use uuid::Uuid;

use crate::{ReleasesState, keys, releases, rollout};

pub fn operator_router(state: ReleasesState) -> Router {
    Router::new().route("/releases", get(all)).with_state(state)
}

pub fn project_router(state: ReleasesState) -> Router {
    Router::new()
        .route("/projects/{slug}/releases", get(list).post(create))
        .route("/projects/{slug}/releases/{id}", get(detail).delete(remove))
        .route("/projects/{slug}/releases/{id}/verify", post(verify))
        .route("/projects/{slug}/releases/{id}/rollout", post(start))
        .route("/projects/{slug}/releases/{id}/rollout/pause", post(pause))
        .route(
            "/projects/{slug}/releases/{id}/rollout/resume",
            post(resume),
        )
        .route("/projects/{slug}/releases/{id}/rollout/abort", post(abort))
        .route(
            "/projects/{slug}/releases/{id}/rollout/advance",
            post(advance),
        )
        .route("/projects/{slug}/devices/{hw}/updates", get(device_updates))
        .route(
            "/projects/{slug}/signing-keys",
            get(keys_list).post(keys_add),
        )
        .route("/projects/{slug}/signing-keys/{name}", delete(keys_revoke))
        .with_state(state)
}

async fn all(State(s): State<ReleasesState>) -> Result<Json<Vec<Release>>> {
    Ok(Json(releases::list(&s, None).await?))
}

async fn list(
    State(s): State<ReleasesState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Release>>> {
    floor_core::projects::id_for_slug(&s.db, &slug).await?;
    Ok(Json(releases::list(&s, Some(&slug)).await?))
}

async fn create(
    State(s): State<ReleasesState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(input): Json<CreateRelease>,
) -> Result<(StatusCode, Json<CreatedRelease>)> {
    Ok((
        StatusCode::CREATED,
        Json(releases::create(&s, &slug, input, &who.actor()).await?),
    ))
}

async fn detail(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<ReleaseDetail>> {
    Ok(Json(releases::detail(&s, &slug, id).await?))
}

async fn device_updates(
    State(s): State<ReleasesState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<Vec<DeviceUpdate>>> {
    Ok(Json(releases::for_device(&s, &slug, &hw).await?))
}

async fn remove(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    releases::delete(&s, &slug, id, &who.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn verify(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<Json<Release>> {
    Ok(Json(releases::verify(&s, &slug, id).await?))
}

async fn start(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    Json(input): Json<StartRollout>,
) -> Result<(StatusCode, Json<Rollout>)> {
    Ok((
        StatusCode::CREATED,
        Json(rollout::start(&s, &slug, id, input, &who.actor()).await?),
    ))
}

async fn pause(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
    Json(input): Json<PauseRollout>,
) -> Result<Json<Rollout>> {
    Ok(Json(
        rollout::pause(&s, &slug, id, &input.reason, &who.actor()).await?,
    ))
}

async fn resume(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Rollout>> {
    Ok(Json(rollout::resume(&s, &slug, id, &who.actor()).await?))
}

async fn abort(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Rollout>> {
    Ok(Json(rollout::abort(&s, &slug, id, &who.actor()).await?))
}

async fn advance(
    State(s): State<ReleasesState>,
    Path((slug, id)): Path<(String, Uuid)>,
    Extension(who): Extension<Principal>,
) -> Result<Json<Rollout>> {
    Ok(Json(rollout::advance(&s, &slug, id, &who.actor()).await?))
}

async fn keys_list(
    State(s): State<ReleasesState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<SigningKey>>> {
    Ok(Json(keys::list(&s.db, &slug).await?))
}

/// Signing keys decide what devices install: operators manage them, not CI's service client.
fn operator_only(who: &Principal) -> Result<()> {
    match who {
        Principal::AdminToken | Principal::Operator { .. } | Principal::Member { .. } => Ok(()),
        _ => Err(floor_core::Error::forbidden(
            "only an operator can change signing keys",
        )),
    }
}

async fn keys_add(
    State(s): State<ReleasesState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(input): Json<AddSigningKey>,
) -> Result<(StatusCode, Json<SigningKey>)> {
    operator_only(&who)?;
    Ok((
        StatusCode::CREATED,
        Json(keys::add(&s.db, &slug, input).await?),
    ))
}

async fn keys_revoke(
    State(s): State<ReleasesState>,
    Path((slug, name)): Path<(String, String)>,
    Extension(who): Extension<Principal>,
) -> Result<StatusCode> {
    operator_only(&who)?;
    keys::revoke(&s.db, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
