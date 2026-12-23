//! Floor identity module: organizations, Floor accounts, per-project roles, console and SSO
//! sessions, invite and password-reset links, the admin-API authentication middleware, and the
//! OpenID Connect provider products sign in through.

pub mod access_tokens;
pub mod ai_tools;
pub mod auth;
pub mod cli_login;
pub mod clients;
pub mod early_access;
mod events;
pub mod feature_requests;
pub mod http;
pub mod keys;
mod limiter;
pub mod links;
pub mod oauth;
pub mod oidc;
pub mod orgs;
pub mod password;
pub mod roles;
pub mod sessions;
pub mod signin;
pub mod superusers;
pub mod team;
pub mod tokens;
pub mod users;
pub mod validate;
pub mod webauthn;

use std::sync::Arc;

/// Expired sign-in requests, codes, sessions and refresh tokens are removed hourly (a day
/// after they expire, so a just-expired token still reads as expired, not unknown).
pub fn spawn_pruner(db: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            for (table, cond) in [
                ("identity.oidc_requests", "expires_at < now() - interval '1 day'"),
                ("identity.oidc_codes", "expires_at < now() - interval '1 day'"),
                ("identity.sessions", "expires_at < now() - interval '1 day'"),
                ("identity.sign_in_states", "expires_at < now() - interval '1 day'"),
                ("identity.superuser_sessions", "expires_at < now() - interval '1 day'"),
                (
                    "identity.superuser_links",
                    "expires_at < now() - interval '1 day' AND used_at IS NULL",
                ),
                ("identity.links", "kind = 'sign_in' AND expires_at < now() - interval '1 day'"),
                (
                    "identity.refresh_tokens",
                    "expires_at < now() - interval '1 day' OR revoked_at < now() - interval '30 days'",
                ),
                // AI tools that registered but nobody signed in to within a day, or unused
                // for 90 days.
                (
                    "identity.oidc_clients",
                    "registered AND ((last_used_at IS NULL AND created_at < now() - interval '1 day')
                                     OR last_used_at < now() - interval '90 days')",
                ),
            ] {
                let sql = format!("DELETE FROM {table} WHERE {cond}");
                if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&db).await {
                    tracing::warn!(%table, error = %e, "pruning expired sign-in state failed");
                }
            }
        }
    });
}

pub use auth::{
    AdminToken, Principal, deploy_access, project_access, require_deployer, require_operator,
    require_project_caller, require_superuser,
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
    /// Public base URL of floord, e.g. `https://usefloor.dev`; the OIDC issuer.
    pub issuer: String,
    limiter: Arc<LoginLimiter>,
    /// Passkeys, the console's origins and GitHub (`signin`).
    pub sign_in: Arc<signin::SignInConfig>,
    /// Sends sign-in links; none, and "Email me a link" is off.
    mailer: Option<Arc<dyn signin::Mailer>>,
    /// Floor's own hosted service (`[server] hosted`): only it takes early-access requests from
    /// the landing page. A self-hosted Floor's people are the ones its super admins add.
    pub hosted: bool,
}

impl IdentityState {
    pub fn new(db: PgPool, admin: AdminToken, secrets: SecretBox, issuer: &str) -> Self {
        let issuer = issuer.trim_end_matches('/').to_owned();
        Self {
            limiter: Arc::new(LoginLimiter::new(db.clone())),
            db,
            admin,
            secrets,
            sign_in: Arc::new(signin::SignInConfig::for_issuer(&issuer)),
            issuer,
            mailer: None,
            hosted: false,
        }
    }

    pub fn with_sign_in(mut self, config: signin::SignInConfig) -> Self {
        self.sign_in = Arc::new(config);
        self
    }

    pub fn with_mailer(mut self, mailer: Arc<dyn signin::Mailer>) -> Self {
        self.mailer = Some(mailer);
        self
    }

    /// Floor's own hosted service: early access on.
    pub fn hosted(mut self, hosted: bool) -> Self {
        self.hosted = hosted;
        self
    }
}
