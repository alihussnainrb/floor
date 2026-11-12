//! Realtime routes, mounted by floord under `/v1`.
//!
//! Browsers can't set headers on `EventSource` or `WebSocket`, so these routes also take the
//! token as `?access_token=`. Operators, the project's service tokens and signed-in users of the
//! project (their OIDC access tokens) may listen; only operators and service tokens may publish.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use floor_core::{Error, Result};
use floor_identity::{Principal, project_access};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::RealtimeState;
use crate::hub::{Pattern, parse_pattern, parse_patterns};

/// Project routes that authenticate themselves (header or `?access_token=`).
pub fn router(state: RealtimeState) -> Router {
    Router::new()
        .route("/projects/{slug}/realtime/sse", get(sse))
        .route("/projects/{slug}/realtime/ws", get(ws))
        .route("/projects/{slug}/realtime/publish", post(publish))
        .with_state(state)
}

/// Operator routes; floord wraps them in `require_operator`.
pub fn operator_router(state: RealtimeState) -> Router {
    Router::new()
        .route("/realtime", get(status))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct ConnectParams {
    access_token: Option<String>,
    /// Comma-separated: `devices`, `app:<name>`, `mqtt:<topic filter>`.
    channels: Option<String>,
}

async fn caller(
    s: &RealtimeState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    slug: &str,
) -> Result<Principal> {
    let header = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    project_access(&s.identity, header.or(query_token), slug, true).await
}

fn can_publish(p: &Principal) -> bool {
    !matches!(p, Principal::User { .. })
}

/// Server-sent events: one `data:` line per message, `{"channel", "data", "at"}`.
async fn sse(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
    Query(q): Query<ConnectParams>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    let principal = caller(&s, &headers, q.access_token.as_deref(), &slug).await?;
    let patterns = parse_patterns(&slug, q.channels.as_deref().unwrap_or(""))?;
    if patterns.is_empty() {
        return Err(Error::invalid(
            "pass ?channels=, e.g. devices,mqtt:<project>/+/telemetry",
        ));
    }
    tracing::debug!(project = %slug, actor = %principal.actor(), "realtime SSE opened");
    let rx = s.hub.subscribe(&slug);
    let ready = Event::default()
        .json_data(json!({ "channel": "_ready", "data": { "channels": patterns.len() } }))
        .map_err(|e| Error::Internal(e.into()))?;
    let first = futures_util::stream::once(async move { Ok(ready) });
    let rest = futures_util::stream::unfold((rx, patterns), |(mut rx, pats)| async move {
        loop {
            match rx.recv().await {
                Ok(m) if pats.iter().any(|p| p.matches(&m.channel)) => {
                    let ev = Event::default().json_data(&*m).unwrap_or_default();
                    return Some((Ok(ev), (rx, pats)));
                }
                Ok(_) => {}
                Err(RecvError::Lagged(n)) => {
                    let ev = Event::default()
                        .json_data(json!({ "channel": "_lagged", "data": { "missed": n } }))
                        .unwrap_or_default();
                    return Some((Ok(ev), (rx, pats)));
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });
    Ok(Sse::new(futures_util::StreamExt::chain(first, rest))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// What a WebSocket client sends: `{"subscribe": [...]}`, `{"unsubscribe": [...]}` or
/// `{"publish": {"channel": "app:<name>", "data": …}}`.
#[derive(Debug, Deserialize)]
struct ClientMsg {
    #[serde(default)]
    subscribe: Vec<String>,
    #[serde(default)]
    unsubscribe: Vec<String>,
    publish: Option<PublishBody>,
}

async fn ws(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
    Query(q): Query<ConnectParams>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    let principal = caller(&s, &headers, q.access_token.as_deref(), &slug).await?;
    let patterns = parse_patterns(&slug, q.channels.as_deref().unwrap_or(""))?;
    Ok(upgrade
        .on_upgrade(move |socket| ws_loop(s, slug, principal, patterns, socket))
        .into_response())
}

fn text(v: &impl Serialize) -> Message {
    Message::Text(serde_json::to_string(v).unwrap_or_default().into())
}

async fn ws_loop(
    s: RealtimeState,
    slug: String,
    principal: Principal,
    mut patterns: Vec<Pattern>,
    mut socket: WebSocket,
) {
    let mut rx = s.hub.subscribe(&slug);
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let _ = socket
        .send(text(
            &json!({ "channel": "_ready", "data": { "channels": patterns.len() } }),
        ))
        .await;
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(m) if patterns.iter().any(|p| p.matches(&m.channel)) => {
                    if socket.send(text(&*m)).await.is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(RecvError::Lagged(n)) => {
                    let _ = socket.send(text(&json!({ "channel": "_lagged", "data": { "missed": n } }))).await;
                }
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(t))) => {
                    let reply = handle_client(&s, &slug, &principal, &mut patterns, &t);
                    if socket.send(text(&reply)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            _ = ping.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
        }
    }
}

fn handle_client(
    s: &RealtimeState,
    slug: &str,
    principal: &Principal,
    patterns: &mut Vec<Pattern>,
    raw: &str,
) -> Value {
    let msg: ClientMsg = match serde_json::from_str(raw) {
        Ok(m) => m,
        Err(e) => return json!({ "error": format!("unreadable message: {e}") }),
    };
    for c in &msg.subscribe {
        match parse_pattern(slug, c) {
            Ok(p) if patterns.len() >= 50 => {
                let _ = p;
                return json!({ "error": "at most 50 channels per connection" });
            }
            Ok(p) => {
                if !patterns.contains(&p) {
                    patterns.push(p);
                }
            }
            Err(e) => return json!({ "error": e.to_string() }),
        }
    }
    for c in &msg.unsubscribe {
        if let Ok(p) = parse_pattern(slug, c) {
            patterns.retain(|x| x != &p);
        }
    }
    if let Some(p) = msg.publish {
        if !can_publish(principal) {
            return json!({ "error": "signed-in users can listen but not publish; publish from the product's backend" });
        }
        return match app_channel(&p.channel) {
            Ok(()) => {
                let n = s.hub.publish(slug, p.channel, p.data);
                json!({ "ok": true, "delivered": n })
            }
            Err(e) => json!({ "error": e.to_string() }),
        };
    }
    json!({ "ok": true, "channels": patterns.len() })
}

#[derive(Debug, Deserialize, Serialize)]
struct PublishBody {
    /// `app:<name>`.
    channel: String,
    #[serde(default)]
    data: Value,
}

fn app_channel(channel: &str) -> Result<()> {
    match channel.strip_prefix("app:") {
        Some(_) => parse_pattern("", channel).map(|_| ()),
        None => Err(Error::invalid(
            "products publish on app:<name> channels; devices and mqtt channels come from the broker",
        )),
    }
}

/// A product's backend sends to every listener of an `app:` channel.
async fn publish(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PublishBody>,
) -> Result<Json<Value>> {
    let principal = caller(&s, &headers, None, &slug).await?;
    if !can_publish(&principal) {
        return Err(Error::forbidden(
            "signed-in users can listen but not publish; publish from the product's backend",
        ));
    }
    app_channel(&body.channel)?;
    floor_core::projects::id_for_slug(&s.identity.db, &slug).await?;
    let n = s.hub.publish(&slug, body.channel, body.data);
    Ok(Json(json!({ "delivered": n })))
}

async fn status(State(s): State<RealtimeState>) -> Json<Value> {
    use std::sync::atomic::Ordering;
    let b = &s.bridge;
    let since = *b.since.lock().expect("bridge lock");
    Json(json!({
        "bridge": {
            "configured": b.configured.load(Ordering::Relaxed),
            "connected": b.connected.load(Ordering::Relaxed),
            "since": since.map(|t| t.unix_timestamp()),
            "messages": b.messages.load(Ordering::Relaxed),
            "last_error": *b.last_error.lock().expect("bridge lock"),
        },
        "hub": {
            "published": s.hub.published(),
            "connections": s.hub.connections().into_iter()
                .map(|(p, n)| json!({ "project": p, "connections": n }))
                .collect::<Vec<_>>(),
        },
    }))
}
