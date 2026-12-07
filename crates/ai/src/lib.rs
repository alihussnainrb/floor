//! Floor AI: hosted models and OCR for projects, behind Floor's keys, limits and usage log.
//!
//! - **Chat** goes to Anthropic (Claude) or an OpenAI-compatible provider through Rig. A project
//!   may bring its own key (`ANTHROPIC_API_KEY` / `OPENAI_API_KEY` secrets); otherwise floord's
//!   key is used. Claude requests ask Anthropic to fall back to another model when one declines.
//! - **OCR** is done by the `floor-ai` worker process (ONNX Runtime and PaddleOCR models), which
//!   floord calls over the local network so the runtime stays out of floord.
//! - **Usage**: every request is recorded (tokens, images, time, outcome, caller); projects can
//!   have monthly token and image limits.

pub mod http;
mod providers;

use std::sync::Arc;
use std::time::{Duration, Instant};

use floor::api::{AiLimits, AiOverview, AiUsage, ChatRequest, ChatResponse, ModelUsage, OcrResult};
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
    /// The `floor-ai` worker, e.g. `http://127.0.0.1:8090`; `None` turns OCR off.
    pub ocr_url: Option<String>,
    pub ocr_token: Option<String>,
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
            ocr_url: None,
            ocr_token: None,
        }
    }
}

type InFlight = Arc<std::sync::Mutex<std::collections::HashMap<(Uuid, &'static str), i64>>>;

#[derive(Clone)]
pub struct AiState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<AiConfig>,
    http: reqwest::Client,
    /// Tokens (chat) or images (ocr) that calls in flight may still use, per project.
    in_flight: InFlight,
    /// Limit checks one at a time, so a check and its reservation can't be split.
    checking: Arc<tokio::sync::Mutex<()>>,
}

/// What a call in flight holds against its project's limit, given back when it ends.
struct Reserved {
    in_flight: InFlight,
    key: (Uuid, &'static str),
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
    images: i32,
    started: Instant,
    error: Option<String>,
    caller: &'a str,
}

impl AiState {
    pub fn new(db: PgPool, secrets: SecretBox, config: AiConfig) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            http,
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
                                   images, ms, ok, error, caller)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(Uuid::now_v7())
        .bind(r.project_id)
        .bind(r.kind)
        .bind(r.provider)
        .bind(r.model)
        .bind(r.input_tokens)
        .bind(r.output_tokens)
        .bind(r.images)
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
    async fn reserve(&self, project_id: Uuid, kind: &'static str, amount: i64) -> Result<Reserved> {
        let _one_at_a_time = self.checking.lock().await;
        self.check_limit(project_id, kind).await?;
        *self
            .in_flight
            .lock()
            .expect("in-flight lock")
            .entry((project_id, kind))
            .or_default() += amount;
        Ok(Reserved {
            in_flight: self.in_flight.clone(),
            key: (project_id, kind),
            amount,
        })
    }

    /// Refuse when this month's use has reached the project's limit.
    async fn check_limit(&self, project_id: Uuid, kind: &'static str) -> Result<()> {
        let pending = self
            .in_flight
            .lock()
            .expect("in-flight lock")
            .get(&(project_id, kind))
            .copied()
            .unwrap_or(0);
        let (tokens, images, tl, il): (i64, i64, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT coalesce((SELECT sum(input_tokens + output_tokens) FROM ai.usage
                               WHERE project_id = $1 AND at >= date_trunc('month', now())), 0)::bigint,
                    coalesce((SELECT sum(images) FROM ai.usage
                               WHERE project_id = $1 AND at >= date_trunc('month', now())), 0)::bigint,
                    (SELECT monthly_tokens FROM ai.limits WHERE project_id = $1),
                    (SELECT monthly_images FROM ai.limits WHERE project_id = $1)",
        )
        .bind(project_id)
        .fetch_one(&self.db)
        .await?;
        match (kind, tl, il) {
            ("chat", Some(limit), _) if tokens + pending >= limit => Err(Error::TooManyRequests(
                format!("this month's AI token limit ({limit}) is used up"),
            )),
            ("ocr", _, Some(limit)) if images + pending >= limit => Err(Error::TooManyRequests(
                format!("this month's OCR image limit ({limit}) is used up"),
            )),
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
        let reserved = self.reserve(project_id, "chat", estimate).await?;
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
                        images: 0,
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
                        images: 0,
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

    pub async fn ocr(&self, slug: &str, image: bytes::Bytes, caller: &str) -> Result<OcrResult> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        let Some(url) = &self.config.ocr_url else {
            return Err(Error::invalid("OCR is off: floord has no [ai] ocr_url"));
        };
        let _reserved = self.reserve(project_id, "ocr", 1).await?;
        let reserved = _reserved;
        // Like chat: once the image is sent the work is done and counted, even if the caller
        // hangs up (or floord's request time runs out) first.
        let this = self.clone();
        let caller = caller.to_owned();
        let url = url.clone();
        let task = tokio::spawn(async move {
            let _reserved = reserved;
            let started = Instant::now();
            let mut call = this
                .http
                .post(format!("{}/ocr", url.trim_end_matches('/')))
                .header("content-type", "application/octet-stream")
                .body(image);
            if let Some(t) = &this.config.ocr_token {
                call = call.bearer_auth(t);
            }
            let result = async {
                let res = call
                    .send()
                    .await
                    .map_err(|e| Error::Upstream(format!("can't reach the OCR worker: {e}")))?;
                let status = res.status();
                let body: serde_json::Value = res
                    .json()
                    .await
                    .map_err(|e| Error::Upstream(format!("the OCR worker answered oddly: {e}")))?;
                if status == reqwest::StatusCode::UNPROCESSABLE_ENTITY {
                    return Err(Error::invalid(
                        body["error"]["message"]
                            .as_str()
                            .unwrap_or("not an image")
                            .to_owned(),
                    ));
                }
                if !status.is_success() {
                    return Err(Error::Upstream(format!(
                        "the OCR worker answered {status}: {}",
                        body["error"]["message"].as_str().unwrap_or("")
                    )));
                }
                serde_json::from_value::<OcrResult>(body)
                    .map_err(|e| Error::Upstream(format!("the OCR worker answered oddly: {e}")))
            }
            .await;
            this.record(Record {
                project_id,
                kind: "ocr",
                provider: "floor-ai",
                model: "ocr",
                input_tokens: 0,
                output_tokens: 0,
                images: 1,
                started,
                error: result.as_ref().err().map(|e| e.to_string()),
                caller: &caller,
            })
            .await;
            result
        });
        task.await
            .map_err(|e| Error::Internal(anyhow::anyhow!("the OCR call stopped: {e}")))?
    }

    pub async fn usage(&self, slug: &str, days: i32) -> Result<AiUsage> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        let days = days.clamp(1, 366);
        let models: Vec<(String, i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT model, count(*), count(*) FILTER (WHERE NOT ok),
                    sum(input_tokens)::bigint, sum(output_tokens)::bigint, sum(images)::bigint
               FROM ai.usage WHERE project_id = $1 AND at >= now() - make_interval(days => $2)
              GROUP BY model ORDER BY count(*) DESC",
        )
        .bind(project_id)
        .bind(days)
        .fetch_all(&self.db)
        .await?;
        let (month_tokens, month_images): (i64, i64) = sqlx::query_as(
            "SELECT coalesce(sum(input_tokens + output_tokens), 0)::bigint,
                    coalesce(sum(images), 0)::bigint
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
            images: models.iter().map(|m| m.5).sum(),
            models: models
                .into_iter()
                .map(|(model, requests, _, i, o, _)| ModelUsage {
                    model,
                    requests,
                    input_tokens: i,
                    output_tokens: o,
                })
                .collect(),
            month_tokens,
            month_images,
            limits: self.limits(project_id).await?,
        })
    }

    async fn limits(&self, project_id: Uuid) -> Result<AiLimits> {
        let row: Option<(Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT monthly_tokens, monthly_images FROM ai.limits WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_optional(&self.db)
        .await?;
        let (monthly_tokens, monthly_images) = row.unwrap_or_default();
        Ok(AiLimits {
            monthly_tokens,
            monthly_images,
        })
    }

    pub async fn set_limits(&self, slug: &str, limits: AiLimits) -> Result<AiLimits> {
        let project_id = projects::id_for_slug(&self.db, slug).await?;
        if limits.monthly_tokens.is_some_and(|n| n < 1)
            || limits.monthly_images.is_some_and(|n| n < 1)
        {
            return Err(Error::invalid(
                "limits are positive; leave one out for no limit",
            ));
        }
        sqlx::query(
            "INSERT INTO ai.limits (project_id, monthly_tokens, monthly_images) VALUES ($1, $2, $3)
             ON CONFLICT (project_id) DO UPDATE SET monthly_tokens = $2, monthly_images = $3,
                                                     updated_at = now()",
        )
        .bind(project_id)
        .bind(limits.monthly_tokens)
        .bind(limits.monthly_images)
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
        let ocr = match &self.config.ocr_url {
            Some(u) => self
                .http
                .get(format!("{}/healthz", u.trim_end_matches('/')))
                .timeout(Duration::from_secs(2))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success()),
            None => false,
        };
        let (requests, tokens, images): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(input_tokens + output_tokens), 0)::bigint,
                    coalesce(sum(images), 0)::bigint
               FROM ai.usage WHERE at >= now() - interval '24 hours'",
        )
        .fetch_one(&self.db)
        .await?;
        Ok(AiOverview {
            providers,
            default_model: self.config.default_model.clone(),
            ocr,
            requests_24h: requests,
            tokens_24h: tokens,
            images_24h: images,
        })
    }
}
