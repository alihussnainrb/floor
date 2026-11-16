//! Hosted model providers through Rig (rig.rs): Anthropic's Messages API, and any
//! OpenAI-compatible Chat Completions endpoint (OpenAI, Groq, a local Ollama, …).

use floor::api::{ChatRequest, TokenUsage};
use floor_core::{Error, Result};
use rig_core::ProviderError;
use rig_core::completion::options::{Effort, Reasoning};
use rig_core::completion::{CompletionRequest, CompletionResponse, Message};
use rig_core::providers::anthropic::AnthropicConfig;
use rig_core::providers::anthropic::extension::{
    AnthropicOptions, Fallbacks, SERVER_SIDE_FALLBACK_BETA,
};
use rig_core::providers::openai::OpenAIConfig;

/// Claude models that take `fallbacks: "default"`: a declined request is answered by a model
/// Anthropic picks for the refusal's category.
const FALLBACK_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-sonnet-5-5",
];

pub(crate) struct Answer {
    pub text: String,
    pub model: String,
    pub stop_reason: Option<String>,
    pub usage: TokenUsage,
}

fn effort(e: &str) -> Result<Effort> {
    Ok(match e {
        "low" => Effort::Low,
        "medium" => Effort::Medium,
        "high" => Effort::High,
        "xhigh" => Effort::XHigh,
        "max" => Effort::Max,
        other => {
            return Err(Error::invalid(format!(
                "effort is low, medium, high, xhigh or max, not {other:?}"
            )));
        }
    })
}

/// The conversation as Rig's request: Rig's `new` takes the prompt (the last message) and
/// `messages` puts the history before it.
fn request(req: &ChatRequest, max_tokens: u32) -> Result<CompletionRequest> {
    let mut messages = req
        .messages
        .iter()
        .map(|m| match m.role.as_str() {
            "assistant" => Ok(Message::assistant(m.content.clone())),
            "user" => Ok(Message::user(m.content.clone())),
            other => Err(Error::invalid(format!(
                "message roles are user and assistant, not {other:?}"
            ))),
        })
        .collect::<Result<Vec<_>>>()?;
    let prompt = messages
        .pop()
        .ok_or_else(|| Error::invalid("send at least one message"))?;
    let mut r = CompletionRequest::new(prompt)
        .messages(messages)
        .max_tokens(u64::from(max_tokens));
    if let Some(s) = &req.system {
        r = r.preamble(s.clone());
    }
    if let Some(e) = &req.effort {
        r = r.reasoning(Reasoning::Effort(effort(e)?));
    }
    Ok(r)
}

fn answer(resp: CompletionResponse, model: &str) -> Answer {
    Answer {
        text: resp.text(),
        model: resp.model().unwrap_or(model).to_owned(),
        stop_reason: resp
            .finish_reason()
            .and_then(|f| serde_json::to_value(f).ok())
            .and_then(|v| v.as_str().map(str::to_owned)),
        usage: TokenUsage {
            input_tokens: resp.usage.input_tokens.unwrap_or(0) as i64,
            output_tokens: resp.usage.output_tokens.unwrap_or(0) as i64,
        },
    }
}

/// What the provider said went wrong, as Floor's error.
fn provider_error(provider: &str, e: ProviderError) -> Error {
    let (status, body) = match &e {
        ProviderError::ProviderResponse(r) | ProviderError::InvalidAuthentication(r) => {
            (r.status.map(|s| s.as_u16()), r.body.clone())
        }
        _ => (None, e.to_string()),
    };
    let message: String = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or(body)
        .chars()
        .take(500)
        .collect();
    match (status, &e) {
        (Some(429), _) => Error::TooManyRequests(format!("{provider} is rate limiting: {message}")),
        (_, ProviderError::InvalidAuthentication(_)) | (Some(401 | 403), _) => {
            Error::invalid(format!(
                "{provider} refused the API key; check the project's secret or floord's config"
            ))
        }
        (Some(400 | 404 | 413 | 422), _) => Error::invalid(format!("{provider}: {message}")),
        (Some(s), _) => Error::Upstream(format!("{provider} answered {s}: {message}")),
        (None, _) => Error::Upstream(format!("{provider}: {message}")),
    }
}

pub(crate) async fn anthropic(
    base: &str,
    key: &str,
    model: &str,
    req: &ChatRequest,
    max_tokens: u32,
    fallbacks: bool,
) -> Result<Answer> {
    let fallbacks = fallbacks && FALLBACK_MODELS.contains(&model);
    let mut config = AnthropicConfig::new(key.to_owned()).with_base_url(base);
    let mut r = request(req, max_tokens)?;
    if fallbacks {
        config = config.with_beta(SERVER_SIDE_FALLBACK_BETA);
        r = r.provider_option(AnthropicOptions::default().fallbacks(Fallbacks::Default));
    }
    let resp = config
        .client()
        .completion(model)
        .call(r)
        .await
        .map_err(|e| provider_error("Anthropic", e))?;
    Ok(answer(resp, model))
}

pub(crate) async fn openai(
    base: &str,
    key: &str,
    model: &str,
    req: &ChatRequest,
    max_tokens: u32,
) -> Result<Answer> {
    let resp = OpenAIConfig::new(key.to_owned())
        .with_base_url(base)
        .client()
        .chat(model)
        .call(request(req, max_tokens)?)
        .await
        .map_err(|e| provider_error("the OpenAI-compatible provider", e))?;
    Ok(answer(resp, model))
}
