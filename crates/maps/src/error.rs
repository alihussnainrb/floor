//! Errors on the maps API read as mapsd's did: `{"error": "<code>", "message": "<words>"}`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug)]
pub struct MapsError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl MapsError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            code,
            message: message.into(),
        }
    }
}

impl From<sqlx::Error> for MapsError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error = %e, "maps database");
        Self::new(
            500,
            "internal",
            "Something went wrong on our side. Try again shortly.",
        )
    }
}

impl IntoResponse for MapsError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"error": self.code, "message": self.message})),
        )
            .into_response()
    }
}

/// For operator routes, which answer in Floor's own error shape.
impl From<MapsError> for floor_core::Error {
    fn from(e: MapsError) -> Self {
        match e.status.as_u16() {
            404 => floor_core::Error::not_found(e.message),
            403 => floor_core::Error::forbidden(e.message),
            409 => floor_core::Error::conflict(e.message),
            400 | 422 => floor_core::Error::invalid(e.message),
            _ => floor_core::Error::Internal(anyhow::anyhow!(e.message)),
        }
    }
}
