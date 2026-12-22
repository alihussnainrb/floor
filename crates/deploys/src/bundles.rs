//! `.floor` releases: CI uploads one file per push (`POST /v1/projects/{slug}/bundles`). Floor
//! checks every part against its manifest, keeps the file (the last few per project, so one can
//! be downloaded or shipped again), and deploys each target in it as a deployment of its own.

use std::path::{Path, PathBuf};

use floor::api::{CreateDeployment, DeployEnvironment, DeployKind, Deployment, ReleaseFile};
use floor_core::{Error, Result};
use floor_identity::Principal;
use futures_util::StreamExt;
use time::OffsetDateTime;
use tokio::io::AsyncWriteExt as _;
use uuid::Uuid;

use crate::{DeploysState, deployments};

/// `.floor` files kept per project, newest first.
pub const KEEP: usize = 5;

fn project_dir(s: &DeploysState, slug: &str) -> PathBuf {
    s.config.releases_dir.join(slug)
}

/// A deleted project's releases go.
pub(crate) async fn forget(s: &DeploysState, slug: &str) -> Result<()> {
    // With an empty one this would be everyone's.
    floor_core::validate::slug(slug)?;
    match tokio::fs::remove_dir_all(project_dir(s, slug)).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::Internal(
            anyhow::Error::from(e).context("removing a project's releases"),
        )),
        _ => Ok(()),
    }
}

/// A release's file name: `sac-1.4.2+3f2c1ab` → `sac-1.4.2+3f2c1ab.floor`, refusing anything
/// that isn't a plain name.
fn file_name(release: &str) -> Result<String> {
    let ok = !release.is_empty()
        && release.len() <= 128
        && !release.starts_with('.')
        && release
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_'));
    if !ok {
        return Err(Error::invalid(format!(
            "{release:?} isn't a release name like sac-1.4.2+3f2c1ab"
        )));
    }
    Ok(format!("{release}.floor"))
}

/// Write an upload to `file`, refusing more than the format's limit; its size.
async fn receive(body: axum::body::Body, file: &Path) -> Result<u64> {
    let mut out = tokio::fs::File::create(file)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| Error::invalid(format!("the upload broke off: {e}")))?;
        size += chunk.len() as u64;
        if size > floor::bundle::MAX_SIZE {
            return Err(Error::invalid("a .floor file is at most 2 GB"));
        }
        out.write_all(&chunk)
            .await
            .map_err(|e| Error::Internal(e.into()))?;
    }
    out.flush().await.map_err(|e| Error::Internal(e.into()))?;
    if size == 0 {
        return Err(Error::invalid("send the .floor file as the body"));
    }
    Ok(size)
}

/// Take a `.floor` file and deploy everything in it.
pub async fn upload(
    s: &DeploysState,
    slug: &str,
    who: &Principal,
    body: axum::body::Body,
) -> Result<Vec<Deployment>> {
    let work = s
        .config
        .releases_dir
        .join(format!(".incoming-{}", Uuid::now_v7().simple()));
    tokio::fs::create_dir_all(work.join("parts"))
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    let r = take(s, slug, who, body, &work).await;
    let _ = tokio::fs::remove_dir_all(&work).await;
    r
}

async fn take(
    s: &DeploysState,
    slug: &str,
    who: &Principal,
    body: axum::body::Body,
    work: &Path,
) -> Result<Vec<Deployment>> {
    let file = work.join("upload.floor");
    receive(body, &file).await?;
    let (f, parts) = (file.clone(), work.join("parts"));
    let unpacked = tokio::task::spawn_blocking(move || floor::bundle::unpack(&f, &parts))
        .await
        .map_err(|e| Error::Internal(e.into()))?
        .map_err(|e| Error::invalid(format!("this isn't a good .floor file: {e:#}")))?;
    let m = &unpacked.manifest;
    // Built for `sac`: deployed to `sac`, or one of its environments (`sac-staging`).
    if slug != m.project && !slug.starts_with(&format!("{}-", m.project)) {
        return Err(Error::invalid(format!(
            "this release is {}'s, not {slug}'s",
            m.project
        )));
    }
    if m.targets.is_empty() {
        return Err(Error::invalid("the release has no targets"));
    }

    // Kept before anything deploys, so what's running can always be downloaded again.
    let dir = project_dir(s, slug);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    let kept = dir.join(file_name(&m.release)?);
    tokio::fs::rename(&file, &kept)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    prune(&dir).await;

    let mut out = Vec::new();
    for t in &m.targets {
        let part = unpacked
            .parts
            .get(&t.spec.name)
            .ok_or_else(|| Error::invalid(format!("{} has no part", t.spec.name)))?;
        let d = deployments::create(
            s,
            slug,
            CreateDeployment {
                target: t.spec.clone(),
                environment: DeployEnvironment::Production,
                pr: None,
                branch: m.branch.clone(),
                commit: m.commit.clone(),
                message: m.message.clone(),
                author: m.author.clone(),
                ci_url: m.ci_url.clone(),
            },
            who,
        )
        .await?;
        deployments::event(s, d.id, "info", format!("From release {}", m.release)).await;
        let bytes = || async {
            tokio::fs::read(part)
                .await
                .map_err(|e| Error::Internal(e.into()))
        };
        let d = match t.spec.kind {
            Some(DeployKind::Site) => {
                deployments::upload_site(s, slug, d.id, bytes().await?.into()).await?
            }
            Some(DeployKind::App) => {
                deployments::deploy_app(s, slug, d.id, part, &m.release).await?
            }
            None => return Err(Error::invalid(format!("{} has no kind", t.spec.name))),
        };
        out.push(d);
    }
    Ok(out)
}

/// Keep the newest few `.floor` files in a project's folder.
async fn prune(dir: &Path) {
    let Ok(mut rd) = tokio::fs::read_dir(dir).await else {
        return;
    };
    let mut files = Vec::new();
    while let Ok(Some(e)) = rd.next_entry().await {
        if let Ok(meta) = e.metadata().await
            && meta.is_file()
        {
            files.push((meta.modified().ok(), e.path()));
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, path) in files.into_iter().skip(KEEP) {
        let _ = tokio::fs::remove_file(path).await;
    }
}

/// The `.floor` files kept for a project, newest first.
pub async fn list(s: &DeploysState, slug: &str) -> Result<Vec<ReleaseFile>> {
    let mut out = Vec::new();
    let Ok(mut rd) = tokio::fs::read_dir(project_dir(s, slug)).await else {
        return Ok(out);
    };
    while let Ok(Some(e)) = rd.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(release) = name.strip_suffix(".floor") else {
            continue;
        };
        if let Ok(meta) = e.metadata().await {
            out.push(ReleaseFile {
                release: release.to_owned(),
                size: meta.len(),
                at: meta
                    .modified()
                    .map(OffsetDateTime::from)
                    .unwrap_or_else(|_| OffsetDateTime::now_utc()),
            });
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.at));
    Ok(out)
}

/// A kept `.floor` file's path, for downloading it.
pub async fn path(s: &DeploysState, slug: &str, release: &str) -> Result<PathBuf> {
    let p = project_dir(s, slug).join(file_name(release)?);
    if tokio::fs::metadata(&p).await.is_ok() {
        Ok(p)
    } else {
        Err(Error::not_found(format!(
            "{release} isn't kept (only the last {KEEP} are)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_names() {
        assert_eq!(
            file_name("sac-1.4.2+3f2c1ab").unwrap(),
            "sac-1.4.2+3f2c1ab.floor"
        );
        for bad in ["", "../x", "a/b", ".hidden", "a b"] {
            assert!(file_name(bad).is_err(), "{bad}");
        }
    }
}
