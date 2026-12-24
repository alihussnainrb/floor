//! Shells Floor holds between requests, for whoever can't keep a WebSocket open: AI tools.
//! What the shell prints waits here until it's asked for, as plain text without the terminal's
//! control codes. Only who opened one can use it, and it ends when nobody has for
//! [`UNUSED`].

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use floor_identity::Principal;
use floor_identity::ai_tools::ThroughMcp;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;
use uuid::Uuid;

use super::{Ask, Caller, Kind, MAX_SESSION, Terms, caller, cols, end, over, ring, rows, run};
use crate::RealtimeState;

const UNUSED: Duration = Duration::from_secs(10 * 60);
/// How long an ended shell's last words can still be read.
const AFTER: Duration = Duration::from_secs(5 * 60);
/// What waits to be read; past this the oldest goes.
const UNREAD: usize = 256 * 1024;
/// The shell has printed what it had to say: nothing more for this long.
const QUIET: Duration = Duration::from_millis(400);
const DEFAULT_WAIT: u64 = 2;
const MAX_WAIT: u64 = 60;
const MAX_TYPED: usize = 32 * 1024;

pub(super) fn router() -> Router<RealtimeState> {
    Router::new()
        .route("/projects/{slug}/devices/{hw}/connect/shell", post(open))
        .route(
            "/projects/{slug}/connect/shells/{id}",
            post(use_it).delete(close_it),
        )
}

#[derive(Default)]
pub(super) struct Held(Mutex<HashMap<Uuid, Arc<Shell>>>);

struct Shell {
    project: String,
    actor: String,
    ai_tool: Option<String>,
    typed: mpsc::Sender<Vec<u8>>,
    screen: Mutex<Screen>,
    /// It printed something, or ended.
    news: Notify,
    stop: Notify,
}

struct Screen {
    unread: VecDeque<u8>,
    left_out: u64,
    ended: Option<&'static str>,
    used: Instant,
    printed: Instant,
}

impl Shell {
    fn print(&self, b: &[u8]) {
        let mut screen = self.screen.lock().expect("shell lock");
        screen.unread.extend(b);
        let over = screen.unread.len().saturating_sub(UNREAD);
        screen.unread.drain(..over);
        screen.left_out += over as u64;
        screen.printed = Instant::now();
        drop(screen);
        self.news.notify_waiters();
    }

    /// What it printed since the last time, once there's `until` in it, or it's gone quiet, or
    /// `wait` has passed.
    async fn read(&self, id: Uuid, wait: Duration, until: Option<&str>) -> Said {
        let deadline = Instant::now() + wait;
        loop {
            let news = self.news.notified();
            tokio::pin!(news);
            // From here on, so that nothing printed while we look goes unnoticed.
            news.as_mut().enable();
            let next = {
                let mut screen = self.screen.lock().expect("shell lock");
                screen.used = Instant::now();
                let quiet_at = match until {
                    Some(text) => {
                        let seen = plain(screen.unread.make_contiguous()).contains(text);
                        seen.then(Instant::now)
                    }
                    None => (!screen.unread.is_empty()).then(|| screen.printed + QUIET),
                };
                let at = quiet_at.map_or(deadline, |q| q.min(deadline));
                if screen.ended.is_some() || at <= Instant::now() {
                    let left_out = std::mem::take(&mut screen.left_out);
                    let unread: Vec<u8> = std::mem::take(&mut screen.unread).into();
                    return Said {
                        session: id,
                        output: plain(&unread),
                        left_out,
                        ended: screen.ended,
                    };
                }
                at
            };
            tokio::select! {
                () = news => {}
                () = tokio::time::sleep_until(next) => {}
            }
        }
    }
}

#[derive(Serialize)]
struct Said {
    session: Uuid,
    /// What the shell printed since the last request.
    output: String,
    /// Bytes from before that nobody read in time.
    left_out: u64,
    /// Why it's over, once it is.
    ended: Option<&'static str>,
}

#[derive(Deserialize)]
struct Open {
    #[serde(default = "cols")]
    cols: u16,
    #[serde(default = "rows")]
    rows: u16,
}

async fn open(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<Open>,
) -> Result<(StatusCode, Json<Said>)> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let (taker, device) = oneshot::channel();
    let ask = Ask {
        kind: Kind::Shell,
        what: None,
        size: (body.cols.clamp(20, 500), body.rows.clamp(5, 200)),
        taker: Some(taker),
    };
    let id = ring(&s, &slug, &hw, &who, ask).await?.id;
    let terms = Terms::of(&slug, &hw, &who, Kind::Shell);
    let (mut answer, opened) = oneshot::channel::<Result<Arc<Shell>>>();
    // In a task of its own, so that the end is recorded whatever happens to the request.
    let task = s.clone();
    tokio::spawn(async move {
        match run::arrived(&task, id, &hw, device, &mut answer).await {
            Ok(ws) => {
                let (shell, typed) = hold(&task, id, &slug, who);
                let _ = answer.send(Ok(shell.clone()));
                keep(task, id, shell, terms, ws, typed).await;
            }
            Err(e) => {
                let _ = answer.send(Err(e));
            }
        }
    });
    let shell = opened
        .await
        .map_err(|_| Error::Internal(anyhow::anyhow!("a Connect shell's task ended early")))??;
    // Its greeting and first prompt.
    let said = shell
        .read(id, Duration::from_secs(DEFAULT_WAIT), None)
        .await;
    Ok((StatusCode::CREATED, Json(said)))
}

fn hold(
    s: &RealtimeState,
    id: Uuid,
    slug: &str,
    who: Caller,
) -> (Arc<Shell>, mpsc::Receiver<Vec<u8>>) {
    let (typed, rx) = mpsc::channel(16);
    let now = Instant::now();
    let shell = Arc::new(Shell {
        project: slug.to_owned(),
        actor: who.actor,
        ai_tool: who.ai_tool,
        typed,
        screen: Mutex::new(Screen {
            unread: VecDeque::new(),
            left_out: 0,
            ended: None,
            used: now,
            printed: now,
        }),
        news: Notify::new(),
        stop: Notify::new(),
    });
    let held = &s.connect.held.0;
    held.lock().expect("shells lock").insert(id, shell.clone());
    (shell, rx)
}

/// Pass what's typed to the device and keep what it prints, until either side is done.
async fn keep(
    s: RealtimeState,
    id: Uuid,
    shell: Arc<Shell>,
    terms: Terms,
    ws: WebSocket,
    mut typed: mpsc::Receiver<Vec<u8>>,
) {
    let (mut tx, mut rx) = ws.split();
    let (mut to_device, mut from_device) = (0i64, 0i64);
    let deadline = tokio::time::sleep(MAX_SESSION);
    tokio::pin!(deadline);
    let every = s.connect.recheck;
    let mut recheck = tokio::time::interval_at(Instant::now() + every, every);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let reason = loop {
        tokio::select! {
            () = &mut deadline => break "it reached 8 hours",
            () = shell.stop.notified() => break "it was closed",
            _ = recheck.tick() => {
                if shell.screen.lock().expect("shell lock").used.elapsed() > UNUSED {
                    break "nobody used it for 10 minutes";
                }
                if let Some(why) = over(&s, &terms).await { break why; }
            }
            Some(b) = typed.recv() => {
                to_device += i64::try_from(b.len()).unwrap_or(0);
                if tx.send(Message::Binary(b.into())).await.is_err() { break "the device went away"; }
            }
            m = rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    from_device += i64::try_from(b.len()).unwrap_or(0);
                    shell.print(&b);
                }
                Some(Ok(Message::Text(t))) => {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
                    if v["type"] == "exit" { break "the shell exited"; }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break "the device went away",
                Some(Ok(_)) => {}
            },
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), tx.send(Message::Close(None))).await;
    s.connect.open.lock().expect("connect lock").remove(&id);
    shell.screen.lock().expect("shell lock").ended = Some(reason);
    shell.news.notify_waiters();
    end(&s, id, reason, None, to_device, from_device).await;
    tokio::time::sleep(AFTER).await;
    s.connect.held.0.lock().expect("shells lock").remove(&id);
}

/// The shell `id`, if `who` opened it.
fn find(s: &RealtimeState, slug: &str, id: Uuid, who: &Caller) -> Result<Arc<Shell>> {
    let held = s.connect.held.0.lock().expect("shells lock");
    held.get(&id)
        .filter(|h| h.project == slug && h.actor == who.actor && h.ai_tool == who.ai_tool)
        .cloned()
        .ok_or_else(|| Error::not_found("no such shell of yours is open; open one again"))
}

#[derive(Deserialize)]
struct Use {
    /// What to type, with a new line for Enter. Left out, it only reads.
    text: Option<String>,
    /// Wait at most this many seconds for the shell to print: 0 to 60, 2 unless you say.
    wait_secs: Option<u64>,
    /// Wait for this text, instead of for the shell to go quiet.
    until: Option<String>,
}

async fn use_it(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, id)): Path<(String, Uuid)>,
    Json(body): Json<Use>,
) -> Result<Json<Said>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let shell = find(&s, &slug, id, &who)?;
    let wait = body.wait_secs.unwrap_or(DEFAULT_WAIT);
    if wait > MAX_WAIT {
        return Err(Error::invalid(format!("wait_secs is 0 to {MAX_WAIT}")));
    }
    if let Some(text) = body.text.filter(|t| !t.is_empty()) {
        if text.len() > MAX_TYPED {
            return Err(Error::invalid(format!(
                "at most {} KiB is typed at once",
                MAX_TYPED / 1024
            )));
        }
        // The Enter key sends a carriage return.
        let keys = text.replace("\r\n", "\r").replace('\n', "\r").into_bytes();
        let over = shell.screen.lock().expect("shell lock").ended.is_some();
        if !over {
            // A shell that ends just now says so in the answer.
            let _ = shell
                .typed
                .send_timeout(keys, Duration::from_secs(10))
                .await;
        }
    }
    let until = body.until.as_deref().filter(|u| !u.is_empty());
    Ok(Json(shell.read(id, Duration::from_secs(wait), until).await))
}

async fn close_it(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    find(&s, &slug, id, &who)?.stop.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

/// What a terminal would show of `bytes`, near enough to read: no colours, cursor moves or
/// window titles.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                Some('(' | ')' | '#') => {
                    chars.next();
                }
                _ => {}
            },
            // Back to the start of the line: what comes next is written over it.
            '\r' => {
                if chars.peek() != Some(&'\n') && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            '\x08' => {
                if !out.ends_with('\n') {
                    out.pop();
                }
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_terminal_reads_as_text() {
        let prompt = "\x1b]0;pi@gate: ~\x07\x1b[?2004h\x1b[01;32mpi@gate\x1b[00m:~$ ls\r\n\
                      \x1b[?2004l\r\x1b[0m\x1b[01;34mbin\x1b[0m  notes.txt\r\n";
        assert_eq!(plain(prompt.as_bytes()), "pi@gate:~$ ls\nbin  notes.txt\n");
        assert_eq!(plain(b"10%\r50%\r100%\r\n"), "10%\n50%\n100%\n");
        assert_eq!(plain(b"ax\x08b\x07\x1b(B\tc"), "ab\tc");
        assert_eq!(plain(b"\x1bP1$r\x1b\\ok\x1b[3"), "ok");
        assert_eq!(plain("21 °C".as_bytes()), "21 °C");
    }
}
