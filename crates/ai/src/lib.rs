//! Floor AI: hosted models for projects, behind Floor's keys, limits and usage log.
//!
//! - **Chat** goes to Anthropic (Claude) or an OpenAI-compatible provider through Rig. A project
//!   may bring its own key (`ANTHROPIC_API_KEY` / `OPENAI_API_KEY` secrets); otherwise floord's
//!   key is used. Claude requests ask Anthropic to fall back to another model when one declines.
//! - **Usage**: every request is recorded (tokens, time, outcome, caller); projects can have a
//!   monthly token limit.

pub mod http;
mod providers;

use std::sync::Arc;
use std::time::Instant;

use floor::api::{AiLimits, AiOverview, AiUsage, ChatRequest, ChatResponse, ModelUsage};
use floor_core::{Error, Result, SecretBox, projects};
use sqlx::PgPool;
use uuid::Uuid;

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
const MAX_TOKENS_CAP: u32 = 32_000;
const DEFAULT_MAX_TOKENS: u32 = 4096;

#[derive(Debug, Clone)]
pub struct Provider {
    pub api_key: Option<String>,
    pub base_url: String,
}

#[derive(Debug, Clone)]
pub struct AiConfig {
    pub anthropic: Provider,
    /// An OpenAI-compatible endpoint, for `openai/<model>`.
    pub openai: Provider,
    pub default_model: String,
    /// Ask Anthropic to answer with another model when one declines (refusal fallbacks).
    pub fallbacks: bool,
    /// The most the console's assistant may write in one reply, reasoning included.
    pub assistant_max_tokens: u64,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            anthropic: Provider {
                api_key: None,
                base_url: "https://api.anthropic.com".into(),
            },
            openai: Provider {
                api_key: None,
                base_url: "https://api.openai.com/v1".into(),
            },
            default_model: DEFAULT_MODEL.into(),
            fallbacks: true,
            assistant_max_tokens: 16_000,
        }
    }
}

type InFlight = Arc<std::sync::Mutex<std::collections::HashMap<Uuid, i64>>>;

#[derive(Clone)]
pub struct AiState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<AiConfig>,
    /// Tokens that calls in flight may still use, per project.
    in_flight: InFlight,
    /// Limit checks one at a time, so a check and its reservation can't be split.
    checking: Arc<tokio::sync::Mutex<()>>,
}

/// What a call in flight holds against its project's limit, given back when it ends.
struct Reserved {
    in_flight: InFlight,
    key: Uuid,
    amount: i64,
}

impl Drop for Reserved {
    fn drop(&mut self) {
        let mut g = self.in_flight.lock().expect("in-flight lock");
        if let Some(n) = g.get_mut(&self.key) {
            *n -= self.amount;
            if *n <= 0 {
                g.remove(&self.key);
            }
        }
    }
}

/// One recorded request.
struct Record<'a> {
    project_id: Uuid,
    kind: &'a str,
    provider: &'a str,
    model: &'a str,
    input_tokens: i64,
    output_tokens: i64,
    started: Instant,
    error: Option<String>,
    caller: &'a str,
}

impl AiState {
    pub fn new(db: PgPool, secrets: SecretBox, config: AiConfig) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            in_flight: Arc::default(),
            checking: Arc::default(),
        })
    }

    /// The project's own key (a secret named `name`), else floord's.
    async fn key(&self, project_id: Uuid, name: &str, platform: &Option<String>) -> Result<String> {
        if let Some(k) =
            floor_core::secrets::reveal(&self.db, &self.secrets, project_id, name).await?
        {
            return Ok(k);
        }
        platform.clone().ok_or_else(|| {
            Error::invalid(format!(
                "no {name}: set it as a project secret, or give floord one in [ai]"
            ))
        })
    }

    async fn record(&self, r: Record<'_>) {
        let result = sqlx::query(
            "INSERT INTO ai.usage (id, project_id, kind, provider, model, input_tokens, output_tokens,
                                   ms, ok, error, caller)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(Uuid::now_v7())
        .bind(r.project_id)
        .bind(r.kind)
        .bind(r.provider)
        .bind(r.model)
        .bind(r.input_tokens)
        .bind(r.output_tokens)
        .bind(r.started.elapsed().as_millis() as i64)
        .bind(r.error.is_none())
        .bind(&r.error)
        .bind(r.caller)
        .execute(&self.db)
        .await;
        if let Err(e) = result {
            tracing::warn!(error = %e, "recording AI usage failed");
        }
        metrics::counter!("floor_ai_requests_total", "kind" => r.kind.to_owned(), "model" => r.model.to_owned(), "ok" => if r.error.is_none() { "true" } else { "false" }).increment(1);
        metrics::counter!("floor_ai_tokens_total", "model" => r.model.to_owned())
            .increment((r.input_tokens + r.output_tokens).max(0) as u64);
    }

    /// Refuse when this month's use, with what calls in flight may still use, would pass the
    /// project's limit; otherwise hold `amount` until the returned guard is dropped.
    async fn reserve(&self, project_id: Uuid, amount: i64) -> Result<Reserved> {
        let _one_at_a_time = self.checking.lock().await;
        self.check_limit(project_id).await?;
        *self
            .in_flight
            .lock()
            .expect("in-flight lock")
            .entry(project_id)
            .or_default() += amount;
        Ok(Reserved {
            in_flight: self.in_flight.clone(),
            key: project_id,
            amount,
        })
    }

    /// Refuse when this month's use has reached the project's limit.
    async fn check_limit(&self, project_id: Uuid) -> Result<()> {
        let pending = self
            .in_flight
            .lock()
            .expect("in-flight lock")
            .get(&project_id)
            .copied()
            .unwrap_or(0);
        let (tokens, limit): (i64, Option<i64>) = sqlx::query_as(
            "SELECT coalesce((SELECT sum(input_tokens + output_tokens) FROM ai.usage
                               WHERE project_id = $1 AND at >= date_trunc('month', now())), 0)::bigint,
                    (SELECT monthly_tokens FROM ai.limits WHERE project_id = $1)",
        )
        .bind(project_id)
        .fetch_one(&self.db)
        .await?;
        match limit {
            Some(limit) if tokens + pending >= limit => Err(Error::TooManyRequests(format!(
                "this month's AI token limit ({limit}) is used up"
            ))),
            _ => Ok(()),
        }
    }

    pub async fn chat(&self, slug: &str, req: ChatRequest, caller: &str) -> Result<ChatResponse> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        if req.messages.is_empty() {
            return Err(Error::invalid("send at least one message"));
        }
        if let Some(m) = req
            .messages
            .iter()
            .find(|m| !matches!(m.role.as_str(), "user" | "assistant"))
        {
            return Err(Error::invalid(format!(
                "message roles are user and assistant (put instructions in `system`), not {:?}",
                m.role
            )));
        }
        let max_tokens = req.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS);
        if !(1..=MAX_TOKENS_CAP).contains(&max_tokens) {
            return Err(Error::invalid(format!("max_tokens is 1-{MAX_TOKENS_CAP}")));
        }
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_model.clone());
        let (provider, name) = if let Some(m) = model.strip_prefix("openai/") {
            ("openai", m.to_owned())
        } else if let Some(m) = model.strip_prefix("anthropic/") {
            ("anthropic", m.to_owned())
        } else if model.starts_with("claude-") {
            ("anthropic", model.clone())
        } else {
            ("", String::new())
        };
        if provider.is_empty() || name.trim().is_empty() {
            return Err(Error::invalid(format!(
                "{model:?}: use a Claude model (claude-…), anthropic/<model> or openai/<model>"
            )));
        }
        // Reserve the most this call can use, so parallel calls can't all pass the check.
        let estimate = i64::from(max_tokens)
            + req
                .messages
                .iter()
                .map(|m| m.content.len() as i64 / 4)
                .sum::<i64>()
            + req.system.as_ref().map_or(0, |s| s.len() as i64 / 4);
        let reserved = self.reserve(project_id, estimate).await?;
        // The call and its usage record finish even if the caller hangs up: the tokens are spent.
        let this = self.clone();
        let caller = caller.to_owned();
        let task = tokio::spawn(async move {
            let _reserved = reserved;
            let started = Instant::now();
            let result = match provider {
                "anthropic" => {
                    let key = this
                        .key(
                            project_id,
                            "ANTHROPIC_API_KEY",
                            &this.config.anthropic.api_key,
                        )
                        .await?;
                    providers::anthropic(
                        &this.config.anthropic.base_url,
                        &key,
                        &name,
                        &req,
                        max_tokens,
                        this.config.fallbacks,
                    )
                    .await
                }
                _ => {
                    let key = this
                        .key(project_id, "OPENAI_API_KEY", &this.config.openai.api_key)
                        .await?;
                    providers::openai(&this.config.openai.base_url, &key, &name, &req, max_tokens)
                        .await
                }
            };
            let ms = started.elapsed().as_millis() as i64;
            match result {
                Ok(a) => {
                    this.record(Record {
                        project_id,
                        kind: "chat",
                        provider,
                        model: &a.model,
                        input_tokens: a.usage.input_tokens,
                        output_tokens: a.usage.output_tokens,
                        started,
                        error: None,
                        caller: &caller,
                    })
                    .await;
                    Ok(ChatResponse {
                        text: a.text,
                        model: a.model,
                        provider: provider.to_owned(),
                        stop_reason: a.stop_reason,
                        usage: a.usage,
                        ms,
                    })
                }
                Err(e) => {
                    this.record(Record {
                        project_id,
                        kind: "chat",
                        provider,
                        model: &name,
                        input_tokens: 0,
                        output_tokens: 0,
                        started,
                        error: Some(e.to_string()),
                        caller: &caller,
                    })
                    .await;
                    Err(e)
                }
            }
        });
        task.await
            .map_err(|e| Error::Internal(anyhow::anyhow!("the AI call stopped: {e}")))?
    }

    pub async fn usage(&self, slug: &str, days: i32) -> Result<AiUsage> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        let days = days.clamp(1, 366);
        let models: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT model, count(*), count(*) FILTER (WHERE NOT ok),
                    sum(input_tokens)::bigint, sum(output_tokens)::bigint
               FROM ai.usage WHERE project_id = $1 AND at >= now() - make_interval(days => $2)
              GROUP BY model ORDER BY count(*) DESC",
        )
        .bind(project_id)
        .bind(days)
        .fetch_all(&self.db)
        .await?;
        let month_tokens: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(input_tokens + output_tokens), 0)::bigint
               FROM ai.usage WHERE project_id = $1 AND at >= date_trunc('month', now())",
        )
        .bind(project_id)
        .fetch_one(&self.db)
        .await?;
        Ok(AiUsage {
            project: slug.to_owned(),
            requests: models.iter().map(|m| m.1).sum(),
            failed: models.iter().map(|m| m.2).sum(),
            input_tokens: models.iter().map(|m| m.3).sum(),
            output_tokens: models.iter().map(|m| m.4).sum(),
            models: models
                .into_iter()
                .map(|(model, requests, _, i, o)| ModelUsage {
                    model,
                    requests,
                    input_tokens: i,
                    output_tokens: o,
                })
                .collect(),
            month_tokens,
            limits: self.limits(project_id).await?,
        })
    }

    async fn limits(&self, project_id: Uuid) -> Result<AiLimits> {
        let row: Option<Option<i64>> =
            sqlx::query_scalar("SELECT monthly_tokens FROM ai.limits WHERE project_id = $1")
                .bind(project_id)
                .fetch_optional(&self.db)
                .await?;
        Ok(AiLimits {
            monthly_tokens: row.flatten(),
        })
    }

    pub async fn set_limits(&self, slug: &str, limits: AiLimits) -> Result<AiLimits> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        if limits.monthly_tokens.is_some_and(|n| n < 1) {
            return Err(Error::invalid(
                "the limit is positive; leave it out for no limit",
            ));
        }
        sqlx::query(
            "INSERT INTO ai.limits (project_id, monthly_tokens) VALUES ($1, $2)
             ON CONFLICT (project_id) DO UPDATE SET monthly_tokens = $2, updated_at = now()",
        )
        .bind(project_id)
        .bind(limits.monthly_tokens)
        .execute(&self.db)
        .await?;
        self.limits(project_id).await
    }

    pub async fn overview(&self) -> Result<AiOverview> {
        let mut providers = Vec::new();
        if self.config.anthropic.api_key.is_some() {
            providers.push("anthropic".to_owned());
        }
        if self.config.openai.api_key.is_some() {
            providers.push("openai".to_owned());
        }
        let (requests, tokens): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(input_tokens + output_tokens), 0)::bigint
               FROM ai.usage WHERE at >= now() - interval '24 hours'",
        )
        .fetch_one(&self.db)
        .await?;
        Ok(AiOverview {
            providers,
            default_model: self.config.default_model.clone(),
            requests_24h: requests,
            tokens_24h: tokens,
        })
    }
}
