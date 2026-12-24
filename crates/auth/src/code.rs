//! What organization roles may do, when the app's code says it (docs/auth.md).
//!
//! `permissions.rs` and `permissions.ts` can name them (`"org:technician"`). The releases that
//! serve production then decide: as one goes live, the roles get the app's permissions it says and
//! lose the others, and the console shows them read-only. Floor's own `sys:` permissions stay the
//! console's, as do the roles themselves.
//!
//! A project can keep all of it in the console (`orgs.permissions_from`). One that had set
//! permissions there before its code named a role does, until somebody chooses the code: a deploy
//! mustn't undo what people set by hand.
//!
//! What a release says is in `deploys.permissions`; what serves, in `deploys.active`.

use std::collections::{BTreeMap, BTreeSet};

use floor::api::{
    AuthOrgSettings, AuthPermissionsFrom, AuthRoleDiff, AuthRoles, AuthRolesCode, AuthRolesRelease,
    UnknownRole,
};
use floor_core::{Error, Result};
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::orgs;

/// Permissions and the organization roles that have them.
pub type OrgGrants = BTreeMap<String, Vec<String>>;

/// What the code in production says. A project's targets add up.
#[derive(Debug, Clone, Default)]
pub struct Code {
    pub grants: OrgGrants,
    pub releases: Vec<AuthRolesRelease>,
}

impl Code {
    /// What it gives `role`.
    pub fn of(&self, role: &str) -> Vec<String> {
        self.grants
            .iter()
            .filter(|(_, roles)| roles.iter().any(|r| r == role))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Refuses a change by hand to what the code decides. Floor's own permissions aren't its.
    pub fn allows<'a>(&self, changed: impl IntoIterator<Item = &'a String>) -> Result<()> {
        let Some(p) = changed.into_iter().find(|p| !p.starts_with("sys:")) else {
            return Ok(());
        };
        let from: Vec<&str> = self.releases.iter().map(|r| r.release.as_str()).collect();
        Err(Error::conflict(format!(
            "the app's code says who has {p} ({}): change its permissions file and deploy, or \
             choose to set them in the console",
            from.join(", ")
        )))
    }

    fn add(&mut self, grants: &OrgGrants) {
        for (p, roles) in grants {
            let all = self.grants.entry(p.clone()).or_default();
            all.extend(roles.iter().cloned());
            all.sort();
            all.dedup();
        }
    }
}

/// A deployment's code, in the place of what its target serves now.
pub struct Instead<'a> {
    /// None when it serves nothing yet.
    pub target: Option<Uuid>,
    /// None when it names no organization role.
    pub grants: Option<&'a OrgGrants>,
}

type Row = (
    Uuid,
    String,
    Uuid,
    Option<String>,
    String,
    String,
    OffsetDateTime,
    Json<OrgGrants>,
);

/// None when no release in production names an organization role.
async fn read(
    tx: &mut PgConnection,
    project: Uuid,
    instead: Option<&Instead<'_>>,
) -> Result<Option<Code>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT t.id, t.name, d.id, d.artifact->>'release', d.commit_sha, p.file, a.since,
                p.org_roles
           FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.permissions p ON p.deployment_id = d.id
          WHERE t.project_id = $1 AND a.environment = 'production' AND p.org_roles IS NOT NULL
          ORDER BY t.name",
    )
    .bind(project)
    .fetch_all(tx)
    .await?;
    let mut code = Code::default();
    let mut any = false;
    for (id, target, deployment, release, commit, file, at, grants) in rows {
        if instead.is_some_and(|i| i.target == Some(id)) {
            continue;
        }
        any = true;
        code.add(&grants.0);
        code.releases.push(AuthRolesRelease {
            deployment,
            target,
            release: release.unwrap_or_default(),
            commit,
            file,
            at,
        });
    }
    if let Some(grants) = instead.and_then(|i| i.grants) {
        any = true;
        code.add(grants);
    }
    Ok(any.then_some(code))
}

/// The code that decides what organization roles may do; None when the console does.
pub async fn deciding(
    tx: &mut PgConnection,
    project: Uuid,
    settings: &AuthOrgSettings,
) -> Result<Option<Code>> {
    if settings.permissions_from != Some(AuthPermissionsFrom::Code) {
        return Ok(None);
    }
    read(tx, project, None).await
}

/// What the code says, held against what the roles have.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub changes: Vec<AuthRoleDiff>,
    /// The console decides, so `changes` is only what the code would change.
    pub console: bool,
}

/// Gives the roles what the code in production says, unless the console decides. None when the
/// code names no organization role.
pub async fn apply(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    actor: &str,
    release: Option<Uuid>,
) -> Result<Option<Said>> {
    write(db, project, settings, None, Some((actor, release))).await
}

/// What [`apply`] would do, if `instead` served. It changes nothing.
pub async fn preview(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    instead: Option<Instead<'_>>,
) -> Result<Option<Said>> {
    write(db, project, settings, instead, None).await
}

async fn write(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    instead: Option<Instead<'_>>,
    keep: Option<(&str, Option<Uuid>)>,
) -> Result<Option<Said>> {
    if read(&mut *db.acquire().await?, project, instead.as_ref())
        .await?
        .is_none()
    {
        return Ok(None);
    }
    orgs::ensure(db, project).await?;
    let mut tx = db.begin().await?;
    // Two targets that go live at once: the later one sees both.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('auth.code:' || $1::text, 0))")
        .bind(project)
        .execute(&mut *tx)
        .await?;
    let Some(code) = read(&mut tx, project, instead.as_ref()).await? else {
        return Ok(None);
    };
    let by_hand: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.role_permissions
                         WHERE project_id = $1 AND permission NOT LIKE 'sys:%')",
    )
    .bind(project)
    .fetch_one(&mut *tx)
    .await?;
    let keys: Vec<&String> = code.grants.keys().collect();
    sqlx::query(
        "INSERT INTO auth.permissions (project_id, key) SELECT $1, unnest($2::text[])
         ON CONFLICT DO NOTHING",
    )
    .bind(project)
    .bind(&keys)
    .execute(&mut *tx)
    .await?;
    // In order, so this and a save in the console wait for each other instead of deadlocking.
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM auth.roles WHERE project_id = $1 ORDER BY key FOR UPDATE",
    )
    .bind(project)
    .fetch_all(&mut *tx)
    .await?;
    let mut diffs = Vec::new();
    for role in roles {
        let mut perms: Vec<String> = sqlx::query_scalar(
            "SELECT permission FROM auth.role_permissions
              WHERE project_id = $1 AND role = $2 AND permission LIKE 'sys:%'",
        )
        .bind(project)
        .bind(&role)
        .fetch_all(&mut *tx)
        .await?;
        perms.extend(code.of(&role));
        let d = orgs::set_permissions(&mut tx, project, &role, perms, settings).await?;
        if !d.gained.is_empty() || !d.lost.is_empty() {
            diffs.push(d);
        }
    }
    let console = match settings.permissions_from {
        Some(from) => from == AuthPermissionsFrom::Console,
        // The first time the code names a role.
        None => by_hand && !diffs.is_empty(),
    };
    if let Some((actor, release)) = keep {
        if console {
            tx.rollback().await?;
        } else {
            let release = code.releases.iter().find(|r| Some(r.deployment) == release);
            // The first deploy whose code decides shows in the changes even when it changed nothing.
            if !diffs.is_empty() || settings.permissions_from.is_none() {
                orgs::record_as(&mut tx, project, actor, diffs.clone(), None, None, release)
                    .await?;
            }
            tx.commit().await?;
        }
        if settings.permissions_from.is_none() {
            let from = if console { "console" } else { "code" };
            sqlx::query(
                "INSERT INTO auth.settings (project_id, orgs, updated_by) VALUES ($1, $2, $3)
                 ON CONFLICT (project_id) DO UPDATE SET orgs = auth.settings.orgs || EXCLUDED.orgs",
            )
            .bind(project)
            .bind(serde_json::json!({ "permissions_from": from }))
            .bind(actor)
            .execute(db)
            .await?;
        }
    }
    Ok(Some(Said {
        changes: diffs,
        console,
    }))
}

/// The roles in `named` that aren't among `has`, by what the code gives them.
pub fn unknown(named: &BTreeMap<String, BTreeSet<String>>, has: &[&str]) -> Vec<UnknownRole> {
    named
        .iter()
        .filter(|(r, _)| !has.contains(&r.as_str()))
        .map(|(role, permissions)| UnknownRole {
            role: role.clone(),
            permissions: permissions.iter().cloned().collect(),
            meant: has
                .iter()
                .map(|h| (distance(role, h), h))
                .filter(|(d, h)| *d <= 2 && *d * 2 < h.chars().count())
                .min()
                .map(|(_, h)| (*h).to_owned()),
        })
        .collect()
}

/// Permissions by the organization role that has them.
pub fn by_role(grants: &OrgGrants) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::<_, BTreeSet<_>>::new();
    for (p, roles) in grants {
        for r in roles {
            out.entry(r.clone()).or_default().insert(p.clone());
        }
    }
    out
}

/// How many letters to add, drop or change to make one word the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != *y)).min(row[j].min(row[j + 1]) + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

#[derive(serde::Deserialize)]
struct Check {
    what: String,
    can: Option<String>,
}

/// The project's roles for the console: with what the code says, and what checks each permission.
pub async fn with(db: &PgPool, project: Uuid, settings: &AuthOrgSettings) -> Result<AuthRoles> {
    let mut out = orgs::roles(db, project, settings).await?;
    out.code = read(&mut *db.acquire().await?, project, None)
        .await?
        .map(|c| AuthRolesCode {
            decides: settings.permissions_from == Some(AuthPermissionsFrom::Code),
            unknown: {
                let has: Vec<&str> = out.roles.iter().map(|r| r.key.as_str()).collect();
                unknown(&by_role(&c.grants), &has)
            },
            permissions: c.grants.into_keys().collect(),
            releases: c.releases,
        });
    let checks: Vec<Json<Vec<Check>>> = sqlx::query_scalar(
        "SELECT p.checks FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN deploys.permissions p ON p.deployment_id = a.deployment_id
          WHERE t.project_id = $1 AND a.environment = 'production' ORDER BY t.name",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    if checks.is_empty() {
        return Ok(out);
    }
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for c in checks.into_iter().flat_map(|c| c.0) {
        if let Some(p) = c.can {
            by.entry(p).or_default().insert(c.what);
        }
    }
    let by = by
        .into_iter()
        .map(|(p, whats)| (p, whats.into_iter().collect()));
    out.checks = Some(by.collect());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_misspelt_role_is_named_with_what_it_meant() {
        assert_eq!(distance("gaurd", "guard"), 2);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("admin", "admin"), 0);
        let roles = ["gaurd", "guard", "it", "driver"].map(String::from);
        let named = by_role(&[("gates:open".to_owned(), roles.to_vec())].into());
        let u = unknown(&named, &["admin", "guard", "user"]);
        let meant: Vec<_> = u
            .iter()
            .map(|u| (u.role.as_str(), u.meant.as_deref()))
            .collect();
        assert_eq!(
            meant,
            [("driver", None), ("gaurd", Some("guard")), ("it", None)]
        );
        assert_eq!(u[0].permissions, ["gates:open"]);
    }
}
