//! Floor's private package registries, so InLights' crates and npm packages stay ours instead
//! of going to crates.io or npmjs:
//! - **Cargo** at `/packages/cargo/` (Cargo's sparse registry protocol, sign-in required);
//! - **npm** at `/packages/npm/` (npm's registry API, for the scopes we own, `@inlights`);
//! - **binaries** at `/packages/binaries/` (programs built for each platform: the floor CLI),
//!   which anyone may download, with the CLI's installers at `/install.sh` and `/install.ps1`.
//!
//! The console's Packages page reads `/v1/packages`. Everything is in Postgres, the files too:
//! they're small, go out with the database's backups, and need no blob storage.
//!
//! Who may do what: operators (a session or an access token) read and publish; a read-only
//! access token, or a CI run's deploy token, only reads, so builds can install without a secret.

pub mod binaries;
pub mod cargo;
pub mod http;
pub mod npm;

use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use floor::api::{Package, PackageDetail, PackageRegistry, PackageVersion};
use floor_core::{Error, Result};
use floor_identity::auth::Access;
use floor_identity::{IdentityState, Principal};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

/// The largest file a publish takes (a `.crate` or an npm tarball).
pub const MAX_FILE: usize = 50 * 1024 * 1024;

#[derive(Clone)]
pub struct PackagesState {
    pub db: PgPool,
    pub identity: IdentityState,
    /// floord's public URL, for download links: `https://floor.inlights.ai`.
    pub public_url: String,
    /// npm scopes published here, e.g. `["@inlights"]`.
    pub npm_scopes: Vec<String>,
}

impl PackagesState {
    fn base(&self) -> &str {
        self.public_url.trim_end_matches('/')
    }
}

/// Who's asking.
#[derive(Debug, Clone)]
pub struct Caller {
    /// For `published_by`: an email, or `admin token`.
    pub actor: String,
    pub can_publish: bool,
}

/// The token from `Authorization`: Cargo sends it bare, npm as `Bearer …`.
fn token(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get("authorization")?.to_str().ok()?.trim();
    Some(v.strip_prefix("Bearer ").unwrap_or(v)).filter(|t| !t.is_empty())
}

/// An operator (reads and publishes, unless the token is read-only) or a CI run's deploy token
/// (reads only).
pub async fn caller(s: &PackagesState, headers: &HeaderMap, access: Access) -> Result<Caller> {
    let t = token(headers).ok_or(Error::Unauthorized)?;
    let reach = floor_identity::auth::Reach::area(floor_identity::auth::Area::Packages);
    match floor_identity::auth::operator(&s.identity, Some(t), access, reach).await {
        Ok(p) => {
            return Ok(Caller {
                actor: actor_of(&p),
                can_publish: true,
            });
        }
        Err(Error::Forbidden(m)) => return Err(Error::Forbidden(m)),
        Err(_) => {}
    }
    if let Ok(claims) = floor_identity::keys::verify(&s.db, t, &s.identity.issuer).await
        && claims["token_use"] == "deploy"
    {
        if access == Access::Write {
            return Err(Error::forbidden(
                "a CI run may install packages here, not publish them",
            ));
        }
        return Ok(Caller {
            actor: format!(
                "{} (CI)",
                claims["repository"].as_str().unwrap_or("a deploy run")
            ),
            can_publish: false,
        });
    }
    Err(Error::Unauthorized)
}

fn actor_of(p: &Principal) -> String {
    p.actor()
}

/// A version's file (`.crate` or `.tgz`).
async fn get_file(s: &PackagesState, package: Uuid, version: &str) -> Result<Vec<u8>> {
    sqlx::query_scalar("SELECT data FROM packages.files WHERE package_id = $1 AND version = $2")
        .bind(package)
        .bind(version)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| Error::not_found("no such version"))
}

fn registry_str(r: PackageRegistry) -> &'static str {
    match r {
        PackageRegistry::Cargo => "cargo",
        PackageRegistry::Npm => "npm",
        PackageRegistry::Binaries => "binaries",
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(<sha2::Sha256 as sha2::Digest>::digest(bytes))
}

/// The package, made on its first publish. `Err` when a different name is taken that counts as
/// the same (Cargo: `floor_sdk` and `floor-sdk`).
async fn package_id(
    s: &PackagesState,
    registry: PackageRegistry,
    name: &str,
    description: &str,
) -> Result<Uuid> {
    if registry == PackageRegistry::Cargo {
        let same: Option<String> = sqlx::query_scalar(
            "SELECT name FROM packages.packages
              WHERE registry = 'cargo' AND replace(name, '_', '-') = replace($1, '_', '-')
                AND name <> $1",
        )
        .bind(name)
        .fetch_optional(&s.db)
        .await?;
        if let Some(other) = same {
            return Err(Error::conflict(format!(
                "{other} is already here, and counts as the same name as {name}"
            )));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO packages.packages (id, registry, name, description) VALUES ($1, $2, $3, $4)
         ON CONFLICT (registry, name) DO UPDATE
            SET description = CASE WHEN $4 = '' THEN packages.packages.description ELSE $4 END
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(registry_str(registry))
    .bind(name)
    .bind(description)
    .fetch_one(&s.db)
    .await?;
    Ok(id)
}

async fn find(s: &PackagesState, registry: PackageRegistry, name: &str) -> Result<Option<Uuid>> {
    Ok(
        sqlx::query_scalar("SELECT id FROM packages.packages WHERE registry = $1 AND name = $2")
            .bind(registry_str(registry))
            .bind(name)
            .fetch_optional(&s.db)
            .await?,
    )
}

/// Record a published version with its file, together; a version that's there already is
/// refused (versions never change once published).
async fn add_version(
    s: &PackagesState,
    package: Uuid,
    version: &str,
    meta: &serde_json::Value,
    file: &[u8],
    by: &str,
) -> Result<()> {
    let mut tx = s.db.begin().await?;
    let r = sqlx::query(
        "INSERT INTO packages.versions (package_id, version, meta, sha256, size, published_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(package)
    .bind(version)
    .bind(meta)
    .bind(sha256_hex(file))
    .bind(file.len() as i64)
    .bind(by)
    .execute(&mut *tx)
    .await;
    match r {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error::conflict(format!(
                "version {version} is already published; publish a new version"
            )));
        }
        Err(e) => return Err(e.into()),
        Ok(_) => {}
    }
    sqlx::query("INSERT INTO packages.files (package_id, version, data) VALUES ($1, $2, $3)")
        .bind(package)
        .bind(version)
        .bind(file)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

type VersionRow = (
    String,
    serde_json::Value,
    String,
    i64,
    bool,
    String,
    OffsetDateTime,
);

async fn versions(s: &PackagesState, package: Uuid) -> Result<Vec<VersionRow>> {
    Ok(sqlx::query_as(
        "SELECT version, meta, sha256, size, yanked, published_by, published_at
           FROM packages.versions WHERE package_id = $1 ORDER BY published_at",
    )
    .bind(package)
    .fetch_all(&s.db)
    .await?)
}

/// Every package, for the console.
pub async fn list(s: &PackagesState) -> Result<Vec<Package>> {
    type Row = (
        Uuid,
        String,
        String,
        String,
        i64,
        Option<OffsetDateTime>,
        OffsetDateTime,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.registry, p.name, p.description,
                (SELECT count(*) FROM packages.versions v WHERE v.package_id = p.id),
                (SELECT max(published_at) FROM packages.versions v WHERE v.package_id = p.id),
                p.created_at
           FROM packages.packages p ORDER BY p.name",
    )
    .fetch_all(&s.db)
    .await?;
    let mut out = Vec::new();
    for (id, registry, name, description, count, updated, created) in rows {
        let registry = parse_registry(&registry)?;
        out.push(Package {
            latest: latest(s, id, registry).await?,
            registry,
            name,
            description,
            versions: count,
            updated_at: updated.unwrap_or(created),
        });
    }
    Ok(out)
}

fn parse_registry(r: &str) -> Result<PackageRegistry> {
    match r {
        "cargo" => Ok(PackageRegistry::Cargo),
        "npm" => Ok(PackageRegistry::Npm),
        "binaries" => Ok(PackageRegistry::Binaries),
        _ => Err(Error::not_found(
            "the registries are cargo, npm and binaries",
        )),
    }
}

/// npm: the `latest` tag. Cargo: the highest version that isn't yanked (pre-releases only when
/// there's nothing else).
async fn latest(s: &PackagesState, id: Uuid, registry: PackageRegistry) -> Result<Option<String>> {
    if registry == PackageRegistry::Npm {
        let tag: Option<String> = sqlx::query_scalar(
            "SELECT version FROM packages.tags WHERE package_id = $1 AND tag = 'latest'",
        )
        .bind(id)
        .fetch_optional(&s.db)
        .await?;
        if tag.is_some() {
            return Ok(tag);
        }
    }
    let all: Vec<(String, bool)> =
        sqlx::query_as("SELECT version, yanked FROM packages.versions WHERE package_id = $1")
            .bind(id)
            .fetch_all(&s.db)
            .await?;
    let mut parsed: Vec<semver::Version> = all
        .iter()
        .filter(|(_, y)| !y)
        .filter_map(|(v, _)| semver::Version::parse(v).ok())
        .collect();
    parsed.sort();
    Ok(parsed
        .iter()
        .rev()
        .find(|v| v.pre.is_empty())
        .or(parsed.last())
        .map(ToString::to_string))
}

/// A package and every version, newest first, for the console.
pub async fn detail(s: &PackagesState, registry: &str, name: &str) -> Result<PackageDetail> {
    let registry = parse_registry(registry)?;
    let (id, description, created): (Uuid, String, OffsetDateTime) = sqlx::query_as(
        "SELECT id, description, created_at FROM packages.packages WHERE registry = $1 AND name = $2",
    )
    .bind(registry_str(registry))
    .bind(name)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found(format!("no package {name}")))?;
    let mut rows = versions(s, id).await?;
    rows.reverse();
    let tags: Vec<(String, String)> =
        sqlx::query_as("SELECT tag, version FROM packages.tags WHERE package_id = $1")
            .bind(id)
            .fetch_all(&s.db)
            .await?;
    let latest = latest(s, id, registry).await?;
    let install = match registry {
        PackageRegistry::Cargo => format!(
            "# .cargo/config.toml\n[registries.floor]\nindex = \"sparse+{}/packages/cargo/\"\ncredential-provider = \"cargo:token\"\n\n# Cargo.toml\n{name} = {{ version = \"{}\", registry = \"floor\" }}",
            s.base(),
            latest.as_deref().unwrap_or("*")
        ),
        PackageRegistry::Npm => {
            let scope = name.split('/').next().unwrap_or(name);
            let host = s.base().split_once("://").map_or(s.base(), |(_, h)| h);
            format!(
                "# .npmrc\n{scope}:registry={}/packages/npm/\n//{host}/packages/npm/:_authToken=${{FLOOR_TOKEN}}\n\nbun add {name}",
                s.base()
            )
        }
        PackageRegistry::Binaries if name == "floor" => format!(
            "# Linux, macOS
curl -fsSL {0}/install.sh | sh

# Windows (PowerShell)
irm {0}/install.ps1 | iex",
            s.base()
        ),
        PackageRegistry::Binaries => format!(
            "# The files, and their sums
curl -fsSL {}/packages/binaries/{name}/{}/SHA256SUMS",
            s.base(),
            latest.as_deref().unwrap_or("<version>")
        ),
    };
    Ok(PackageDetail {
        package: Package {
            registry,
            name: name.to_owned(),
            description,
            latest,
            versions: rows.len() as i64,
            updated_at: rows.first().map(|r| r.6).unwrap_or(created),
        },
        versions: rows
            .into_iter()
            .map(
                |(version, meta, sha256, size, yanked, published_by, published_at)| {
                    PackageVersion {
                        version,
                        size,
                        sha256,
                        yanked,
                        published_by,
                        published_at,
                        // Binaries keep their files in the version's meta; Cargo and npm have one.
                        files: serde_json::from_value(meta["files"].clone()).unwrap_or_default(),
                    }
                },
            )
            .collect(),
        tags: tags.into_iter().collect(),
        install,
    })
}

/// Yank or unyank a version.
pub async fn set_yanked(
    s: &PackagesState,
    registry: PackageRegistry,
    name: &str,
    version: &str,
    yanked: bool,
) -> Result<()> {
    let id = find(s, registry, name)
        .await?
        .ok_or_else(|| Error::not_found(format!("no package {name}")))?;
    let n = sqlx::query(
        "UPDATE packages.versions SET yanked = $3 WHERE package_id = $1 AND version = $2",
    )
    .bind(id)
    .bind(version)
    .bind(yanked)
    .execute(&s.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(Error::not_found(format!("{name} has no version {version}")));
    }
    Ok(())
}

/// Removes a package: every version, tag and file. Unlike yanking, lockfiles that name one of
/// its versions stop building, so it's for packages nobody should have (replaced, published by
/// mistake).
pub async fn delete(s: &PackagesState, registry: PackageRegistry, name: &str) -> Result<()> {
    let id = find(s, registry, name)
        .await?
        .ok_or_else(|| Error::not_found(format!("no package {name}")))?;
    sqlx::query("DELETE FROM packages.packages WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok(())
}

/// How Cargo wants errors: `{"errors": [{"detail": "…"}]}` with the status.
pub(crate) fn cargo_error(e: Error) -> Response {
    let status = e.clone_status();
    let detail = e.to_string();
    let mut res = (
        status,
        axum::Json(serde_json::json!({ "errors": [{ "detail": detail }] })),
    )
        .into_response();
    if status == axum::http::StatusCode::UNAUTHORIZED {
        res.headers_mut().insert(
            "www-authenticate",
            // Cargo asks again with the token from `cargo login --registry floor`.
            axum::http::HeaderValue::from_static("Cargo"),
        );
    }
    res
}

trait Status {
    fn clone_status(&self) -> axum::http::StatusCode;
}

impl Status for Error {
    fn clone_status(&self) -> axum::http::StatusCode {
        use axum::http::StatusCode;
        match self {
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Conflict(_) => StatusCode::CONFLICT,
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::Unauthorized => StatusCode::UNAUTHORIZED,
            Error::Forbidden(_) => StatusCode::FORBIDDEN,
            Error::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Error::Upstream(_) => StatusCode::BAD_GATEWAY,
            Error::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
