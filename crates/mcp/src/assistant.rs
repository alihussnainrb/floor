//! The console's assistant, at `/v1/assistant`: an operator asks about Floor in plain words, and
//! a model (through Rig) looks things up with Floor's own API and answers.
//!
//! - **The model** is `ai.default_model`, named the way projects' AI names models: `claude-…` or
//!   `anthropic/<model>` goes to the Anthropic Messages API at `ai.anthropic_base_url` (Anthropic,
//!   or any endpoint that speaks that API), `openai/<model>` to the OpenAI-compatible Chat
//!   Completions endpoint at `ai.openai_base_url` (OpenAI, Groq, OpenRouter, Ollama, vLLM, …).
//!   Tools and streaming work on both; refusal fallbacks, extended thinking and prompt caching are
//!   asked for only on Anthropic.
//!
//! - **Reads** are the MCP server's tools, called in-process with the operator's own token, so
//!   the assistant sees exactly what they may see.
//! - **Changes** are never made on the model's say-so. A change is a proposal (`propose_change`)
//!   that the console shows as a card. Only when the operator approves it does the call run, with
//!   their token, so it lands in the audit log under their name (client `floor-assistant`).
//! - **Conversations** are kept per operator: Rig's messages unchanged (the model's thinking
//!   blocks included), and the proposals with what became of them.
//!
//! Each POST answers with server-sent events while the turn runs: `conversation`, `item` (a
//! question, a "looked at" line, an answer or a proposal), `text` (an answer as it streams),
//! `text_end`, `error` and `done`. The turn goes on if the console disconnects; it can reload the
//! conversation later.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{Path, Query, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::sse::{Event, KeepAlive, KeepAliveStream, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use floor_core::{Error, Result};
use floor_identity::IdentityState;
use floor_identity::auth::{self, Access, Principal, Reach};
use futures_util::StreamExt;
use rig_core::completion::options::{Effort, Reasoning};
use rig_core::completion::{CacheRetention, CompletionRequest, ToolDefinition};
use rig_core::message::{
    AssistantContent, Message, StopReason, ToolCall, ToolName, ToolResult, ToolResultContent,
    UserContent,
};
use rig_core::operation::Completion;
use rig_core::providers::anthropic::AnthropicConfig;
use rig_core::providers::anthropic::extension::{
    AnthropicOptions, Fallbacks, SERVER_SIDE_FALLBACK_BETA,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_core::streaming::{Item as StreamItem, StreamEvent};
use rig_core::{DynModel, ProviderError};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    AuditParam, DeploymentParam, DeploymentsParam, LogsParam, MetricsParam, ProjectParam,
    ReadDocParam, SearchDocsParam, enc, forward, qs,
};

/// The user agent of the assistant's calls: the audit log's client.
const AGENT: &str = "floor-assistant";
/// The most of one API answer the model reads.
const MAX_RESULT: usize = 30_000;
/// Model calls in one turn, before it stops and says so.
const MAX_STEPS: usize = 12;
const MAX_QUESTION: usize = 8_000;
/// The tool that proposes a change instead of making it.
const PROPOSE: &str = "propose_change";
/// Marks the page context in a stored question, which the console doesn't show.
const CONTEXT: &str = "<context>";
/// Claude models that take `fallbacks: "default"` (as in floor-ai).
const FALLBACK_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-sonnet-5-5",
];

const SYSTEM: &str = "You are the assistant in Floor's console. Floor is an open platform for \
connected products: each project (one per product) has devices, data (Postgres, key-value, \
files), realtime, auth for its users, backends, deployments, firmware and model releases \
and messages. The operator talking to you is signed in to the console, and your tools call \
Floor's API as them: you see what they may see.

How to work:
- Look things up before you answer. Never guess names, numbers or states. Prefer the specific \
tools; read_api reads any GET endpoint under /v1, and the docs (search_docs, read_doc) say \
which endpoints exist.
- You change nothing yourself. When a change would help, call propose_change, once per change: \
the operator sees a card with your title, explanation and button, and decides. Don't also ask in \
words whether to do it. When they have decided, say in a sentence what happened.
- Answer in short, plain sentences, the way a colleague would. Lead with the answer. Use - \
bullets only for three or more items. Put identifiers (slugs, device ids, paths, values with \
units) in backticks. No headings, tables or bold.
- If you can't find something, or may not see it, say so plainly.
- Each question starts with a <context> note: the console page the operator is on. \"Here\" and \
\"this project\" mean that one.";

/// Added for a customer: someone on a team, who sees only their team's projects.
const CUSTOMER: &str = "\n\nThe person you're talking to is a customer: they work in a team and see \
only their team's projects (list_projects lists them). Floor-wide endpoints, without \
/projects/{slug}/ in the path, answer 403 for them: use the project ones, such as \
/v1/projects/{slug}/logs, /v1/projects/{slug}/alerts and /v1/projects/{slug}/deployments, and \
name the project in search_logs and list_deployments. Speak of them as \"you\", never as an \
operator or admin.";

/// Questions a customer may ask a day: the assistant runs on Floor's model key.
const CUSTOMER_QUESTIONS_PER_DAY: i64 = 100;

/// Which API the assistant's model answers through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Provider {
    /// The Anthropic Messages API: Anthropic's own, or an endpoint that speaks it.
    #[serde(rename = "anthropic")]
    Anthropic,
    /// An OpenAI-compatible Chat Completions endpoint.
    #[serde(rename = "openai")]
    OpenAi,
}

impl Provider {
    /// The provider in an error message.
    fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "the OpenAI-compatible endpoint",
        }
    }

    /// Where floord's key for it is set: the `[ai]` setting, and its variable in floord.env.
    fn key_setting(self) -> (&'static str, &'static str) {
        match self {
            Provider::Anthropic => ("ai.anthropic_api_key", "FLOORD_AI__ANTHROPIC_API_KEY"),
            Provider::OpenAi => ("ai.openai_api_key", "FLOORD_AI__OPENAI_API_KEY"),
        }
    }

    fn url_setting(self) -> &'static str {
        match self {
            Provider::Anthropic => "ai.anthropic_base_url",
            Provider::OpenAi => "ai.openai_base_url",
        }
    }
}

/// The provider a model name goes to, and the name that provider knows it by, as projects' AI
/// reads them: `openai/<model>` and `anthropic/<model>` say so, and a bare `claude-…` is
/// Anthropic's.
pub fn route(model: &str) -> std::result::Result<(Provider, &str), String> {
    let (provider, name) = if let Some(m) = model.strip_prefix("openai/") {
        (Provider::OpenAi, m)
    } else if let Some(m) = model.strip_prefix("anthropic/") {
        (Provider::Anthropic, m)
    } else if model.starts_with("claude-") {
        (Provider::Anthropic, model)
    } else {
        (Provider::Anthropic, "")
    };
    if name.trim().is_empty() {
        return Err(format!(
            "the assistant's model (ai.default_model) is {model:?}: name a Claude model \
             (claude-…), anthropic/<model> for an Anthropic-compatible endpoint, or \
             openai/<model> for an OpenAI-compatible one"
        ));
    }
    Ok((provider, name))
}

/// One provider's settings in floord's config.
#[derive(Clone, Debug)]
pub struct Endpoint {
    /// floord's key for it.
    pub api_key: Option<String>,
    pub base_url: String,
}

/// What floord's config gives the assistant (`ai.*`).
#[derive(Clone, Debug)]
pub struct AssistantConfig {
    /// The Anthropic Messages API: `ai.anthropic_api_key` and `ai.anthropic_base_url`.
    pub anthropic: Endpoint,
    /// An OpenAI-compatible endpoint: `ai.openai_api_key` and `ai.openai_base_url`.
    pub openai: Endpoint,
    /// `ai.default_model`; [`route`] says which provider answers.
    pub model: String,
    /// Ask Anthropic to answer with another model when one declines.
    pub fallbacks: bool,
    /// `ai.assistant_max_tokens`: the most of one reply, reasoning included.
    pub max_tokens: u64,
}

/// The model the assistant asks, with what it takes to reach it.
#[derive(Clone, Debug, PartialEq)]
pub struct Backend {
    pub provider: Provider,
    /// The name the provider knows the model by (without `openai/` or `anthropic/`).
    pub model: String,
    pub api_key: String,
    pub base_url: String,
    /// Refusal fallbacks: on Anthropic, for the Claude models that take them.
    pub fallbacks: bool,
}

impl AssistantConfig {
    /// The provider, model and key the assistant uses, or which setting is missing (never the
    /// key itself).
    pub fn backend(&self) -> std::result::Result<Backend, String> {
        let (provider, model) = route(&self.model)?;
        let end = match provider {
            Provider::Anthropic => &self.anthropic,
            Provider::OpenAi => &self.openai,
        };
        let (key_setting, key_env) = provider.key_setting();
        let url_setting = provider.url_setting();
        let base_url = end.base_url.trim();
        if base_url.is_empty() {
            return Err(format!(
                "the assistant's model {} goes to {}, whose address isn't set: set {url_setting} \
                 in floord.toml",
                self.model,
                provider.name(),
            ));
        }
        let Some(api_key) = end.api_key.as_deref().filter(|k| !k.trim().is_empty()) else {
            let other = match provider {
                Provider::Anthropic => {
                    " To use an OpenAI-compatible endpoint instead, set ai.default_model to \
                     openai/<model> and FLOORD_AI__OPENAI_API_KEY."
                }
                Provider::OpenAi => "",
            };
            return Err(format!(
                "the assistant's model {} goes to {} at {base_url} ({url_setting}), and floord \
                 has no key for it: set {key_env} in /etc/floor/floord.env (or {key_setting}) and \
                 restart floord.{other}",
                self.model,
                provider.name(),
            ));
        };
        Ok(Backend {
            provider,
            model: model.to_owned(),
            api_key: api_key.to_owned(),
            base_url: base_url.to_owned(),
            fallbacks: provider == Provider::Anthropic
                && self.fallbacks
                && FALLBACK_MODELS.contains(&model),
        })
    }
}

impl Backend {
    /// The model as Rig's streaming client: Anthropic's Messages API, or Chat Completions (the
    /// one every OpenAI-compatible endpoint serves).
    fn client(&self) -> DynModel<Completion> {
        match self.provider {
            Provider::Anthropic => {
                let mut config =
                    AnthropicConfig::new(self.api_key.clone()).with_base_url(&self.base_url);
                if self.fallbacks {
                    config = config.with_beta(SERVER_SIDE_FALLBACK_BETA);
                }
                config.client().completion(&self.model).erase()
            }
            Provider::OpenAi => OpenAIConfig::new(self.api_key.clone())
                .with_base_url(&self.base_url)
                .client()
                .chat(&self.model)
                .erase(),
        }
    }

    /// One model call: Anthropic also gets thinking, prompt caching and, for the models that
    /// take them, refusal fallbacks. OpenAI-compatible endpoints get the plain request, which
    /// every one of them accepts.
    fn request(&self, req: CompletionRequest) -> CompletionRequest {
        match self.provider {
            Provider::Anthropic => {
                let req = req
                    .reasoning(Reasoning::Effort(Effort::Medium))
                    .cache(CacheRetention::Short);
                if self.fallbacks {
                    req.provider_option(AnthropicOptions::default().fallbacks(Fallbacks::Default))
                } else {
                    req
                }
            }
            Provider::OpenAi => req,
        }
    }
}

#[derive(Clone)]
struct Assistant {
    db: PgPool,
    identity: IdentityState,
    api: Arc<Router>,
    config: Arc<AssistantConfig>,
    /// Conversations with a turn running: one at a time each.
    busy: Arc<Mutex<HashSet<Uuid>>>,
}

/// The assistant's routes (they check the operator themselves), and `api`, Floor's `/v1` API
/// for its tools.
pub fn router(identity: IdentityState, api: Router, config: AssistantConfig) -> Router {
    let s = Assistant {
        db: identity.db.clone(),
        identity,
        api: Arc::new(api),
        config: Arc::new(config),
        busy: Arc::default(),
    };
    Router::new()
        .route("/v1/assistant", get(status))
        .route("/v1/assistant/conversations", get(list).post(start))
        .route("/v1/assistant/conversations/{id}", get(show).delete(remove))
        .route("/v1/assistant/conversations/{id}/messages", post(ask))
        .route(
            "/v1/assistant/conversations/{id}/proposals/{call}",
            post(decide),
        )
        .with_state(s)
}

// --- what the console sees -------------------------------------------------------------------

/// One line of a conversation as the console shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Question {
        text: String,
    },
    /// A read the assistant made, e.g. "Looked at project sl".
    Looked {
        label: String,
    },
    Answer {
        text: String,
    },
    Proposal(Proposal),
    /// Something about the turn itself: it was cut, or stopped.
    Note {
        text: String,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Proposal {
    /// The tool call's id: what the console approves or declines.
    pub id: String,
    pub title: String,
    pub explain: String,
    pub action: String,
    pub method: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    /// pending, approved, failed or declined.
    pub status: String,
    /// What Floor answered (shortened), or why nothing happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

#[derive(Debug, Serialize)]
struct Status {
    enabled: bool,
    model: String,
    /// `anthropic` or `openai`; none when the model's name says neither.
    provider: Option<Provider>,
    /// Why the assistant is off: which setting to fill in.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct Summary {
    id: Uuid,
    title: String,
    project: Option<String>,
    updated_at: String,
}

#[derive(Debug, Serialize)]
struct Conversation {
    id: Uuid,
    title: String,
    project: Option<String>,
    items: Vec<Item>,
    /// A turn is running (another tab, or one the console left).
    busy: bool,
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    project: Option<String>,
}

/// Where the operator is in the console when they ask.
#[derive(Debug, Default, Deserialize)]
struct Page {
    /// The console path, e.g. `/projects/sl/devices`.
    path: Option<String>,
    /// The page's name, e.g. "Devices".
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StartBody {
    /// The project's slug, or none on Floor's own pages.
    project: Option<String>,
    #[serde(default)]
    page: Page,
    message: String,
}

#[derive(Debug, Deserialize)]
struct AskBody {
    #[serde(default)]
    page: Page,
    message: String,
}

#[derive(Debug, Deserialize)]
struct Decision {
    approve: bool,
}

// --- tools -----------------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadParam {
    /// A path under /v1, with any query string, e.g. `/v1/projects/sl/devices?status=active`.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProposeParam {
    /// The question on the card, short, e.g. "Power-cycle GW-07's modem?"
    pub title: String,
    /// One or two sentences: what will change, and why. Identifiers in backticks.
    pub explain: String,
    /// The button, verb first: e.g. "Send command", "Delete key", "Retry job".
    pub action: String,
    /// POST, PUT, PATCH or DELETE.
    pub method: String,
    /// A path under /v1, e.g. `/v1/projects/sl/kv/flags/beta`.
    pub path: String,
    /// The JSON body, for POST, PUT and PATCH.
    pub body: Option<Value>,
}

/// A tool's argument schema, from its parameter struct (the doc comments describe the fields).
fn schema<T: JsonSchema>() -> Value {
    let mut v = serde_json::to_value(schemars::schema_for!(T)).unwrap_or_else(|_| json!({}));
    if let Some(o) = v.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
    }
    v
}

fn no_args() -> Value {
    json!({ "type": "object", "properties": {} })
}

/// The tools, always in this order (it keeps the prompt cache warm).
/// Floor-wide tools a customer can't use (their API answers 403): they get the project ones.
const FLOOR_WIDE: &[&str] = &[
    "query_metrics",
    "alerts",
    "audit_log",
    "list_releases",
    "queues",
];

fn tools(customer: bool) -> Vec<ToolDefinition> {
    let mut defs: Vec<(&str, &str, Value)> = vec![
        (
            "search_docs",
            "Search Floor's docs (guides, the API, the floor crate): pages that match, with a snippet. Read one with read_doc.",
            schema::<SearchDocsParam>(),
        ),
        (
            "read_doc",
            "One page of Floor's docs as Markdown, by its path from search_docs.",
            schema::<ReadDocParam>(),
        ),
        (
            "whoami",
            "Who the operator is, and what they may do.",
            no_args(),
        ),
        (
            "list_projects",
            "Every project on this Floor (one per product): slug, name, hostnames.",
            no_args(),
        ),
        (
            "get_project",
            "One project's details.",
            schema::<ProjectParam>(),
        ),
        (
            "list_deployments",
            "Recent deployments (sites and apps; production and previews), newest first.",
            schema::<DeploymentsParam>(),
        ),
        (
            "get_deployment",
            "One deployment with its events and build log: why it failed, what it serves.",
            schema::<DeploymentParam>(),
        ),
        (
            "search_logs",
            "Search the server's logs: floord's, the daemons' and the apps'.",
            schema::<LogsParam>(),
        ),
        (
            "query_metrics",
            "Run a PromQL query against Floor's metrics (current value, or over a range).",
            schema::<MetricsParam>(),
        ),
        (
            "alerts",
            "Alerts firing now and recently, and the alert rules.",
            no_args(),
        ),
        (
            "audit_log",
            "The audit log: who changed what, newest first; the last 30 days unless `since` says.",
            schema::<AuditParam>(),
        ),
        (
            "list_releases",
            "Firmware and model releases, with their rollouts.",
            no_args(),
        ),
        (
            "queues",
            "Job queues: waiting, running, failed and dead jobs per queue.",
            no_args(),
        ),
        (
            "read_api",
            "Read any Floor API endpoint under /v1 (GET only), e.g. a project's devices, keys or users.",
            schema::<ReadParam>(),
        ),
        (
            PROPOSE,
            "Propose one change to Floor (a POST, PUT, PATCH or DELETE under /v1). Nothing happens until the operator approves the card; then it runs as them and is audited.",
            schema::<ProposeParam>(),
        ),
    ];
    if customer {
        defs.retain(|(name, ..)| !FLOOR_WIDE.contains(name));
        defs.push((
            "project_alerts",
            "Alerts about one project, firing now and recently, and the rules that watch it.",
            schema::<ProjectParam>(),
        ));
    }
    defs.into_iter()
        .filter_map(|(name, description, params)| {
            ToolName::new(name)
                .ok()
                .map(|n| ToolDefinition::new(n, description, params))
        })
        .collect()
}

fn args<T: DeserializeOwned>(v: &Map<String, Value>) -> std::result::Result<T, String> {
    serde_json::from_value(Value::Object(v.clone())).map_err(|e| format!("bad arguments: {e}"))
}

fn str_arg<'a>(v: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

/// An API path the assistant may use: under /v1, and not the assistant itself.
fn api_path(path: &str) -> std::result::Result<(), String> {
    if !path.starts_with("/v1/")
        || path.contains("..")
        || path.contains('#')
        || path.starts_with("/v1/assistant")
    {
        return Err("path is a Floor API path under /v1/, e.g. /v1/projects".into());
    }
    Ok(())
}

/// The console's line for a read the assistant made.
pub fn label(name: &str, a: &Map<String, Value>) -> String {
    let project = str_arg(a, "project");
    match name {
        "search_docs" => format!(
            "Searched the docs for “{}”",
            short(str_arg(a, "query").unwrap_or(""), 60)
        ),
        "read_doc" => format!("Read the docs: {}", str_arg(a, "path").unwrap_or("index")),
        "whoami" => "Checked who you are".into(),
        "list_projects" => "Looked at the projects".into(),
        "get_project" => format!("Looked at project {}", project.unwrap_or("?")),
        "list_deployments" => match project {
            Some(p) => format!("Looked at {p}'s deployments"),
            None => "Looked at deployments".into(),
        },
        "get_deployment" => format!(
            "Looked at deployment {}",
            short(str_arg(a, "id").unwrap_or("?"), 12)
        ),
        "search_logs" => {
            let minutes = a.get("minutes").and_then(Value::as_u64).unwrap_or(60);
            let when = if minutes.is_multiple_of(60) && minutes >= 120 {
                format!("last {} hours", minutes / 60)
            } else {
                format!("last {minutes} min")
            };
            match str_arg(a, "query") {
                Some(q) => format!("Searched the logs for “{}”, {when}", short(q, 50)),
                None => format!("Looked at the logs, {when}"),
            }
        }
        "query_metrics" => format!(
            "Looked at metrics: {}",
            short(str_arg(a, "query").unwrap_or(""), 60)
        ),
        "alerts" => "Looked at alerts".into(),
        "project_alerts" => format!("Looked at {}'s alerts", project.unwrap_or("?")),
        "audit_log" => "Looked at the audit log".into(),
        "list_releases" => "Looked at releases".into(),
        "queues" => "Looked at job queues".into(),
        "read_api" => format!(
            "Looked at {}",
            short(
                str_arg(a, "path").unwrap_or("?").trim_start_matches("/v1"),
                70
            )
        ),
        other => format!("Used {other}"),
    }
}

/// What a read tool asks of Floor: an API path, or an answer from the docs.
enum Read {
    Get(String),
    Answer(String, bool),
}

fn read_request(name: &str, a: &Map<String, Value>) -> std::result::Result<Read, String> {
    Ok(Read::Get(match name {
        "search_docs" => {
            let p: SearchDocsParam = args(a)?;
            let hits = floor_docs::search(&p.query, p.limit.unwrap_or(8).clamp(1, 20) as usize);
            return Ok(Read::Answer(
                serde_json::to_string_pretty(&hits).unwrap_or_else(|_| "[]".into()),
                true,
            ));
        }
        "read_doc" => {
            let p: ReadDocParam = args(a)?;
            return Ok(match floor_docs::page_markdown(&p.path) {
                Some(md) => Read::Answer(md, true),
                None => Read::Answer(
                    format!(
                        "no docs page {:?}: search_docs gives the paths, and every page is at {}",
                        p.path,
                        floor_docs::FLOOR_DOCS
                    ),
                    false,
                ),
            });
        }
        "whoami" => "/v1/auth/me".into(),
        "list_projects" => "/v1/projects".into(),
        "get_project" => {
            let p: ProjectParam = args(a)?;
            format!("/v1/projects/{}", enc(&p.project))
        }
        "list_deployments" => crate::deployments_path(args(a)?),
        "project_alerts" => {
            let p: ProjectParam = args(a)?;
            format!("/v1/projects/{}/alerts", enc(&p.project))
        }
        "get_deployment" => {
            let p: DeploymentParam = args(a)?;
            format!(
                "/v1/projects/{}/deployments/{}",
                enc(&p.project),
                enc(&p.id)
            )
        }
        "search_logs" => crate::logs_path(args(a)?),
        "query_metrics" => {
            let p: MetricsParam = args(a)?;
            match p.minutes {
                Some(m) => format!(
                    "/v1/metrics/query_range{}",
                    qs(&[("query", Some(p.query)), ("minutes", Some(m.to_string()))])
                ),
                None => format!("/v1/metrics/query{}", qs(&[("query", Some(p.query))])),
            }
        }
        "alerts" => "/v1/alerts".into(),
        "audit_log" => {
            let p: AuditParam = args(a)?;
            let since = p.since.or_else(|| {
                (time::OffsetDateTime::now_utc() - time::Duration::days(30))
                    .format(&time::format_description::well_known::Rfc3339)
                    .ok()
            });
            format!(
                "/v1/audit{}",
                qs(&[
                    ("q", p.q),
                    ("project", p.project),
                    ("actor", p.actor),
                    ("since", since),
                    ("until", p.until),
                    ("result", p.result),
                    ("limit", Some(p.limit.unwrap_or(50).to_string())),
                ])
            )
        }
        "list_releases" => "/v1/releases".into(),
        "queues" => "/v1/queues".into(),
        "read_api" => {
            let p: ReadParam = args(a)?;
            api_path(&p.path)?;
            p.path
        }
        other => return Err(format!("there is no tool {other:?}")),
    }))
}

/// A proposal from the model's call, checked; `Err` says what to fix.
fn proposal(call: &ToolCall) -> std::result::Result<Proposal, String> {
    let p: ProposeParam = args(&call.function.arguments)?;
    let method = p.method.to_ascii_uppercase();
    if !["POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
        return Err(format!(
            "method is POST, PUT, PATCH or DELETE (read with read_api), not {}",
            p.method
        ));
    }
    api_path(&p.path)?;
    if p.title.trim().is_empty() || p.action.trim().is_empty() {
        return Err("give the card a title and a button (action)".into());
    }
    Ok(Proposal {
        id: call.id.to_string(),
        title: short(p.title.trim(), 120),
        explain: short(p.explain.trim(), 600),
        action: short(p.action.trim(), 32),
        method,
        path: p.path,
        body: p.body.filter(|b| !b.is_null()),
        status: "pending".into(),
        result: None,
    })
}

fn tool_result(call: &ToolCall, text: impl Into<String>, is_error: bool) -> UserContent {
    UserContent::ToolResult(ToolResult {
        is_error,
        ..call.result(vec![ToolResultContent::text(text)])
    })
}

fn result_id(c: &UserContent) -> Option<String> {
    match c {
        UserContent::ToolResult(r) => Some(r.call.to_string()),
        _ => None,
    }
}

/// The conversation as the console shows it.
pub fn items(messages: &[Message], proposals: &HashMap<String, Proposal>) -> Vec<Item> {
    let mut out = Vec::new();
    for m in messages {
        match m {
            Message::User { content } => {
                for c in content {
                    if let UserContent::Text(t) = c
                        && !t.text().starts_with(CONTEXT)
                    {
                        out.push(Item::Question {
                            text: t.text().to_owned(),
                        });
                    }
                }
            }
            Message::Assistant(a) => {
                for c in &a.content {
                    match c {
                        AssistantContent::Text(t) if !t.text().trim().is_empty() => {
                            out.push(Item::Answer {
                                text: t.text().to_owned(),
                            });
                        }
                        AssistantContent::ToolCall(call) => {
                            let name = call.function.name.as_str();
                            if name == PROPOSE {
                                if let Some(p) = proposals.get(&call.id.to_string()) {
                                    out.push(Item::Proposal(p.clone()));
                                }
                            } else {
                                out.push(Item::Looked {
                                    label: label(name, &call.function.arguments),
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::System { .. } => {}
        }
    }
    out
}

// --- storage ---------------------------------------------------------------------------------

/// The signed-in operator; `None` is the admin token.
fn owner(p: &Principal) -> Option<Uuid> {
    match p {
        Principal::Operator { user_id, .. } | Principal::Member { user_id, .. } => Some(*user_id),
        _ => None,
    }
}

impl Assistant {
    async fn caller(&self, headers: &HeaderMap) -> Result<Principal> {
        let token = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        auth::operator(&self.identity, token, Access::Read, Reach::Any).await
    }

    fn backend(&self) -> Result<Backend> {
        self.config.backend().map_err(Error::invalid)
    }

    /// The conversation's project, if the caller owns it.
    async fn owned(&self, id: Uuid, owner: Option<Uuid>) -> Result<(String, Option<String>)> {
        sqlx::query_as(
            "SELECT title, project FROM assistant.conversations \
             WHERE id = $1 AND user_id IS NOT DISTINCT FROM $2",
        )
        .bind(id)
        .bind(owner)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| Error::not_found("no such conversation"))
    }

    fn take(&self, id: Uuid) -> Result<Busy> {
        let mut set = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if !set.insert(id) {
            return Err(Error::conflict(
                "the assistant is still answering in this conversation",
            ));
        }
        Ok(Busy {
            set: self.busy.clone(),
            id,
        })
    }

    fn is_busy(&self, id: Uuid) -> bool {
        self.busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&id)
    }

    async fn messages(&self, conv: Uuid) -> Result<Vec<Message>> {
        let rows: Vec<(Value,)> = sqlx::query_as(
            "SELECT content FROM assistant.messages WHERE conversation_id = $1 ORDER BY seq",
        )
        .bind(conv)
        .fetch_all(&self.db)
        .await?;
        rows.into_iter()
            .map(|(v,)| serde_json::from_value(v).map_err(|e| Error::Internal(e.into())))
            .collect()
    }

    async fn last(&self, conv: Uuid) -> Result<Option<(i32, Message)>> {
        let row: Option<(i32, Value)> = sqlx::query_as(
            "SELECT seq, content FROM assistant.messages WHERE conversation_id = $1 \
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(conv)
        .fetch_optional(&self.db)
        .await?;
        row.map(|(seq, v)| {
            serde_json::from_value(v)
                .map(|m| (seq, m))
                .map_err(|e| Error::Internal(e.into()))
        })
        .transpose()
    }

    /// Add a message. User content after a user message joins it, so roles alternate.
    async fn push(&self, conv: Uuid, msg: Message) -> Result<()> {
        let json = |m: &Message| serde_json::to_value(m).map_err(|e| Error::Internal(e.into()));
        if let Message::User { content: new } = &msg
            && let Some((seq, Message::User { mut content })) = self.last(conv).await?
        {
            content.extend(new.iter().cloned());
            sqlx::query(
                "UPDATE assistant.messages SET content = $3 WHERE conversation_id = $1 AND seq = $2",
            )
            .bind(conv)
            .bind(seq)
            .bind(json(&Message::User { content })?)
            .execute(&self.db)
            .await?;
        } else {
            let role = match &msg {
                Message::Assistant(_) => "assistant",
                _ => "user",
            };
            sqlx::query(
                "INSERT INTO assistant.messages (conversation_id, seq, role, content) \
                 SELECT $1, COALESCE(MAX(seq) + 1, 0), $2, $3 FROM assistant.messages \
                 WHERE conversation_id = $1",
            )
            .bind(conv)
            .bind(role)
            .bind(json(&msg)?)
            .execute(&self.db)
            .await?;
        }
        sqlx::query("UPDATE assistant.conversations SET updated_at = now() WHERE id = $1")
            .bind(conv)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    async fn proposals(&self, conv: Uuid) -> Result<HashMap<String, Proposal>> {
        type Row = (
            String,
            String,
            Option<Value>,
            String,
            String,
            String,
            String,
            Option<String>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT tool_use_id, method || ' ' || path, body, title, explain, action, status, result \
             FROM assistant.proposals WHERE conversation_id = $1",
        )
        .bind(conv)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, call, body, title, explain, action, status, result)| {
                let (method, path) = call.split_once(' ').unwrap_or(("", &call));
                let p = Proposal {
                    id: id.clone(),
                    title,
                    explain,
                    action,
                    method: method.to_owned(),
                    path: path.to_owned(),
                    body,
                    status,
                    result: result.map(|r| short(&r, 300)),
                };
                (id, p)
            })
            .collect())
    }

    async fn waiting(&self, conv: Uuid) -> Result<Vec<UserContent>> {
        let (v,): (Value,) =
            sqlx::query_as("SELECT waiting FROM assistant.conversations WHERE id = $1")
                .bind(conv)
                .fetch_one(&self.db)
                .await?;
        serde_json::from_value(v).map_err(|e| Error::Internal(e.into()))
    }

    async fn set_waiting(&self, conv: Uuid, results: &[UserContent]) -> Result<()> {
        let v = serde_json::to_value(results).map_err(|e| Error::Internal(e.into()))?;
        sqlx::query("UPDATE assistant.conversations SET waiting = $2 WHERE id = $1")
            .bind(conv)
            .bind(v)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    async fn pending(&self, conv: Uuid) -> Result<i64> {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM assistant.proposals WHERE conversation_id = $1 AND status = 'pending'",
        )
        .bind(conv)
        .fetch_one(&self.db)
        .await?;
        Ok(n)
    }

    /// Before a new question: proposals still waiting are set aside (nothing changes), and every
    /// call of the last turn gets its result, so the model sees a whole conversation.
    async fn settle(&self, conv: Uuid) -> Result<()> {
        const MOVED_ON: &str =
            "The operator asked something else instead of deciding; nothing was changed.";
        sqlx::query(
            "UPDATE assistant.proposals SET status = 'declined', result = $2, decided_at = now() \
             WHERE conversation_id = $1 AND status = 'pending'",
        )
        .bind(conv)
        .bind(MOVED_ON)
        .execute(&self.db)
        .await?;
        let mut results = self.waiting(conv).await?;
        if let Some((_, Message::Assistant(a))) = self.last(conv).await? {
            let answered: HashSet<String> = results.iter().filter_map(result_id).collect();
            for call in a.tool_calls() {
                if !answered.contains(&call.id.to_string()) {
                    let why = if call.function.name.as_str() == PROPOSE {
                        MOVED_ON
                    } else {
                        "Not run: the turn stopped first."
                    };
                    results.push(tool_result(call, why, true));
                }
            }
        }
        self.set_waiting(conv, &[]).await?;
        if !results.is_empty() {
            self.push(conv, Message::User { content: results }).await?;
        }
        Ok(())
    }
}

/// Holds a conversation's turn; dropping it lets the next one in.
struct Busy {
    set: Arc<Mutex<HashSet<Uuid>>>,
    id: Uuid,
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.set
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

// --- a turn ----------------------------------------------------------------------------------

type Tx = mpsc::Sender<Value>;

async fn send(tx: &Tx, v: Value) {
    // The console may have gone; the turn goes on and is stored.
    let _ = tx.send(v).await;
}

async fn send_item(tx: &Tx, item: &Item) {
    send(tx, json!({ "type": "item", "item": item })).await;
}

/// The question as stored: the page note (hidden in the console), then the operator's words.
fn question(project: Option<&str>, page: &Page, text: &str) -> Message {
    let today = time::OffsetDateTime::now_utc().date();
    let place = match (page.title.as_deref(), page.path.as_deref()) {
        (Some(t), Some(p)) => format!("the page “{t}” ({p})"),
        (Some(t), None) => format!("the page “{t}”"),
        (None, Some(p)) => format!("the page {p}"),
        (None, None) => "the console".into(),
    };
    let scope = match project {
        Some(p) => format!("in project `{p}`"),
        None => "on Floor's own pages (no project)".into(),
    };
    Message::User {
        content: vec![
            UserContent::text(format!(
                "{CONTEXT}The operator is on {place}, {scope}. Today is {today}.</context>"
            )),
            UserContent::text(text.trim().to_owned()),
        ],
    }
}

/// What the provider said went wrong, as Floor's error.
fn provider_error(provider: Provider, e: ProviderError) -> Error {
    let (status, body) = match &e {
        ProviderError::ProviderResponse(r) | ProviderError::InvalidAuthentication(r) => {
            (r.status.map(|s| s.as_u16()), r.body.clone())
        }
        _ => (None, e.to_string()),
    };
    let message: String = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or(body)
        .chars()
        .take(300)
        .collect();
    let name = provider.name();
    match (status, &e) {
        (Some(429), _) => Error::TooManyRequests(format!("{name} is rate limiting: {message}")),
        (_, ProviderError::InvalidAuthentication(_)) | (Some(401 | 403), _) => {
            let (setting, env) = provider.key_setting();
            Error::invalid(format!(
                "{name} refused floord's API key; check {env} in /etc/floor/floord.env ({setting})"
            ))
        }
        (Some(s), _) => Error::Upstream(format!("{name} answered {s}: {message}")),
        (None, _) => Error::Upstream(format!("{name}: {message}")),
    }
}

impl Assistant {
    /// Run the model until it answers, stops for the operator, or runs out of steps.
    async fn turn(&self, conv: Uuid, headers: &HeaderMap, tx: &Tx) -> Result<()> {
        let backend = self.backend()?;
        let provider = backend.provider;
        let client = backend.client();
        let customer = matches!(self.caller(headers).await?, Principal::Member { .. });
        let preamble = if customer {
            format!("{SYSTEM}{CUSTOMER}")
        } else {
            SYSTEM.to_owned()
        };
        for _ in 0..MAX_STEPS {
            let history = self.messages(conv).await?;
            let Some((last, before)) = history.split_last() else {
                return Ok(());
            };
            let req = backend.request(
                CompletionRequest::new(last.clone())
                    .messages(before.iter().cloned())
                    .preamble(preamble.clone())
                    .tools(tools(customer))
                    .max_tokens(self.config.max_tokens),
            );
            let mut stream = client
                .stream(req)
                .map_err(|e| provider_error(provider, e))?;
            while let Some(item) = stream.next().await {
                match item {
                    Ok(StreamItem::Event(StreamEvent::Text { text, .. })) => {
                        send(tx, json!({ "type": "text", "text": text })).await;
                    }
                    Ok(StreamItem::Event(StreamEvent::End {
                        content: AssistantContent::Text(_),
                        ..
                    })) => send(tx, json!({ "type": "text_end" })).await,
                    Ok(_) => {}
                    // `finish` hands back the same error.
                    Err(_) => break,
                }
            }
            let resp = stream
                .finish()
                .await
                .map_err(|e| provider_error(provider, e))?;
            sqlx::query(
                "UPDATE assistant.conversations SET input_tokens = input_tokens + $2, \
                 output_tokens = output_tokens + $3 WHERE id = $1",
            )
            .bind(conv)
            .bind(resp.usage.input_tokens.unwrap_or(0) as i64)
            .bind(resp.usage.output_tokens.unwrap_or(0) as i64)
            .execute(&self.db)
            .await?;
            let Some(msg) = resp.message() else {
                send_item(
                    tx,
                    &Item::Note {
                        text: "No answer came back. Try asking again.".into(),
                    },
                )
                .await;
                return Ok(());
            };
            self.push(conv, msg).await?;
            match resp.stop() {
                StopReason::ToolUse => {}
                StopReason::Stop | StopReason::Aborted(_) => return Ok(()),
                StopReason::Length => {
                    let text =
                        "The answer ran too long and was cut. Ask for less, or one part at a time.";
                    send_item(tx, &Item::Note { text: text.into() }).await;
                    return Ok(());
                }
                StopReason::Error(why) => {
                    let text = format!("The model stopped: {}", short(&why, 200));
                    send_item(tx, &Item::Note { text }).await;
                    return Ok(());
                }
                // Newer stop reasons: end the turn.
                _ => return Ok(()),
            }
            let calls: Vec<ToolCall> = resp.tool_calls().cloned().collect();
            let mut results = Vec::new();
            let mut proposed = false;
            for call in &calls {
                let name = call.function.name.as_str();
                if name == PROPOSE {
                    match proposal(call) {
                        Ok(p) => {
                            sqlx::query(
                                "INSERT INTO assistant.proposals (conversation_id, tool_use_id, method, \
                                 path, body, title, explain, action) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                            )
                            .bind(conv)
                            .bind(&p.id)
                            .bind(&p.method)
                            .bind(&p.path)
                            .bind(&p.body)
                            .bind(&p.title)
                            .bind(&p.explain)
                            .bind(&p.action)
                            .execute(&self.db)
                            .await?;
                            send_item(tx, &Item::Proposal(p)).await;
                            proposed = true;
                        }
                        Err(why) => results.push(tool_result(call, why, true)),
                    }
                    continue;
                }
                send_item(
                    tx,
                    &Item::Looked {
                        label: label(name, &call.function.arguments),
                    },
                )
                .await;
                let (text, ok) = match read_request(name, &call.function.arguments) {
                    Ok(Read::Answer(text, ok)) => (text, ok),
                    Ok(Read::Get(path)) => {
                        match forward(
                            &self.api,
                            headers,
                            AGENT,
                            Method::GET,
                            &path,
                            None,
                            MAX_RESULT,
                        )
                        .await
                        {
                            Ok(a) => (a.text, a.ok),
                            Err(e) => (e, false),
                        }
                    }
                    Err(why) => (why, false),
                };
                results.push(tool_result(call, text, !ok));
            }
            if proposed {
                // The reads' results wait with the proposals' until the operator decides.
                self.set_waiting(conv, &results).await?;
                return Ok(());
            }
            self.push(conv, Message::User { content: results }).await?;
        }
        let text = format!("I stopped after {MAX_STEPS} steps. Ask me to go on if you want more.");
        send_item(tx, &Item::Note { text }).await;
        Ok(())
    }

    /// Run `work` in the background, streaming what it sends; the turn finishes even if the
    /// console goes away.
    fn stream<F, Fut>(&self, conv: Uuid, busy: Busy, work: F) -> Events
    where
        F: FnOnce(Tx) -> Fut,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel::<Value>(256);
        let s = self.clone();
        let done = tx.clone();
        let work = work(tx);
        tokio::spawn(async move {
            let _busy = busy;
            if let Err(e) = work.await {
                let message = match &e {
                    Error::Internal(err) => {
                        tracing::error!(error = ?err, %conv, "assistant turn failed");
                        "Something went wrong on Floor's side; the log has the details.".to_owned()
                    }
                    other => other.to_string(),
                };
                send(&done, json!({ "type": "error", "message": message })).await;
            }
            let waiting = s.pending(conv).await.unwrap_or(0) > 0;
            send(&done, json!({ "type": "done", "waiting": waiting })).await;
        });
        let events: futures_util::stream::BoxStream<
            'static,
            std::result::Result<Event, Infallible>,
        > = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv()
                .await
                .map(|v| (Ok(Event::default().data(v.to_string())), rx))
        })
        .boxed();
        Sse::new(events).keep_alive(KeepAlive::default())
    }
}

type Events = Sse<
    KeepAliveStream<
        futures_util::stream::BoxStream<'static, std::result::Result<Event, Infallible>>,
    >,
>;

// --- handlers --------------------------------------------------------------------------------

async fn status(State(s): State<Assistant>, headers: HeaderMap) -> Result<Json<Status>> {
    s.caller(&headers).await?;
    let backend = s.config.backend();
    Ok(Json(Status {
        enabled: backend.is_ok(),
        model: s.config.model.clone(),
        provider: route(&s.config.model).ok().map(|(p, _)| p),
        reason: backend.err(),
    }))
}

async fn list(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Json<Value>> {
    let p = s.caller(&headers).await?;
    let rows: Vec<(Uuid, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, title, project, \
         to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
         FROM assistant.conversations WHERE user_id IS NOT DISTINCT FROM $1 \
         AND ($2::text IS NULL OR project IS NOT DISTINCT FROM NULLIF($2, '')) \
         ORDER BY updated_at DESC LIMIT 30",
    )
    .bind(owner(&p))
    .bind(q.project)
    .fetch_all(&s.db)
    .await?;
    let conversations: Vec<Summary> = rows
        .into_iter()
        .map(|(id, title, project, updated_at)| Summary {
            id,
            title,
            project,
            updated_at,
        })
        .collect();
    Ok(Json(json!({ "conversations": conversations })))
}

async fn show(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Conversation>> {
    let p = s.caller(&headers).await?;
    let (title, project) = s.owned(id, owner(&p)).await?;
    let messages = s.messages(id).await?;
    let proposals = s.proposals(id).await?;
    Ok(Json(Conversation {
        id,
        title,
        project,
        items: items(&messages, &proposals),
        busy: s.is_busy(id),
    }))
}

async fn remove(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let p = s.caller(&headers).await?;
    s.owned(id, owner(&p)).await?;
    let _busy = s.take(id)?;
    sqlx::query("DELETE FROM assistant.conversations WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn check_question(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err(Error::invalid("ask something"));
    }
    if text.len() > MAX_QUESTION {
        return Err(Error::invalid(format!(
            "a question is at most {MAX_QUESTION} bytes"
        )));
    }
    Ok(())
}

async fn start(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> Result<Events> {
    let p = s.caller(&headers).await?;
    s.backend()?;
    check_question(&body.message)?;
    if let Principal::Member { user_id, .. } = &p {
        let asked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM assistant.messages m \
               JOIN assistant.conversations c ON c.id = m.conversation_id \
              WHERE c.user_id = $1 AND m.role = 'user' AND m.at > now() - interval '1 day' \
                AND m.content::text LIKE $2",
        )
        .bind(user_id)
        .bind(format!("%{CONTEXT}%"))
        .fetch_one(&s.db)
        .await?;
        if asked >= CUSTOMER_QUESTIONS_PER_DAY {
            return Err(Error::TooManyRequests(format!(
                "that's {CUSTOMER_QUESTIONS_PER_DAY} questions today; ask again tomorrow"
            )));
        }
    }
    let project = body.project.filter(|p| !p.is_empty());
    let id = Uuid::now_v7();
    let title = short(body.message.trim().lines().next().unwrap_or(""), 60);
    sqlx::query(
        "INSERT INTO assistant.conversations (id, user_id, project, title) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(owner(&p))
    .bind(&project)
    .bind(&title)
    .execute(&s.db)
    .await?;
    let busy = s.take(id)?;
    let first = question(project.as_deref(), &body.page, &body.message);
    let text = body.message.trim().to_owned();
    let w = s.clone();
    Ok(s.stream(id, busy, move |tx| async move {
        let head = json!({ "type": "conversation", "id": id, "title": title, "project": project });
        send(&tx, head).await;
        send_item(&tx, &Item::Question { text }).await;
        w.push(id, first).await?;
        w.turn(id, &headers, &tx).await
    }))
}

async fn ask(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<AskBody>,
) -> Result<Events> {
    let p = s.caller(&headers).await?;
    s.backend()?;
    check_question(&body.message)?;
    let (_, project) = s.owned(id, owner(&p)).await?;
    let busy = s.take(id)?;
    let next = question(project.as_deref(), &body.page, &body.message);
    let text = body.message.trim().to_owned();
    let w = s.clone();
    Ok(s.stream(id, busy, move |tx| async move {
        send_item(&tx, &Item::Question { text }).await;
        // Cards left undecided are set aside: tell the console.
        let before = w.proposals(id).await?;
        w.settle(id).await?;
        for (pid, p) in w.proposals(id).await? {
            if before.get(&pid).is_some_and(|b| b.status != p.status) {
                send_item(&tx, &Item::Proposal(p)).await;
            }
        }
        w.push(id, next).await?;
        w.turn(id, &headers, &tx).await
    }))
}

async fn decide(
    State(s): State<Assistant>,
    headers: HeaderMap,
    Path((id, call)): Path<(Uuid, String)>,
    Json(d): Json<Decision>,
) -> Result<Events> {
    let p = s.caller(&headers).await?;
    s.owned(id, owner(&p)).await?;
    let busy = s.take(id)?;
    let row: Option<(String, String, Option<Value>, String)> = sqlx::query_as(
        "SELECT method, path, body, status FROM assistant.proposals \
         WHERE conversation_id = $1 AND tool_use_id = $2",
    )
    .bind(id)
    .bind(&call)
    .fetch_optional(&s.db)
    .await?;
    let (method, path, body, status) = row.ok_or_else(|| Error::not_found("no such proposal"))?;
    if status != "pending" {
        return Err(Error::conflict(format!("this change was already {status}")));
    }
    // The model's call it answers: in the last turn, which is still waiting.
    let tool_call = match s.last(id).await? {
        Some((_, Message::Assistant(a))) => {
            a.tool_calls().find(|c| c.id.to_string() == call).cloned()
        }
        _ => None,
    }
    .ok_or_else(|| Error::conflict("this proposal is no longer waiting"))?;
    let (status, result, failed) = if d.approve {
        let method = Method::from_bytes(method.as_bytes())
            .map_err(|_| Error::Internal(anyhow::anyhow!("stored method {method:?}")))?;
        match forward(
            &s.api,
            &headers,
            AGENT,
            method,
            &path,
            body.as_ref(),
            MAX_RESULT,
        )
        .await
        {
            Ok(a) if a.ok => ("approved", a.text, false),
            Ok(a) => ("failed", a.text, true),
            Err(e) => ("failed", e, true),
        }
    } else {
        (
            "declined",
            "The operator said not now. Nothing was changed.".to_owned(),
            false,
        )
    };
    sqlx::query(
        "UPDATE assistant.proposals SET status = $3, result = $4, decided_at = now() \
         WHERE conversation_id = $1 AND tool_use_id = $2",
    )
    .bind(id)
    .bind(&call)
    .bind(status)
    .bind(&result)
    .execute(&s.db)
    .await?;
    let w = s.clone();
    Ok(s.stream(id, busy, move |tx| async move {
        if let Some(p) = w.proposals(id).await?.remove(&call) {
            send_item(&tx, &Item::Proposal(p)).await;
        }
        let mut waiting = w.waiting(id).await?;
        let said = if status == "approved" {
            format!("The operator approved it. Floor answered: {result}")
        } else {
            result
        };
        waiting.push(tool_result(&tool_call, said, failed));
        if w.pending(id).await? > 0 {
            return w.set_waiting(id, &waiting).await;
        }
        // Every card of the turn is decided: the model goes on with all the results.
        w.set_waiting(id, &[]).await?;
        w.push(id, Message::User { content: waiting }).await?;
        w.turn(id, &headers, &tx).await
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(model: &str, anthropic: Option<&str>, openai: Option<&str>) -> AssistantConfig {
        AssistantConfig {
            anthropic: Endpoint {
                api_key: anthropic.map(str::to_owned),
                base_url: "https://api.anthropic.com".into(),
            },
            openai: Endpoint {
                api_key: openai.map(str::to_owned),
                base_url: "https://api.openai.com/v1".into(),
            },
            model: model.into(),
            fallbacks: true,
            max_tokens: 16_000,
        }
    }

    #[test]
    fn the_model_name_picks_the_provider() {
        assert_eq!(
            route("claude-opus-5-5"),
            Ok((Provider::Anthropic, "claude-opus-5-5"))
        );
        assert_eq!(
            route("anthropic/kimi-k2"),
            Ok((Provider::Anthropic, "kimi-k2"))
        );
        assert_eq!(route("openai/gpt-5"), Ok((Provider::OpenAi, "gpt-5")));
        // A local model's name keeps its own slashes and colons.
        assert_eq!(
            route("openai/meta-llama/llama-3.3-70b:free"),
            Ok((Provider::OpenAi, "meta-llama/llama-3.3-70b:free"))
        );
        for bad in ["gpt-5", "openai/", "anthropic/ ", ""] {
            let e = route(bad).unwrap_err();
            assert!(e.contains("openai/<model>"), "{bad}: {e}");
        }
    }

    #[test]
    fn anthropic_with_fallbacks_for_the_models_that_take_them() {
        let b = config("claude-opus-5-5", Some("sk-ant"), None)
            .backend()
            .unwrap();
        assert_eq!(b.provider, Provider::Anthropic);
        assert_eq!(b.model, "claude-opus-5-5");
        assert_eq!(b.base_url, "https://api.anthropic.com");
        assert!(b.fallbacks);

        let b = config("claude-haiku-5-5", Some("sk-ant"), None)
            .backend()
            .unwrap();
        assert!(!b.fallbacks);

        let mut off = config("claude-opus-5-5", Some("sk-ant"), None);
        off.fallbacks = false;
        assert!(!off.backend().unwrap().fallbacks);

        // An Anthropic-compatible endpoint serving another model.
        let mut compat = config("anthropic/kimi-k2", Some("sk-other"), None);
        compat.anthropic.base_url = "https://api.moonshot.ai/anthropic".into();
        let b = compat.backend().unwrap();
        assert_eq!(b.model, "kimi-k2");
        assert_eq!(b.base_url, "https://api.moonshot.ai/anthropic");
        assert!(!b.fallbacks);
    }

    #[test]
    fn openai_compatible_never_gets_anthropic_extras() {
        let mut c = config("openai/claude-opus-5-5", None, Some("sk-openai"));
        c.openai.base_url = "http://127.0.0.1:11434/v1".into();
        let b = c.backend().unwrap();
        assert_eq!(b.provider, Provider::OpenAi);
        assert_eq!(b.model, "claude-opus-5-5");
        assert_eq!(b.api_key, "sk-openai");
        assert_eq!(b.base_url, "http://127.0.0.1:11434/v1");
        assert!(!b.fallbacks);
        let req = b.request(CompletionRequest::new(Message::user("hi")));
        assert!(req.options.reasoning.is_none());
        assert!(req.options.cache.is_none());
    }

    #[test]
    fn a_missing_key_names_the_setting_and_never_the_other_key() {
        let e = config("openai/gpt-5", Some("sk-ant-secret"), None)
            .backend()
            .unwrap_err();
        assert!(e.contains("FLOORD_AI__OPENAI_API_KEY"), "{e}");
        assert!(e.contains("ai.openai_base_url"), "{e}");
        assert!(e.contains("https://api.openai.com/v1"), "{e}");
        assert!(!e.contains("sk-ant-secret"), "{e}");

        let e = config("claude-opus-5-5", None, Some("sk-openai"))
            .backend()
            .unwrap_err();
        assert!(e.contains("FLOORD_AI__ANTHROPIC_API_KEY"), "{e}");
        assert!(e.contains("ai.anthropic_base_url"), "{e}");
        assert!(e.contains("openai/<model>"), "{e}");

        // An empty key line counts as none.
        let e = config("claude-opus-5-5", Some(" "), None)
            .backend()
            .unwrap_err();
        assert!(e.contains("FLOORD_AI__ANTHROPIC_API_KEY"), "{e}");

        let mut c = config("openai/gpt-5", None, Some("sk-openai"));
        c.openai.base_url = String::new();
        let e = c.backend().unwrap_err();
        assert!(e.contains("ai.openai_base_url"), "{e}");
    }
}
