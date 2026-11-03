//! Data routes, mounted by floord under `/v1`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor_api::{
    Cache, CacheServer, Connection, CreateDatabase, Database, DatabaseServer, UpdateDatabase,
};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::Deserialize;

use crate::{DataState, caches, databases};

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: DataState) -> Router {
    Router::new()
        .route("/databases", get(database_server))
        .route("/caches", get(cache_server))
        .route(
            "/projects/{slug}/database",
            get(get_database)
                .post(create_database)
                .patch(update_database)
                .delete(delete_database),
        )
        .route(
            "/projects/{slug}/database/rotate-password",
            post(rotate_database_password),
        )
        .route(
            "/projects/{slug}/cache",
            get(get_cache).post(create_cache).delete(delete_cache),
        )
        .route(
            "/projects/{slug}/cache/rotate-password",
            post(rotate_cache_password),
        )
        .with_state(state)
}

/// Routes a project's own backend may call too; floord wraps them in `require_project_caller`.
pub fn project_router(state: DataState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/database/connection",
            get(database_connection),
        )
        .route("/projects/{slug}/cache/connection", get(cache_connection))
        .with_state(state)
}

/// Deleting asks for the project slug again, so a stray request can't drop data.
#[derive(Debug, Deserialize)]
struct Confirm {
    confirm: Option<String>,
}

fn confirmed(slug: &str, c: &Confirm) -> Result<()> {
    if c.confirm.as_deref() == Some(slug) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "this deletes data; repeat the project slug as ?confirm={slug}"
        )))
    }
}

async fn database_server(State(s): State<DataState>) -> Result<Json<DatabaseServer>> {
    Ok(Json(databases::server(&s).await?))
}

async fn get_database(
    State(s): State<DataState>,
    Path(slug): Path<String>,
) -> Result<Json<Database>> {
    Ok(Json(databases::get(&s, &slug).await?))
}

async fn create_database(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<CreateDatabase>,
) -> Result<(StatusCode, Json<Database>)> {
    Ok((
        StatusCode::CREATED,
        Json(databases::create(&s, &slug, body, &p.actor()).await?),
    ))
}

async fn update_database(
    State(s): State<DataState>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateDatabase>,
) -> Result<Json<Database>> {
    Ok(Json(databases::update(&s, &slug, body).await?))
}

async fn delete_database(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Query(c): Query<Confirm>,
) -> Result<StatusCode> {
    confirmed(&slug, &c)?;
    databases::delete(&s, &slug, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_database_password(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    Ok(Json(
        databases::rotate_password(&s, &slug, &p.actor()).await?,
    ))
}

async fn database_connection(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    tracing::info!(project = %slug, actor = %p.actor(), "database connection revealed");
    Ok(Json(databases::reveal(&s, &slug).await?))
}

async fn cache_server(State(s): State<DataState>) -> Result<Json<CacheServer>> {
    Ok(Json(caches::server(&s).await?))
}

async fn get_cache(State(s): State<DataState>, Path(slug): Path<String>) -> Result<Json<Cache>> {
    Ok(Json(caches::get(&s, &slug).await?))
}

async fn create_cache(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<(StatusCode, Json<Cache>)> {
    Ok((
        StatusCode::CREATED,
        Json(caches::create(&s, &slug, &p.actor()).await?),
    ))
}

async fn delete_cache(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Query(c): Query<Confirm>,
) -> Result<StatusCode> {
    confirmed(&slug, &c)?;
    caches::delete(&s, &slug, &p.actor()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_cache_password(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    Ok(Json(caches::rotate_password(&s, &slug, &p.actor()).await?))
}

async fn cache_connection(
    State(s): State<DataState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Connection>> {
    tracing::info!(project = %slug, actor = %p.actor(), "cache connection revealed");
    Ok(Json(caches::reveal(&s, &slug).await?))
}
