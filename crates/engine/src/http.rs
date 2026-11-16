//! The engine's API, for operators: what's connected, and link tokens for backends run by hand
//! (`floor dev`, tests). Deployed backends get theirs from their deployment.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::{EngineState, ProjectBackends};

pub fn operator_router(state: EngineState) -> Router {
    Router::new()
        .route("/projects/{slug}/backends", get(list))
        .route("/projects/{slug}/backends/tokens", post(token))
        .with_state(state)
}

async fn list(
    State(s): State<EngineState>,
    Path(slug): Path<String>,
) -> Result<Json<ProjectBackends>> {
    floor_core::projects::id_for_slug(s.db(), &slug).await?;
    Ok(Json(s.status(&slug)))
}

#[derive(Deserialize)]
struct TokenInput {
    /// The deployment the backend runs, when it's one.
    #[serde(default)]
    deployment: Option<String>,
}

#[derive(Serialize)]
struct TokenOutput {
    token: String,
    /// Where the backend connects.
    link: String,
}

async fn token(
    State(s): State<EngineState>,
    Path(slug): Path<String>,
    Json(input): Json<TokenInput>,
) -> Result<Json<TokenOutput>> {
    if s.config().listen.is_empty() {
        return Err(Error::conflict(
            "the engine is off on this Floor (no [engine] in floord's config)",
        ));
    }
    let id = floor_core::projects::id_for_slug(s.db(), &slug).await?;
    if input
        .deployment
        .as_ref()
        .is_some_and(|d| d.is_empty() || d.len() > 100)
    {
        return Err(Error::invalid("deployment must be 1-100 characters"));
    }
    let token = s
        .issue_token(&slug, id, input.deployment.as_deref())
        .map_err(Error::Internal)?;
    Ok(Json(TokenOutput {
        token,
        link: s.config().listen.clone(),
    }))
}
