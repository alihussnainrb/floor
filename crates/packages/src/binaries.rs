//! Programs as built binaries at `/packages/binaries/`, one file per platform: the floor CLI's
//! releases. Unlike Cargo's and npm's registries, downloads are public: the binaries hold no
//! secrets and do nothing without a Floor sign-in, so a new machine installs with
//! `curl -fsSL https://floor.inlights.ai/install.sh | sh`.
//! - `GET /install.sh`, `GET /install.ps1`: the floor CLI's installers (deploy/install-floor.*);
//! - `GET /packages/binaries/{name}/latest`: the newest version that isn't yanked, as text;
//! - `GET /packages/binaries/{name}/{version}/SHA256SUMS`: every file's sum, as `sha256sum`
//!   writes them;
//! - `GET /packages/binaries/{name}/{version}/{file}`: one file;
//! - `PUT /packages/binaries/{name}/{version}`: publish (operators), the body a tar of the
//!   version's files. A `SHA256SUMS` in it is checked against them, not kept.

use std::io::Read;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use floor::api::PackageRegistry;
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{PackagesState, sha256_hex};

/// A version's files together, as published.
pub const MAX_RELEASE: usize = 400 * 1024 * 1024;
/// Any one of them.
pub const MAX_FILE: usize = 150 * 1024 * 1024;

const INSTALL_SH: &str = include_str!("../../../deploy/install-floor.sh");
const INSTALL_PS1: &str = include_str!("../../../deploy/install-floor.ps1");
/// Where the installers download from; floord serves them with its own public URL instead.
const INSTALLERS_URL: &str = "https://floor.inlights.ai";

pub fn router(state: PackagesState) -> Router {
    Router::new()
        .route("/install.sh", get(install_sh))
        .route("/install.ps1", get(install_ps1))
        .route("/packages/binaries/{name}/latest", get(latest))
        .route("/packages/binaries/{name}/{version}", put(publish))
        .route("/packages/binaries/{name}/{version}/{file}", get(download))
        .layer(DefaultBodyLimit::max(MAX_RELEASE + 1024 * 1024))
        .with_state(state)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A file's name: `floor-0.2.0-x86_64-unknown-linux-gnu.tar.gz`, nothing that could be a path.
fn valid_file(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

fn text(body: String, cache: &'static str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        body,
    )
        .into_response()
}

/// The installers, pointed at this floord.
fn installer(s: &PackagesState, script: &str) -> Response {
    text(script.replace(INSTALLERS_URL, s.base()), "no-cache")
}

async fn install_sh(State(s): State<PackagesState>) -> Response {
    installer(&s, INSTALL_SH)
}

async fn install_ps1(State(s): State<PackagesState>) -> Response {
    installer(&s, INSTALL_PS1)
}

async fn package(s: &PackagesState, name: &str) -> Result<Uuid> {
    crate::find(s, PackageRegistry::Binaries, name)
        .await?
        .ok_or_else(|| Error::not_found(format!("no program {name} here")))
}

async fn latest(State(s): State<PackagesState>, Path(name): Path<String>) -> Result<Response> {
    let id = package(&s, &name).await?;
    let v = crate::latest(&s, id, PackageRegistry::Binaries)
        .await?
        .ok_or_else(|| Error::not_found(format!("{name} has no versions yet")))?;
    Ok(text(format!("{v}\n"), "no-cache"))
}

/// A version's files, without their bytes: name, sha256, size, by name.
async fn files_of(
    s: &PackagesState,
    id: Uuid,
    version: &str,
) -> Result<Vec<(String, String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT name, sha256, size FROM packages.assets
          WHERE package_id = $1 AND version = $2 ORDER BY name",
    )
    .bind(id)
    .bind(version)
    .fetch_all(&s.db)
    .await?)
}

/// `SHA256SUMS` as `sha256sum` writes it.
fn sums_text<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    files
        .into_iter()
        .map(|(name, sha)| format!("{sha}  {name}\n"))
        .collect()
}

async fn download(
    State(s): State<PackagesState>,
    Path((name, version, file)): Path<(String, String, String)>,
) -> Result<Response> {
    let id = package(&s, &name).await?;
    // Versions never change once published, so neither does anything under one.
    const FOREVER: &str = "public, max-age=31536000, immutable";
    if file == "SHA256SUMS" {
        let files = files_of(&s, id, &version).await?;
        if files.is_empty() {
            return Err(Error::not_found(format!("{name} has no version {version}")));
        }
        return Ok(text(
            sums_text(files.iter().map(|(n, sha, _)| (n.as_str(), sha.as_str()))),
            FOREVER,
        ));
    }
    let data: Vec<u8> = sqlx::query_scalar(
        "SELECT data FROM packages.assets WHERE package_id = $1 AND version = $2 AND name = $3",
    )
    .bind(id)
    .bind(&version)
    .bind(&file)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found(format!("{name} {version} has no file {file}")))?;
    let kind = if file.ends_with(".tar.gz") || file.ends_with(".tgz") {
        "application/gzip"
    } else if file.ends_with(".zip") {
        "application/zip"
    } else {
        "application/octet-stream"
    };
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{file}\""))
        .map_err(|_| Error::invalid("bad file name"))?;
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            (header::CACHE_CONTROL, HeaderValue::from_static(FOREVER)),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        data,
    )
        .into_response())
}

#[derive(Debug, Default, Deserialize)]
struct PublishQuery {
    #[serde(default)]
    description: String,
}

/// A published tar's files, by name, and its `SHA256SUMS` if it had one.
type Unpacked = (Vec<(String, Vec<u8>)>, Option<String>);

fn unpack(body: &[u8]) -> Result<Unpacked> {
    let bad = |e: std::io::Error| Error::invalid(format!("the body isn't a tar of files: {e}"));
    let mut archive = tar::Archive::new(body);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut sums = None;
    for entry in archive.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        match entry.header().entry_type() {
            tar::EntryType::Regular | tar::EntryType::Continuous => {}
            tar::EntryType::Symlink | tar::EntryType::Link => {
                return Err(Error::invalid(
                    "links aren't taken; send the files themselves",
                ));
            }
            // Folders (`./`) and pax or GNU headers.
            _ => continue,
        }
        let path = entry.path().map_err(bad)?.to_string_lossy().into_owned();
        let name = path.strip_prefix("./").unwrap_or(&path).to_owned();
        if !valid_file(&name) {
            return Err(Error::invalid(format!(
                "{path}: files go at the tar's top level, named with letters, digits, . - _ +"
            )));
        }
        if entry.size() > MAX_FILE as u64 {
            return Err(Error::invalid(format!(
                "{name} is bigger than {} MB",
                MAX_FILE / 1024 / 1024
            )));
        }
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data).map_err(bad)?;
        if name == "SHA256SUMS" {
            sums =
                Some(String::from_utf8(data).map_err(|_| Error::invalid("SHA256SUMS isn't text"))?);
        } else if files.iter().any(|(n, _)| *n == name) {
            return Err(Error::invalid(format!("{name} is in the tar twice")));
        } else {
            files.push((name, data));
        }
    }
    if files.is_empty() {
        return Err(Error::invalid("the tar has no files"));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((files, sums))
}

/// Every file is listed in `sums` with its sum, and everything listed is there.
fn check_sums(files: &[(String, Vec<u8>)], sums: &str) -> Result<()> {
    let mut listed = 0;
    for line in sums.lines().filter(|l| !l.trim().is_empty()) {
        let (sha, name) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| Error::invalid(format!("SHA256SUMS: can't read {line:?}")))?;
        let name = name.trim_start().trim_start_matches('*');
        let (_, data) = files
            .iter()
            .find(|(n, _)| n == name)
            .ok_or_else(|| Error::invalid(format!("SHA256SUMS lists {name}, which isn't here")))?;
        if !sha.eq_ignore_ascii_case(&sha256_hex(data)) {
            return Err(Error::invalid(format!("{name} doesn't match SHA256SUMS")));
        }
        listed += 1;
    }
    if listed != files.len() {
        return Err(Error::invalid("SHA256SUMS doesn't list every file"));
    }
    Ok(())
}

async fn publish(
    State(s): State<PackagesState>,
    Path((name, version)): Path<(String, String)>,
    Query(q): Query<PublishQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let who = crate::publisher(&s, &headers, PackageRegistry::Binaries, &name).await?;
    if !valid_name(&name) {
        return Err(Error::invalid(
            "a program's name is letters, digits, - and _, starting with a letter",
        ));
    }
    semver::Version::parse(&version)
        .map_err(|_| Error::invalid(format!("{version} isn't a version like 1.2.3")))?;
    let (files, sums) = unpack(&body)?;
    if let Some(sums) = &sums {
        check_sums(&files, sums)?;
    }
    let shas: Vec<String> = files.iter().map(|(_, d)| sha256_hex(d)).collect();
    let listing = sums_text(
        files
            .iter()
            .zip(&shas)
            .map(|((n, _), sha)| (n.as_str(), sha.as_str())),
    );
    let meta = json!({
        "files": files.iter().zip(&shas).map(|((n, d), sha)| json!({
            "name": n, "size": d.len(), "sha256": sha,
        })).collect::<Vec<_>>(),
    });
    let total: usize = files.iter().map(|(_, d)| d.len()).sum();

    let id = crate::package_id(&s, PackageRegistry::Binaries, &name, &q.description).await?;
    let mut tx = s.db.begin().await?;
    let r = sqlx::query(
        "INSERT INTO packages.versions (package_id, version, meta, sha256, size, published_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(&version)
    .bind(&meta)
    .bind(sha256_hex(listing.as_bytes()))
    .bind(total as i64)
    .bind(&who.actor)
    .execute(&mut *tx)
    .await;
    match r {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error::conflict(format!(
                "{name} {version} is already published; publish a new version"
            )));
        }
        Err(e) => return Err(e.into()),
        Ok(_) => {}
    }
    for ((file, data), sha) in files.iter().zip(&shas) {
        sqlx::query(
            "INSERT INTO packages.assets (package_id, version, name, sha256, size, data)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(&version)
        .bind(file)
        .bind(sha)
        .bind(data.len() as i64)
        .bind(data)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(%name, %version, files = files.len(), by = %who.actor, "binaries published");
    let res = (
        StatusCode::CREATED,
        axum::Json(json!({ "name": name, "version": version, "files": meta["files"] })),
    )
        .into_response();
    Ok(crate::noted(
        res,
        "publish",
        &who.actor,
        format!("binaries · {name} {version}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert!(valid_file("floor-0.2.0-x86_64-unknown-linux-gnu.tar.gz"));
        assert!(valid_file("floor-0.2.0-x86_64-pc-windows-msvc.zip"));
        assert!(!valid_file("../floor"));
        assert!(!valid_file("bin/floor"));
        assert!(!valid_file(".hidden"));
        assert!(!valid_file(""));
    }

    #[test]
    fn sums_must_cover_every_file() {
        let files = vec![
            ("a.zip".to_owned(), b"a".to_vec()),
            ("b.zip".to_owned(), b"b".to_vec()),
        ];
        let good = sums_text([("a.zip", &*sha256_hex(b"a")), ("b.zip", &*sha256_hex(b"b"))]);
        assert!(check_sums(&files, &good).is_ok());
        let star = good.replace("  b.zip", " *b.zip");
        assert!(check_sums(&files, &star).is_ok());
        let missing = sums_text([("a.zip", &*sha256_hex(b"a"))]);
        assert!(check_sums(&files, &missing).is_err());
        let wrong = sums_text([("a.zip", &*sha256_hex(b"x")), ("b.zip", &*sha256_hex(b"b"))]);
        assert!(check_sums(&files, &wrong).is_err());
    }

    #[test]
    fn installers_point_at_their_floord() {
        assert!(INSTALL_SH.contains(INSTALLERS_URL));
        assert!(INSTALL_PS1.contains(INSTALLERS_URL));
    }
}
