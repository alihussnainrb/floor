//! Bootstrap admin authentication: a single bearer token from config. Replaced by
//! `identity` (OIDC + API keys) in Phase 1.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor_core::Error;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Clone)]
pub struct AdminToken(Arc<[u8; 32]>);

impl AdminToken {
    pub fn new(token: &str) -> Self {
        Self(Arc::new(digest(token)))
    }

    fn matches(&self, presented: &str) -> bool {
        // Compare fixed-length digests so neither length nor content leaks through timing.
        digest(presented).ct_eq(self.0.as_ref()).into()
    }
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

pub async fn require_admin(State(token): State<AdminToken>, req: Request, next: Next) -> Response {
    let presented = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    match presented {
        Some(p) if token.matches(p) => next.run(req).await,
        _ => Error::Unauthorized.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_exact_token() {
        let t = AdminToken::new("a-very-long-admin-token-for-tests-123");
        assert!(t.matches("a-very-long-admin-token-for-tests-123"));
        assert!(!t.matches("a-very-long-admin-token-for-tests-12"));
        assert!(!t.matches(""));
    }
}
