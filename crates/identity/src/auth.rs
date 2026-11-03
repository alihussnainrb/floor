//! Who is calling the admin API. Three kinds of bearer token are accepted:
//! - the bootstrap admin token from floord's config (break-glass, CLI in CI),
//! - console session tokens (`fls_…`) of platform operators, and
//! - on project routes only, service tokens a product's backend gets with `client_credentials`,
//!   which reach only that project.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor_core::Error;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{IdentityState, keys, sessions, tokens};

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
    /// A project's service client, on project routes only.
    Service {
        client_id: String,
        project: String,
    },
}

impl Principal {
    /// How this caller appears in activity logs ("granted by …").
    pub fn actor(&self) -> String {
        match self {
            Self::AdminToken => "admin token".into(),
            Self::Operator { email, .. } => email.clone(),
            Self::Service { client_id, .. } => format!("service {client_id}"),
        }
    }
}

pub fn bearer(req: &Request) -> Option<&str> {
    req.headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

/// An operator, or the admin token.
async fn operator(state: &IdentityState, token: Option<&str>) -> Result<Principal, Error> {
    match token {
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
    }
}

/// A service token whose client still exists and still belongs to its project.
async fn service(state: &IdentityState, token: &str) -> Result<Principal, Error> {
    let claims = keys::verify(&state.db, token, &state.issuer)
        .await
        .map_err(|_| Error::Unauthorized)?;
    if claims["token_use"] != "service" {
        return Err(Error::Unauthorized);
    }
    let (Some(client_id), Some(project)) =
        (claims["client_id"].as_str(), claims["project"].as_str())
    else {
        return Err(Error::Unauthorized);
    };
    let current: Option<String> = sqlx::query_scalar(
        "SELECT p.slug FROM identity.oidc_clients c JOIN core.projects p ON p.id = c.project_id
         WHERE c.client_id = $1 AND c.kind = 'service'",
    )
    .bind(client_id)
    .fetch_optional(&state.db)
    .await?;
    if current.as_deref() != Some(project) {
        return Err(Error::Unauthorized);
    }
    Ok(Principal::Service {
        client_id: client_id.to_owned(),
        project: project.to_owned(),
    })
}

/// Middleware for every operator-only route.
pub async fn require_operator(
    State(state): State<IdentityState>,
    mut req: Request,
    next: Next,
) -> Response {
    match operator(&state, bearer(&req)).await {
        Ok(p) => {
            req.extensions_mut().insert(p);
            next.run(req).await
        }
        Err(e) => e.into_response(),
    }
}

/// Middleware for routes under `/projects/{slug}/…` that a product's backend may call: an
/// operator, or a service token of that same project.
pub async fn require_project_caller(
    State(state): State<IdentityState>,
    Path(params): Path<HashMap<String, String>>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = bearer(&req);
    let principal = match token {
        Some(t) if !state.admin.matches(t) && !t.starts_with(tokens::SESSION_PREFIX) => {
            match service(&state, t).await {
                Ok(Principal::Service { project, .. }) if params.get("slug") != Some(&project) => {
                    Err(Error::forbidden(
                        "this service token belongs to another project",
                    ))
                }
                other => other,
            }
        }
        _ => operator(&state, token).await,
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
