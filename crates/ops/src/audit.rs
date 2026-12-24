//! The audit log: every request that changes something (not reads), who made it, from where,
//! and whether it worked. Recorded by a layer around the whole API; request bodies are never
//! stored, since they hold passwords and secrets.

use std::time::Duration;

use axum::body::Body;
use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::Response;
use floor::api::AuditEvent;
use floor_core::{AuditNote, Result};
use floor_identity::Principal;
use http_body_util::BodyExt;
use sqlx::PgPool;

/// Errors bodies longer than this aren't read for their message.
const MAX_ERROR_BODY: usize = 16 * 1024;
const KEEP_DAYS: i32 = 730;

/// Routes that change nothing worth auditing, or would flood the log: lease renewals every
/// 30 s, calls into workers and models, sends (they have their own message log).
fn skip(route: &str) -> bool {
    route.ends_with("/renew")
        || route.contains("/invoke")
        || route.ends_with("/ai/chat")
        || route.ends_with("/messages")
        || route.ends_with("/auth/refresh")
        || route.starts_with("/v1/devices/token")
        || route.contains("/kv/")
        // Workers' and products' data plane: thousands a minute, logged elsewhere.
        // A worker finishing its job; an operator's retry is still audited.
        || route.ends_with("/jobs/{id}/complete")
        || route.ends_with("/jobs/{id}/fail")
        || route.ends_with("/jobs/{id}/extend")
        || route.ends_with("/queues/{queue}/jobs")
        || route.ends_with("/queues/{queue}/claim")
        // Signing uploads and downloads; deleting an object is still audited.
        || route.ends_with("/blobs/upload-url")
        || route.ends_with("/blobs/download-url")
        || route.contains("/blobs/multipart")
        || route.ends_with("/realtime/publish")
        // What functions in somebody's `floor dev` ask of Floor, as deployed ones do.
        || route.starts_with("/v1/functions/dev/")
        // Meta's WhatsApp deliveries: one per message and status, kept in the message log.
        || route.starts_with("/v1/whatsapp/webhook/")
        // Reads that take a body: checking a definition, asking about telemetry, replaying a rule.
        || route.ends_with("/device-types/{kind}/check")
        || route.ends_with("/telemetry/query")
        || route.ends_with("/rules/check")
        || route.ends_with("/rules/test")
        // Products' code exchanges and refreshes; sign-ins are audited where they happen.
        || route == "/oauth/token"
        || route == "/oauth/userinfo"
}

/// GETs that hand out credentials or start something: audited like changes.
fn sensitive_get(path: &str) -> bool {
    path.ends_with("/database/connection")
        || path.ends_with("/cache/connection")
        || path.ends_with("/build-env")
        || path.ends_with("/link")
}

/// Audit rows being written at most; past it a row is dropped (and counted) rather than
/// piling up tasks when the database is slow.
static WRITING: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(256)));

/// Verbs that end a route without an item, e.g. `POST /v1/auth/login`.
const VERBS: &[&str] = &[
    "login",
    "logout",
    "run",
    "test",
    "check",
    "retry",
    "redeliver",
    "redeliver-failed",
    "verify",
    "advance",
    "pause",
    "resume",
    "abort",
    "reconnect",
    "relink",
    "activate",
    "approve",
    "revoke",
    "secret",
    "acknowledge",
    "silence",
];

/// The admin panel's own accounts and their sign-in: `admin.superusers.create`. The rest of
/// `/v1/admin` is named by what it changes: `users.update`.
const ADMINS_OWN: &[&str] = &[
    "sign-in",
    "sign-out",
    "links",
    "mfa",
    "superusers",
    "tokens",
];

/// `releases.rollout.pause` from `POST /v1/projects/{slug}/releases/{id}/rollout/pause`.
pub fn action(method: &Method, route: &str) -> String {
    let mut all: Vec<&str> = route
        .trim_start_matches("/v1")
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if let ["admin", next, ..] = all[..]
        && !ADMINS_OWN.contains(&next)
    {
        all.remove(0);
    }
    // `projects/{slug}` only scopes the route; `POST /v1/projects` is still projects.create.
    let segs: Vec<&str> = all
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            **s != "{slug}" && !(**s == "projects" && all.get(i + 1) == Some(&"{slug}"))
        })
        .map(|(_, s)| *s)
        .collect();
    let has_item = segs.iter().any(|s| s.starts_with('{'));
    let words: Vec<&str> = segs
        .iter()
        .copied()
        .filter(|s| !s.starts_with('{'))
        .collect();
    let last_is_param = segs.last().is_some_and(|s| s.starts_with('{'));
    let last = words.last().copied().unwrap_or_default();
    let mut name = if words.is_empty() && all.first() == Some(&"projects") {
        "projects".to_owned()
    } else {
        words.join(".")
    };
    let verb = match *method {
        Method::DELETE => Some("delete"),
        Method::PUT => Some("set"),
        Method::PATCH => Some("update"),
        Method::POST if last_is_param => Some("update"),
        Method::POST if !has_item && !VERBS.contains(&last) => Some("create"),
        _ => None,
    };
    if let Some(v) = verb {
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(v);
    }
    name
}

fn client(headers: &HeaderMap) -> String {
    let ua = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if ua.starts_with("floor-cli/") {
        "cli".into()
    } else if ua.contains("Mozilla/") {
        "console".into()
    } else if ua.is_empty() {
        "api".into()
    } else {
        ua.chars().take(80).collect()
    }
}

/// The client's address as Floor's gateway saw it: `X-Real-IP`, which the gateway sets itself
/// (replacing any the client sent), or else the last `X-Forwarded-For` entry, the one the
/// nearest proxy added. The first entry is whatever the client chose to write.
fn ip(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit(',').next())
        })
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Route parameters that carry a secret (one-time links): never stored.
const SECRET_PARAMS: &[&str] = &["{token}", "{code}", "{secret}"];

/// The route's parameters, except the project, from the concrete path.
fn target(route: &str, path: &str) -> (Option<String>, String) {
    let mut project = None;
    let mut parts = Vec::new();
    // Matched from the end: inside a nested router the path has lost its `/v1`.
    let pairs: Vec<(&str, &str)> = route.rsplit('/').zip(path.rsplit('/')).collect();
    for (r, p) in pairs.into_iter().rev() {
        if r == "{slug}" {
            project = Some(floor_core::net::percent_decode(p));
        } else if SECRET_PARAMS.contains(&r) {
            parts.push("…".to_owned());
        } else if r.starts_with('{') {
            parts.push(floor_core::net::percent_decode(p));
        }
    }
    (project, parts.join(" · "))
}

/// The layer: wraps the whole API, reads the caller from the response (auth puts it there).
pub async fn record(State(db): State<PgPool>, req: Request, next: Next) -> Response {
    audit(db, req, next, true).await
}

/// The same layer for routers at the root, outside `/v1` (the package registries): their
/// routes are recorded as they are.
pub async fn record_root(State(db): State<PgPool>, req: Request, next: Next) -> Response {
    audit(db, req, next, false).await
}

async fn audit(db: PgPool, req: Request, next: Next, under_v1: bool) -> Response {
    let method = req.method().clone();
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS)
        && !(method == Method::GET && sensitive_get(req.uri().path()))
    {
        return next.run(req).await;
    }
    let Some(route) = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
    else {
        return next.run(req).await;
    };
    // Mounted under /v1, the matched path may or may not carry the prefix.
    let route = if !under_v1 || route.starts_with("/v1") {
        route
    } else {
        format!("/v1{route}")
    };
    if skip(&route) {
        return next.run(req).await;
    }
    let path = req.uri().path().to_owned();
    let headers = req.headers().clone();
    let res = next.run(req).await;

    let status = res.status().as_u16();
    let note = res
        .extensions()
        .get::<AuditNote>()
        .cloned()
        .unwrap_or_default();
    let actor = match (note.actor, res.extensions().get::<Principal>()) {
        (Some(a), _) => a,
        (None, Some(p)) => p.actor(),
        (None, None) if route.starts_with("/v1/devices/") => "device".into(),
        (None, None) if route == "/v1/github/webhook" => "github".into(),
        (None, None) => "unknown".into(),
    };
    let (res, error) = if status >= 400 {
        error_message(res).await
    } else {
        (res, None)
    };
    let (project, target) = target(&route, &path);
    let row = AuditRow {
        actor,
        action: note.action.unwrap_or_else(|| action(&method, &route)),
        method: method.to_string(),
        route,
        target: note.target.unwrap_or(target),
        project: note.project.or(project),
        client: client(&headers),
        ip: ip(&headers),
        status: i32::from(status),
        error,
        request_id: headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    // Written in the background so a slow insert never delays the answer; bounded, so a
    // flood can't pile up tasks.
    let Ok(slot) = WRITING.clone().try_acquire_owned() else {
        metrics::counter!("floor_audit_dropped_total").increment(1);
        return res;
    };
    tokio::spawn(async move {
        let _slot = slot;
        if let Err(e) = insert(&db, &row).await {
            tracing::warn!(error = %e, action = %row.action, "writing the audit log failed");
        }
    });
    res
}

/// Take the error's message out of the JSON body, and put the body back.
async fn error_message(res: Response) -> (Response, Option<String>) {
    let (parts, body) = res.into_parts();
    let Ok(collected) = http_body_util::Limited::new(body, MAX_ERROR_BODY)
        .collect()
        .await
    else {
        return (Response::from_parts(parts, Body::empty()), None);
    };
    let bytes = collected.to_bytes();
    let message = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .or_else(|| {
            let s = String::from_utf8_lossy(&bytes).trim().to_owned();
            (!s.is_empty()).then(|| s.chars().take(300).collect())
        });
    (Response::from_parts(parts, Body::from(bytes)), message)
}

struct AuditRow {
    actor: String,
    action: String,
    method: String,
    route: String,
    target: String,
    project: Option<String>,
    client: String,
    ip: Option<String>,
    status: i32,
    error: Option<String>,
    request_id: Option<String>,
}

async fn insert(db: &PgPool, r: &AuditRow) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ops.audit
            (actor, action, method, route, target, project, client, ip, status, error, request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(&r.actor)
    .bind(&r.action)
    .bind(&r.method)
    .bind(&r.route)
    .bind(&r.target)
    .bind(&r.project)
    .bind(&r.client)
    .bind(&r.ip)
    .bind(r.status)
    .bind(&r.error)
    .bind(&r.request_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Record something floord did itself (an alert firing, a setting changed in code).
pub async fn system(db: &PgPool, actor: &str, action: &str, target: &str, project: Option<&str>) {
    let row = AuditRow {
        actor: actor.into(),
        action: action.into(),
        method: "-".into(),
        route: "-".into(),
        target: target.into(),
        project: project.map(str::to_owned),
        client: "floord".into(),
        ip: None,
        status: 200,
        error: None,
        request_id: None,
    };
    if let Err(e) = insert(db, &row).await {
        tracing::warn!(error = %e, "writing the audit log failed");
    }
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct AuditQuery {
    pub q: Option<String>,
    pub actor: Option<String>,
    pub project: Option<String>,
    /// Only refused (status >= 400) or only OK.
    pub result: Option<String>,
    /// RFC 3339; default 24 hours ago.
    pub since: Option<String>,
    pub until: Option<String>,
    /// Older than this id (paging).
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

type Row = (
    i64,
    time::OffsetDateTime,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    i32,
    Option<String>,
    Option<String>,
);

fn parse_time(s: Option<&str>) -> Result<Option<time::OffsetDateTime>> {
    s.filter(|s| !s.is_empty())
        .map(|s| {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
                .map_err(|_| floor_core::Error::invalid(format!("{s:?} isn't an RFC 3339 time")))
        })
        .transpose()
}

pub async fn list(db: &PgPool, q: &AuditQuery) -> Result<Vec<AuditEvent>> {
    let since = parse_time(q.since.as_deref())?
        .unwrap_or_else(|| time::OffsetDateTime::now_utc() - time::Duration::days(1));
    let until = parse_time(q.until.as_deref())?;
    let limit = q.limit.unwrap_or(200).clamp(1, 5000);
    let like =
        q.q.as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| format!("%{}%", s.trim().replace('%', "\\%").replace('_', "\\_")));
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, at, actor, action, method, route, target, project, client, ip, status, error,
                request_id
           FROM ops.audit
          WHERE at >= $1
            AND ($2::timestamptz IS NULL OR at < $2)
            AND ($3::text IS NULL OR actor = $3)
            AND ($4::text IS NULL OR project = $4)
            AND ($5::text IS NULL OR actor ILIKE $5 OR action ILIKE $5 OR target ILIKE $5
                 OR coalesce(error, '') ILIKE $5)
            AND ($6::text IS NULL OR ($6 = 'refused') = (status >= 400))
            AND ($7::bigint IS NULL OR id < $7)
          ORDER BY id DESC
          LIMIT $8",
    )
    .bind(since)
    .bind(until)
    .bind(q.actor.as_deref().filter(|s| !s.is_empty()))
    .bind(q.project.as_deref().filter(|s| !s.is_empty()))
    .bind(like)
    .bind(
        q.result
            .as_deref()
            .filter(|s| *s == "ok" || *s == "refused"),
    )
    .bind(q.before)
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| AuditEvent {
            id: r.0,
            at: r.1,
            actor: r.2,
            action: r.3,
            method: r.4,
            route: r.5,
            target: r.6,
            project: r.7,
            client: r.8,
            ip: r.9,
            status: r.10,
            error: r.11,
            request_id: r.12,
        })
        .collect())
}

/// Actors seen in the audit log, for the filter.
pub async fn actors(db: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT actor FROM ops.audit WHERE at > now() - interval '90 days'
          GROUP BY actor ORDER BY max(at) DESC LIMIT 200",
    )
    .fetch_all(db)
    .await?)
}

pub fn spawn_prune(db: PgPool) {
    tokio::spawn(async move {
        loop {
            let r =
                sqlx::query("DELETE FROM ops.audit WHERE at < now() - make_interval(days => $1)")
                    .bind(KEEP_DAYS)
                    .execute(&db)
                    .await;
            if let Err(e) = r {
                tracing::warn!(error = %e, "pruning the audit log failed");
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic here would come after the request was carried out: it would leave no audit row.
    #[test]
    fn a_percent_before_an_accent_is_kept() {
        let uri: axum::http::Uri = "/v1/projects/sl/secrets/%aé".parse().unwrap();
        let (project, item) = target("/v1/projects/{slug}/secrets/{name}", uri.path());
        assert_eq!(project.as_deref(), Some("sl"));
        assert_eq!(item, "%aé");
    }

    #[test]
    fn actions_read_like_the_route() {
        let a = |m: Method, r: &str| action(&m, r);
        assert_eq!(
            a(
                Method::POST,
                "/v1/projects/{slug}/releases/{id}/rollout/pause"
            ),
            "releases.rollout.pause"
        );
        assert_eq!(
            a(Method::POST, "/v1/projects/{slug}/releases"),
            "releases.create"
        );
        assert_eq!(
            a(Method::PUT, "/v1/projects/{slug}/workers/{name}"),
            "workers.set"
        );
        assert_eq!(
            a(Method::DELETE, "/v1/projects/{slug}/signing-keys/{name}"),
            "signing-keys.delete"
        );
        assert_eq!(a(Method::PATCH, "/v1/admin/users/{id}"), "users.update");
        assert_eq!(
            a(Method::POST, "/v1/admin/domains/routes"),
            "domains.routes.create"
        );
        assert_eq!(
            a(Method::PATCH, "/v1/admin/superusers/{id}"),
            "admin.superusers.update"
        );
        assert_eq!(a(Method::POST, "/v1/auth/login"), "auth.login");
        assert_eq!(a(Method::POST, "/v1/projects"), "projects.create");
        assert_eq!(a(Method::PATCH, "/v1/projects/{slug}"), "projects.update");
        assert_eq!(
            a(
                Method::POST,
                "/v1/projects/{slug}/workers/{name}/versions/{number}/activate"
            ),
            "workers.versions.activate"
        );
    }

    #[test]
    fn targets_never_keep_one_time_tokens() {
        let (_, t) = target("/v1/auth/links/{token}", "/v1/auth/links/flk_secret");
        assert_eq!(t, "…");
        assert!(!skip("/v1/admin/ai/limits/{slug}"));
        assert!(skip("/v1/projects/{slug}/ai/chat"));
    }

    #[test]
    fn the_data_plane_is_skipped_but_not_what_changes_it() {
        assert!(skip("/v1/projects/{slug}/blobs/upload-url"));
        assert!(skip("/v1/projects/{slug}/blobs/multipart/sign"));
        assert!(skip("/v1/projects/{slug}/jobs/{id}/complete"));
        assert!(!skip("/v1/projects/{slug}/blobs/objects/{*key}"));
        assert!(!skip("/v1/projects/{slug}/jobs/{id}/retry"));
        assert!(!skip("/v1/admin/blobs/scan"));
    }

    #[test]
    fn targets_leave_out_the_project() {
        let (p, t) = target(
            "/v1/projects/{slug}/workers/{name}/versions/{number}/activate",
            "/v1/projects/sl/workers/hello/versions/2/activate",
        );
        assert_eq!(p.as_deref(), Some("sl"));
        assert_eq!(t, "hello · 2");
    }
}
