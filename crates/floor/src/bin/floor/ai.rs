//! `floor ai`: ask a hosted model, read text in an image, and see a project's use and limits.

use std::path::PathBuf;

use anyhow::Context;
use clap::Subcommand;
use floor::api::{
    AiLimits, AiOverview, AiUsage, ChatMessage, ChatRequest, ChatResponse, OcrResult,
};
use reqwest::Method;

use crate::client::Client;
use crate::print_json;

#[derive(Subcommand)]
pub enum AiCmd {
    /// Providers, the default model, the OCR worker and the last day's totals.
    Status,
    /// Ask a model once.
    Ask {
        project: String,
        prompt: String,
        /// `claude-…` (default claude-opus-5-5), `anthropic/<model>` or `openai/<model>`.
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        system: Option<String>,
        #[arg(long)]
        max_tokens: Option<u32>,
        /// low, medium, high, xhigh or max.
        #[arg(long)]
        effort: Option<String>,
    },
    /// Read the text in an image.
    Ocr { project: String, image: PathBuf },
    /// What a project used (default the last 30 days) and its limits.
    Usage {
        project: String,
        #[arg(long, default_value_t = 30)]
        days: i32,
    },
    /// Set a project's monthly limits (omit one for no limit).
    Limits {
        project: String,
        #[arg(long)]
        tokens: Option<i64>,
        #[arg(long)]
        images: Option<i64>,
    },
}

pub async fn ai(client: &Client, cmd: AiCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        AiCmd::Status => {
            let o: AiOverview = client.get("/v1/admin/ai").await?;
            if json {
                return print_json(&o);
            }
            println!(
                "Providers  {}",
                if o.providers.is_empty() {
                    "none configured in floord (projects can bring their own keys)".into()
                } else {
                    o.providers.join(", ")
                }
            );
            println!("Default    {}", o.default_model);
            println!(
                "OCR        {}",
                if o.ocr {
                    "worker answering"
                } else {
                    "off or not answering"
                }
            );
            println!(
                "24 h       {} requests, {} tokens, {} images",
                o.requests_24h, o.tokens_24h, o.images_24h
            );
        }
        AiCmd::Ask {
            project,
            prompt,
            model,
            system,
            max_tokens,
            effort,
        } => {
            let r: ChatResponse = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/ai/chat"),
                    &ChatRequest {
                        model,
                        system,
                        messages: vec![ChatMessage {
                            role: "user".into(),
                            content: prompt,
                        }],
                        max_tokens,
                        effort,
                    },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            println!("{}", r.text);
            eprintln!(
                "— {} · {} in / {} out tokens · {} ms{}",
                r.model,
                r.usage.input_tokens,
                r.usage.output_tokens,
                r.ms,
                r.stop_reason
                    .filter(|s| s != "stop" && s != "end_turn")
                    .map(|s| format!(" · stopped: {s}"))
                    .unwrap_or_default()
            );
        }
        AiCmd::Ocr { project, image } => {
            let bytes =
                std::fs::read(&image).with_context(|| format!("reading {}", image.display()))?;
            let (body, _) = client
                .bytes(
                    Method::POST,
                    &format!("/v1/projects/{project}/ai/ocr"),
                    Some((bytes, "application/octet-stream")),
                )
                .await?;
            let r: OcrResult = serde_json::from_slice(&body)?;
            if json {
                return print_json(&r);
            }
            for l in &r.lines {
                println!("{:.2}  {:?}  {}", l.confidence, l.bbox, l.text);
            }
            println!("---\n{}", r.text);
            eprintln!("— {} lines in {} ms", r.lines.len(), r.ms);
        }
        AiCmd::Usage { project, days } => {
            let u: AiUsage = client
                .get(&format!("/v1/projects/{project}/ai/usage?days={days}"))
                .await?;
            if json {
                return print_json(&u);
            }
            println!(
                "{} requests ({} failed) · {} in / {} out tokens · {} images",
                u.requests, u.failed, u.input_tokens, u.output_tokens, u.images
            );
            for m in &u.models {
                println!(
                    "  {:<24} {:>6} requests  {:>9} in  {:>9} out",
                    m.model, m.requests, m.input_tokens, m.output_tokens
                );
            }
            let limit = |l: Option<i64>| {
                l.map(|n| n.to_string())
                    .unwrap_or_else(|| "no limit".into())
            };
            println!(
                "This month: {} tokens of {}, {} images of {}",
                u.month_tokens,
                limit(u.limits.monthly_tokens),
                u.month_images,
                limit(u.limits.monthly_images)
            );
        }
        AiCmd::Limits {
            project,
            tokens,
            images,
        } => {
            let l: AiLimits = client
                .call(
                    Method::PUT,
                    &format!("/v1/admin/ai/limits/{project}"),
                    &AiLimits {
                        monthly_tokens: tokens,
                        monthly_images: images,
                    },
                )
                .await?;
            if json {
                return print_json(&l);
            }
            println!(
                "{project}: {} tokens, {} images a month",
                l.monthly_tokens
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "unlimited".into()),
                l.monthly_images
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "unlimited".into())
            );
        }
    }
    Ok(())
}
