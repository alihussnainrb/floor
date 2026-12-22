//! The `.floor` release file: one file holding everything a push ships, built in CI (or on a
//! laptop) by `floor build` and uploaded to Floor by `floor deploy`.
//!
//! It's a tar archive:
//!
//! ```text
//! sac-1.4.2+3f2c1ab.floor
//! ├── floor.json                 the manifest: what this is, and each part's SHA-256
//! ├── sites/dashboard.tar.gz     a site's built files
//! └── apps/api.tar.gz            an app's built files (a binary, or a bundle and its runtime)
//! ```
//!
//! Parts are compressed on their own, so the archive itself isn't. Reading checks every part
//! against the manifest: a part that's missing, extra, renamed or changed fails the whole file.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::api::{DeployKind, DeployTargetSpec};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The manifest's name inside the archive.
pub const MANIFEST: &str = "floor.json";

/// The format this crate writes and reads.
pub const FORMAT: u32 = 1;

/// The largest `.floor` file Floor takes.
pub const MAX_SIZE: u64 = 2 * 1024 * 1024 * 1024;

/// `floor.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// `floor.toml`'s project (an environment deploys it as `sac-staging`).
    pub project: String,
    /// `sac-1.4.2+3f2c1ab`: the file's name without `.floor`.
    pub release: String,
    /// `floor.toml`'s `version`, or `git describe`'s.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub author: String,
    /// The CI run that built it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_url: Option<String>,
    /// RFC 3339.
    #[serde(default)]
    pub built_at: String,
    pub targets: Vec<Target>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub spec: DeployTargetSpec,
    /// Where its part is in the archive, e.g. `apps/api.tar.gz`.
    pub part: String,
    pub sha256: String,
    pub size: u64,
}

/// Where a target's part goes: `sites/<name>.tar.gz` or `apps/<name>.tar.gz`.
pub fn part_path(kind: DeployKind, name: &str) -> String {
    match kind {
        DeployKind::Site => format!("sites/{name}.tar.gz"),
        DeployKind::App => format!("apps/{name}.tar.gz"),
    }
}

/// `sac` and `1.4.2+3f2c1ab` → `sac-1.4.2+3f2c1ab`, keeping only what's safe in a file name.
pub fn release_name(project: &str, version: &str) -> String {
    let clean: String = version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{project}-{}", clean.trim_matches('-'))
}

fn sha256_file(path: &Path) -> anyhow::Result<(String, u64)> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        h.update(&buf[..n]);
    }
    Ok((hex::encode(h.finalize()), size))
}

/// Builds a `.floor` file from parts already on disk.
#[derive(Default)]
pub struct Builder {
    parts: Vec<(DeployTargetSpec, DeployKind, PathBuf)>,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// A target and the file that is its part (a `.tar.gz`).
    pub fn add(&mut self, spec: DeployTargetSpec, file: PathBuf) -> anyhow::Result<()> {
        let kind = spec
            .kind
            .with_context(|| format!("target {}: no kind", spec.name))?;
        if self.parts.iter().any(|(s, ..)| s.name == spec.name) {
            bail!("two targets are named {}", spec.name);
        }
        self.parts.push((spec, kind, file));
        Ok(())
    }

    /// Write the file: the manifest first, then each part. `manifest.targets` is filled in.
    pub fn write(self, mut manifest: Manifest, out: &Path) -> anyhow::Result<Manifest> {
        manifest.format = FORMAT;
        manifest.targets.clear();
        for (spec, kind, file) in &self.parts {
            let (sha256, size) = sha256_file(file)?;
            manifest.targets.push(Target {
                part: part_path(*kind, &spec.name),
                spec: spec.clone(),
                sha256,
                size,
            });
        }
        let f = File::create(out).with_context(|| format!("creating {}", out.display()))?;
        let mut tar = tar::Builder::new(f);
        let json = serde_json::to_vec_pretty(&manifest)?;
        let mut header = tar::Header::new_gnu();
        header.set_size(json.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, MANIFEST, json.as_slice())?;
        for (t, (_, _, file)) in manifest.targets.iter().zip(&self.parts) {
            let mut f = File::open(file)?;
            let mut header = tar::Header::new_gnu();
            header.set_size(t.size);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, &t.part, &mut f)?;
        }
        tar.into_inner()?.flush()?;
        Ok(manifest)
    }
}

/// What an archive may spend on an entry's headers: its name, and what else tar says about it.
const MAX_HEADERS: u64 = 64 * 1024;

/// A reader that stops at what [`entries`] allows for the entry being read.
pub struct Allowed<R> {
    inner: R,
    left: Rc<Cell<u64>>,
}

impl<R: Read> Read for Allowed<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.left.get();
        if left == 0 && !buf.is_empty() {
            return Err(std::io::Error::other("a file's name in it is too long"));
        }
        let most = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..most])?;
        self.left.set(left - n as u64);
        Ok(n)
    }
}

/// Calls `each` with every entry of a tar archive someone else made. The `tar` crate keeps long
/// names and extended headers in memory whole, as long as they say they are: a small compressed
/// archive could claim gigabytes and take floord down. Here an entry with headers past
/// 64 KB is refused.
pub fn entries<R: Read>(
    archive: R,
    mut each: impl FnMut(&mut tar::Entry<'_, Allowed<R>>) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let left = Rc::new(Cell::new(MAX_HEADERS));
    let mut archive = tar::Archive::new(Allowed {
        inner: archive,
        left: left.clone(),
    });
    for entry in archive.entries()? {
        let mut entry = entry?;
        // The bytes it takes in the archive: a sparse file is larger once unpacked.
        let stored = if entry.header().entry_type().is_gnu_sparse() {
            entry.header().entry_size()?
        } else {
            entry.size()
        };
        left.set(stored);
        each(&mut entry)?;
        // What `each` left unread is skipped before the next entry's headers.
        left.set(left.get().saturating_add(MAX_HEADERS));
    }
    Ok(())
}

/// Just the manifest of a `.floor` file (it comes first), without unpacking the rest.
pub fn read_manifest(file: &Path) -> anyhow::Result<Manifest> {
    let f = File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let mut archive = tar::Archive::new(f);
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()?.to_string_lossy() == MANIFEST {
            let mut json = Vec::new();
            entry.read_to_end(&mut json)?;
            return serde_json::from_slice(&json).context("reading floor.json");
        }
    }
    bail!("{} has no floor.json", file.display())
}

/// A `.floor` file unpacked into a folder and checked.
#[derive(Debug)]
pub struct Unpacked {
    pub manifest: Manifest,
    /// Each target's part, by target name.
    pub parts: BTreeMap<String, PathBuf>,
}

/// Unpack `file` into `dir` (which should be empty) and check it: a manifest of this format,
/// exactly the parts it lists, each with its size and SHA-256.
pub fn unpack(file: &Path, dir: &Path) -> anyhow::Result<Unpacked> {
    let f = File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let mut manifest: Option<Manifest> = None;
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    entries(f, |entry| {
        if entry.header().entry_type() != tar::EntryType::Regular {
            bail!("a .floor file holds only files");
        }
        let path = entry.path()?.to_string_lossy().into_owned();
        if path == MANIFEST {
            if entry.size() > 1024 * 1024 {
                bail!("floor.json is too big");
            }
            let mut json = Vec::new();
            entry.read_to_end(&mut json)?;
            let m: Manifest = serde_json::from_slice(&json).context("reading floor.json")?;
            if m.format != FORMAT {
                bail!(
                    "this .floor file is format {}; this Floor reads format {FORMAT}",
                    m.format
                );
            }
            manifest = Some(m);
            return Ok(());
        }
        let ok = path.split_once('/').is_some_and(|(folder, name)| {
            matches!(folder, "sites" | "apps")
                && !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.'))
                && !name.starts_with('.')
                && !name.contains("..")
        });
        if !ok || found.contains_key(&path) {
            bail!("unexpected {path:?} in the .floor file");
        }
        let to = dir.join(path.replace('/', "_"));
        let mut out = File::create(&to)?;
        std::io::copy(entry, &mut out)?;
        found.insert(path, to);
        Ok(())
    })?;
    let manifest = manifest.context("the .floor file has no floor.json")?;
    let mut parts = BTreeMap::new();
    for t in &manifest.targets {
        let kind = t
            .spec
            .kind
            .with_context(|| format!("target {}: no kind", t.spec.name))?;
        if t.part != part_path(kind, &t.spec.name) {
            bail!(
                "target {}: its part should be {}",
                t.spec.name,
                part_path(kind, &t.spec.name)
            );
        }
        let file = found
            .remove(&t.part)
            .with_context(|| format!("{} is missing", t.part))?;
        let (sha256, size) = sha256_file(&file)?;
        if sha256 != t.sha256 || size != t.size {
            bail!("{} isn't what floor.json says (size or SHA-256)", t.part);
        }
        if parts.insert(t.spec.name.clone(), file).is_some() {
            bail!("two targets are named {}", t.spec.name);
        }
    }
    if let Some(extra) = found.keys().next() {
        bail!("{extra} isn't in floor.json");
    }
    Ok(Unpacked { manifest, parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, kind: DeployKind) -> DeployTargetSpec {
        DeployTargetSpec {
            name: name.into(),
            kind: Some(kind),
            ..Default::default()
        }
    }

    fn manifest() -> Manifest {
        Manifest {
            format: 0,
            project: "sac".into(),
            release: release_name("sac", "1.4.2+3f2c1ab"),
            version: "1.4.2".into(),
            commit: "3f2c1ab".into(),
            branch: "main".into(),
            message: "x".into(),
            author: "a".into(),
            ci_url: None,
            built_at: "2026-11-15T00:00:00Z".into(),
            targets: Vec::new(),
        }
    }

    #[test]
    fn round_trip_and_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site.tar.gz");
        std::fs::write(&site, b"site bytes").unwrap();
        let app = dir.path().join("app.tar.gz");
        std::fs::write(&app, b"app bytes").unwrap();
        let mut b = Builder::new();
        b.add(spec("dash", DeployKind::Site), site).unwrap();
        b.add(spec("api", DeployKind::App), app).unwrap();
        assert!(
            b.add(spec("dash", DeployKind::App), dir.path().join("x"))
                .is_err()
        );
        let file = dir.path().join("sac-1.4.2+3f2c1ab.floor");
        let m = b.write(manifest(), &file).unwrap();
        assert_eq!(m.release, "sac-1.4.2+3f2c1ab");
        assert_eq!(m.targets[0].part, "sites/dash.tar.gz");

        let out = tempfile::tempdir().unwrap();
        let u = unpack(&file, out.path()).unwrap();
        assert_eq!(u.manifest, m);
        assert_eq!(std::fs::read(&u.parts["dash"]).unwrap(), b"site bytes");
        assert_eq!(std::fs::read(&u.parts["api"]).unwrap(), b"app bytes");

        // A changed byte in a part fails the whole file.
        let mut bytes = std::fs::read(&file).unwrap();
        let at = bytes.windows(10).position(|w| w == b"site bytes").unwrap();
        bytes[at] = b'S';
        let bad = dir.path().join("bad.floor");
        std::fs::write(&bad, &bytes).unwrap();
        let out = tempfile::tempdir().unwrap();
        let e = unpack(&bad, out.path()).unwrap_err().to_string();
        assert!(e.contains("sites/dash.tar.gz"), "{e}");
    }

    #[test]
    fn names() {
        assert_eq!(release_name("sac", "1.4.2+3f2c1ab"), "sac-1.4.2+3f2c1ab");
        assert_eq!(release_name("sac", "v1 / x"), "sac-v1---x");
        assert_eq!(part_path(DeployKind::App, "api"), "apps/api.tar.gz");
    }
}
