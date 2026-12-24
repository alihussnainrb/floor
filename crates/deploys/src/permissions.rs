//! What a release's code says about who may do what, and what that changes.
//!
//! Functions say it in their manifest, a Rust backend in `.floor/permissions.json`, which
//! `floor build` writes. As a release goes live its deployment's log and page show what each role
//! gets and loses against the release it replaces, and name the roles the project doesn't have.
//! Organization roles the code names then get what it says (`floor_auth::code`).
//!
//! The app checks its own project roles, so for them this only tells. Nothing here stops a
//! deployment: it serves by then.

use std::collections::{BTreeMap, BTreeSet};

use floor::api::{AuthPermissionsFrom, AuthRoleDiff, DeployPermissions};
use floor_auth::code::{self, Instead, OrgGrants, Said};
use floor_auth::orgs;
use floor_core::{Error, Result};
use floor_engine::functions::manifest::{Access, Grants, Manifest, Runtime};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use crate::deployments::{Plan, event};
use crate::{DeploysState, apps, functions};

/// Where a Rust backend's build says it.
const FILE: &str = ".floor/permissions.json";
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_PERMISSIONS: usize = 500;
const MAX_CHECKS: usize = 2_000;
/// The most changes a deployment's log has lines for; its page shows them all.
const MAX_LINES: usize = 40;

/// What a release's code says.
#[derive(Debug, Clone, Default, Deserialize)]
struct Declared {
    permissions: BTreeMap<String, Grants>,
    #[serde(default)]
    checks: Vec<Check>,
    /// Where the code says it.
    #[serde(skip)]
    file: &'static str,
}

/// A route or channel that asks for a permission, or for roles.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Check {
    /// `POST /api/gates/{lane}/open`.
    what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    can: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    roles: Vec<String>,
}

impl From<Manifest> for Declared {
    fn from(m: Manifest) -> Self {
        let mut checks = Vec::new();
        for r in m.routes {
            let (can, roles) = match r.access {
                Access::Can(p) => (Some(p), vec![]),
                Access::Roles(roles) => (None, roles),
                _ => continue,
            };
            checks.push(Check {
                what: format!("{} {}", r.method, r.path),
                can,
                roles,
            });
        }
        for c in m.channels {
            if c.permission.is_some() || !c.roles.is_empty() {
                checks.push(Check {
                    what: format!("channel {}", c.name),
                    can: c.permission,
                    roles: c.roles,
                });
            }
        }
        Self {
            permissions: m.permissions,
            checks,
            file: match m.runtime {
                Runtime::Bun => "permissions.ts",
                Runtime::Native => "permissions.rs",
            },
        }
    }
}

impl Declared {
    fn check(&self) -> Result<()> {
        if self.permissions.len() > MAX_PERMISSIONS || self.checks.len() > MAX_CHECKS {
            return Err(Error::invalid(format!(
                "at most {MAX_PERMISSIONS} permissions, and {MAX_CHECKS} routes that check them"
            )));
        }
        // Floor keeps what organization roles may do, so these follow its rules.
        for (p, g) in self
            .permissions
            .iter()
            .filter(|(_, g)| !g.org_roles.is_empty())
        {
            let refused = |e: Error| {
                Error::invalid(format!(
                    "the code gives organization roles the permission {p:?}: {e}"
                ))
            };
            if orgs::permission_key(p).map_err(refused)? != *p {
                return Err(refused(Error::invalid("it's in lower case")));
            }
            for r in &g.org_roles {
                if orgs::role_key(r).map_err(refused)? != *r {
                    return Err(refused(Error::invalid("a role's key is in lower case")));
                }
            }
        }
        Ok(())
    }

    /// None when it names no organization role.
    fn org_grants(&self) -> Option<OrgGrants> {
        let all: OrgGrants = self
            .permissions
            .iter()
            .filter(|(_, g)| !g.org_roles.is_empty())
            .map(|(p, g)| (p.clone(), g.org_roles.clone()))
            .collect();
        (!all.is_empty()).then_some(all)
    }
}

/// By project role: what it may do, limits included.
type ByRole = BTreeMap<String, BTreeSet<String>>;

fn by_role(permissions: &BTreeMap<String, Grants>) -> ByRole {
    let mut out = ByRole::new();
    for (p, g) in permissions {
        for r in &g.roles {
            out.entry(r.clone()).or_default().insert(p.clone());
        }
        for (r, limits) in &g.limited {
            if !g.roles.contains(r) {
                let mut limits = limits.clone();
                limits.sort();
                out.entry(r.clone())
                    .or_default()
                    .insert(format!("{p} ({})", limits.join(", ")));
            }
        }
    }
    out
}

/// What the files of deployment `id` say; None when they say nothing.
async fn read(
    s: &DeploysState,
    id: Uuid,
    project: &str,
    settings: &serde_json::Value,
) -> Result<Option<Declared>> {
    let d: Declared = if functions::is(settings) {
        functions::manifest(s, id, project, settings).await?.into()
    } else {
        let dir = apps::dir(s, id);
        let file = tokio::task::spawn_blocking(move || apps::read(&dir, FILE, MAX_FILE))
            .await
            .map_err(|e| Error::Internal(e.into()))?;
        let bytes = match file {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::invalid(format!("{FILE} in the release: {e}"))),
        };
        let said: Declared = serde_json::from_slice(&bytes)
            .map_err(|e| Error::invalid(format!("{FILE} in the release: {e}")))?;
        Declared {
            file: "permissions.rs",
            ..said
        }
    };
    d.check()?;
    Ok(Some(d))
}

async fn write(s: &DeploysState, id: Uuid, d: &Declared) -> Result<()> {
    sqlx::query(
        "INSERT INTO deploys.permissions (deployment_id, grants, checks, file, org_roles)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (deployment_id) DO NOTHING",
    )
    .bind(id)
    .bind(Json(&d.permissions))
    .bind(Json(&d.checks))
    .bind(d.file)
    .bind(d.org_grants().map(Json))
    .execute(&s.db)
    .await?;
    Ok(())
}

/// Keeps what a new deployment's files say. What's no good is the uploader's to hear of.
pub(crate) async fn keep(s: &DeploysState, p: &Plan) -> Result<()> {
    match read(s, p.id, &p.project, &p.settings).await? {
        Some(d) => write(s, p.id, &d).await,
        None => Ok(()),
    }
}

/// A promoted deployment says what its preview did.
pub(crate) async fn copy(s: &DeploysState, from: Uuid, to: Uuid) -> Result<()> {
    sqlx::query(
        "INSERT INTO deploys.permissions (deployment_id, grants, checks, file, org_roles)
         SELECT $2, grants, checks, file, org_roles FROM deploys.permissions WHERE deployment_id = $1",
    )
    .bind(from)
    .bind(to)
    .execute(&s.db)
    .await?;
    Ok(())
}

async fn kept(s: &DeploysState, id: Uuid) -> Result<Option<Declared>> {
    type Row = (Json<BTreeMap<String, Grants>>, Json<Vec<Check>>);
    let row: Option<Row> =
        sqlx::query_as("SELECT grants, checks FROM deploys.permissions WHERE deployment_id = $1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?;
    Ok(row.map(|(p, c)| Declared {
        permissions: p.0,
        checks: c.0,
        file: "",
    }))
}

/// What the code of the release that serves says, before `p` does.
pub(crate) struct Replaced(Option<Declared>);

pub(crate) async fn replaced(s: &DeploysState, p: &Plan) -> Result<Replaced> {
    Ok(Replaced(serving(s, p.target_id, p.id, &p.project).await?))
}

/// What the code that serves `target` says, unless that's deployment `other`.
async fn serving(
    s: &DeploysState,
    target: Uuid,
    other: Uuid,
    project: &str,
) -> Result<Option<Declared>> {
    let serves: Option<(Uuid, serde_json::Value)> = sqlx::query_as(
        "SELECT d.id, coalesce(d.settings, t.settings) FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.targets t ON t.id = a.target_id
          WHERE a.target_id = $1 AND a.environment = 'production' AND d.id <> $2",
    )
    .bind(target)
    .bind(other)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, settings)) = serves else {
        return Ok(None);
    };
    let mut said = kept(s, id).await?;
    if said.is_none() {
        // Deployed before Floor kept this: its files still say it.
        said = read(s, id, project, &settings).await.ok().flatten();
    }
    Ok(said)
}

/// `p` serves: gives organization roles what its code says, and tells what changed.
pub(crate) async fn went_live(s: &DeploysState, p: &Plan, replaced: Replaced) {
    if let Err(e) = tell(s, p, replaced.0).await {
        tracing::error!(deployment = %p.id, error = %e, "a release's permissions");
        event(
            s,
            p.id,
            "error",
            format!(
                "Organization roles may not have what this release gives them, deploy it again: {e}"
            ),
        )
        .await;
    }
}

async fn tell(s: &DeploysState, p: &Plan, before: Option<Declared>) -> Result<()> {
    let now = match kept(s, p.id).await? {
        Some(d) => Some(d),
        // An earlier release, from before Floor kept this.
        None => {
            let d = read(s, p.id, &p.project, &p.settings).await?;
            if let Some(d) = &d {
                write(s, p.id, d).await?;
            }
            d
        }
    };
    let by: String = sqlx::query_scalar("SELECT created_by FROM deploys.deployments WHERE id = $1")
        .bind(p.id)
        .fetch_one(&s.db)
        .await?;
    let settings = floor_auth::settings::get(&s.db, p.project_id).await?.orgs;
    let said = code::apply(&s.db, p.project_id, &settings, &by, Some(p.id)).await?;
    let had = before.as_ref().and_then(Declared::org_grants).is_some();
    let names = now.as_ref().and_then(Declared::org_grants).is_some();
    if had && !names && said.is_none() {
        event(
            s,
            p.id,
            "warn",
            "The code names no organization roles any more: they keep what they had, and the \
             console sets it from now on",
        )
        .await;
    }
    let Some(now) = now else {
        return Ok(());
    };
    let mut c = compare(s, p.project_id, before.as_ref(), &now, said).await?;
    for (level, line) in lines(&c, true) {
        event(s, p.id, level, line).await;
    }

    // In an environment: what it means for the project's production.
    let parent: Option<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT p.id, p.slug, t.id FROM core.projects c JOIN core.projects p ON p.id = c.parent_id
           LEFT JOIN deploys.targets t ON t.project_id = p.id AND t.name = $2
          WHERE c.id = $1",
    )
    .bind(p.project_id)
    .bind(&p.target)
    .fetch_optional(&s.db)
    .await?;
    if let Some((id, slug, target)) = parent {
        let before = match target {
            Some(t) => serving(s, t, p.id, &slug).await?,
            None => None,
        };
        let grants = now.org_grants();
        let instead = Instead {
            target,
            grants: grants.as_ref(),
        };
        let settings = floor_auth::settings::get(&s.db, id).await?.orgs;
        let said = code::preview(&s.db, id, &settings, Some(instead)).await?;
        let would = compare(s, id, before.as_ref(), &now, said).await?;
        for (level, line) in lines(&would, false) {
            event(s, p.id, level, line).await;
        }
        c.production = Some(Box::new(would));
    }
    sqlx::query("UPDATE deploys.permissions SET changes = $2 WHERE deployment_id = $1")
        .bind(p.id)
        .bind(Json(&c))
        .execute(&s.db)
        .await?;
    Ok(())
}

/// What a release changes in a project, against the one `before` it.
async fn compare(
    s: &DeploysState,
    project: Uuid,
    before: Option<&Declared>,
    now: &Declared,
    org: Option<Said>,
) -> Result<DeployPermissions> {
    let users: Vec<(String, i64)> = sqlx::query_as(
        "SELECT r.role, (SELECT count(*) FROM auth.users u
                          WHERE u.project_id = r.project_id AND u.role = r.role)
           FROM identity.project_roles r WHERE r.project_id = $1",
    )
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let mut named = by_role(&now.permissions);
    let mut roles = before.map_or(vec![], |b| diff(&by_role(&b.permissions), &named, &users));
    for r in now.checks.iter().flat_map(|c| &c.roles) {
        named.entry(r.clone()).or_default();
    }
    let has: Vec<&str> = users.iter().map(|(r, _)| r.as_str()).collect();
    // Nobody can hold the ones the project doesn't have.
    roles.retain(|d| has.contains(&d.role.as_str()));
    let unknown_roles = code::unknown(&named, &has);

    let has: Vec<String> = sqlx::query_scalar("SELECT key FROM auth.roles WHERE project_id = $1")
        .bind(project)
        .fetch_all(&s.db)
        .await?;
    let has: Vec<&str> = has.iter().map(String::as_str).collect();
    let grants = now.org_grants().unwrap_or_default();
    let org = org.unwrap_or_default();
    Ok(DeployPermissions {
        roles,
        org_roles: org.changes,
        unknown_roles,
        unknown_org_roles: code::unknown(&code::by_role(&grants), &has),
        console: org.console && !grants.is_empty(),
        production: None,
    })
}

fn diff(before: &ByRole, now: &ByRole, users: &[(String, i64)]) -> Vec<AuthRoleDiff> {
    let roles: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
    let none = BTreeSet::new();
    let mut out = Vec::new();
    for role in roles {
        let (a, b) = (
            before.get(role).unwrap_or(&none),
            now.get(role).unwrap_or(&none),
        );
        if a != b {
            out.push(AuthRoleDiff {
                role: role.clone(),
                gained: b.difference(a).cloned().collect(),
                lost: a.difference(b).cloned().collect(),
                people: users.iter().find(|(r, _)| r == role).map_or(0, |u| u.1),
                orgs: 0,
            });
        }
    }
    out
}

/// The changes as the deployment's log has them; not `live`, those it would make in production.
fn lines(c: &DeployPermissions, live: bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let org_roles = if c.console { &vec![] } else { &c.org_roles };
    for (kind, diffs) in [("", &c.roles), ("organization role ", org_roles)] {
        for d in diffs {
            let people = match d.people {
                0 => "held by nobody".to_owned(),
                1 => "1 person".to_owned(),
                n => format!("{n} people"),
            };
            let role = format!("{kind}{}", d.role);
            for (level, does, would, what) in [
                ("warn", "loses", "would lose", &d.lost),
                ("info", "gets", "would get", &d.gained),
            ] {
                if !what.is_empty() {
                    let (start, does) = if live {
                        ("Permissions", does)
                    } else {
                        ("In production", would)
                    };
                    out.push((
                        level,
                        format!("{start}: {role} {does} {}, {people}", what.join(" and ")),
                    ));
                }
            }
        }
    }
    let more = out.len().saturating_sub(MAX_LINES);
    out.truncate(MAX_LINES);
    if more > 0 {
        out.push(("warn", format!("Permissions: {more} more changes")));
    }
    let whose = if live { "the project" } else { "production" };
    for (kind, list) in [
        ("role", &c.unknown_roles),
        ("organization role", &c.unknown_org_roles),
    ] {
        for u in list {
            let meant = u.meant.as_ref();
            let meant = meant.map_or(String::new(), |m| format!(". Did you mean {m:?}?"));
            out.push((
                "warn",
                format!(
                    "The code names the {kind} {:?}, which {whose} doesn't have{meant}",
                    u.role
                ),
            ));
        }
    }
    if c.console && live {
        out.push((
            "warn",
            "The code names organization roles, but this project sets what they may do in the \
             console, so they stay as they are"
                .into(),
        ));
    }
    out
}

/// A target serves nothing any more: what its code gave organization roles goes, unless it was
/// the last that said anything.
pub(crate) async fn retired(s: &DeploysState, project: Uuid) -> Result<()> {
    let settings = floor_auth::settings::get(&s.db, project).await?.orgs;
    if settings.permissions_from == Some(AuthPermissionsFrom::Code) {
        code::apply(&s.db, project, &settings, "deploys", None).await?;
    }
    Ok(())
}

/// What going live changed, for the deployment's page.
pub(crate) async fn changes(s: &DeploysState, id: Uuid) -> Result<Option<DeployPermissions>> {
    let c: Option<Option<Json<DeployPermissions>>> =
        sqlx::query_scalar("SELECT changes FROM deploys.permissions WHERE deployment_id = $1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?;
    Ok(c.flatten().map(|c| c.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_a_change_like_any_other() {
        let said = |v| serde_json::from_value::<BTreeMap<String, Grants>>(v).unwrap();
        let a = said(serde_json::json!({ "cars:edit": { "roles": ["admin", "user"] } }));
        let b = said(serde_json::json!({
            "cars:edit": { "roles": ["admin"], "limited": { "user": ["own", "group"] } }
        }));
        let d = diff(&by_role(&a), &by_role(&b), &[("user".into(), 3)]);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].role.as_str(), d[0].people), ("user", 3));
        assert_eq!(d[0].lost, ["cars:edit"]);
        assert_eq!(d[0].gained, ["cars:edit (group, own)"]);
    }
}
