//! Role sets: each project declares the roles its users can hold.

use std::collections::{BTreeMap, HashSet};

use floor::api::{RoleDef, RoleInUse};
use floor_core::{Error, Result, projects};
use sqlx::PgPool;

use crate::validate;

pub async fn list(db: &PgPool, project_slug: &str) -> Result<Vec<RoleInUse>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT r.role, r.description,
                (SELECT count(*) FROM auth.users u
                  WHERE u.project_id = r.project_id AND r.role IN (u.role, u.granted_role))
           FROM identity.project_roles r
          WHERE r.project_id = $1 ORDER BY r.role",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(role, description, users)| RoleInUse {
            role,
            description,
            users,
        })
        .collect())
}

/// Replace a project's role set, with nobody to move ([`replace`]).
pub async fn set(db: &PgPool, project_slug: &str, defs: Vec<RoleDef>) -> Result<Vec<RoleInUse>> {
    replace(db, project_slug, defs, &BTreeMap::new(), "").await
}

/// Replace a project's role set. A role left out that the project's own users hold (or will, once
/// they prove their address), or that new sign-ups get, needs one in `moves` for them to hold instead; without it this is refused (409),
/// since their tokens would go on carrying it. Floor accounts that hold it move too, or lose it.
pub async fn replace(
    db: &PgPool,
    project_slug: &str,
    defs: Vec<RoleDef>,
    moves: &BTreeMap<String, String>,
    actor: &str,
) -> Result<Vec<RoleInUse>> {
    let mut seen = HashSet::new();
    for d in &defs {
        validate::role(&d.role)?;
        validate::role_description(&d.description)?;
        if !seen.insert(d.role.as_str()) {
            return Err(Error::invalid(format!("role {:?} is listed twice", d.role)));
        }
    }
    for (from, to) in moves {
        if seen.contains(from.as_str()) {
            return Err(Error::invalid(format!(
                "{from:?} stays, so nobody moves off it"
            )));
        }
        if !seen.contains(to.as_str()) {
            return Err(Error::invalid(format!(
                "{to:?} isn't one of the roles that stay"
            )));
        }
    }
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let names: Vec<&str> = defs.iter().map(|d| d.role.as_str()).collect();

    let mut tx = db.begin().await?;
    for d in &defs {
        sqlx::query(
            "INSERT INTO identity.project_roles (project_id, role, description)
             VALUES ($1, $2, $3)
             ON CONFLICT (project_id, role) DO UPDATE SET description = EXCLUDED.description",
        )
        .bind(project_id)
        .bind(&d.role)
        .bind(d.description.trim())
        .execute(&mut *tx)
        .await?;
    }
    for (from, to) in moves {
        // One that waits for its address to be proven would come back with the proof.
        sqlx::query(
            "UPDATE auth.users SET granted_role = $3 WHERE project_id = $1 AND granted_role = $2",
        )
        .bind(project_id)
        .bind(from)
        .bind(to)
        .execute(&mut *tx)
        .await?;
        // Their sessions go on: the next token carries the new role.
        sqlx::query(
            "WITH moved AS (
                UPDATE auth.users SET role = $3, updated_at = now()
                 WHERE project_id = $1 AND role = $2 RETURNING id)
             INSERT INTO auth.events (id, project_id, user_id, kind, detail)
             SELECT gen_random_uuid(), $1, id, 'role_changed', $3 FROM moved",
        )
        .bind(project_id)
        .bind(from)
        .bind(to)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE auth.settings SET signup_role = $3 WHERE project_id = $1 AND signup_role = $2",
        )
        .bind(project_id)
        .bind(from)
        .bind(to)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE identity.user_roles SET role = $3, granted_by = $4, granted_at = now()
              WHERE project_id = $1 AND role = $2",
        )
        .bind(project_id)
        .bind(from)
        .bind(to)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
    }
    let gone: Vec<String> = sqlx::query_scalar(
        "DELETE FROM identity.project_roles WHERE project_id = $1 AND NOT role = ANY($2)
         RETURNING role",
    )
    .bind(project_id)
    .bind(&names)
    .fetch_all(&mut *tx)
    .await?;
    let held: Option<(String, i64)> = sqlx::query_as(
        "SELECT g.role, count(*) FROM auth.users u, unnest($2::text[]) AS g (role)
          WHERE u.project_id = $1 AND g.role IN (u.role, u.granted_role)
          GROUP BY g.role ORDER BY g.role LIMIT 1",
    )
    .bind(project_id)
    .bind(&gone)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((role, n)) = held {
        return Err(Error::conflict(format!(
            "{n} user{} hold{} {role}: choose the role they get instead",
            if n == 1 { "" } else { "s" },
            if n == 1 { "s" } else { "" }
        )));
    }
    let signup: Option<String> = sqlx::query_scalar(
        "SELECT signup_role FROM auth.settings WHERE project_id = $1 AND signup_role = ANY($2)",
    )
    .bind(project_id)
    .bind(&gone)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(role) = signup {
        return Err(Error::conflict(format!(
            "new sign-ups get {role}: choose the role they get instead"
        )));
    }
    tx.commit().await?;
    tracing::info!(project = %project_slug, roles = ?names, ?moves, "role set updated");
    list(db, project_slug).await
}
