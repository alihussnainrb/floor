//! Hooks: code that runs around every route, from the backend's `hooks.rs`.
//!
//! ```ignore
//! // hooks.rs
//! use floor::prelude::*;
//!
//! /// Every admin route needs an organization on the paid plan.
//! #[before(prefix = "/api/admin")]
//! pub async fn paid_plan(cx: Cx, req: RequestInfo) -> Result<()> {
//!     let plan: String = sqlx::query_scalar("SELECT plan FROM orgs WHERE id = $1")
//!         .bind(cx.org_id()?)
//!         .fetch_one(cx.db())
//!         .await?;
//!     if plan == "free" {
//!         return Err(Error::forbidden("upgrade to use the admin API"));
//!     }
//!     cx.set(Plan(plan)); // the handler reads it with cx.get::<Plan>()
//!     Ok(())
//! }
//!
//! /// Slow requests, for a dashboard.
//! #[after]
//! pub async fn slow(cx: Cx, req: RequestInfo, res: ResponseInfo) -> Result<()> {
//!     if res.duration.as_millis() > 500 {
//!         tracing::warn!(request_id = cx.request_id(), path = req.path, "slow");
//!     }
//!     Ok(())
//! }
//! ```
//!
//! - `#[before]` hooks run in file order once Floor has checked who may call the route (its
//!   `public`/`signed_in`/`can`/`org` rules), inside the route's time limit. The first `Err`
//!   is the response and the handler doesn't run. They run for WebSocket upgrades too.
//! - `#[after]` hooks run once the response is ready (they can't change it), for every
//!   response of a route, Floor's refusals (401/403) included, off the request's path: at most [`AFTER_IN_FLIGHT`] at a time per backend; past that they're skipped and
//!   logged, so a slow hook never holds requests up. An `Err` is logged.
//! - `prefix = "/api/admin"` limits a hook to paths under it (whole segments).
//! - Neither runs for Floor's own `/_floor/health`, unknown paths (404) or wrong methods (405).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use http::{HeaderMap, Method};

use crate::app::Auth;
use crate::handler::BoxFuture;
use crate::{Cx, Result};

/// `#[after]` hooks running at once, at most, per backend.
pub const AFTER_IN_FLIGHT: usize = 256;

/// The request a hook sees (its body is the handler's alone).
#[derive(Debug, Clone)]
pub struct RequestInfo {
    pub method: Method,
    /// What was asked for: `/api/visits/42`.
    pub path: String,
    /// The route it matched: `/api/visits/{id}`.
    pub route: &'static str,
    pub query: String,
    pub headers: HeaderMap,
    /// Who the route lets in.
    pub auth: Auth,
    /// Whether it's a WebSocket upgrade.
    pub websocket: bool,
}

/// The response an `#[after]` hook sees.
#[derive(Debug, Clone)]
pub struct ResponseInfo {
    pub status: u16,
    /// From the request's arrival to the response.
    pub duration: Duration,
}

pub(crate) type BeforeFn = Arc<dyn Fn(Cx, RequestInfo) -> BoxFuture<Result<()>> + Send + Sync>;
pub(crate) type AfterFn =
    Arc<dyn Fn(Cx, RequestInfo, ResponseInfo) -> BoxFuture<Result<()>> + Send + Sync>;

/// An `async fn(Cx, RequestInfo) -> Result<()>`.
pub trait BeforeHook: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx, req: RequestInfo) -> BoxFuture<Result<()>>;
}

impl<F, Fut> BeforeHook for F
where
    F: Fn(Cx, RequestInfo) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx, req: RequestInfo) -> BoxFuture<Result<()>> {
        Box::pin(async move { (self)(cx, req).await })
    }
}

/// An `async fn(Cx, RequestInfo, ResponseInfo) -> Result<()>`.
pub trait AfterHook: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx, req: RequestInfo, res: ResponseInfo) -> BoxFuture<Result<()>>;
}

impl<F, Fut> AfterHook for F
where
    F: Fn(Cx, RequestInfo, ResponseInfo) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx, req: RequestInfo, res: ResponseInfo) -> BoxFuture<Result<()>> {
        Box::pin(async move { (self)(cx, req, res).await })
    }
}

/// A hook and the paths it covers.
pub(crate) struct Hook<F> {
    pub prefix: Option<&'static str>,
    pub run: F,
}

impl<F> Hook<F> {
    pub fn covers(&self, path: &str) -> bool {
        under(self.prefix, path)
    }
}

/// Whether `path` is `prefix` or under it, by whole segments (`/api/admin` covers
/// `/api/admin/users`, not `/api/administer`).
pub(crate) fn under(prefix: Option<&str>, path: &str) -> bool {
    let Some(p) = prefix.map(|p| p.trim_end_matches('/')) else {
        return true;
    };
    p.is_empty()
        || path == p
        || path
            .strip_prefix(p)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The caller's `x-request-id` when it's sane (1-128 of letters, digits, `-_.:`), else a new
/// one.
pub(crate) fn request_id(headers: &HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| {
            (1..=128).contains(&v.len())
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        })
        .map_or_else(|| uuid::Uuid::now_v7().simple().to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_cover_whole_segments() {
        assert!(under(None, "/api/x"));
        assert!(under(Some("/api/admin"), "/api/admin"));
        assert!(under(Some("/api/admin/"), "/api/admin/users"));
        assert!(!under(Some("/api/admin"), "/api/administer"));
        assert!(under(Some("/"), "/anything"));
    }

    #[test]
    fn request_ids() {
        let mut h = HeaderMap::new();
        h.insert("x-request-id", "abc-123".parse().unwrap());
        assert_eq!(request_id(&h), "abc-123");
        h.insert("x-request-id", "bad id with spaces".parse().unwrap());
        assert_eq!(request_id(&h).len(), 32);
        assert_eq!(request_id(&HeaderMap::new()).len(), 32);
    }
}
