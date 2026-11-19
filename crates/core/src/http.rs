//! Admin API routes for projects and secrets, mounted by floord under `/v1`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use floor::api::{CreateEnvironment, CreateProject, Project, PutSecret, SecretInfo, UpdateProject};

use crate::error::Result;
use crate::{AuditNote, CoreState, projects, secrets};

pub fn router(state: CoreState) -> Router {
    Router::new()
        .route("/projects", get(list_projects).post(create_project))
        .route(
            "/projects/{slug}",
            get(get_project)
                .patch(update_project)
                .delete(delete_project),
        )
        .route(
            "/projects/{slug}/environments",
            axum::routing::post(create_environment),
        )
        .route("/projects/{slug}/secrets", get(list_secrets))
        .route(
            "/projects/{slug}/secrets/{name}",
            put(put_secret).delete(delete_secret),
        )
        .with_state(state)
}

async fn list_projects(State(s): State<CoreState>) -> Result<Json<Vec<Project>>> {
    Ok(Json(projects::list(&s.db).await?))
}

async fn create_project(
    State(s): State<CoreState>,
    Json(body): Json<CreateProject>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    let project = projects::create(&s.db, body).await?;
    let note = AuditNote::project(&project.slug);
    Ok((StatusCode::CREATED, Extension(note), Json(project)))
}

async fn create_environment(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
    Json(input): Json<CreateEnvironment>,
) -> Result<(StatusCode, Extension<AuditNote>, Json<Project>)> {
    let p = projects::create_environment(&s.db, &slug, input).await?;
    let note = AuditNote::target(&p.slug);
    Ok((StatusCode::CREATED, Extension(note), Json(p)))
}

async fn get_project(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<Json<Project>> {
    Ok(Json(projects::get(&s.db, &slug).await?))
}

async fn update_project(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
    Json(body): Json<UpdateProject>,
) -> Result<Json<Project>> {
    Ok(Json(projects::update(&s.db, &slug, body).await?))
}

async fn delete_project(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<StatusCode> {
    projects::delete(&s.db, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_secrets(
    State(s): State<CoreState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<SecretInfo>>> {
    Ok(Json(secrets::list(&s.db, &slug).await?))
}

async fn put_secret(
    State(s): State<CoreState>,
    Path((slug, name)): Path<(String, String)>,
    Json(body): Json<PutSecret>,
) -> Result<Json<SecretInfo>> {
    Ok(Json(
        secrets::put(&s.db, &s.secrets, &slug, &name, &body.value).await?,
    ))
}

async fn delete_secret(
    State(s): State<CoreState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    secrets::delete(&s.db, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
