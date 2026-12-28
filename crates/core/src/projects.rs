use floor::api::{CreateEnvironment, CreateProject, Project, UpdateProject};
use serde::Deserialize;
use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::{ProjectsDomain, validate};

#[derive(sqlx::FromRow)]
struct ProjectRow {
    id: Uuid,
    slug: String,
    name: String,
    hostnames: Vec<String>,
    color: Option<String>,
    parent: Option<String>,
    environment: String,
    org: Option<String>,
    timezone: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<ProjectRow> for Project {
    fn from(r: ProjectRow) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            name: r.name,
            hostnames: r.hostnames,
            color: r.color,
            parent: r.parent,
            environment: r.environment,
            org: r.org,
            timezone: r.timezone,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

/// Projects with their hostnames aggregated; `$tail` adds the WHERE / GROUP BY / ORDER BY.
macro_rules! select_projects {
    ($tail:literal) => {
        concat!(
            "SELECT p.id, p.slug, p.name, p.color, p.environment, p.timezone, p.created_at,
                    p.updated_at,
                    (SELECT pp.slug FROM core.projects pp WHERE pp.id = p.parent_id) AS parent,
                    (SELECT o.slug FROM identity.orgs o WHERE o.id = p.org_id) AS org,
                    COALESCE(array_agg(h.hostname ORDER BY h.hostname)
                             FILTER (WHERE h.hostname IS NOT NULL), '{}') AS hostnames
             FROM core.projects p
             LEFT JOIN core.project_hostnames h ON h.project_id = p.id ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool) -> Result<Vec<Project>> {
    let rows: Vec<ProjectRow> = sqlx::query_as(select_projects!("GROUP BY p.id ORDER BY p.slug"))
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// The projects of one team.
pub async fn list_for_org(db: &PgPool, org_id: Uuid) -> Result<Vec<Project>> {
    let rows: Vec<ProjectRow> = sqlx::query_as(select_projects!(
        "WHERE p.org_id = $1 GROUP BY p.id ORDER BY p.slug"
    ))
    .bind(org_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(db: &PgPool, slug: &str) -> Result<Project> {
    let row: Option<ProjectRow> =
        sqlx::query_as(select_projects!("WHERE p.slug = $1 GROUP BY p.id"))
            .bind(slug)
            .fetch_optional(db)
            .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("project {slug:?} not found")))
}

pub async fn id_for_slug(db: &PgPool, slug: &str) -> Result<Uuid> {
    sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1")
        .bind(slug)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::not_found(format!("project {slug:?} not found")))
}

pub async fn create(db: &PgPool, input: CreateProject) -> Result<Project> {
    create_for(db, input, None).await
}

/// A new project of team `org_id`, or of Floor's own team when `None` (a super admin making one).
pub async fn create_for(
    db: &PgPool,
    input: CreateProject,
    org_id: Option<Uuid>,
) -> Result<Project> {
    validate::slug(&input.slug)?;
    if org_id.is_some() {
        validate::free_slug(&input.slug)?;
    }
    validate::project_name(&input.name)?;
    let hostnames = normalize_hostnames(input.hostnames)?;

    let id = Uuid::now_v7();
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO core.projects (id, slug, name, org_id)
         VALUES ($1, $2, $3, COALESCE($4, (SELECT id FROM identity.orgs WHERE slug = 'floor')))",
    )
    .bind(id)
    .bind(&input.slug)
    .bind(input.name.trim())
    .bind(org_id)
    .execute(&mut *tx)
    .await
    .map_err(conflict_on_unique)?;
    not_retired(&mut tx, id, &input.slug).await?;
    insert_hostnames(&mut tx, id, &hostnames).await?;
    tx.commit().await?;

    tracing::info!(slug = %input.slug, %id, "project created");
    get(db, &input.slug).await
}

/// A new environment of a project: a project of its own, `<project>-<name>`, so it has its own
/// database, devices, files, queues and secrets. It starts with the project's name, colour
/// and time zone, and, unless told otherwise, each of the project's addresses as
/// `<name>.<address>`; on Floor's own domain it gets one like any project
/// (`gate-staging.<domain>`).
pub async fn create_environment(
    db: &PgPool,
    parent_slug: &str,
    input: CreateEnvironment,
    domain: Option<&ProjectsDomain>,
) -> Result<Project> {
    let parent = get(db, parent_slug).await?;
    if parent.parent.is_some() {
        return Err(Error::invalid(
            "an environment can't have environments of its own",
        ));
    }
    let name = input.name.trim().to_ascii_lowercase();
    validate::environment(&name)?;
    let slug = format!("{}-{name}", parent.slug);
    validate::slug(&slug).map_err(|_| {
        Error::invalid(format!(
            "{slug} would be too long for a project name (32 at most); pick a shorter environment name"
        ))
    })?;
    let hostnames = normalize_hostnames(input.hostnames.unwrap_or_else(|| {
        let on_floors = domain.map(|d| d.address(&parent.slug));
        parent
            .hostnames
            .iter()
            .filter(|h| on_floors.as_ref() != Some(h))
            .map(|h| format!("{name}.{h}"))
            .chain(
                domain
                    .filter(|d| d.check_slug(&slug).is_ok())
                    .map(|d| d.address(&slug)),
            )
            .collect()
    }))?;

    let id = Uuid::now_v7();
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO core.projects (id, slug, name, color, parent_id, environment, org_id, timezone)
         SELECT $1, $2, $3, $4, $5, $6, org_id, timezone FROM core.projects WHERE id = $5",
    )
    .bind(id)
    .bind(&slug)
    .bind(&parent.name)
    .bind(&parent.color)
    .bind(parent.id)
    .bind(&name)
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => Error::conflict(format!(
            "{} already has a {name} environment (or a project named {slug})",
            parent.slug
        )),
        _ => e.into(),
    })?;
    not_retired(&mut tx, id, &slug).await?;
    insert_hostnames(&mut tx, id, &hostnames).await?;
    // Who proved `sac.example.com` has `staging.sac.example.com` too. It's let go like any other
    // when it doesn't point here.
    sqlx::query(
        "INSERT INTO core.domains (project_id, hostname, token, created_by, proven_at)
         SELECT $1, $3 || '.' || d.hostname, replace(gen_random_uuid()::text, '-', ''),
                d.created_by, now()
           FROM core.domains d
          WHERE d.project_id = $2 AND d.proven_at IS NOT NULL AND NOT d.vouched
            AND $3 || '.' || d.hostname = ANY($4)",
    )
    .bind(id)
    .bind(parent.id)
    .bind(&name)
    .bind(&hostnames)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    tracing::info!(project = %parent.slug, environment = %name, %slug, "environment created");
    get(db, &slug).await
}

pub async fn update(db: &PgPool, slug: &str, input: UpdateProject) -> Result<Project> {
    if let Some(name) = &input.name {
        validate::project_name(name)?;
    }
    let hostnames = input.hostnames.map(normalize_hostnames).transpose()?;
    // "" goes back to the colour picked from the slug.
    let color = input.color.map(|c| c.trim().to_ascii_lowercase());
    if let Some(c) = color.as_deref().filter(|c| !c.is_empty()) {
        validate::color(c)?;
    }
    let timezone = match &input.timezone {
        Some(name) => Some(known_zone(db, name).await?),
        None => None,
    };

    let mut tx = db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "UPDATE core.projects SET name = COALESCE($2, name),
                color = CASE WHEN $3 THEN NULLIF($4, '') ELSE color END,
                timezone = COALESCE($5, timezone), updated_at = now()
         WHERE slug = $1 RETURNING id",
    )
    .bind(slug)
    .bind(input.name.as_deref().map(str::trim))
    .bind(color.is_some())
    .bind(color.as_deref())
    .bind(timezone)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::not_found(format!("project {slug:?} not found")))?;

    if let Some(hostnames) = hostnames {
        // Those that stay keep what's known about them (`from_floor`).
        let gone = "DELETE FROM core.project_hostnames
                     WHERE project_id = $1 AND hostname <> ALL($2)";
        sqlx::query(gone)
            .bind(id)
            .bind(&hostnames)
            .execute(&mut *tx)
            .await?;
        // Nor are they on its list of domains; ones still to be proven stay.
        sqlx::query(
            "DELETE FROM core.domains
              WHERE project_id = $1 AND hostname <> ALL($2) AND proven_at IS NOT NULL",
        )
        .bind(id)
        .bind(&hostnames)
        .execute(&mut *tx)
        .await?;
        let kept: Vec<String> =
            sqlx::query_scalar("SELECT hostname FROM core.project_hostnames WHERE project_id = $1")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        let new: Vec<String> = hostnames
            .into_iter()
            .filter(|h| !kept.contains(h))
            .collect();
        insert_hostnames(&mut tx, id, &new).await?;
    }
    tx.commit().await?;
    get(db, slug).await
}

/// The zone's own spelling (`europe/berlin` is `Europe/Berlin`), if there's such a zone. Postgres
/// has to know it too: counts of a project's day are worked out there.
async fn known_zone(db: &PgPool, name: &str) -> Result<String> {
    let name = validate::timezone(name)?;
    match sqlx::query("SELECT now() AT TIME ZONE $1::text")
        .bind(&name)
        .execute(db)
        .await
    {
        Ok(_) => Ok(name),
        // invalid_parameter_value: "time zone … not recognized".
        Err(sqlx::Error::Database(d)) if d.code().as_deref() == Some("22023") => {
            Err(validate::unknown_zone(&name))
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn delete(db: &PgPool, slug: &str) -> Result<()> {
    let environments: Vec<String> = sqlx::query_scalar(
        "SELECT c.slug FROM core.projects c JOIN core.projects p ON p.id = c.parent_id
          WHERE p.slug = $1 ORDER BY c.slug",
    )
    .bind(slug)
    .fetch_all(db)
    .await?;
    if !environments.is_empty() {
        return Err(Error::conflict(format!(
            "{slug} still has environments ({}); delete those first",
            environments.join(", ")
        )));
    }
    // What it used up to now, written while Floor still knows whose it was.
    if let Err(e) = crate::meter::flush(db).await {
        tracing::warn!(error = %e, "usage counts not written before a project was deleted");
    }
    let mut tx = db.begin().await?;
    // Locked, so nothing is deployed or uploaded between here and the deletion.
    let id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1 FOR UPDATE")
            .bind(slug)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(id) = id else {
        return Err(Error::not_found(format!("project {slug:?} not found")));
    };
    sqlx::query("SELECT 1 FROM deploys.targets WHERE project_id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // Its files, retained MQTT messages, logs and backend tokens go by the slug, so the slug
    // stays with the team that had it, and nobody uses it until what's left is cleared
    // ([`leftovers`]).
    sqlx::query(
        "INSERT INTO core.retired_slugs AS r (slug, org_id, leftovers, clean_again_at)
         SELECT p.slug, p.org_id,
                jsonb_build_object(
                    'apps', (SELECT coalesce(jsonb_agg(d.id), '[]') FROM deploys.deployments d
                               JOIN deploys.targets t ON t.id = d.target_id
                              WHERE t.project_id = p.id AND t.kind = 'app'),
                    'uploads', (SELECT coalesce(jsonb_agg(jsonb_build_array(u.upload_id, u.key)), '[]')
                                  FROM data.blob_uploads u WHERE u.project_id = p.id)),
                greatest(now() + interval '1 hour',
                         (SELECT max(expires_at) FROM data.blob_reservations b WHERE b.project_id = p.id))
           FROM core.projects p WHERE p.id = $1
         ON CONFLICT (slug) DO UPDATE
            SET org_id = excluded.org_id, retired_at = now(), leftovers = excluded.leftovers,
                cleaned_at = NULL,
                clean_again_at = greatest(excluded.clean_again_at, r.clean_again_at)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM core.projects WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            // Data the project still owns (its database or cache) holds it in place.
            sqlx::Error::Database(d) if d.code().as_deref() == Some("23503") => Error::conflict(
                format!("project {slug:?} still has a database or cache; delete those first"),
            ),
            _ => e.into(),
        })?;
    tx.commit().await?;
    tracing::info!(%slug, "project deleted");
    Ok(())
}

/// Give a project the address on Floor's domain it would have got when it was made: one from
/// before Floor had a domain, say. Returns the address. It stays Floor's to answer
/// devices and users at when Floor's domain changes later.
pub async fn claim_address(
    db: &PgPool,
    project: &Project,
    domain: &ProjectsDomain,
) -> Result<String> {
    domain.check_slug(&project.slug)?;
    let address = domain.address(&project.slug);
    let mut tx = db.begin().await?;
    if !project.hostnames.contains(&address) {
        insert_hostnames(&mut tx, project.id, std::slice::from_ref(&address)).await?;
    }
    sqlx::query(
        "UPDATE core.project_hostnames SET from_floor = true
          WHERE hostname = $1 AND project_id = $2",
    )
    .bind(&address)
    .bind(project.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(address)
}

/// What a deleted project left outside Postgres and isn't found by its slug.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Leftovers {
    /// Its apps' deployments: each may run, and has a folder and an environment file.
    pub apps: Vec<Uuid>,
    /// Uploads in parts that were never finished: their ids, and their files' keys.
    pub uploads: Vec<(String, String)>,
}

/// A deleted project whose leftovers are due to be cleared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    pub slug: String,
    pub leftovers: Leftovers,
    /// Cleared once already: this is for what came after, over an upload link that still worked
    /// or from a deploy that was under way.
    pub again: bool,
}

/// The deleted projects to clear now, the longest deleted first. None whose slug is in use.
pub async fn leftovers(db: &PgPool) -> Result<Vec<Deleted>> {
    // The release before this one didn't hold a slug back until it was cleaned, so a project
    // may have it: what goes by the slug is that project's.
    sqlx::query(
        "UPDATE core.retired_slugs r
            SET cleaned_at = coalesce(cleaned_at, now()), clean_again_at = NULL
          WHERE (cleaned_at IS NULL OR clean_again_at < now())
            AND EXISTS (SELECT 1 FROM core.projects p WHERE p.slug = r.slug)",
    )
    .execute(db)
    .await?;
    // A second time starts like the first: from here the slug is held back again. The row is
    // locked first, so a project being made with this slug is either seen here or refused.
    let mut tx = db.begin().await?;
    let again: Vec<String> = sqlx::query_scalar(
        "SELECT slug FROM core.retired_slugs
          WHERE cleaned_at IS NOT NULL AND clean_again_at < now() FOR UPDATE",
    )
    .fetch_all(&mut *tx)
    .await?;
    if !again.is_empty() {
        sqlx::query(
            "UPDATE core.retired_slugs r SET cleaned_at = NULL
              WHERE slug = ANY($1)
                AND NOT EXISTS (SELECT 1 FROM core.projects p WHERE p.slug = r.slug)",
        )
        .bind(&again)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let rows: Vec<(String, sqlx::types::Json<Leftovers>, bool)> = sqlx::query_as(
        "SELECT slug, leftovers, coalesce(clean_again_at < now(), false) FROM core.retired_slugs r
          WHERE cleaned_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM core.projects p WHERE p.slug = r.slug)
          ORDER BY retired_at",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slug, l, again)| Deleted {
            slug,
            leftovers: l.0,
            again,
        })
        .collect())
}

/// Nothing is left of `d`: its team may use the slug again.
pub async fn cleaned(db: &PgPool, d: &Deleted) -> Result<()> {
    sqlx::query(
        "UPDATE core.retired_slugs
            SET cleaned_at = now(),
                leftovers = CASE WHEN $2 THEN '{}' ELSE leftovers END,
                clean_again_at = CASE WHEN $2 THEN NULL ELSE clean_again_at END
          WHERE slug = $1",
    )
    .bind(&d.slug)
    .bind(d.again)
    .execute(db)
    .await?;
    Ok(())
}

/// Refuses a slug that a deleted project of another team had: what that project left behind goes
/// by its slug. The team that had it may take it back, once what was left is cleared. Runs after
/// the insert, so it sees a deletion the insert waited for.
async fn not_retired(tx: &mut Transaction<'_, Postgres>, id: Uuid, slug: &str) -> Result<()> {
    let retired: Option<(bool, bool)> = sqlx::query_as(
        "SELECT r.org_id IS DISTINCT FROM p.org_id, r.cleaned_at IS NOT NULL
           FROM core.retired_slugs r JOIN core.projects p ON p.id = $1
          WHERE r.slug = $2 FOR SHARE OF r",
    )
    .bind(id)
    .bind(slug)
    .fetch_optional(&mut **tx)
    .await?;
    match retired {
        Some((true, _)) => Err(Error::conflict(format!(
            "{slug} was the name of a project that was deleted; pick another"
        ))),
        Some((false, false)) => Err(Error::conflict(format!(
            "a project named {slug} was just deleted and its files are still being removed; try again in a minute"
        ))),
        _ => Ok(()),
    }
}

async fn insert_hostnames(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    hostnames: &[String],
) -> Result<()> {
    if hostnames.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO core.project_hostnames (hostname, project_id)
         SELECT unnest($1::text[]), $2",
    )
    .bind(hostnames)
    .bind(project_id)
    .execute(&mut **tx)
    .await
    .map_err(conflict_on_unique)?;
    Ok(())
}

fn normalize_hostnames(raw: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = raw
        .into_iter()
        .map(|h| h.trim().trim_end_matches('.').to_ascii_lowercase())
        .collect();
    out.sort();
    out.dedup();
    out.iter().try_for_each(|h| validate::hostname(h))?;
    Ok(out)
}

fn conflict_on_unique(err: sqlx::Error) -> Error {
    match err.as_database_error().and_then(|e| e.constraint()) {
        Some("projects_slug_key") => {
            Error::Conflict("a project with this slug already exists".into())
        }
        Some("project_hostnames_pkey") => {
            Error::Conflict("a hostname is already assigned to another project".into())
        }
        _ => err.into(),
    }
}
