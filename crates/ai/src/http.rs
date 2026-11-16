//! AI routes, mounted by floord under `/v1`. Chat, OCR and usage are open to the project's
//! service clients; limits are for operators.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor::api::{AiLimits, AiOverview, AiUsage, ChatRequest, ChatResponse, OcrResult};
use floor_core::Result;
use floor_identity::Principal;
use serde::Deserialize;

use crate::AiState;

/// Largest image sent for OCR.
const MAX_IMAGE: usize = 16 * 1024 * 1024;

pub fn operator_router(state: AiState) -> Router {
    Router::new()
        .route("/ai", get(overview))
        .route("/ai/limits/{slug}", put(set_limits))
        .with_state(state)
}

pub fn project_router(state: AiState) -> Router {
    Router::new()
        .route("/projects/{slug}/ai/chat", post(chat))
        .route(
            "/projects/{slug}/ai/ocr",
            post(ocr).layer(DefaultBodyLimit::max(MAX_IMAGE)),
        )
        .route("/projects/{slug}/ai/usage", get(usage))
        .with_state(state)
}

async fn overview(State(s): State<AiState>) -> Result<Json<AiOverview>> {
    Ok(Json(s.overview().await?))
}

async fn set_limits(
    State(s): State<AiState>,
    Path(slug): Path<String>,
    Json(limits): Json<AiLimits>,
) -> Result<Json<AiLimits>> {
    Ok(Json(s.set_limits(&slug, limits).await?))
}

async fn chat(
    State(s): State<AiState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    Json(req): Json<ChatRequest>,
) -> Result<Json<ChatResponse>> {
    Ok(Json(s.chat(&slug, req, &who.actor()).await?))
}

/// The image as the request body (PNG, JPEG, WebP or BMP).
async fn ocr(
    State(s): State<AiState>,
    Path(slug): Path<String>,
    Extension(who): Extension<Principal>,
    body: Bytes,
) -> Result<Json<OcrResult>> {
    if body.is_empty() {
        return Err(floor_core::Error::invalid(
            "send the image as the request body",
        ));
    }
    Ok(Json(s.ocr(&slug, body, &who.actor()).await?))
}

#[derive(Debug, Deserialize)]
struct UsageParams {
    days: Option<i32>,
}

async fn usage(
    State(s): State<AiState>,
    Path(slug): Path<String>,
    Query(p): Query<UsageParams>,
) -> Result<Json<AiUsage>> {
    Ok(Json(s.usage(&slug, p.days.unwrap_or(30)).await?))
}
