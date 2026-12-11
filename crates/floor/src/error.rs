//! Errors a handler returns; each is a status code and a message.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// 400: the request's fault, with what's wrong.
    BadRequest(String),
    /// 401: no valid token.
    Unauthorized(String),
    /// 403: signed in, not allowed.
    Forbidden(String),
    /// 404
    NotFound(String),
    /// 409: a conflict with what's there (a duplicate, a state that doesn't allow it).
    Conflict(String),
    /// 502: Floor refused or failed a call (a device command, a publish, …).
    Floor(String),
    /// 500: a bug or an outage; logged, and the caller sees only "internal error".
    Internal(anyhow::Error),
    /// A device's token request refused: 401 or 403, by why.
    Device(DeviceRefusal),
    /// 429 with `Retry-After` (a rate limit, [`crate::cx::RateLimit::check`]).
    TooManyRequests { retry_after_secs: u64 },
}

/// Why Floor gave a device no token (`cx.device_token`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceRefusal {
    /// A bad, expired or misaddressed assertion, or a device Floor doesn't know: 401.
    Unauthorized,
    /// Claimed and waiting for an approval: 403.
    Pending,
    /// Revoked; it must claim again: 403.
    Revoked,
}

impl DeviceRefusal {
    pub fn status(self) -> u16 {
        match self {
            Self::Unauthorized => 401,
            Self::Pending | Self::Revoked => 403,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unauthorized => "the assertion isn't valid for a device Floor knows",
            Self::Pending => "this device is waiting for approval",
            Self::Revoked => "this device was revoked; it must claim again",
        }
    }

    /// From floord's `device:<code>: …` answer.
    pub(crate) fn from_floor(m: &str) -> Option<Self> {
        let code = m.strip_prefix("device:")?.split(':').next()?;
        match code {
            "unauthorized" => Some(Self::Unauthorized),
            "pending" => Some(Self::Pending),
            "revoked" => Some(Self::Revoked),
            _ => None,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn bad_request(m: impl Into<String>) -> Self {
        Self::BadRequest(m.into())
    }
    /// 401: who's calling isn't known (no token, or a bad one).
    pub fn unauthorized(m: impl Into<String>) -> Self {
        Self::Unauthorized(m.into())
    }
    pub fn forbidden(m: impl Into<String>) -> Self {
        Self::Forbidden(m.into())
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Self::NotFound(m.into())
    }
    pub fn conflict(m: impl Into<String>) -> Self {
        Self::Conflict(m.into())
    }

    pub fn status(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::Unauthorized(_) => 401,
            Self::Forbidden(_) => 403,
            Self::NotFound(_) => 404,
            Self::Conflict(_) => 409,
            Self::Floor(_) => 502,
            Self::Internal(_) => 500,
            Self::Device(r) => r.status(),
            Self::TooManyRequests { .. } => 429,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(m)
            | Self::Unauthorized(m)
            | Self::Forbidden(m)
            | Self::NotFound(m)
            | Self::Conflict(m)
            | Self::Floor(m) => f.write_str(m),
            Self::Internal(e) => write!(f, "{e:#}"),
            Self::Device(r) => f.write_str(r.message()),
            Self::TooManyRequests { retry_after_secs } => {
                write!(f, "too many requests; try again in {retry_after_secs} s")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::RowNotFound => Self::NotFound("not found".into()),
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                Self::Conflict("that already exists".into())
            }
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => {
                Self::Conflict("that refers to something that isn't there".into())
            }
            _ => Self::Internal(e.into()),
        }
    }
}

impl From<anyhow::Error> for Error {
    fn from(e: anyhow::Error) -> Self {
        Self::Internal(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Internal(e.into())
    }
}

impl From<crate::link::Error> for Error {
    fn from(e: crate::link::Error) -> Self {
        Self::Floor(e.to_string())
    }
}

/// `Option` to `NotFound`: `query.fetch_optional(db).await?.or_not_found()?`.
pub trait OrNotFound<T> {
    fn or_not_found(self) -> Result<T>;
}

impl<T> OrNotFound<T> for Option<T> {
    fn or_not_found(self) -> Result<T> {
        self.ok_or_else(|| Error::NotFound("not found".into()))
    }
}
