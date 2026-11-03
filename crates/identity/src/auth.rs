//! Who is calling the admin API. Two kinds of bearer token are accepted:
//! - the bootstrap admin token from floord's config (break-glass, CLI in CI), and
//! - console session tokens (`fls_…`) of platform operators.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor_core::Error;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{IdentityState, sessions, tokens};

#[derive(Clone)]
pub struct AdminToken(Arc<[u8; 32]>);

impl AdminToken {
    pub fn new(token: &str) -> Self {
        Self(Arc::new(digest(token)))
    }

    pub fn matches(&self, presented: &str) -> bool {
        // Compare fixed-length digests so neither length nor content leaks through timing.
        digest(presented).ct_eq(self.0.as_ref()).into()
    }
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

/// The authenticated caller, available to handlers as `Extension<Principal>`.
#[derive(Debug, Clone)]
pub enum Principal {
    AdminToken,
    Operator {
        user_id: Uuid,
        email: String,
        session_id: Uuid,
    },
}

impl Principal {
    /// How this caller appears in activity logs ("granted by …").
    pub fn actor(&self) -> String {
        match self {
            Self::AdminToken => "admin token".into(),
            Self::Operator { email, .. } => email.clone(),
        }
    }
}

pub fn bearer(req: &Request) -> Option<&str> {
    req.headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

/// Middleware for every operator-only route.
pub async fn require_operator(
    State(state): State<IdentityState>,
    mut req: Request,
    next: Next,
) -> Response {
    let principal = match bearer(&req) {
        Some(t) if state.admin.matches(t) => Ok(Principal::AdminToken),
        Some(t) if t.starts_with(tokens::SESSION_PREFIX) => {
            match sessions::authenticate(&state.db, t, sessions::Kind::Console).await {
                Ok(Some(s)) if s.operator => Ok(Principal::Operator {
                    user_id: s.user_id,
                    email: s.email,
                    session_id: s.session_id,
                }),
                Ok(Some(_)) => Err(Error::forbidden(
                    "this account isn't a platform operator, so it can't use the Floor console",
                )),
                Ok(None) => Err(Error::Unauthorized),
                Err(e) => Err(e),
            }
        }
        _ => Err(Error::Unauthorized),
    };
    match principal {
        Ok(p) => {
            req.extensions_mut().insert(p);
            next.run(req).await
        }
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_token_matches_only_exact_value() {
        let t = AdminToken::new("a-very-long-admin-token-for-tests-123");
        assert!(t.matches("a-very-long-admin-token-for-tests-123"));
        assert!(!t.matches("a-very-long-admin-token-for-tests-12"));
        assert!(!t.matches(""));
    }
}
