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
use floor_identity::auth::{Access, Area};
use floor_identity::{Principal, project_access};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::RealtimeState;
use crate::access::Listener;
use crate::hub::{Msg, Pattern, parse_pattern, parse_patterns};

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

/// The caller, and the token it came with (checked again while the stream stays open).
async fn caller(
    s: &RealtimeState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    slug: &str,
    access: Access,
) -> Result<(Principal, Option<String>)> {
    let header = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    // Browsers pass short-lived tokens in the URL (EventSource can't send headers). A
    // long-lived access token there would end up in proxy and server logs: header only.
    if query_token.is_some_and(|t| {
        t.starts_with(floor_identity::access_tokens::PREFIX)
            || t.starts_with(floor_identity::superusers::TOKEN_PREFIX)
    }) {
        return Err(Error::invalid(
            "send an access token in the Authorization header, not the URL",
        ));
    }
    let token = header.or(query_token);
    let p = project_access(&s.identity, token, slug, true, access, Area::Data).await?;
    Ok((p, token.map(str::to_owned)))
}

/// What `principal` may hear: everything, or (a signed-in user) what their role and the token's
/// organization allow, both as they are now.
async fn listener(
    s: &RealtimeState,
    principal: &Principal,
    token: Option<&str>,
) -> Result<Listener> {
    let Principal::User { .. } = principal else {
        return Ok(Listener::All);
    };
    let claims =
        floor_identity::keys::verify(&s.identity.db, token.unwrap_or(""), &s.identity.issuer)
            .await
            .map_err(|_| Error::Unauthorized)?;
    let claims = floor_auth::sessions::standing(&s.identity.db, claims)
        .await?
        .ok_or(Error::Unauthorized)?;
    Ok(Listener::user(&claims))
}

/// Whether this listener may subscribe to all of `patterns`; the first refusal says why.
async fn checked(
    s: &RealtimeState,
    slug: &str,
    listener: &Listener,
    patterns: &[Pattern],
) -> Result<()> {
    let access = crate::access::access(s, slug).await?;
    patterns.iter().try_for_each(|p| listener.check(p, &access))
}

/// How often an open stream asks again who is listening: whether the token still works (expired,
/// revoked, the user disabled), and the person's role and organization.
pub(crate) const RECHECK: Duration = Duration::from_secs(60);

/// Who is listening, asked again. An error ends the stream: the token stopped working, or they
/// may no longer hear one of `patterns` (connecting again says which).
async fn rechecked(
    s: &RealtimeState,
    token: Option<&str>,
    slug: &str,
    patterns: &[Pattern],
) -> Result<(Principal, Listener)> {
    let p = project_access(&s.identity, token, slug, true, Access::Read, Area::Data).await?;
    let who = listener(s, &p, token).await?;
    checked(s, slug, &who, patterns).await?;
    Ok((p, who))
}

/// Whether a connection gets `m`: it asked for the channel, and may hear it by the project's
/// rules of this moment.
async fn hears(
    s: &RealtimeState,
    slug: &str,
    who: &Listener,
    patterns: &[Pattern],
    m: &Msg,
) -> bool {
    patterns.iter().any(|p| p.matches(&m.channel))
        && match who {
            Listener::All => true,
            Listener::User { .. } => crate::access::access(s, slug)
                .await
                .is_ok_and(|access| who.allows(m, &access)),
        }
}

fn can_publish(p: &Principal) -> bool {
    !matches!(p, Principal::User { .. })
}

/// Whether an open connection may publish too: signed-in users and read-only access tokens only
/// listen.
async fn publishes(s: &RealtimeState, p: &Principal, token: Option<&str>, slug: &str) -> bool {
    match p {
        Principal::Operator { .. } | Principal::Member { .. } => {
            project_access(&s.identity, token, slug, true, Access::Write, Area::Data)
                .await
                .is_ok()
        }
        p => can_publish(p),
    }
}

/// Server-sent events: one `data:` line per message, `{"channel", "data", "at"}`.
async fn sse(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
    Query(q): Query<ConnectParams>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    let (principal, token) =
        caller(&s, &headers, q.access_token.as_deref(), &slug, Access::Read).await?;
    let patterns = parse_patterns(&slug, q.channels.as_deref().unwrap_or(""))?;
    if patterns.is_empty() {
        return Err(Error::invalid(
            "pass ?channels=, e.g. devices,mqtt:<project>/+/telemetry",
        ));
    }
    let who = listener(&s, &principal, token.as_deref()).await?;
    checked(&s, &slug, &who, &patterns).await?;
    tracing::debug!(project = %slug, actor = %principal.actor(), "realtime SSE opened");
    let rx = s.hub.subscribe(&slug);
    let ready = Event::default()
        .json_data(json!({ "channel": "_ready", "data": { "channels": patterns.len() } }))
        .map_err(|e| Error::Internal(e.into()))?;
    let first = futures_util::stream::once(async move { Ok(ready) });
    let mut recheck = tokio::time::interval_at(tokio::time::Instant::now() + s.recheck, s.recheck);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = (rx, (patterns, who), recheck, s.clone(), token, slug.clone());
    let rest = futures_util::stream::unfold(
        state,
        |(mut rx, (patterns, mut who), mut recheck, s, token, slug)| async move {
            loop {
                tokio::select! {
                    m = rx.recv() => match m {
                        Ok(m) if hears(&s, &slug, &who, &patterns, &m).await => {
                            let ev = Event::default().json_data(&*m).unwrap_or_default();
                            return Some((Ok(ev), (rx, (patterns, who), recheck, s, token, slug)));
                        }
                        Ok(_) => {}
                        Err(RecvError::Lagged(n)) => {
                            let ev = Event::default()
                                .json_data(json!({ "channel": "_lagged", "data": { "missed": n } }))
                                .unwrap_or_default();
                            return Some((Ok(ev), (rx, (patterns, who), recheck, s, token, slug)));
                        }
                        Err(RecvError::Closed) => return None,
                    },
                    _ = recheck.tick() => {
                        match rechecked(&s, token.as_deref(), &slug, &patterns).await {
                            Ok((_, now)) => who = now,
                            Err(_) => return None,
                        }
                    }
                }
            }
        },
    );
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
    let (principal, token) =
        caller(&s, &headers, q.access_token.as_deref(), &slug, Access::Read).await?;
    let who = listener(&s, &principal, token.as_deref()).await?;
    let publisher = publishes(&s, &principal, token.as_deref(), &slug).await;
    let patterns = parse_patterns(&slug, q.channels.as_deref().unwrap_or(""))?;
    checked(&s, &slug, &who, &patterns).await?;
    // Clients send small JSON (subscribe, publish): no 64 MiB messages.
    Ok(upgrade
        .max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| ws_loop(s, slug, publisher, who, token, patterns, socket))
        .into_response())
}

fn text(v: &impl Serialize) -> Message {
    Message::Text(serde_json::to_string(v).unwrap_or_default().into())
}

async fn ws_loop(
    s: RealtimeState,
    slug: String,
    mut publisher: bool,
    mut who: Listener,
    token: Option<String>,
    mut patterns: Vec<Pattern>,
    mut socket: WebSocket,
) {
    let mut rx = s.hub.subscribe(&slug);
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let mut recheck = tokio::time::interval_at(tokio::time::Instant::now() + s.recheck, s.recheck);
    let _ = socket
        .send(text(
            &json!({ "channel": "_ready", "data": { "channels": patterns.len() } }),
        ))
        .await;
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(m) if hears(&s, &slug, &who, &patterns, &m).await => {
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
                    let reply = handle_client(&s, &slug, publisher, &who, &mut patterns, &t).await;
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
            _ = recheck.tick() => {
                let (code, reason) = match rechecked(&s, token.as_deref(), &slug, &patterns).await {
                    Ok((p, now)) => {
                        who = now;
                        publisher = publishes(&s, &p, token.as_deref(), &slug).await;
                        continue;
                    }
                    Err(Error::Forbidden(_)) => (4003, "you may no longer listen to one of these channels"),
                    Err(_) => (4001, "the token no longer works"),
                };
                let _ = socket.send(Message::Close(Some(axum::extract::ws::CloseFrame {
                    code,
                    reason: reason.into(),
                }))).await;
                break;
            }
        }
    }
}

async fn handle_client(
    s: &RealtimeState,
    slug: &str,
    publisher: bool,
    who: &Listener,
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
                if let Err(e) = checked(s, slug, who, std::slice::from_ref(&p)).await {
                    return json!({ "error": e.to_string() });
                }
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
        if !publisher {
            return json!({ "error": "signed-in users can listen but not publish; publish from the product's backend" });
        }
        let org = match app_channel(&p.channel) {
            Ok(()) => org_id(s, slug, p.org.as_deref()).await,
            Err(e) => Err(e),
        };
        return match org {
            Ok(org) => {
                let n = match org {
                    Some(o) => s.hub.publish_in(slug, p.channel, &o, p.data),
                    None => s.hub.publish(slug, p.channel, p.data),
                };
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
    /// Into one organization (its Auth org's id or slug): only its members hear it.
    #[serde(default)]
    org: Option<String>,
}

/// The organization a message is published into, by its id. Listeners are matched by id, so a
/// slug is looked up; one that isn't the project's is an error, not a message nobody hears.
async fn org_id(s: &RealtimeState, slug: &str, org: Option<&str>) -> Result<Option<String>> {
    let Some(org) = org else { return Ok(None) };
    if let Ok(id) = org.parse::<uuid::Uuid>() {
        return Ok(Some(id.to_string()));
    }
    let id: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT o.id FROM auth.orgs o JOIN core.projects p ON p.id = o.project_id
          WHERE p.slug = $1 AND o.slug = $2",
    )
    .bind(slug)
    .bind(org)
    .fetch_optional(&s.identity.db)
    .await?;
    id.map(|id| Some(id.to_string()))
        .ok_or_else(|| Error::not_found(format!("no organization {org:?} in {slug:?}")))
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
    let (principal, _) = caller(&s, &headers, None, &slug, Access::Write).await?;
    if !can_publish(&principal) {
        return Err(Error::forbidden(
            "signed-in users can listen but not publish; publish from the product's backend",
        ));
    }
    app_channel(&body.channel)?;
    floor_core::projects::id_for_slug(&s.identity.db, &slug).await?;
    let n = match org_id(&s, &slug, body.org.as_deref()).await? {
        Some(o) => s.hub.publish_in(&slug, body.channel, &o, body.data),
        None => s.hub.publish(&slug, body.channel, body.data),
    };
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
