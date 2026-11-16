//! Routes in `gateway.routes`: create, update, delete, list, and what the table is built from.

use floor::api::{CreateRoute, GatewayRoute, RouteKind, UpdateRoute};
use floor_core::{Error, Result, validate};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::GatewayState;
use crate::table::{Route, Upstream};

const MAX_UPSTREAMS: usize = 8;
const MAX_RATE_LIMIT: i32 = 1_000_000;

#[derive(sqlx::FromRow)]
pub(crate) struct RouteRow {
    pub id: Uuid,
    pub hostname: String,
    pub path_prefix: String,
    pub project: Option<String>,
    pub kind: String,
    pub upstreams: Vec<String>,
    pub redirect_to: Option<String>,
    pub worker: Option<String>,
    pub strip_prefix: bool,
    pub rate_limit: Option<i32>,
    pub enabled: bool,
    pub note: String,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    /// The hostname is still the project's (always true for Floor's own routes).
    pub hostname_ok: bool,
    pub requests_24h: i64,
    pub errors_24h: i64,
}

const SELECT: &str =
    "SELECT r.id, r.hostname, r.path_prefix, p.slug AS project, r.kind, r.upstreams,
        r.redirect_to, r.worker, r.strip_prefix, r.rate_limit, r.enabled, r.note, r.created_at, r.updated_at,
        (r.project_id IS NULL OR EXISTS (
            SELECT 1 FROM core.project_hostnames h
             WHERE h.hostname = r.hostname AND h.project_id = r.project_id)) AS hostname_ok,
        coalesce(t.requests, 0) AS requests_24h, coalesce(t.errors, 0) AS errors_24h
   FROM gateway.routes r
   LEFT JOIN core.projects p ON p.id = r.project_id
   LEFT JOIN LATERAL (
        SELECT sum(requests)::bigint AS requests,
               sum(client_errors + server_errors)::bigint AS errors
          FROM gateway.traffic
         WHERE route_id = r.id AND minute >= now() - interval '24 hours') t ON true ";

fn kind_from(s: &str) -> RouteKind {
    match s {
        "floor" => RouteKind::Floor,
        "media" => RouteKind::Media,
        "mqtt" => RouteKind::Mqtt,
        "redirect" => RouteKind::Redirect,
        "worker" => RouteKind::Worker,
        _ => RouteKind::Upstream,
    }
}

fn kind_str(k: RouteKind) -> &'static str {
    match k {
        RouteKind::Upstream => "upstream",
        RouteKind::Floor => "floor",
        RouteKind::Media => "media",
        RouteKind::Mqtt => "mqtt",
        RouteKind::Redirect => "redirect",
        RouteKind::Worker => "worker",
    }
}

/// The routes for the routing table: without the 24-hour traffic sums, which only the
/// console's list shows (summing them every 10 s was most of the reload's work).
pub(crate) async fn routing_rows(db: &PgPool) -> Result<Vec<RouteRow>> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.hostname, r.path_prefix, p.slug AS project, r.kind, r.upstreams,
                r.redirect_to, r.worker, r.strip_prefix, r.rate_limit, r.enabled, r.note,
                r.created_at, r.updated_at,
                (r.project_id IS NULL OR EXISTS (
                    SELECT 1 FROM core.project_hostnames h
                     WHERE h.hostname = r.hostname AND h.project_id = r.project_id)) AS hostname_ok,
                0::bigint AS requests_24h, 0::bigint AS errors_24h
           FROM gateway.routes r
           LEFT JOIN core.projects p ON p.id = r.project_id",
    )
    .fetch_all(db)
    .await?)
}

/// What about the routes changes routing: when it's the same, the table needn't be rebuilt.
pub(crate) fn fingerprint(rows: &[RouteRow]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in rows {
        (
            r.id,
            &r.hostname,
            &r.path_prefix,
            &r.project,
            &r.kind,
            &r.upstreams,
        )
            .hash(&mut h);
        (
            &r.redirect_to,
            &r.worker,
            r.strip_prefix,
            r.rate_limit,
            r.enabled,
            r.hostname_ok,
            r.updated_at.unix_timestamp_nanos(),
        )
            .hash(&mut h);
    }
    h.finish()
}

pub(crate) async fn rows(db: &PgPool, tail: &str, id: Option<Uuid>) -> Result<Vec<RouteRow>> {
    let sql = format!("{SELECT}{tail}");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_all(db)
        .await?)
}

/// Why an enabled route can't serve, if it can't.
pub(crate) fn problem(state: &GatewayState, r: &RouteRow) -> Option<String> {
    let kind = kind_from(&r.kind);
    if !r.hostname_ok {
        return Some(format!(
            "{} is no longer one of {}'s hostnames",
            r.hostname,
            r.project.as_deref().unwrap_or("the project")
        ));
    }
    match kind {
        RouteKind::Media if state.media.is_none() => {
            Some("MediaMTX isn't configured (gateway.media_upstream)".into())
        }
        RouteKind::Worker if state.workers.is_none() => {
            Some("workers aren't running on this Floor".into())
        }
        RouteKind::Mqtt if state.config.mqtts.is_none() || state.config.mqtt_upstream.is_none() => {
            Some(
                "the MQTTS listener isn't configured (gateway.mqtts, gateway.mqtt_upstream)".into(),
            )
        }
        _ => None,
    }
}

/// A row as the table needs it, or `None` when it shouldn't serve.
pub(crate) fn to_route(state: &GatewayState, r: &RouteRow) -> Option<Route> {
    if !r.enabled || problem(state, r).is_some() {
        return None;
    }
    let upstreams = r
        .upstreams
        .iter()
        .filter_map(|u| Upstream::parse(u).ok())
        .collect();
    let mut route = Route::new(
        r.id,
        r.hostname.clone(),
        r.path_prefix.clone(),
        r.project.clone(),
        kind_from(&r.kind),
        upstreams,
        r.redirect_to.clone(),
        r.strip_prefix,
        r.rate_limit.map(|n| n as u32),
    );
    route.worker = r.worker.clone();
    Some(route)
}

fn to_api(state: &GatewayState, r: RouteRow) -> GatewayRoute {
    let problem = if r.enabled { problem(state, &r) } else { None };
    let healthy = r
        .upstreams
        .iter()
        .filter(|u| state.is_healthy(u))
        .cloned()
        .collect();
    GatewayRoute {
        id: r.id,
        kind: kind_from(&r.kind),
        hostname: r.hostname,
        path_prefix: r.path_prefix,
        project: r.project,
        upstreams: r.upstreams,
        redirect_to: r.redirect_to,
        worker: r.worker,
        strip_prefix: r.strip_prefix,
        rate_limit: r.rate_limit,
        enabled: r.enabled,
        note: r.note,
        problem,
        healthy,
        created_at: r.created_at,
        updated_at: r.updated_at,
        requests_24h: r.requests_24h,
        errors_24h: r.errors_24h,
    }
}

pub async fn list(state: &GatewayState, project: Option<&str>) -> Result<Vec<GatewayRoute>> {
    let rows = rows(
        &state.db,
        "WHERE ($1::uuid IS NULL OR true) ORDER BY r.hostname, r.path_prefix",
        None,
    )
    .await?;
    Ok(rows
        .into_iter()
        .filter(|r| project.is_none_or(|p| r.project.as_deref() == Some(p)))
        .map(|r| to_api(state, r))
        .collect())
}

pub async fn get(state: &GatewayState, id: Uuid) -> Result<GatewayRoute> {
    rows(&state.db, "WHERE r.id = $1", Some(id))
        .await?
        .into_iter()
        .next()
        .map(|r| to_api(state, r))
        .ok_or_else(|| Error::not_found("no such route"))
}

/// `/`, `/api`, `/api/`: starts with a slash, no query, no `//`, no `..`.
fn path_prefix(raw: &str) -> Result<String> {
    let p = raw.trim();
    let ok = p.starts_with('/')
        && p.len() <= 200
        && !p.contains("//")
        && !p.split('/').any(|s| s == ".." || s == ".")
        && p.bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'?' | b'#' | b'%' | b'*'));
    if !ok {
        return Err(Error::invalid(format!(
            "path prefix {raw:?} must look like / or /api (no query, wildcards or ..)"
        )));
    }
    Ok(p.to_owned())
}

fn check_upstreams(list: &[String]) -> Result<Vec<String>> {
    if list.len() > MAX_UPSTREAMS {
        return Err(Error::invalid(format!(
            "at most {MAX_UPSTREAMS} upstreams per route"
        )));
    }
    let out: Vec<String> = list
        .iter()
        .map(|u| u.trim().trim_end_matches('/').to_owned())
        .collect();
    for u in &out {
        Upstream::parse(u).map_err(Error::invalid)?;
    }
    Ok(out)
}

fn check_redirect(to: &str) -> Result<String> {
    let to = to.trim().to_owned();
    let uri: http::Uri = to
        .parse()
        .map_err(|_| Error::invalid(format!("{to:?} is not a URL")))?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.host().is_none() {
        return Err(Error::invalid(
            "redirect_to must be an absolute http:// or https:// URL",
        ));
    }
    Ok(to)
}

fn check_rate_limit(n: i32) -> Result<()> {
    if !(1..=MAX_RATE_LIMIT).contains(&n) {
        return Err(Error::invalid(format!(
            "rate_limit is requests per minute, 1 to {MAX_RATE_LIMIT}"
        )));
    }
    Ok(())
}

/// What each kind needs: upstream servers for `upstream`, a target for `redirect`, nothing else.
fn check_kind(
    kind: RouteKind,
    upstreams: &[String],
    redirect_to: Option<&str>,
    worker: Option<&str>,
    prefix: &str,
) -> Result<()> {
    match (kind, worker) {
        (RouteKind::Worker, None) => {
            return Err(Error::invalid(
                "a worker route needs worker (the worker's name)",
            ));
        }
        (RouteKind::Worker, Some(w)) => check_worker_name(w)?,
        (_, Some(_)) => return Err(Error::invalid("only worker routes take a worker")),
        _ => {}
    }
    match kind {
        RouteKind::Upstream if upstreams.is_empty() => Err(Error::invalid(
            "an upstream route needs at least one upstream URL",
        )),
        RouteKind::Redirect if redirect_to.is_none() => {
            Err(Error::invalid("a redirect route needs redirect_to"))
        }
        RouteKind::Mqtt if prefix != "/" => Err(Error::invalid(
            "an MQTT route covers the whole hostname; leave the path prefix as /",
        )),
        RouteKind::Floor
        | RouteKind::Media
        | RouteKind::Mqtt
        | RouteKind::Redirect
        | RouteKind::Worker
            if !upstreams.is_empty() =>
        {
            Err(Error::invalid(format!(
                "a {} route takes no upstreams",
                kind_str(kind)
            )))
        }
        _ => Ok(()),
    }
}

/// Worker names: lowercase letters, digits and dashes, starting with a letter.
fn check_worker_name(name: &str) -> Result<()> {
    let ok = name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!("{name:?} is not a worker name")))
    }
}

pub async fn create(state: &GatewayState, input: CreateRoute) -> Result<GatewayRoute> {
    let hostname = input
        .hostname
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    validate::hostname(&hostname)?;
    let prefix = path_prefix(&input.path_prefix)?;
    let upstreams = check_upstreams(&input.upstreams)?;
    let redirect_to = input
        .redirect_to
        .as_deref()
        .map(check_redirect)
        .transpose()?;
    let worker = input.worker.as_deref().map(str::trim);
    check_kind(
        input.kind,
        &upstreams,
        redirect_to.as_deref(),
        worker,
        &prefix,
    )?;
    if let Some(n) = input.rate_limit {
        check_rate_limit(n)?;
    }
    let owner: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT p.id, p.slug FROM core.project_hostnames h
           JOIN core.projects p ON p.id = h.project_id WHERE h.hostname = $1",
    )
    .bind(&hostname)
    .fetch_optional(&state.db)
    .await?;
    let project_id = match (&input.project, owner) {
        (Some(slug), Some((id, owner))) if *slug == owner => Some(id),
        (Some(slug), Some((_, owner))) => {
            return Err(Error::invalid(format!(
                "{hostname} belongs to {owner}, not {slug}"
            )));
        }
        (Some(slug), None) => {
            return Err(Error::invalid(format!(
                "{hostname} isn't one of {slug}'s hostnames; add it to the project first"
            )));
        }
        (None, Some((_, owner))) => {
            return Err(Error::invalid(format!(
                "{hostname} belongs to {owner}; create the route for that project"
            )));
        }
        (None, None) => None,
    };
    if input.kind == RouteKind::Worker && project_id.is_none() {
        return Err(Error::invalid(
            "a worker route needs one of the project's hostnames and the project",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO gateway.routes
             (id, hostname, path_prefix, project_id, kind, upstreams, redirect_to, strip_prefix,
              rate_limit, note, worker)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(&hostname)
    .bind(&prefix)
    .bind(project_id)
    .bind(kind_str(input.kind))
    .bind(&upstreams)
    .bind(&redirect_to)
    .bind(input.strip_prefix)
    .bind(input.rate_limit)
    .bind(input.note.trim())
    .bind(worker)
    .execute(&state.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict(format!("{hostname}{prefix} already has a route"))
        }
        _ => e.into(),
    })?;
    state.reload_or_log().await;
    get(state, id).await
}

pub async fn update(state: &GatewayState, id: Uuid, input: UpdateRoute) -> Result<GatewayRoute> {
    let current = get(state, id).await?;
    let upstreams = match &input.upstreams {
        Some(list) => check_upstreams(list)?,
        None => current.upstreams.clone(),
    };
    let redirect_to = match input.redirect_to.as_deref() {
        Some(to) => Some(check_redirect(to)?),
        None => current.redirect_to.clone(),
    };
    let worker = match input.worker.as_deref() {
        Some(w) => Some(w.trim().to_owned()),
        None => current.worker.clone(),
    };
    check_kind(
        current.kind,
        &upstreams,
        redirect_to.as_deref(),
        worker.as_deref(),
        &current.path_prefix,
    )?;
    let rate_limit = match input.rate_limit {
        Some(0) => None,
        Some(n) => {
            check_rate_limit(n)?;
            Some(n)
        }
        None => current.rate_limit,
    };
    sqlx::query(
        "UPDATE gateway.routes
            SET upstreams = $2, redirect_to = $3, strip_prefix = $4, rate_limit = $5,
                enabled = $6, note = $7, worker = $8, updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(&upstreams)
    .bind(&redirect_to)
    .bind(input.strip_prefix.unwrap_or(current.strip_prefix))
    .bind(rate_limit)
    .bind(input.enabled.unwrap_or(current.enabled))
    .bind(
        input
            .note
            .as_deref()
            .map(str::trim)
            .unwrap_or(&current.note),
    )
    .bind(&worker)
    .execute(&state.db)
    .await?;
    state.reload_or_log().await;
    get(state, id).await
}

pub async fn delete(state: &GatewayState, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM gateway.routes WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such route"));
    }
    state.reload_or_log().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_prefixes() {
        assert_eq!(path_prefix("/").unwrap(), "/");
        assert_eq!(path_prefix(" /api ").unwrap(), "/api");
        for bad in ["api", "/a//b", "/a/../b", "/a?x", "/a b", "/*"] {
            assert!(path_prefix(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn kinds_need_their_parts() {
        let up = vec!["http://10.0.0.1:3000".to_owned()];
        assert!(check_kind(RouteKind::Upstream, &[], None, None, "/").is_err());
        assert!(check_kind(RouteKind::Upstream, &up, None, None, "/").is_ok());
        assert!(check_kind(RouteKind::Floor, &up, None, None, "/").is_err());
        assert!(check_kind(RouteKind::Redirect, &[], None, None, "/").is_err());
        assert!(check_kind(RouteKind::Redirect, &[], Some("https://x.io"), None, "/").is_ok());
        assert!(check_kind(RouteKind::Mqtt, &[], None, None, "/x").is_err());
        assert!(check_kind(RouteKind::Worker, &[], None, None, "/").is_err());
        assert!(check_kind(RouteKind::Worker, &[], None, Some("hello"), "/").is_ok());
        assert!(check_kind(RouteKind::Worker, &[], None, Some("Hello!"), "/").is_err());
        assert!(check_kind(RouteKind::Floor, &[], None, Some("hello"), "/").is_err());
        assert!(check_redirect("/relative").is_err());
        assert!(check_upstreams(&["http://10.0.0.1:3000/".into()]).unwrap()[0] == up[0]);
    }
}
