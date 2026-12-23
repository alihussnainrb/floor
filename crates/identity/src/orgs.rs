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
    status: String,
    created_by: String,
    approved_by: Option<String>,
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
            status: r.status,
            created_by: r.created_by,
            approved_by: r.approved_by,
            created_at: r.created_at,
        }
    }
}

macro_rules! select_orgs {
    ($tail:literal) => {
        concat!(
            "SELECT o.id, o.slug, o.name, o.created_at, o.status, o.created_by,
                    (SELECT q.decided_by FROM identity.access_requests q WHERE q.id = o.request_id)
                        AS approved_by,
                    (SELECT count(*) FROM identity.users u WHERE u.org_id = o.id) AS users,
                    COALESCE((SELECT array_agg(p.slug ORDER BY p.slug) FROM core.projects p
                               WHERE p.org_id = o.id), '{}') AS projects
             FROM identity.orgs o ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool) -> Result<Vec<Org>> {
    let rows: Vec<OrgRow> = sqlx::query_as(select_orgs!("ORDER BY o.created_at DESC"))
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(db: &PgPool, slug: &str) -> Result<Org> {
    let row: Option<OrgRow> = sqlx::query_as(select_orgs!("WHERE o.slug = $1"))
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
    let mut conn = db.acquire().await?;
    insert(&mut conn, &input, "super admin", None).await?;
    get(db, &input.slug).await
}

/// Insert an organization; `request` is the early-access request it came from.
pub(crate) async fn insert(
    conn: &mut sqlx::PgConnection,
    input: &CreateOrg,
    created_by: &str,
    request: Option<Uuid>,
) -> Result<Uuid> {
    core_validate::slug(&input.slug)?;
    validate::person_name(&input.name)?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.orgs (id, slug, name, created_by, request_id)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(&input.slug)
    .bind(input.name.trim())
    .bind(created_by)
    .bind(request)
    .execute(conn)
    .await
    .map_err(
        |e| match e.as_database_error().and_then(|d| d.constraint()) {
            Some("orgs_slug_key") => {
                Error::conflict("an organization with this slug already exists")
            }
            _ => e.into(),
        },
    )?;
    Ok(id)
}

pub async fn update(db: &PgPool, slug: &str, input: UpdateOrg) -> Result<Org> {
    if let Some(name) = &input.name {
        validate::person_name(name)?;
    }
    if let Some(status) = &input.status
        && !matches!(status.as_str(), "active" | "suspended")
    {
        return Err(Error::invalid("status is active or suspended"));
    }
    if slug == "floor" && input.status.as_deref() == Some("suspended") {
        return Err(Error::invalid("Floor's own team can't be suspended"));
    }
    let done = sqlx::query(
        "UPDATE identity.orgs SET name = COALESCE($2, name), status = COALESCE($3, status),
                updated_at = now()
          WHERE slug = $1",
    )
    .bind(slug)
    .bind(input.name.as_deref().map(str::trim))
    .bind(input.status.as_deref())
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
                Some("projects_org_id_fkey") => {
                    Error::conflict("this organization still has projects; delete them first")
                }
                _ => e.into(),
            },
        )?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("organization {slug:?} not found")));
    }
    Ok(())
}

/// Who in `project`'s team should hear about something there: the person who did it
/// (`actor`, as [`Principal::actor`](crate::auth::Principal::actor) writes it) while they're
/// still in the team, else its owners (at most 5). Nobody, for a project without a team.
pub async fn emails_to_tell(db: &PgPool, project: &str, actor: &str) -> Result<Vec<String>> {
    // "maya@example.com", or "maya@example.com (token 01a29b6d)" from the CLI.
    let who = actor.split(' ').next().unwrap_or_default();
    let team: Vec<(String, bool)> = sqlx::query_as(
        "SELECT u.email, u.email = $2
           FROM identity.users u JOIN core.projects p ON p.org_id = u.org_id
          WHERE p.slug = $1 AND u.status = 'active' AND (u.email = $2 OR u.team_role = 'owner')
          ORDER BY u.email = $2 DESC, u.created_at LIMIT 5",
    )
    .bind(project)
    .bind(who)
    .fetch_all(db)
    .await?;
    let started_it = team.iter().any(|(_, them)| *them);
    Ok(team
        .into_iter()
        .filter(|(_, them)| *them || !started_it)
        .map(|(email, _)| email)
        .collect())
}
