//! Cargo's sparse registry protocol at `/packages/cargo/`. Anyone may install; publishing and
//! yanking take an access token that may publish packages:
//! - `config.json`: where downloads and the API are (no token needed to read);
//! - the index: one file per crate (`1/a`, `2/ab`, `3/a/abc`, `fl/oo/floor-sdk`), a JSON line
//!   per version;
//! - `api/v1/crates/{name}/{version}/download`: the `.crate` file;
//! - `api/v1/crates/new`: `cargo publish`;
//! - `api/v1/crates/{name}/{version}/yank` and `/unyank`.
//!
//! A repo sets it up once:
//!
//! ```toml
//! # .cargo/config.toml
//! [registries.floor]
//! index = "sparse+https://floor.inlights.ai/packages/cargo/"
//! ```
//!
//! and depends on `floor = { version = "0.5", registry = "floor" }`. Only a machine that
//! publishes runs `cargo login --registry floor` with a Floor access token (`flp_…`).

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use floor::api::PackageRegistry;
use floor_core::{Error, Result};
use floor_identity::auth::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{PackagesState, caller, cargo_error};

pub fn router(state: PackagesState) -> Router {
    Router::new()
        .route("/packages/cargo/config.json", get(config))
        .route("/packages/cargo/api/v1/crates/new", put(publish))
        .route(
            "/packages/cargo/api/v1/crates/{name}/{version}/download",
            get(download),
        )
        .route(
            "/packages/cargo/api/v1/crates/{name}/{version}/yank",
            delete(yank),
        )
        .route(
            "/packages/cargo/api/v1/crates/{name}/{version}/unyank",
            put(unyank),
        )
        .route("/packages/cargo/{*path}", get(index))
        .layer(axum::extract::DefaultBodyLimit::max(
            crate::MAX_FILE + 1024 * 1024,
        ))
        .with_state(state)
}

/// A crate's name as the index keeps it: lower case.
fn canonical(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Where the index keeps a crate: `1/a`, `2/ab`, `3/a/abc`, `fl/oo/floor-sdk`.
pub fn index_path(name: &str) -> String {
    let n = canonical(name);
    match n.len() {
        1 => format!("1/{n}"),
        2 => format!("2/{n}"),
        3 => format!("3/{}/{n}", &n[..1]),
        _ => format!("{}/{}/{n}", &n[..2], &n[2..4]),
    }
}

async fn config(State(s): State<PackagesState>) -> Response {
    let base = format!("{}/packages/cargo", s.base());
    Json(json!({
        "dl": format!("{base}/api/v1/crates"),
        "api": base,
        // Installing needs no token: Cargo sends one only to publish and yank.
        "auth-required": false,
    }))
    .into_response()
}

async fn index(State(s): State<PackagesState>, Path(path): Path<String>) -> Response {
    let r = async {
        let name = path.rsplit('/').next().unwrap_or_default();
        if !valid_name(name) || index_path(name) != path.to_ascii_lowercase() {
            return Err(Error::not_found("no such crate"));
        }
        let id = crate::find(&s, PackageRegistry::Cargo, &canonical(name))
            .await?
            .ok_or_else(|| Error::not_found("no such crate"))?;
        let mut body = String::new();
        for (_, meta, _, _, yanked, _, _) in crate::versions(&s, id).await? {
            let mut line = meta;
            line["yanked"] = yanked.into();
            body.push_str(&line.to_string());
            body.push('\n');
        }
        Ok::<_, Error>(body)
    }
    .await;
    match r {
        Ok(body) => ([("content-type", "text/plain; charset=utf-8")], body).into_response(),
        Err(e) => cargo_error(e),
    }
}

async fn download(
    State(s): State<PackagesState>,
    Path((name, version)): Path<(String, String)>,
) -> Response {
    let r = async {
        let name = canonical(&name);
        let id = crate::find(&s, PackageRegistry::Cargo, &name)
            .await?
            .ok_or_else(|| Error::not_found("no such crate"))?;
        crate::get_file(&s, id, &version).await
    }
    .await;
    match r {
        Ok(bytes) => ([("content-type", "application/x-tar")], bytes).into_response(),
        Err(e) => cargo_error(e),
    }
}

/// What `cargo publish` sends about the crate.
#[derive(Deserialize)]
struct Publish {
    name: String,
    vers: String,
    #[serde(default)]
    deps: Vec<PublishDep>,
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    links: Option<String>,
    #[serde(default)]
    rust_version: Option<String>,
}

#[derive(Deserialize)]
struct PublishDep {
    name: String,
    version_req: String,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default = "yes")]
    default_features: bool,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    registry: Option<String>,
    #[serde(default)]
    explicit_name_in_toml: Option<String>,
}

fn yes() -> bool {
    true
}

/// The body of `cargo publish`: a little-endian u32 length and the JSON, then another and the
/// `.crate` file.
fn split_publish(body: &[u8]) -> Result<(&[u8], &[u8])> {
    let take = |at: usize| -> Result<(usize, usize)> {
        let len = body
            .get(at..at + 4)
            .ok_or_else(|| Error::invalid("the publish body is cut short"))?;
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        Ok((at + 4, at + 4 + len))
    };
    let (js, je) = take(0)?;
    let json = body
        .get(js..je)
        .ok_or_else(|| Error::invalid("the publish body is cut short"))?;
    let (cs, ce) = take(je)?;
    let file = body
        .get(cs..ce)
        .ok_or_else(|| Error::invalid("the publish body is cut short"))?;
    Ok((json, file))
}

/// One version's index line, from what `cargo publish` sent.
fn index_line(p: &Publish, cksum: &str) -> Value {
    let deps: Vec<Value> = p
        .deps
        .iter()
        .map(|d| {
            // A dependency renamed in Cargo.toml: the index names it as the code does, and
            // `package` says which crate it is.
            let (name, package) = match &d.explicit_name_in_toml {
                Some(alias) => (alias.clone(), Some(d.name.clone())),
                None => (d.name.clone(), None),
            };
            json!({
                "name": name,
                "req": d.version_req,
                "features": d.features,
                "optional": d.optional,
                "default_features": d.default_features,
                "target": d.target,
                "kind": d.kind.clone().unwrap_or_else(|| "normal".into()),
                "registry": d.registry,
                "package": package,
            })
        })
        .collect();
    // Features using `dep:` or `?/` go in `features2`, which only newer Cargo reads.
    let (mut features, mut features2) = (BTreeMap::new(), BTreeMap::new());
    for (k, v) in &p.features {
        if v.iter().any(|f| f.starts_with("dep:") || f.contains("?/")) {
            features2.insert(k.clone(), v.clone());
        } else {
            features.insert(k.clone(), v.clone());
        }
    }
    let mut line = json!({
        "name": p.name,
        "vers": p.vers,
        "deps": deps,
        "cksum": cksum,
        "features": features,
        "yanked": false,
        "links": p.links,
        "v": if features2.is_empty() { 1 } else { 2 },
    });
    if !features2.is_empty() {
        line["features2"] = json!(features2);
    }
    if let Some(rv) = &p.rust_version {
        line["rust_version"] = json!(rv);
    }
    line
}

async fn publish(State(s): State<PackagesState>, headers: HeaderMap, body: Bytes) -> Response {
    let r = async {
        crate::token(&headers).ok_or(Error::Unauthorized)?;
        let (json_bytes, file) = split_publish(&body)?;
        let p: Publish = serde_json::from_slice(json_bytes)
            .map_err(|e| Error::invalid(format!("the publish metadata isn't readable: {e}")))?;
        if !valid_name(&p.name) {
            return Err(Error::invalid(format!(
                "{:?} isn't a crate name: letters, digits, - and _, starting with a letter",
                p.name
            )));
        }
        let version = semver::Version::parse(&p.vers)
            .map_err(|e| Error::invalid(format!("{} isn't a version: {e}", p.vers)))?;
        if file.is_empty() || file.len() > crate::MAX_FILE {
            return Err(Error::invalid("a .crate file is 1 byte to 50 MB"));
        }
        let name = canonical(&p.name);
        let who = crate::publisher(&s, &headers, PackageRegistry::Cargo, &name).await?;
        let cksum = crate::sha256_hex(file);
        let id = crate::package_id(
            &s,
            PackageRegistry::Cargo,
            &name,
            p.description.as_deref().unwrap_or_default(),
        )
        .await?;
        if crate::versions(&s, id)
            .await?
            .iter()
            .any(|v| semver::Version::parse(&v.0).ok().as_ref() == Some(&version))
        {
            return Err(Error::conflict(format!(
                "{name} {version} is already published; publish a new version"
            )));
        }
        let line = index_line(&Publish { name: name.clone(), ..p }, &cksum);
        crate::add_version(&s, id, &version.to_string(), &line, file, &who.actor)
            .await?;
        tracing::info!(target: "floor_packages", %name, %version, by = %who.actor, "crate published");
        Ok((who.actor, format!("cargo · {name} {version}")))
    }
    .await;
    match r {
        Ok((actor, target)) => crate::noted(
            Json(json!({
                "warnings": { "invalid_categories": [], "invalid_badges": [], "other": [] }
            }))
            .into_response(),
            "publish",
            &actor,
            target,
        ),
        Err(e) => cargo_error(e),
    }
}

async fn set(
    s: PackagesState,
    headers: HeaderMap,
    name: String,
    version: String,
    yanked: bool,
) -> Response {
    let r = async {
        let who = caller(&s, &headers, Access::Write).await?;
        if !who.can_publish {
            return Err(Error::forbidden("this token may only install"));
        }
        crate::set_yanked(
            &s,
            PackageRegistry::Cargo,
            &canonical(&name),
            &version,
            yanked,
        )
        .await?;
        Ok(who.actor)
    }
    .await;
    match r {
        Ok(actor) => crate::noted(
            Json(json!({ "ok": true })).into_response(),
            if yanked { "yank" } else { "unyank" },
            &actor,
            format!("cargo · {} {version}", canonical(&name)),
        ),
        Err(e) => cargo_error(e),
    }
}

async fn yank(
    State(s): State<PackagesState>,
    Path((name, version)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    set(s, headers, name, version, true).await
}

async fn unyank(
    State(s): State<PackagesState>,
    Path((name, version)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    set(s, headers, name, version, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_paths() {
        assert_eq!(index_path("a"), "1/a");
        assert_eq!(index_path("ab"), "2/ab");
        assert_eq!(index_path("abc"), "3/a/abc");
        assert_eq!(index_path("Floor-SDK"), "fl/oo/floor-sdk");
    }

    #[test]
    fn publish_bodies_and_index_lines() {
        let meta = br#"{"name":"floor-sdk","vers":"0.1.0","deps":[
            {"name":"serde","version_req":"^1","features":["derive"],"optional":false,
             "default_features":true,"target":null,"kind":"normal",
             "registry":"https://github.com/rust-lang/crates.io-index","explicit_name_in_toml":null},
            {"name":"floor-api","version_req":"^0.2","features":[],"optional":true,
             "default_features":true,"target":null,"kind":"normal","registry":null,
             "explicit_name_in_toml":"api"}],
            "features":{"default":["std"],"std":[],"full":["dep:api"]}}"#;
        let file = b"crate bytes";
        let mut body = (meta.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(meta);
        body.extend_from_slice(&(file.len() as u32).to_le_bytes());
        body.extend_from_slice(file);
        let (j, f) = split_publish(&body).unwrap();
        assert_eq!(f, file);
        let p: Publish = serde_json::from_slice(j).unwrap();
        let line = index_line(&p, "abc");
        assert_eq!(line["deps"][0]["req"], "^1");
        assert_eq!(line["deps"][1]["name"], "api");
        assert_eq!(line["deps"][1]["package"], "floor-api");
        assert_eq!(line["v"], 2);
        assert_eq!(line["features2"]["full"][0], "dep:api");
        assert!(line["features"].get("full").is_none());
        assert!(split_publish(&body[..10]).is_err());
    }
}
