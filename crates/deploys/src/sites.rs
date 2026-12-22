//! Sites: CI uploads its built files as one `.tar.gz`; floord unpacks them into blob storage
//! under `deploys/<deployment>/` and serves them itself. The gateway routes a site's hostname to
//! floord, and this layer answers any request whose host belongs to a deployed site, before the
//! API sees it.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use floor_core::{Error, Result};
use futures_util::{StreamExt, TryStreamExt};
use uuid::Uuid;

use crate::DeploysState;

/// Largest site upload (compressed).
pub const MAX_UPLOAD: usize = 200 * 1024 * 1024;
const MAX_FILES: usize = 20_000;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;
/// Files cached in memory at most this big.
const CACHE_FILE_MAX: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SiteRef {
    pub project: String,
    pub deployment: Uuid,
    /// Under the project's blob prefix, e.g. `deploys/<id>/`.
    pub prefix: String,
    pub spa: bool,
    /// Path prefixes (`/api`) the SPA fallback never answers: `spa_exclude`, and every app
    /// mounted under this hostname. An unknown path there is a JSON 404, not index.html.
    pub spa_exclude: Vec<String>,
}

impl SiteRef {
    /// Whether `path` (with its leading `/`) falls under one of [`SiteRef::spa_exclude`].
    pub fn excluded(&self, path: &str) -> bool {
        self.spa_exclude.iter().any(|p| {
            let p = p.trim_end_matches('/');
            p.is_empty()
                || path == p
                || path
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

/// Whether the client takes HTML: browsers navigating do (`text/html`); firmware, `fetch` and
/// API clients asking for JSON or `*/*` don't, so they never get index.html for a missing path.
fn wants_html(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| v.to_ascii_lowercase().contains("text/html"))
}

fn json_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"error":"not found"}"#,
    )
        .into_response()
}

/// Files read from blob storage, kept until the budget is spent (then it starts over).
pub struct Cache {
    budget: usize,
    inner: Mutex<(usize, HashMap<String, Arc<Cached>>)>,
}

pub struct Cached {
    body: Vec<u8>,
    etag: String,
}

impl Cache {
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            inner: Mutex::new((0, HashMap::new())),
        }
    }

    fn get(&self, key: &str) -> Option<Arc<Cached>> {
        self.inner.lock().ok()?.1.get(key).cloned()
    }

    fn put(&self, key: String, value: Arc<Cached>) {
        if value.body.len() > CACHE_FILE_MAX {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            if g.0 + value.body.len() > self.budget {
                g.1.clear();
                g.0 = 0;
            }
            g.0 += value.body.len();
            g.1.insert(key, value);
        }
    }
}

/// Which hostnames serve which site deployments, from `deploys.active`.
pub async fn reload(s: &DeploysState) -> Result<()> {
    type Site = (
        String,
        String,
        Uuid,
        Option<String>,
        Option<bool>,
        Option<sqlx::types::Json<Vec<String>>>,
    );
    let rows: Vec<Site> = sqlx::query_as(
        "SELECT a.hostname, p.slug, d.id, d.artifact->>'prefix',
                (coalesce(d.settings, t.settings)->>'spa')::boolean,
                CASE WHEN jsonb_typeof(coalesce(d.settings, t.settings)->'spa_exclude') = 'array'
                     THEN coalesce(d.settings, t.settings)->'spa_exclude' END
           FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE t.kind = 'site'",
    )
    .fetch_all(&s.db)
    .await?;
    // Apps mounted under a path of a hostname (`gate.example.com/api`): the site on that
    // hostname never answers their paths with index.html, even while the app isn't deployed.
    let mounts: Vec<String> = sqlx::query_scalar(
        "SELECT a.hostname FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
          WHERE t.kind = 'app' AND strpos(a.hostname, '/') > 0",
    )
    .fetch_all(&s.db)
    .await?;
    let map = rows
        .into_iter()
        .filter_map(|(host, project, deployment, prefix, spa, exclude)| {
            let mut spa_exclude = exclude.map(|j| j.0).unwrap_or_default();
            for m in &mounts {
                if let Some((h, path)) = m.split_once('/')
                    && h == host
                {
                    spa_exclude.push(format!("/{}", path.trim_end_matches('/')));
                }
            }
            Some((
                host,
                SiteRef {
                    project,
                    deployment,
                    prefix: prefix?,
                    spa: spa.unwrap_or(false),
                    spa_exclude,
                },
            ))
        })
        .collect();
    if let Ok(mut g) = s.sites.write() {
        *g = map;
    }
    Ok(())
}

/// A path inside the archive, made safe: no absolute paths, no `..`, forward slashes.
fn clean(path: &std::path::Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            std::path::Component::Normal(p) => parts.push(p.to_str()?.to_owned()),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Unpack a `.tar.gz` into (path, bytes), refusing anything that escapes the site.
/// Unpack a site's `.tar.gz` into `dir` (on disk, not in memory: a site can be a gigabyte).
/// Returns each file's path in the site and size.
pub fn unpack(gz: &[u8], dir: &std::path::Path) -> Result<Vec<(String, u64)>> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz));
    let mut out = Vec::new();
    let mut total = 0u64;
    let entries = archive
        .entries()
        .map_err(|e| Error::invalid(format!("that's not a .tar.gz: {e}")))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| Error::invalid(format!("unreadable archive: {e}")))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .ok()
            .and_then(|p| clean(&p))
            .ok_or_else(|| Error::invalid("the archive has a path outside the site"))?;
        total += entry.size();
        if total > MAX_UNPACKED || out.len() >= MAX_FILES {
            return Err(Error::invalid(format!(
                "a site is at most {MAX_FILES} files and 1 GB unpacked"
            )));
        }
        // Files are numbered on disk: the site's own paths never become local paths.
        let local = dir.join(out.len().to_string());
        let mut file = std::fs::File::create(&local).map_err(|e| Error::Internal(e.into()))?;
        let size = entry.size();
        let written = std::io::copy(&mut (&mut entry).take(size), &mut file)
            .map_err(|e| Error::invalid(format!("unreadable archive: {e}")))?;
        out.push((path, written));
    }
    if out.is_empty() {
        return Err(Error::invalid("the archive has no files"));
    }
    Ok(out)
}

/// Store a site unpacked into `dir` under `prefix`, a few files at a time. Returns (files,
/// bytes).
pub async fn store(
    s: &DeploysState,
    project: &str,
    prefix: &str,
    dir: &std::path::Path,
    files: Vec<(String, u64)>,
) -> Result<(usize, u64)> {
    let n = files.len();
    let bytes: u64 = files.iter().map(|f| f.1).sum();
    futures_util::stream::iter(files.into_iter().enumerate())
        .map(|(i, (path, _))| {
            let key = format!("{prefix}{path}");
            let local = dir.join(i.to_string());
            async move {
                let body = tokio::fs::read(&local)
                    .await
                    .map_err(|e| Error::Internal(e.into()))?;
                floor_data::blob::put_bytes(&s.data, project, &key, body, content_type(&path)).await
            }
        })
        .buffer_unordered(8)
        .try_collect::<Vec<()>>()
        .await?;
    Ok((n, bytes))
}

pub fn content_type(path: &str) -> &'static str {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pbf" => "application/x-protobuf",
        _ => "application/octet-stream",
    }
}

/// Build output with a content hash in its name never changes; HTML always revalidates.
fn cache_control(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let hashed = path.starts_with("assets/")
        || name.split(['.', '-']).any(|part| {
            part.len() >= 8
                && part.chars().all(|c| c.is_ascii_alphanumeric())
                && part.chars().any(|c| c.is_ascii_digit())
        });
    if path.ends_with(".html") {
        "no-cache"
    } else if hashed {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=300"
    }
}

/// The project an Auth API path names: `/auth/v1/sac/token` → `sac`.
fn auth_project(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/auth/v1/")?;
    Some(rest.split('/').next().unwrap_or(rest))
}

/// The host a request is for, lowercase and without its port.
pub fn host_of(req: &Request) -> Option<String> {
    let raw = req
        .headers()
        .get("x-forwarded-host")
        .or_else(|| req.headers().get(header::HOST))?
        .to_str()
        .ok()?;
    let host = raw.split(',').next()?.trim();
    // Drop a port, but keep IPv6 literals whole.
    let host = match host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    Some(host.to_ascii_lowercase())
}

fn decode(path: &str) -> String {
    let b = path.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn fetch(s: &DeploysState, site: &SiteRef, path: &str) -> Result<Option<Arc<Cached>>> {
    let key = format!("{}{path}", site.prefix);
    let cache_key = format!("{}/{key}", site.project);
    if let Some(c) = s.cache.get(&cache_key) {
        return Ok(Some(c));
    }
    let Some(obj) = floor_data::blob::get_bytes(&s.data, &site.project, &key).await? else {
        return Ok(None);
    };
    let etag = obj
        .etag
        .unwrap_or_else(|| format!("\"{}-{}\"", site.deployment.simple(), obj.body.len()));
    let c = Arc::new(Cached {
        body: obj.body,
        etag,
    });
    s.cache.put(cache_key, c.clone());
    Ok(Some(c))
}

/// The layer: serve the site that owns this host, or pass the request on.
pub async fn serve(State(s): State<DeploysState>, req: Request, next: Next) -> Response {
    let site = host_of(&req).and_then(|h| s.sites.read().ok()?.get(&h).cloned());
    let Some(site) = site else {
        return next.run(req).await;
    };
    // The project's own Auth API on its own hostname (`/auth/v1/<project>/…`): its app signs
    // people in on its own origin. Another project's Auth isn't reachable here.
    if let Some(auth) = auth_project(req.uri().path()) {
        if auth == site.project {
            return next.run(req).await;
        }
        return StatusCode::NOT_FOUND.into_response();
    }
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            "A site only answers GET and HEAD.",
        )
            .into_response();
    }
    let raw = decode(req.uri().path());
    if raw.split('/').any(|seg| seg == "..") {
        return (StatusCode::BAD_REQUEST, "Bad path.").into_response();
    }
    let mut path = raw.trim_start_matches('/').to_owned();
    if path.is_empty() || path.ends_with('/') {
        path.push_str("index.html");
    }
    let head = req.method() == Method::HEAD;
    let html = wants_html(req.headers());
    let excluded = site.excluded(&format!("/{}", raw.trim_start_matches('/')));
    let if_none_match = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let mut candidates = vec![path.clone()];
    let last = path.rsplit('/').next().unwrap_or(&path);
    if !last.contains('.') {
        candidates.push(format!("{path}/index.html"));
        candidates.push(format!("{path}.html"));
    }
    if site.spa && !last.contains('.') && html && !excluded {
        candidates.push("index.html".into());
    }
    let mut status = StatusCode::OK;
    let mut found = None;
    for c in &candidates {
        match fetch(&s, &site, c).await {
            Ok(Some(f)) => {
                found = Some((c.clone(), f));
                break;
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %e, project = %site.project, "reading a site file failed");
                return (
                    StatusCode::BAD_GATEWAY,
                    "This site can't be read right now.",
                )
                    .into_response();
            }
        }
    }
    if found.is_none() {
        // Firmware and API clients get a 404 they can parse, never a page.
        if excluded || !html {
            return json_not_found();
        }
        status = StatusCode::NOT_FOUND;
        if let Ok(Some(f)) = fetch(&s, &site, "404.html").await {
            found = Some(("404.html".into(), f));
        }
    }
    let Some((served, file)) = found else {
        return (StatusCode::NOT_FOUND, "Not found.").into_response();
    };
    let mut res =
        if status == StatusCode::OK && if_none_match.as_deref() == Some(file.etag.as_str()) {
            StatusCode::NOT_MODIFIED.into_response()
        } else if head {
            (status, Body::empty()).into_response()
        } else {
            (status, Body::from(file.body.clone())).into_response()
        };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(&served)),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(&served)),
    );
    if let Ok(v) = HeaderValue::from_str(&file.etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_stay_inside() {
        assert_eq!(
            clean(std::path::Path::new("./assets/app.js")).as_deref(),
            Some("assets/app.js")
        );
        assert_eq!(clean(std::path::Path::new("../etc/passwd")), None);
        assert_eq!(clean(std::path::Path::new("/abs")), None);
    }

    #[test]
    fn spa_exclude_matches_whole_segments() {
        let site = SiteRef {
            project: "gate".into(),
            deployment: Uuid::nil(),
            prefix: String::new(),
            spa: true,
            spa_exclude: vec!["/api".into(), "/v1/".into()],
        };
        assert!(site.excluded("/api"));
        assert!(site.excluded("/api/devices/schedule"));
        assert!(site.excluded("/v1/x"));
        assert!(!site.excluded("/apix"));
        assert!(!site.excluded("/settings"));
    }

    #[test]
    fn only_html_clients_get_the_spa() {
        let mut h = axum::http::HeaderMap::new();
        assert!(!wants_html(&h));
        h.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        assert!(!wants_html(&h));
        h.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        assert!(!wants_html(&h));
        h.insert(
            header::ACCEPT,
            HeaderValue::from_static("text/html,application/xhtml+xml,*/*;q=0.8"),
        );
        assert!(wants_html(&h));
    }

    #[test]
    fn hashed_files_are_immutable() {
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(
            cache_control("assets/index-BJ4OPmGo.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("favicon.ico"), "public, max-age=300");
    }

    #[test]
    fn auth_paths_name_their_project() {
        assert_eq!(auth_project("/auth/v1/sac/token"), Some("sac"));
        assert_eq!(auth_project("/auth/v1/sac"), Some("sac"));
        assert_eq!(auth_project("/auth/v2/sac/token"), None);
        assert_eq!(auth_project("/authors/v1/x"), None);
        assert_eq!(auth_project("/assets/auth/v1/x"), None);
    }

    #[test]
    fn hosts_lose_ports() {
        let req = Request::builder()
            .header("host", "Dash-PR-3.sl.preview.localhost:8081")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            host_of(&req).as_deref(),
            Some("dash-pr-3.sl.preview.localhost")
        );
    }
}
