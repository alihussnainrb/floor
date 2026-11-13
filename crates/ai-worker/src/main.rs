//! `floor-ai`: Floor's AI worker, a separate process so ONNX Runtime (and its memory) stays out
//! of floord. floord sends it images over HTTP on the local network.
//!
//! ```text
//! floor-ai serve --models deploy/.data/models/ocr --listen 127.0.0.1:8090 --token <shared>
//! floor-ai read image.jpg --models deploy/.data/models/ocr
//! ```

mod ocr;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser, Subcommand};
use serde_json::json;

const MAX_IMAGE: usize = 16 * 1024 * 1024;

#[derive(Parser)]
#[command(
    name = "floor-ai",
    version,
    about = "Floor's AI worker: OCR on ONNX Runtime"
)]
struct Cli {
    /// Folder with the OCR models (deploy/models/fetch-ocr.sh downloads them).
    #[arg(
        long,
        env = "FLOOR_AI_MODELS",
        default_value = "models/ocr",
        global = true
    )]
    models: PathBuf,
    /// Threads each model may use.
    #[arg(long, env = "FLOOR_AI_THREADS", default_value_t = 2, global = true)]
    threads: usize,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve `POST /ocr` (image in the body) for floord.
    Serve {
        #[arg(long, env = "FLOOR_AI_LISTEN", default_value = "127.0.0.1:8090")]
        listen: SocketAddr,
        /// floord sends this as a bearer token; requests without it are refused.
        #[arg(long, env = "FLOOR_AI_TOKEN")]
        token: Option<String>,
    },
    /// Read one image and print what it says.
    Read { image: PathBuf },
}

struct App {
    ocr: ocr::Ocr,
    token: Option<String>,
    /// Reads at once: each holds a decoded image and a thread, so a burst waits its turn.
    reading: tokio::sync::Semaphore,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();
    let started = Instant::now();
    let ocr = ocr::Ocr::load(&cli.models, cli.threads)?;
    tracing::info!(
        models = %cli.models.display(),
        alphabet = ocr.alphabet_len(),
        ms = started.elapsed().as_millis() as u64,
        "OCR models loaded"
    );
    match cli.command {
        Command::Read { image } => {
            let bytes = std::fs::read(&image)?;
            let t = Instant::now();
            let reading = ocr.read(&bytes)?;
            for l in &reading.lines {
                println!("{:.2}  {:?}  {}", l.confidence, l.bbox, l.text);
            }
            eprintln!(
                "{} lines in {} ms",
                reading.lines.len(),
                t.elapsed().as_millis()
            );
        }
        Command::Serve { listen, token } => {
            if token.is_none() {
                tracing::warn!("no --token: anyone who can reach {listen} can use it");
            }
            // As many reads at once as there are cores for their threads.
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let app = Arc::new(App {
                ocr,
                token,
                reading: tokio::sync::Semaphore::new((cores / cli.threads.max(1)).max(1)),
            });
            let router = Router::new()
                .route("/healthz", get(|| async { "ok" }))
                .route("/ocr", post(read))
                .layer(DefaultBodyLimit::max(MAX_IMAGE))
                .with_state(app);
            let listener = tokio::net::TcpListener::bind(listen).await?;
            tracing::info!(%listen, "floor-ai listening");
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
        }
    }
    Ok(())
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "error": { "message": message.into() } })),
    )
        .into_response()
}

async fn read(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(token) = &app.token {
        let given = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if given != Some(token.as_str()) {
            return error(StatusCode::UNAUTHORIZED, "missing or wrong token");
        }
    }
    if body.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "send the image as the request body",
        );
    }
    // Shorter than floord's request time, so a busy worker answers before floord gives up.
    let Ok(Ok(_turn)) = tokio::time::timeout(Duration::from_secs(15), app.reading.acquire()).await
    else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "busy; try again shortly");
    };
    let started = Instant::now();
    let app2 = app.clone();
    match tokio::task::spawn_blocking(move || app2.ocr.read(&body)).await {
        Ok(Ok(reading)) => {
            let ms = started.elapsed().as_millis() as u64;
            let mut v = serde_json::to_value(&reading).unwrap_or_default();
            v["ms"] = json!(ms);
            Json(v).into_response()
        }
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("OCR failed: {e}"),
        ),
    }
}
