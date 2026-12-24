//! Floor Connect on the device: answer a ring with a shell, or by running one command (feature
//! `connect`, Linux and macOS).
//!
//! floord rings on `<project>/<device>/connect/ring` when a person opens a session
//! (`floor connect sl/SL-GW-0141`, or the console's **Connect** button). The agent dials back
//! out to Floor over a WebSocket with the ring's single-use ticket, runs the shell in a
//! pseudo-terminal and pipes it: binary frames are terminal bytes both ways, text frames are
//! JSON (`resize` from the person, `exit` from the device). Nothing listens on the device.
//!
//! For `floor connect sl/SL-GW-0141 -- uptime` and AI tools the ring's kind is `command`: no
//! terminal, output and errors kept apart, and an exit code (see [`run_command`]).
//!
//! A device that shows its screen ([`ConnectPolicy::screen`]) also listens on `connect/screen`,
//! where the kind is `screen`: VNC's bytes both ways, from the program the policy names.
//!
//! Floor decides who may open a session (team role, project policy); the device decides
//! whether it answers at all and what runs. floord can't widen that: without a
//! [`ConnectPolicy`] the device doesn't even subscribe to rings.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::{Bytes, Message};

use crate::Config;
use crate::connection::{Event, Sink};

/// To dial back to Floor, each time, and how many times.
const DIALS: u32 = 4;
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);
/// Typed or pasted input the shell hasn't read yet. Past this nothing more is read from the
/// person until it has.
const MAX_INPUT: usize = 1024 * 1024;
/// A program can leave others behind that hold the terminal open: once the shell itself has
/// ended, wait this long for the last of its output.
const LAST_OUTPUT: Duration = Duration::from_millis(500);
/// The longest command a device runs for Floor, whatever Floor asks.
const MAX_COMMAND_TIME: Duration = Duration::from_secs(60 * 60);
/// A command that's told to end has this long before it's killed. `runuser` and `su` need two
/// seconds of it to end what they started.
const END_IN: Duration = Duration::from_secs(4);
/// What a shell needs of the agent's own environment. The rest may hold secrets.
const PASSED_ON: [&str; 9] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TZ",
];

/// What a Floor Connect session runs on this device, and how many may run at once.
///
/// ```no_run
/// use floor_device::{Config, ConnectPolicy};
///
/// // A login shell as the `floor` user (floord runs as root here), at most 2 at once.
/// let config = Config::new("https://sl.floor.example", "sl", "SL-GW-0142").connect(
///     ConnectPolicy::shell("/usr/sbin/runuser")
///         .args(["-l", "floor"])
///         .max_sessions(2),
/// );
/// ```
#[derive(Debug, Clone)]
pub struct ConnectPolicy {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) cwd: Option<String>,
    pub(crate) max_sessions: usize,
    pub(crate) screen: Option<String>,
}

impl ConnectPolicy {
    /// Run `program` (e.g. `/bin/bash`) for each session, with `-l` unless you set
    /// [`args`](ConnectPolicy::args). It gets `PATH`, `HOME`, `USER`, `SHELL`, the language and
    /// the time zone from this program's environment and nothing else, so secrets in there
    /// don't reach the session: add what it needs with [`env`](ConnectPolicy::env).
    ///
    /// A single command runs as sshd would: `program`, its arguments, then `-c` and the command.
    /// So `program` is a shell, or something that takes one the same way (`runuser`, `su`).
    pub fn shell(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: vec!["-l".into()],
            env: Vec::new(),
            cwd: None,
            max_sessions: 3,
            screen: None,
        }
    }

    /// The user's shell (`$SHELL`), else bash, else sh, as a login shell.
    pub fn default_shell() -> Self {
        let program = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if std::path::Path::new("/bin/bash").exists() {
                    "/bin/bash".into()
                } else {
                    "/bin/sh".into()
                }
            });
        Self::shell(program)
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn cwd(mut self, dir: impl Into<String>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    /// Sessions open at once on this device (3 by default, as floord allows); rings past this
    /// are refused.
    pub fn max_sessions(mut self, n: usize) -> Self {
        self.max_sessions = n.max(1);
        self
    }

    /// Let people see this device's screen, and use its mouse and keyboard. `command` runs as a
    /// single command does, once for each viewer, and is a VNC server on its input and output.
    /// `floor-agent screen` is one; `nc 127.0.0.1 5900` reaches one that runs already, if it
    /// asks for no password and knows the Tight encoding. What it prints before VNC's greeting
    /// is left out.
    ///
    /// Without this nobody sees the screen through Floor. Whoever sits at the device isn't told
    /// that someone looks.
    pub fn screen(mut self, command: impl Into<String>) -> Self {
        self.screen = Some(command.into());
        self
    }
}

/// What happened to a Floor Connect session, as [`Event::Connect`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectEvent {
    Started {
        session: String,
    },
    Ended {
        session: String,
        reason: String,
    },
    /// A ring the device didn't answer: too many sessions, a stale ticket, or a URL that
    /// isn't this device's Floor.
    Refused {
        session: String,
        reason: String,
    },
}

#[derive(Deserialize)]
struct Ring {
    session: String,
    ticket: String,
    url: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
    #[serde(default)]
    expires_at: Option<String>,
}

/// Where Floor rings for a shell or a command, and for the screen.
pub(crate) const RING: &str = "connect/ring";
pub(crate) const SCREEN_RING: &str = "connect/screen";

pub(crate) struct Agent {
    policy: ConnectPolicy,
    root_certificates: Vec<String>,
    /// Only dial back to the Floor this device belongs to.
    origin: String,
    open: Arc<AtomicUsize>,
}

impl Agent {
    pub(crate) fn new(policy: ConnectPolicy, cfg: &Config) -> Self {
        Self {
            policy,
            root_certificates: cfg.root_certificates.clone(),
            origin: origin_of(&cfg.url),
            open: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Where this device is rung, below its own topic.
    pub(crate) fn topics(&self) -> impl Iterator<Item = &'static str> {
        [RING]
            .into_iter()
            .chain(self.policy.screen.as_ref().map(|_| SCREEN_RING))
    }

    /// Answer a ring, in its own task. Refusals are reported, not errors.
    pub(crate) async fn ring(&self, payload: &[u8], sink: &Sink) {
        let Ok(ring) = serde_json::from_slice::<Ring>(payload) else {
            tracing::warn!("a Floor Connect ring that isn't one; ignored");
            return;
        };
        let refuse = |reason: &str| {
            tracing::warn!(session = %ring.session, reason, "Floor Connect ring refused");
            Event::Connect(ConnectEvent::Refused {
                session: ring.session.clone(),
                reason: reason.to_owned(),
            })
        };
        let known = match ring.kind.as_str() {
            "" | "shell" | "command" => true,
            "screen" => self.policy.screen.is_some(),
            _ => false,
        };
        if !known {
            sink.send(refuse("this device doesn't answer that kind of ring"))
                .await;
            return;
        }
        if origin_of(&ring.url) != self.origin {
            sink.send(refuse("the ring's URL isn't this device's Floor"))
                .await;
            return;
        }
        if let Some(exp) = ring
            .expires_at
            .as_deref()
            .and_then(crate::clock::parse_rfc3339_ms)
            && exp / 1000 < crate::clock::floor_now()
        {
            sink.send(refuse("the ring's ticket expired")).await;
            return;
        }
        // Count the session before it starts, so two rings at once can't both slip under.
        if self.open.fetch_add(1, Ordering::SeqCst) >= self.policy.max_sessions {
            self.open.fetch_sub(1, Ordering::SeqCst);
            sink.send(refuse("too many sessions open on this device"))
                .await;
            return;
        }
        tracing::info!(session = %ring.session, "Floor Connect session starting");
        sink.send(Event::Connect(ConnectEvent::Started {
            session: ring.session.clone(),
        }))
        .await;
        let (policy, open, sink) = (self.policy.clone(), self.open.clone(), sink.clone());
        let roots = self.root_certificates.clone();
        tokio::spawn(async move {
            let session = ring.session.clone();
            let ended = match ring.kind.as_str() {
                "command" => run_command(ring, &policy, &roots).await,
                "screen" => run_screen(ring, &policy, &roots).await,
                _ => run_session(ring, &policy, &roots).await,
            };
            let reason = match ended {
                Ok(r) => r,
                Err(e) => e,
            };
            open.fetch_sub(1, Ordering::SeqCst);
            tracing::info!(%session, %reason, "Floor Connect session ended");
            sink.send(Event::Connect(ConnectEvent::Ended { session, reason }))
                .await;
        });
    }
}

/// `https://host:port` of a URL, lowercased, with the scheme's default port spelled out and
/// ws/wss taken as http/https.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "ws" | "http" => "http",
        _ => "https",
    };
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    let authority = authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let has_port = authority.rfind(':').is_some_and(|i| {
        let port = &authority[i + 1..];
        !port.is_empty()
            && port.bytes().all(|c| c.is_ascii_digit())
            && (!authority.starts_with('[') || authority[..i].ends_with(']'))
    });
    if has_port {
        format!("{scheme}://{authority}")
    } else {
        let port = if scheme == "http" { 80 } else { 443 };
        format!("{scheme}://{authority}:{port}")
    }
}

fn ws_url(url: &str) -> String {
    url.strip_prefix("https://")
        .map(|r| format!("wss://{r}"))
        .or_else(|| url.strip_prefix("http://").map(|r| format!("ws://{r}")))
        .unwrap_or_else(|| url.to_owned())
}

/// The variables a session gets, and no others.
fn environment(policy: &ConnectPolicy, session: &str) -> Vec<(String, OsString)> {
    let mut env: Vec<(String, OsString)> = PASSED_ON
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), std::env::var_os(k)?)))
        .collect();
    env.push(("FLOOR_CONNECT_SESSION".into(), session.into()));
    env.extend(policy.env.iter().map(|(k, v)| (k.clone(), v.into())));
    env
}

/// The shell in its pseudo-terminal. Reading, writing and waiting for it block, so each has its
/// own thread: a program that doesn't read what's typed must not hold up the device's
/// connection.
struct Shell {
    master: Box<dyn portable_pty::MasterPty + Send>,
    /// What it prints, in pieces.
    output: tokio::sync::mpsc::Receiver<Vec<u8>>,
    input: tokio::sync::mpsc::Sender<Bytes>,
    /// Its exit code, once.
    exited: tokio::sync::oneshot::Receiver<u32>,
    pid: Option<u32>,
}

impl Shell {
    /// Start it. Blocks a moment.
    fn start(
        policy: &ConnectPolicy,
        session: &str,
        size: portable_pty::PtySize,
    ) -> Result<Self, String> {
        let pair = portable_pty::native_pty_system()
            .openpty(size)
            .map_err(|e| format!("no pseudo-terminal: {e}"))?;
        let mut cmd = portable_pty::CommandBuilder::new(&policy.program);
        cmd.args(&policy.args);
        cmd.env_clear();
        cmd.env("TERM", "xterm-256color");
        for (k, v) in environment(policy, session) {
            cmd.env(k, v);
        }
        if let Some(dir) = &policy.cwd {
            cmd.cwd(dir);
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("can't start {}: {e}", policy.program))?;
        drop(pair.slave);
        let pid = child.process_id();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        let (out_tx, output) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let (input, mut typed) = tokio::sync::mpsc::channel::<Bytes>(1);
        std::thread::spawn(move || {
            while let Some(b) = typed.blocking_recv() {
                if writer.write_all(&b).and_then(|()| writer.flush()).is_err() {
                    break;
                }
            }
        });
        let (exit_tx, exited) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let code = child.wait().map_or(1, |s| s.exit_code());
            let _ = exit_tx.send(code);
        });
        Ok(Self {
            master: pair.master,
            output,
            input,
            exited,
            pid,
        })
    }

    /// Hang up, and kill it if it doesn't go.
    async fn end(mut self) {
        // Nothing it still prints matters, and a full queue mustn't keep it from ending.
        self.output.close();
        while self.output.try_recv().is_ok() {}
        self.signal(rustix::process::Signal::HUP);
        let gone = tokio::time::timeout(Duration::from_secs(2), &mut self.exited).await;
        if gone.is_err() {
            self.signal(rustix::process::Signal::KILL);
        }
    }

    /// To the shell and what runs in its process group: it leads its own.
    fn signal(&self, signal: rustix::process::Signal) {
        if let Some(pid) = self
            .pid
            .and_then(|p| i32::try_from(p).ok())
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process_group(pid, signal);
        }
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Open this device's side of the session, trying again while the network fails: the ticket is
/// good for a minute, and Floor waits that long.
async fn dial(ring: &Ring, own_roots: &[String]) -> Result<Socket, String> {
    let mut pause = Duration::from_millis(500);
    for _ in 1..DIALS {
        match dial_once(ring, own_roots).await {
            Err((why, true)) => tracing::warn!(session = %ring.session, "{why}; trying again"),
            done => return done.map_err(|(why, _)| why),
        }
        tokio::time::sleep(pause).await;
        pause *= 2;
    }
    dial_once(ring, own_roots).await.map_err(|(why, _)| why)
}

/// Why not, and whether another try may help: not once Floor itself has said no.
async fn dial_once(ring: &Ring, own_roots: &[String]) -> Result<Socket, (String, bool)> {
    use tokio_tungstenite::tungstenite::Error;

    let url = format!(
        "{}?session={}&ticket={}",
        ws_url(&ring.url),
        ring.session,
        ring.ticket
    );
    let tls = crate::connection::tls_client(own_roots).map_err(|e| (e.to_string(), false))?;
    let dial = tokio_tungstenite::connect_async_tls_with_config(
        url,
        None,
        true,
        Some(tokio_tungstenite::Connector::Rustls(tls)),
    );
    let (ws, _) = tokio::time::timeout(DIAL_TIMEOUT, dial)
        .await
        .map_err(|_| ("couldn't reach Floor in time".to_owned(), true))?
        .map_err(|e| {
            let said_no = matches!(&e, Error::Http(res) if res.status().is_client_error());
            (format!("couldn't reach Floor: {e}"), !said_no)
        })?;
    Ok(ws)
}

/// Run one shell to its end; the reason it ended.
async fn run_session(
    ring: Ring,
    policy: &ConnectPolicy,
    own_roots: &[String],
) -> Result<String, String> {
    let ws = dial(&ring, own_roots).await?;
    let size = |rows: Option<u16>, cols: Option<u16>| portable_pty::PtySize {
        rows: rows.filter(|n| *n > 0).unwrap_or(30),
        cols: cols.filter(|n| *n > 0).unwrap_or(100),
        pixel_width: 0,
        pixel_height: 0,
    };
    let shell = {
        let (policy, session) = (policy.clone(), ring.session.clone());
        let size = size(ring.rows, ring.cols);
        tokio::task::spawn_blocking(move || Shell::start(&policy, &session, size))
            .await
            .map_err(|e| e.to_string())??
    };
    let (tx, rx) = ws.split();
    Ok(pipe(shell, tx, rx, size).await)
}

/// Pass bytes between the person and the shell until either is done; the reason.
async fn pipe<T, R>(
    mut shell: Shell,
    mut tx: T,
    mut rx: R,
    size: impl Fn(Option<u16>, Option<u16>) -> portable_pty::PtySize,
) -> String
where
    T: futures_util::Sink<Message> + Unpin,
    R: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let mut waiting: VecDeque<Bytes> = VecDeque::new();
    let mut held = 0;
    let mut code: Option<u32> = None;
    let mut printing = true;
    let last_output = tokio::time::sleep(Duration::MAX);
    tokio::pin!(last_output);
    let reason = loop {
        // The shell has ended and what it printed is out.
        if let Some(code) = code
            && !printing
        {
            let bye = json!({ "type": "exit", "code": code }).to_string();
            let _ = tx.send(Message::Text(bye.into())).await;
            let _ = tx.close().await;
            break format!("the shell exited ({code})");
        }
        tokio::select! {
            o = shell.output.recv(), if printing => match o {
                Some(b) => if tx.send(Message::Binary(b.into())).await.is_err() {
                    break "Floor closed the session".to_owned();
                },
                None => printing = false,
            },
            c = &mut shell.exited, if code.is_none() => {
                code = Some(c.unwrap_or(1));
                last_output.as_mut().reset(tokio::time::Instant::now() + LAST_OUTPUT);
            }
            () = &mut last_output, if code.is_some() => printing = false,
            Ok(room) = shell.input.reserve(), if !waiting.is_empty() => {
                if let Some(b) = waiting.pop_front() {
                    held -= b.len();
                    room.send(b);
                }
            }
            m = rx.next(), if held < MAX_INPUT => match m {
                Some(Ok(Message::Binary(b))) => {
                    held += b.len();
                    waiting.push_back(b);
                }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    if v["type"] == "resize" {
                        let dim = |k: &str| v[k].as_u64().and_then(|n| u16::try_from(n).ok());
                        let _ = shell.master.resize(size(dim("rows"), dim("cols")));
                    }
                }
                Some(Ok(Message::Close(f))) => {
                    break f
                        .map(|f| f.reason.to_string())
                        .filter(|r| !r.is_empty())
                        .unwrap_or_else(|| "the person left".into());
                }
                None | Some(Err(_)) => break "the connection to Floor dropped".to_owned(),
                Some(Ok(_)) => {}
            },
        }
    };
    if code.is_none() {
        shell.end().await;
    }
    reason
}

/// Run one command to its end; the reason it ended.
///
/// Floor says `{"type":"run","command","timeout_secs"}`, then sends the command's input as
/// binary frames and `{"type":"eof"}`. The answer is binary frames whose first byte says which
/// output the rest is ([`OUT`] or [`ERR`]), then `{"type":"exit","code"}`, or
/// `{"type":"exit","code":null,"timed_out":true}`.
async fn run_command(
    ring: Ring,
    policy: &ConnectPolicy,
    own_roots: &[String],
) -> Result<String, String> {
    let (tx, mut rx) = dial(&ring, own_roots).await?.split();
    let asked = async {
        while let Some(Ok(m)) = rx.next().await {
            if let Message::Text(t) = m {
                return serde_json::from_str::<Run>(&t).ok();
            }
        }
        None
    };
    let run = tokio::time::timeout(DIAL_TIMEOUT, asked)
        .await
        .ok()
        .flatten()
        .ok_or("Floor didn't say what to run")?;
    Ok(command(run, policy, &ring.session, tx, rx).await)
}

/// The first byte of what a command prints, and of what it prints as errors.
const OUT: u8 = 1;
const ERR: u8 = 2;

#[derive(Deserialize)]
struct Run {
    command: String,
    timeout_secs: u64,
}

fn output(which: u8, b: &[u8]) -> Message {
    let mut frame = Vec::with_capacity(b.len() + 1);
    frame.push(which);
    frame.extend_from_slice(b);
    Message::Binary(frame.into())
}

/// End a command and what it started: ask, then make it.
async fn end_command(child: &mut tokio::process::Child) {
    use rustix::process::{Signal, kill_process_group};

    let own = child
        .id()
        .and_then(|p| i32::try_from(p).ok())
        .and_then(rustix::process::Pid::from_raw);
    let Some(own) = own else { return };
    // `runuser` and `su` give the shell they start a group of its own, which their own end
    // doesn't reach.
    let groups = groups_under(own);
    for group in &groups {
        let _ = kill_process_group(*group, Signal::TERM);
    }
    let gone = tokio::time::timeout(END_IN, child.wait()).await;
    // What it started may still be there when it's gone itself.
    for group in &groups {
        let _ = kill_process_group(*group, Signal::KILL);
    }
    if gone.is_err() {
        let _ = child.wait().await;
    }
}

/// The process groups of `root` and of everything it started, as far as `/proc` tells.
fn groups_under(root: rustix::process::Pid) -> Vec<rustix::process::Pid> {
    // Of each process: itself, its parent and its group.
    let all: Vec<(i32, i32, i32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let pid = e.ok()?.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // `pid (its name, with anything in it) state parent group …`
            let mut rest = stat.rsplit_once(')')?.1.split_whitespace().skip(1);
            Some((pid, rest.next()?.parse().ok()?, rest.next()?.parse().ok()?))
        })
        .collect();
    let mut under = vec![root.as_raw_nonzero().get()];
    let mut groups = under.clone();
    // Never this program's own, which something it started can be in.
    let ours = rustix::process::getpgrp().as_raw_nonzero().get();
    while let Some(parent) = under.pop() {
        for (pid, _, group) in all.iter().filter(|p| p.1 == parent) {
            under.push(*pid);
            if *group != ours && !groups.contains(group) {
                groups.push(*group);
            }
        }
    }
    groups
        .into_iter()
        .filter_map(rustix::process::Pid::from_raw)
        .collect()
}

/// Start `command` as the policy's user.
fn spawn(
    policy: &ConnectPolicy,
    command: &str,
    session: &str,
) -> Result<tokio::process::Child, String> {
    let mut cmd = tokio::process::Command::new(&policy.program);
    cmd.args(&policy.args)
        .arg("-c")
        .arg(command)
        .env_clear()
        .envs(environment(policy, session))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    if let Some(dir) = &policy.cwd {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .map_err(|e| format!("can't start {}: {e}", policy.program))
}

/// Tell Floor why there's nothing to see, and leave.
async fn fail<T: futures_util::Sink<Message> + Unpin>(tx: &mut T, why: &str) {
    let m = json!({ "type": "error", "message": why }).to_string();
    let _ = tx.send(Message::Text(m.into())).await;
    let _ = tx.close().await;
}

/// What VNC starts with.
const GREETING: &[u8] = b"RFB ";
/// How much a login's own messages may take before it.
const MAX_BEFORE: usize = 64 * 1024;
/// The most of the screen's program's errors that's kept, the newest.
const MAX_SAID: usize = 2000;
/// A screen's program that lost its viewer lets go of the mouse and the keyboard in this time.
const LETS_GO_IN: Duration = Duration::from_secs(1);

/// Show the screen until the person leaves; the reason it ended.
async fn run_screen(
    ring: Ring,
    policy: &ConnectPolicy,
    own_roots: &[String],
) -> Result<String, String> {
    let (tx, rx) = dial(&ring, own_roots).await?.split();
    Ok(screen(policy, &ring.session, tx, rx).await)
}

/// Pass bytes between the viewer and the screen's program: binary frames both ways, then
/// `{"type":"error","message"}` if the program failed.
async fn screen<T, R>(policy: &ConnectPolicy, session: &str, mut tx: T, mut rx: R) -> String
where
    T: futures_util::Sink<Message> + Unpin,
    R: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let started = policy.screen.as_deref().ok_or("no screen".to_owned());
    let mut child = match started.and_then(|c| spawn(policy, c, session)) {
        Ok(c) => c,
        Err(why) => {
            fail(&mut tx, &why).await;
            return why;
        }
    };
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        return "the screen's program has no output".into();
    };
    let mut stdin = child.stdin.take();
    let mut waiting: VecDeque<Bytes> = VecDeque::new();
    let mut held = 0;
    let (mut greeted, mut before) = (false, Vec::new());
    let mut said = Vec::new();
    let mut complaining = true;
    let (mut out_buf, mut err_buf) = (vec![0u8; 32 * 1024], [0u8; 1024]);
    let reason = loop {
        tokio::select! {
            n = out.read(&mut out_buf) => {
                let Ok(n @ 1..) = n else { break None };
                let mut b = out_buf[..n].to_vec();
                if !greeted {
                    before.extend(b);
                    let at = before.windows(GREETING.len()).position(|w| w == GREETING);
                    let Some(at) = at else {
                        if before.len() > MAX_BEFORE { break None }
                        continue;
                    };
                    b = before.split_off(at);
                    greeted = true;
                }
                if tx.send(Message::Binary(b.into())).await.is_err() {
                    break Some("Floor closed the session".to_owned());
                }
            }
            n = err.read(&mut err_buf), if complaining => match n {
                Ok(n) if n > 0 => {
                    said.extend_from_slice(&err_buf[..n]);
                    said.drain(..said.len().saturating_sub(MAX_SAID));
                }
                _ => complaining = false,
            },
            n = write_some(&mut stdin, waiting.front()), if !waiting.is_empty() => match n {
                Some(n) => {
                    held -= n;
                    if let Some(b) = waiting.front_mut() {
                        let _ = b.split_to(n);
                        if b.is_empty() {
                            waiting.pop_front();
                        }
                    }
                }
                None => break None,
            },
            m = rx.next(), if held < MAX_INPUT => match m {
                Some(Ok(Message::Binary(b))) if !b.is_empty() => {
                    held += b.len();
                    waiting.push_back(b);
                }
                Some(Ok(Message::Close(f))) => {
                    let why = f.map(|f| f.reason.to_string()).filter(|r| !r.is_empty());
                    break Some(why.unwrap_or_else(|| "the person left".into()));
                }
                None | Some(Err(_)) => break Some("the connection to Floor dropped".to_owned()),
                Some(Ok(_)) => {}
            },
        }
    };
    // Its input ends first: it lets go of what's pressed.
    drop(stdin);
    drop(out);
    let _ = tokio::time::timeout(LETS_GO_IN, async {
        while complaining
            && matches!(err.read(&mut err_buf).await, Ok(n) if n > 0 && {
                said.extend_from_slice(&err_buf[..n]);
                true
            })
        {}
        child.wait().await
    })
    .await;
    end_command(&mut child).await;
    if let Some(reason) = reason {
        return reason;
    }
    let said = String::from_utf8_lossy(&said);
    let last = said.lines().map(str::trim).rfind(|l| !l.is_empty());
    let why = last.map_or("the screen's program ended", |l| {
        l.strip_prefix("floor-agent: ").unwrap_or(l)
    });
    fail(&mut tx, why).await;
    why.to_owned()
}

async fn command<T, R>(
    run: Run,
    policy: &ConnectPolicy,
    session: &str,
    mut tx: T,
    mut rx: R,
) -> String
where
    T: futures_util::Sink<Message> + Unpin,
    R: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let mut child = match spawn(policy, &run.command, session) {
        Ok(c) => c,
        Err(why) => {
            fail(&mut tx, &why).await;
            return why;
        }
    };
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        return "the command has no output".into();
    };
    let mut stdin = child.stdin.take();
    let mut waiting: VecDeque<Bytes> = VecDeque::new();
    let (mut held, mut all_in) = (0, false);
    let mut code: Option<i32> = None;
    let (mut printing, mut complaining) = (true, true);
    let (mut out_buf, mut err_buf) = (vec![0u8; 8192], vec![0u8; 8192]);
    let time = Duration::from_secs(run.timeout_secs.max(1)).min(MAX_COMMAND_TIME);
    let time_is_up = tokio::time::sleep(time);
    let last_output = tokio::time::sleep(Duration::MAX);
    tokio::pin!(time_is_up, last_output);
    let reason = loop {
        if let Some(code) = code
            && !printing
            && !complaining
        {
            let bye = json!({ "type": "exit", "code": code }).to_string();
            let _ = tx.send(Message::Text(bye.into())).await;
            let _ = tx.close().await;
            break format!("the command exited ({code})");
        }
        // Its input ends once all of it is in.
        if all_in && waiting.is_empty() {
            stdin = None;
        }
        tokio::select! {
            n = out.read(&mut out_buf), if printing => match n {
                Ok(n) if n > 0 => if tx.send(output(OUT, &out_buf[..n])).await.is_err() {
                    break "Floor closed the session".to_owned();
                },
                _ => printing = false,
            },
            n = err.read(&mut err_buf), if complaining => match n {
                Ok(n) if n > 0 => if tx.send(output(ERR, &err_buf[..n])).await.is_err() {
                    break "Floor closed the session".to_owned();
                },
                _ => complaining = false,
            },
            c = child.wait(), if code.is_none() => {
                code = Some(c.map_or(1, exit_code));
                last_output.as_mut().reset(tokio::time::Instant::now() + LAST_OUTPUT);
            }
            // Something it left in the background holds its output open.
            () = &mut last_output, if code.is_some() => (printing, complaining) = (false, false),
            () = &mut time_is_up, if code.is_none() => {
                end_command(&mut child).await;
                let bye = json!({ "type": "exit", "code": null, "timed_out": true }).to_string();
                let _ = tx.send(Message::Text(bye.into())).await;
                let _ = tx.close().await;
                return format!("the command ran longer than {} seconds", time.as_secs());
            }
            n = write_some(&mut stdin, waiting.front()), if !waiting.is_empty() => match n {
                Some(n) => {
                    held -= n;
                    if let Some(b) = waiting.front_mut() {
                        let _ = b.split_to(n);
                        if b.is_empty() {
                            waiting.pop_front();
                        }
                    }
                }
                // It reads no more: the rest is for nobody.
                None => {
                    stdin = None;
                    waiting.clear();
                    held = 0;
                }
            },
            m = rx.next(), if held < MAX_INPUT => match m {
                Some(Ok(Message::Binary(b))) if stdin.is_some() && !b.is_empty() => {
                    held += b.len();
                    waiting.push_back(b);
                }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    all_in |= v["type"] == "eof";
                }
                Some(Ok(Message::Close(_))) | None => break "Floor closed the session".to_owned(),
                Some(Err(_)) => break "the connection to Floor dropped".to_owned(),
                Some(Ok(_)) => {}
            },
        }
    };
    if code.is_none() {
        end_command(&mut child).await;
    }
    reason
}

/// Write what fits of `b` to the command. `None` once it takes no more.
async fn write_some(
    stdin: &mut Option<tokio::process::ChildStdin>,
    b: Option<&Bytes>,
) -> Option<usize> {
    stdin.as_mut()?.write(b?).await.ok().filter(|n| *n > 0)
}

/// As a shell says it: 128 and the signal's number for a command a signal ended.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_compare_hosts_and_ports() {
        assert_eq!(
            origin_of("https://sl.floor.example"),
            "https://sl.floor.example:443"
        );
        assert_eq!(
            origin_of("https://sl.floor.example/v1/connect/agent"),
            "https://sl.floor.example:443"
        );
        assert_eq!(
            origin_of("wss://SL.floor.example:443/x"),
            "https://sl.floor.example:443"
        );
        assert_eq!(origin_of("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
        assert_ne!(
            origin_of("https://evil.dev/v1"),
            origin_of("https://sl.floor.example")
        );
        assert_ne!(
            origin_of("https://sl.floor.example@evil.dev/"),
            origin_of("https://sl.floor.example")
        );
    }

    fn person() -> (
        futures_util::sink::Drain<Message>,
        futures_util::stream::Pending<Result<Message, tokio_tungstenite::tungstenite::Error>>,
    ) {
        (futures_util::sink::drain(), futures_util::stream::pending())
    }

    fn size(_: Option<u16>, _: Option<u16>) -> portable_pty::PtySize {
        portable_pty::PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        }
    }

    fn sh(script: &str) -> Shell {
        let policy = ConnectPolicy::shell("/bin/sh").args(["-c", script]);
        Shell::start(&policy, "s-1", size(None, None)).unwrap()
    }

    /// On one thread, as a small device's runtime may be.
    #[tokio::test]
    async fn a_paste_nobody_reads_holds_nothing_up() {
        let (tx, _) = person();
        // 200 KB for a program that doesn't read its input. The terminal takes a few KB.
        let paste = (0..50).map(|_| Ok(Message::Binary(vec![b'x'; 4096].into())));
        let rx = futures_util::stream::iter(paste).chain(futures_util::stream::pending());
        let session = tokio::spawn(pipe(sh("stty -echo; sleep 2; exit 7"), tx, rx, size));
        // The rest of the device goes on meanwhile.
        let mut late = Duration::ZERO;
        for _ in 0..50 {
            let t = std::time::Instant::now();
            tokio::time::sleep(Duration::from_millis(20)).await;
            late = late.max(t.elapsed());
        }
        assert!(late < Duration::from_millis(500), "{late:?}");
        let ended = tokio::time::timeout(Duration::from_secs(10), session).await;
        assert_eq!(ended.unwrap().unwrap(), "the shell exited (7)");
    }

    #[tokio::test]
    async fn a_program_left_behind_doesnt_keep_the_session_open() {
        let (tx, rx) = person();
        // It holds the terminal open long after the shell has ended.
        let shell = sh("trap '' HUP; sleep 30 & echo started; exit 0");
        let ended = tokio::time::timeout(Duration::from_secs(5), pipe(shell, tx, rx, size)).await;
        assert_eq!(ended.unwrap(), "the shell exited (0)");
    }

    #[tokio::test]
    async fn the_person_leaving_ends_a_shell_that_ignores_hangups() {
        let (tx, _) = person();
        let shell = sh("trap '' HUP TERM; while :; do sleep 1; done");
        let pid = shell.pid.and_then(|p| i32::try_from(p).ok()).unwrap();
        let pid = rustix::process::Pid::from_raw(pid).unwrap();
        // Let it set its traps.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let rx = futures_util::stream::iter([Ok(Message::Close(None))]);
        let ended = tokio::time::timeout(Duration::from_secs(5), pipe(shell, tx, rx, size)).await;
        assert_eq!(ended.unwrap(), "the person left");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rustix::process::test_kill_process(pid).is_err());
    }

    #[tokio::test]
    async fn the_shell_gets_only_what_it_needs_of_the_environment() {
        // Cargo sets this for every test, so it stands in for a secret of the agent's.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let policy = ConnectPolicy::shell("/bin/sh")
            .args(["-c", "env"])
            .env("SITE", "gate-4");
        let mut shell = Shell::start(&policy, "s-1", size(None, None)).unwrap();
        let mut out = Vec::new();
        while let Some(b) = shell.output.recv().await {
            out.extend(b);
        }
        let out = String::from_utf8_lossy(&out).into_owned();
        assert!(out.contains("SITE=gate-4") && out.contains("FLOOR_CONNECT_SESSION=s-1"));
        assert!(out.contains("PATH=") && !out.contains("CARGO"), "{out}");
    }

    /// Run `script` as Floor would ask, with `input`: what it printed, its errors, the last
    /// message, and the reason it ended.
    async fn ran(
        policy: &ConnectPolicy,
        script: &str,
        input: &[u8],
        secs: u64,
    ) -> (String, String, Value, String) {
        let (sent_tx, mut sent) = tokio::sync::mpsc::unbounded_channel::<Message>();
        let tx = Box::pin(futures_util::sink::unfold(sent_tx, |tx, m| async move {
            tx.send(m).map(|()| tx)
        }));
        let input: Vec<_> = input
            .chunks(4096)
            .map(|c| Ok(Message::Binary(c.to_vec().into())))
            .chain([Ok(Message::Text(r#"{"type":"eof"}"#.into()))])
            .collect();
        let rx = futures_util::stream::iter(input).chain(futures_util::stream::pending());
        let run = Run {
            command: script.into(),
            timeout_secs: secs,
        };
        let ended = command(run, policy, "s-1", tx, rx);
        let reason = tokio::time::timeout(Duration::from_secs(20), ended)
            .await
            .unwrap();
        let (mut out, mut err, mut last) = (Vec::new(), Vec::new(), Value::Null);
        while let Some(m) = sent.recv().await {
            match m {
                Message::Binary(b) if b[0] == OUT => out.extend_from_slice(&b[1..]),
                Message::Binary(b) if b[0] == ERR => err.extend_from_slice(&b[1..]),
                Message::Text(t) => last = serde_json::from_str(&t).unwrap(),
                m => panic!("{m:?}"),
            }
        }
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
            last,
            reason,
        )
    }

    fn plain_sh() -> ConnectPolicy {
        ConnectPolicy::shell("/bin/sh").args(Vec::<String>::new())
    }

    #[tokio::test]
    async fn a_command_answers_with_its_output_its_errors_and_its_code() {
        let script = "echo out; echo err >&2; [ -t 1 ] && echo a terminal; exit 3";
        let (out, err, last, reason) = ran(&plain_sh(), script, b"", 10).await;
        assert_eq!((out.as_str(), err.as_str()), ("out\n", "err\n"));
        assert_eq!(last, json!({ "type": "exit", "code": 3 }));
        assert_eq!(reason, "the command exited (3)");

        // What a signal ended counts as a shell counts it.
        let (_, _, last, _) = ran(&plain_sh(), "kill -9 $$", b"", 10).await;
        assert_eq!(last["code"], 137);

        let nowhere = ConnectPolicy::shell("/no/such/shell");
        let (_, _, last, reason) = ran(&nowhere, "true", b"", 10).await;
        assert_eq!(last["type"], "error");
        assert!(reason.contains("can't start /no/such/shell"), "{reason}");
    }

    #[tokio::test]
    async fn a_command_reads_its_input_to_the_end() {
        let input = vec![b'x'; MAX_INPUT];
        let (out, _, last, _) = ran(&plain_sh(), "wc -c", &input, 10).await;
        assert_eq!(out.trim(), MAX_INPUT.to_string());
        assert_eq!(last["code"], 0);
        // One that doesn't want it isn't held up by it.
        let (out, _, last, _) = ran(&plain_sh(), "echo done", &input, 10).await;
        assert_eq!((out.as_str(), &last["code"]), ("done\n", &json!(0)));
    }

    #[tokio::test]
    async fn a_command_that_runs_too_long_is_ended_with_what_it_started() {
        // One process in the command's own group and one in another, as under `runuser`.
        let script = "sleep 60 & echo $!; setsid sh -c 'echo $$; exec sleep 60' & wait";
        let (out, _, last, reason) = ran(&plain_sh(), script, b"", 1).await;
        assert_eq!(
            last,
            json!({ "type": "exit", "code": null, "timed_out": true })
        );
        assert_eq!(reason, "the command ran longer than 1 seconds");
        assert_eq!(out.lines().count(), 2, "{out}");
        for pid in out.lines() {
            // Gone, or a zombie until init gets to it. A killed process still has to get a turn on
            // the processor to end, so it may take a moment.
            let gone = || {
                std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .map_or(true, |s| s.contains(") Z "))
            };
            let t = std::time::Instant::now();
            while !gone() {
                assert!(t.elapsed() < Duration::from_secs(5), "{pid} still runs");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }

    /// What a viewer gets that sends `said` and then stays, or leaves.
    async fn viewed(program: &str, said: &str, stays: bool) -> (String, Value, String) {
        let (sent_tx, mut sent) = tokio::sync::mpsc::unbounded_channel::<Message>();
        let tx = Box::pin(futures_util::sink::unfold(sent_tx, |tx, m| async move {
            tx.send(m).map(|()| tx)
        }));
        let policy = plain_sh().screen(program);
        let said = Ok(Message::Binary(said.as_bytes().to_vec().into()));
        let rest = futures_util::stream::once(async move {
            tokio::time::sleep(Duration::from_millis(if stays { 60_000 } else { 500 })).await;
            Ok(Message::Close(None))
        });
        let rx = Box::pin(futures_util::stream::iter([said]).chain(rest));
        let shown = screen(&policy, "s-1", tx, rx);
        let reason = tokio::time::timeout(Duration::from_secs(10), shown).await;
        let (mut out, mut last) = (Vec::new(), Value::Null);
        while let Some(m) = sent.recv().await {
            match m {
                Message::Binary(b) => out.extend_from_slice(&b),
                Message::Text(t) => last = serde_json::from_str(&t).unwrap(),
                m => panic!("{m:?}"),
            }
        }
        (String::from_utf8(out).unwrap(), last, reason.unwrap())
    }

    #[tokio::test]
    async fn a_screen_is_vnc_from_its_greeting_on() {
        // What a login prints first isn't part of it.
        let program = "echo Welcome; printf 'RFB 003.008\\n'; read x; echo \"got $x\"; cat";
        let (out, last, reason) = viewed(program, "hello\nmore\n", false).await;
        assert_eq!(out, "RFB 003.008\ngot hello\nmore\n");
        assert_eq!((last, reason.as_str()), (Value::Null, "the person left"));
    }

    #[tokio::test]
    async fn a_screen_that_cant_be_shown_says_why() {
        let program = "echo starting >&2; echo 'floor-agent: pi has no desktop open' >&2; exit 1";
        let (out, last, reason) = viewed(program, "", true).await;
        assert_eq!(
            (out.as_str(), reason.as_str()),
            ("", "pi has no desktop open")
        );
        assert_eq!(
            last,
            json!({ "type": "error", "message": "pi has no desktop open" })
        );
    }

    #[tokio::test]
    async fn a_screens_program_hears_that_its_viewer_left() {
        let dir = std::env::temp_dir().join(format!("floor-screen-{}", std::process::id()));
        let at = dir.display();
        let program = format!("printf 'RFB '; cat >/dev/null; sleep 0.2; echo ok > {at}");
        viewed(&program, "x", false).await;
        assert_eq!(std::fs::read_to_string(&dir).unwrap(), "ok\n");
        std::fs::remove_file(dir).unwrap();
    }

    #[tokio::test]
    async fn a_command_left_in_the_background_doesnt_hold_the_answer() {
        let t = std::time::Instant::now();
        let (out, _, last, _) = ran(&plain_sh(), "sleep 20 & echo started", b"", 15).await;
        assert_eq!((out.as_str(), &last["code"]), ("started\n", &json!(0)));
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
