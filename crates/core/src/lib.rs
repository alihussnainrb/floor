//! Floor core module: projects (tenants), hostnames, encrypted secrets, the shared error type
//! and the platform-wide migrations.

pub mod addresses;
pub mod audit;
pub mod crypto;
pub mod domain;
pub mod error;
pub mod http;
pub mod meter;
pub mod mqtt;
pub mod net;
pub mod patience;
pub mod pool;
pub mod projects;
pub mod secrets;
#[cfg(unix)]
pub mod uds;
pub mod validate;

pub use addresses::ProjectAddress;
pub use audit::AuditNote;
pub use crypto::SecretBox;
pub use domain::ProjectsDomain;
pub use error::{Error, Result, json_refusals};

use sqlx::PgPool;

/// All Floor migrations (every module's schema lives in `/migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Brings the database up to this version's migrations. One that a newer floord migrated is
/// fine: a deploy that fails puts the previous floord back, and that one has to start on it. So
/// a migration must leave the release before it working (add now, remove a release later).
pub async fn migrate(db: &PgPool) -> std::result::Result<(), sqlx::migrate::MigrateError> {
    let mut m = sqlx::migrate::Migrator::with_migrations(MIGRATOR.iter().cloned().collect());
    m.set_ignore_missing(true);
    m.run(db).await?;
    let newest = MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
    let newer: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version > $1")
        .bind(newest)
        .fetch_one(db)
        .await?;
    if newer > 0 {
        tracing::warn!(
            newer,
            "a newer floord migrated this database: running on it anyway"
        );
    }
    Ok(())
}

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
