//! Role sets: each project declares the roles its users can hold.

use std::collections::HashSet;

use floor::api::RoleDef;
use floor_core::{Error, Result, projects};
use sqlx::PgPool;

use crate::validate;

pub async fn list(db: &PgPool, project_slug: &str) -> Result<Vec<RoleDef>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, description FROM identity.project_roles
         WHERE project_id = $1 ORDER BY role",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(role, description)| RoleDef { role, description })
        .collect())
}

/// Replace a project's role set. A role the project's own users hold, or that new sign-ups get,
/// can't be removed (409): their tokens would go on carrying it. Removing one also removes it
/// from every Floor account that held it.
pub async fn set(db: &PgPool, project_slug: &str, defs: Vec<RoleDef>) -> Result<Vec<RoleDef>> {
    let mut seen = HashSet::new();
    for d in &defs {
        validate::role(&d.role)?;
        validate::role_description(&d.description)?;
        if !seen.insert(d.role.as_str()) {
            return Err(Error::invalid(format!("role {:?} is listed twice", d.role)));
        }
    }
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let names: Vec<&str> = defs.iter().map(|d| d.role.as_str()).collect();

    let mut tx = db.begin().await?;
    let held: Option<(String, i64)> = sqlx::query_as(
        "SELECT role, count(*) FROM auth.users
          WHERE project_id = $1 AND role IS NOT NULL AND NOT role = ANY($2)
            AND role IN (SELECT role FROM identity.project_roles WHERE project_id = $1)
          GROUP BY role ORDER BY role LIMIT 1",
    )
    .bind(project_id)
    .bind(&names)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((role, n)) = held {
        return Err(Error::conflict(format!(
            "{n} user{} hold{} {role}: give them another role first",
            if n == 1 { "" } else { "s" },
            if n == 1 { "s" } else { "" }
        )));
    }
    let signup: Option<String> = sqlx::query_scalar(
        "SELECT signup_role FROM auth.settings
          WHERE project_id = $1 AND signup_role IS NOT NULL AND NOT signup_role = ANY($2)
            AND signup_role IN (SELECT role FROM identity.project_roles WHERE project_id = $1)",
    )
    .bind(project_id)
    .bind(&names)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(role) = signup {
        return Err(Error::conflict(format!(
            "new sign-ups get {role}: choose another role for them first"
        )));
    }
    sqlx::query("DELETE FROM identity.project_roles WHERE project_id = $1 AND NOT role = ANY($2)")
        .bind(project_id)
        .bind(&names)
        .execute(&mut *tx)
        .await?;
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
    tx.commit().await?;
    tracing::info!(project = %project_slug, roles = ?names, "role set updated");
    list(db, project_slug).await
}
