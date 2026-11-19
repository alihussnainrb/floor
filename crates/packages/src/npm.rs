//! npm's registry API at `/packages/npm/`, for the scopes Floor owns (`@inlights`). Anyone may
//! install; publishing takes an access token that may publish packages:
//! - `GET /@inlights/sdk` (or `@inlights%2fsdk`): the package's document, every version;
//! - `GET /@inlights/sdk/-/sdk-1.0.0.tgz`: a version's tarball;
//! - `PUT /@inlights%2fsdk`: `npm publish` / `bun publish`;
//! - `GET /-/whoami`, `GET /-/ping`.
//!
//! A repo sets it up once:
//!
//! ```ini
//! # .npmrc
//! @inlights:registry=https://floor.inlights.ai/packages/npm/
//! ```
//!
//! and, only where it publishes, `//floor.inlights.ai/packages/npm/:_authToken=${FLOOR_TOKEN}`.
//!
//! Everything outside the scope (React, Vite) still comes from npmjs.

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use floor::api::PackageRegistry;
use floor_core::{Error, Result};
use floor_identity::auth::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{PackagesState, caller};

pub fn router(state: PackagesState) -> Router {
    Router::new()
        .route("/packages/npm/{*path}", get(read).put(publish))
        .layer(axum::extract::DefaultBodyLimit::max(
            // Base64 in JSON: a third bigger than the tarball.
            crate::MAX_FILE / 3 * 4 + 1024 * 1024,
        ))
        .with_state(state)
}

/// npm's errors: `{"error": "…"}` with the status.
fn npm_error(e: Error) -> Response {
    let status = match &e {
        Error::NotFound(_) => StatusCode::NOT_FOUND,
        Error::Conflict(_) => StatusCode::CONFLICT,
        Error::Invalid(_) => StatusCode::BAD_REQUEST,
        Error::Unauthorized => StatusCode::UNAUTHORIZED,
        Error::Forbidden(_) => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": e.to_string() }))).into_response()
}

/// `@inlights/sdk` (from `@inlights%2fsdk` or `@inlights/sdk`), checked against the scopes
/// Floor owns.
fn package_name(s: &PackagesState, raw: &str) -> Result<String> {
    let name = raw.replace("%2f", "/").replace("%2F", "/");
    let Some((scope, rest)) = name.split_once('/') else {
        return Err(Error::not_found(
            "only scoped packages are here (@inlights/…); the rest come from npmjs",
        ));
    };
    if !s.npm_scopes.iter().any(|sc| sc == scope) {
        return Err(Error::not_found(format!(
            "{scope} isn't a scope published here; Floor has {}",
            s.npm_scopes.join(", ")
        )));
    }
    let ok = !rest.is_empty()
        && rest.len() <= 214
        && !rest.starts_with(['.', '_'])
        && rest
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'));
    if !ok {
        return Err(Error::invalid(format!("{name} isn't a package name")));
    }
    Ok(name)
}

/// `sdk-1.0.0.tgz` for `@inlights/sdk` 1.0.0.
fn tarball_name(name: &str, version: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    format!("{base}-{version}.tgz")
}

async fn read(
    State(s): State<PackagesState>,
    Path(path): Path<String>,
    headers: HeaderMap,
) -> Response {
    let r = async {
        // Installing needs no token; `npm whoami` says who a token is.
        match path.as_str() {
            "-/whoami" => {
                let who = caller(&s, &headers, Access::Read).await?;
                return Ok(Json(json!({ "username": who.actor })).into_response());
            }
            "-/ping" => return Ok(Json(json!({})).into_response()),
            _ => {}
        }
        if let Some((name, file)) = path.split_once("/-/") {
            let name = package_name(&s, name)?;
            let version = file
                .strip_suffix(".tgz")
                .and_then(|f| {
                    f.strip_prefix(&format!("{}-", name.rsplit('/').next().unwrap_or("")))
                })
                .ok_or_else(|| Error::not_found("no such tarball"))?;
            semver::Version::parse(version).map_err(|_| Error::not_found("no such tarball"))?;
            let id = crate::find(&s, PackageRegistry::Npm, &name)
                .await?
                .ok_or_else(|| Error::not_found("no such tarball"))?;
            let bytes = crate::get_file(&s, id, version).await?;
            return Ok(([("content-type", "application/octet-stream")], bytes).into_response());
        }
        let name = package_name(&s, &path)?;
        Ok(Json(document(&s, &name).await?).into_response())
    }
    .await;
    r.unwrap_or_else(npm_error)
}

/// The package's document: its dist-tags, and every version's manifest.
async fn document(s: &PackagesState, name: &str) -> Result<Value> {
    let id = crate::find(s, PackageRegistry::Npm, name)
        .await?
        .ok_or_else(|| Error::not_found(format!("{name} isn't published here")))?;
    let mut versions = serde_json::Map::new();
    let mut times = serde_json::Map::new();
    for (version, meta, _, _, yanked, _, at) in crate::versions(s, id).await? {
        let mut meta = meta;
        if yanked {
            // npm's word for yanked.
            meta["deprecated"] = json!("this version was yanked");
        }
        times.insert(
            version.clone(),
            json!(
                at.format(&time::format_description::well_known::Rfc3339)
                    .unwrap_or_default()
            ),
        );
        versions.insert(version, meta);
    }
    let tags: Vec<(String, String)> =
        sqlx::query_as("SELECT tag, version FROM packages.tags WHERE package_id = $1")
            .bind(id)
            .fetch_all(&s.db)
            .await?;
    let description: String =
        sqlx::query_scalar("SELECT description FROM packages.packages WHERE id = $1")
            .bind(id)
            .fetch_one(&s.db)
            .await?;
    Ok(json!({
        "_id": name,
        "name": name,
        "description": description,
        "dist-tags": tags.into_iter().collect::<BTreeMap<_, _>>(),
        "versions": versions,
        "time": times,
    }))
}

/// What `npm publish` sends.
#[derive(Deserialize)]
struct Publish {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "dist-tags", default)]
    dist_tags: BTreeMap<String, String>,
    #[serde(default)]
    versions: BTreeMap<String, Value>,
    #[serde(rename = "_attachments", default)]
    attachments: BTreeMap<String, Attachment>,
}

#[derive(Deserialize)]
struct Attachment {
    data: String,
}

async fn publish(
    State(s): State<PackagesState>,
    Path(path): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = async {
        let name = package_name(&s, &path)?;
        let who = crate::publisher(&s, &headers, PackageRegistry::Npm, &name).await?;
        let p: Publish = serde_json::from_slice(&body)
            .map_err(|e| Error::invalid(format!("the publish isn't readable: {e}")))?;
        if p.name != name {
            return Err(Error::invalid("the package's name doesn't match the address"));
        }
        let (version, manifest) = match p.versions.into_iter().collect::<Vec<_>>().as_slice() {
            [(v, m)] => (v.clone(), m.clone()),
            _ => return Err(Error::invalid("publish one version at a time")),
        };
        semver::Version::parse(&version)
            .map_err(|e| Error::invalid(format!("{version} isn't a version: {e}")))?;
        let file = tarball_name(&name, &version);
        let attachment = p
            .attachments
            .into_values()
            .next()
            .ok_or_else(|| Error::invalid("the publish has no tarball"))?;
        let tgz = STANDARD
            .decode(attachment.data.as_bytes())
            .map_err(|_| Error::invalid("the tarball isn't base64"))?;
        if tgz.is_empty() || tgz.len() > crate::MAX_FILE {
            return Err(Error::invalid("a tarball is 1 byte to 50 MB"));
        }
        let integrity = format!(
            "sha512-{}",
            STANDARD.encode(<sha2::Sha512 as sha2::Digest>::digest(&tgz))
        );
        if let Some(said) = manifest["dist"]["integrity"].as_str()
            && said != integrity
        {
            return Err(Error::invalid(
                "the tarball isn't the one the manifest's integrity names",
            ));
        }
        let id = crate::package_id(
            &s,
            PackageRegistry::Npm,
            &name,
            // npm sends it at the top; Bun only inside the version's manifest.
            p.description
                .as_deref()
                .or(manifest["description"].as_str())
                .unwrap_or_default(),
        )
        .await?;
        let mut manifest = manifest;
        manifest["dist"]["integrity"] = json!(integrity);
        manifest["dist"]["tarball"] = json!(format!(
            "{}/packages/npm/{name}/-/{file}",
            s.base()
        ));
        crate::add_version(&s, id, &version, &manifest, &tgz, &who.actor)
            .await?;
        let mut tags = p.dist_tags;
        if tags.is_empty() {
            tags.insert("latest".into(), version.clone());
        }
        for (tag, v) in tags {
            sqlx::query(
                "INSERT INTO packages.tags (package_id, tag, version) VALUES ($1, $2, $3)
                 ON CONFLICT (package_id, tag) DO UPDATE SET version = $3",
            )
            .bind(id)
            .bind(&tag)
            .bind(&v)
            .execute(&s.db)
            .await?;
        }
        tracing::info!(target: "floor_packages", %name, %version, by = %who.actor, "npm package published");
        Ok(crate::noted(
            Json(json!({ "ok": true, "id": name, "rev": version })).into_response(),
            "publish",
            &who.actor,
            format!("npm · {name} {version}"),
        ))
    }
    .await;
    r.unwrap_or_else(npm_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tarballs() {
        assert_eq!(tarball_name("@inlights/sdk", "1.2.3"), "sdk-1.2.3.tgz");
    }
}
