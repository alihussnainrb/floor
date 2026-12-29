//! Floor data module: each project gets its own Postgres database and role (on the one server
//! that runs TimescaleDB, PostGIS and pgvector) and its own Valkey user, confined to keys and
//! channels that start with `<project>:`.
//!
//! Floor creates them, keeps their passwords sealed under the master key, and hands the
//! connection details to operators and to the project's own service clients.
//!
//! It also holds each project's durable KV namespace (in Floor's Postgres) and its blob prefix
//! in one S3-compatible bucket.

pub mod backups;
pub mod blob;
pub mod caches;
pub mod capped;
pub mod coord;
pub mod databases;
pub mod editor;
pub mod files_backup;
pub mod http;
pub mod ingest;
pub mod kv;
mod sql;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use anyhow::Context;
use floor_core::SecretBox;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[derive(Clone)]
pub struct DataState {
    /// Floor's own database (records of what was provisioned).
    pub db: PgPool,
    pub secrets: SecretBox,
    /// Admin connection to the Postgres server that holds project databases.
    pub postgres: PgPool,
    postgres_options: PgConnectOptions,
    /// `host:port` products use to reach that server.
    pub postgres_host: String,
    /// Admin connection to Valkey; `None` turns project caches off.
    pub valkey: Option<redis::Client>,
    pub valkey_host: String,
    /// `None` turns blob storage off.
    pub blob: Option<Arc<blob::Store>>,
    /// `None` turns backups off.
    pub backups: Option<Arc<backups::Backups>>,
    /// `None` leaves the projects' files with the one copy blob storage has.
    pub files_backup: Option<Arc<files_backup::Files>>,
    kv_reads: Arc<kv::Reads>,
    ingest: Arc<ingest::Ingest>,
    /// Keys per project prefix in Valkey, counted by the cache reconciler.
    cache_keys: Arc<RwLock<Option<HashMap<String, i64>>>>,
    /// Held while a cache user's ACL is written, so the reconciler never puts back a password
    /// that was rotated meanwhile.
    cache_writes: Arc<tokio::sync::Mutex<()>>,
    /// The SQL editor's writes waiting for a commit.
    pub(crate) editor: Arc<editor::Editor>,
    database_changed: Arc<OnceLock<DatabaseChanged>>,
}

/// Called with the project's slug once its database is made, has a new password, or is gone.
pub type DatabaseChanged = Arc<dyn Fn(&str) + Send + Sync>;

pub struct DataConfig<'a> {
    /// A role with CREATEDB and CREATEROLE; installing extensions needs a superuser.
    pub postgres_url: &'a str,
    /// Defaults to the host in `postgres_url`.
    pub postgres_host: Option<&'a str>,
    /// `redis://:password@host:port` as the `default` (admin) user.
    pub valkey_url: Option<&'a str>,
    /// Defaults to the host in `valkey_url`.
    pub valkey_host: Option<&'a str>,
    pub blob: Option<blob::BlobConfig<'a>>,
    /// Where pgBackRest keeps backups, as shown in the console; `None` turns backups off.
    pub backup_repository: Option<&'a str>,
    /// The bucket the projects' files are copied to, and the folder in it.
    pub files_backup: Option<(blob::BlobConfig<'a>, &'a str)>,
}

impl DataState {
    pub fn new(db: PgPool, secrets: SecretBox, cfg: DataConfig<'_>) -> anyhow::Result<Self> {
        let postgres_options: PgConnectOptions =
            cfg.postgres_url.parse().context("data.postgres_url")?;
        // Connect lazily: floord starts even if that server is down, and says so in the console.
        let postgres = PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(3))
            .connect_lazy_with(postgres_options.clone());
        let postgres_host = cfg.postgres_host.map(str::to_owned).unwrap_or_else(|| {
            format!(
                "{}:{}",
                postgres_options.get_host(),
                postgres_options.get_port()
            )
        });
        let valkey = cfg
            .valkey_url
            .map(redis::Client::open)
            .transpose()
            .context("data.valkey_url")?;
        let valkey_host = cfg
            .valkey_host
            .map(str::to_owned)
            .or_else(|| cfg.valkey_url.map(url_host))
            .unwrap_or_default();
        let blob = cfg
            .blob
            .as_ref()
            .map(blob::Store::new)
            .transpose()
            .context("data.blob")?;
        let files_backup = cfg
            .files_backup
            .as_ref()
            .map(|(to, prefix)| files_backup::Files::new(to, prefix))
            .transpose()
            .context("data.backups.files")?;
        Ok(Self {
            db,
            secrets,
            postgres,
            postgres_options,
            postgres_host,
            valkey,
            valkey_host,
            blob,
            backups: cfg.backup_repository.map(backups::Backups::new),
            files_backup,
            kv_reads: Arc::default(),
            ingest: Arc::default(),
            cache_keys: Arc::default(),
            cache_writes: Arc::default(),
            editor: Arc::default(),
            database_changed: Arc::default(),
        })
    }

    /// Who's told when a project's connection isn't what it was: what runs with it needs the new
    /// one. Only the first call counts.
    pub fn on_database_change(&self, f: DatabaseChanged) {
        let _ = self.database_changed.set(f);
    }

    pub(crate) fn database_changed(&self, project: &str) {
        if let Some(f) = self.database_changed.get() {
            f(project);
        }
    }

    /// Start the background work: cache users, expired KV entries, blob usage and lifecycle,
    /// scheduled backups, the ingest writer.
    pub fn spawn_workers(&self) {
        caches::spawn_reconciler(self.clone());
        kv::spawn_sweeper(self.clone());
        blob::spawn_workers(self.clone());
        backups::spawn_scheduler(self.clone());
        files_backup::spawn_worker(self.clone());
        ingest::spawn_writer(self.clone());
    }
}

/// `host:port` of a URL, without credentials or path.
fn url_host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    rest.split(['/', '?']).next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::url_host;

    #[test]
    fn hosts_drop_credentials_and_paths() {
        assert_eq!(url_host("redis://:p@ss@127.0.0.1:6379/0"), "127.0.0.1:6379");
        assert_eq!(url_host("redis://valkey:6379"), "valkey:6379");
    }
}
