//! Floor identity module: organizations, InLights accounts, per-project roles, console and SSO
//! sessions, invite and password-reset links, the admin-API authentication middleware, and the
//! OpenID Connect provider products sign in through.

pub mod auth;
pub mod clients;
mod events;
pub mod http;
pub mod keys;
mod limiter;
pub mod links;
pub mod oidc;
pub mod orgs;
mod password;
pub mod roles;
pub mod sessions;
mod tokens;
pub mod users;
pub mod validate;

use std::sync::Arc;

pub use auth::{
    AdminToken, Principal, deploy_access, project_access, require_deployer, require_operator,
    require_project_caller,
};
use floor_core::SecretBox;
use limiter::LoginLimiter;
use sqlx::PgPool;

#[derive(Clone)]
pub struct IdentityState {
    pub db: PgPool,
    pub admin: AdminToken,
    /// Seals token-signing keys at rest.
    pub secrets: SecretBox,
    /// Public base URL of floord, e.g. `https://floor.inlights.ai`; the OIDC issuer.
    pub issuer: String,
    limiter: Arc<LoginLimiter>,
}

impl IdentityState {
    pub fn new(db: PgPool, admin: AdminToken, secrets: SecretBox, issuer: &str) -> Self {
        Self {
            db,
            admin,
            secrets,
            issuer: issuer.trim_end_matches('/').to_owned(),
            limiter: Arc::default(),
        }
    }
}
