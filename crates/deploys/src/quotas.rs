//! Team limits: what one team's apps may take of the server together, so one customer can't
//! starve every other project on it (Floor's own included).
//!
//! Counted over every app that serves an environment of one of the team's projects (its
//! `deploys.active` rows, idle apps too: they come back on the next request). A deploy that
//! replaces an app counts the new release instead of the old one. Floor's own team (`floor`)
//! has no limits. Each team takes floord's `[deploys]` defaults unless a super admin sets its
//! own (`PUT /v1/admin/orgs/{slug}/app-limits`).

use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// What an app takes when floor.toml doesn't say: systemd's caps in `apps::caps`.
pub const DEFAULT_MEMORY_MB: i64 = 256;
pub const DEFAULT_CPU: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TeamLimits {
    /// Apps running at once, over all of the team's projects and environments.
    pub apps: i64,
    /// Their memory caps together (`memory_mb`).
    pub memory_mb: i64,
    /// Their CPU caps together, in cores (`cpu`).
    pub cpu: f64,
}

impl Default for TeamLimits {
    fn default() -> Self {
        Self {
            apps: 3,
            memory_mb: 1024,
            cpu: 2.0,
        }
    }
}

/// What a team's apps take now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Usage {
    pub apps: i64,
    pub memory_mb: i64,
    pub cpu: f64,
}

/// A team's limits and what its apps take: `limits` is `None` for Floor's own team.
#[derive(Debug, Clone, Serialize)]
pub struct TeamAppLimits {
    pub team: String,
    pub limits: Option<TeamLimits>,
    /// Whether the team has limits of its own, rather than floord's defaults.
    pub custom: bool,
    pub usage: Usage,
}

/// A super admin's change: a field left out keeps the team's own value; `null` goes back to
/// floord's default.
#[derive(Debug, Default, Deserialize)]
pub struct PutTeamLimits {
    #[serde(default, with = "patch")]
    pub apps: Option<Option<i64>>,
    #[serde(default, with = "patch")]
    pub memory_mb: Option<Option<i64>>,
    #[serde(default, with = "patch")]
    pub cpu: Option<Option<f64>>,
}

mod patch {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(d).map(Some)
    }
}

/// The team a project belongs to: (id, slug), `None` for Floor's own team.
async fn team_of(db: &PgPool, project_id: Uuid) -> Result<Option<(Uuid, String)>> {
    let row: Option<(Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT p.org_id, o.slug FROM core.projects p
           LEFT JOIN identity.orgs o ON o.id = p.org_id
          WHERE p.id = $1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        Some((Some(id), Some(slug))) if slug != "floor" => Some((id, slug)),
        _ => None,
    })
}

/// A team's limits: its own where a super admin set them, else `defaults`.
async fn limits_of(db: &PgPool, org_id: Uuid, defaults: &TeamLimits) -> Result<(TeamLimits, bool)> {
    let row: Option<(Option<i32>, Option<i32>, Option<f64>)> =
        sqlx::query_as("SELECT apps, memory_mb, cpu FROM deploys.team_limits WHERE org_id = $1")
            .bind(org_id)
            .fetch_optional(db)
            .await?;
    let Some((apps, memory_mb, cpu)) = row else {
        return Ok((*defaults, false));
    };
    let custom = apps.is_some() || memory_mb.is_some() || cpu.is_some();
    Ok((
        TeamLimits {
            apps: apps.map_or(defaults.apps, i64::from),
            memory_mb: memory_mb.map_or(defaults.memory_mb, i64::from),
            cpu: cpu.unwrap_or(defaults.cpu),
        },
        custom,
    ))
}

/// What the team's apps take, leaving out the app that serves `except` (project, target name,
/// environment): a new release of it replaces it.
async fn usage_of(db: &PgPool, org_id: Uuid, except: Option<(Uuid, &str, &str)>) -> Result<Usage> {
    let (project, name, environment) = match except {
        Some((p, n, e)) => (Some(p), Some(n), Some(e)),
        None => (None, None, None),
    };
    let (apps, memory_mb, cpu): (i64, i64, f64) = sqlx::query_as(
        "SELECT count(*)::bigint,
                coalesce(sum(coalesce((coalesce(d.settings, t.settings) ->> 'memory_mb')::bigint,
                                      $5)), 0)::bigint,
                coalesce(sum(coalesce((coalesce(d.settings, t.settings) ->> 'cpu')::float8,
                                      $6)), 0)::float8
           FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE p.org_id = $1
            AND t.kind IN ('app', 'worker')
            AND NOT coalesce(d.settings, t.settings) @> '{\"functions\": true}'
            AND NOT (t.project_id IS NOT DISTINCT FROM $2
                     AND t.name IS NOT DISTINCT FROM $3
                     AND a.environment IS NOT DISTINCT FROM $4)",
    )
    .bind(org_id)
    .bind(project)
    .bind(name)
    .bind(environment)
    .bind(DEFAULT_MEMORY_MB)
    .bind(DEFAULT_CPU)
    .fetch_one(db)
    .await?;
    Ok(Usage {
        apps,
        memory_mb,
        cpu,
    })
}

/// Refuse functions whose one instance may take more than the team's apps may together. They
/// don't count as apps otherwise: they run only while there's something to do, and what the
/// team's instances have together is looked at when one starts ([`functions_memory`]).
pub async fn check_functions(
    db: &PgPool,
    defaults: &TeamLimits,
    project_id: Uuid,
    memory_mb: i64,
    cpu: Option<f64>,
) -> Result<()> {
    let Some((org_id, team)) = team_of(db, project_id).await? else {
        return Ok(());
    };
    let (limits, _) = limits_of(db, org_id, defaults).await?;
    let cpu = cpu.unwrap_or(DEFAULT_CPU);
    let ask = "or ask Floor to raise the team's limits";
    if memory_mb > limits.memory_mb {
        return Err(Error::forbidden(format!(
            "its instances ask for {memory_mb} MB of memory and team {team} may use {} MB: lower \
             memory_mb, {ask}",
            limits.memory_mb
        )));
    }
    if cpu > limits.cpu + 1e-9 {
        return Err(Error::forbidden(format!(
            "its instances ask for {} cores and team {team} may use {}: lower cpu, {ask}",
            trim(cpu),
            trim(limits.cpu)
        )));
    }
    Ok(())
}

/// The team a project belongs to, and the memory its functions' instances may have together;
/// none for Floor's own.
pub async fn functions_memory(
    db: &PgPool,
    defaults: &TeamLimits,
    project_id: Uuid,
) -> Result<Option<(String, i64)>> {
    let Some((org_id, team)) = team_of(db, project_id).await? else {
        return Ok(None);
    };
    let (limits, _) = limits_of(db, org_id, defaults).await?;
    Ok(Some((team, limits.memory_mb)))
}

/// Refuse a deploy of app `target` (to `environment` of project `project_id`) that would take
/// its team past its limits.
pub async fn check(
    db: &PgPool,
    defaults: &TeamLimits,
    project_id: Uuid,
    target: &str,
    environment: &str,
    memory_mb: Option<i64>,
    cpu: Option<f64>,
) -> Result<()> {
    let Some((org_id, team)) = team_of(db, project_id).await? else {
        return Ok(());
    };
    let (limits, _) = limits_of(db, org_id, defaults).await?;
    let used = usage_of(db, org_id, Some((project_id, target, environment))).await?;
    let memory = memory_mb.unwrap_or(DEFAULT_MEMORY_MB);
    let cpu = cpu.unwrap_or(DEFAULT_CPU);
    let ask = "ask Floor to raise the team's limits";
    if used.apps + 1 > limits.apps {
        return Err(Error::forbidden(format!(
            "team {team} may run {} app{} at once and runs {} already: remove one, or {ask}",
            limits.apps,
            if limits.apps == 1 { "" } else { "s" },
            used.apps
        )));
    }
    if used.memory_mb + memory > limits.memory_mb {
        return Err(Error::forbidden(format!(
            "{target} asks for {memory} MB of memory; team {team}'s apps may take {} MB together \
             and take {} MB already: lower memory_mb in floor.toml, or {ask}",
            limits.memory_mb, used.memory_mb
        )));
    }
    // A little slack for float sums (0.1 + 0.2).
    if used.cpu + cpu > limits.cpu + 1e-9 {
        return Err(Error::forbidden(format!(
            "{target} asks for {}; team {team}'s apps may take {} together and take {} already: \
             lower cpu in floor.toml (e.g. cpu = 0.5), or {ask}",
            cores(cpu),
            cores(limits.cpu),
            trim(used.cpu)
        )));
    }
    Ok(())
}

fn trim(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn cores(n: f64) -> String {
    let n = trim(n);
    let s = if n == "1" { "" } else { "s" };
    format!("{n} core{s}")
}

async fn org_by_slug(db: &PgPool, slug: &str) -> Result<Uuid> {
    sqlx::query_scalar("SELECT id FROM identity.orgs WHERE slug = $1")
        .bind(slug)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::not_found(format!("no team {slug}")))
}

/// A team's limits and what its apps take now.
pub async fn get(db: &PgPool, defaults: &TeamLimits, slug: &str) -> Result<TeamAppLimits> {
    let org_id = org_by_slug(db, slug).await?;
    let usage = usage_of(db, org_id, None).await?;
    if slug == "floor" {
        return Ok(TeamAppLimits {
            team: slug.to_owned(),
            limits: None,
            custom: false,
            usage,
        });
    }
    let (limits, custom) = limits_of(db, org_id, defaults).await?;
    Ok(TeamAppLimits {
        team: slug.to_owned(),
        limits: Some(limits),
        custom,
        usage,
    })
}

/// Set a team's own limits (super admins). Apps running past new limits keep running; their
/// next deploy is refused.
pub async fn put(
    db: &PgPool,
    defaults: &TeamLimits,
    slug: &str,
    input: PutTeamLimits,
) -> Result<TeamAppLimits> {
    if slug == "floor" {
        return Err(Error::invalid("Floor's own team has no limits"));
    }
    let org_id = org_by_slug(db, slug).await?;
    if let Some(Some(a)) = input.apps
        && !(0..=1000).contains(&a)
    {
        return Err(Error::invalid("apps is 0 to 1000"));
    }
    if let Some(Some(m)) = input.memory_mb
        && !(0..=1_048_576).contains(&m)
    {
        return Err(Error::invalid("memory_mb is 0 to 1048576"));
    }
    if let Some(Some(c)) = input.cpu
        && !(0.0..=1024.0).contains(&c)
    {
        return Err(Error::invalid("cpu is 0 to 1024 cores"));
    }
    sqlx::query(
        "INSERT INTO deploys.team_limits (org_id, apps, memory_mb, cpu)
         VALUES ($1, $3, $5, $7)
         ON CONFLICT (org_id) DO UPDATE SET
             apps      = CASE WHEN $2 THEN $3 ELSE deploys.team_limits.apps END,
             memory_mb = CASE WHEN $4 THEN $5 ELSE deploys.team_limits.memory_mb END,
             cpu       = CASE WHEN $6 THEN $7 ELSE deploys.team_limits.cpu END,
             updated_at = now()",
    )
    .bind(org_id)
    .bind(input.apps.is_some())
    .bind(input.apps.flatten().map(|a| a as i32))
    .bind(input.memory_mb.is_some())
    .bind(input.memory_mb.flatten().map(|m| m as i32))
    .bind(input.cpu.is_some())
    .bind(input.cpu.flatten())
    .execute(db)
    .await?;
    get(db, defaults, slug).await
}
