use floor::api::{CreateOrg, Org, UpdateOrg};
use floor_core::{Error, Result, validate as core_validate};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::validate;

#[derive(sqlx::FromRow)]
struct OrgRow {
    id: Uuid,
    slug: String,
    name: String,
    users: i64,
    projects: Vec<String>,
    created_at: OffsetDateTime,
}

impl From<OrgRow> for Org {
    fn from(r: OrgRow) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            name: r.name,
            users: r.users,
            projects: r.projects,
            created_at: r.created_at,
        }
    }
}

macro_rules! select_orgs {
    ($tail:literal) => {
        concat!(
            "SELECT o.id, o.slug, o.name, o.created_at,
                    count(DISTINCT u.id) AS users,
                    COALESCE(array_agg(DISTINCT p.slug) FILTER (WHERE p.slug IS NOT NULL), '{}')
                        AS projects
             FROM identity.orgs o
             LEFT JOIN identity.users u ON u.org_id = o.id
             LEFT JOIN identity.user_roles r ON r.user_id = u.id
             LEFT JOIN core.projects p ON p.id = r.project_id ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool) -> Result<Vec<Org>> {
    let rows: Vec<OrgRow> = sqlx::query_as(select_orgs!("GROUP BY o.id ORDER BY o.name"))
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(db: &PgPool, slug: &str) -> Result<Org> {
    let row: Option<OrgRow> = sqlx::query_as(select_orgs!("WHERE o.slug = $1 GROUP BY o.id"))
        .bind(slug)
        .fetch_optional(db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("organization {slug:?} not found")))
}

pub async fn id_for_slug(db: &PgPool, slug: &str) -> Result<Uuid> {
    sqlx::query_scalar("SELECT id FROM identity.orgs WHERE slug = $1")
        .bind(slug)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::invalid(format!("organization {slug:?} doesn't exist")))
}

pub async fn create(db: &PgPool, input: CreateOrg) -> Result<Org> {
    core_validate::slug(&input.slug)?;
    validate::person_name(&input.name)?;
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $3)")
        .bind(Uuid::now_v7())
        .bind(&input.slug)
        .bind(input.name.trim())
        .execute(db)
        .await
        .map_err(
            |e| match e.as_database_error().and_then(|d| d.constraint()) {
                Some("orgs_slug_key") => {
                    Error::conflict("an organization with this slug already exists")
                }
                _ => e.into(),
            },
        )?;
    get(db, &input.slug).await
}

pub async fn update(db: &PgPool, slug: &str, input: UpdateOrg) -> Result<Org> {
    if let Some(name) = &input.name {
        validate::person_name(name)?;
    }
    let done = sqlx::query(
        "UPDATE identity.orgs SET name = COALESCE($2, name), updated_at = now() WHERE slug = $1",
    )
    .bind(slug)
    .bind(input.name.as_deref().map(str::trim))
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("organization {slug:?} not found")));
    }
    get(db, slug).await
}

pub async fn delete(db: &PgPool, slug: &str) -> Result<()> {
    let done = sqlx::query("DELETE FROM identity.orgs WHERE slug = $1")
        .bind(slug)
        .execute(db)
        .await
        .map_err(
            |e| match e.as_database_error().and_then(|d| d.constraint()) {
                Some("users_org_id_fkey") => {
                    Error::conflict("this organization still has users; move or delete them first")
                }
                _ => e.into(),
            },
        )?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("organization {slug:?} not found")));
    }
    Ok(())
}
