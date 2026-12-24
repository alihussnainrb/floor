//! Personal access tokens (`flp_…`): a long-lived token for scripts, CI, the CLI and AI tools
//! (MCP), a super admin's or a customer's. Only a SHA-256 is kept. A customer's token reaches no
//! further than they do: their team's projects.
//!
//! A token reaches either everything its operator can (at `read` or `write`), or only the
//! [`Area`]s it lists, each at `read` or `write`; and, optionally, only some projects.
//! [`crate::auth::operator`] checks a request against that.

use std::collections::BTreeMap;

use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::Json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::tokens;

pub const PREFIX: &str = "flp_";

/// How far a token goes: only read, or read and change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Read,
    Write,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

fn default_scope() -> Scope {
    Scope::Read
}

/// A part of Floor's API, by the routes it covers ([`Area::of_path`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    /// The floor CLI's releases: write publishes them (downloads need no token).
    Packages,
    /// Deployments, releases, build variables, linked repos, workers, backends.
    Deploys,
    /// A project's database, cache, KV, files, queues, jobs, cron, secrets, webhooks, realtime.
    Data,
    /// Devices, claim codes, firmware releases, signing keys, cameras, MQTT.
    Devices,
    /// Messaging (email, SMS, push and their providers), templates and AI.
    Messages,
    /// Logs, metrics, alerts, the audit log.
    Watch,
    /// Everything else: people, projects, settings, gateway, backups.
    Platform,
}

impl Area {
    pub const ALL: [Area; 7] = [
        Area::Packages,
        Area::Deploys,
        Area::Data,
        Area::Devices,
        Area::Messages,
        Area::Watch,
        Area::Platform,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Packages => "packages",
            Self::Deploys => "deploys",
            Self::Data => "data",
            Self::Devices => "devices",
            Self::Messages => "messages",
            Self::Watch => "watch",
            Self::Platform => "platform",
        }
    }

    /// The area a route belongs to, by its first path segment (after `/v1`, and after
    /// `/projects/{slug}` for a project's routes), and the project it's for. Anything not named
    /// here is `Platform`.
    pub fn of_path(path: &str) -> (Area, Option<&str>) {
        let path = path.strip_prefix("/v1").unwrap_or(path);
        // `/admin/logs` is Floor's own logs: the same part of Floor as a project's.
        let path = path
            .strip_prefix("/admin")
            .filter(|p| p.starts_with('/'))
            .unwrap_or(path);
        let mut segments = path.trim_start_matches('/').split('/');
        let first = segments.next().unwrap_or_default();
        if first == "projects" {
            return match segments.next().filter(|s| !s.is_empty()) {
                Some(slug) => (
                    Self::of_segment(segments.next().unwrap_or_default()),
                    Some(slug),
                ),
                None => (Area::Platform, None),
            };
        }
        (Self::of_segment(first), None)
    }

    fn of_segment(segment: &str) -> Area {
        match segment {
            "packages" => Area::Packages,
            "deployments" | "bundles" | "build-env" | "repos" | "deploy-variables" | "workers"
            | "backends" | "functions" => Area::Deploys,
            "database" | "databases" | "cache" | "caches" | "kv" | "blobs" | "queues" | "jobs"
            | "cron" | "secrets" | "webhooks" | "webhook-deliveries" | "realtime" | "ingest"
            | "kv-usage" | "kv-prefixes" | "blob-store" | "blob-rules" | "sql" => Area::Data,
            "devices"
            | "fleet"
            | "claim-codes"
            | "releases"
            | "signing-keys"
            | "media"
            | "mqtt"
            | "device-types"
            | "telemetry"
            | "enrollment-groups"
            | "certificate-authorities"
            | "quarantine"
            | "enrollments" => Area::Devices,
            "messages" | "messaging" | "email" | "templates" | "ai" => Area::Messages,
            "logs" | "metrics" | "alerts" | "audit" | "rules" => Area::Watch,
            _ => Area::Platform,
        }
    }
}

impl std::fmt::Display for Area {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AccessToken {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub name: String,
    /// The first characters, to tell tokens apart: `flp_AbCd…`.
    pub prefix: String,
    /// With no `areas`: how far it goes everywhere. With areas: the most any of them allows.
    pub scope: Scope,
    /// The only areas it reaches, each read or write; none for every area.
    pub areas: Option<BTreeMap<Area, Scope>>,
    /// The only projects it touches; none for every project.
    pub projects: Option<Vec<String>>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, Deserialize)]
pub struct CreateAccessToken {
    pub name: String,
    /// Everywhere, when `areas` is none. Ignored with `areas`.
    #[serde(default = "default_scope")]
    pub scope: Scope,
    /// Only these areas, each read or write.
    #[serde(default)]
    pub areas: Option<BTreeMap<Area, Scope>>,
    /// Only these projects (slugs).
    #[serde(default)]
    pub projects: Option<Vec<String>>,
    /// Days until it stops; none for a token that never expires.
    pub expires_in_days: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct NewAccessToken {
    pub token: AccessToken,
    /// Shown once.
    pub secret: String,
}

/// The operator behind a working token, and what the token reaches.
#[derive(Debug, Clone)]
pub struct TokenUser {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub operator: bool,
    /// A customer's token: like their console session, only their team's projects.
    pub customer: bool,
    pub org_id: Option<Uuid>,
    /// Whether their team is active (not suspended).
    pub org_active: bool,
    pub scope: Scope,
    pub areas: Option<BTreeMap<Area, Scope>>,
    pub projects: Option<Vec<String>>,
}

type Row = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    String,
    Option<Json<BTreeMap<Area, Scope>>>,
    Option<Vec<String>>,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
);

const COLUMNS: &str = "t.id, t.user_id, u.email, t.name, t.prefix, t.scope, t.areas, t.projects, \
    t.created_at, t.last_used_at, t.expires_at, t.revoked_at";

fn scope_of(s: &str) -> Scope {
    if s == "write" {
        Scope::Write
    } else {
        Scope::Read
    }
}

fn from_row(r: Row) -> AccessToken {
    AccessToken {
        id: r.0,
        user_id: r.1,
        email: r.2,
        name: r.3,
        prefix: r.4,
        scope: scope_of(&r.5),
        areas: r.6.map(|j| j.0),
        projects: r.7,
        created_at: r.8,
        last_used_at: r.9,
        expires_at: r.10,
        revoked_at: r.11,
    }
}

pub async fn create(db: &PgPool, user_id: Uuid, req: CreateAccessToken) -> Result<NewAccessToken> {
    create_for(db, user_id, req, None).await
}

/// A token, made by an AI tool's sign-in (`client`) or by hand.
pub(crate) async fn create_for(
    db: &PgPool,
    user_id: Uuid,
    req: CreateAccessToken,
    client: Option<Uuid>,
) -> Result<NewAccessToken> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("a token's name is 1 to 80 characters"));
    }
    let expires_at = match req.expires_in_days {
        Some(0) => return Err(Error::invalid("a token lasts at least a day")),
        Some(d) if d > 3650 => return Err(Error::invalid("a token lasts at most 3650 days")),
        Some(d) => Some(OffsetDateTime::now_utc() + Duration::days(i64::from(d))),
        None => None,
    };
    let scope = match &req.areas {
        Some(areas) if areas.is_empty() => {
            return Err(Error::invalid(
                "give the token at least one area, or leave areas out for every area",
            ));
        }
        Some(areas) => areas.values().copied().max().unwrap_or(Scope::Read),
        None => req.scope,
    };
    let projects = match req.projects {
        Some(slugs) => {
            let mut slugs: Vec<String> = slugs.into_iter().map(|s| s.trim().to_owned()).collect();
            slugs.sort();
            slugs.dedup();
            if slugs.is_empty() || slugs.iter().any(String::is_empty) {
                return Err(Error::invalid(
                    "give the token at least one project, or leave projects out for every project",
                ));
            }
            // A customer names only their own team's projects.
            let team: Option<Uuid> =
                sqlx::query_scalar("SELECT org_id FROM identity.users WHERE id = $1 AND customer")
                    .bind(user_id)
                    .fetch_optional(db)
                    .await?
                    .flatten();
            let known: Vec<String> = sqlx::query_scalar(
                "SELECT slug FROM core.projects
                  WHERE slug = ANY($1) AND ($2::uuid IS NULL OR org_id = $2)",
            )
            .bind(&slugs)
            .bind(team)
            .fetch_all(db)
            .await?;
            if let Some(missing) = slugs.iter().find(|s| !known.contains(s)) {
                return Err(Error::invalid(format!("there's no project {missing}")));
            }
            Some(slugs)
        }
        None => None,
    };
    let secret = tokens::generate(PREFIX)?;
    let prefix = format!("{}…", &secret[..PREFIX.len() + 6]);
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.access_tokens
             (id, user_id, name, prefix, token_hash, scope, areas, projects, expires_at, client_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(user_id)
    .bind(name)
    .bind(&prefix)
    .bind(tokens::hash(&secret))
    .bind(scope.as_str())
    .bind(req.areas.map(Json))
    .bind(projects)
    .bind(expires_at)
    .bind(client)
    .execute(db)
    .await?;
    let token = get(db, id).await?;
    Ok(NewAccessToken { token, secret })
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<AccessToken> {
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
          WHERE t.id = $1"
    )))
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.map(from_row)
        .ok_or_else(|| Error::not_found(format!("access token {id}")))
}

/// Every token (operators see each other's, to revoke a leaked one), newest first.
pub async fn list(db: &PgPool, user_id: Option<Uuid>) -> Result<Vec<AccessToken>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
          WHERE ($1::uuid IS NULL OR t.user_id = $1)
          ORDER BY t.revoked_at IS NOT NULL, t.created_at DESC"
    )))
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// Revokes every working token of `user_id` (taken out of a team, say).
pub async fn revoke_all(conn: &mut sqlx::PgConnection, user_id: Uuid) -> Result<()> {
    sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = now()
          WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn revoke(db: &PgPool, id: Uuid) -> Result<AccessToken> {
    let done = sqlx::query(
        "UPDATE identity.access_tokens SET revoked_at = coalesce(revoked_at, now()) WHERE id = $1",
    )
    .bind(id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("access token {id}")));
    }
    get(db, id).await
}

/// Whether an AI tool's sign-in made token `id` (and not a person, by hand).
pub(crate) async fn is_ai_tools(db: &PgPool, id: Uuid) -> Result<bool> {
    Ok(
        sqlx::query_scalar(
            "SELECT client_id IS NOT NULL FROM identity.access_tokens WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(db)
        .await?
        .unwrap_or(false),
    )
}

type AuthRow = (
    Uuid,
    Uuid,
    String,
    bool,
    bool,
    Option<Uuid>,
    bool,
    String,
    Option<Json<BTreeMap<Area, Scope>>>,
    Option<Vec<String>>,
    bool,
    bool,
);

/// The account behind a working token, noting that it was used (at most once a minute).
pub async fn authenticate(db: &PgPool, secret: &str) -> Result<Option<TokenUser>> {
    let row: Option<AuthRow> = sqlx::query_as(
        "SELECT t.id, u.id, u.email, u.operator, u.customer, u.org_id,
                COALESCE(o.status = 'active', false), t.scope, t.areas, t.projects,
                t.last_used_at IS NULL OR t.last_used_at < now() - interval '1 minute',
                t.client_id IS NOT NULL AND u.customer
                    AND COALESCE(o.ai_tools_look_only, false)
           FROM identity.access_tokens t JOIN identity.users u ON u.id = t.user_id
           LEFT JOIN identity.orgs o ON o.id = u.org_id
          WHERE t.token_hash = $1 AND t.revoked_at IS NULL
            AND (t.expires_at IS NULL OR t.expires_at > now())
            AND u.status = 'active'",
    )
    .bind(tokens::hash(secret))
    .fetch_optional(db)
    .await?;
    let Some((
        id,
        user_id,
        email,
        operator,
        customer,
        org_id,
        org_active,
        scope,
        areas,
        projects,
        stale,
        look_only,
    )) = row
    else {
        return Ok(None);
    };
    // Noted at most once a minute: no row write (and lock) on every request.
    if stale {
        sqlx::query(
            "UPDATE identity.access_tokens SET last_used_at = now()
             WHERE id = $1 AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
        )
        .bind(id)
        .execute(db)
        .await?;
    }
    Ok(Some(TokenUser {
        id,
        user_id,
        email,
        operator,
        customer,
        org_id,
        org_active,
        // An AI tool of a team that holds them to look only, whatever it was allowed.
        scope: if look_only {
            Scope::Read
        } else {
            scope_of(&scope)
        },
        areas: areas.map(|j| {
            let mut a = j.0;
            if look_only {
                a.values_mut().for_each(|v| *v = Scope::Read);
            }
            a
        }),
        projects,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_fall_in_areas() {
        let cases = [
            ("/packages/binaries/floor/latest", Area::Packages, None),
            ("/v1/admin/packages/binaries/floor", Area::Packages, None),
            ("/v1/projects/sac/bundles", Area::Deploys, Some("sac")),
            (
                "/v1/projects/sac/database/connection",
                Area::Data,
                Some("sac"),
            ),
            ("/v1/projects/sac/claim-codes", Area::Devices, Some("sac")),
            ("/v1/projects/sac/messaging", Area::Messages, Some("sac")),
            ("/v1/projects/sac", Area::Platform, Some("sac")),
            ("/v1/projects/sac/roles", Area::Platform, Some("sac")),
            ("/v1/projects", Area::Platform, None),
            ("/v1/admin/deployments", Area::Deploys, None),
            ("/v1/admin/devices/abc/revoke", Area::Devices, None),
            ("/v1/admin/logs", Area::Watch, None),
            ("/v1/admin/audit/actors", Area::Watch, None),
            ("/v1/admin/domains/routes", Area::Platform, None),
            ("/v1/admin/users", Area::Platform, None),
            ("/v1/whatever-comes-next", Area::Platform, None),
        ];
        for (path, area, project) in cases {
            assert_eq!(Area::of_path(path), (area, project), "{path}");
        }
    }

    #[test]
    fn areas_read_and_write_as_json() {
        let req: CreateAccessToken = serde_json::from_str(
            r#"{"name":"publish","areas":{"packages":"write","watch":"read"},"projects":["sac"]}"#,
        )
        .unwrap();
        let areas = req.areas.unwrap();
        assert_eq!(areas[&Area::Packages], Scope::Write);
        assert_eq!(areas[&Area::Watch], Scope::Read);
        assert_eq!(req.scope, Scope::Read);
        assert!(
            serde_json::from_str::<CreateAccessToken>(r#"{"name":"x","areas":{"nope":"read"}}"#)
                .is_err()
        );
    }
}
