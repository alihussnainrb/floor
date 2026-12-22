//! Floor core module: projects (tenants), hostnames, encrypted secrets, the shared error type
//! and the platform-wide migrations.

pub mod audit;
pub mod crypto;
pub mod error;
pub mod http;
pub mod meter;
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

/// Set on a request by a customer (not a super admin): the team they act for, if onboarding made one.
/// Routes customers may use outside one project (listing and making projects) narrow to it.
#[derive(Debug, Clone, Copy)]
pub struct TeamScope {
    pub org_id: Option<uuid::Uuid>,
}

/// Set on a request by an access token that reaches only some projects (slugs): the project
/// list shows only those.
#[derive(Debug, Clone)]
pub struct ProjectFilter(pub Vec<String>);

/// The instance of `floor-app@.service` and `floor-migrate@.service` that a deployment runs as,
/// which also names its user (`app-<instance>`) and its files: the first 27 characters of the
/// deployment's id. systemd takes at most 31 characters for a user's name.
pub fn unit_instance(deployment: uuid::Uuid) -> String {
    let mut instance = deployment.simple().to_string();
    instance.truncate(27);
    instance
}

#[derive(Debug, Clone)]
pub struct CoreState {
    pub db: PgPool,
    pub secrets: SecretBox,
}
