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

mod answer;
mod api;
pub mod assistant;

use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use floor::api::{ConnectFile, ConnectPicture};
use floor_identity::IdentityState;
use floor_identity::ai_tools::ThroughMcp;
use floor_identity::auth::{self, Access, Principal};
use http_body_util::BodyExt;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CacheScope, CallToolResult, ContentBlock, Implementation, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use tower::ServiceExt;

/// The most of an API answer handed to the model; longer answers are cut (and say so).
const MAX_ANSWER: usize = 100_000;

/// The most projects one call goes through when it names none.
const MAX_PROJECTS: usize = 20;

/// Tools about all of Floor, offered only to its super users: the API refuses everyone else.
const FLOOR_WIDE: [&str; 3] = ["query_metrics", "audit_log", "backup_status"];

const INSTRUCTIONS: &str = "Floor is a platform for connected products: projects (one per product) with their \
databases, caches, queues, deployments, functions, devices, cameras, releases and messages. \
Start with list_projects: most tools take a project's slug, and read every project you can reach \
when you leave it out. Read tools are safe to call; call_api with a method other than GET \
changes things exactly like the console would, and is recorded in Floor's audit log under the \
name of the person who connected you. Prefer the specific tools. For anything else, list_api finds the endpoint in Floor's /v1 API and \
call_api calls it. database_tables and run_sql read a project's own database. get_functions says how a project's \
functions do: which are live, their events, the latest failures and what they printed. \
list_function_calls has every request, event and job they had in the last 24 hours, and get_function_call one of \
them with what it printed. \
search_docs says how something works and how to write code for Floor. list_roles says who may do what in a project, and list_domains where it answers and which DNS records its domains still need. On a Linux device that answers Floor Connect, \
device_logs and device_diagnostics read its system's logs and a health check. device_screenshot \
shows you its screen, and device_exec, device_read_file, device_write_file and the device_shell \
tools control it, once an owner of the team has turned on \"AI tools can control devices\" for the project; when they answer that it's \
off, tell the person rather than look for a way around. What you do on a device is real, and is \
recorded on its page in the console. If a tool answers that the token is read-only, \
the person can reconnect you with Look and change.";

/// The MCP service for `/mcp`, with its own sign-in check in front.
pub fn router(identity: IdentityState, api: Router, allowed_hosts: Vec<String>) -> Router {
    let api = Arc::new(api);
    let db = identity.db.clone();
    // Every request stands alone and is answered with plain JSON: the tools keep nothing between
    // calls, so a restart (every deploy is one) or a proxy that drops an idle stream disconnects
    // nobody. A session id from before is ignored.
    let mut config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true);
    if !allowed_hosts.is_empty() {
        config = config.with_allowed_hosts(allowed_hosts);
    }
    let service = StreamableHttpService::new(
        move || Ok(FloorMcp::new(api.clone(), db.clone())),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(identity, signed_in))
}

/// Only people who sign in to Floor (or their token) may talk to the MCP server at all. Unsigned requests learn
/// where to sign in (RFC 9728).
async fn signed_in(
    State(identity): State<IdentityState>,
    mut req: Request,
    next: Next,
) -> Response {
    // Any token may connect: each tool calls Floor's API with it, which checks its reach.
    match auth::operator(
        &identity,
        auth::bearer(&req),
        Access::Read,
        auth::Reach::Any,
    )
    .await
    {
        Ok(caller) => {
            // For the tools, which see the request: what to offer, and where to look.
            req.extensions_mut().insert(caller);
            next.run(req).await
        }
        Err(floor_core_error) => {
            let status = floor_core_error.into_response().status();
            if status == StatusCode::UNAUTHORIZED {
                let metadata = format!(
                    "{}/.well-known/oauth-protected-resource/mcp",
                    identity.issuer.trim_end_matches('/')
                );
                let mut res = (
                    StatusCode::UNAUTHORIZED,
                    "Sign in to Floor: your access token (flp_…) or OAuth.",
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
    /// Only this project's deployments, by its slug; left out, every project you can reach.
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
pub struct FunctionsParam {
    /// The project's slug.
    pub project: String,
    /// How many of the lines they printed, the newest (default 100, at most 1000; 0 for none).
    pub lines: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FunctionCallsParam {
    /// The project's slug.
    pub project: String,
    /// `request`, `mqtt`, `device`, `event`, `job` or `cron` (a schedule).
    pub kind: Option<String>,
    /// `failed` (5xx, no answer, and events tried again or dropped), `dropped`, `rejected` (4xx),
    /// `ok`, `running` or `left` (the caller went first).
    pub result: Option<String>,
    /// Only calls that waited for an instance to start.
    pub cold: Option<bool>,
    /// Part of a path, a handler's name, a device, or a call's id.
    pub search: Option<String>,
    /// How many, newest first (default 25, at most 100).
    pub limit: Option<u32>,
    /// The page after: what the answer before gave for it.
    pub before: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FunctionCallParam {
    /// The project's slug.
    pub project: String,
    /// The call's id, from list_function_calls.
    pub id: String,
}

fn functions_path(project: &str) -> String {
    format!("/v1/projects/{}/functions", enc(project))
}

fn domains_path(project: &str) -> String {
    format!("/v1/projects/{}/domains", enc(project))
}

/// A project's functions, with the newest `lines` of what they printed (100 when it's left out).
pub(crate) fn functions_answer(reply: &Reply, lines: Option<u32>, max: usize) -> Answer {
    let lines = lines.unwrap_or(100).min(1000) as usize;
    reply.read(max, |status| answer::functions(status, lines, max))
}

fn function_calls_path(p: &FunctionCallsParam) -> String {
    let mut path = format!(
        "{}/calls?limit={}",
        functions_path(&p.project),
        p.limit.unwrap_or(25).clamp(1, 100)
    );
    for (name, value) in [
        ("kind", &p.kind),
        ("result", &p.result),
        ("q", &p.search),
        ("before", &p.before),
    ] {
        if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
            let _ = write!(path, "&{name}={}", enc(v));
        }
    }
    if p.cold == Some(true) {
        path.push_str("&cold=true");
    }
    path
}

fn function_call_path(p: &FunctionCallParam) -> String {
    format!("{}/calls/{}", functions_path(&p.project), enc(&p.id))
}

/// A page of a project's calls, a line each.
pub(crate) fn function_calls_answer(read: &[Reply], max: usize) -> Answer {
    read[0].read(max, |page| answer::function_calls(&page, max))
}

/// What [`roles_answer`] reads: the project's roles, its Auth settings, and its organizations'
/// roles.
fn roles_paths(project: &str) -> [String; 3] {
    ["roles", "auth/settings", "auth/roles"]
        .map(|what| format!("/v1/projects/{}/{what}", enc(project)))
}

/// Who may do what in a project, from the answers to [`roles_paths`]. Organization roles are left
/// out while organizations are off: they'd mean nothing.
pub(crate) fn roles_answer(read: &[Reply], max: usize) -> Answer {
    if let Some(failed) = read.iter().find(|r| !r.status.is_success()) {
        return failed.answer(max);
    }
    let [project, settings, orgs] = read else {
        unreachable!("roles_paths has three")
    };
    let value = |r: &Reply| serde_json::from_slice::<Value>(&r.body).unwrap_or_default();
    let settings = &value(settings)["orgs"];
    let on = settings["on"] == true;
    let mut all = serde_json::json!({ "project_roles": value(project), "organizations": on });
    if on {
        all["permissions_from"] = match &settings["permissions_from"] {
            Value::Null => "console".into(),
            from => from.clone(),
        };
        all["organization_roles"] = value(orgs);
    }
    orgs.with_text(answer::json(&all, max))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OneProjectParam {
    /// The project's slug; left out, every project you can reach.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DevicesParam {
    /// The project's slug.
    pub project: String,
    /// Part of the name, hardware id, type, firmware version or a label (e.g. the site).
    pub search: Option<String>,
    /// `online`, `offline`, `pending` (waiting for approval) or `revoked`.
    pub state: Option<String>,
    /// Only one organization's devices, by its slug or id.
    pub org: Option<String>,
    /// Only devices running this firmware version.
    pub firmware: Option<String>,
    /// Only devices of this type, as `by_type` names them.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// How many to list (default 50, at most 500). The counts cover every match.
    pub limit: Option<u32>,
    /// The `next` of the answer before, for the devices after those. Keep the rest the same.
    pub cursor: Option<String>,
}

/// What `list_devices` reads: the counts of every match, then a page of them.
fn devices_paths(p: DevicesParam) -> Result<[String; 2], String> {
    let (status, online) = match p.state.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("") => (None, None),
        Some("online") => (None, Some("true".to_owned())),
        Some("offline") => (None, Some("false".to_owned())),
        Some(s @ ("pending" | "revoked")) => (Some(s.to_owned()), None),
        Some(s) => {
            return Err(format!(
                "state is online, offline, pending or revoked, not {s}"
            ));
        }
    };
    let filters = [
        ("status", status),
        ("online", online),
        ("search", p.search),
        ("org", p.org),
        ("firmware", p.firmware),
        ("kind", p.kind),
    ];
    let page = [
        (
            "limit",
            Some(p.limit.unwrap_or(50).clamp(1, 500).to_string()),
        ),
        ("cursor", p.cursor),
    ];
    let project = enc(&p.project);
    Ok([
        format!("/v1/projects/{project}/fleet/counts{}", qs(&filters)),
        format!(
            "/v1/projects/{project}/devices{}",
            qs(&[&filters[..], &page[..]].concat())
        ),
    ])
}

/// The answers to [`devices_paths`] as one.
fn devices_answer(read: &[Reply], max: usize) -> Answer {
    if let Some(failed) = read.iter().find(|r| !r.status.is_success()) {
        return failed.answer(max);
    }
    let [counts, page] = read else {
        unreachable!("devices_paths has two")
    };
    counts.read(max, |counts| {
        page.read(max, |page| {
            let fleet = answer::fleet(counts, page);
            answer::cut(serde_json::to_string(&fleet).unwrap_or_default(), max)
        })
        .text
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceLogsParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
    /// Only this systemd service's, e.g. `ssh` or `my-gateway.service`.
    pub unit: Option<String>,
    /// How many lines, the newest (default 100, at most 2000).
    pub lines: Option<u32>,
    /// Only from the last so many minutes.
    pub minutes: Option<u32>,
    /// Only lines with this text, in any case.
    pub contains: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceExecParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
    /// What to run, as you'd type it in a shell: pipes, `&&` and variables work. Don't put
    /// secrets in it: the command is recorded.
    pub command: String,
    /// Stop it after this many seconds: 1 to 300 (default 30). Many AI tools give up on a call
    /// after 60: for longer work, open a shell.
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceScreenshotParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
    /// At most this many pixels on the picture's longer side: 100 to 16384 (default 1568, which is
    /// enough to read most screens). Ask for more to read small text.
    pub max_side: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceFileParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
    /// The file's whole path on the device, e.g. `/etc/hostname`.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceWriteParam {
    /// The project's slug.
    pub project: String,
    /// The device's hardware id, e.g. `SL-GW-0142`.
    pub device: String,
    /// The file's whole path on the device. Its folder has to be there.
    pub path: String,
    /// All of the file's new text, up to 1 MiB: it takes the place of what's there.
    pub content: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceShellParam {
    /// The project's slug.
    pub project: String,
    /// The shell's id, from device_shell_open.
    pub shell: String,
    /// What to type; end it with a new line to press Enter. A control key is its character:
    /// `\u0003` is Ctrl-C. Left out, it only reads.
    pub text: Option<String>,
    /// Wait at most this many seconds for it to print: 0 to 60 (default 2).
    pub wait_secs: Option<u64>,
    /// Wait until it prints this, instead of until it goes quiet.
    pub until: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceShellCloseParam {
    /// The project's slug.
    pub project: String,
    /// The shell's id, from device_shell_open.
    pub shell: String,
}

/// A device's Floor Connect, or what's under it.
fn connect(project: &str, device: &str, what: &str) -> String {
    format!(
        "/v1/projects/{}/devices/{}/connect{what}",
        enc(project),
        enc(device)
    )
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
pub struct LogsParam {
    /// Words and `field:value` terms, all of which must match, e.g. `timeout source:postgres`;
    /// `-term` leaves lines out.
    pub query: Option<String>,
    /// Comma-separated levels: error, warn, info, debug.
    pub levels: Option<String>,
    /// How far back, in minutes (default 60).
    pub minutes: Option<u32>,
    pub limit: Option<u32>,
    /// Only this project's lines, by its slug: name one when you can.
    pub project: Option<String>,
}

fn logs_query(p: LogsParam) -> String {
    qs(&[
        ("query", p.query),
        ("levels", p.levels),
        ("minutes", Some(p.minutes.unwrap_or(60).to_string())),
        ("limit", Some(p.limit.unwrap_or(200).to_string())),
    ])
}

fn deployments_query(limit: Option<u32>) -> String {
    qs(&[("limit", Some(limit.unwrap_or(25).to_string()))])
}

/// `/v1/admin/{what}`, or one project's.
fn under(project: Option<&str>, what: &str) -> String {
    match project {
        Some(slug) => format!("/v1/projects/{}/{what}", enc(slug)),
        None => format!("/v1/admin/{what}"),
    }
}

/// `/v1/admin/logs` with the query, or one project's logs.
pub(crate) fn logs_path(p: LogsParam) -> String {
    let project = p.project.clone();
    under(project.as_deref(), &format!("logs{}", logs_query(p)))
}

/// Deployments, all or one project's (the project route works for customers too).
pub(crate) fn deployments_path(p: DeploymentsParam) -> String {
    under(
        p.project.as_deref(),
        &format!("deployments{}", deployments_query(p.limit)),
    )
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
pub struct SqlParam {
    /// The project's slug.
    pub project: String,
    /// One statement that reads, e.g. `SELECT count(*) FROM orders WHERE paid`.
    pub sql: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListApiParam {
    /// Words an endpoint's line must all have, e.g. "cron" or "devices commands"; left out, all.
    pub query: Option<String>,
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
    /// The body (JSON without spacing), cut at the limit; `Floor answered …` when it failed.
    pub text: String,
}

/// What Floor's API said to a call, before it's written for the model.
pub(crate) struct Reply {
    status: StatusCode,
    body: Bytes,
}

impl Reply {
    fn answer(&self, max: usize) -> Answer {
        let text = match serde_json::from_slice::<Value>(&self.body) {
            Ok(v) => answer::json(&v, max),
            Err(_) => answer::cut(String::from_utf8_lossy(&self.body).into_owned(), max),
        };
        self.with_text(text)
    }

    /// The answer with `text` for its body, unless the call failed: then what Floor said.
    fn with_text(&self, text: String) -> Answer {
        let status = self.status;
        let ok = status.is_success();
        Answer {
            ok,
            text: match (ok, text.is_empty()) {
                (true, true) => format!("Done ({status})."),
                (true, false) => text,
                (false, _) => format!("Floor answered {status}: {text}"),
            },
        }
    }

    /// The body as `T`, written by `write`; as it is when it failed or isn't a `T`.
    fn read<T: serde::de::DeserializeOwned>(
        &self,
        max: usize,
        write: impl FnOnce(T) -> String,
    ) -> Answer {
        match serde_json::from_slice::<T>(&self.body) {
            Ok(v) if self.status.is_success() => self.with_text(write(v)),
            _ => self.answer(max),
        }
    }
}

/// Call Floor's API in-process with the caller's own token and address (from `headers`), so
/// the API checks and records them as usual. `agent` is the user agent the audit log shows, and
/// `tool` the AI tool that calls, when it acts by itself.
async fn send(
    api: &Router,
    headers: &http::HeaderMap,
    agent: &str,
    tool: Option<ThroughMcp>,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Reply, String> {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(tool) = tool {
        req = req.extension(tool);
    }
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
    let body = res
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    Ok(Reply { status, body })
}

/// [`send`], with the answer written for the model in at most `max` bytes. For Floor's own
/// assistant, whose person approves each change.
pub(crate) async fn forward(
    api: &Router,
    headers: &http::HeaderMap,
    agent: &str,
    method: Method,
    path: &str,
    body: Option<&Value>,
    max: usize,
) -> Result<Answer, String> {
    Ok(send(api, headers, agent, None, method, path, body)
        .await?
        .answer(max))
}

// --- tools -----------------------------------------------------------------------------------

fn result(answer: Answer) -> CallToolResult {
    let text = vec![ContentBlock::text(answer.text)];
    if answer.ok {
        CallToolResult::success(text)
    } else {
        CallToolResult::error(text)
    }
}

/// Whether the caller runs this Floor (a super user, or the admin token), from the request
/// [`signed_in`] let through.
fn super_user(extensions: &http::Extensions) -> bool {
    matches!(
        extensions.get::<Principal>(),
        Some(Principal::AdminToken | Principal::Operator { .. })
    )
}

#[tool_router]
impl FloorMcp {
    pub fn new(api: Arc<Router>, db: sqlx::PgPool) -> Self {
        Self { api, db }
    }

    /// Call Floor's API as the MCP caller, and note it for their page of AI tools.
    async fn send(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Reply, ErrorData> {
        let agent = parts
            .headers
            .get(USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("unknown");
        let reply = send(
            &self.api,
            &parts.headers,
            &format!("floor-mcp ({agent})"),
            Some(ThroughMcp(agent.to_owned())),
            method.clone(),
            path,
            body,
        )
        .await
        .map_err(|e| ErrorData::invalid_params(e, None))?;
        // What an AI tool that signed in did, for its page under AI tools.
        if let Some(secret) = auth::bearer_of(&parts.headers) {
            floor_identity::ai_tools::record_call(
                &self.db,
                secret,
                tool,
                method.as_str(),
                path,
                reply.status.as_u16(),
            )
            .await;
        }
        Ok(reply)
    }

    /// Read one API path.
    async fn get(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        path: &str,
    ) -> Result<CallToolResult, ErrorData> {
        let reply = self.send(tool, parts, Method::GET, path, None).await?;
        Ok(result(reply.answer(MAX_ANSWER)))
    }

    /// Read `what` (e.g. `alerts`, with any query string) of one project. Without one: all of
    /// Floor's for its super users, and for a customer, each of their projects' in turn, since
    /// the API has no route across those. `write` turns an answer into text of at most so many
    /// bytes.
    async fn get_projects(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        project: Option<String>,
        what: &str,
        write: impl Fn(&Reply, usize) -> Answer,
    ) -> Result<CallToolResult, ErrorData> {
        if project.is_none() && !super_user(&parts.extensions) {
            return self.get_each(tool, parts, what, write).await;
        }
        let path = under(project.as_deref(), what);
        let reply = self.send(tool, parts, Method::GET, &path, None).await?;
        Ok(result(write(&reply, MAX_ANSWER)))
    }

    async fn get_each(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        what: &str,
        write: impl Fn(&Reply, usize) -> Answer,
    ) -> Result<CallToolResult, ErrorData> {
        let list = self
            .send(tool, parts, Method::GET, "/v1/projects", None)
            .await?;
        let projects: Vec<floor::api::Project> = match serde_json::from_slice(&list.body) {
            Ok(projects) if list.status.is_success() => projects,
            _ => return Ok(result(list.answer(MAX_ANSWER))),
        };
        if projects.is_empty() {
            return Ok(CallToolResult::success(vec![ContentBlock::text(
                "You have no projects yet.",
            )]));
        }
        if projects.len() > MAX_PROJECTS {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "You can reach {} projects: name one (list_projects shows them).",
                projects.len()
            ))]));
        }
        let max = MAX_ANSWER / projects.len();
        let mut all_failed = true;
        let mut sections = Vec::with_capacity(projects.len());
        for p in &projects {
            let path = under(Some(&p.slug), what);
            let reply = self.send(tool, parts, Method::GET, &path, None).await?;
            let answer = write(&reply, max);
            all_failed &= !answer.ok;
            sections.push(format!("## {}\n{}", p.slug, answer.text.trim_end()));
        }
        let text = vec![ContentBlock::text(sections.join("\n\n"))];
        Ok(if all_failed {
            CallToolResult::error(text)
        } else {
            CallToolResult::success(text)
        })
    }

    #[tool(
        description = "Search Floor's docs (guides and the floor crate's reference): pages that match, with a snippet. Read one with read_doc.",
        annotations(
            title = "Search the docs",
            read_only_hint = true,
            open_world_hint = false
        )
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
        annotations(
            title = "Read a docs page",
            read_only_hint = true,
            open_world_hint = false
        )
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
        annotations(title = "Who am I", read_only_hint = true, open_world_hint = false)
    )]
    async fn whoami(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get("whoami", &parts, "/v1/auth/me").await
    }

    #[tool(
        description = "Every project you can reach (one per product): slug, name, hostnames.",
        annotations(
            title = "List projects",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_projects(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get("list_projects", &parts, "/v1/projects").await
    }

    #[tool(
        description = "One project's details.",
        annotations(
            title = "Get a project",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_project(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!("/v1/projects/{}", enc(&p.project));
        self.get("get_project", &parts, &path).await
    }

    #[tool(
        description = "Recent deployments (backends, functions, sites and apps; production and previews), newest first.",
        annotations(
            title = "List deployments",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_deployments(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeploymentsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let what = format!("deployments{}", deployments_query(p.limit));
        self.get_projects("list_deployments", &parts, p.project, &what, Reply::answer)
            .await
    }

    #[tool(
        description = "One deployment with its events and build log: why it failed, what it serves, and `permissions`: what its code gives each role and takes from it, with how many people, and roles it names that the project doesn't have. For staging, also what it would change in production.",
        annotations(
            title = "Get a deployment",
            read_only_hint = true,
            open_world_hint = false
        )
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
        self.get("get_deployment", &parts, &path).await
    }

    #[tool(
        description = "Who may do what in a project: `project_roles` (one per person, across the app; what each may do is in the code, permissions.rs or permissions.ts) and, when organizations are on, `organization_roles` with their permissions, who sets them (`permissions_from`: the app's code or the console), what the code says (`code`) and the routes that check each permission (`checks`). To change them, see list_api \"roles\"; permissions the code decides change in the code, with a deploy.",
        annotations(title = "List roles", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_roles(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let mut read = Vec::new();
        for path in roles_paths(&p.project) {
            read.push(
                self.send("list_roles", &parts, Method::GET, &path, None)
                    .await?,
            );
        }
        Ok(result(roles_answer(&read, MAX_ANSWER)))
    }

    #[tool(
        description = "A project's addresses and domains: its address on Floor and the team's own domains, how far each is (needs_proof, needs_dns, ready, getting_certificate, certificate_failed, live, away, let_go), what to do about it, and the DNS records to add (`proof` and `dns.records`) or remove. To add or check one, see list_api \"domains\".",
        annotations(title = "List domains", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_domains(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get("list_domains", &parts, &domains_path(&p.project))
            .await
    }

    #[tool(
        description = "A project's functions (the code Floor starts on demand): the live version and its routes, how each event handler does, the latest events that weren't taken and why, the instances running now, the calls, starts, processor time and memory of each of the last 7 days, and what the functions printed lately.",
        annotations(
            title = "Get a project's functions",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_functions(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<FunctionsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = functions_path(&p.project);
        let reply = self
            .send("get_functions", &parts, Method::GET, &path, None)
            .await?;
        Ok(result(functions_answer(&reply, p.lines, MAX_ANSWER)))
    }

    #[tool(
        description = "Every call of a project's functions in the last 24 hours, one by one, newest first: requests, MQTT messages, device events, jobs and schedules, with how each ended, how long it took, whether it waited for a start, and why it failed. Filter by kind, result (`failed` for what went wrong), cold starts or part of its path, handler or device. get_function_call has the rest of one.",
        annotations(
            title = "List the calls of a project's functions",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_function_calls(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<FunctionCallsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = function_calls_path(&p);
        let reply = self
            .send("list_function_calls", &parts, Method::GET, &path, None)
            .await?;
        Ok(result(function_calls_answer(&[reply], MAX_ANSWER)))
    }

    #[tool(
        description = "One call of a project's functions: every try and what it answered, the time it waited in the queue, waited for a start and ran (ms), the version and instance that had it, who called (a request), what the handler got (an event) and what it printed.",
        annotations(
            title = "Get one call of a project's functions",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_function_call(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<FunctionCallParam>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get("get_function_call", &parts, &function_call_path(&p))
            .await
    }

    #[tool(
        description = "Search logs, newest first: what your apps print, their requests and triggers (time, level, source, message, fields). For Floor's super users, its own services' too.",
        annotations(title = "Search logs", read_only_hint = true, open_world_hint = false)
    )]
    async fn search_logs(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<LogsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let minutes = p.minutes.unwrap_or(60);
        let project = p.project.clone();
        let what = format!("logs{}", logs_query(p));
        let write = |reply: &Reply, max: usize| {
            reply.read(max, |lines: Vec<floor::api::LogLine>| {
                if lines.is_empty() {
                    format!("No lines match in the last {minutes} minutes.")
                } else {
                    answer::log_lines(&lines, max)
                }
            })
        };
        self.get_projects("search_logs", &parts, project, &what, write)
            .await
    }

    #[tool(
        description = "Run a PromQL query against Floor's metrics (current value, or a range).",
        annotations(
            title = "Query metrics",
            read_only_hint = true,
            open_world_hint = false
        )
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
        self.get("query_metrics", &parts, &path).await
    }

    #[tool(
        description = "Alerts firing now and resolved in the last 24 hours, by rule (how many, and the first of each), and the alert rules.",
        annotations(title = "Alerts", read_only_hint = true, open_world_hint = false)
    )]
    async fn alerts(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<OneProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let write = |reply: &Reply, max: usize| {
            reply.read(max, |overview| {
                let alerts = answer::alerts(overview);
                answer::cut(serde_json::to_string(&alerts).unwrap_or_default(), max)
            })
        };
        self.get_projects("alerts", &parts, p.project, "alerts", write)
            .await
    }

    #[tool(
        description = "The audit log: who changed what, through the console, CLI, API or MCP, \
                       and package publishes. Newest first; the last 30 days unless `since` says.",
        annotations(title = "Audit log", read_only_hint = true, open_world_hint = false)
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
        self.get("audit_log", &parts, &path).await
    }

    #[tool(
        description = "Floor's own backups: where they are kept and whether that is off the server, the newest ones, how far back a restore can go, whether the change log (WAL) arrives, and the last restore drills.",
        annotations(title = "Backups", read_only_hint = true, open_world_hint = false)
    )]
    async fn backup_status(
        &self,
        Extension(parts): Extension<http::request::Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get("backup_status", &parts, "/v1/admin/backups").await
    }

    #[tool(
        description = "Firmware and model releases, with their rollouts.",
        annotations(
            title = "List releases",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_releases(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<OneProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get_projects(
            "list_releases",
            &parts,
            p.project,
            "releases",
            Reply::answer,
        )
        .await
    }

    #[tool(
        description = "Job queues: waiting, running, failed and dead jobs per queue.",
        annotations(title = "Job queues", read_only_hint = true, open_world_hint = false)
    )]
    async fn queues(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<OneProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get_projects("queues", &parts, p.project, "queues", Reply::answer)
            .await
    }

    #[tool(
        description = "A project's devices: how many match, by state, type, firmware version and organization, and a page of them (hardware id, name, type, state, firmware, organization, labels, last seen), with `next` for the page after.",
        annotations(title = "List devices", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_devices(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DevicesParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let paths = devices_paths(p).map_err(|e| ErrorData::invalid_params(e, None))?;
        let mut read = Vec::new();
        for path in paths {
            read.push(
                self.send("list_devices", &parts, Method::GET, &path, None)
                    .await?,
            );
        }
        Ok(result(devices_answer(&read, MAX_ANSWER)))
    }

    #[tool(
        description = "One device: its state, firmware, last seen, health and labels, whether it sends too fast (slowed_at: made to wait, nothing lost; dropped_at and dropped_messages: QoS 0 messages Floor dropped), its configuration (what Floor wants and what the device last reported), and `connect`: whether its program answers Floor Connect, for the device_ tools, whether it shows its screen, and whether AI tools may control it. Commands it was sent: call_api GET /v1/projects/{slug}/devices/{hardware id}/commands.",
        annotations(title = "Get a device", read_only_hint = true, open_world_hint = false)
    )]
    async fn get_device(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!(
            "/v1/projects/{}/devices/{}",
            enc(&p.project),
            enc(&p.device)
        );
        let device = self
            .send("get_device", &parts, Method::GET, &path, None)
            .await?;
        if !device.status.is_success() {
            return Ok(result(device.answer(MAX_ANSWER)));
        }
        let config = self
            .send(
                "get_device",
                &parts,
                Method::GET,
                &format!("{path}/config"),
                None,
            )
            .await?;
        let connect = self
            .send(
                "get_device",
                &parts,
                Method::GET,
                &connect(&p.project, &p.device, ""),
                None,
            )
            .await?;
        let value = |r: &Reply| serde_json::from_slice::<Value>(&r.body).unwrap_or_default();
        let mut all = serde_json::json!({ "device": value(&device) });
        for (name, reply) in [("config", &config), ("connect", &connect)] {
            if reply.status.is_success() {
                all[name] = value(reply);
            }
        }
        Ok(result(device.with_text(answer::json(&all, MAX_ANSWER))))
    }

    /// A command on a device, however it ended: a code that isn't 0 is an answer too.
    async fn on_device(
        &self,
        tool: &str,
        parts: &http::request::Parts,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<CallToolResult, ErrorData> {
        let reply = self.send(tool, parts, method, path, body).await?;
        Ok(result(
            reply.read(MAX_ANSWER, |r| answer::output(&r, MAX_ANSWER)),
        ))
    }

    #[tool(
        description = "The logs of a Linux device's own system, oldest first: the systemd journal, or its syslog. Read on the device through Floor Connect, so it has to be online and its program has to answer. What your apps on Floor print is in search_logs.",
        annotations(
            title = "Read a device's system logs",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_logs(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceLogsParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let query = qs(&[
            ("unit", p.unit),
            ("lines", p.lines.map(|n| n.to_string())),
            ("minutes", p.minutes.map(|n| n.to_string())),
            ("contains", p.contains),
        ]);
        let path = connect(&p.project, &p.device, &format!("/logs{query}"));
        self.on_device("device_logs", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "A health check of a Linux device, run on it now through Floor Connect: system, load, memory, disks, temperature, network, failed services, the busiest processes and the kernel's warnings. Its program has to answer Floor Connect.",
        annotations(
            title = "Check a device's health",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_diagnostics(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/check");
        self.on_device("device_diagnostics", &parts, Method::GET, &path, None)
            .await
    }

    #[tool(
        description = "A picture of a Linux device's screen as it is now, through Floor Connect: its desktop, or the app its display shows, with the mouse. For a device whose `connect` says `screen` in get_device. To act on what you see, use device_exec. Needs the same leave as device_exec, since a screen can show anything.",
        annotations(
            title = "See a device's screen",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_screenshot(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceScreenshotParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/screenshot");
        let body = serde_json::json!({ "max_side": p.max_side.unwrap_or(1568) });
        let reply = self
            .send(
                "device_screenshot",
                &parts,
                Method::POST,
                &path,
                Some(&body),
            )
            .await?;
        let picture = serde_json::from_slice::<ConnectPicture>(&reply.body);
        let Some(shot) = picture.ok().filter(|_| reply.status.is_success()) else {
            return Ok(result(reply.answer(MAX_ANSWER)));
        };
        let about = format!(
            "{}'s screen, {} by {} pixels here.",
            p.device, shot.width, shot.height
        );
        Ok(CallToolResult::success(vec![
            ContentBlock::text(about),
            ContentBlock::image(shot.data, shot.media_type),
        ]))
    }

    #[tool(
        description = "Run one command on a Linux device through Floor Connect, as the user its program picked, and get its output, its errors and its exit code. It has no terminal and reads no input: for a program that asks questions, or a long job to follow, use device_shell_open. Needs a connection that may look and change, and an owner's leave for AI tools to control the project's devices.",
        annotations(
            title = "Run a command on a device",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = true
        )
    )]
    async fn device_exec(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceExecParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/run");
        let mut body = serde_json::json!({ "command": p.command });
        if let Some(secs) = p.timeout_secs {
            body["timeout_secs"] = secs.into();
        }
        self.on_device("device_exec", &parts, Method::POST, &path, Some(&body))
            .await
    }

    #[tool(
        description = "One text file on a Linux device, up to 100 kB, read as the user its program picked. For a part of a bigger one, use device_exec with head, tail, sed or grep. Needs the same leave as device_exec.",
        annotations(
            title = "Read a file on a device",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_read_file(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceFileParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/read-file");
        let body = serde_json::json!({ "path": p.path });
        let reply = self
            .send("device_read_file", &parts, Method::POST, &path, Some(&body))
            .await?;
        Ok(result(reply.read(MAX_ANSWER, |f: ConnectFile| {
            if f.content.is_empty() {
                format!("{} is empty.", f.path)
            } else {
                answer::cut(f.content, MAX_ANSWER)
            }
        })))
    }

    #[tool(
        description = "Write a text file on a Linux device: all of it, in place of what's there. It keeps its owner and mode. Read it first when it exists. Needs the same leave as device_exec.",
        annotations(
            title = "Write a file on a device",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_write_file(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceWriteParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/write-file");
        let size = p.content.len();
        let body = serde_json::json!({ "path": p.path, "content": p.content });
        let reply = self
            .send(
                "device_write_file",
                &parts,
                Method::POST,
                &path,
                Some(&body),
            )
            .await?;
        Ok(result(reply.read(MAX_ANSWER, |_: Value| {
            format!("Wrote {size} bytes to {}.", p.path)
        })))
    }

    #[tool(
        description = "Open a shell on a Linux device, with a terminal: for work of several steps in one place, programs that ask questions, and long jobs. Answers its id and first output; then use device_shell, and device_shell_close when you're done. Nobody using it for 10 minutes closes it. For one command, device_exec is simpler. Needs the same leave as device_exec.",
        annotations(
            title = "Open a shell on a device",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn device_shell_open(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = connect(&p.project, &p.device, "/shell");
        // Wide, so that lines aren't broken for a screen nobody looks at.
        let body = serde_json::json!({ "cols": 200, "rows": 50 });
        let reply = self
            .send(
                "device_shell_open",
                &parts,
                Method::POST,
                &path,
                Some(&body),
            )
            .await?;
        Ok(result(
            reply.read(MAX_ANSWER, |r| answer::shell(&r, MAX_ANSWER)),
        ))
    }

    #[tool(
        description = "Type into a shell that device_shell_open opened, and read what it printed since the last time. Without text it only reads. It answers once the shell goes quiet; for something slow give `until`, a text to wait for, and wait_secs.",
        annotations(
            title = "Use a shell on a device",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = true
        )
    )]
    async fn device_shell(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceShellParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!(
            "/v1/projects/{}/connect/shells/{}",
            enc(&p.project),
            enc(&p.shell)
        );
        let body = serde_json::json!({
            "text": p.text, "wait_secs": p.wait_secs, "until": p.until,
        });
        let reply = self
            .send("device_shell", &parts, Method::POST, &path, Some(&body))
            .await?;
        Ok(result(
            reply.read(MAX_ANSWER, |r| answer::shell(&r, MAX_ANSWER)),
        ))
    }

    #[tool(
        description = "Close a shell on a device; what still runs in it ends.",
        annotations(
            title = "Close a shell on a device",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn device_shell_close(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<DeviceShellCloseParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!(
            "/v1/projects/{}/connect/shells/{}",
            enc(&p.project),
            enc(&p.shell)
        );
        let reply = self
            .send("device_shell_close", &parts, Method::DELETE, &path, None)
            .await?;
        Ok(result(if reply.status.is_success() {
            reply.with_text("The shell is closed.".into())
        } else {
            reply.answer(MAX_ANSWER)
        }))
    }

    #[tool(
        description = "The tables of a project's own database, with their columns and about how many rows each has.",
        annotations(
            title = "Database tables",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn database_tables(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<ProjectParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!("/v1/projects/{}/sql/schema", enc(&p.project));
        let reply = self
            .send("database_tables", &parts, Method::GET, &path, None)
            .await?;
        Ok(result(reply.read(MAX_ANSWER, |tables| {
            answer::tables(tables, MAX_ANSWER)
        })))
    }

    #[tool(
        description = "Read a project's own database with one SQL statement (Postgres), in a read-only transaction: up to 1,000 rows, 30 seconds. Needs a connection that may look and change. To change rows, use call_api POST /v1/projects/{slug}/sql/run with write: true, then commit it.",
        annotations(
            title = "Run SQL (read only)",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn run_sql(
        &self,
        Extension(parts): Extension<http::request::Parts>,
        Parameters(p): Parameters<SqlParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = format!("/v1/projects/{}/sql/run", enc(&p.project));
        let body = serde_json::json!({ "sql": p.sql, "write": false });
        let reply = self
            .send("run_sql", &parts, Method::POST, &path, Some(&body))
            .await?;
        // Postgres's own refusal comes in a 200: the model should see that it failed.
        let refused = serde_json::from_slice::<floor::api::SqlResult>(&reply.body)
            .is_ok_and(|r| r.error.is_some());
        let mut answer = reply.read(MAX_ANSWER, |r| answer::sql(&r, MAX_ANSWER));
        answer.ok &= !refused;
        Ok(result(answer))
    }

    #[tool(
        description = "Endpoints of Floor's API for call_api, one per line: method, path and what the JSON body holds. Give words to narrow it, e.g. \"rollout\".",
        annotations(
            title = "List API endpoints",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_api(
        &self,
        Parameters(p): Parameters<ListApiParam>,
    ) -> Result<CallToolResult, ErrorData> {
        let text = api::find(p.query.as_deref().unwrap_or_default());
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
    }

    #[tool(
        description = "Call any Floor API endpoint under /v1; list_api finds them. GET only reads; other methods change \
                       Floor (as the console would) and are audited. A read-only token can only GET.",
        annotations(
            title = "Call Floor's API",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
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
        let reply = self
            .send("call_api", &parts, method, &p.path, p.body.as_ref())
            .await?;
        let mut answer = reply.answer(MAX_ANSWER);
        // Floor's own API is its super users'; a path from before it moved says where it went.
        let floors = match reply.status {
            StatusCode::FORBIDDEN => true,
            StatusCode::GONE => !super_user(&parts.extensions),
            _ => false,
        };
        if floors && !p.path.starts_with("/v1/projects/") {
            answer
                .text
                .push_str("\nWhat belongs to one project is under /v1/projects/{slug}/.");
        }
        Ok(result(answer))
    }
}

#[tool_handler]
impl ServerHandler for FloorMcp {
    /// The tools this caller can use: the ones about all of Floor are its super users'.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut tools = Self::tool_router().list_all();
        let everything = context
            .extensions
            .get::<http::request::Parts>()
            .is_some_and(|parts| super_user(&parts.extensions));
        if !everything {
            tools.retain(|t| !FLOOR_WIDE.contains(&t.name.as_ref()));
        }
        let list = ListToolsResult::with_all_items(tools);
        // The list depends on who asks, so nobody else may be given it from a cache.
        let cache_hints = context
            .protocol_version()
            .is_some_and(|v| v >= ProtocolVersion::V_2026_07_28);
        Ok(if cache_hints {
            list.with_ttl_ms(0).with_cache_scope(CacheScope::Private)
        } else {
            list
        })
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("floor", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
