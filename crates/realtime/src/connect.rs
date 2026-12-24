//! Floor Connect: a shell on a Linux device, from the console, the CLI or a script, without
//! opening a port on the device. And, for the CLI and AI tools, one command at a time, the
//! device's logs, a health check and its files (`connect/run.rs`), and a shell Floor holds
//! between requests (`connect/shells.rs`). And the device's screen, live or as a picture.
//!
//! 1. A person asks for a session: `POST /v1/projects/{slug}/devices/{hw}/connect`. Floor keeps
//!    two single-use tickets for a minute (one for the device, one for the person) and rings
//!    the device on MQTT: `<project>/<device>/connect/ring` with
//!    `{"session", "ticket", "url", "kind": "shell", "cols", "rows", "expires_at"}`.
//! 2. The device's agent, if its owner turned Connect on (`ConnectPolicy` in the Rust device
//!    SDK; Floor can't turn that on from here), opens a WebSocket out to `url` with its ticket
//!    and starts a shell.
//! 3. The person's side opens `/v1/connect/sessions/{id}/client?ticket=…`. Floor pipes the two
//!    together: binary frames are terminal bytes; text frames are JSON:
//!    `{"type":"resize","cols","rows"}` (person → device), `{"type":"exit","code"}` (device →
//!    person), and from Floor `{"type":"status","state":"waiting"|"connected"}` and
//!    `{"type":"error","message"}`.
//!
//! The screen (`"kind": "screen"`) goes the same way with VNC's bytes in the binary frames, and
//! `{"type":"error","message"}` from a device that can't show it. Its ring is on
//! `<project>/<device>/connect/screen`, which only a device that shows its screen listens to.
//!
//! For anything but those two, Floor is the person's side itself: the device's WebSocket goes
//! to whichever request rang it ([`Slot::taker`]).
//!
//! AI tools may read a device's logs and its health check. The rest waits for an owner of the
//! project's team to turn it on (`devices.connect_settings`).
//!
//! Every session is a row in `devices.connect_sessions` (who, when, how long, bytes, how it
//! ended), shown on the device's page and announced on the project's `devices` channel.
//! Sessions live in this floord's memory: both sides must reach the same floord.

mod run;
mod shells;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use floor_core::addresses::CONNECT_AGENT;
use floor_core::{Error, ProjectAddress, Result};
use floor_identity::Principal;
use floor_identity::ai_tools::{self, ThroughMcp};
use floor_identity::auth::{Access, Area, project_access};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::RealtimeState;

/// How long the tickets wait for both sides.
const TICKET_TTL: Duration = Duration::from_secs(60);
/// How long to wait for a device that isn't there now but was a moment ago.
const COMES_BACK: Duration = Duration::from_secs(20);
/// A device that connected just now has this long to say it listens for rings.
const SETTLES: Duration = Duration::from_secs(5);
/// How long one side waits for the other once it's in.
const PAIR_WAIT: Duration = Duration::from_secs(30);
/// A session with nothing typed or printed for this long ends.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// The longest a session lasts.
const MAX_SESSION: Duration = Duration::from_secs(8 * 60 * 60);
/// How often an open session checks that its device is still approved and its person may still
/// open one: it ends at most this long after either stops being true.
const RECHECK: Duration = Duration::from_secs(30);
/// Sessions open at once on one device, and in one project.
const PER_DEVICE: usize = 3;
const PER_PROJECT: usize = 20;
/// Biggest frame either side may send.
const MAX_FRAME: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Device,
    Person,
}

struct Slot {
    project: String,
    hw: String,
    /// What the person signed in with, to check it again while the session is open.
    token: Option<String>,
    device_ticket: Vec<u8>,
    person_ticket: Vec<u8>,
    expires: tokio::time::Instant,
    /// The side that came first, waiting for the other.
    waiting: Option<(Side, WebSocket)>,
    /// The request of Floor's own that waits for the device, when there's no person's side.
    taker: Option<tokio::sync::oneshot::Sender<WebSocket>>,
    /// Each side may come once.
    came: Vec<Side>,
    paired: bool,
}

/// Where Floor rings a device, below its own topic: for its screen, and for the rest.
const RING: &str = "connect/ring";
const SCREEN_RING: &str = "connect/screen";

/// Whether `topic` is a device's ring. It carries the ticket that lets the device in, so it's
/// between Floor and the device alone: nobody listening to the project hears it, and only
/// Floor sends it.
pub fn is_ring(topic: &str) -> bool {
    topic
        .splitn(3, '/')
        .nth(2)
        .is_some_and(|rest| rest == RING || rest == SCREEN_RING)
}

/// Sessions not over yet, by id.
pub struct Sessions {
    open: Mutex<HashMap<Uuid, Slot>>,
    /// Shells Floor holds for whoever comes back to them.
    held: shells::Held,
    recheck: Duration,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::rechecked_every(RECHECK)
    }
}

impl Sessions {
    /// Sessions whose device and person are checked again this often.
    pub fn rechecked_every(recheck: Duration) -> Self {
        Self {
            open: Mutex::default(),
            held: shells::Held::default(),
            recheck,
        }
    }

    fn count(&self, project: &str, hw: Option<&str>) -> usize {
        self.open
            .lock()
            .expect("connect lock")
            .values()
            .filter(|s| s.project == project && hw.is_none_or(|h| s.hw == h))
            .count()
    }
}

pub fn project_router(state: RealtimeState) -> Router {
    Router::new()
        .route(
            "/projects/{slug}/devices/{hw}/connect",
            get(run::info).post(start),
        )
        .route("/projects/{slug}/connect/sessions", get(list))
        .merge(run::router())
        .merge(shells::router())
        .with_state(state)
}

/// The WebSockets: tickets stand in for tokens (browsers can't set headers on one).
pub fn public_router(state: RealtimeState) -> Router {
    Router::new()
        .route("/connect/agent", get(agent))
        .route("/connect/sessions/{id}/client", get(client))
        .with_state(state)
}

fn ticket() -> Result<(String, Vec<u8>)> {
    let t = floor_identity::tokens::generate("flx_")?;
    let h = hash(&t);
    Ok((t, h))
}

fn hash(t: &str) -> Vec<u8> {
    floor_identity::tokens::hash(t)
}

#[derive(Deserialize)]
struct Start {
    #[serde(default = "shell")]
    kind: String,
    #[serde(default = "cols")]
    cols: u16,
    #[serde(default = "rows")]
    rows: u16,
}

fn shell() -> String {
    "shell".into()
}
fn cols() -> u16 {
    100
}
fn rows() -> u16 {
    30
}

#[derive(Serialize)]
struct Started {
    session: Uuid,
    /// For the person's side, once: `/v1/connect/sessions/{session}/client?ticket=…`.
    ticket: String,
    path: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

/// Who's asking, and through which AI tool if it's one.
struct Caller {
    actor: String,
    ai_tool: Option<String>,
    token: Option<String>,
}

/// Who asks for a session: a person (super admin or the project's team) or their AI tool, never
/// a service token or the admin token.
async fn caller(
    s: &RealtimeState,
    p: &Principal,
    headers: &HeaderMap,
    mcp: Option<&ThroughMcp>,
) -> Result<Caller> {
    if !matches!(p, Principal::Operator { .. } | Principal::Member { .. }) {
        return Err(Error::forbidden(
            "only a person, or their AI tool, can use Floor Connect",
        ));
    }
    let token = floor_identity::auth::bearer_of(headers);
    Ok(Caller {
        actor: p.actor(),
        ai_tool: ai_tools::asking(&s.identity.db, token, mcp).await?,
        token: token.map(str::to_owned),
    })
}

/// Whether AI tools may control the project's devices: an owner turned it on.
async fn ai_tools_allowed(db: &sqlx::PgPool, slug: &str) -> Result<bool> {
    let on: Option<bool> = sqlx::query_scalar(
        "SELECT c.ai_tools FROM devices.connect_settings c JOIN core.projects p ON p.id = c.project_id
          WHERE p.slug = $1",
    )
    .bind(slug)
    .fetch_optional(db)
    .await?;
    Ok(on.unwrap_or(false))
}

/// What a session is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Shell,
    Command,
    Logs,
    Check,
    Read,
    Write,
    Screen,
    Screenshot,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Command => "command",
            Self::Logs => "logs",
            Self::Check => "check",
            Self::Read => "read",
            Self::Write => "write",
            Self::Screen => "screen",
            Self::Screenshot => "screenshot",
        }
    }

    /// Only looks, with commands of Floor's own: AI tools and look-only tokens may.
    fn looks(self) -> bool {
        matches!(self, Self::Logs | Self::Check)
    }

    /// Shows what's on the screen, which the device's owner can turn off by itself.
    fn sees(self) -> bool {
        matches!(self, Self::Screen | Self::Screenshot)
    }

    /// What the device is asked for: a terminal, its screen, or a command without either.
    fn asked(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Screen => "screen",
            _ => "command",
        }
    }

    fn ring(self) -> &'static str {
        match self {
            Self::Screen => SCREEN_RING,
            _ => RING,
        }
    }
}

/// What to ask a device for.
struct Ask<'a> {
    kind: Kind,
    /// The command, or the file's path, for the record.
    what: Option<&'a str>,
    size: (u16, u16),
    /// Gets the device's side, when Floor is the other one itself.
    taker: Option<tokio::sync::oneshot::Sender<WebSocket>>,
}

/// A session that's been rung for.
struct Rung {
    id: Uuid,
    person_ticket: String,
    expires_at: OffsetDateTime,
}

/// Start a session and ring its device.
async fn ring(s: &RealtimeState, slug: &str, hw: &str, who: &Caller, ask: Ask<'_>) -> Result<Rung> {
    let Ask {
        kind,
        what,
        size: (cols, rows),
        taker,
    } = ask;
    if who.ai_tool.is_some() && !kind.looks() && !ai_tools_allowed(&s.identity.db, slug).await? {
        return Err(Error::forbidden(format!(
            "AI tools can read {slug}'s device logs and health check, not control its devices or see \
             their screens. \
             An owner of the team can allow it in the project's settings in Floor's console"
        )));
    }
    let device: Option<(Uuid, Uuid, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT d.id, p.id, d.status, d.online, d.address FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(slug)
    .bind(hw)
    .fetch_optional(&s.identity.db)
    .await?;
    let Some((device_id, project_id, status, online, address)) = device else {
        return Err(Error::not_found(format!("no device {hw} in {slug}")));
    };
    if status != "active" {
        return Err(Error::conflict("approve the device first"));
    }
    let online = there(s, slug, hw, online, kind).await;
    if !online {
        return Err(Error::conflict(format!(
            "{hw} is offline; it can answer once it's connected"
        )));
    }
    if !answers(s, slug, hw, RING) {
        return Err(Error::conflict(format!(
            "{hw} is online, but its own program doesn't answer Floor Connect. It's turned on in \
             that program: https://usefloor.dev/docs/services/floor-connect"
        )));
    }
    if kind.sees() && !answers(s, slug, hw, SCREEN_RING) {
        return Err(Error::conflict(format!(
            "{hw} doesn't show its screen. floor-agent does from version 0.4, unless its config \
             says screen = false: https://usefloor.dev/docs/services/floor-connect#the-screen"
        )));
    }
    if s.connect.count(slug, Some(hw)) >= PER_DEVICE {
        return Err(Error::conflict(format!(
            "{hw} has {PER_DEVICE} sessions open already; close one first"
        )));
    }
    if s.connect.count(slug, None) >= PER_PROJECT {
        return Err(Error::conflict(format!(
            "{slug} has {PER_PROJECT} sessions open already"
        )));
    }

    let id = Uuid::now_v7();
    let (device_ticket, device_hash) = ticket()?;
    let (person_ticket, person_hash) = ticket()?;
    let expires_at = OffsetDateTime::now_utc() + TICKET_TTL;
    sqlx::query(
        "INSERT INTO devices.connect_sessions
                (id, project_id, device_id, hardware_id, kind, actor, what, ai_tool)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(project_id)
    .bind(device_id)
    .bind(hw)
    .bind(kind.as_str())
    .bind(&who.actor)
    .bind(what)
    .bind(&who.ai_tool)
    .execute(&s.identity.db)
    .await?;
    s.connect.open.lock().expect("connect lock").insert(
        id,
        Slot {
            project: slug.to_owned(),
            hw: hw.to_owned(),
            token: who.token.clone(),
            device_ticket: device_hash,
            person_ticket: person_hash,
            expires: tokio::time::Instant::now() + TICKET_TTL,
            waiting: None,
            taker,
            came: Vec::new(),
            paired: false,
        },
    );

    // At the address the device signed in at: it opens a session nowhere else.
    let url = format!(
        "{}{CONNECT_AGENT}",
        address
            .as_deref()
            .unwrap_or(&s.identity.issuer)
            .trim_end_matches('/')
    );
    let ring = json!({
        "session": id,
        "ticket": device_ticket,
        "url": url,
        "kind": kind.asked(),
        "cols": cols,
        "rows": rows,
        "expires_at": expires_at.format(&time::format_description::well_known::Rfc3339).unwrap_or_default(),
    });
    let topic = format!("{slug}/{hw}/{}", kind.ring());
    let heard = listeners(s, slug, hw, &topic);
    if let Err(e) = s.bridge.publish(&topic, &ring, false).await {
        s.connect.open.lock().expect("connect lock").remove(&id);
        end(
            s,
            id,
            "Floor wasn't connected to its MQTT broker",
            None,
            0,
            0,
        )
        .await;
        return Err(e);
    }
    let username = format!("{slug}:{hw}");
    tokio::spawn(ring_again(s.clone(), id, username, topic, ring, heard));
    s.hub.publish(
        slug,
        "devices".into(),
        json!({ "type": "connect.started", "device": hw, "session": id, "kind": kind.as_str(), "by": who.actor }),
    );
    Ok(Rung {
        id,
        person_ticket,
        expires_at,
    })
}

/// The device's connections that would get a message on `topic`.
fn listeners(s: &RealtimeState, slug: &str, hw: &str, topic: &str) -> Vec<u64> {
    s.bridge
        .broker()
        .map(|b| b.listeners(&format!("{slug}:{hw}"), topic))
        .unwrap_or_default()
}

/// Whether the device is connected, going by the broker. One that shows `online` and isn't there
/// is between two connections: it gets a moment to come back, and to listen for rings.
async fn there(s: &RealtimeState, slug: &str, hw: &str, online: bool, kind: Kind) -> bool {
    let username = format!("{slug}:{hw}");
    let listens =
        || answers(s, slug, hw, RING) && (!kind.sees() || answers(s, slug, hw, SCREEN_RING));
    let until = tokio::time::Instant::now() + COMES_BACK;
    loop {
        let up = s.bridge.broker().and_then(|b| b.connected_for(&username));
        let late = tokio::time::Instant::now() >= until;
        match up {
            Some(_) if listens() || late => return true,
            Some(up) if up >= SETTLES => return true,
            None if !online || late => return false,
            _ => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
}

/// A ring sent into a connection that was already dead is lost, and the device finds out later
/// than Floor's person has patience. When it's back on a new connection before it has answered,
/// it's rung again. (Its ticket works once, so ringing twice opens one session.)
async fn ring_again(
    s: RealtimeState,
    id: Uuid,
    username: String,
    topic: String,
    ring: serde_json::Value,
    mut heard: Vec<u64>,
) {
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let waits = s
            .connect
            .open
            .lock()
            .expect("connect lock")
            .get(&id)
            .is_some_and(|slot| {
                !slot.came.contains(&Side::Device) && tokio::time::Instant::now() < slot.expires
            });
        if !waits {
            return;
        }
        let Some(broker) = s.bridge.broker() else {
            return;
        };
        let new: Vec<u64> = broker
            .listeners(&username, &topic)
            .into_iter()
            .filter(|c| !heard.contains(c))
            .collect();
        if !new.is_empty() && s.bridge.publish(&topic, &ring, false).await.is_ok() {
            tracing::debug!(session = %id, %username, "rang the device again");
            heard.extend(new);
        }
    }
}

/// Whether the device's own program listens for this ring.
fn answers(s: &RealtimeState, slug: &str, hw: &str, ring: &str) -> bool {
    s.bridge
        .broker()
        .is_some_and(|b| b.hears(&format!("{slug}:{hw}"), &format!("{slug}/{hw}/{ring}")))
}

async fn start(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<Started>)> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    if who.ai_tool.is_some() {
        // Its tickets are for a program that opens a WebSocket.
        return Err(Error::forbidden(format!(
            "an AI tool opens its shell with POST /v1/projects/{slug}/devices/{hw}/connect/shell, \
             and sees the screen with POST /v1/projects/{slug}/devices/{hw}/connect/screenshot"
        )));
    }
    let kind = match body.kind.as_str() {
        "shell" => Kind::Shell,
        "screen" => Kind::Screen,
        _ => return Err(Error::invalid("a session's kind is shell or screen")),
    };
    let ask = Ask {
        kind,
        what: None,
        size: (body.cols.clamp(20, 500), body.rows.clamp(5, 200)),
        taker: None,
    };
    let rung = ring(&s, &slug, &hw, &who, ask).await?;
    let id = rung.id;
    // Nobody came: forget it.
    tokio::spawn(async move {
        tokio::time::sleep(TICKET_TTL + PAIR_WAIT).await;
        let unpaired = {
            let mut open = s.connect.open.lock().expect("connect lock");
            match open.get(&id) {
                Some(slot) if !slot.paired => open.remove(&id),
                _ => None,
            }
        };
        if let Some(mut slot) = unpaired {
            let reason = match slot.waiting.as_ref().map(|w| w.0) {
                Some(Side::Person) | None => "the device didn't answer",
                Some(Side::Device) if kind == Kind::Screen => "nobody opened the screen",
                Some(Side::Device) => "nobody opened the terminal",
            };
            if let Some((_, ws)) = slot.waiting.take() {
                close(ws, reason).await;
            }
            end(&s, id, reason, None, 0, 0).await;
        }
    });
    Ok((
        StatusCode::CREATED,
        Json(Started {
            session: id,
            path: format!(
                "/v1/connect/sessions/{id}/client?ticket={}",
                rung.person_ticket
            ),
            ticket: rung.person_ticket,
            expires_at: rung.expires_at,
        }),
    ))
}

#[derive(Deserialize)]
struct AgentQuery {
    session: Uuid,
    ticket: String,
}

#[derive(Deserialize)]
struct ClientQuery {
    ticket: String,
}

async fn agent(
    State(s): State<RealtimeState>,
    at: Option<Extension<ProjectAddress>>,
    Query(q): Query<AgentQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(Extension(at)) = at {
        let open = s.connect.open.lock().expect("connect lock");
        if open
            .get(&q.session)
            .is_some_and(|o| o.project != at.project)
        {
            return bad_ticket();
        }
    }
    come(s, q.session, Side::Device, &q.ticket, ws)
}

async fn client(
    State(s): State<RealtimeState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ClientQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    come(s, id, Side::Person, &q.ticket, ws)
}

fn bad_ticket() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        "this session's ticket is wrong, used or expired; start the session again",
    )
        .into_response()
}

/// One side arrives: check its ticket (once), then wait for the other side or pipe to it.
fn come(s: RealtimeState, id: Uuid, side: Side, ticket: &str, ws: WebSocketUpgrade) -> Response {
    let presented = hash(ticket);
    {
        let mut open = s.connect.open.lock().expect("connect lock");
        let ok = open.get_mut(&id).is_some_and(|slot| {
            let want = match side {
                Side::Device => &slot.device_ticket,
                Side::Person => &slot.person_ticket,
            };
            let fresh = tokio::time::Instant::now() < slot.expires && !slot.came.contains(&side);
            if fresh && *want == presented {
                slot.came.push(side);
                true
            } else {
                false
            }
        });
        if !ok {
            return bad_ticket();
        }
    }
    ws.max_frame_size(MAX_FRAME)
        .max_message_size(MAX_FRAME)
        .on_upgrade(move |socket| arrive(s, id, side, socket))
}

async fn arrive(s: RealtimeState, id: Uuid, side: Side, mut socket: WebSocket) {
    enum Next {
        Pair(Box<WebSocket>, Terms),
        Hand(tokio::sync::oneshot::Sender<WebSocket>),
        Wait,
        Gone,
    }
    let next = {
        let mut open = s.connect.open.lock().expect("connect lock");
        match open.get_mut(&id) {
            None => Next::Gone,
            Some(slot) => match (slot.taker.take(), slot.waiting.take()) {
                (Some(taker), _) => {
                    slot.paired = true;
                    Next::Hand(taker)
                }
                (None, Some((_, other))) => {
                    slot.paired = true;
                    Next::Pair(
                        Box::new(other),
                        Terms {
                            project: slot.project.clone(),
                            hw: slot.hw.clone(),
                            token: slot.token.clone(),
                            access: Access::Write,
                            ai: false,
                        },
                    )
                }
                (None, None) => Next::Wait,
            },
        }
    };
    let (other, terms) = match next {
        Next::Pair(other, terms) => (*other, terms),
        Next::Gone => return close(socket, "this session ended").await,
        Next::Hand(taker) => {
            connected(&s, id).await;
            // The request that rang is gone, and so is this: the device hears it close.
            let _ = taker.send(socket);
            return;
        }
        Next::Wait => {
            if side == Side::Person {
                let _ = socket
                    .send(Message::Text(
                        json!({"type":"status","state":"waiting"})
                            .to_string()
                            .into(),
                    ))
                    .await;
            }
            // Wait in the slot: the other side, or the timeout, takes it.
            let refused = {
                let mut open = s.connect.open.lock().expect("connect lock");
                match open.get_mut(&id) {
                    Some(slot) if slot.waiting.is_none() && !slot.paired => {
                        slot.waiting = Some((side, socket));
                        None
                    }
                    _ => Some(socket),
                }
            };
            if let Some(socket) = refused {
                close(socket, "this session ended").await;
            }
            return;
        }
    };
    let (device, mut person) = match side {
        Side::Device => (socket, other),
        Side::Person => (other, socket),
    };
    let _ = person
        .send(Message::Text(
            json!({"type":"status","state":"connected"})
                .to_string()
                .into(),
        ))
        .await;
    connected(&s, id).await;
    let (reason, to_device, from_device) = pipe(&s, &terms, device, person).await;
    s.connect.open.lock().expect("connect lock").remove(&id);
    end(&s, id, &reason, None, to_device, from_device).await;
}

async fn connected(s: &RealtimeState, id: Uuid) {
    sqlx::query("UPDATE devices.connect_sessions SET connected_at = now() WHERE id = $1")
        .bind(id)
        .execute(&s.identity.db)
        .await
        .ok();
}

/// What has to stay true for a session to go on.
struct Terms {
    project: String,
    hw: String,
    token: Option<String>,
    access: Access,
    /// An AI tool controls the device, which the project has to go on allowing.
    ai: bool,
}

impl Terms {
    fn of(slug: &str, hw: &str, who: &Caller, kind: Kind) -> Self {
        Self {
            project: slug.to_owned(),
            hw: hw.to_owned(),
            token: who.token.clone(),
            access: if kind.looks() {
                Access::Read
            } else {
                Access::Write
            },
            ai: who.ai_tool.is_some() && !kind.looks(),
        }
    }
}

/// Why the session has to end now, if it does. A database that doesn't answer isn't a reason:
/// the next check asks again.
async fn over(s: &RealtimeState, t: &Terms) -> Option<&'static str> {
    let status: std::result::Result<Option<String>, _> = sqlx::query_scalar(
        "SELECT d.status FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(&t.project)
    .bind(&t.hw)
    .fetch_optional(&s.identity.db)
    .await;
    if status.is_ok_and(|st| st.as_deref() != Some("active")) {
        return Some("the device was revoked");
    }
    if t.ai
        && matches!(
            ai_tools_allowed(&s.identity.db, &t.project).await,
            Ok(false)
        )
    {
        return Some("AI tools may not control this project's devices any more");
    }
    match project_access(
        &s.identity,
        t.token.as_deref(),
        &t.project,
        false,
        t.access,
        Area::Devices,
    )
    .await
    {
        Err(Error::Unauthorized | Error::Forbidden(_) | Error::NotFound(_)) => {
            Some("the person can't open sessions here any more")
        }
        _ => None,
    }
}

/// Pipe the two sockets until one closes, the shell exits, the screen fails, time runs out, or the device or the
/// person loses access. Answers why it ended and the bytes each way.
async fn pipe(
    s: &RealtimeState,
    terms: &Terms,
    device: WebSocket,
    person: WebSocket,
) -> (String, i64, i64) {
    let (mut dev_tx, mut dev_rx) = device.split();
    let (mut per_tx, mut per_rx) = person.split();
    let (mut to_device, mut from_device) = (0i64, 0i64);
    let deadline = tokio::time::sleep(MAX_SESSION);
    tokio::pin!(deadline);
    let every = s.connect.recheck;
    let mut recheck = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Something typed or printed; a ping isn't.
    let mut active = tokio::time::Instant::now();
    let mut failed = None;
    let reason = loop {
        tokio::select! {
            () = &mut deadline => break "it reached 8 hours",
            () = tokio::time::sleep_until(active + IDLE) => break "nothing happened for 30 minutes",
            _ = recheck.tick() => {
                if let Some(why) = over(s, terms).await { break why; }
            }
            m = per_rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    active = tokio::time::Instant::now();
                    to_device += i64::try_from(b.len()).unwrap_or(0);
                    if dev_tx.send(Message::Binary(b)).await.is_err() { break "the device went away"; }
                }
                Some(Ok(Message::Text(t))) => {
                    if dev_tx.send(Message::Text(t)).await.is_err() { break "the device went away"; }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break CLOSED,
                Some(Ok(_)) => {}
            },
            m = dev_rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    active = tokio::time::Instant::now();
                    from_device += i64::try_from(b.len()).unwrap_or(0);
                    if per_tx.send(Message::Binary(b)).await.is_err() { break CLOSED; }
                }
                Some(Ok(Message::Text(t))) => {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
                    let _ = per_tx.send(Message::Text(t)).await;
                    if v["type"] == "exit" { break "the shell exited"; }
                    if v["type"] == "error" {
                        failed = v["message"].as_str().map(|m| m.chars().take(300).collect());
                        break "the device couldn't show it";
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break "the device went away",
                Some(Ok(_)) => {}
            },
        }
    };
    let frame = Message::Close(Some(CloseFrame {
        code: 1000,
        reason: reason.into(),
    }));
    let _ = per_tx.send(frame.clone()).await;
    let _ = dev_tx.send(frame).await;
    let reason = failed.unwrap_or_else(|| reason.to_owned());
    (reason, to_device, from_device)
}

/// Why a session ended that its person left.
const CLOSED: &str = "the person closed it";

async fn close(mut ws: WebSocket, reason: &str) {
    let _ = ws
        .send(Message::Text(
            json!({"type":"error","message": reason}).to_string().into(),
        ))
        .await;
    let _ = ws
        .send(Message::Close(Some(CloseFrame {
            code: 1000,
            reason: reason.to_owned().into(),
        })))
        .await;
}

async fn end(
    s: &RealtimeState,
    id: Uuid,
    reason: &str,
    exit_code: Option<i32>,
    to_device: i64,
    from_device: i64,
) {
    let row: Option<(String, String)> = sqlx::query_as(
        "UPDATE devices.connect_sessions c
            SET ended_at = now(), end_reason = $2, bytes_in = $3, bytes_out = $4, exit_code = $5
           FROM core.projects p
          WHERE c.id = $1 AND p.id = c.project_id AND c.ended_at IS NULL
      RETURNING p.slug, c.hardware_id",
    )
    .bind(id)
    .bind(reason)
    .bind(to_device)
    .bind(from_device)
    .bind(exit_code)
    .fetch_optional(&s.identity.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!(error = %e, "couldn't record a Connect session's end");
        None
    });
    if let Some((slug, hw)) = row {
        s.hub.publish(
            &slug,
            "devices".into(),
            json!({ "type": "connect.ended", "device": hw, "session": id, "reason": reason }),
        );
    }
}

/// Sessions a stopped floord never recorded the end of: any older than one can last. (Not all
/// open ones: another floord may be piping them.)
pub(crate) async fn close_forgotten(s: &RealtimeState) -> Result<u64> {
    Ok(sqlx::query(
        "UPDATE devices.connect_sessions SET ended_at = now(), end_reason = 'Floor restarted'
          WHERE ended_at IS NULL AND started_at < now() - make_interval(secs => $1)",
    )
    .bind((MAX_SESSION + TICKET_TTL + PAIR_WAIT).as_secs_f64())
    .execute(&s.identity.db)
    .await?
    .rows_affected())
}

#[derive(Deserialize)]
struct ListQuery {
    device: Option<String>,
    limit: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
struct SessionRow {
    id: Uuid,
    hardware_id: String,
    /// `shell`, `command`, `logs`, `check` (the health check), `read` or `write` (a file),
    /// `screen` or `screenshot`.
    kind: String,
    /// The command, or the file's path.
    what: Option<String>,
    actor: String,
    /// The AI tool that did it for them, by name.
    ai_tool: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    connected_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    ended_at: Option<OffsetDateTime>,
    end_reason: Option<String>,
    /// A command's.
    exit_code: Option<i32>,
    bytes_in: i64,
    bytes_out: i64,
}

/// A project's sessions (or one device's), newest first.
async fn list(
    State(s): State<RealtimeState>,
    Path(slug): Path<String>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<SessionRow>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT c.id, c.hardware_id, c.kind, c.what, c.actor, c.ai_tool, c.started_at,
                    c.connected_at, c.ended_at, c.end_reason, c.exit_code, c.bytes_in, c.bytes_out
               FROM devices.connect_sessions c JOIN core.projects p ON p.id = c.project_id
              WHERE p.slug = $1 AND ($2::text IS NULL OR c.hardware_id = $2)
              ORDER BY c.started_at DESC LIMIT $3",
        )
        .bind(&slug)
        .bind(q.device.as_deref())
        .bind(q.limit.unwrap_or(50).clamp(1, 200))
        .fetch_all(&s.identity.db)
        .await?,
    ))
}
