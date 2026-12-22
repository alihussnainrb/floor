//! Floor's MCP server, at `/mcp` (Streamable HTTP), for Claude Code, Codex and other agents.
//!
//! Every tool is a call to Floor's own `/v1` API, made in-process with the caller's token. So
//! an agent can do exactly what its operator can, a read-only token stays read-only, and every
//! change lands in the audit log under the operator's name, like a change from the console.
//!
//! Callers sign in with a personal access token (`Authorization: Bearer flp_…`) or through
//! OAuth (the MCP client opens a browser; see `floor_identity::oauth`). A request without a
//! working token gets 401 with a pointer to the protected-resource metadata, which is how MCP
//! clients find the sign-in.

pub mod assistant;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use floor_identity::IdentityState;
use floor_identity::auth::{self, Access};
use http_body_util::BodyExt;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use tower::ServiceExt;

/// The most of an API answer handed to the model; longer answers are cut (and say so).
const MAX_ANSWER: usize = 100_000;

const INSTRUCTIONS: &str = "Floor is a platform for connected products: projects (one per product) with their \
databases, caches, queues, deployments, devices, cameras, releases and messages. \
Start with list_projects. Read tools are safe to call; call_api with a method other than GET \
changes things exactly like the console would, and is recorded in Floor's audit log under your \
operator's name. Prefer the specific tools; use call_api for anything else in Floor's /v1 API \
(the console's network calls show the shape).";

/// The MCP service for `/mcp`, with its own sign-in check in front.
pub fn router(identity: IdentityState, api: Router, allowed_hosts: Vec<String>) -> Router {
    let api = Arc::new(api);
    let db = identity.db.clone();
    let mut config = StreamableHttpServerConfig::default();
    if !allowed_hosts.is_empty() {
        config = config.with_allowed_hosts(allowed_hosts);
    }
    let service = StreamableHttpService::new(
        move || Ok(FloorMcp::new(api.clone(), db.clone())),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(identity, signed_in))
}

/// Only an operator (or their token) may talk to the MCP server at all. Unsigned requests learn
/// where to sign in (RFC 9728).
async fn signed_in(State(identity): State<IdentityState>, req: Request, next: Next) -> Response {
    // The session's own requests (GET for the event stream, DELETE to end it) only read.
    // Any token may connect: each tool calls Floor's API with it, which checks its reach.
    match auth::operator(
        &identity,
        auth::bearer(&req),
        Access::Read,
        auth::Reach::Any,
    )
    .await
    {
        Ok(_) => next.run(req).await,
        Err(floor_core_error) => {
            let status = floor_core_error.into_response().status();
            if status == StatusCode::UNAUTHORIZED {
                let metadata = format!(
                    "{}/.well-known/oauth-protected-resource/mcp",
                    identity.issuer.trim_end_matches('/')
                );
                let mut res = (
                    StatusCode::UNAUTHORIZED,
                    "Sign in to Floor: an operator's access token (flp_…) or OAuth.",
                )
                    .into_response();
                if let Ok(v) =
                    HeaderValue::from_str(&format!("Bearer resource_metadata=\"{metadata}\""))
                {
                    res.headers_mut().insert(WWW_AUTHENTICATE, v);
                }
                res
            } else {
                (
                    status,
                    "This account or token can't use Floor's MCP server.",
                )
                    .into_response()
            }
        }
    }
}

#[derive(Clone)]
pub struct FloorMcp {
    api: Arc<Router>,
    db: sqlx::PgPool,
}

// --- tool parameters -------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectParam {
    /// The project's slug, e.g. `sl`.
    pub project: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeploymentsParam {
    /// Only this project's deployments.
    pub project: Option<String>,
    /// How many, newest first (default 25).
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeploymentParam {
    pub project: String,
    /// The deployment's id.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DevicesParam {
    pub project: Option<String>,
    /// pending, active or revoked.
    pub status: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchDocsParam {
    /// Words to look for, e.g. "cron schedule" or "upload a file".
    pub query: String,
    /// How many pages (default 8, at most 20).
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadDocParam {
    /// The page's path, as search_docs gives it: e.g. "build/triggers" or "reference/cx".
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IdParam {
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LogsParam {
    /// Words and `field:value` terms, all of which must match, e.g. `timeout source:postgres`;
    /// `-term` leaves lines out.
    pub query: Option<String>,
    /// Comma-separated levels: error, warn, info, debug.
    pub levels: Option<String>,
    /// How far back, in minutes (default 60).
    pub minutes: Option<u32>,
    pub limit: Option<u32>,
    /// Only this project's lines (a customer must name one of their team's projects).
    pub project: Option<String>,
}

/// `/v1/admin/logs` with the query, or one project's logs.
pub(crate) fn logs_path(p: LogsParam) -> String {
    let q = qs(&[
        ("query", p.query),
        ("levels", p.levels),
        ("minutes", Some(p.minutes.unwrap_or(60).to_string())),
        ("limit", Some(p.limit.unwrap_or(200).to_string())),
    ]);
    match p.project {
        Some(slug) => format!("/v1/projects/{}/logs{q}", enc(&slug)),
        None => format!("/v1/admin/logs{q}"),
    }
}

/// Deployments, all or one project's (the project route works for customers too).
pub(crate) fn deployments_path(p: DeploymentsParam) -> String {
    let limit = qs(&[("limit", Some(p.limit.unwrap_or(25).to_string()))]);
    match p.project {
        Some(slug) => format!("/v1/projects/{}/deployments{limit}", enc(&slug)),
        None => format!("/v1/admin/deployments{limit}"),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MetricsParam {
    /// A PromQL query, e.g. `sum(rate(floor_http_requests_total[5m])) by (status)`.
    pub query: String,
    /// Over the last this many minutes; leave out for the current value.
    pub minutes: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AuditParam {
    /// Text to look for in the path or details.
    pub q: Option<String>,
    pub project: Option<String>,
    /// Who: an operator's email, `admin token`, `service …`, `github …`.
    pub actor: Option<String>,
    /// From when, RFC 3339 (e.g. `2026-11-01T00:00:00Z`); default 30 days ago.
    pub since: Option<String>,
    /// Until when, RFC 3339; default now.
    pub until: Option<String>,
    /// `ok` or `refused` (status 400 and up); default both.
    pub result: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApiCall {
    /// GET, POST, PUT, PATCH or DELETE.
    pub method: String,
    /// A path under /v1, with any query string, e.g. `/v1/projects/sl/kv?prefix=a`.
    pub path: String,
    /// The JSON body, for POST, PUT and PATCH.
    pub body: Option<Value>,
}

fn qs(pairs: &[(&str, Option<String>)]) -> String {
    let parts: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", enc(v))))
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

/// Percent-encoding for a path segment or query value.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What Floor's API answered a call made in-process.
pub(crate) struct Answer {
    pub ok: bool,
    /// The API's status code.
    pub status: u16,
    /// The body (JSON pretty-printed), cut at the limit; `Floor answered …` when it failed.
    pub text: String,
}

/// Call Floor's API in-process with the caller's own token and address (from `headers`), so
/// the API checks and records them as usual. `agent` is the user agent the audit log shows.
pub(crate) async fn forward(
    api: &Router,
    headers: &http::HeaderMap,
    agent: &str,
    method: Method,
    path: &str,
    body: Option<&Value>,
    max: usize,
) -> Result<Answer, String> {
    let mut req = Request::builder().method(method).uri(path);
    for name in [
        AUTHORIZATION.as_str(),
        "x-real-ip",
        "x-forwarded-for",
        "x-request-id",
    ] {
        if let Some(v) = headers.get(name) {
            req = req.header(name, v);
        }
    }
    req = req.header(USER_AGENT, agent);
    let req = match body {
        Some(b) => req
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .map_err(|e| format!("bad request: {e}"))?;
    let res = api
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {});
    let status = res.status();
    let bytes = res
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let mut text = match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
        Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    if text.len() > max {
        let mut cut = max;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… (cut: ask for less, e.g. with a limit)");
    }
    if status.is_success() {
        if text.is_empty() {
            text = format!("Done ({status}).");
        }
        Ok(Answer {
            ok: true,
            status: status.as_u16(),
            text,
        })
    } else {
        Ok(Answer {
            ok: false,
            status: status.as_u16(),
            text: format!("Floor answered {status}: {text}"),
        })
    }
}

// --- tools -----------------------------------------------------------------------------------

#[tool_router]
impl FloorMcp {
    pub fn new(api: Arc<Router>, db: sqlx::PgPool) -> Self {
        Self { api, db }
    }

    /// Call Floor's API as the MCP caller.
    async fn call(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<CallToolResult, ErrorData> {
        let agent = parts
            .headers
            .get(USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("unknown");
        let method_name = method.clone();
        let answer = forward(
            &self.api,
            &parts.headers,
            &format!("floor-mcp ({agent})"),
            method,
            path,
            body,
            MAX_ANSWER,
        )
        .await
        .map_err(|e| ErrorData::invalid_params(e, None))?;
        // What an AI tool that signed in did, for its page under AI tools.
        if let Some(secret) = auth::bearer_of(&parts.headers) {
            floor_identity::ai_tools::record_call(
                &self.db,
                secret,
                tool,
                method_name.as_str(),
                path,
                answer.status,
            )
            .await;
        }
        Ok(if answer.ok {
            CallToolResult::success(vec![ContentBlock::text(answer.text)])
        } else {
            CallToolResult::error(vec![ContentBlock::text(answer.text)])
        })
    }

    #[tool(
        description = "Search Floor's docs (guides and the floor crate's reference): pages that match, with a snippet. Read one with read_doc.",
        annotations(read_only_hint = true)
    )]
    async fn search_docs(
        &self,
        Parameters(p): Parameters<SearchDocsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let hits = floor_docs::search(&p.query, p.limit.unwrap_or(8).clamp(1, 20) as usize);
        let text = serde_json::to_string_pretty(&hits).unwrap_or_else(|_| "[]".into());
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
    }

    #[tool(
        description = "One page of Floor's docs as Markdown, by its path from search_docs (\"index\" for the home page).",
        annotations(read_only_hint = true)
    )]
    async fn read_doc(
        &self,
        Parameters(p): Parameters<ReadDocParam>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(match floor_docs::page_markdown(&p.path) {
            Some(md) => CallToolResult::success(vec![ContentBlock::text(md)]),
            None => CallToolResult::error(vec![ContentBlock::text(format!(
                "no docs page {:?}: search_docs gives the paths, and every page is at {}",
                p.path,
                floor_docs::FLOOR_DOCS
            ))]),
        })
    }

    #[tool(
        description = "Who you are signed in as, and what you may do.",
        annotations(read_only_hint = true)
    )]
    async fn whoami(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call("whoami", &parts, Method::GET, "/v1/auth/me", None)
            .await
    }

    #[tool(
        description = "Every project on this Floor (one per product): slug, name, hostnames.",
        annotations(read_only_hint = true)
    )]
    async fn list_projects(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call("list_projects", &parts, Method::GET, "/v1/projects", None)
            .await
    }

    #[tool(
        description = "One project's details.",
        annotations(read_only_hint = true)
    )]
    async fn get_project(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!("/v1/projects/{}", enc(&p.project));
        self.call("get_project", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "Recent deployments (sites and apps; production and previews), newest first.",
        annotations(read_only_hint = true)
    )]
    async fn list_deployments(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeploymentsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = deployments_path(p);
        self.call("list_deployments", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "One deployment with its events and build log: why it failed, what it serves.",
        annotations(read_only_hint = true)
    )]
    async fn get_deployment(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeploymentParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!(
            "/v1/projects/{}/deployments/{}",
            enc(&p.project),
            enc(&p.id)
        );
        self.call("get_deployment", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "Search the server's logs (the system journal): floord's, the daemons' and the apps'.",
        annotations(read_only_hint = true)
    )]
    async fn search_logs(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<LogsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = logs_path(p);
        self.call("search_logs", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "Run a PromQL query against Floor's metrics (current value, or a range).",
        annotations(read_only_hint = true)
    )]
    async fn query_metrics(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<MetricsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = match p.minutes {
            Some(m) => format!(
                "/v1/admin/metrics/query_range{}",
                qs(&[("query", Some(p.query)), ("minutes", Some(m.to_string()))])
            ),
            None => format!("/v1/admin/metrics/query{}", qs(&[("query", Some(p.query))])),
        };
        self.call("query_metrics", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "Alerts firing now and recently, and the alert rules.",
        annotations(read_only_hint = true)
    )]
    async fn alerts(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call("alerts", &parts, Method::GET, "/v1/admin/alerts", None)
            .await
    }

    #[tool(
        description = "The audit log: who changed what, through the console, CLI, API or MCP, \
                       and package publishes. Newest first; the last 30 days unless `since` says.",
        annotations(read_only_hint = true)
    )]
    async fn audit_log(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<AuditParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let since = p.since.or_else(|| {
            (time::OffsetDateTime::now_utc() - time::Duration::days(30))
                .format(&time::format_description::well_known::Rfc3339)
                .ok()
        });
        let path = format!(
            "/v1/admin/audit{}",
            qs(&[
                ("q", p.q),
                ("project", p.project),
                ("actor", p.actor),
                ("since", since),
                ("until", p.until),
                ("result", p.result),
                ("limit", Some(p.limit.unwrap_or(50).to_string())),
            ])
        );
        self.call("audit_log", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "Firmware and model releases, with their rollouts.",
        annotations(read_only_hint = true)
    )]
    async fn list_releases(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(
            "list_releases",
            &parts,
            Method::GET,
            "/v1/admin/releases",
            None,
        )
        .await
    }

    #[tool(
        description = "Job queues: waiting, running, failed and dead jobs per queue.",
        annotations(read_only_hint = true)
    )]
    async fn queues(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call("queues", &parts, Method::GET, "/v1/admin/queues", None)
            .await
    }

    #[tool(
        description = "Call any Floor API endpoint under /v1. GET only reads; other methods change \
                       Floor (as the console would) and are audited. A read-only token can only GET.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn call_api(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ApiCall>,
    ) -> Result<CallToolResult, ErrorData> {
        let method = match p.method.to_ascii_uppercase().as_str() {
            "GET" => Method::GET,
            "POST" => Method::POST,
            "PUT" => Method::PUT,
            "PATCH" => Method::PATCH,
            "DELETE" => Method::DELETE,
            other => {
                return Err(ErrorData::invalid_params(
                    format!("method is GET, POST, PUT, PATCH or DELETE, not {other}"),
                    None,
                ));
            }
        };
        if !p.path.starts_with("/v1/") || p.path.contains("..") || p.path.contains('#') {
            return Err(ErrorData::invalid_params(
                "path is a Floor API path under /v1/, e.g. /v1/projects",
                None,
            ));
        }
        self.call("call_api", &parts, method, &p.path, p.body.as_ref())
            .await
    }
}

#[tool_handler]
impl ServerHandler for FloorMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("floor", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
