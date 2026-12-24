//! Organizations: people belong to many, with one role in each; the project defines the roles
//! and the permissions they carry (`feature:action`), beside Floor's own `sys:…` permissions,
//! which the organization API checks. Like Clerk's organizations.

use std::collections::BTreeMap;

use floor::api::{
    AuthDomainEnrollment, AuthInvitationStatus, AuthMember, AuthMemberUser, AuthMembership,
    AuthOrg, AuthOrgDomain, AuthOrgInvitation, AuthOrgSettings, AuthOrgStats, AuthOrgSummary,
    AuthOrgs, AuthPermission, AuthRole, AuthRoleChange, AuthRoleCount, AuthRoleDiff, AuthRoles,
    AuthRolesRelease, CreateAuthOrg, CreateAuthPermission, SaveAuthRole, UpdateAuthMember,
    UpdateAuthOrg,
};
use floor_core::{Error, Result};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::code;
use crate::users::Row as UserRow;

pub const MANAGE_ORG: &str = "sys:profile:manage";
pub const DELETE_ORG: &str = "sys:profile:delete";
pub const READ_MEMBERS: &str = "sys:members:read";
pub const MANAGE_MEMBERS: &str = "sys:members:manage";
pub const READ_DOMAINS: &str = "sys:domains:read";
pub const MANAGE_DOMAINS: &str = "sys:domains:manage";

/// Floor's own permissions, which its organization API checks.
pub const SYSTEM: [(&str, &str); 6] = [
    (MANAGE_ORG, "Manage the organization"),
    (DELETE_ORG, "Delete the organization"),
    (READ_MEMBERS, "See members"),
    (MANAGE_MEMBERS, "Manage members and invitations"),
    (READ_DOMAINS, "See domains"),
    (MANAGE_DOMAINS, "Manage domains"),
];

/// What the creator role must allow, so an organization is never left without someone to run it.
pub const CREATOR_NEEDS: [&str; 3] = [MANAGE_MEMBERS, READ_MEMBERS, DELETE_ORG];

/// Invitation links: `fai_` and 32 random bytes, in the URL's fragment.
pub const INVITE_PREFIX: &str = "fai_";
/// The most roles a project may define.
pub const MAX_ROLES: i64 = 20;
/// Metadata is at most this many bytes of JSON.
pub const MAX_METADATA: usize = 8 * 1024;

pub fn off() -> Error {
    Error::forbidden("organizations aren't turned on for this project")
}

// --- checks -----------------------------------------------------------------------------------

/// `Lahore Municipal!` → `lahore-municipal`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(50).collect();
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "org".into() } else { out }
}

pub fn slug(s: &str) -> Result<String> {
    let s = s.trim().to_lowercase();
    let ok = (1..=63).contains(&s.len())
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(s)
    } else {
        Err(Error::invalid(
            "a slug is 1 to 63 lower-case letters, digits and dashes",
        ))
    }
}

pub fn org_name(n: &str) -> Result<String> {
    let n = n.trim().to_owned();
    if n.is_empty() || n.chars().count() > 100 {
        return Err(Error::invalid("a name is 1 to 100 characters"));
    }
    Ok(n)
}

pub fn role_key(k: &str) -> Result<String> {
    let k = k.trim().to_lowercase();
    let ok = (1..=32).contains(&k.len())
        && k.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && k.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'));
    if ok {
        Ok(k)
    } else {
        Err(Error::invalid(
            "a role's key is lower-case letters, digits, - and _, starting with a letter",
        ))
    }
}

/// `devices:command`: a feature and an action, each a lower-case word.
pub fn permission_key(k: &str) -> Result<String> {
    let k = k.trim().to_lowercase();
    let word = |w: &str| {
        (1..=32).contains(&w.len())
            && w.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && w.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
    };
    if k.starts_with("sys:") {
        return Err(Error::invalid("sys: permissions are Floor's own"));
    }
    match k.split_once(':') {
        Some((f, a)) if word(f) && word(a) => Ok(k),
        _ => Err(Error::invalid(
            "a permission is feature:action, like devices:command",
        )),
    }
}

pub fn domain(d: &str) -> Result<String> {
    let d = d.trim().trim_start_matches('@').to_lowercase();
    let ok = d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    if ok {
        Ok(d)
    } else {
        Err(Error::invalid(format!(
            "{d:?} isn't a domain like example.com"
        )))
    }
}

pub fn metadata(v: &Value) -> Result<()> {
    if !v.is_object() {
        return Err(Error::invalid("metadata is a JSON object"));
    }
    if v.to_string().len() > MAX_METADATA {
        return Err(Error::invalid("metadata is at most 8 KB"));
    }
    Ok(())
}

fn obj(v: Value) -> Value {
    if v.is_object() {
        v
    } else {
        Value::Object(Default::default())
    }
}

// --- roles and permissions --------------------------------------------------------------------

/// Floor's permissions in the project, and `admin` and `member` the first time it has no roles.
pub async fn ensure(db: &PgPool, project: Uuid) -> Result<()> {
    let has: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.permissions WHERE project_id = $1 AND system)
            AND EXISTS (SELECT 1 FROM auth.roles WHERE project_id = $1)",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    if has {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for (key, name) in SYSTEM {
        sqlx::query(
            "INSERT INTO auth.permissions (project_id, key, name, system) VALUES ($1, $2, $3, true)
             ON CONFLICT DO NOTHING",
        )
        .bind(project)
        .bind(key)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    }
    let none: bool =
        sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM auth.roles WHERE project_id = $1)")
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
    if none {
        for (key, name, description, perms) in [
            (
                "admin",
                "Admin",
                "Everything, including deleting the organization",
                SYSTEM.iter().map(|s| s.0).collect::<Vec<_>>(),
            ),
            (
                "member",
                "Member",
                "Sees the organization and its people",
                vec![READ_MEMBERS],
            ),
        ] {
            sqlx::query(
                "INSERT INTO auth.roles (project_id, key, name, description) VALUES ($1, $2, $3, $4)
                 ON CONFLICT DO NOTHING",
            )
            .bind(project)
            .bind(key)
            .bind(name)
            .bind(description)
            .execute(&mut *tx)
            .await?;
            for p in perms {
                sqlx::query(
                    "INSERT INTO auth.role_permissions (project_id, role, permission) VALUES ($1, $2, $3)
                     ON CONFLICT DO NOTHING",
                )
                .bind(project)
                .bind(key)
                .bind(p)
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

pub async fn check_role(db: &PgPool, project: Uuid, key: &str) -> Result<()> {
    ensure(db, project).await?;
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.roles WHERE project_id = $1 AND key = $2)",
    )
    .bind(project)
    .bind(key)
    .fetch_one(db)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "{key:?} isn't one of the project's organization roles"
        )))
    }
}

pub async fn role_permissions(db: &PgPool, project: Uuid, role: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT permission FROM auth.role_permissions WHERE project_id = $1 AND role = $2
          ORDER BY permission",
    )
    .bind(project)
    .bind(role)
    .fetch_all(db)
    .await?)
}

pub async fn roles(db: &PgPool, project: Uuid, settings: &AuthOrgSettings) -> Result<AuthRoles> {
    ensure(db, project).await?;
    let rows: Vec<(String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT r.key, r.name, r.description,
                (SELECT count(DISTINCT m.user_id) FROM auth.memberships m WHERE m.project_id = r.project_id AND m.role = r.key),
                (SELECT count(DISTINCT m.org_id) FROM auth.memberships m WHERE m.project_id = r.project_id AND m.role = r.key)
           FROM auth.roles r WHERE r.project_id = $1 ORDER BY r.created_at, r.key",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    let grants: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, permission FROM auth.role_permissions WHERE project_id = $1 ORDER BY permission",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    let mut by_role: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (r, p) in grants {
        by_role.entry(r).or_default().push(p);
    }
    let perms: Vec<(String, String, String, bool)> = sqlx::query_as(
        "SELECT key, name, description, system FROM auth.permissions WHERE project_id = $1
          ORDER BY system, key",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(AuthRoles {
        roles: rows
            .into_iter()
            .map(|(key, name, description, members, orgs)| AuthRole {
                permissions: by_role.remove(&key).unwrap_or_default(),
                key,
                name,
                description,
                members,
                orgs,
            })
            .collect(),
        permissions: perms
            .into_iter()
            .map(|(key, name, description, system)| AuthPermission {
                key,
                name,
                description,
                system,
            })
            .collect(),
        creator_role: settings.creator_role.clone(),
        default_role: settings.default_role.clone(),
        code: None,
        checks: None,
    })
}

/// Makes a role (`create`) or changes one. Its permissions must exist; the creator role must
/// keep what it needs.
pub async fn save_role(
    db: &PgPool,
    project: Uuid,
    key: &str,
    r: SaveAuthRole,
    create: bool,
    settings: &AuthOrgSettings,
    actor: &str,
) -> Result<AuthRole> {
    ensure(db, project).await?;
    let key = role_key(key)?;
    let name = r.name.as_deref().map(str::trim).map(str::to_owned);
    if let Some(n) = &name
        && (n.is_empty() || n.chars().count() > 60)
    {
        return Err(Error::invalid("a role's name is 1 to 60 characters"));
    }
    let description = r.description.as_deref().map(str::trim).map(str::to_owned);
    if description
        .as_ref()
        .is_some_and(|d| d.chars().count() > 300)
    {
        return Err(Error::invalid("a description is at most 300 characters"));
    }
    let mut tx = db.begin().await?;
    if create {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM auth.roles WHERE project_id = $1")
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
        if n >= MAX_ROLES {
            return Err(Error::invalid(format!(
                "a project has at most {MAX_ROLES} roles"
            )));
        }
        let made = sqlx::query(
            "INSERT INTO auth.roles (project_id, key, name, description) VALUES ($1, $2, $3, $4)
             ON CONFLICT DO NOTHING",
        )
        .bind(project)
        .bind(&key)
        .bind(name.clone().unwrap_or_else(|| title(&key)))
        .bind(description.clone().unwrap_or_default())
        .execute(&mut *tx)
        .await?;
        if made.rows_affected() == 0 {
            return Err(Error::conflict(format!("there's a role {key:?} already")));
        }
    } else {
        let done = sqlx::query(
            "UPDATE auth.roles SET name = coalesce($3, name), description = coalesce($4, description)
              WHERE project_id = $1 AND key = $2",
        )
        .bind(project)
        .bind(&key)
        .bind(&name)
        .bind(&description)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(Error::not_found(format!("no role {key:?}")));
        }
    }
    let mut perms = r.permissions;
    // Read with the role's row locked: a release that goes live meanwhile comes after this.
    let code = code::deciding(&mut tx, project, settings).await?;
    if let Some(code) = &code
        && create
    {
        // The code may name a role before anyone makes it.
        let known: Vec<String> =
            sqlx::query_scalar("SELECT key FROM auth.permissions WHERE project_id = $1")
                .bind(project)
                .fetch_all(&mut *tx)
                .await?;
        let mut its = code.of(&key);
        its.retain(|p| known.contains(p));
        code.allows(perms.iter().flatten().filter(|p| !its.contains(p)))?;
        perms.get_or_insert_default().extend(its);
    }
    if let Some(perms) = perms {
        let diff = set_permissions(&mut tx, project, &key, perms, settings).await?;
        if let Some(code) = &code
            && !create
        {
            code.allows(diff.gained.iter().chain(&diff.lost))?;
        }
        // A new role changes nothing for anyone.
        if !create {
            record(&mut tx, project, actor, vec![diff], None, None).await?;
        }
    }
    tx.commit().await?;
    roles(db, project, settings)
        .await?
        .roles
        .into_iter()
        .find(|r| r.key == key)
        .ok_or_else(|| Error::not_found("no such role"))
}

/// Makes `perms` what `role` may do, and says what that gave and took. The caller has locked the
/// role's row.
pub(crate) async fn set_permissions(
    tx: &mut PgConnection,
    project: Uuid,
    role: &str,
    perms: Vec<String>,
    settings: &AuthOrgSettings,
) -> Result<AuthRoleDiff> {
    let mut perms: Vec<String> = perms.iter().map(|p| p.trim().to_lowercase()).collect();
    perms.sort();
    perms.dedup();
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM auth.permissions WHERE project_id = $1 AND key = ANY($2)",
    )
    .bind(project)
    .bind(&perms)
    .fetch_all(&mut *tx)
    .await?;
    if let Some(missing) = perms.iter().find(|p| !known.contains(p)) {
        return Err(Error::invalid(format!(
            "{missing:?} isn't one of the project's permissions"
        )));
    }
    if role == settings.creator_role
        && let Some(need) = CREATOR_NEEDS
            .iter()
            .find(|n| !perms.iter().any(|p| p == *n))
    {
        return Err(Error::invalid(format!(
            "{role} is the creator role, so it keeps {need}"
        )));
    }
    let before: Vec<String> = sqlx::query_scalar(
        "DELETE FROM auth.role_permissions WHERE project_id = $1 AND role = $2
         RETURNING permission",
    )
    .bind(project)
    .bind(role)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO auth.role_permissions (project_id, role, permission)
         SELECT $1, $2, unnest($3::text[])",
    )
    .bind(project)
    .bind(role)
    .bind(&perms)
    .execute(&mut *tx)
    .await?;
    let not_in = |a: &[String], b: &[String]| {
        let mut v: Vec<String> = a.iter().filter(|p| !b.contains(p)).cloned().collect();
        v.sort();
        v
    };
    let (people, orgs) = holders(tx, project, role).await?;
    Ok(AuthRoleDiff {
        role: role.to_owned(),
        gained: not_in(&perms, &before),
        lost: not_in(&before, &perms),
        people,
        orgs,
    })
}

/// Saves what several roles may do as one change, all or nothing. `None` when nothing changed.
pub async fn save_permissions(
    db: &PgPool,
    project: Uuid,
    roles: BTreeMap<String, Vec<String>>,
    settings: &AuthOrgSettings,
    actor: &str,
) -> Result<Option<AuthRoleChange>> {
    ensure(db, project).await?;
    let mut tx = db.begin().await?;
    let mut diffs = Vec::new();
    // In the roles' order, so two saves at once wait for each other instead of deadlocking.
    for (role, perms) in roles {
        let there: Option<String> = sqlx::query_scalar(
            "SELECT key FROM auth.roles WHERE project_id = $1 AND key = $2 FOR UPDATE",
        )
        .bind(project)
        .bind(&role)
        .fetch_optional(&mut *tx)
        .await?;
        if there.is_none() {
            return Err(Error::not_found(format!("no role {role:?}")));
        }
        diffs.push(set_permissions(&mut tx, project, &role, perms, settings).await?);
    }
    if let Some(code) = code::deciding(&mut tx, project, settings).await? {
        code.allows(diffs.iter().flat_map(|d| d.gained.iter().chain(&d.lost)))?;
    }
    let id = record(&mut tx, project, actor, diffs, None, None).await?;
    tx.commit().await?;
    match id {
        Some(id) => Ok(role_changes(db, project)
            .await?
            .into_iter()
            .find(|c| c.id == id)),
        None => Ok(None),
    }
}

/// How many members hold `role`, and in how many organizations.
async fn holders(tx: &mut PgConnection, project: Uuid, role: &str) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(DISTINCT user_id), count(DISTINCT org_id) FROM auth.memberships WHERE project_id = $1 AND role = $2",
    )
    .bind(project)
    .bind(role)
    .fetch_one(tx)
    .await?)
}

/// Keeps what a change gave and took; nothing (`None`) when it did neither.
async fn record(
    tx: &mut PgConnection,
    project: Uuid,
    actor: &str,
    mut roles: Vec<AuthRoleDiff>,
    permission: Option<&AuthPermission>,
    undo_of: Option<Uuid>,
) -> Result<Option<Uuid>> {
    roles.retain(|d| !d.gained.is_empty() || !d.lost.is_empty());
    if roles.is_empty() && permission.is_none() && undo_of.is_none() {
        return Ok(None);
    }
    let id = record_as(tx, project, actor, roles, permission, undo_of, None).await?;
    Ok(Some(id))
}

/// [`record`], for a change the code of a `release` may have made. It keeps one with no `roles`
/// too: the code decides from then on, and it says what they had already.
pub(crate) async fn record_as(
    tx: &mut PgConnection,
    project: Uuid,
    actor: &str,
    roles: Vec<AuthRoleDiff>,
    permission: Option<&AuthPermission>,
    undo_of: Option<Uuid>,
    release: Option<&AuthRolesRelease>,
) -> Result<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.role_changes (id, project_id, actor, roles, permission, undo_of, release)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(project)
    .bind(actor)
    .bind(sqlx::types::Json(roles))
    .bind(permission.map(sqlx::types::Json))
    .bind(undo_of)
    .bind(release.map(sqlx::types::Json))
    .execute(tx)
    .await?;
    Ok(id)
}

type ChangeRow = (
    Uuid,
    OffsetDateTime,
    String,
    sqlx::types::Json<Vec<AuthRoleDiff>>,
    Option<sqlx::types::Json<AuthPermission>>,
    Option<Uuid>,
    bool,
    Option<sqlx::types::Json<AuthRolesRelease>>,
);

/// The latest 200 changes to what roles may do, newest first.
pub async fn role_changes(db: &PgPool, project: Uuid) -> Result<Vec<AuthRoleChange>> {
    let rows: Vec<ChangeRow> = sqlx::query_as(
        "SELECT id, at, actor, roles, permission, undo_of, undone_at IS NOT NULL, release
           FROM auth.role_changes WHERE project_id = $1 ORDER BY at DESC, id DESC LIMIT 200",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, at, actor, roles, permission, undo_of, undone, release)| AuthRoleChange {
                id,
                at,
                actor,
                roles: roles.0,
                permission: permission.map(|p| p.0.key),
                undo_of,
                undone,
                release: release.map(|r| r.0),
            },
        )
        .collect())
}

/// Takes a change back: each role gets what it lost and loses what it gained, and keeps what
/// changed since. A permission it deleted is made again.
pub async fn undo_role_change(
    db: &PgPool,
    project: Uuid,
    id: Uuid,
    settings: &AuthOrgSettings,
    actor: &str,
) -> Result<()> {
    let mut tx = db.begin().await?;
    let row: Option<ChangeRow> = sqlx::query_as(
        "SELECT id, at, actor, roles, permission, undo_of, undone_at IS NOT NULL, release
           FROM auth.role_changes WHERE project_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(project)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((_, _, _, roles, permission, undo_of, undone, _)) = row else {
        return Err(Error::not_found("no such change"));
    };
    if undone {
        return Err(Error::conflict("this change is undone already"));
    }
    if undo_of.is_some() && permission.is_some() {
        return Err(Error::conflict(
            "to take this back, delete the permission again",
        ));
    }
    if let Some(p) = &permission {
        sqlx::query(
            "INSERT INTO auth.permissions (project_id, key, name, description)
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(project)
        .bind(&p.key)
        .bind(&p.name)
        .bind(&p.description)
        .execute(&mut *tx)
        .await?;
    }
    let mut diffs = Vec::new();
    for d in &roles.0 {
        let there: Option<String> = sqlx::query_scalar(
            "SELECT key FROM auth.roles WHERE project_id = $1 AND key = $2 FOR UPDATE",
        )
        .bind(project)
        .bind(&d.role)
        .fetch_optional(&mut *tx)
        .await?;
        if there.is_none() {
            // Nobody holds a deleted role: the others still get theirs back.
            if roles.0.len() > 1 {
                continue;
            }
            return Err(Error::conflict(format!(
                "the role {} has been deleted since",
                d.role
            )));
        }
        let mut perms: Vec<String> = sqlx::query_scalar(
            "SELECT permission FROM auth.role_permissions WHERE project_id = $1 AND role = $2",
        )
        .bind(project)
        .bind(&d.role)
        .fetch_all(&mut *tx)
        .await?;
        perms.retain(|p| !d.gained.contains(p));
        perms.extend(d.lost.iter().cloned());
        diffs.push(set_permissions(&mut tx, project, &d.role, perms, settings).await?);
    }
    if let Some(code) = code::deciding(&mut tx, project, settings).await? {
        code.allows(diffs.iter().flat_map(|d| d.gained.iter().chain(&d.lost)))?;
    }
    sqlx::query("UPDATE auth.role_changes SET undone_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    record(
        &mut tx,
        project,
        actor,
        diffs,
        permission.as_ref().map(|p| &p.0),
        Some(id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

fn title(key: &str) -> String {
    let words: Vec<String> = key
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect();
    words.join(" ")
}

/// Deletes a role that isn't the creator or default role. Its members and open invitations get
/// `move_to`; without one, a role members hold stays.
pub async fn delete_role(
    db: &PgPool,
    project: Uuid,
    key: &str,
    move_to: Option<&str>,
    settings: &AuthOrgSettings,
) -> Result<()> {
    if key == settings.creator_role || key == settings.default_role {
        return Err(Error::conflict(format!(
            "{key} is the {} role: choose another in the settings first",
            if key == settings.creator_role {
                "creator"
            } else {
                "default"
            }
        )));
    }
    let mut tx = db.begin().await?;
    if let Some(to) = move_to {
        if to == key {
            return Err(Error::invalid("move its people to a different role"));
        }
        check_role(db, project, to).await?;
        // Someone in each organization can still manage its members afterwards.
        let stuck: Vec<String> = sqlx::query_scalar(
            "SELECT o.name FROM auth.orgs o
              WHERE o.project_id = $1
                AND EXISTS (SELECT 1 FROM auth.memberships m
                             WHERE m.org_id = o.id AND m.role = $2)
                AND EXISTS (SELECT 1 FROM auth.role_permissions rp
                             WHERE rp.project_id = $1 AND rp.role = $2 AND rp.permission = $4)
                AND NOT EXISTS (SELECT 1 FROM auth.memberships m
                                  JOIN auth.role_permissions rp
                                    ON rp.project_id = $1 AND rp.permission = $4
                                   AND rp.role = CASE WHEN m.role = $2 THEN $3 ELSE m.role END
                                 WHERE m.org_id = o.id)
              ORDER BY o.name LIMIT 3",
        )
        .bind(project)
        .bind(key)
        .bind(to)
        .bind(MANAGE_MEMBERS)
        .fetch_all(&mut *tx)
        .await?;
        if !stuck.is_empty() {
            return Err(Error::conflict(format!(
                "nobody could manage members in {} then: choose a role that can",
                stuck.join(", ")
            )));
        }
        for table in ["memberships", "org_invitations"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE auth.{table} SET role = $3 WHERE project_id = $1 AND role = $2"
            )))
            .bind(project)
            .bind(key)
            .bind(to)
            .execute(&mut *tx)
            .await?;
        }
    }
    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auth.memberships WHERE project_id = $1 AND role = $2",
    )
    .bind(project)
    .bind(key)
    .fetch_one(&mut *tx)
    .await?;
    if held > 0 {
        return Err(Error::conflict(format!(
            "{held} member{} hold{} {key}: give them another role first",
            if held == 1 { "" } else { "s" },
            if held == 1 { "s" } else { "" }
        )));
    }
    let done = sqlx::query("DELETE FROM auth.roles WHERE project_id = $1 AND key = $2")
        .bind(project)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("no role {key:?}")));
    }
    tx.commit().await?;
    Ok(())
}

pub async fn create_permission(
    db: &PgPool,
    project: Uuid,
    p: CreateAuthPermission,
    settings: &AuthOrgSettings,
) -> Result<AuthPermission> {
    ensure(db, project).await?;
    let key = permission_key(&p.key)?;
    if let Some(code) = code::deciding(&mut *db.acquire().await?, project, settings).await? {
        code.allows([&key])?;
    }
    let name = p.name.trim().chars().take(60).collect::<String>();
    let description = p.description.trim().chars().take(300).collect::<String>();
    let made = sqlx::query(
        "INSERT INTO auth.permissions (project_id, key, name, description) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )
    .bind(project)
    .bind(&key)
    .bind(&name)
    .bind(&description)
    .execute(db)
    .await?;
    if made.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "there's a permission {key:?} already"
        )));
    }
    Ok(AuthPermission {
        key,
        name,
        description,
        system: false,
    })
}

/// Removes a permission the project made, from every role too.
pub async fn delete_permission(db: &PgPool, project: Uuid, key: &str, actor: &str) -> Result<()> {
    if key.starts_with("sys:") {
        return Err(Error::invalid("Floor's own permissions stay"));
    }
    let mut tx = db.begin().await?;
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT name, description FROM auth.permissions WHERE project_id = $1 AND key = $2
            FOR UPDATE",
    )
    .bind(project)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((name, description)) = row else {
        return Err(Error::not_found(format!("no permission {key:?}")));
    };
    let had: Vec<String> = sqlx::query_scalar(
        "DELETE FROM auth.role_permissions WHERE project_id = $1 AND permission = $2
         RETURNING role",
    )
    .bind(project)
    .bind(key)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM auth.permissions WHERE project_id = $1 AND key = $2")
        .bind(project)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    let mut diffs = Vec::new();
    for role in had {
        let (people, orgs) = holders(&mut tx, project, &role).await?;
        diffs.push(AuthRoleDiff {
            people,
            orgs,
            role,
            gained: vec![],
            lost: vec![key.to_owned()],
        });
    }
    diffs.sort_by(|a, b| a.role.cmp(&b.role));
    let gone = AuthPermission {
        key: key.to_owned(),
        name,
        description,
        system: false,
    };
    record(&mut tx, project, actor, diffs, Some(&gone), None).await?;
    tx.commit().await?;
    Ok(())
}

/// Settings that name roles must name real ones, and the creator role must keep what it needs.
pub async fn check_settings(db: &PgPool, project: Uuid, s: &AuthOrgSettings) -> Result<()> {
    if s.max_created.is_some_and(|n| !(1..=1000).contains(&n)) {
        return Err(Error::invalid(
            "organizations per person is 1 to 1,000, or no limit",
        ));
    }
    if s.max_members.is_some_and(|n| n < 1) {
        return Err(Error::invalid(
            "members per organization is at least 1, or no limit",
        ));
    }
    if !s.on {
        // Roles are checked when organizations are turned on (their defaults appear then).
        return Ok(());
    }
    check_role(db, project, &s.creator_role).await?;
    check_role(db, project, &s.default_role).await?;
    let perms = role_permissions(db, project, &s.creator_role).await?;
    if let Some(need) = CREATOR_NEEDS
        .iter()
        .find(|n| !perms.iter().any(|p| p == *n))
    {
        return Err(Error::invalid(format!(
            "the creator role must allow {need}, so someone can always run the organization"
        )));
    }
    Ok(())
}

// --- organizations ----------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OrgRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub image_url: Option<String>,
    pub public_metadata: Json<Value>,
    pub private_metadata: Json<Value>,
    pub max_members: Option<i32>,
    pub created_by: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub members: i64,
}

const ORG_SELECT: &str = "SELECT o.id, o.slug, o.name, o.image_url, o.public_metadata,
    o.private_metadata, o.max_members, o.created_by, o.created_at,
    (SELECT count(*) FROM auth.memberships m WHERE m.org_id = o.id) AS members
    FROM auth.orgs o";

impl OrgRow {
    /// `private`: with private metadata (the console and the backend).
    pub fn org(&self, private: bool) -> AuthOrg {
        AuthOrg {
            id: self.id,
            slug: self.slug.clone(),
            name: self.name.clone(),
            image_url: self.image_url.clone(),
            public_metadata: self.public_metadata.0.clone(),
            private_metadata: private.then(|| self.private_metadata.0.clone()),
            max_members: self.max_members,
            members: self.members,
            created_by: self.created_by,
            created_at: self.created_at,
        }
    }
}

/// An organization of the project by id or slug.
pub async fn org(db: &PgPool, project: Uuid, id_or_slug: &str) -> Result<OrgRow> {
    let id: Option<Uuid> = id_or_slug.parse().ok();
    sqlx::query_as::<_, OrgRow>(sqlx::AssertSqlSafe(format!(
        "{ORG_SELECT} WHERE o.project_id = $1 AND (o.id = $2 OR o.slug = $3)"
    )))
    .bind(project)
    .bind(id)
    .bind(id_or_slug.to_lowercase())
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::not_found("no such organization"))
}

async fn free_slug(db: &PgPool, project: Uuid, base: &str) -> Result<String> {
    for i in 0..20 {
        let candidate = if i == 0 {
            base.to_owned()
        } else {
            let mut b = [0u8; 2];
            getrandom::fill(&mut b).map_err(|e| Error::Internal(anyhow::anyhow!("os rng: {e}")))?;
            format!("{base}-{:04x}", u16::from_le_bytes(b))
        };
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM auth.orgs WHERE project_id = $1 AND slug = $2)",
        )
        .bind(project)
        .bind(&candidate)
        .fetch_one(db)
        .await?;
        if !taken {
            return Ok(candidate);
        }
    }
    Err(Error::conflict("couldn't find a free slug; name one"))
}

fn image(u: &str) -> Result<String> {
    let u = u.trim();
    if u.len() > 500 || !u.starts_with("https://") || u.chars().any(char::is_whitespace) {
        return Err(Error::invalid("an image is an https:// URL"));
    }
    Ok(u.to_owned())
}

/// Makes an organization. `owner` gets the creator role.
pub async fn create(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    r: CreateAuthOrg,
    via: &str,
) -> Result<OrgRow> {
    ensure(db, project).await?;
    let name = org_name(&r.name)?;
    let slug = match r.slug.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(s) => slug(s)?,
        None => free_slug(db, project, &slugify(&name)).await?,
    };
    let image_url = r.image_url.as_deref().map(image).transpose()?;
    for m in [&r.public_metadata, &r.private_metadata]
        .into_iter()
        .flatten()
    {
        metadata(m)?;
    }
    if r.max_members.is_some_and(|n| n < 1) {
        return Err(Error::invalid("members per organization is at least 1"));
    }
    let id = Uuid::now_v7();
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO auth.orgs (id, project_id, slug, name, image_url, public_metadata,
                private_metadata, max_members, created_by, created_via)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(project)
    .bind(&slug)
    .bind(&name)
    .bind(&image_url)
    .bind(Json(obj(r.public_metadata.unwrap_or_default())))
    .bind(Json(obj(r.private_metadata.unwrap_or_default())))
    .bind(r.max_members)
    .bind(r.owner)
    .bind(via)
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict(format!("there's an organization {slug:?} already"))
        }
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => {
            Error::invalid("no such user to own it")
        }
        _ => e.into(),
    })?;
    if let Some(owner) = r.owner {
        insert_member(
            &mut tx,
            project,
            id,
            owner,
            &settings.creator_role,
            "created",
        )
        .await?;
    }
    tx.commit().await?;
    org(db, project, &id.to_string()).await
}

pub async fn update(db: &PgPool, project: Uuid, id: Uuid, r: UpdateAuthOrg) -> Result<OrgRow> {
    let name = r.name.as_deref().map(org_name).transpose()?;
    let slug = r.slug.as_deref().map(slug).transpose()?;
    let image_url = match &r.image_url {
        Some(Some(u)) => Some(Some(image(u)?)),
        Some(None) => Some(None),
        None => None,
    };
    for m in [&r.public_metadata, &r.private_metadata]
        .into_iter()
        .flatten()
    {
        metadata(m)?;
    }
    if let Some(Some(n)) = r.max_members
        && n < 1
    {
        return Err(Error::invalid("members per organization is at least 1"));
    }
    sqlx::query(
        "UPDATE auth.orgs SET name = coalesce($3, name), slug = coalesce($4, slug),
                image_url = CASE WHEN $5 THEN $6 ELSE image_url END,
                public_metadata = coalesce($7, public_metadata),
                private_metadata = coalesce($8, private_metadata),
                max_members = CASE WHEN $9 THEN $10 ELSE max_members END,
                updated_at = now()
          WHERE project_id = $1 AND id = $2",
    )
    .bind(project)
    .bind(id)
    .bind(name)
    .bind(&slug)
    .bind(image_url.is_some())
    .bind(image_url.flatten())
    .bind(r.public_metadata.map(Json))
    .bind(r.private_metadata.map(Json))
    .bind(r.max_members.is_some())
    .bind(r.max_members.flatten())
    .execute(db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => Error::conflict(format!(
            "there's an organization {:?} already",
            slug.clone().unwrap_or_default()
        )),
        _ => e.into(),
    })?;
    org(db, project, &id.to_string()).await
}

pub async fn delete(db: &PgPool, project: Uuid, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM auth.orgs WHERE project_id = $1 AND id = $2")
        .bind(project)
        .bind(id)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such organization"));
    }
    Ok(())
}

/// (organization, user id, name, email, username).
type AdminRow = (Uuid, Uuid, String, Option<String>, Option<String>);

/// A page of the project's organizations for the console, newest first, searched by name, slug
/// or domain.
pub async fn list(
    db: &PgPool,
    project: Uuid,
    q: Option<&str>,
    before: Option<&str>,
    limit: i64,
) -> Result<AuthOrgs> {
    let before: Option<Uuid> = before.and_then(|b| b.parse().ok());
    let like = q.map(str::trim).filter(|q| !q.is_empty()).map(|q| {
        format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        )
    });
    let limit = limit.clamp(1, 200);
    let filter = "o.project_id = $1
        AND ($2::text IS NULL OR o.name ILIKE $2 OR o.slug ILIKE $2
             OR EXISTS (SELECT 1 FROM auth.org_domains d WHERE d.org_id = o.id AND d.domain ILIKE $2))";
    let rows: Vec<OrgRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ORG_SELECT} WHERE {filter} AND ($3::uuid IS NULL OR o.id < $3) ORDER BY o.id DESC LIMIT $4"
    )))
    .bind(project)
    .bind(&like)
    .bind(before)
    .bind(limit + 1)
    .fetch_all(db)
    .await?;
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM auth.orgs o WHERE {filter}"
    )))
    .bind(project)
    .bind(&like)
    .fetch_one(db)
    .await?;
    let more = rows.len() as i64 > limit;
    let rows: Vec<OrgRow> = rows.into_iter().take(limit as usize).collect();
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let admins: Vec<AdminRow> = sqlx::query_as(
        "SELECT m.org_id, u.id, u.name, u.email, u.username
           FROM auth.memberships m
           JOIN auth.users u ON u.id = m.user_id
           JOIN auth.role_permissions rp ON rp.project_id = m.project_id AND rp.role = m.role
          WHERE m.org_id = ANY($1) AND rp.permission = $2
          ORDER BY m.created_at",
    )
    .bind(&ids)
    .bind(MANAGE_MEMBERS)
    .fetch_all(db)
    .await?;
    let domains = domain_rows(db, &ids).await?;
    let pending: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT org_id, count(*) FROM auth.org_invitations
          WHERE org_id = ANY($1) AND status = 'pending' AND expires_at > now() GROUP BY org_id",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    let next = more
        .then(|| rows.last().map(|r| r.id.to_string()))
        .flatten();
    Ok(AuthOrgs {
        orgs: rows
            .iter()
            .map(|r| AuthOrgSummary {
                org: r.org(true),
                admins: admins
                    .iter()
                    .filter(|a| a.0 == r.id)
                    .take(3)
                    .map(|a| AuthMemberUser {
                        id: a.1,
                        name: a.2.clone(),
                        email: a.3.clone(),
                        username: a.4.clone(),
                    })
                    .collect(),
                domains: domains
                    .iter()
                    .filter(|d| d.0 == r.id)
                    .map(|d| d.1.clone())
                    .collect(),
                pending_invitations: pending.iter().find(|p| p.0 == r.id).map_or(0, |p| p.1),
            })
            .collect(),
        next,
        total,
    })
}

pub async fn stats(db: &PgPool, project: Uuid) -> Result<AuthOrgStats> {
    let (orgs, made_this_week): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE created_at > now() - interval '7 days')
           FROM auth.orgs WHERE project_id = $1",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    let (memberships, in_several): (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(n), 0)::bigint, count(*) FILTER (WHERE n > 1)
           FROM (SELECT user_id, count(*) AS n FROM auth.memberships WHERE project_id = $1 GROUP BY user_id) x",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    let pending_invitations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auth.org_invitations
          WHERE project_id = $1 AND status = 'pending' AND expires_at > now()",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    let verified_domains: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auth.org_domains WHERE project_id = $1 AND verified_at IS NOT NULL",
    )
    .bind(project)
    .fetch_one(db)
    .await?;
    let roles: Vec<(String, i64)> = sqlx::query_as(
        "SELECT r.key, count(m.user_id) FROM auth.roles r
           LEFT JOIN auth.memberships m ON m.project_id = r.project_id AND m.role = r.key
          WHERE r.project_id = $1 GROUP BY r.key, r.created_at ORDER BY r.created_at, r.key",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(AuthOrgStats {
        orgs,
        made_this_week,
        memberships,
        in_several,
        pending_invitations,
        verified_domains,
        roles: roles
            .into_iter()
            .map(|(role, members)| AuthRoleCount { role, members })
            .collect(),
    })
}

/// How many organizations a person has made.
pub async fn made_by(db: &PgPool, user: Uuid) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM auth.orgs WHERE created_by = $1")
            .bind(user)
            .fetch_one(db)
            .await?,
    )
}

// --- members ----------------------------------------------------------------------------------

async fn insert_member(
    tx: &mut Transaction<'_, Postgres>,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    role: &str,
    joined_by: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO auth.memberships (org_id, user_id, project_id, role, joined_by)
         SELECT $1, u.id, $3, $4, $5 FROM auth.users u WHERE u.id = $2 AND u.project_id = $3",
    )
    .bind(org)
    .bind(user)
    .bind(project)
    .bind(role)
    .bind(joined_by)
    .execute(&mut **tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict("they're a member already")
        }
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => Error::invalid(format!(
            "{role:?} isn't one of the project's organization roles"
        )),
        _ => e.into(),
    })
    .and_then(|r| {
        if r.rows_affected() == 0 {
            Err(Error::not_found("no such user"))
        } else {
            Ok(())
        }
    })
}

/// Whether the organization has room for `more` people (members, plus pending invitations when
/// counted).
async fn check_room(
    db: &PgPool,
    o: &OrgRow,
    settings: &AuthOrgSettings,
    more: i64,
    count_pending: bool,
) -> Result<()> {
    let Some(max) = o.max_members.or(settings.max_members) else {
        return Ok(());
    };
    let pending: i64 = if count_pending {
        sqlx::query_scalar(
            "SELECT count(*) FROM auth.org_invitations
              WHERE org_id = $1 AND status = 'pending' AND expires_at > now()",
        )
        .bind(o.id)
        .fetch_one(db)
        .await?
    } else {
        0
    };
    if o.members + pending + more > i64::from(max) {
        return Err(Error::conflict(format!(
            "{} has room for {max} members",
            o.name
        )));
    }
    Ok(())
}

pub async fn add_member(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    o: &OrgRow,
    user: Uuid,
    role: Option<&str>,
    joined_by: &str,
) -> Result<AuthMember> {
    let role = role.unwrap_or(&settings.default_role).to_owned();
    check_role(db, project, &role).await?;
    check_room(db, o, settings, 1, false).await?;
    let mut tx = db.begin().await?;
    insert_member(&mut tx, project, o.id, user, &role, joined_by).await?;
    tx.commit().await?;
    member(db, project, o.id, user, true).await
}

/// The backend's and the console's shortcut: puts `user` in the organization `slug` (made when
/// the project has none by that slug) with the default role, unless they're in it already.
pub async fn place(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    slug_: &str,
    user: Uuid,
    via: &str,
) -> Result<()> {
    if !settings.on {
        return Ok(());
    }
    let o = match org(db, project, slug_).await {
        Ok(o) => o,
        Err(Error::NotFound(_)) => {
            let s = slug(slug_)?;
            create(
                db,
                project,
                settings,
                CreateAuthOrg {
                    name: s.clone(),
                    slug: Some(s),
                    ..CreateAuthOrg::default()
                },
                via,
            )
            .await?
        }
        Err(e) => return Err(e),
    };
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.memberships WHERE org_id = $1 AND user_id = $2)",
    )
    .bind(o.id)
    .bind(user)
    .fetch_one(db)
    .await?;
    if !member {
        add_member(db, project, settings, &o, user, None, "added").await?;
    }
    Ok(())
}

type MemberRow = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    String,
    Json<Value>,
    Json<Value>,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
);

const MEMBER_SELECT: &str = "SELECT u.id, u.name, u.email, u.username, m.role, m.public_metadata,
    m.private_metadata, m.joined_by, m.created_at, u.last_sign_in_at
    FROM auth.memberships m JOIN auth.users u ON u.id = m.user_id";

fn to_member(r: MemberRow, private: bool) -> AuthMember {
    AuthMember {
        user: AuthMemberUser {
            id: r.0,
            name: r.1,
            email: r.2,
            username: r.3,
        },
        role: r.4,
        public_metadata: r.5.0,
        private_metadata: private.then_some(r.6.0),
        joined_by: r.7,
        created_at: r.8,
        last_sign_in_at: r.9,
        other_orgs: Vec::new(),
    }
}

pub async fn member(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    private: bool,
) -> Result<AuthMember> {
    let row: Option<MemberRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{MEMBER_SELECT} WHERE m.project_id = $1 AND m.org_id = $2 AND m.user_id = $3"
    )))
    .bind(project)
    .bind(org)
    .bind(user)
    .fetch_optional(db)
    .await?;
    row.map(|r| to_member(r, private))
        .ok_or_else(|| Error::not_found("they aren't a member"))
}

/// An organization's members, oldest first; `others` adds the other organizations each is in.
pub async fn members(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    private: bool,
    others: bool,
) -> Result<Vec<AuthMember>> {
    let rows: Vec<MemberRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{MEMBER_SELECT} WHERE m.project_id = $1 AND m.org_id = $2 ORDER BY m.created_at, u.name LIMIT 1000"
    )))
    .bind(project)
    .bind(org)
    .fetch_all(db)
    .await?;
    let mut out: Vec<AuthMember> = rows.into_iter().map(|r| to_member(r, private)).collect();
    if others && !out.is_empty() {
        let ids: Vec<Uuid> = out.iter().map(|m| m.user.id).collect();
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT m.user_id, o.slug FROM auth.memberships m JOIN auth.orgs o ON o.id = m.org_id
              WHERE m.user_id = ANY($1) AND m.org_id <> $2 ORDER BY o.name",
        )
        .bind(&ids)
        .bind(org)
        .fetch_all(db)
        .await?;
        for m in &mut out {
            m.other_orgs = rows
                .iter()
                .filter(|r| r.0 == m.user.id)
                .map(|r| r.1.clone())
                .collect();
        }
    }
    Ok(out)
}

/// Members who may manage members, besides `except`.
async fn managers(db: &PgPool, org: Uuid, except: Option<Uuid>) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM auth.memberships m
           JOIN auth.role_permissions rp ON rp.project_id = m.project_id AND rp.role = m.role
          WHERE m.org_id = $1 AND rp.permission = $2 AND ($3::uuid IS NULL OR m.user_id <> $3)",
    )
    .bind(org)
    .bind(MANAGE_MEMBERS)
    .bind(except)
    .fetch_one(db)
    .await?)
}

/// Whether the member now manages members: the last one can't stop.
async fn keep_a_manager(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    new_role: Option<&str>,
) -> Result<()> {
    let manages_now: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.memberships m
           JOIN auth.role_permissions rp ON rp.project_id = m.project_id AND rp.role = m.role
          WHERE m.org_id = $1 AND m.user_id = $2 AND rp.permission = $3)",
    )
    .bind(org)
    .bind(user)
    .bind(MANAGE_MEMBERS)
    .fetch_one(db)
    .await?;
    if !manages_now {
        return Ok(());
    }
    if let Some(role) = new_role
        && role_permissions(db, project, role)
            .await?
            .iter()
            .any(|p| p == MANAGE_MEMBERS)
    {
        return Ok(());
    }
    if managers(db, org, Some(user)).await? == 0 {
        return Err(Error::conflict(
            "they're the last member who can manage members: give someone else that role first",
        ));
    }
    Ok(())
}

pub async fn update_member(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    r: UpdateAuthMember,
    guard: bool,
) -> Result<AuthMember> {
    member(db, project, org, user, true).await?;
    if let Some(role) = &r.role {
        check_role(db, project, role).await?;
        if guard {
            keep_a_manager(db, project, org, user, Some(role)).await?;
        }
    }
    for m in [&r.public_metadata, &r.private_metadata]
        .into_iter()
        .flatten()
    {
        metadata(m)?;
    }
    sqlx::query(
        "UPDATE auth.memberships SET role = coalesce($3, role),
                public_metadata = coalesce($4, public_metadata),
                private_metadata = coalesce($5, private_metadata), updated_at = now()
          WHERE org_id = $1 AND user_id = $2",
    )
    .bind(org)
    .bind(user)
    .bind(&r.role)
    .bind(r.public_metadata.map(Json))
    .bind(r.private_metadata.map(Json))
    .execute(db)
    .await?;
    member(db, project, org, user, true).await
}

/// Takes someone out of an organization; it stops being active in their sessions. `guard`
/// keeps the last member who can manage members.
pub async fn remove_member(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    guard: bool,
) -> Result<()> {
    member(db, project, org, user, false).await?;
    if guard {
        keep_a_manager(db, project, org, user, None).await?;
    }
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM auth.memberships WHERE org_id = $1 AND user_id = $2")
        .bind(org)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE auth.sessions SET org_id = NULL WHERE user_id = $1 AND org_id = $2")
        .bind(user)
        .bind(org)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE auth.users SET last_org_id = NULL WHERE id = $1 AND last_org_id = $2")
        .bind(user)
        .bind(org)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// (organization, role, public metadata, private metadata, joined).
type MembershipRow = (Uuid, String, Json<Value>, Json<Value>, OffsetDateTime);

/// A person's organizations, with their role and permissions in each.
pub async fn memberships(
    db: &PgPool,
    project: Uuid,
    user: Uuid,
    private: bool,
) -> Result<Vec<AuthMembership>> {
    let rows: Vec<MembershipRow> = sqlx::query_as(
        "SELECT org_id, role, public_metadata, private_metadata, created_at FROM auth.memberships
          WHERE project_id = $1 AND user_id = $2 ORDER BY created_at",
    )
    .bind(project)
    .bind(user)
    .fetch_all(db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (org_id, role, public, private_md, created_at) in rows {
        let o = org(db, project, &org_id.to_string()).await?;
        out.push(AuthMembership {
            org: o.org(private),
            permissions: role_permissions(db, project, &role).await?,
            role,
            public_metadata: public.0,
            private_metadata: private.then_some(private_md.0),
            created_at,
        });
    }
    Ok(out)
}

pub async fn membership(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
    private: bool,
) -> Result<Option<AuthMembership>> {
    Ok(memberships(db, project, user, private)
        .await?
        .into_iter()
        .find(|m| m.org.id == org))
}

/// 404 unless the caller is a member; 403 unless their role allows `perm`.
pub async fn require(db: &PgPool, org: Uuid, user: Uuid, perm: Option<&str>) -> Result<()> {
    let role: Option<String> =
        sqlx::query_scalar("SELECT role FROM auth.memberships WHERE org_id = $1 AND user_id = $2")
            .bind(org)
            .bind(user)
            .fetch_optional(db)
            .await?;
    let Some(role) = role else {
        return Err(Error::not_found("no such organization"));
    };
    let Some(perm) = perm else { return Ok(()) };
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.role_permissions rp
           JOIN auth.memberships m ON m.project_id = rp.project_id AND m.role = rp.role
          WHERE m.org_id = $1 AND m.user_id = $2 AND rp.permission = $3)",
    )
    .bind(org)
    .bind(user)
    .bind(perm)
    .fetch_one(db)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(Error::forbidden(format!(
            "your role ({role}) doesn't allow {perm}"
        )))
    }
}

// --- invitations ------------------------------------------------------------------------------

type InvitationRow = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    String,
    String,
    String,
    OffsetDateTime,
    OffsetDateTime,
);

const INVITATION_SELECT: &str = "SELECT i.id, i.org_id, o.name, o.slug, i.email, i.role, i.status,
    i.invited_by, i.created_at, i.expires_at
    FROM auth.org_invitations i JOIN auth.orgs o ON o.id = i.org_id";

fn to_invitation(r: InvitationRow) -> AuthOrgInvitation {
    let expired = r.6 == "pending" && r.9 <= OffsetDateTime::now_utc();
    AuthOrgInvitation {
        id: r.0,
        org_id: r.1,
        org_name: r.2,
        org_slug: r.3,
        email: r.4,
        role: r.5,
        status: match r.6.as_str() {
            _ if expired => AuthInvitationStatus::Expired,
            "accepted" => AuthInvitationStatus::Accepted,
            "revoked" => AuthInvitationStatus::Revoked,
            _ => AuthInvitationStatus::Pending,
        },
        invited_by: r.7,
        created_at: r.8,
        expires_at: r.9,
    }
}

pub async fn invitation(db: &PgPool, project: Uuid, id: Uuid) -> Result<AuthOrgInvitation> {
    let r: Option<InvitationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{INVITATION_SELECT} WHERE i.project_id = $1 AND i.id = $2"
    )))
    .bind(project)
    .bind(id)
    .fetch_optional(db)
    .await?;
    r.map(to_invitation)
        .ok_or_else(|| Error::not_found("no such invitation"))
}

/// An organization's invitations, newest first; `all` adds accepted and revoked ones.
pub async fn invitations(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    all: bool,
) -> Result<Vec<AuthOrgInvitation>> {
    let rows: Vec<InvitationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{INVITATION_SELECT} WHERE i.project_id = $1 AND i.org_id = $2
            AND ($3 OR i.status = 'pending') ORDER BY i.created_at DESC LIMIT 500"
    )))
    .bind(project)
    .bind(org)
    .bind(all)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(to_invitation).collect())
}

/// The pending invitations to an email address.
pub async fn invitations_for(
    db: &PgPool,
    project: Uuid,
    email: &str,
) -> Result<Vec<AuthOrgInvitation>> {
    let rows: Vec<InvitationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{INVITATION_SELECT} WHERE i.project_id = $1 AND i.email = $2 AND i.status = 'pending'
            AND i.expires_at > now() ORDER BY i.created_at DESC"
    )))
    .bind(project)
    .bind(email)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(to_invitation).collect())
}

/// What an invitation is for.
pub struct NewInvitation<'a> {
    pub email: &'a str,
    /// The default role when `None`.
    pub role: Option<&'a str>,
    /// A user's name, `domain`, or an operator.
    pub by: &'a str,
    pub days: i32,
    /// A link to accept it by (a domain's invitations have none: they're accepted signed in).
    pub with_link: bool,
}

/// A new invitation, replacing a pending one to the same address. Returns it and the link's
/// token (`None` without a link).
pub async fn new_invitation(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    o: &OrgRow,
    n: NewInvitation<'_>,
) -> Result<(AuthOrgInvitation, Option<String>)> {
    let NewInvitation {
        email,
        role,
        by,
        days,
        with_link,
    } = n;
    let role = role.unwrap_or(&settings.default_role).to_owned();
    check_role(db, project, &role).await?;
    let already: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.memberships m JOIN auth.users u ON u.id = m.user_id
          WHERE m.org_id = $1 AND u.email = $2)",
    )
    .bind(o.id)
    .bind(email)
    .fetch_one(db)
    .await?;
    if already {
        return Err(Error::conflict(format!("{email} is a member already")));
    }
    let mut tx = db.begin().await?;
    let replaced = sqlx::query(
        "UPDATE auth.org_invitations SET status = 'revoked'
          WHERE org_id = $1 AND email = $2 AND status = 'pending'",
    )
    .bind(o.id)
    .bind(email)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if replaced == 0 {
        // A replacement takes the old one's place; a new one needs room.
        check_room(db, o, settings, 1, true).await?;
    }
    let token = if with_link {
        Some(floor_identity::tokens::generate(INVITE_PREFIX).map_err(Error::Internal)?)
    } else {
        None
    };
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.org_invitations (id, project_id, org_id, email, role, token_hash,
                invited_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(project)
    .bind(o.id)
    .bind(email)
    .bind(&role)
    .bind(token.as_deref().map(floor_identity::tokens::hash))
    .bind(by)
    .bind(OffsetDateTime::now_utc() + Duration::days(days.into()))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((invitation(db, project, id).await?, token))
}

pub async fn revoke_invitation(db: &PgPool, project: Uuid, org: Uuid, id: Uuid) -> Result<()> {
    let done = sqlx::query(
        "UPDATE auth.org_invitations SET status = 'revoked'
          WHERE project_id = $1 AND org_id = $2 AND id = $3 AND status = 'pending'",
    )
    .bind(project)
    .bind(org)
    .bind(id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no pending invitation like that"));
    }
    Ok(())
}

/// A link's pending invitation: (its id, its organization, its email, its role).
pub async fn by_token(
    db: &PgPool,
    project: Uuid,
    token: &str,
) -> Result<(Uuid, Uuid, String, String)> {
    let invalid = || {
        Error::invalid(
            "this invitation has expired, was revoked or was used already; ask for a new one",
        )
    };
    if !token.starts_with(INVITE_PREFIX) {
        return Err(invalid());
    }
    let row: Option<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT id, org_id, email, role FROM auth.org_invitations
          WHERE project_id = $1 AND token_hash = $2 AND status = 'pending' AND expires_at > now()",
    )
    .bind(project)
    .bind(floor_identity::tokens::hash(token))
    .fetch_optional(db)
    .await?;
    row.ok_or_else(invalid)
}

/// The person takes a pending invitation to their own email: they become a member with its role.
pub async fn accept(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    id: Uuid,
    user: &UserRow,
) -> Result<AuthMembership> {
    let row: Option<(Uuid, String, String, String, OffsetDateTime, Option<String>)> =
        sqlx::query_as(
            "SELECT i.org_id, i.email, i.role, i.status, i.expires_at, i.invited_by
               FROM auth.org_invitations i WHERE i.project_id = $1 AND i.id = $2",
        )
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?;
    let Some((org_id, email, role, status, expires_at, invited_by)) = row else {
        return Err(Error::not_found("no such invitation"));
    };
    if user.email.as_deref() != Some(email.as_str()) {
        return Err(Error::forbidden(
            "this invitation is for another email address",
        ));
    }
    if user.email_confirmed_at.is_none() {
        return Err(Error::forbidden("confirm your email first"));
    }
    if status != "pending" || expires_at <= OffsetDateTime::now_utc() {
        return Err(Error::invalid(
            "this invitation has expired, was revoked or was used already",
        ));
    }
    let o = org(db, project, &org_id.to_string()).await?;
    check_room(db, &o, settings, 1, false).await?;
    let joined_by = if invited_by.as_deref() == Some("domain") {
        "domain"
    } else {
        "invited"
    };
    let mut tx = db.begin().await?;
    let taken = sqlx::query(
        "UPDATE auth.org_invitations SET status = 'accepted', accepted_at = now(), accepted_by = $2
          WHERE id = $1 AND status = 'pending'",
    )
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    if taken.rows_affected() == 0 {
        return Err(Error::invalid("this invitation was used already"));
    }
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM auth.memberships WHERE org_id = $1 AND user_id = $2)",
    )
    .bind(org_id)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    if !member {
        insert_member(&mut tx, project, org_id, user.id, &role, joined_by).await?;
    }
    tx.commit().await?;
    membership(db, project, org_id, user.id, false)
        .await?
        .ok_or_else(|| Error::not_found("no such membership"))
}

// --- domains ----------------------------------------------------------------------------------

type DomainRow = (
    Uuid,
    Uuid,
    String,
    String,
    Option<OffsetDateTime>,
    Option<String>,
);

fn to_domain(r: &DomainRow) -> AuthOrgDomain {
    AuthOrgDomain {
        id: r.0,
        domain: r.2.clone(),
        enrollment: if r.3 == "auto_invite" {
            AuthDomainEnrollment::AutoInvite
        } else {
            AuthDomainEnrollment::Manual
        },
        verified: r.4.is_some(),
        verified_at: r.4,
        verified_by: r.5.clone(),
    }
}

async fn domain_rows(db: &PgPool, orgs: &[Uuid]) -> Result<Vec<(Uuid, AuthOrgDomain)>> {
    let rows: Vec<DomainRow> = sqlx::query_as(
        "SELECT id, org_id, domain, enrollment, verified_at, verified_by FROM auth.org_domains
          WHERE org_id = ANY($1) ORDER BY domain",
    )
    .bind(orgs)
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r| (r.1, to_domain(r))).collect())
}

pub async fn domains(db: &PgPool, org: Uuid) -> Result<Vec<AuthOrgDomain>> {
    Ok(domain_rows(db, &[org])
        .await?
        .into_iter()
        .map(|d| d.1)
        .collect())
}

fn enrollment(e: AuthDomainEnrollment) -> &'static str {
    match e {
        AuthDomainEnrollment::Manual => "manual",
        AuthDomainEnrollment::AutoInvite => "auto_invite",
    }
}

/// Adds a domain; `verified_by` verifies it now.
pub async fn add_domain(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    name: &str,
    e: AuthDomainEnrollment,
    verified_by: Option<&str>,
) -> Result<AuthOrgDomain> {
    let name = domain(name)?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.org_domains (id, project_id, org_id, domain, enrollment, verified_at, verified_by)
         VALUES ($1, $2, $3, $4, $5, CASE WHEN $6::text IS NOT NULL THEN now() END, $6)",
    )
    .bind(id)
    .bind(project)
    .bind(org)
    .bind(&name)
    .bind(enrollment(e))
    .bind(verified_by)
    .execute(db)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            if d.constraint() == Some("org_domains_verified_key") {
                Error::conflict(format!("{name} is verified for another organization"))
            } else {
                Error::conflict(format!("{name} is added already"))
            }
        }
        _ => err.into(),
    })?;
    domain_by_id(db, org, id).await
}

pub async fn domain_by_id(db: &PgPool, org: Uuid, id: Uuid) -> Result<AuthOrgDomain> {
    domains(db, org)
        .await?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| Error::not_found("no such domain"))
}

pub async fn update_domain(
    db: &PgPool,
    org: Uuid,
    id: Uuid,
    e: Option<AuthDomainEnrollment>,
    verified_by: Option<&str>,
) -> Result<AuthOrgDomain> {
    domain_by_id(db, org, id).await?;
    sqlx::query(
        "UPDATE auth.org_domains SET enrollment = coalesce($3, enrollment),
                verified_at = CASE WHEN $4::text IS NOT NULL THEN coalesce(verified_at, now()) ELSE verified_at END,
                verified_by = CASE WHEN $4::text IS NOT NULL AND verified_at IS NULL THEN $4 ELSE verified_by END
          WHERE org_id = $1 AND id = $2",
    )
    .bind(org)
    .bind(id)
    .bind(e.map(enrollment))
    .bind(verified_by)
    .execute(db)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict("that domain is verified for another organization")
        }
        _ => err.into(),
    })?;
    domain_by_id(db, org, id).await
}

pub async fn delete_domain(db: &PgPool, org: Uuid, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM auth.org_domains WHERE org_id = $1 AND id = $2")
        .bind(org)
        .bind(id)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such domain"));
    }
    Ok(())
}

/// Someone with a confirmed email at a verified auto-invite domain gets an invitation to its
/// organization, once (never again after they accept, leave, or it's revoked).
pub async fn auto_invite(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    invite_days: i32,
    user: &UserRow,
) -> Result<()> {
    if !settings.on || !settings.domains || user.email_confirmed_at.is_none() {
        return Ok(());
    }
    let Some(email) = user.email.as_deref() else {
        return Ok(());
    };
    let Some((_, at)) = email.rsplit_once('@') else {
        return Ok(());
    };
    let orgs: Vec<Uuid> = sqlx::query_scalar(
        "SELECT d.org_id FROM auth.org_domains d
          WHERE d.project_id = $1 AND d.domain = $2 AND d.verified_at IS NOT NULL
            AND d.enrollment = 'auto_invite'
            AND NOT EXISTS (SELECT 1 FROM auth.memberships m WHERE m.org_id = d.org_id AND m.user_id = $3)
            AND NOT EXISTS (SELECT 1 FROM auth.org_invitations i WHERE i.org_id = d.org_id AND i.email = $4)",
    )
    .bind(project)
    .bind(at)
    .bind(user.id)
    .bind(email)
    .fetch_all(db)
    .await?;
    for id in orgs {
        let o = org(db, project, &id.to_string()).await?;
        let n = NewInvitation {
            email,
            role: None,
            by: "domain",
            days: invite_days,
            with_link: false,
        };
        if let Err(e) = new_invitation(db, project, settings, &o, n).await {
            tracing::info!(org = %o.slug, error = %e, "no domain invitation");
        }
    }
    Ok(())
}

// --- the active organization ------------------------------------------------------------------

/// The organization a session is working in, as its token carries it.
#[derive(Debug, Clone)]
pub struct Active {
    pub id: Uuid,
    pub slug: String,
    pub role: String,
    pub permissions: Vec<String>,
}

/// The organization as a member's token carries it, or `None` for someone who isn't (or no
/// longer is) a member.
pub(crate) async fn active_of(
    db: &PgPool,
    project: Uuid,
    org: Uuid,
    user: Uuid,
) -> Result<Option<Active>> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT o.slug, m.role FROM auth.memberships m JOIN auth.orgs o ON o.id = m.org_id
          WHERE m.org_id = $1 AND m.user_id = $2 AND m.project_id = $3",
    )
    .bind(org)
    .bind(user)
    .bind(project)
    .fetch_optional(db)
    .await?;
    let Some((slug, role)) = row else {
        return Ok(None);
    };
    Ok(Some(Active {
        id: org,
        slug,
        permissions: role_permissions(db, project, &role).await?,
        role,
    }))
}

/// For a new session: the organization the person used last, else their only one.
pub async fn pick(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    user: Uuid,
) -> Result<Option<Active>> {
    if !settings.on {
        return Ok(None);
    }
    let last: Option<Uuid> =
        sqlx::query_scalar::<_, Option<Uuid>>("SELECT last_org_id FROM auth.users WHERE id = $1")
            .bind(user)
            .fetch_one(db)
            .await?;
    if let Some(last) = last
        && let Some(a) = active_of(db, project, last, user).await?
    {
        return Ok(Some(a));
    }
    let only: Vec<Uuid> = sqlx::query_scalar(
        "SELECT org_id FROM auth.memberships WHERE user_id = $1 AND project_id = $2 LIMIT 2",
    )
    .bind(user)
    .bind(project)
    .fetch_all(db)
    .await?;
    match only.as_slice() {
        [one] => active_of(db, project, *one, user).await,
        _ => Ok(None),
    }
}

/// The session's organization now (its role and permissions read afresh), if still a member.
pub async fn current(
    db: &PgPool,
    project: Uuid,
    settings: &AuthOrgSettings,
    session: Uuid,
    user: Uuid,
) -> Result<Option<Active>> {
    if !settings.on {
        return Ok(None);
    }
    let org: Option<Uuid> =
        sqlx::query_scalar::<_, Option<Uuid>>("SELECT org_id FROM auth.sessions WHERE id = $1")
            .bind(session)
            .fetch_optional(db)
            .await?
            .flatten();
    match org {
        Some(o) => active_of(db, project, o, user).await,
        None => Ok(None),
    }
}

/// Makes `org` the session's active organization (and the one a new sign-in returns to).
pub async fn set_active(
    db: &PgPool,
    project: Uuid,
    session: Uuid,
    user: Uuid,
    org: Option<Uuid>,
) -> Result<Option<Active>> {
    let active = match org {
        Some(o) => Some(
            active_of(db, project, o, user)
                .await?
                .ok_or_else(|| Error::not_found("no such organization"))?,
        ),
        None => None,
    };
    sqlx::query("UPDATE auth.sessions SET org_id = $2 WHERE id = $1")
        .bind(session)
        .bind(org)
        .execute(db)
        .await?;
    if org.is_some() {
        sqlx::query("UPDATE auth.users SET last_org_id = $2 WHERE id = $1")
            .bind(user)
            .bind(org)
            .execute(db)
            .await?;
    }
    Ok(active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_come_from_names() {
        assert_eq!(slugify("Lahore Municipal!"), "lahore-municipal");
        assert_eq!(slugify("  DHA -- Lahore  "), "dha-lahore");
        assert_eq!(slugify("!!!"), "org");
        assert!(slug("Bad Slug").is_err());
        assert_eq!(slug("Karachi-Metro").unwrap(), "karachi-metro");
    }

    #[test]
    fn permissions_are_feature_action() {
        assert_eq!(
            permission_key("Devices:Command").unwrap(),
            "devices:command"
        );
        assert!(permission_key("devices").is_err());
        assert!(permission_key("sys:members:manage").is_err());
        assert!(permission_key("devices:command:now").is_err());
        assert!(role_key("billing-admin").is_ok());
        assert!(role_key("9lives").is_err());
        assert_eq!(title("billing-admin"), "Billing Admin");
    }

    #[test]
    fn domains_and_metadata_are_checked() {
        assert_eq!(domain("@Lahore.gov.PK").unwrap(), "lahore.gov.pk");
        assert!(domain("localhost").is_err());
        assert!(domain("-bad.com").is_err());
        assert!(metadata(&serde_json::json!({ "plan": "city" })).is_ok());
        assert!(metadata(&serde_json::json!([1])).is_err());
        let big = "x".repeat(MAX_METADATA + 1);
        assert!(metadata(&serde_json::json!({ "x": big })).is_err());
    }
}
