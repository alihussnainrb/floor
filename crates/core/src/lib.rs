//! Floor core module: projects (tenants), hostnames, encrypted secrets, the shared error type
//! and the platform-wide migrations.

pub mod audit;
pub mod crypto;
pub mod error;
pub mod http;
pub mod mqtt;
pub mod net;
pub mod projects;
pub mod secrets;
pub mod validate;

pub use audit::AuditNote;
pub use crypto::SecretBox;
pub use error::{Error, Result};

use sqlx::PgPool;

/// All Floor migrations (every module's schema lives in `/migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

#[derive(Debug, Clone)]
pub struct CoreState {
    pub db: PgPool,
    pub secrets: SecretBox,
}
