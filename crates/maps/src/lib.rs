//! Inlights Maps on Floor. floord answers the version 1 API mapsd had (inlights-maps
//! docs/api.md) on its own hostname under `/maps` (`https://floor.inlights.ai/maps/v1/…`), and on
//! any maps hostnames configured, so a product changes nothing but its maps base URL:
//!
//! - map keys checked (the site a browser key comes from, its rate) and counted per day;
//! - `/v1/style.json` with every layer the key can see drawn on the basemap, our icons merged
//!   into its sprite;
//! - basemap tiles read straight from the map data's `area.pmtiles`, things tiles made by
//!   PostGIS (`maps.things`), fonts and sprites;
//! - place search, built from the map data's Photon dump (see [`places`]);
//! - routes forwarded to Valhalla;
//! - layers and things, their status and live values, sync, and the `/v1/live` stream; every
//!   change also reaches the owner's Floor project on the realtime hub.
//!
//! Operators manage owners, keys, layers and the platform's signals under `/v1/maps` on the
//! Floor API.

pub mod access;
pub mod admin;
pub mod api;
pub mod data;
pub mod error;
pub mod import;
pub mod keys;
pub mod layers;
pub mod live;
pub mod places;
pub mod seed;
pub mod service;
pub mod sprite;
pub mod style;
pub mod things;
pub mod upstream;
pub mod versions;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use floor_identity::IdentityState;
use floor_realtime::hub::Hub;
use sqlx::PgPool;

pub use error::MapsError;

/// Where Floor's own hostname answers the maps API: `/maps/v1/…` and `/maps/healthz`.
pub const PREFIX: &str = "/maps";

#[derive(Debug, Clone, Default)]
pub struct MapsConfig {
    /// Hostnames answered with the maps API, e.g. `maps.inlights.ai`.
    pub hostnames: Vec<String>,
    /// Floor's own hostnames, e.g. `floor.inlights.ai`: they answer the maps API under
    /// [`PREFIX`] (`https://floor.inlights.ai/maps/v1/style.json`), so maps need no hostname of
    /// their own.
    pub own_hosts: Vec<String>,
    /// What the style's URLs start with, e.g. `https://floor.inlights.ai/maps`.
    pub public_url: String,
    /// The map data (see [`data`]); unset serves things but no basemap.
    pub data_dir: Option<PathBuf>,
    pub valhalla_url: Option<String>,
    /// The Floor project whose blob storage holds map data versions (`maps-data/<version>.tar`).
    pub data_project: Option<String>,
    /// Containers restarted after switching map data (Valhalla reads it at start).
    pub restart: Vec<String>,
    /// The container engine's API for those restarts; unset: Podman's socket or Docker's.
    pub container_socket: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Owner {
    pub id: String,
    pub name: String,
    /// The Floor project's slug, when the owner is one.
    pub project: Option<String>,
}

#[derive(Default)]
pub struct Owners {
    by_id: RwLock<HashMap<String, Owner>>,
}

impl Owners {
    pub async fn load(&self, db: &PgPool) -> sqlx::Result<()> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT o.id, o.name, p.slug FROM maps.owners o
               LEFT JOIN core.projects p ON p.id = o.project_id",
        )
        .fetch_all(db)
        .await?;
        *self.by_id.write().expect("owners lock") = rows
            .into_iter()
            .map(|(id, name, project)| (id.clone(), Owner { id, name, project }))
            .collect();
        Ok(())
    }

    pub fn project_of(&self, owner: &str) -> Option<String> {
        self.by_id
            .read()
            .expect("owners lock")
            .get(owner)
            .and_then(|o| o.project.clone())
    }

    pub fn all(&self) -> Vec<Owner> {
        let mut v: Vec<Owner> = self
            .by_id
            .read()
            .expect("owners lock")
            .values()
            .cloned()
            .collect();
        v.sort_by(|a, b| {
            (b.id == layers::PLATFORM)
                .cmp(&(a.id == layers::PLATFORM))
                .then(a.name.cmp(&b.name))
        });
        v
    }
}

#[derive(Clone)]
pub struct MapsState {
    pub db: PgPool,
    pub identity: IdentityState,
    pub config: Arc<MapsConfig>,
    pub registry: Arc<layers::Registry>,
    pub owners: Arc<Owners>,
    pub keys: keys::KeyCache,
    pub usage: keys::Usage,
    pub broker: Arc<live::Broker>,
    pub data: Arc<data::MapData>,
    pub upstreams: upstream::Upstreams,
    pub hub: Option<Arc<Hub>>,
    /// Blob storage, for fetching map data versions.
    pub blob: Option<floor_data::DataState>,
    pub switching: versions::Progress,
    /// Place search, built from each map data version.
    pub places: Arc<places::Manager>,
}

impl MapsState {
    pub fn new(db: PgPool, identity: IdentityState, mut config: MapsConfig) -> Self {
        config.hostnames = config
            .hostnames
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        config.own_hosts = config
            .own_hosts
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        config.public_url = config.public_url.trim_end_matches('/').to_owned();
        Self {
            data: Arc::new(data::MapData::new(config.data_dir.clone())),
            upstreams: upstream::Upstreams::new(config.valhalla_url.clone()),
            places: Arc::default(),
            db,
            identity,
            config: Arc::new(config),
            registry: Arc::default(),
            owners: Arc::default(),
            keys: keys::KeyCache::default(),
            usage: keys::Usage::default(),
            broker: Arc::default(),
            hub: None,
            blob: None,
            switching: versions::Progress::default(),
        }
    }

    /// Changes also go to the owner's project on the realtime hub.
    pub fn with_hub(mut self, hub: Arc<Hub>) -> Self {
        self.hub = Some(hub);
        self
    }

    /// Map data versions come from this blob storage.
    pub fn with_blob(mut self, data: floor_data::DataState) -> Self {
        self.blob = Some(data);
        self
    }

    /// A maps hostname: everything on it is the maps API.
    pub fn serves(&self, host: &str) -> bool {
        self.config.hostnames.iter().any(|h| h == host)
    }

    /// Floor's own hostname: the maps API is under [`PREFIX`] there.
    pub fn serves_under_prefix(&self, host: &str) -> bool {
        self.config.own_hosts.iter().any(|h| h == host)
    }

    /// Loads layers, owners and keys, then keeps usage written and history pruned.
    pub async fn start(&self) -> anyhow::Result<()> {
        // Have place search ready before the first query (built once per map data version).
        // Opening it (or starting its build) happens off the startup path.
        if let Ok(v) = self.data.current().await {
            let places = self.places.clone();
            tokio::spawn(async move {
                let _ = places.get(&v.dir).await;
            });
        }
        self.registry.load(&self.db).await?;
        self.owners.load(&self.db).await?;
        self.keys.load(&self.db).await?;
        let s = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut n: u64 = 0;
            loop {
                tick.tick().await;
                n += 1;
                if let Err(e) = s.usage.flush(&s.db).await {
                    tracing::warn!(error = %e, "maps usage: flush failed, kept for the next");
                }
                // Also picks up what another process changed (an import).
                if let Err(e) = s.keys.load(&s.db).await {
                    tracing::warn!(error = %e, "maps keys: reload failed");
                }
                let _ = s.owners.load(&s.db).await;
                let _ = s.registry.load(&s.db).await;
                if n % 60 == 1
                    && let Err(e) = s.prune_history().await
                {
                    tracing::warn!(error = %e, "maps history: prune failed");
                }
            }
        });
        Ok(())
    }
}

/// The container engine's Docker-compatible API: `socket` when set (`unix:///run/podman/podman.sock`,
/// a bare socket path, or `http://host:port`); else Podman's system socket when there is one (no
/// daemon to keep running: systemd starts the API on demand); else Docker's usual place.
pub fn connect_engine(socket: Option<&str>) -> Result<bollard::Docker, bollard::errors::Error> {
    const PODMAN: &str = "/run/podman/podman.sock";
    let found = socket.map(str::to_owned).or_else(|| {
        std::path::Path::new(PODMAN)
            .exists()
            .then(|| format!("unix://{PODMAN}"))
    });
    match found.as_deref() {
        Some(s) if s.starts_with("http://") || s.starts_with("tcp://") => {
            bollard::Docker::connect_with_http(s, 120, bollard::API_DEFAULT_VERSION)
        }
        Some(s) => bollard::Docker::connect_with_socket(
            s.strip_prefix("unix://").unwrap_or(s),
            120,
            bollard::API_DEFAULT_VERSION,
        ),
        None => bollard::Docker::connect_with_local_defaults(),
    }
}
