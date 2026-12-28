//! Deployments: CI announces one (target, environment, commit), uploads what it built, and
//! Floor makes it serve: files to blob storage for a site, a sandboxed service for an app. The
//! newest ready deployment serves its environment; an older one can be served
//! again (rollback), and a preview can be promoted to production.

use floor::api::{
    CreateDeployment, DeployEnvironment, DeployEvent, DeployKind, DeployStatus, DeployTargetSpec,
    Deployment, DeploymentDetail, Project,
};
use floor_core::{Error, Result, addresses, projects};
use floor_identity::Principal;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::routing::{self, Serve, To};
use crate::{DeploysState, apps, functions, github, permissions, quotas, sites};

const SELECT: &str =
    "SELECT d.id, p.slug, t.name, t.kind, d.environment, d.pr, d.branch, d.commit_sha,
        d.message, d.author, d.ci_url, d.repository, d.status, d.error, d.url, d.artifact,
        EXISTS (SELECT 1 FROM deploys.active a WHERE a.deployment_id = d.id) AS active,
        d.created_by, d.created_at, d.ready_at
   FROM deploys.deployments d
   JOIN deploys.targets t ON t.id = d.target_id
   JOIN core.projects p ON p.id = t.project_id";

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    slug: String,
    name: String,
    kind: String,
    environment: String,
    pr: Option<i32>,
    branch: String,
    commit_sha: String,
    message: String,
    author: String,
    ci_url: Option<String>,
    repository: Option<String>,
    status: String,
    error: Option<String>,
    url: Option<String>,
    artifact: Value,
    active: bool,
    created_by: String,
    created_at: OffsetDateTime,
    ready_at: Option<OffsetDateTime>,
}

pub fn kind_of(s: &str) -> DeployKind {
    match s {
        "app" => DeployKind::App,
        _ => DeployKind::Site,
    }
}

pub fn kind_str(k: DeployKind) -> &'static str {
    match k {
        DeployKind::Site => "site",
        DeployKind::App => "app",
    }
}

fn env_str(e: DeployEnvironment) -> &'static str {
    match e {
        DeployEnvironment::Production => "production",
        DeployEnvironment::Preview => "preview",
    }
}

fn status_of(s: &str) -> DeployStatus {
    match s {
        "pending" => DeployStatus::Pending,
        "deploying" => DeployStatus::Deploying,
        "ready" => DeployStatus::Ready,
        "failed" => DeployStatus::Failed,
        _ => DeployStatus::Removed,
    }
}

fn row(r: Row) -> Deployment {
    Deployment {
        id: r.id,
        project: r.slug,
        target: r.name,
        kind: kind_of(&r.kind),
        environment: if r.environment == "production" {
            DeployEnvironment::Production
        } else {
            DeployEnvironment::Preview
        },
        pr: r.pr,
        branch: r.branch,
        commit: r.commit_sha,
        message: r.message,
        author: r.author,
        ci_url: r.ci_url,
        repository: r.repository,
        status: status_of(&r.status),
        error: r.error,
        url: r.url,
        artifact: r.artifact,
        active: r.active,
        created_by: r.created_by,
        created_at: r.created_at,
        ready_at: r.ready_at,
    }
}

pub async fn get(s: &DeploysState, slug: &str, id: Uuid) -> Result<Deployment> {
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE d.id = $1 AND p.slug = $2"
    )))
    .bind(id)
    .bind(slug)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such deployment"))?;
    Ok(row(r))
}

pub async fn detail(s: &DeploysState, slug: &str, id: Uuid) -> Result<DeploymentDetail> {
    let deployment = get(s, slug, id).await?;
    let events: Vec<(OffsetDateTime, String, String)> = sqlx::query_as(
        "SELECT at, level, message FROM deploys.events WHERE deployment_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    Ok(DeploymentDetail {
        deployment,
        events: events
            .into_iter()
            .map(|(at, level, message)| DeployEvent { at, level, message })
            .collect(),
        permissions: permissions::changes(s, id).await?,
    })
}

pub async fn list(
    s: &DeploysState,
    slug: Option<&str>,
    target: Option<&str>,
    limit: i64,
) -> Result<Vec<Deployment>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1) AND ($2::text IS NULL OR t.name = $2)
          ORDER BY d.created_at DESC LIMIT $3"
    )))
    .bind(slug)
    .bind(target)
    .bind(limit.clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(row).collect())
}

pub async fn event(s: &DeploysState, id: Uuid, level: &str, message: impl Into<String>) {
    let message = message.into();
    tracing::info!(deployment = %id, %level, %message, "deploy");
    let _ = sqlx::query(
        "INSERT INTO deploys.events (deployment_id, level, message) VALUES ($1, $2, $3)",
    )
    .bind(id)
    .bind(level)
    .bind(&message)
    .execute(&s.db)
    .await;
}

async fn set_status(s: &DeploysState, id: Uuid, status: &str, error: Option<&str>) -> Result<()> {
    sqlx::query(
        "UPDATE deploys.deployments SET status = $2, error = $3,
                ready_at = CASE WHEN $2 = 'ready' THEN now() ELSE ready_at END
          WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(error)
    .execute(&s.db)
    .await?;
    Ok(())
}

fn check_spec(t: &DeployTargetSpec) -> Result<DeployKind> {
    let name_ok = t.name.len() <= 40
        && t.name.starts_with(|c: char| c.is_ascii_lowercase())
        && t.name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !name_ok {
        return Err(Error::invalid(format!(
            "target {:?}: names are lower case letters, digits and dashes, starting with a letter",
            t.name
        )));
    }
    let kind = t
        .kind
        .ok_or_else(|| Error::invalid(format!("target {}: say its kind (site or app)", t.name)))?;
    if t.functions && (kind != DeployKind::App || t.run.is_some() || t.migrate.is_some()) {
        return Err(Error::invalid(format!(
            "{}: functions are an app whose manifest says what runs: no `run` or `migrate`",
            t.name
        )));
    }
    if kind == DeployKind::App
        && !t.functions
        && t.run.as_deref().is_none_or(|r| r.trim().is_empty())
    {
        return Err(Error::invalid(format!(
            "app {}: say how to start it (`run`, e.g. ./sac-api); it listens on $PORT",
            t.name
        )));
    }
    if let Some(m) = t.memory_mb
        && !(32..=8192).contains(&m)
    {
        return Err(Error::invalid("memory_mb is 32 to 8192"));
    }
    if let Some(c) = t.cpu
        && !(0.05..=16.0).contains(&c)
    {
        return Err(Error::invalid("cpu is 0.05 to 16 cores"));
    }
    if let Some(i) = t.idle_secs {
        if t.functions && !(10..=86_400).contains(&i) {
            return Err(Error::invalid("functions' idle is 10 seconds to 24 hours"));
        }
        if !t.functions && !(60..=7 * 86_400).contains(&i) {
            return Err(Error::invalid("idle is 1 minute to 7 days"));
        }
    }
    if let Some(o) = &t.outbound {
        if o.len() > 32 {
            return Err(Error::invalid("outbound lists at most 32 hosts"));
        }
        if let Some(bad) = o.iter().find(|h| {
            h.is_empty()
                || h.len() > 253
                || !h
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-:/[]".contains(c))
        }) {
            return Err(Error::invalid(format!(
                "outbound: {bad:?} isn't a host, address or CIDR"
            )));
        }
    }
    if let Some(x) = &t.spa_exclude {
        if x.len() > 32 {
            return Err(Error::invalid("spa_exclude lists at most 32 paths"));
        }
        if let Some(bad) = x.iter().find(|p| {
            !p.starts_with('/')
                || p.len() > 200
                || p.contains("..")
                || p.chars().any(|c| c.is_whitespace() || c == '*')
        }) {
            return Err(Error::invalid(format!(
                "spa_exclude: {bad:?} isn't a path prefix like /api"
            )));
        }
    }
    Ok(kind)
}

/// Where a target answers, as `host` or `host/path`. floor.toml gives a hostname of the project's
/// (`gates.example.com/api`), or none (`/api`, or nothing for a whole hostname), which is the
/// project's own address.
async fn address(
    s: &DeploysState,
    project: &Project,
    target: &DeployTargetSpec,
    kind: DeployKind,
) -> Result<String> {
    let given = target.hostname.as_deref().unwrap_or_default();
    let given = given.trim().trim_end_matches('.').to_ascii_lowercase();
    let (host, prefix) = routing::split_mount(&given)?;
    if kind == DeployKind::Site && prefix != "/" {
        return Err(Error::invalid(format!(
            "site {}: a site serves a whole hostname; mount apps under a path",
            target.name
        )));
    }
    let slug = &project.slug;
    let host = if host.is_empty() {
        own_host(s, project, target).await?
    } else {
        named_host(s, project, host)
    };
    if !project.hostnames.contains(&host) {
        match &s.config.projects_domain {
            // One from before Floor had a domain gets its address now.
            Some(d) if d.address(slug) == host => {
                projects::claim_address(&s.db, project, d).await?;
            }
            _ => {
                if let Some((name, value)) =
                    floor_gateway::own::missing_proof(&s.db, project.id, &host).await?
                {
                    return Err(Error::invalid(format!(
                        "{host} isn't proven to be yours yet: add a TXT record at {name} with the \
                         value {value}, run `floor domains check {slug} {host}`, then deploy again"
                    )));
                }
                let has = match project.hostnames.as_slice() {
                    [] => "none".to_owned(),
                    has => has.join(", "),
                };
                return Err(Error::invalid(format!(
                    "{host} isn't one of {slug}'s hostnames ({has}); add it first with \
                     `floor domains add {slug} {host}`, or in the console under Settings › General"
                )));
            }
        }
    }
    if kind == DeployKind::App
        && let Some((path, _)) = addresses::floors_of(slug).find(|(path, asks)| {
            *path == prefix
                || (*asks == addresses::Asks::AnyUnder
                    && prefix
                        .strip_prefix(path.as_str())
                        .is_some_and(|below| below.starts_with('/')))
        })
        && on_floors_domain(s, project, &host).await?
    {
        return Err(Error::invalid(format!(
            "Floor itself answers {path} on {host}, for {slug}'s devices and users: mount {} \
             somewhere else",
            target.name
        )));
    }
    Ok(if prefix == "/" {
        host
    } else {
        format!("{host}{prefix}")
    })
}

/// Whether `host` is the project's address on Floor's domain, or on one Floor had before, where
/// what Floor answers itself comes before the project's apps. On a customer's own hostname it's the
/// other way round.
async fn on_floors_domain(s: &DeploysState, project: &Project, host: &str) -> Result<bool> {
    let domain = s.config.projects_domain.as_ref();
    if domain.is_some_and(|d| d.address(&project.slug) == host) {
        return Ok(true);
    }
    let from_floor = "SELECT from_floor FROM core.project_hostnames
                       WHERE hostname = $1 AND project_id = $2";
    Ok(sqlx::query_scalar(from_floor)
        .bind(host)
        .bind(project.id)
        .fetch_optional(&s.db)
        .await?
        .unwrap_or(false))
}

/// What an app that answers at `address` (`host` or `host/path`) never gets, because Floor
/// answers it for the project's devices and users.
fn kept_by_floor(project: &str, address: &str) -> Option<String> {
    let (host, prefix) = routing::split_mount(address).ok()?;
    let under = |path: &str| {
        path.strip_prefix(prefix.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
    };
    let paths: Vec<String> = addresses::floors_of(project)
        .filter(|(path, _)| under(path))
        .map(|(path, asks)| match asks {
            addresses::Asks::Post => format!("POST {path}"),
            addresses::Asks::WebSocket => format!("WebSockets at {path}"),
            addresses::Asks::Any => path,
            addresses::Asks::AnyUnder => format!("{path}/…"),
        })
        .collect();
    (!paths.is_empty()).then(|| {
        format!(
            "On {host} Floor answers these itself, for the project's devices and users, and the \
             app doesn't get them: {}",
            paths.join(", ")
        )
    })
}

/// The hostname floor.toml names. It names production's: an environment serves the same target at
/// its own (`staging.sac.example` for `sac.example`, and `sac-staging.<domain>` for
/// `sac.<domain>` on Floor's), unless floor.toml already names one of its own.
fn named_host(s: &DeploysState, project: &Project, host: &str) -> String {
    let Some(parent) = &project.parent else {
        return host.to_owned();
    };
    if project.hostnames.iter().any(|h| h == host) {
        return host.to_owned();
    }
    match &s.config.projects_domain {
        Some(d) if d.address(parent) == host => d.address(&project.slug),
        _ => format!("{}.{host}", project.environment),
    }
}

/// The hostname of a target that names none: where it serves already, else the project's address
/// on Floor's domain, else the only hostname the project has.
async fn own_host(
    s: &DeploysState,
    project: &Project,
    target: &DeployTargetSpec,
) -> Result<String> {
    let has = &project.hostnames;
    let serves: Option<String> = sqlx::query_scalar(
        "SELECT split_part(hostname, '/', 1) FROM deploys.targets
          WHERE project_id = $1 AND name = $2 AND hostname IS NOT NULL",
    )
    .bind(project.id)
    .bind(&target.name)
    .fetch_optional(&s.db)
    .await?;
    if let Some(h) = serves.filter(|h| has.contains(h)) {
        return Ok(h);
    }
    let (slug, name) = (&project.slug, &target.name);
    if let Some(d) = &s.config.projects_domain {
        let on_floors = d.address(slug);
        if has.contains(&on_floors) || (has.is_empty() && d.check_slug(slug).is_ok()) {
            return Ok(on_floors);
        }
    }
    match has.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(Error::invalid(format!(
            "{slug} has no hostname for {name} to answer at; add one to the project first"
        ))),
        several => Err(Error::invalid(format!(
            "{slug} has several hostnames ({}): say in floor.toml which one {name} answers at",
            several.join(", ")
        ))),
    }
}

/// Announce a deployment. CI uploads what it built next.
pub async fn create(
    s: &DeploysState,
    slug: &str,
    input: CreateDeployment,
    who: &Principal,
) -> Result<Deployment> {
    let kind = check_spec(&input.target)?;
    if input.target.functions {
        s.functions()?;
    }
    let env = env_str(input.environment);
    if input.environment == DeployEnvironment::Preview || input.pr.is_some() {
        return Err(Error::invalid(
            "pull-request previews are gone: give the project an environment (staging) with its own branch, and deploy there",
        ));
    }
    // A pull request's run can't touch production, or another pull request's previews.
    if let Principal::Deploy {
        environment, pr, ..
    } = who
    {
        if env == "production" && environment != "production" {
            return Err(Error::forbidden(
                "this run may only deploy previews: production follows the production branch",
            ));
        }
        if let Some(own) = pr
            && input.pr != Some(*own)
        {
            return Err(Error::forbidden(format!(
                "this run belongs to pull request #{own} and may deploy only its previews"
            )));
        }
    }
    let project = projects::get(&s.db, slug).await?;
    let project_id = project.id;
    // Functions may only handle events, and need no address for that.
    let given = input.target.hostname.as_deref().unwrap_or_default().trim();
    let hostname = if input.target.functions && given.is_empty() {
        None
    } else {
        Some(address(s, &project, &input.target, kind).await?)
    };
    if kind == DeployKind::App && !input.target.functions {
        quotas::check(
            &s.db,
            &s.config.team_limits,
            project_id,
            &input.target.name,
            env,
            input.target.memory_mb.map(i64::from),
            input.target.cpu,
        )
        .await?;
    }
    let mut settings = json!({
        "spa": input.target.spa,
        "spa_exclude": input.target.spa_exclude,
        "run": input.target.run,
        "health_path": input.target.health_path,
        "memory_mb": input.target.memory_mb,
        "cpu": input.target.cpu,
        "migrate": input.target.migrate,
        "idle_secs": input.target.idle_secs,
        "outbound": input.target.outbound,
    });
    if input.target.functions {
        settings["functions"] = json!(true);
    }
    // Production announces set the target's current settings and hostname; a preview's stay
    // with the preview (a PR's experiment doesn't change what production serves).
    let target: (Uuid, String, Option<String>) = sqlx::query_as(
        "INSERT INTO deploys.targets (id, project_id, name, kind, hostname, settings)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (project_id, name) DO UPDATE
            SET hostname = CASE WHEN $7 THEN coalesce($5, deploys.targets.hostname)
                                ELSE deploys.targets.hostname END,
                settings = CASE WHEN $7 THEN $6 ELSE deploys.targets.settings END,
                updated_at = now()
         RETURNING id, kind, hostname",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(&input.target.name)
    .bind(kind_str(kind))
    .bind(&hostname)
    .bind(&settings)
    .bind(env == "production")
    .fetch_one(&s.db)
    .await?;
    if target.1 != kind_str(kind) {
        return Err(Error::conflict(format!(
            "{} is a {}; a target's kind can't change (pick another name)",
            input.target.name, target.1
        )));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO deploys.deployments
            (id, target_id, environment, pr, branch, commit_sha, message, author, ci_url, status,
             created_by, repository, settings, hostname)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'pending', $10, $11, $12, $13)",
    )
    .bind(id)
    .bind(target.0)
    .bind(env)
    .bind(input.pr)
    .bind(input.branch.trim())
    .bind(input.commit.trim())
    .bind(input.message.trim().chars().take(500).collect::<String>())
    .bind(input.author.trim())
    .bind(&input.ci_url)
    .bind(who.actor())
    .bind(match who {
        Principal::Deploy { repository, .. } => Some(repository.clone()),
        _ => None,
    })
    .bind(&settings)
    // Production: the hostname it serves, as of now. Previews get theirs from the PR.
    .bind(if env == "production" {
        target.2.clone()
    } else {
        None
    })
    .execute(&s.db)
    .await?;
    let what = match input.pr {
        Some(pr) => format!("preview of pull request #{pr}"),
        None => "production".into(),
    };
    let commit: String = input.commit.chars().take(7).collect();
    event(
        s,
        id,
        "info",
        format!(
            "Announced by {} for {what}{}",
            who.actor(),
            if commit.is_empty() {
                String::new()
            } else {
                format!(" at {commit}")
            }
        ),
    )
    .await;
    if kind == DeployKind::App
        && let Some(hostname) = &hostname
        && let Some(kept) = kept_by_floor(&project.slug, hostname)
        && on_floors_domain(s, &project, hostname.split('/').next().unwrap_or_default()).await?
    {
        event(s, id, "info", kept).await;
    }
    github::report(s, id);
    get(s, slug, id).await
}

/// Everything about a deployment needed to make it serve.
pub(crate) struct Plan {
    pub id: Uuid,
    pub project: String,
    pub project_id: Uuid,
    pub target_id: Uuid,
    pub target: String,
    kind: DeployKind,
    pub environment: String,
    pr: i32,
    hostname: Option<String>,
    pub settings: Value,
    status: String,
    pub artifact: Value,
}

async fn plan(s: &DeploysState, slug: &str, id: Uuid) -> Result<Plan> {
    type P = (
        Uuid,
        String,
        Uuid,
        Uuid,
        String,
        String,
        String,
        Option<i32>,
        Option<String>,
        Value,
        String,
        Value,
    );
    let r: P = sqlx::query_as(
        "SELECT d.id, p.slug, p.id, t.id, t.name, t.kind, d.environment, d.pr,
                coalesce(d.hostname, t.hostname), coalesce(d.settings, t.settings), d.status, d.artifact
           FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE d.id = $1 AND p.slug = $2",
    )
    .bind(id)
    .bind(slug)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such deployment"))?;
    Ok(Plan {
        id: r.0,
        project: r.1,
        project_id: r.2,
        target_id: r.3,
        target: r.4,
        kind: kind_of(&r.5),
        environment: r.6,
        pr: r.7.unwrap_or(0),
        hostname: r.8,
        settings: r.9,
        status: r.10,
        artifact: r.11,
    })
}

impl Plan {
    /// For functions, with the address they answer at.
    fn place<'a>(&'a self, hostname: Option<&'a str>) -> functions::Place<'a> {
        functions::Place {
            deployment: self.id,
            project: &self.project,
            project_id: self.project_id,
            target: self.target_id,
            environment: &self.environment,
            hostname,
            settings: &self.settings,
        }
    }
}

fn hostname(s: &DeploysState, p: &Plan) -> Result<Option<String>> {
    if p.environment == "preview" {
        routing::preview_hostname(s, &p.project, &p.target, p.pr).map(Some)
    } else {
        Ok(p.hostname.clone())
    }
}

/// Uploads are accepted once, while a deployment waits for them.
async fn claim(s: &DeploysState, p: &Plan, kind: DeployKind) -> Result<()> {
    if p.kind != kind {
        return Err(Error::invalid(format!(
            "{} is a {}, not a {}",
            p.target,
            kind_str(p.kind),
            kind_str(kind)
        )));
    }
    let n = sqlx::query(
        "UPDATE deploys.deployments SET status = 'deploying' WHERE id = $1 AND status = 'pending'",
    )
    .bind(p.id)
    .execute(&s.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(Error::conflict(format!(
            "this deployment is {}; announce a new one to deploy again",
            p.status
        )));
    }
    Ok(())
}

async fn fail(s: &DeploysState, id: Uuid, e: &Error) {
    // Removed while it was being filled (its pull request closed): it stays removed, and the
    // files it just stored go too.
    let status: Option<(String, String)> = sqlx::query_as(
        "SELECT d.status, p.slug FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id JOIN core.projects p ON p.id = t.project_id
          WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await
    .ok()
    .flatten();
    if let Some((status, slug)) = status
        && status == "removed"
    {
        let _ = floor_data::blob::delete_prefix(&s.data, &slug, &format!("deploys/{id}/")).await;
        event(
            s,
            id,
            "info",
            "Removed with its pull request while deploying",
        )
        .await;
        return;
    }
    let msg = e.to_string();
    event(s, id, "error", &msg).await;
    let _ = set_status(s, id, "failed", Some(&msg)).await;
    github::report(s, id);
}

/// Make `p` serve: start what it needs, then switch its hostname to it.
async fn go_live(s: &DeploysState, p: &Plan) -> Result<()> {
    // One deployment at a time per hostname: two finishing together can't leave the route on
    // one and the container of the other.
    let slot = s.live_lock(p.target_id, &p.environment, p.pr);
    let _held = slot.lock().await;
    // A preview whose pull request closed while it built stays removed.
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM deploys.deployments WHERE id = $1")
            .bind(p.id)
            .fetch_optional(&s.db)
            .await?;
    if status.as_deref() != Some("deploying") && status.as_deref() != Some("ready") {
        return Err(Error::conflict(format!(
            "this deployment is {}",
            status.as_deref().unwrap_or("gone")
        )));
    }
    let mut new_container: Option<String> = None;
    let result = serve_plan(s, p, &mut new_container).await;
    // A container started for this deployment that didn't go live is stopped: nothing else
    // would ever stop it.
    if result.is_err()
        && let Some(c) = &new_container
    {
        apps::stop(s, c).await;
    }
    result
}

async fn serve_plan(s: &DeploysState, p: &Plan, new_container: &mut Option<String>) -> Result<()> {
    let host = hostname(s, p)?;
    let place = p.place(host.as_deref());
    // What serves until now, and its container.
    let previous: Option<(Uuid, Option<String>)> = sqlx::query_as(
        "SELECT d.id, d.artifact->>'unit' FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
          WHERE a.target_id = $1 AND a.environment = $2 AND a.pr = $3 AND d.id <> $4",
    )
    .bind(p.target_id)
    .bind(&p.environment)
    .bind(p.pr)
    .bind(p.id)
    .fetch_optional(&s.db)
    .await?;
    let replaced = permissions::replaced(s, p).await?;
    let mut version = None;
    let mut to = To::Site;
    match p.kind {
        DeployKind::Site => {}
        DeployKind::App if functions::is(&p.settings) => {
            to = To::Functions(version.insert(functions::prepare(s, &place).await?));
        }
        DeployKind::App => {
            let started = apps::start(
                s,
                p.id,
                &p.project,
                p.project_id,
                &p.environment,
                &p.settings,
            )
            .await?;
            to = To::App(started.upstream.clone());
            *new_container = Some(started.unit.clone());
            sqlx::query("UPDATE deploys.deployments SET artifact = artifact || $2 WHERE id = $1")
                .bind(p.id)
                .bind(json!({"unit": started.unit, "port": started.port}))
                .execute(&s.db)
                .await?;
        }
    }
    let mut route = None;
    let url = match &host {
        Some(h) => {
            let id = routing::serve(
                s,
                Serve {
                    project: &p.project,
                    project_id: p.project_id,
                    target_id: p.target_id,
                    target: &p.target,
                    to,
                    environment: &p.environment,
                    pr: p.pr,
                    deployment: p.id,
                    hostname: h,
                },
            )
            .await?;
            route = Some(id);
            // It serves now: whatever fails after this mustn't stop it.
            *new_container = None;
            event(s, p.id, "info", format!("Serving {h}")).await;
            Some(format!("{}://{h}", s.config.scheme))
        }
        None => {
            // A deployment without a hostname (a preview, say) still counts as what serves its
            // environment.
            sqlx::query(
                "INSERT INTO deploys.active (target_id, environment, pr, deployment_id, hostname)
                 VALUES ($1, $2, $3, $4, '')
                 ON CONFLICT (target_id, environment, pr) DO UPDATE SET deployment_id = $4, since = now()",
            )
            .bind(p.target_id)
            .bind(&p.environment)
            .bind(p.pr)
            .bind(p.id)
            .execute(&s.db)
            .await?;
            *new_container = None;
            None
        }
    };
    // The project's events go where its requests do.
    if let Some(v) = version {
        s.functions()?.went_live(&place, route, v);
    }
    if p.kind == DeployKind::App && p.environment == "production" {
        permissions::went_live(s, p, replaced).await;
    }
    if let Some((id, _)) = &previous {
        functions::gone(s, *id);
    }
    sqlx::query("UPDATE deploys.deployments SET url = $2 WHERE id = $1")
        .bind(p.id)
        .bind(&url)
        .execute(&s.db)
        .await?;
    set_status(s, p.id, "ready", None).await?;
    event(s, p.id, "info", "Ready").await;
    github::report(s, p.id);
    if let Some((_, Some(old))) = previous {
        apps::stop(s, &old).await;
    }
    Ok(())
}

/// Whether `who` may fill deployment `id` (upload its files or image). CI's token must match
/// what the deployment is for: a preview run can't fill a production deployment (which runs
/// with production's variables), another repository's, or another pull request's.
pub async fn check_filler(s: &DeploysState, slug: &str, id: Uuid, who: &Principal) -> Result<()> {
    let Principal::Deploy {
        environment,
        repository,
        pr,
        ..
    } = who
    else {
        return Ok(());
    };
    let row: Option<(String, Option<String>, Option<i32>)> = sqlx::query_as(
        "SELECT d.environment, d.repository, d.pr FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE p.slug = $1 AND d.id = $2",
    )
    .bind(slug)
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    let Some((env, repo, dpr)) = row else {
        return Err(Error::not_found("deployment not found"));
    };
    if env == "production" && environment != "production" {
        return Err(Error::forbidden(
            "this run may only deploy previews: production follows the production branch",
        ));
    }
    if repo
        .as_deref()
        .is_some_and(|r| !r.eq_ignore_ascii_case(repository))
    {
        return Err(Error::forbidden(
            "this deployment was announced by another repository",
        ));
    }
    if let Some(own) = pr
        && dpr != Some(*own)
    {
        return Err(Error::forbidden(format!(
            "this run belongs to pull request #{own} and may fill only its previews"
        )));
    }
    Ok(())
}

/// Sites: the built files as one `.tar.gz`.
pub async fn upload_site(
    s: &DeploysState,
    slug: &str,
    id: Uuid,
    gz: axum::body::Bytes,
) -> Result<Deployment> {
    let p = plan(s, slug, id).await?;
    claim(s, &p, DeployKind::Site).await?;
    let result = async {
        // Two sites unpack at a time; the rest wait (each can be a gigabyte on disk).
        let _turn = s
            .unpacking
            .acquire()
            .await
            .map_err(|e| Error::Internal(e.into()))?;
        let dir = std::env::temp_dir().join(format!("floor-site-{id}"));
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| Error::Internal(e.into()))?;
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let unpack_to = dir.clone();
        let files = tokio::task::spawn_blocking(move || sites::unpack(&gz, &unpack_to))
            .await
            .map_err(|e| Error::Internal(e.into()))??;
        if !files.iter().any(|f| f.0 == "index.html") {
            event(
                s,
                id,
                "warn",
                "There's no index.html at the top of the archive",
            )
            .await;
        }
        let prefix = format!("deploys/{id}/");
        let (n, bytes) = sites::store(s, &p.project, &prefix, &dir, files).await?;
        event(
            s,
            id,
            "info",
            format!("Stored {n} files ({} KB)", bytes.div_ceil(1024)),
        )
        .await;
        sqlx::query("UPDATE deploys.deployments SET artifact = $2 WHERE id = $1")
            .bind(id)
            .bind(json!({"prefix": prefix, "files": n, "bytes": bytes}))
            .execute(&s.db)
            .await?;
        go_live(s, &plan(s, slug, id).await?).await
    }
    .await;
    if let Err(e) = &result {
        fail(s, id, e).await;
    }
    result?;
    get(s, slug, id).await
}

/// Apps: the app's part of a `.floor` release (a `.tar.gz` of its folder). It's unpacked for
/// this deployment and the answer goes back at once; starting it and going live follow, in the
/// deployment's log.
pub async fn deploy_app(
    s: &DeploysState,
    slug: &str,
    id: Uuid,
    part: &std::path::Path,
    release: &str,
) -> Result<Deployment> {
    let p = plan(s, slug, id).await?;
    let functions = functions::is(&p.settings);
    if functions {
        s.functions()?;
    } else if !s.has_apps() {
        return Err(Error::conflict(
            "apps are off on this Floor (see floord's log)",
        ));
    }
    claim(s, &p, DeployKind::App).await?;
    let mut artifact = json!({"release": release});
    let ready = async {
        apps::install(s, id, part).await?;
        if functions {
            // A manifest that's no good is the uploader's to hear of.
            let m = functions::manifest(s, id, &p.project, &p.settings).await?;
            quotas::check_functions(
                &s.db,
                &s.config.team_limits,
                p.project_id,
                m.limits.memory_mb.into(),
                p.settings["cpu"].as_f64(),
            )
            .await?;
            artifact["functions"] = json!({
                "routes": m.routes.len(),
                "handlers": m.handlers.len(),
                "memory_mb": m.limits.memory_mb,
            });
        }
        permissions::keep(s, &p).await
    };
    if let Err(e) = ready.await {
        fail(s, id, &e).await;
        apps::prune(s, p.target_id).await;
        return Err(e);
    }
    sqlx::query("UPDATE deploys.deployments SET artifact = $2 WHERE id = $1")
        .bind(id)
        .bind(artifact)
        .execute(&s.db)
        .await?;
    let (s2, slug2) = (s.clone(), slug.to_owned());
    tokio::spawn(async move {
        let r = async {
            let p = plan(&s2, &slug2, id).await?;
            go_live(&s2, &p).await
        }
        .await;
        if let Err(e) = r {
            fail(&s2, id, &e).await;
        }
        apps::prune(&s2, p.target_id).await;
    });
    get(s, slug, id).await
}

/// Serve an earlier ready deployment again (rollback), from what it stored.
pub async fn activate(
    s: &DeploysState,
    slug: &str,
    id: Uuid,
    who: &Principal,
) -> Result<Deployment> {
    let p = plan(s, slug, id).await?;
    if get(s, slug, id).await?.active {
        return Err(Error::conflict("this deployment is already serving"));
    }
    if p.status != "ready" {
        return Err(Error::conflict(
            "only a deployment that was ready can serve again",
        ));
    }
    event(s, id, "info", format!("Served again by {}", who.actor())).await;
    if p.kind == DeployKind::App {
        let (s2, slug2) = (s.clone(), slug.to_owned());
        tokio::spawn(async move {
            if let Err(e) = async { go_live(&s2, &plan(&s2, &slug2, id).await?).await }.await {
                event(&s2, id, "error", e.to_string()).await;
            }
        });
    } else {
        go_live(s, &p).await?;
    }
    get(s, slug, id).await
}

/// Copy a ready preview to production: the same files, image or component.
pub async fn promote(
    s: &DeploysState,
    slug: &str,
    id: Uuid,
    who: &Principal,
) -> Result<Deployment> {
    if let Principal::Deploy { environment, .. } = who
        && environment != "production"
    {
        return Err(Error::forbidden("this run may only deploy previews"));
    }
    let p = plan(s, slug, id).await?;
    if p.environment != "preview" || p.status != "ready" {
        return Err(Error::conflict("only a ready preview can be promoted"));
    }
    if p.hostname.is_none() {
        return Err(Error::conflict(format!(
            "{} has no production hostname yet; deploy it to production once with one",
            p.target
        )));
    }
    let new_id = Uuid::now_v7();
    let mut artifact = p.artifact.clone();
    if let Some(o) = artifact.as_object_mut() {
        o.remove("unit");
        o.remove("port");
    }
    sqlx::query(
        "INSERT INTO deploys.deployments
            (id, target_id, environment, pr, branch, commit_sha, message, author, ci_url, status,
             artifact, created_by, repository, settings, hostname)
         SELECT d.id_new, d.target_id, 'production', NULL, d.branch, d.commit_sha, d.message,
                d.author, d.ci_url, 'deploying', $3, $4, d.repository, d.settings, t.hostname
           FROM (SELECT $1::uuid AS id_new, * FROM deploys.deployments WHERE id = $2) d
           JOIN deploys.targets t ON t.id = d.target_id",
    )
    .bind(new_id)
    .bind(id)
    .bind(&artifact)
    .bind(who.actor())
    .execute(&s.db)
    .await?;
    permissions::copy(s, id, new_id).await?;
    event(
        s,
        new_id,
        "info",
        format!("Promoted from preview {} by {}", p.id, who.actor()),
    )
    .await;
    let np = plan(s, slug, new_id).await?;
    if np.kind == DeployKind::App {
        let (s2, slug2) = (s.clone(), slug.to_owned());
        tokio::spawn(async move {
            if let Err(e) = async { go_live(&s2, &plan(&s2, &slug2, new_id).await?).await }.await {
                fail(&s2, new_id, &e).await;
            }
        });
    } else if let Err(e) = go_live(s, &np).await {
        fail(s, new_id, &e).await;
        return Err(e);
    }
    get(s, slug, new_id).await
}

/// Retire a target: every environment stops serving, and its apps stop. Its
/// deployments stay in the history; deploying it again brings it back.
pub async fn remove_target(s: &DeploysState, slug: &str, name: &str) -> Result<usize> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let target: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, kind FROM deploys.targets WHERE project_id = $1 AND name = $2")
            .bind(project_id)
            .bind(name)
            .fetch_optional(&s.db)
            .await?;
    let Some((target_id, kind)) = target else {
        return Err(Error::not_found("no such target"));
    };
    let active: Vec<(String, i32, Value)> = sqlx::query_as(
        "SELECT a.environment, a.pr, d.artifact FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id WHERE a.target_id = $1",
    )
    .bind(target_id)
    .fetch_all(&s.db)
    .await?;
    for (environment, pr, artifact) in &active {
        routing::unserve(s, target_id, environment, *pr).await?;
        if kind == "app"
            && let Some(c) = artifact["unit"].as_str()
        {
            apps::stop(s, c).await;
        }
    }
    permissions::retired(s, project_id).await?;
    tracing::info!(project = %slug, target = %name, "deploy target retired");
    Ok(active.len())
}

/// A pull request closed: its previews stop and their files and containers go.
/// Remove pull request `pr`'s previews: of one repository (a closed PR, CI), or of every
/// repository in the project (an operator).
pub async fn remove_previews(
    s: &DeploysState,
    slug: &str,
    pr: i32,
    repository: Option<&str>,
) -> Result<usize> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    // Wait for any of this PR's previews that are going live, so none comes back afterwards.
    let targets: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM deploys.targets WHERE project_id = $1 ORDER BY id")
            .bind(project_id)
            .fetch_all(&s.db)
            .await?;
    let slots: Vec<_> = targets
        .iter()
        .map(|t| s.live_lock(*t, "preview", pr))
        .collect();
    let mut held = Vec::with_capacity(slots.len());
    for slot in &slots {
        held.push(slot.lock().await);
    }
    let active: Vec<(Uuid, Uuid, String, Value, String)> = sqlx::query_as(
        "SELECT a.target_id, d.id, t.kind, d.artifact, t.name FROM deploys.active a
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN deploys.deployments d ON d.id = a.deployment_id
          WHERE t.project_id = $1 AND a.environment = 'preview' AND a.pr = $2
            AND ($3::text IS NULL OR lower(d.repository) = lower($3))",
    )
    .bind(project_id)
    .bind(pr)
    .bind(repository)
    .fetch_all(&s.db)
    .await?;
    for (target_id, _, kind, artifact, _) in &active {
        routing::unserve(s, *target_id, "preview", pr).await?;
        if kind == "app"
            && let Some(c) = artifact["unit"].as_str()
        {
            apps::stop(s, c).await;
        }
    }
    // Every deployment of this pull request: mark removed, and drop stored files nothing else uses.
    let all: Vec<(Uuid, Value)> = sqlx::query_as(
        "UPDATE deploys.deployments d SET status = 'removed'
           FROM deploys.targets t
          WHERE t.id = d.target_id AND t.project_id = $1 AND d.environment = 'preview' AND d.pr = $2
            AND d.status <> 'removed'
            AND ($3::text IS NULL OR lower(d.repository) = lower($3))
         RETURNING d.id, d.artifact",
    )
    .bind(project_id)
    .bind(pr)
    .bind(repository)
    .fetch_all(&s.db)
    .await?;
    for (id, artifact) in &all {
        let prefix = format!("deploys/{id}/");
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM deploys.deployments
                             WHERE id <> $1 AND (artifact->>'prefix' = $2 OR artifact->>'component' LIKE $2 || '%'))",
        )
        .bind(id)
        .bind(&prefix)
        .fetch_one(&s.db)
        .await?;
        if !used
            && (artifact.get("prefix").is_some() || artifact.get("component").is_some())
            && let Err(e) = floor_data::blob::delete_prefix(&s.data, slug, &prefix).await
        {
            tracing::warn!(deployment = %id, error = %e, "removing a preview's files failed");
        }
        event(s, *id, "info", format!("Removed with pull request #{pr}")).await;
        github::report(s, *id);
    }
    Ok(active.len())
}
