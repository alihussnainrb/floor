//! Where the CLI keeps its endpoint and token: `<config dir>/floor/credentials.toml`
//! (`~/.config/floor` on Linux, `%APPDATA%\floor` on Windows).

use std::path::PathBuf;

use anyhow::Context;
use serde::{Deserialize, Serialize};

pub const DEFAULT_ENDPOINT: &str = "https://app.usefloor.dev";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Credentials {
    pub endpoint: Option<String>,
    pub token: Option<String>,
}

fn path() -> anyhow::Result<PathBuf> {
    let dir = dirs::config_dir().context("no config directory on this system")?;
    Ok(dir.join("floor").join("credentials.toml"))
}

impl Credentials {
    pub fn load() -> anyhow::Result<Self> {
        let path = path()?;
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("reading {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self) -> anyhow::Result<PathBuf> {
        let path = path()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Created private, not made private after the token is already in it.
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .open(&path)
            .with_context(|| format!("writing {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // An older file keeps its mode through `open`: tighten it too.
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        std::io::Write::write_all(&mut file, toml::to_string(self)?.as_bytes())?;
        Ok(path)
    }
}
