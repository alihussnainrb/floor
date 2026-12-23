use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use floor::api::{ErrorBody, ErrorDetail};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Error type for every Floor HTTP handler. Internal details are logged, never returned.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Invalid(String),
    #[error("unauthorized")]
    Unauthorized,
    /// The app's publishable key is missing or not the project's: `401`, told apart from a
    /// person who isn't signed in.
    #[error("{0}")]
    WrongKey(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    TooManyRequests(String),
    /// A service Floor depends on (a model provider, the AI worker) failed: `502`.
    #[error("{0}")]
    Upstream(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl Error {
    pub fn not_found(what: impl Into<String>) -> Self {
        Self::NotFound(what.into())
    }

    pub fn invalid(why: impl Into<String>) -> Self {
        Self::Invalid(why.into())
    }

    pub fn conflict(why: impl Into<String>) -> Self {
        Self::Conflict(why.into())
    }

    pub fn forbidden(why: impl Into<String>) -> Self {
        Self::Forbidden(why.into())
    }

    /// A database failure worth trying again: Postgres is restarting, unreachable or full of
    /// connections, not a row that will never fit.
    pub fn is_transient(&self) -> bool {
        let Self::Internal(err) = self else {
            return false;
        };
        match err.downcast_ref::<sqlx::Error>() {
            Some(
                sqlx::Error::Io(_)
                | sqlx::Error::Tls(_)
                // A connection that was taken and closed by something in front of Postgres while
                // it restarts (a pooler, a load balancer, Docker's port forwarding).
                | sqlx::Error::Protocol(_)
                | sqlx::Error::PoolTimedOut
                | sqlx::Error::PoolClosed
                | sqlx::Error::WorkerCrashed,
            ) => true,
            // 08: connection exception; 53: insufficient resources (too many connections, a full
            // disk); 57P: the server is shutting down or starting; 25006: it's the old primary,
            // read-only since a failover; 40001/40P01: serialization, deadlock.
            Some(sqlx::Error::Database(d)) => d.code().is_some_and(|c| {
                c.starts_with("08")
                    || c.starts_with("53")
                    || c.starts_with("57P")
                    || c == "25006"
                    || c == "40001"
                    || c == "40P01"
            }),
            _ => false,
        }
    }

    fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            Self::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            Self::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            Self::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::WrongKey(_) => (StatusCode::UNAUTHORIZED, "wrong_key"),
            Self::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::TooManyRequests(_) => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::Upstream(_) => (StatusCode::BAD_GATEWAY, "upstream"),
            Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        Self::Internal(err.into())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let message = match &self {
            Self::Internal(err) => {
                tracing::error!(error = ?err, "internal error");
                "internal error".to_owned()
            }
            other => other.to_string(),
        };
        let body = ErrorBody {
            error: ErrorDetail {
                code: code.to_owned(),
                message,
            },
        };
        (status, Json(body)).into_response()
    }
}

/// The most of a refusal's text that's read to pass it on.
const MAX_REFUSAL: usize = 16 * 1024;

/// Middleware for the API's routers. axum refuses a body, path or query that doesn't fit, a
/// body that's too large and a method a path doesn't take before any handler runs, in plain
/// text or with nothing at all. The API answers every error the same way, so those become
/// `{"error": {"code", "message"}}` too.
pub async fn json_refusals(res: Response) -> Response {
    let status = res.status();
    if !status.is_client_error() {
        return res;
    }
    let kind = res.headers().get(header::CONTENT_TYPE);
    let plain = kind.is_some_and(|v| v.as_bytes().starts_with(b"text/plain"));
    if !plain && !(status == StatusCode::METHOD_NOT_ALLOWED && kind.is_none()) {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let text = axum::body::to_bytes(body, MAX_REFUSAL)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let code = match status {
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::NOT_FOUND => "not_found",
        _ => "invalid",
    };
    let body = ErrorBody {
        error: ErrorDetail {
            code: code.to_owned(),
            message: refusal(status, &text),
        },
    };
    // The answer keeps its status and headers (`allow` on a 405), not the old body's.
    parts.headers.remove(header::CONTENT_TYPE);
    parts.headers.remove(header::CONTENT_LENGTH);
    let mut out = (status, Json(body)).into_response();
    for (name, value) in &parts.headers {
        out.headers_mut().append(name, value.clone());
    }
    out
}

/// What axum's text says, for whoever is calling the API rather than writing it.
fn refusal(status: StatusCode, text: &str) -> String {
    let text = text.trim();
    for (theirs, ours) in [
        (
            "Failed to deserialize the JSON body into the target type: ",
            "the body doesn't fit: ",
        ),
        (
            "Failed to parse the request body as JSON: ",
            "the body isn't JSON: ",
        ),
        (
            "Failed to deserialize query string: ",
            "the query doesn't fit: ",
        ),
        ("Invalid URL: ", "the address doesn't fit: "),
    ] {
        if let Some(rest) = text.strip_prefix(theirs) {
            return format!("{ours}{rest}");
        }
    }
    match (status, text) {
        (StatusCode::METHOD_NOT_ALLOWED, "") => "this path doesn't take that method".into(),
        (StatusCode::PAYLOAD_TOO_LARGE, _) => "the body is too large".into(),
        (_, "") => status
            .canonical_reason()
            .unwrap_or("the request was refused")
            .to_lowercase(),
        (_, text) => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::{Path, Query};
    use axum::http::Request;
    use axum::routing::{get, post};
    use axum::{Router, middleware};
    use serde::Deserialize;
    use tower::ServiceExt;

    use super::*;

    #[derive(Deserialize)]
    struct Input {
        #[allow(dead_code)]
        urls: Vec<String>,
    }

    #[tokio::test]
    async fn refusals_before_a_handler_are_json_like_every_other_error() {
        let app = Router::new()
            .route("/urls", post(|_: Json<Input>| async { "ok" }))
            .route("/list", get(|_: Query<Input>| async { "ok" }))
            .route("/n/{n}", get(|_: Path<u32>| async { "ok" }))
            .route(
                "/ours",
                get(|| async { Error::not_found("no device GW-1") }),
            )
            .route("/text", get(|| async { "plain" }))
            .layer(middleware::map_response(json_refusals));
        let ask = async |method: &str, path: &str, kind: &str, body: &str| {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", kind)
                .body(Body::from(body.to_owned()))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let (status, allow) = (res.status(), res.headers().get("allow").cloned());
            let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let error = serde_json::from_str::<ErrorBody>(&text).ok();
            (status.as_u16(), error.map(|e| e.error), text, allow)
        };
        let json = "application/json";
        for (method, path, kind, body, status, code, says) in [
            (
                "POST",
                "/urls",
                json,
                r#"{"url":1}"#,
                422,
                "invalid",
                "the body doesn't fit: missing field `urls`",
            ),
            (
                "POST",
                "/urls",
                json,
                "{",
                400,
                "invalid",
                "the body isn't JSON: ",
            ),
            (
                "POST",
                "/urls",
                "text/csv",
                "a",
                415,
                "unsupported_media_type",
                "Content-Type",
            ),
            (
                "GET",
                "/list",
                json,
                "",
                400,
                "invalid",
                "the query doesn't fit: ",
            ),
            (
                "GET",
                "/n/x",
                json,
                "",
                400,
                "invalid",
                "the address doesn't fit: ",
            ),
            ("GET", "/ours", json, "", 404, "not_found", "no device GW-1"),
            (
                "DELETE",
                "/urls",
                json,
                "",
                405,
                "method_not_allowed",
                "doesn't take that method",
            ),
        ] {
            let (got, error, text, allow) = ask(method, path, kind, body).await;
            assert_eq!(got, status, "{method} {path}: {text}");
            let error = error.unwrap_or_else(|| panic!("{method} {path}: not JSON: {text}"));
            assert_eq!(error.code, code, "{text}");
            assert!(error.message.contains(says), "{text}");
            assert_eq!(allow.is_some(), status == 405, "{method} {path}");
        }
        let (status, _, text, _) = ask("GET", "/text", json, "").await;
        assert_eq!((status, text.as_str()), (200, "plain"));
    }
}
