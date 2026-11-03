//! Floor identity module: organizations, InLights accounts, per-project roles, console
//! sessions, invite and password-reset links, and the admin-API authentication middleware.
//!
//! Phase 1a covers platform operators signing in to the console. OIDC for products and device
//! identity build on these tables next.

pub mod auth;
mod events;
pub mod http;
mod limiter;
pub mod links;
pub mod orgs;
mod password;
pub mod roles;
pub mod sessions;
mod tokens;
pub mod users;
pub mod validate;

use std::sync::Arc;

pub use auth::{AdminToken, Principal, require_operator};
use limiter::LoginLimiter;
use sqlx::PgPool;

#[derive(Clone)]
pub struct IdentityState {
    pub db: PgPool,
    pub admin: AdminToken,
    limiter: Arc<LoginLimiter>,
}

impl IdentityState {
    pub fn new(db: PgPool, admin: AdminToken) -> Self {
        Self {
            db,
            admin,
            limiter: Arc::default(),
        }
    }
}
