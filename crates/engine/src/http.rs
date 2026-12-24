//! The engine's API: for operators, what's connected and link tokens for backends run by hand
//! (`floor dev`, tests); and `/v1/link`, the link over a WebSocket for backends that can only
//! reach floord's API.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use floor_core::{Error, Result};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{EngineState, ProjectBackends};

pub fn operator_router(state: EngineState) -> Router {
    Router::new()
        .route("/projects/{slug}/backends", get(list))
        .route("/projects/{slug}/backends/tokens", post(token))
        .with_state(state)
}

/// `/link`: no operator needed, the link token in the backend's hello says who it is. The same
/// for `/functions/dev`, where `floor dev` runs a project's functions.
pub fn public_router(state: EngineState) -> Router {
    Router::new()
        .route("/link", get(link))
        .route("/functions/dev", get(dev))
        .route("/functions/dev/{session}/v1/{*call}", any(dev_call))
        // The bindings have a limit of their own.
        .layer(DefaultBodyLimit::disable())
        .with_state(state)
}

async fn list(
    State(s): State<EngineState>,
    Path(slug): Path<String>,
) -> Result<Json<ProjectBackends>> {
    floor_core::projects::id_for_slug(s.db(), &slug).await?;
    Ok(Json(s.status(&slug)))
}

#[derive(Deserialize)]
struct TokenInput {
    /// The deployment the backend runs, when it's one.
    #[serde(default)]
    deployment: Option<String>,
}

#[derive(Serialize)]
struct TokenOutput {
    token: String,
    /// Where the backend connects on floord's machine.
    link: String,
}

async fn token(
    State(s): State<EngineState>,
    Path(slug): Path<String>,
    Json(input): Json<TokenInput>,
) -> Result<Json<TokenOutput>> {
    if s.config().listen.is_empty() {
        return Err(Error::conflict(
            "the engine is off on this Floor (no [engine] in floord's config)",
        ));
    }
    let id = floor_core::projects::id_for_slug(s.db(), &slug).await?;
    if input
        .deployment
        .as_ref()
        .is_some_and(|d| d.is_empty() || d.len() > 100)
    {
        return Err(Error::invalid("deployment must be 1-100 characters"));
    }
    let token = s
        .issue_token(&slug, id, input.deployment.as_deref())
        .map_err(Error::Internal)?;
    Ok(Json(TokenOutput {
        token,
        link: s.config().listen.clone(),
    }))
}

async fn link(State(s): State<EngineState>, ws: WebSocketUpgrade) -> Response {
    if s.config().listen.is_empty() {
        return Error::conflict("the engine is off on this Floor").into_response();
    }
    ws.max_message_size(floor::link::MAX_FRAME + 64 * 1024)
        .on_upgrade(move |socket| bridge(s, socket))
}

async fn dev(State(s): State<EngineState>, ws: WebSocketUpgrade) -> Response {
    if s.config().listen.is_empty() {
        return Error::conflict("the engine is off on this Floor").into_response();
    }
    ws.max_message_size(crate::functions::dev::MAX_MESSAGE)
        .on_upgrade(move |socket| s.serve_dev(socket))
}

async fn dev_call(
    State(s): State<EngineState>,
    Path((session, _)): Path<(String, String)>,
    req: Request,
) -> Response {
    s.dev_call(&session, req).await
}

/// Carries the link's bytes between the WebSocket and the engine's connection handler.
async fn bridge(engine: EngineState, socket: WebSocket) {
    let (mine, theirs) = tokio::io::duplex(floor::link::MAX_FRAME + 4);
    tokio::spawn(crate::conn::handle(engine, theirs));
    let (mut rd, mut wr) = tokio::io::split(mine);
    let (mut sink, mut stream) = socket.split();
    let up = async {
        while let Some(Ok(m)) = stream.next().await {
            match m {
                Message::Binary(b) => {
                    if wr.write_all(&b).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = wr.shutdown().await;
    };
    let down = async {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match rd.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sink
                        .send(Message::Binary(buf[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}
