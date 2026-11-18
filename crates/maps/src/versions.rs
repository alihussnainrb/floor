//! Map data versions. The monthly build (inlights-maps `build/build-data.sh`, on a GitHub
//! runner) packs one version as a tar of its files and uploads it to the blob storage of the
//! maps data project, as `maps-data/<version>.tar` (or `.tar.gz`):
//!
//! ```sh
//! tar -C out/2026-12-01 -cf 2026-12-01.tar .
//! floor storage put <data project> maps-data/2026-12-01.tar 2026-12-01.tar
//! ```
//!
//! Using a version downloads and unpacks it beside the others in `data_dir`, points `current` at
//! it, keeps the previous one for a rollback, removes older ones, and restarts the map daemons
//! (Valhalla reads its data only at start). Place search is indexed from the version first.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use time::OffsetDateTime;

use crate::MapsState;
use crate::error::MapsError;

pub const PREFIX: &str = "maps-data/";

#[derive(Debug, Clone, Serialize)]
pub struct Switching {
    pub version: String,
    /// downloading, unpacking, indexing search, switching, restarting, done or failed.
    pub stage: &'static str,
    pub bytes: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
}

pub type Progress = Arc<Mutex<Option<Switching>>>;

#[derive(Debug, Serialize)]
pub struct Listing {
    pub current: Option<String>,
    /// On this server, newest first.
    pub local: Vec<String>,
    /// In blob storage: (version, archive key, size).
    pub stored: Vec<Stored>,
    pub switching: Option<Switching>,
    pub data_project: Option<String>,
    /// Why the versions in blob storage couldn't be listed (the data project is gone, or blob
    /// storage doesn't answer). The ones on this server are still listed.
    pub stored_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Stored {
    pub version: String,
    pub key: String,
    pub size: u64,
    pub last_modified: Option<String>,
}

pub fn valid_version(v: &str) -> bool {
    (1..=64).contains(&v.len())
        && !v.starts_with('.')
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && v != "current"
}

/// The version an archive key names: `maps-data/2026-12-01.tar.gz` → `2026-12-01`.
fn version_of(key: &str) -> Option<String> {
    let name = key.strip_prefix(PREFIX)?;
    let v = name
        .strip_suffix(".tar.gz")
        .or_else(|| name.strip_suffix(".tgz"))
        .or_else(|| name.strip_suffix(".tar"))?;
    valid_version(v).then(|| v.to_owned())
}

/// The name `current` points at, if any.
pub fn current_name(dir: &Path) -> Option<String> {
    let current = dir.join("current");
    if let Ok(t) = std::fs::read_link(&current) {
        return t.file_name().map(|n| n.to_string_lossy().into_owned());
    }
    if current.is_dir() {
        return current
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    }
    std::fs::read_to_string(dir.join("current-version"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| valid_version(s))
}

fn local_versions(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| valid_version(n))
        .collect();
    out.sort_by(|a, b| b.cmp(a));
    out
}

/// Points `current` at `version`: a symlink swapped in by rename, or (where symlinks are not
/// allowed, as on Windows without developer mode) a `current-version` file naming it (a name that differs from `current` even where case is ignored).
fn point_current(dir: &Path, version: &str) -> std::io::Result<()> {
    let next = dir.join("current.next");
    let _ = std::fs::remove_file(&next);
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(version, &next);
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(version, &next);
    match linked {
        Ok(()) => {
            #[cfg(windows)]
            {
                // A directory symlink goes with remove_dir there.
                let _ = std::fs::remove_dir(dir.join("current"));
            }
            std::fs::rename(&next, dir.join("current"))?;
            let _ = std::fs::remove_file(dir.join("current-version"));
            Ok(())
        }
        Err(_) => {
            let tmp = dir.join("current-version.next");
            std::fs::write(&tmp, version)?;
            std::fs::rename(&tmp, dir.join("current-version"))
        }
    }
}

/// Unpacks a `.tar` or `.tar.gz` into `into`, refusing paths that would leave it.
fn unpack(archive: &Path, into: &Path) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut head = [0u8; 2];
    {
        use std::io::Read;
        let mut g = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let _ = g.read(&mut head);
    }
    let reader: Box<dyn std::io::Read> = if head == [0x1f, 0x8b] {
        Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f)))
    } else {
        Box::new(std::io::BufReader::new(f))
    };
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(reader);
    for entry in tar.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        // Files and folders only: a symlink (or hard link) in map data could point the public
        // fonts and data routes at anything on the server, floord's config included.
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(format!(
                "the archive has a {kind:?} entry ({}); map data holds only files and folders",
                entry
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ));
        }
        // unpack_in refuses `..` and absolute paths, and returns false for them.
        if !entry.unpack_in(into).map_err(|e| e.to_string())? {
            return Err(format!(
                "the archive has a path outside itself: {}",
                entry
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ));
        }
    }
    if !into.join("assets").join("style.json").is_file() {
        return Err("the archive has no assets/style.json at its root".into());
    }
    Ok(())
}

impl MapsState {
    fn data_dir(&self) -> Result<PathBuf, MapsError> {
        self.config.data_dir.clone().ok_or_else(|| {
            MapsError::new(
                409,
                "no_data_dir",
                "maps.data_dir is not set on this server.",
            )
        })
    }

    fn data_project(&self) -> Result<(&floor_data::DataState, &str), MapsError> {
        match (&self.blob, self.config.data_project.as_deref()) {
            (Some(b), Some(p)) => Ok((b, p)),
            _ => Err(MapsError::new(
                409,
                "no_data_project",
                "maps.data_project and blob storage are needed to fetch map data.",
            )),
        }
    }

    pub async fn versions(&self) -> Result<Listing, MapsError> {
        let dir = self.data_dir()?;
        let mut stored = Vec::new();
        let mut stored_error = None;
        if let Ok((blob, project)) = self.data_project() {
            let mut after: Option<String> = None;
            loop {
                let page = match floor_data::blob::list(
                    blob,
                    project,
                    Some(PREFIX),
                    after.as_deref(),
                    Some(1000),
                )
                .await
                {
                    Ok(page) => page,
                    Err(floor_core::Error::NotFound(_)) => {
                        stored_error = Some(format!(
                            "maps.data_project is {project}, but Floor has no project {project};                              create it, or change maps.data_project"
                        ));
                        stored.clear();
                        break;
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "listing map data in blob storage");
                        stored_error = Some(format!("blob storage didn't answer: {e}"));
                        stored.clear();
                        break;
                    }
                };
                for o in page.objects {
                    if let Some(version) = version_of(&o.key) {
                        stored.push(Stored {
                            version,
                            key: o.key,
                            size: o.size,
                            last_modified: o.last_modified,
                        });
                    }
                }
                match page.next {
                    Some(n) => after = Some(n),
                    None => break,
                }
            }
            stored.sort_by(|a, b| b.version.cmp(&a.version));
        }
        Ok(Listing {
            current: current_name(&dir),
            local: local_versions(&dir),
            stored,
            switching: self.switching.lock().expect("switching lock").clone(),
            data_project: self.config.data_project.clone(),
            stored_error,
        })
    }

    /// Starts using `version`: fetched from blob storage unless it is already on this server.
    /// Runs in the background; [`Self::versions`] shows how far it got.
    pub async fn use_version(&self, version: &str) -> Result<Switching, MapsError> {
        if !valid_version(version) {
            return Err(MapsError::new(
                422,
                "refused",
                "That is not a map data version.",
            ));
        }
        let dir = self.data_dir()?;
        // Take the slot now, under the same lock as the check, so two quick calls can't both
        // start; it's given back below if this one can't go ahead.
        {
            let mut g = self.switching.lock().expect("switching lock");
            if let Some(s) = g.as_ref()
                && s.finished_at.is_none()
            {
                return Err(MapsError::new(
                    409,
                    "busy",
                    format!("Version {} is being switched to already.", s.version),
                ));
            }
            *g = Some(Switching {
                version: version.to_owned(),
                stage: "switching",
                bytes: 0,
                total: None,
                error: None,
                started_at: OffsetDateTime::now_utc(),
                finished_at: None,
            });
        }
        let release = |s: &Self| *s.switching.lock().expect("switching lock") = None;
        let local = dir
            .join(version)
            .join("assets")
            .join("style.json")
            .is_file();
        let key = if local {
            None
        } else {
            let listing = match self.versions().await {
                Ok(l) => l,
                Err(e) => {
                    release(self);
                    return Err(e);
                }
            };
            match listing.stored.into_iter().find(|s| s.version == version) {
                Some(s) => Some(s.key),
                None => {
                    release(self);
                    return Err(MapsError::new(
                        404,
                        "not_found",
                        format!("There is no map data {version}."),
                    ));
                }
            }
        };
        let start = Switching {
            version: version.to_owned(),
            stage: if local { "switching" } else { "downloading" },
            bytes: 0,
            total: None,
            error: None,
            started_at: OffsetDateTime::now_utc(),
            finished_at: None,
        };
        *self.switching.lock().expect("switching lock") = Some(start.clone());
        let s = self.clone();
        let version = version.to_owned();
        tokio::spawn(async move {
            let res = s.switch(&dir, &version, key.as_deref()).await;
            // Whatever happened, no half-downloaded or half-unpacked gigabytes stay behind.
            let _ = tokio::fs::remove_file(dir.join(format!(".{version}.download"))).await;
            let _ = tokio::fs::remove_dir_all(dir.join(format!(".{version}.partial"))).await;
            let mut g = s.switching.lock().expect("switching lock");
            if let Some(p) = g.as_mut() {
                p.finished_at = Some(OffsetDateTime::now_utc());
                match res {
                    Ok(()) => p.stage = "done",
                    Err(e) => {
                        tracing::warn!(version = %p.version, error = %e, "switching map data failed");
                        p.stage = "failed";
                        p.error = Some(e);
                    }
                }
            }
        });
        Ok(start)
    }

    fn stage(&self, stage: &'static str) {
        if let Some(p) = self.switching.lock().expect("switching lock").as_mut() {
            p.stage = stage;
        }
    }

    async fn switch(&self, dir: &Path, version: &str, key: Option<&str>) -> Result<(), String> {
        let target = dir.join(version);
        if let Some(key) = key {
            let (blob, project) = self.data_project().map_err(|e| e.message)?;
            let download = dir.join(format!(".{version}.download"));
            let progress = self.switching.clone();
            floor_data::blob::download_to_file(blob, project, key, &download, move |n, total| {
                if let Some(p) = progress.lock().expect("switching lock").as_mut() {
                    p.bytes = n;
                    p.total = total;
                }
            })
            .await
            .map_err(|e| format!("downloading {key}: {e}"))?;
            self.stage("unpacking");
            let partial = dir.join(format!(".{version}.partial"));
            let _ = tokio::fs::remove_dir_all(&partial).await;
            let (d, p) = (download.clone(), partial.clone());
            tokio::task::spawn_blocking(move || unpack(&d, &p))
                .await
                .map_err(|e| e.to_string())??;
            let _ = tokio::fs::remove_file(&download).await;
            if target.exists() {
                tokio::fs::remove_dir_all(&target)
                    .await
                    .map_err(|e| format!("replacing {}: {e}", target.display()))?;
            }
            tokio::fs::rename(&partial, &target)
                .await
                .map_err(|e| format!("moving the new version in place: {e}"))?;
        }
        // Place search for the new version, before it goes live (a minute or two).
        if !crate::places::is_built(&target) {
            self.stage("indexing search");
            if let Err(e) = crate::places::prepare(&target).await {
                // Maps still switch; search for this version is retried on its first query.
                tracing::warn!(%version, error = %e, "indexing place search failed");
            }
        }
        self.stage("switching");
        let previous = current_name(dir);
        point_current(dir, version).map_err(|e| format!("pointing current at {version}: {e}"))?;
        self.data.forget().await;
        // Keep the previous version for a rollback; ones older than both go (versions are dates).
        if let Some(previous) = previous.filter(|p| p != version) {
            let keep_from = previous.as_str().min(version);
            for old in local_versions(dir) {
                if old.as_str() < keep_from {
                    let _ = tokio::fs::remove_dir_all(dir.join(&old)).await;
                }
            }
        }
        if !self.config.restart.is_empty() {
            self.stage("restarting");
            self.restart_daemons().await?;
        }
        tracing::info!(%version, "map data switched");
        Ok(())
    }

    async fn restart_daemons(&self) -> Result<(), String> {
        let docker = crate::connect_engine(self.config.container_socket.as_deref())
            .map_err(|e| format!("container engine: {e}"))?;
        for name in &self.config.restart {
            docker
                .restart_container(name, None)
                .await
                .map_err(|e| format!("restarting {name}: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_archives() {
        assert_eq!(
            version_of("maps-data/2026-12-01.tar").as_deref(),
            Some("2026-12-01")
        );
        assert_eq!(
            version_of("maps-data/2026-12-01.tar.gz").as_deref(),
            Some("2026-12-01")
        );
        assert_eq!(version_of("maps-data/x/../y.tar"), None);
        assert_eq!(version_of("maps-data/notes.txt"), None);
        assert!(!valid_version("current"));
        assert!(!valid_version(".hidden"));
    }

    #[test]
    fn current_moves_between_versions() {
        let dir =
            std::env::temp_dir().join(format!("floor-maps-v-{}", uuid::Uuid::now_v7().simple()));
        for v in ["2026-10-01", "2026-11-01"] {
            std::fs::create_dir_all(dir.join(v)).unwrap();
            std::fs::write(dir.join(v).join("area.json"), v).unwrap();
        }
        point_current(&dir, "2026-10-01").unwrap();
        assert_eq!(current_name(&dir).as_deref(), Some("2026-10-01"));
        point_current(&dir, "2026-11-01").unwrap();
        assert_eq!(current_name(&dir).as_deref(), Some("2026-11-01"));
        assert_eq!(local_versions(&dir), ["2026-11-01", "2026-10-01"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
