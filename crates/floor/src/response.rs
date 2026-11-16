//! What a route returns.

use bytes::Bytes;
use serde::Serialize;

use crate::Error;

/// A response: a status, headers and a body.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Bytes>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub(crate) fn json<T: Serialize>(status: u16, v: &T) -> Self {
        match serde_json::to_vec(v) {
            Ok(body) => Self::new(status, body).header("content-type", "application/json"),
            Err(e) => Error::Internal(e.into()).into_response(),
        }
    }
}

pub trait IntoResponse {
    fn into_response(self) -> Response;
}

/// JSON in a request body, or out as a response (200).
#[derive(Debug, Clone, Default)]
pub struct Json<T>(pub T);

/// A JSON response with 201 Created.
#[derive(Debug, Clone)]
pub struct Created<T>(pub T);

/// 204, no body.
#[derive(Debug, Clone, Copy)]
pub struct NoContent;

impl IntoResponse for Response {
    fn into_response(self) -> Response {
        self
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        Response::json(200, &self.0)
    }
}

impl<T: Serialize> IntoResponse for Created<T> {
    fn into_response(self) -> Response {
        Response::json(201, &self.0)
    }
}

impl IntoResponse for NoContent {
    fn into_response(self) -> Response {
        Response::new(204, Bytes::new())
    }
}

impl IntoResponse for () {
    fn into_response(self) -> Response {
        Response::new(204, Bytes::new())
    }
}

impl IntoResponse for &'static str {
    fn into_response(self) -> Response {
        Response::new(200, self).header("content-type", "text/plain; charset=utf-8")
    }
}

impl IntoResponse for String {
    fn into_response(self) -> Response {
        Response::new(200, self).header("content-type", "text/plain; charset=utf-8")
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = match &self {
            Error::Internal(e) => {
                tracing::error!(error = format!("{e:#}"), "a handler failed");
                "internal error".to_owned()
            }
            other => other.to_string(),
        };
        Response::json(status, &serde_json::json!({ "error": message }))
    }
}

impl<T: IntoResponse> IntoResponse for Result<T, Error> {
    fn into_response(self) -> Response {
        match self {
            Ok(v) => v.into_response(),
            Err(e) => e.into_response(),
        }
    }
}
