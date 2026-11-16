//! A backend's migrations, `db/migrations/`: SQL files and Rust files, applied in version order.
//!
//! ```text
//! db/migrations/0001_visits.sql          SQL, as sqlx writes it
//! db/migrations/0002_plate_loose.rs      Rust: pub async fn up(db: &mut PgConnection) -> Result<()>
//! db/migrations/0003_drop_old_plate.sql
//! ```
//!
//! On Floor, a deploy runs them as a step of its own (`<backend> --migrate`) before the new
//! version starts, and the deployment's log shows each one; one that fails stops the deploy and
//! the old version keeps serving. `floor dev` and `floor test` apply them too.
//!
//! The bookkeeping is sqlx's `_sqlx_migrations` table, under sqlx's lock, so databases sqlx
//! migrated carry on. Each migration runs in its own transaction (a SQL file starting with
//! `-- no-transaction` doesn't). A migration that ran is never run again, and one whose file
//! changed after it ran is an error. Migrations the database has but this version doesn't know
//! are not: that is a rollback, and the migrations must keep the schema working for the version
//! before them (add a column in one release, drop the old one in a later one).

use std::collections::HashMap;
use std::time::Instant;

use sha2::{Digest, Sha384};
use sqlx::migrate::{Migrate, MigrationType, Migrator};
use sqlx::{Acquire, PgConnection, PgPool};

use crate::{Error, Result};

const TABLE: &str = "_sqlx_migrations";

/// A Rust migration's step: runs inside its transaction.
pub type Up =
    for<'c> fn(
        &'c mut PgConnection,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'c>>;

/// A Rust migration, `db/migrations/<version>_<name>.rs`.
#[derive(Clone)]
pub struct RustMigration {
    pub version: i64,
    pub description: &'static str,
    /// The file's text: its checksum says whether it changed after it ran.
    pub source: &'static str,
    pub up: Up,
}

/// Everything in `db/migrations/`.
#[derive(Default)]
pub struct Migrations {
    pub(crate) sql: Option<Migrator>,
    pub(crate) rust: Vec<RustMigration>,
}

/// One migration this run applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub version: i64,
    pub description: String,
    /// `sql` or `rust`.
    pub kind: &'static str,
    pub millis: u128,
}

impl std::fmt::Display for Applied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04} {} ({}, {} ms)",
            self.version, self.description, self.kind, self.millis
        )
    }
}

enum Step<'a> {
    Sql(&'a sqlx::migrate::Migration),
    Rust(&'a RustMigration),
}

impl Step<'_> {
    fn version(&self) -> i64 {
        match self {
            Step::Sql(m) => m.version,
            Step::Rust(m) => m.version,
        }
    }

    fn description(&self) -> String {
        match self {
            Step::Sql(m) => m.description.to_string(),
            Step::Rust(m) => m.description.replace('_', " "),
        }
    }

    fn checksum(&self) -> Vec<u8> {
        match self {
            Step::Sql(m) => m.checksum.to_vec(),
            Step::Rust(m) => Sha384::digest(m.source.as_bytes()).to_vec(),
        }
    }
}

impl Migrations {
    pub fn is_empty(&self) -> bool {
        self.sql.as_ref().is_none_or(|m| m.iter().next().is_none()) && self.rust.is_empty()
    }

    /// `<version>_<name>` of each, in order.
    pub fn names(&self) -> Vec<String> {
        self.steps()
            .iter()
            .map(|s| format!("{}_{}", s.version(), s.description().replace(' ', "_")))
            .collect()
    }

    fn steps(&self) -> Vec<Step<'_>> {
        let mut steps: Vec<Step> = self
            .sql
            .iter()
            .flat_map(|m| m.iter())
            .filter(|m| m.migration_type != MigrationType::ReversibleDown)
            .map(Step::Sql)
            .chain(self.rust.iter().map(Step::Rust))
            .collect();
        steps.sort_by_key(Step::version);
        steps
    }

    /// Applies what the database doesn't have yet, in version order.
    pub async fn run(&self, db: &PgPool) -> Result<Vec<Applied>> {
        let steps = self.steps();
        for pair in steps.windows(2) {
            if pair[0].version() == pair[1].version() {
                return Err(Error::Internal(anyhow::anyhow!(
                    "two migrations have version {}: {} and {}",
                    pair[0].version(),
                    pair[0].description(),
                    pair[1].description()
                )));
            }
        }
        let mut conn = db.acquire().await?;
        conn.lock().await.map_err(migrate_error)?;
        let result = apply(&mut conn, &steps).await;
        conn.unlock().await.map_err(migrate_error)?;
        result
    }
}

fn migrate_error(e: sqlx::migrate::MigrateError) -> Error {
    Error::Internal(anyhow::anyhow!("{e}"))
}

async fn apply(conn: &mut PgConnection, steps: &[Step<'_>]) -> Result<Vec<Applied>> {
    conn.ensure_migrations_table(TABLE)
        .await
        .map_err(migrate_error)?;
    if let Some(v) = conn.dirty_version(TABLE).await.map_err(migrate_error)? {
        return Err(Error::Internal(anyhow::anyhow!(
            "migration {v} failed part way earlier: fix the database by hand, then delete its row from {TABLE}"
        )));
    }
    let done: HashMap<i64, Vec<u8>> = conn
        .list_applied_migrations(TABLE)
        .await
        .map_err(migrate_error)?
        .into_iter()
        .map(|m| (m.version, m.checksum.to_vec()))
        .collect();
    let mut applied = vec![];
    for step in steps {
        let version = step.version();
        if let Some(sum) = done.get(&version) {
            if *sum != step.checksum() {
                return Err(Error::Internal(anyhow::anyhow!(
                    "migration {version} ({}) changed after it ran: add a new migration instead",
                    step.description()
                )));
            }
            continue;
        }
        let started = Instant::now();
        match step {
            Step::Sql(m) => {
                conn.apply(TABLE, m).await.map_err(|e| {
                    Error::Internal(anyhow::anyhow!(
                        "migration {version} ({}): {e}",
                        step.description()
                    ))
                })?;
            }
            Step::Rust(m) => {
                let mut tx = conn.begin().await?;
                (m.up)(&mut tx).await.map_err(|e| {
                    Error::Internal(anyhow::anyhow!(
                        "migration {version} ({}): {e}",
                        step.description()
                    ))
                })?;
                sqlx::query(
                    "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
                     VALUES ($1, $2, TRUE, $3, $4)",
                )
                .bind(version)
                .bind(step.description())
                .bind(step.checksum())
                .bind(started.elapsed().as_nanos() as i64)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
        }
        applied.push(Applied {
            version,
            description: step.description(),
            kind: if matches!(step, Step::Sql(_)) {
                "sql"
            } else {
                "rust"
            },
            millis: started.elapsed().as_millis(),
        });
    }
    Ok(applied)
}
