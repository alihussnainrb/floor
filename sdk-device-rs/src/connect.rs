//! Floor Connect on the device: answer a ring with a shell (feature `connect`, Linux and macOS).
//!
//! floord rings on `<project>/<device>/connect/ring` when a person opens a session
//! (`floor connect sl/SL-GW-0141`, or the console's **Connect** button). The agent dials back
//! out to Floor over a WebSocket with the ring's single-use ticket, runs the shell in a
//! pseudo-terminal and pipes it: binary frames are terminal bytes both ways, text frames are
//! JSON (`resize` from the person, `exit` from the device). Nothing listens on the device.
//!
//! Floor decides who may open a session (team role, project policy); the device decides
//! whether it answers at all and what runs. floord can't widen that: without a
//! [`ConnectPolicy`] the device doesn't even subscribe to rings.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::Config;
use crate::connection::{Event, Sink};

/// What a Floor Connect session runs on this device, and how many may run at once.
///
/// ```no_run
/// use floor_device::{Config, ConnectPolicy};
///
/// // A login shell as the `floor` user (floord runs as root here), at most 2 at once.
/// let config = Config::new("https://usefloor.dev", "sl", "SL-GW-0142").connect(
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
}

impl ConnectPolicy {
    /// Run `program` (e.g. `/bin/bash`) for each session, with `-l` unless you set
    /// [`args`](ConnectPolicy::args).
    pub fn shell(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: vec!["-l".into()],
            env: Vec::new(),
            cwd: None,
            max_sessions: 3,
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

pub(crate) struct Agent {
    policy: ConnectPolicy,
    /// Only dial back to the Floor this device belongs to.
    origin: String,
    open: Arc<AtomicUsize>,
}

impl Agent {
    pub(crate) fn new(policy: ConnectPolicy, cfg: &Config) -> Self {
        Self {
            policy,
            origin: origin_of(&cfg.url),
            open: Arc::new(AtomicUsize::new(0)),
        }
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
        if !ring.kind.is_empty() && ring.kind != "shell" {
            sink.send(refuse("only shell sessions are answered")).await;
            return;
        }
        if origin_of(&ring.url) != self.origin {
            sink.send(refuse("the ring's URL isn't this device's Floor"))
                .await;
            return;
        }
        if let Some(exp) = ring.expires_at.as_deref().and_then(parse_rfc3339)
            && exp < crate::device::unix_now()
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
        tokio::spawn(async move {
            let session = ring.session.clone();
            let reason = match run_session(ring, &policy).await {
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

fn parse_rfc3339(s: &str) -> Option<i64> {
    // YYYY-MM-DDTHH:MM:SS(.fff)Z: floord always sends UTC.
    let b = s.as_bytes();
    if b.len() < 20 || !s.ends_with('Z') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    );
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se)
}

fn ws_url(url: &str) -> String {
    url.strip_prefix("https://")
        .map(|r| format!("wss://{r}"))
        .or_else(|| url.strip_prefix("http://").map(|r| format!("ws://{r}")))
        .unwrap_or_else(|| url.to_owned())
}

/// Run one session to its end; the reason it ended.
async fn run_session(ring: Ring, policy: &ConnectPolicy) -> Result<String, String> {
    let url = format!(
        "{}?session={}&ticket={}",
        ws_url(&ring.url),
        ring.session,
        ring.ticket
    );
    let (ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .map_err(|e| format!("couldn't reach Floor: {e}"))?;
    let (mut tx, mut rx) = ws.split();

    let pty = portable_pty::native_pty_system();
    let pair = pty
        .openpty(portable_pty::PtySize {
            rows: ring.rows.unwrap_or(30).max(1),
            cols: ring.cols.unwrap_or(100).max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("no pseudo-terminal: {e}"))?;
    let mut cmd = portable_pty::CommandBuilder::new(&policy.program);
    cmd.args(&policy.args);
    cmd.env("TERM", "xterm-256color");
    cmd.env("FLOOR_CONNECT_SESSION", &ring.session);
    for (k, v) in &policy.env {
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
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let master = pair.master;

    // The shell's output comes from a thread (the pty is blocking).
    let (out_tx, mut out) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let reason = loop {
        tokio::select! {
            o = out.recv() => match o {
                Some(b) => if tx.send(Message::Binary(b.into())).await.is_err() {
                    break "Floor closed the session".to_owned();
                },
                None => {
                    let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
                    let _ = tx.send(Message::Text(json!({ "type": "exit", "code": code }).to_string().into())).await;
                    let _ = tx.close().await;
                    break format!("the shell exited ({code})");
                }
            },
            m = rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    if writer.write_all(&b).and_then(|()| writer.flush()).is_err() {
                        break "the shell stopped reading".to_owned();
                    }
                }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    if v["type"] == "resize" {
                        let dim = |k: &str, d: u16| v[k].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0).unwrap_or(d);
                        let _ = master.resize(portable_pty::PtySize {
                            rows: dim("rows", 30), cols: dim("cols", 100), pixel_width: 0, pixel_height: 0,
                        });
                    }
                }
                Some(Ok(Message::Close(f))) => {
                    break f.map(|f| f.reason.to_string()).filter(|r| !r.is_empty()).unwrap_or_else(|| "the person left".into());
                }
                None | Some(Err(_)) => break "the connection to Floor dropped".to_owned(),
                Some(Ok(_)) => {}
            },
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    Ok(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_compare_hosts_and_ports() {
        assert_eq!(
            origin_of("https://usefloor.dev"),
            "https://usefloor.dev:443"
        );
        assert_eq!(
            origin_of("https://usefloor.dev/v1/connect/agent"),
            "https://usefloor.dev:443"
        );
        assert_eq!(
            origin_of("wss://USEFLOOR.dev:443/x"),
            "https://usefloor.dev:443"
        );
        assert_eq!(origin_of("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
        assert_ne!(
            origin_of("https://evil.dev/v1"),
            origin_of("https://usefloor.dev")
        );
        assert_ne!(
            origin_of("https://usefloor.dev@evil.dev/"),
            origin_of("https://usefloor.dev")
        );
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-12-18T07:36:00Z"), Some(1_797_579_360));
        assert_eq!(
            parse_rfc3339("2026-12-18T07:36:00.123Z"),
            Some(1_797_579_360)
        );
        assert_eq!(parse_rfc3339("nope"), None);
    }
}
