use reqwest::StatusCode;

/// What went wrong talking to Floor.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Floor answered with an error: its status, code (`not_found`, `forbidden`, …) and message.
    #[error("{message} ({code}, {status})")]
    Api {
        status: StatusCode,
        code: String,
        message: String,
    },
    /// Floor couldn't be reached, or the connection broke.
    #[error("cannot reach Floor at {url}: {source}")]
    Unreachable {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    /// The answer wasn't what this client expected (a version mismatch?).
    #[error("unexpected answer from Floor: {0}")]
    Decode(String),
    /// Bad input before anything was sent (a malformed URL, a bad header value).
    #[error("{0}")]
    Invalid(String),
}

impl Error {
    /// The HTTP status of an error answer.
    pub fn status(&self) -> Option<StatusCode> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Floor's error code (`not_found`, `forbidden`, `rate_limited`, …).
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Api { code, .. } => Some(code),
            _ => None,
        }
    }

    /// Whether the same request may work later (rate limits, outages, dropped connections).
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Api { status, .. } => {
                *status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
            }
            Self::Unreachable { .. } => true,
            _ => false,
        }
    }

    pub fn is_not_found(&self) -> bool {
        self.status() == Some(StatusCode::NOT_FOUND)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The error from a non-2xx answer: Floor's `{"error": {code, message}}`, OAuth's
/// `{"error", "error_description"}`, or the raw text.
pub(crate) async fn from_response(res: reqwest::Response) -> Error {
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if let Ok(body) = serde_json::from_str::<crate::api::ErrorBody>(&text) {
        return Error::Api {
            status,
            code: body.error.code,
            message: body.error.message,
        };
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(code) = v["error"].as_str()
    {
        return Error::Api {
            status,
            code: code.to_owned(),
            message: v["error_description"].as_str().unwrap_or(code).to_owned(),
        };
    }
    Error::Api {
        status,
        code: "http_error".into(),
        message: if text.is_empty() {
            status.to_string()
        } else {
            text.chars().take(300).collect()
        },
    }
}
