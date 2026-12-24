//! Floor Connect without a terminal: one command on a device, and what Floor makes of that:
//! the device's logs, a health check, a picture of its screen, reading and writing a file.
//!
//! The ring says `"kind": "command"`. The device opens its WebSocket as for a shell and Floor
//! sends `{"type":"run","command","timeout_secs"}`, then what the command reads on its input as
//! binary frames, then `{"type":"eof"}`. The device runs it as its policy's user and sends
//! binary frames whose first byte says which output the rest is (1 its output, 2 its errors),
//! then `{"type":"exit","code"}`, with `"timed_out": true` and no code when it ran too long.

use std::collections::VecDeque;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use floor::api::{ConnectFile, ConnectInfo, ConnectOutput, ConnectPicture};
use floor_core::{Error, Result};
use floor_identity::Principal;
use floor_identity::ai_tools::ThroughMcp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::Instant;
use uuid::Uuid;

use super::{
    Ask, Caller, Kind, RING, SCREEN_RING, Terms, ai_tools_allowed, answers, caller, end, over, ring,
};
use crate::RealtimeState;

/// How long an online device has to open its side after the ring.
const ANSWER_IN: Duration = Duration::from_secs(45);
/// Past a command's own time, how long the device has to stop it and say so.
const STOP_IN: Duration = Duration::from_secs(15);
const DEFAULT_SECS: u64 = 30;
const MAX_SECS: u64 = 300;
const MAX_COMMAND: usize = 16 * 1024;
/// How much of a command its record keeps, in characters.
const RECORDED: usize = 2000;
/// What's kept of each output: the first and the last half of this.
const KEEP: usize = 256 * 1024;
/// A command that prints more than this is stopped: it's somebody's mobile data.
const MAX_PRINTED: u64 = 16 * 1024 * 1024;
/// The biggest file read or written.
const MAX_FILE: usize = 1024 * 1024;
const MAX_LINES: u32 = 2000;
/// The biggest picture of a screen: several monitors full of photos fit.
const MAX_PICTURE: usize = 12 * 1024 * 1024;

pub(super) fn router() -> Router<RealtimeState> {
    Router::new()
        .route("/projects/{slug}/devices/{hw}/connect/run", post(run))
        .route("/projects/{slug}/devices/{hw}/connect/logs", get(logs))
        .route("/projects/{slug}/devices/{hw}/connect/check", get(check))
        .route(
            "/projects/{slug}/devices/{hw}/connect/screenshot",
            post(screenshot),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/read-file",
            post(read_file),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/write-file",
            post(write_file),
        )
        .route(
            "/projects/{slug}/connect/settings",
            get(settings).put(set_settings),
        )
}

// --- what a device allows --------------------------------------------------------------------

pub(super) async fn info(
    State(s): State<RealtimeState>,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<ConnectInfo>> {
    let online: Option<bool> = sqlx::query_scalar(
        "SELECT d.online FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(&slug)
    .bind(&hw)
    .fetch_optional(&s.identity.db)
    .await?;
    let Some(online) = online else {
        return Err(Error::not_found(format!("no device {hw} in {slug}")));
    };
    Ok(Json(ConnectInfo {
        online,
        answers: online && answers(&s, &slug, &hw, RING),
        screen: online && answers(&s, &slug, &hw, SCREEN_RING),
        ai_tools: ai_tools_allowed(&s.identity.db, &slug).await?,
        open: s.connect.count(&slug, Some(&hw)),
    }))
}

// --- the project's switch --------------------------------------------------------------------

#[derive(Serialize)]
struct Settings {
    /// AI tools may run commands, read and write files, open shells and see the screen on the
    /// project's devices.
    ai_tools: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    changed_at: Option<time::OffsetDateTime>,
    changed_by: Option<String>,
    /// Whoever asks may change it: an owner of the team, signed in to the console.
    can_change: bool,
}

/// Whether `p` may let AI tools at the devices: in person, not with a token an AI tool might
/// hold.
async fn may_change(s: &RealtimeState, p: &Principal) -> Result<bool> {
    Ok(match p {
        Principal::Operator {
            via_token: false, ..
        } => true,
        Principal::Member {
            user_id,
            via_token: false,
            ..
        } => {
            let role: Option<String> =
                sqlx::query_scalar("SELECT team_role FROM identity.users WHERE id = $1")
                    .bind(user_id)
                    .fetch_optional(&s.identity.db)
                    .await?
                    .flatten();
            role.as_deref() == Some("owner")
        }
        _ => false,
    })
}

async fn settings(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
) -> Result<Json<Settings>> {
    let row: Option<(bool, time::OffsetDateTime, String)> = sqlx::query_as(
        "SELECT c.ai_tools, c.changed_at, c.changed_by
           FROM devices.connect_settings c JOIN core.projects p ON p.id = c.project_id
          WHERE p.slug = $1",
    )
    .bind(&slug)
    .fetch_optional(&s.identity.db)
    .await?;
    let can_change = may_change(&s, &p).await?;
    Ok(Json(match row {
        Some((ai_tools, at, by)) => Settings {
            ai_tools,
            changed_at: Some(at),
            changed_by: Some(by),
            can_change,
        },
        None => Settings {
            ai_tools: false,
            changed_at: None,
            changed_by: None,
            can_change,
        },
    }))
}

#[derive(Deserialize)]
struct SetSettings {
    ai_tools: bool,
}

async fn set_settings(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    Path(slug): Path<String>,
    Json(body): Json<SetSettings>,
) -> Result<Json<Settings>> {
    if !may_change(&s, &p).await? {
        return Err(Error::forbidden(
            "only an owner of the team can change this, signed in to the console",
        ));
    }
    let done = sqlx::query(
        "INSERT INTO devices.connect_settings (project_id, ai_tools, changed_by)
         SELECT id, $2, $3 FROM core.projects WHERE slug = $1
         ON CONFLICT (project_id) DO UPDATE
            SET ai_tools = $2, changed_at = now(), changed_by = $3",
    )
    .bind(&slug)
    .bind(body.ai_tools)
    .bind(p.actor())
    .execute(&s.identity.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("no project {slug}")));
    }
    settings(State(s), Extension(p), Path(slug)).await
}

// --- running one -----------------------------------------------------------------------------

/// The first and the last of what a command printed; what doesn't fit between them is counted.
struct Kept {
    /// How much is kept: half of it from the start.
    most: usize,
    head: Vec<u8>,
    tail: VecDeque<u8>,
    left_out: u64,
}

impl Default for Kept {
    fn default() -> Self {
        Self::at_most(KEEP)
    }
}

impl Kept {
    fn at_most(most: usize) -> Self {
        Self {
            most,
            head: Vec::new(),
            tail: VecDeque::new(),
            left_out: 0,
        }
    }

    fn push(&mut self, mut b: &[u8]) {
        let room = (self.most / 2).saturating_sub(self.head.len());
        if room > 0 {
            let (first, rest) = b.split_at(b.len().min(room));
            self.head.extend_from_slice(first);
            b = rest;
        }
        self.tail.extend(b);
        let over = self.tail.len().saturating_sub(self.most / 2);
        self.tail.drain(..over);
        self.left_out += over as u64;
    }

    fn bytes(mut self) -> Vec<u8> {
        self.head.extend(self.tail);
        self.head
    }

    fn text(self) -> String {
        if self.left_out == 0 {
            return String::from_utf8_lossy(&self.bytes()).into_owned();
        }
        let tail: Vec<u8> = self.tail.into();
        format!(
            "{}\n[… {} bytes left out here …]\n{}",
            String::from_utf8_lossy(&self.head),
            self.left_out,
            String::from_utf8_lossy(&tail)
        )
    }
}

/// How a command went.
struct Ran {
    session: Uuid,
    exit_code: Option<i32>,
    /// Why it was stopped before it finished.
    stopped: Option<String>,
    stdout: Kept,
    stderr: Kept,
    took: Duration,
}

impl From<Ran> for ConnectOutput {
    fn from(r: Ran) -> Self {
        Self {
            session: r.session,
            exit_code: r.exit_code,
            stopped: r.stopped,
            cut: r.stdout.left_out + r.stderr.left_out > 0,
            stdout: r.stdout.text(),
            stderr: r.stderr.text(),
            duration_ms: u64::try_from(r.took.as_millis()).unwrap_or(u64::MAX),
        }
    }
}

struct Job {
    kind: Kind,
    /// For the record: the command, or the file's path.
    what: Option<String>,
    command: String,
    input: Vec<u8>,
    timeout: Duration,
}

/// Run `job` on a device and wait for it. When whoever asked goes away, it's stopped.
async fn execute(s: &RealtimeState, slug: &str, hw: &str, who: &Caller, job: Job) -> Result<Ran> {
    let (taker, device) = oneshot::channel();
    let ask = Ask {
        kind: job.kind,
        what: job.what.as_deref(),
        size: (100, 30),
        taker: Some(taker),
    };
    let id = ring(s, slug, hw, who, ask).await?.id;
    let terms = Terms::of(slug, hw, who, job.kind);
    let (answer, asked) = oneshot::channel();
    // In a task of its own, so that the end is recorded whatever happens to the request.
    let (task, hw) = (s.clone(), hw.to_owned());
    tokio::spawn(async move { follow(task, id, hw, terms, job, device, answer).await });
    asked
        .await
        .map_err(|_| Error::Internal(anyhow::anyhow!("a Connect command's task ended early")))?
}

/// The device's side of session `id`, once it answers the ring; the session is over when it
/// doesn't, or whoever waits for `answer` goes away.
pub(super) async fn arrived<T>(
    s: &RealtimeState,
    id: Uuid,
    hw: &str,
    device: oneshot::Receiver<WebSocket>,
    answer: &mut oneshot::Sender<T>,
) -> Result<WebSocket> {
    let (ws, reason) = tokio::select! {
        d = tokio::time::timeout(ANSWER_IN, device) => {
            (d.ok().and_then(std::result::Result::ok), "the device didn't answer")
        }
        () = answer.closed() => (None, "whoever asked went away"),
    };
    if let Some(ws) = ws {
        return Ok(ws);
    }
    s.connect.open.lock().expect("connect lock").remove(&id);
    end(s, id, reason, None, 0, 0).await;
    Err(Error::conflict(format!(
        "{hw} didn't answer within {} seconds. A program built with a device SDK older than 0.3 \
         answers only shells from the console and the CLI",
        ANSWER_IN.as_secs()
    )))
}

async fn follow(
    s: RealtimeState,
    id: Uuid,
    hw: String,
    terms: Terms,
    job: Job,
    device: oneshot::Receiver<WebSocket>,
    mut answer: oneshot::Sender<Result<Ran>>,
) {
    let device = match arrived(&s, id, &hw, device, &mut answer).await {
        Ok(ws) => ws,
        Err(e) => {
            let _ = answer.send(Err(e));
            return;
        }
    };
    let sent = i64::try_from(job.input.len()).unwrap_or(i64::MAX);
    let (ran, printed) = drive(&s, id, &terms, job, device, &mut answer).await;
    s.connect.open.lock().expect("connect lock").remove(&id);
    let reason = ran.stopped.as_deref().unwrap_or("it finished");
    let printed = i64::try_from(printed).unwrap_or(i64::MAX);
    end(&s, id, reason, ran.exit_code, sent, printed).await;
    let _ = answer.send(Ok(ran));
}

/// Hand the command to the device and take what it prints, until it ends or has to.
async fn drive(
    s: &RealtimeState,
    id: Uuid,
    terms: &Terms,
    job: Job,
    mut device: WebSocket,
    answer: &mut oneshot::Sender<Result<Ran>>,
) -> (Ran, u64) {
    let started = Instant::now();
    let secs = job.timeout.as_secs();
    let mut ran = Ran {
        session: id,
        exit_code: None,
        stopped: None,
        stdout: Kept::at_most(if job.kind == Kind::Screenshot {
            MAX_PICTURE
        } else {
            KEEP
        }),
        stderr: Kept::default(),
        took: Duration::ZERO,
    };
    let mut printed = 0u64;
    let run = json!({ "type": "run", "command": job.command, "timeout_secs": secs });
    let mut to_send: VecDeque<Message> = VecDeque::from([Message::Text(run.to_string().into())]);
    to_send.extend(
        job.input
            .chunks(super::MAX_FRAME / 2)
            .map(|c| Message::Binary(c.to_vec().into())),
    );
    to_send.push_back(Message::Text(json!({ "type": "eof" }).to_string().into()));
    let deadline = tokio::time::sleep(job.timeout + STOP_IN);
    tokio::pin!(deadline);
    // Its input goes out before its output is read. The device keeps up to a file's worth of
    // input for a command that prints first, so neither side waits for the other.
    let sent = async {
        for m in to_send {
            if device.send(m).await.is_err() {
                return false;
            }
        }
        true
    };
    let sent = tokio::select! {
        ok = sent => ok,
        () = &mut deadline => false,
        () = answer.closed() => false,
    };
    let every = s.connect.recheck;
    let mut recheck = tokio::time::interval_at(started + every, every);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let stopped: Option<String> = loop {
        if !sent {
            break Some("the device went away".into());
        }
        let m = tokio::select! {
            m = device.recv() => m,
            () = &mut deadline => break Some(format!("it ran longer than {secs} seconds, and the device didn't say it stopped")),
            () = answer.closed() => break Some("whoever asked went away".into()),
            _ = recheck.tick() => match over(s, terms).await {
                Some(why) => break Some(why.into()),
                None => continue,
            },
        };
        match m {
            Some(Ok(Message::Binary(b))) => {
                printed += b.len() as u64;
                match b.split_first() {
                    Some((1, out)) => ran.stdout.push(out),
                    Some((2, err)) => ran.stderr.push(err),
                    _ => {}
                }
                if printed > MAX_PRINTED {
                    break Some(format!("it printed more than {} MiB", MAX_PRINTED >> 20));
                }
            }
            Some(Ok(Message::Text(t))) => {
                let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
                match v["type"].as_str() {
                    Some("exit") if v["timed_out"] == true => {
                        break Some(format!("it ran longer than {secs} seconds"));
                    }
                    Some("exit") => {
                        ran.exit_code = v["code"].as_i64().and_then(|c| i32::try_from(c).ok());
                        break None;
                    }
                    Some("error") => {
                        let why: String = v["message"]
                            .as_str()
                            .unwrap_or("it failed")
                            .chars()
                            .take(300)
                            .collect();
                        break Some(format!("the device couldn't run it: {why}"));
                    }
                    _ => {}
                }
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                break Some("the device went away".into());
            }
            Some(Ok(_)) => {}
        }
    };
    ran.stopped = stopped;
    ran.took = started.elapsed();
    let _ = tokio::time::timeout(Duration::from_secs(2), device.send(Message::Close(None))).await;
    (ran, printed)
}

// --- a command -------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Run {
    command: String,
    /// Stop it after this long: 1 to 300, 30 unless you say.
    timeout_secs: Option<u64>,
}

async fn run(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<Run>,
) -> Result<Json<ConnectOutput>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    if body.command.trim().is_empty() || body.command.contains('\0') {
        return Err(Error::invalid("command is what to run, e.g. uptime"));
    }
    if body.command.len() > MAX_COMMAND {
        return Err(Error::invalid(format!(
            "a command is at most {} KiB; write a script to the device and run that",
            MAX_COMMAND / 1024
        )));
    }
    let secs = body.timeout_secs.unwrap_or(DEFAULT_SECS);
    if !(1..=MAX_SECS).contains(&secs) {
        return Err(Error::invalid(format!(
            "timeout_secs is 1 to {MAX_SECS}; start something longer in the background"
        )));
    }
    let job = Job {
        kind: Kind::Command,
        what: Some(body.command.chars().take(RECORDED).collect()),
        command: body.command,
        input: Vec::new(),
        timeout: Duration::from_secs(secs),
    };
    Ok(Json(execute(&s, &slug, &hw, &who, job).await?.into()))
}

// --- looking ---------------------------------------------------------------------------------

/// `text` as one word of a shell command.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[derive(Deserialize)]
struct LogsQuery {
    /// Only this systemd service's.
    unit: Option<String>,
    /// How many lines, the newest (100 unless you say).
    lines: Option<u32>,
    /// Only from the last so many minutes.
    minutes: Option<u32>,
    /// Only lines with this text, in any case.
    contains: Option<String>,
}

/// What prints the logs `q` asks for: from systemd's journal, or the log file of a system
/// without one.
fn logs_command(q: &LogsQuery) -> Result<String> {
    let lines = q.lines.unwrap_or(100);
    if !(1..=MAX_LINES).contains(&lines) {
        return Err(Error::invalid(format!("lines is 1 to {MAX_LINES}")));
    }
    // Not quiet: journalctl says when this user may only see some of it.
    let mut journal = "journalctl --no-pager -o short-iso".to_owned();
    if let Some(unit) = &q.unit {
        let plain = |c: char| c.is_ascii_alphanumeric() || "@._:-\\".contains(c);
        if unit.is_empty() || unit.len() > 256 || !unit.chars().all(plain) {
            return Err(Error::invalid("unit is a systemd service's name"));
        }
        journal.push_str(&format!(" --unit={}", quoted(unit)));
    }
    if let Some(m) = q.minutes {
        if !(1..=60 * 24 * 30).contains(&m) {
            return Err(Error::invalid("minutes is 1 to 43200 (30 days)"));
        }
        journal.push_str(&format!(" --since=-{m}min"));
    }
    let (only, count) = match q.contains.as_deref().filter(|t| !t.is_empty()) {
        Some(t) if t.len() > 500 || t.contains(['\0', '\n']) => {
            return Err(Error::invalid("contains is one short piece of text"));
        }
        // Searched on the device, so only what matches is sent.
        Some(t) => (format!(" | grep -iF -e {}", quoted(t)), String::new()),
        None => (String::new(), format!(" -n {lines}")),
    };
    // Without a journal there are no units and no dependable dates to pick by.
    let file = if q.unit.is_some() || q.minutes.is_some() {
        "echo 'This device has no systemd journal, so its logs can only be read whole: leave out unit and minutes.' >&2; exit 1".to_owned()
    } else {
        format!(
            "if [ -r /var/log/syslog ]; then cat /var/log/syslog; \
             elif [ -r /var/log/messages ]; then cat /var/log/messages; \
             elif command -v logread >/dev/null 2>&1; then logread; \
             else echo 'No system log that this user may read.' >&2; fi{only} | tail -n {lines}"
        )
    };
    Ok(format!(
        "if command -v journalctl >/dev/null 2>&1; then {journal}{count}{only} | tail -n {lines}; \
         else {file}; fi"
    ))
}

async fn logs(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Query(q): Query<LogsQuery>,
) -> Result<Json<ConnectOutput>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let job = Job {
        kind: Kind::Logs,
        command: logs_command(&q)?,
        what: q.unit,
        input: Vec::new(),
        timeout: Duration::from_secs(60),
    };
    Ok(Json(execute(&s, &slug, &hw, &who, job).await?.into()))
}

/// How the device is doing. Each part is left out where the device can't say. Processes go by
/// name only: their arguments can hold secrets.
const CHECK: &str = r#"part() { printf '\n== %s ==\n' "$1"; }
part system
uname -srm
(. /etc/os-release && echo "$PRETTY_NAME") 2>/dev/null
[ -r /proc/device-tree/model ] && tr -d '\000' < /proc/device-tree/model && echo
date
part 'uptime and load'
uptime 2>/dev/null || echo "up $(cut -d. -f1 /proc/uptime) seconds, load $(cut -d' ' -f1-3 /proc/loadavg)"
part 'memory (MB)'
free -m 2>/dev/null || head -n 3 /proc/meminfo
part disks
df -h 2>/dev/null | grep -Ev '^(tmpfs|devtmpfs|udev|overlay|shm|efivarfs)'
part temperature
for z in /sys/class/thermal/thermal_zone*; do
  [ -r "$z/temp" ] && echo "$(cat "$z/type"): $(($(cat "$z/temp") / 1000)) C"
done 2>/dev/null | grep . || echo 'no sensor'
command -v vcgencmd >/dev/null 2>&1 && vcgencmd get_throttled 2>/dev/null
part network
{ ip -br addr && ip route show default; } 2>/dev/null || ifconfig 2>/dev/null || echo 'this system has no ip command'
part 'failed services'
if command -v systemctl >/dev/null 2>&1; then
  systemctl --failed --no-legend --plain --no-pager 2>/dev/null | grep . || echo none
else
  echo 'this system has no systemd'
fi
part 'busiest processes'
ps -eo pid,user,pcpu,pmem,etime,comm --sort=-pcpu 2>/dev/null | head -n 11 | grep . || echo 'this system has no full ps command'
part 'warnings from the kernel'
dmesg --level=emerg,alert,crit,err,warn 2>/dev/null | tail -n 15 | grep . || echo 'none that this user may read'
exit 0"#;

async fn check(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
) -> Result<Json<ConnectOutput>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let job = Job {
        kind: Kind::Check,
        what: None,
        command: CHECK.into(),
        input: Vec::new(),
        timeout: Duration::from_secs(30),
    };
    Ok(Json(execute(&s, &slug, &hw, &who, job).await?.into()))
}

// --- the screen ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Screenshot {
    /// Make it smaller: at most so many pixels on its longer side.
    max_side: Option<u32>,
}

/// floor-agent makes the picture, whichever program answers Floor Connect.
fn screenshot_command(max_side: u32) -> String {
    format!(
        "a=$(command -v floor-agent || echo /usr/local/bin/floor-agent); \
         [ -x \"$a\" ] || {{ echo 'a picture of the screen takes floor-agent on the device, and it has none' >&2; exit 1; }}; \
         exec \"$a\" screenshot --max-side {max_side}"
    )
}

/// How wide and high a JPEG is, as its frame says.
fn jpeg_size(b: &[u8]) -> Option<(u16, u16)> {
    let mut rest = b.strip_prefix(&[0xff, 0xd8])?;
    loop {
        let (&[0xff, kind, l0, l1], _) = rest.split_first_chunk::<4>()? else {
            return None;
        };
        // The frame's own marker, of any kind; three in between are something else.
        if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
            let two = |at: usize| Some(u16::from_be_bytes([*rest.get(at)?, *rest.get(at + 1)?]));
            return Some((two(7)?, two(5)?));
        }
        rest = rest.get(2 + usize::from(u16::from_be_bytes([l0, l1]))..)?;
    }
}

async fn screenshot(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<Screenshot>,
) -> Result<Json<ConnectPicture>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let max_side = body.max_side.unwrap_or(0);
    if max_side != 0 && !(100..=16_384).contains(&max_side) {
        return Err(Error::invalid("max_side is 100 to 16384 pixels"));
    }
    let job = Job {
        kind: Kind::Screenshot,
        what: None,
        command: screenshot_command(max_side),
        input: Vec::new(),
        timeout: Duration::from_secs(30),
    };
    let ran = execute(&s, &slug, &hw, &who, job).await?;
    if ran.exit_code != Some(0) {
        return Err(file_error(ran));
    }
    let session = ran.session;
    let whole = ran.stdout.left_out == 0;
    let mut jpeg = ran.stdout.bytes();
    // What a login prints first isn't part of it.
    let start = jpeg.windows(3).position(|b| b == [0xff, 0xd8, 0xff]);
    jpeg.drain(..start.unwrap_or(0));
    let Some((width, height)) = jpeg_size(&jpeg).filter(|_| whole) else {
        return Err(Error::conflict("the device sent no whole picture"));
    };
    Ok(Json(ConnectPicture {
        session,
        media_type: "image/jpeg".into(),
        width,
        height,
        size: jpeg.len() as u64,
        data: BASE64.encode(jpeg),
    }))
}

// --- files -----------------------------------------------------------------------------------

fn file_path(path: &str) -> Result<&str> {
    if !path.starts_with('/') || path.len() > 4096 || path.contains(['\0', '\n']) {
        return Err(Error::invalid(
            "path is the file's whole path on the device, e.g. /etc/hostname",
        ));
    }
    Ok(path)
}

/// Why a file's command failed, from what it said.
fn file_error(ran: Ran) -> Error {
    if let Some(why) = ran.stopped {
        return Error::conflict(why);
    }
    let said = ran.stderr.text();
    let said = said.trim().trim_start_matches("floor-agent: ");
    Error::conflict(if said.is_empty() {
        "the device couldn't do that".to_owned()
    } else {
        format!("the device said: {said}")
    })
}

#[derive(Deserialize)]
struct ReadFile {
    path: String,
}

async fn read_file(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<ReadFile>,
) -> Result<Json<ConnectFile>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let path = file_path(&body.path)?;
    let q = quoted(path);
    // One byte past the most, to tell a bigger file (a device in /dev never ends).
    let command = format!(
        "[ ! -d {q} ] || {{ echo {q}' is a folder' >&2; exit 1; }}; head -c {} < {q}",
        KEEP + 1
    );
    let job = Job {
        kind: Kind::Read,
        what: Some(path.to_owned()),
        command,
        input: Vec::new(),
        timeout: Duration::from_secs(60),
    };
    let ran = execute(&s, &slug, &hw, &who, job).await?;
    if ran.exit_code != Some(0) {
        return Err(file_error(ran));
    }
    let session = ran.session;
    let too_big = ran.stdout.left_out > 0;
    let bytes = ran.stdout.bytes();
    if too_big {
        return Err(Error::invalid(format!(
            "{path} is bigger than {} KiB; read a part of it with a command (head, tail, sed or grep)",
            KEEP / 1024
        )));
    }
    let size = bytes.len() as u64;
    let content = String::from_utf8(bytes)
        .ok()
        .filter(|t| !t.contains('\0'))
        .ok_or_else(|| Error::invalid(format!("{path} isn't text ({size} bytes)")))?;
    Ok(Json(ConnectFile {
        session,
        path: body.path,
        size,
        content,
    }))
}

#[derive(Deserialize)]
struct WriteFile {
    path: String,
    content: String,
}

#[derive(Serialize)]
struct Written {
    session: Uuid,
    path: String,
    size: usize,
}

async fn write_file(
    State(s): State<RealtimeState>,
    Extension(p): Extension<Principal>,
    mcp: Option<Extension<ThroughMcp>>,
    headers: HeaderMap,
    Path((slug, hw)): Path<(String, String)>,
    Json(body): Json<WriteFile>,
) -> Result<Json<Written>> {
    let who = caller(&s, &p, &headers, mcp.as_deref()).await?;
    let path = file_path(&body.path)?;
    let size = body.content.len();
    if size > MAX_FILE {
        return Err(Error::invalid(format!(
            "a file is at most {} MiB this way",
            MAX_FILE >> 20
        )));
    }
    let q = quoted(path);
    // All of it arrives before the file is touched, so a link that breaks halfway leaves the old
    // one. Then into the file itself, which keeps its owner, its mode and any link to it.
    let command = format!(
        "t=$(mktemp) || exit 1; trap 'rm -f \"$t\"' EXIT; cat > \"$t\" || exit 1; \
         [ \"$(wc -c < \"$t\")\" -eq {size} ] || {{ echo 'not all of the file arrived' >&2; exit 1; }}; \
         cat \"$t\" > {q}"
    );
    let job = Job {
        kind: Kind::Write,
        what: Some(path.to_owned()),
        command,
        input: body.content.into_bytes(),
        timeout: Duration::from_secs(120),
    };
    let ran = execute(&s, &slug, &hw, &who, job).await?;
    if ran.exit_code != Some(0) {
        return Err(file_error(ran));
    }
    Ok(Json(Written {
        session: ran.session,
        path: body.path,
        size,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_keeps_its_start_and_its_end() {
        let mut k = Kept::default();
        k.push(b"first\n");
        for _ in 0..100 {
            k.push(&[b'x'; 10_000]);
        }
        k.push(b"last\n");
        let left_out = k.left_out;
        assert_eq!(left_out, 1_000_011 - KEEP as u64);
        let text = k.text();
        assert!(text.starts_with("first\n") && text.ends_with("last\n"));
        assert!(text.contains(&format!("[… {left_out} bytes left out here …]")));

        let mut k = Kept::default();
        k.push(b"all of it");
        assert_eq!(k.text(), "all of it");
    }

    #[test]
    fn a_jpeg_says_its_size() {
        let frame = [0xff, 0xc0, 0, 11, 8, 0x04, 0x38, 0x07, 0x80, 1, 1, 0x11, 0];
        let jpeg = [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 9, 9][..], &frame].concat();
        assert_eq!(jpeg_size(&jpeg), Some((1920, 1080)));
        assert_eq!(jpeg_size(&jpeg[..12]), None);
        assert_eq!(jpeg_size(b"\xff\xd8nothing"), None);
        assert_eq!(jpeg_size(b""), None);
    }

    #[test]
    fn a_picture_needs_floor_agent() {
        let (code, _, err) = sh(
            &format!(
                "PATH=/nowhere; {}",
                screenshot_command(0).replace("/usr/local", "/nowhere")
            ),
            "",
        );
        assert_eq!(code, 1);
        assert!(err.contains("takes floor-agent"), "{err}");
    }

    /// What `sh` makes of a command, as a device's shell would.
    fn sh(command: &str, input: &str) -> (i32, String, String) {
        use std::io::Write;
        let mut c = std::process::Command::new("sh")
            .args(["-c", command])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).ok();
        let o = c.wait_with_output().unwrap();
        (
            o.status.code().unwrap(),
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }

    #[test]
    fn words_stay_one_word() {
        for word in ["plain", "it's", "$(id)", "a; rm -rf /", "`id`", "\\", "'"] {
            assert_eq!(sh(&format!("printf %s {}", quoted(word)), "").1, word);
        }
    }

    #[test]
    fn logs_take_only_what_fits() {
        let q = |unit: Option<&str>, lines, minutes, contains: Option<&str>| {
            logs_command(&LogsQuery {
                unit: unit.map(str::to_owned),
                lines,
                minutes,
                contains: contains.map(str::to_owned),
            })
        };
        let c = q(Some("gateway.service"), Some(50), Some(10), None).unwrap();
        assert!(
            c.contains("--unit='gateway.service' --since=-10min -n 50"),
            "{c}"
        );
        assert!(q(Some("x; id"), None, None, None).is_err());
        assert!(q(Some(""), None, None, None).is_err());
        assert!(q(None, Some(0), None, None).is_err());
        assert!(q(None, Some(5000), None, None).is_err());
        assert!(q(None, None, Some(0), None).is_err());
        assert!(q(None, None, None, Some("a\nb")).is_err());
        // Whatever is searched for stays text, and the shell can read the whole.
        for c in [
            q(None, None, None, Some("'; touch /tmp/no; '")).unwrap(),
            q(None, None, None, None).unwrap(),
            q(Some("a"), None, Some(5), Some("-v")).unwrap(),
        ] {
            assert_eq!(sh(&format!("sh -n -c {}", quoted(&c)), "").0, 0, "{c}");
        }
    }

    #[test]
    fn the_check_runs_anywhere() {
        let (code, out, err) = sh(CHECK, "");
        assert_eq!(code, 0, "{err}");
        for part in ["system", "disks", "busiest processes"] {
            assert!(out.contains(&format!("== {part} ==")), "{out}");
        }
    }
}
