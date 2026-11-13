//! The map data: one version of the monthly OpenStreetMap build on local disk.
//!
//! ```text
//! <data_dir>/current -> <version>/      (or <data_dir> itself is the version)
//!   area.pmtiles     the basemap, served as /v1/tiles/area/{z}/{x}/{y}
//!   area.json        {"version", "name", "bbox"}
//!   aliases.json     place names people use
//!   lights.json      OpenStreetMap's traffic signals, for seeding maps.signals
//!   assets/          style.json (a template), fonts/, sprites/v4/light*
//! ```
//!
//! floord looks at it at most every 30 seconds, so pointing `current` at a new version takes
//! effect without a restart.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use pmtiles::{AsyncPmTilesReader, FileBackend, HashMapCache};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::sprite::{self, SpriteSet};

const LOOK_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Area {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub bbox: [f64; 4],
}

pub type Tiles = AsyncPmTilesReader<FileBackend, HashMapCache>;

pub struct Version {
    pub dir: PathBuf,
    pub area: Area,
    /// style.json with its placeholders still in.
    pub style: String,
    /// Sprite names, to know which icons the style may ask for.
    pub icons: HashSet<String>,
    pub font: Vec<Value>,
    pub sprite: Option<Arc<SpriteSet>>,
    pub sprite_error: Option<String>,
    pub tiles: Option<Arc<Tiles>>,
    pub tiles_error: Option<String>,
    style_modified: Option<SystemTime>,
    sprite_key: String,
}

impl Version {
    /// A file in this version, or None when `rel` would leave it.
    pub fn path(&self, rel: &str) -> Option<PathBuf> {
        let rel = Path::new(rel);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        // Resolved, and still inside the version: a link can't lead out of it.
        let full = self.dir.join(rel).canonicalize().ok()?;
        full.starts_with(&self.dir).then_some(full)
    }
}

struct Cached {
    version: Arc<Version>,
    looked: Instant,
}

pub struct MapData {
    dir: Option<PathBuf>,
    cached: Mutex<Option<Cached>>,
}

fn target(dir: &Path) -> std::io::Result<PathBuf> {
    let current = dir.join("current");
    if current.is_dir() {
        return current.canonicalize();
    }
    // Where symlinks are not allowed (Windows without developer mode), a file names it.
    if let Ok(name) = std::fs::read_to_string(dir.join("current-version")) {
        let name = name.trim();
        if crate::versions::valid_version(name) {
            return dir.join(name).canonicalize();
        }
    }
    dir.canonicalize()
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl MapData {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            cached: Mutex::new(None),
        }
    }

    pub fn configured(&self) -> bool {
        self.dir.is_some()
    }

    /// Look again on the next request (a new version was just switched to).
    pub async fn forget(&self) {
        if let Some(c) = self.cached.lock().await.as_mut() {
            c.looked = Instant::now() - LOOK_EVERY;
        }
    }

    /// The current version, or why there is none.
    pub async fn current(&self) -> Result<Arc<Version>, String> {
        let Some(dir) = &self.dir else {
            return Err("maps.data_dir is not set".into());
        };
        let mut g = self.cached.lock().await;
        if let Some(c) = g.as_ref()
            && c.looked.elapsed() < LOOK_EVERY
        {
            return Ok(c.version.clone());
        }
        let dir_now = target(dir).map_err(|e| format!("map data at {}: {e}", dir.display()))?;
        let style_path = dir_now.join("assets").join("style.json");
        if let Some(c) = g.as_mut()
            && c.version.dir == dir_now
            && c.version.style_modified == modified(&style_path)
            && c.version.sprite_key == sprite::sprite_key(&sprite_dir(&dir_now))
        {
            c.looked = Instant::now();
            return Ok(c.version.clone());
        }
        let previous_sprite = g.as_ref().and_then(|c| c.version.sprite.clone());
        let version = Arc::new(load(dir_now, previous_sprite).await?);
        *g = Some(Cached {
            version: version.clone(),
            looked: Instant::now(),
        });
        Ok(version)
    }
}

fn sprite_dir(dir: &Path) -> PathBuf {
    dir.join("assets").join("sprites").join("v4")
}

async fn load(dir: PathBuf, previous_sprite: Option<Arc<SpriteSet>>) -> Result<Version, String> {
    let style_path = dir.join("assets").join("style.json");
    let style = tokio::fs::read_to_string(&style_path)
        .await
        .map_err(|e| format!("the map data has no style ({}): {e}", style_path.display()))?;
    let area = match tokio::fs::read(dir.join("area.json")).await {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(_) => Area::default(),
    };
    let sdir = sprite_dir(&dir);
    let mut icons: HashSet<String> = match tokio::fs::read(sdir.join("light.json")).await {
        Ok(b) => serde_json::from_slice::<serde_json::Map<String, Value>>(&b)
            .map(|m| m.into_iter().map(|(k, _)| k).collect())
            .unwrap_or_default(),
        Err(_) => HashSet::new(),
    };
    let key = sprite::sprite_key(&sdir);
    let sprite_key = key.clone();
    let (sprite, sprite_error) = match previous_sprite.filter(|s| s.key == key) {
        Some(s) => (Some(s), None),
        None => match tokio::task::spawn_blocking(move || sprite::build(&sdir)).await {
            Ok(Ok(s)) => {
                tracing::info!(name = %s.name, icons = s.names.len(), "sprite merged with our icons");
                (Some(Arc::new(s)), None)
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "our icons could not be merged into the sprite; the data's own is served");
                (None, Some(e))
            }
            Err(e) => (None, Some(e.to_string())),
        },
    };
    if let Some(s) = &sprite {
        icons = s.names.clone();
    }
    let pm = dir.join("area.pmtiles");
    let (tiles, tiles_error) = match AsyncPmTilesReader::new_with_path_and_cache(
        &pm,
        HashMapCache::default(),
    )
    .await
    {
        Ok(r) => (Some(Arc::new(r)), None),
        Err(e) => {
            tracing::warn!(path = %pm.display(), error = %e, "no basemap tiles in this map data");
            (None, Some(e.to_string()))
        }
    };
    tracing::info!(dir = %dir.display(), version = %area.version, "map data loaded");
    Ok(Version {
        font: crate::style::first_font(&style),
        style_modified: modified(&style_path),
        sprite_key,
        dir,
        area,
        style,
        icons,
        sprite,
        sprite_error,
        tiles,
        tiles_error,
    })
}
