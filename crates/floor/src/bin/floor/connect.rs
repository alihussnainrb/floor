//! `floor connect <project>/<device>`: a shell on a Linux device through Floor (Floor Connect),
//! or with `-- <command>`, one command; its screen with `--screenshot` or `--screen`. And the
//! device's side: answering a ring
//! (`<project>/<device>/connect/ring`) with a shell or a command, for `floor devices simulate
//! --allow-shell`. (A real device answers with the device SDK.)

use std::io::{Read, Write};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use floor::api::{ConnectInfo, ConnectOutput, ConnectPicture};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::client::Client;

/// The key that leaves a session from the person's side: Ctrl-].
const ESCAPE: u8 = 0x1d;

#[derive(Deserialize)]
struct Started {
    path: String,
}

fn ws_url(endpoint: &str, path: &str) -> String {
    let base = endpoint.trim_end_matches('/');
    let base = base
        .strip_prefix("https://")
        .map(|r| format!("wss://{r}"))
        .or_else(|| base.strip_prefix("http://").map(|r| format!("ws://{r}")))
        .unwrap_or_else(|| base.to_owned());
    format!("{base}{path}")
}

/// The project and the device of `project/device`.
fn parts(target: &str) -> anyhow::Result<(&str, &str)> {
    target
        .split_once('/')
        .context("name the device as project/device, e.g. gates/GW-0141")
}

/// Run `command` on `target`, print what it prints, and end with its exit code.
pub async fn run(
    client: &Client,
    target: &str,
    command: &str,
    timeout: u64,
    json: bool,
) -> anyhow::Result<()> {
    let (project, hw) = parts(target)?;
    let ran: ConnectOutput = client
        .call_within(
            // Past the command's own time, the device's to answer and to stop it.
            Duration::from_secs(timeout.saturating_add(60)),
            Method::POST,
            &format!("/v1/projects/{project}/devices/{hw}/connect/run"),
            &json!({ "command": command, "timeout_secs": timeout }),
        )
        .await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&ran)?);
    } else {
        print!("{}", ran.stdout);
        eprint!("{}", ran.stderr);
        std::io::stdout().flush()?;
        if let Some(why) = &ran.stopped {
            eprintln!("floor: stopped: {why}");
        }
    }
    // As ssh does; 255 is its own failure, not the command's.
    std::process::exit(ran.exit_code.unwrap_or(255));
}

/// Save a picture of `target`'s screen in `file`: `-` is the output, and without a name it gets one.
pub async fn screenshot(
    client: &Client,
    target: &str,
    file: &str,
    json: bool,
) -> anyhow::Result<()> {
    let (project, hw) = parts(target)?;
    let p: ConnectPicture = client
        .call_within(
            Duration::from_secs(90),
            Method::POST,
            &format!("/v1/projects/{project}/devices/{hw}/connect/screenshot"),
            &json!({}),
        )
        .await?;
    let picture = base64::engine::general_purpose::STANDARD
        .decode(&p.data)
        .context("Floor sent something that isn't a picture")?;
    if file == "-" {
        std::io::stdout().write_all(&picture)?;
        return Ok(());
    }
    let file = if file.is_empty() {
        let now = time::OffsetDateTime::now_utc();
        let format = time::macros::format_description!("[year][month][day]-[hour][minute][second]");
        format!("{hw}-{}.jpg", now.format(format)?)
    } else {
        file.to_owned()
    };
    std::fs::write(&file, &picture).with_context(|| format!("couldn't write {file}"))?;
    if json {
        println!(
            "{}",
            json!({ "file": file, "width": p.width, "height": p.height, "size": p.size })
        );
    } else {
        println!(
            "Saved {file} ({} × {}, {} KB)",
            p.width,
            p.height,
            p.size.div_ceil(1024)
        );
    }
    Ok(())
}

/// Open `target`'s screen in the console.
pub async fn screen(client: &Client, endpoint: &str, target: &str) -> anyhow::Result<()> {
    #[derive(Deserialize)]
    struct Found {
        id: uuid::Uuid,
    }
    let (project, hw) = parts(target)?;
    let at = format!("/v1/projects/{project}/devices/{hw}");
    let device: Found = client.get(&at).await?;
    // Said here rather than on a page that opens.
    let info: ConnectInfo = client.get(&format!("{at}/connect")).await?;
    if !info.screen {
        bail!(
            "{hw} {}",
            if info.online {
                "doesn't show its screen: https://usefloor.dev/docs/services/floor-connect#the-screen"
            } else {
                "is offline; it can answer once it's connected"
            }
        );
    }
    let page = format!(
        "{}/p/{project}/fleet/devices/{}/screen",
        endpoint.trim_end_matches('/'),
        device.id
    );
    if crate::open_browser(&page) {
        println!("Opened {page}");
    } else {
        println!("Open {page}");
    }
    Ok(())
}

/// Open a shell on `target` (`project/device`) in this terminal. Ctrl-] leaves.
pub async fn open(client: &Client, endpoint: &str, target: &str) -> anyhow::Result<()> {
    let (project, hw) = parts(target)?;
    let (cols, rows) = crossterm::terminal::size()
        .ok()
        .filter(|&(c, r)| c > 0 && r > 0)
        .unwrap_or((100, 30));
    let started: Started = client
        .call(
            Method::POST,
            &format!("/v1/projects/{project}/devices/{hw}/connect"),
            &json!({ "kind": "shell", "cols": cols, "rows": rows }),
        )
        .await?;
    eprintln!("Ringing {hw}… (Ctrl-] leaves)");
    let (ws, _) = tokio_tungstenite::connect_async(ws_url(endpoint, &started.path))
        .await
        .context("couldn't open the session")?;
    let (mut tx, mut rx) = ws.split();

    // Keys come from a thread reading stdin in raw mode.
    let (keys_tx, mut keys) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    let mut raw = false;
    let mut size = (cols, rows);
    let mut resize = tokio::time::interval(Duration::from_millis(500));
    let mut reason = String::new();
    loop {
        tokio::select! {
            m = rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    let mut out = std::io::stdout();
                    out.write_all(&b)?;
                    out.flush()?;
                }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    match v["type"].as_str() {
                        Some("status") if v["state"] == "connected" && !raw => {
                            crossterm::terminal::enable_raw_mode()?;
                            raw = true;
                            let keys_tx = keys_tx.clone();
                            std::thread::spawn(move || {
                                let mut stdin = std::io::stdin();
                                let mut buf = [0u8; 1024];
                                while let Ok(n) = stdin.read(&mut buf) {
                                    if n == 0 || keys_tx.blocking_send(buf[..n].to_vec()).is_err() {
                                        break;
                                    }
                                }
                            });
                        }
                        Some("status") => eprintln!("Waiting for {hw} to answer…"),
                        Some("error") => reason = v["message"].as_str().unwrap_or_default().to_owned(),
                        Some("exit") => {}
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(f))) => {
                    if reason.is_empty() && let Some(f) = f { reason = f.reason.to_string(); }
                    break;
                }
                None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            Some(k) = keys.recv() => {
                if k.contains(&ESCAPE) {
                    reason = "you left".into();
                    let _ = tx.send(Message::Close(None)).await;
                    break;
                }
                tx.send(Message::Binary(k.into())).await?;
            }
            _ = resize.tick() => {
                if raw && let Ok(now) = crossterm::terminal::size() && now.0 > 0 && now != size {
                    size = now;
                    tx.send(Message::Text(json!({"type":"resize","cols":now.0,"rows":now.1}).to_string().into())).await?;
                }
            }
        }
    }
    if raw {
        crossterm::terminal::disable_raw_mode()?;
    }
    eprintln!(
        "\r\nSession ended{}.",
        if reason.is_empty() {
            String::new()
        } else {
            format!(": {reason}")
        }
    );
    Ok(())
}

/// Answer a ring: open the WebSocket back to Floor and run a shell on a pseudo-terminal until
/// it exits or the person leaves, or the one command Floor sends.
pub async fn answer(ring: Value, shell: String) -> anyhow::Result<()> {
    let (Some(session), Some(ticket), Some(url)) = (
        ring["session"].as_str(),
        ring["ticket"].as_str(),
        ring["url"].as_str(),
    ) else {
        bail!("a ring without session, ticket or url");
    };
    let cols = u16::try_from(ring["cols"].as_u64().unwrap_or(100)).unwrap_or(100);
    let rows = u16::try_from(ring["rows"].as_u64().unwrap_or(30)).unwrap_or(30);
    let url = format!("{}?session={session}&ticket={ticket}", ws_url(url, ""));
    let (ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .context("couldn't reach Floor")?;
    let (mut tx, mut rx) = ws.split();
    if ring["kind"] == "command" {
        return command(&shell, tx, rx).await;
    }

    let pty = portable_pty::native_pty_system();
    let pair = pty
        .openpty(portable_pty::PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| anyhow::anyhow!("no pseudo-terminal: {e}"))?;
    let mut cmd = portable_pty::CommandBuilder::new(&shell);
    cmd.arg("-l");
    cmd.env("TERM", "xterm-256color");
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| anyhow::anyhow!("can't start {shell}: {e}"))?;
    drop(pair.slave);
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut writer = pair
        .master
        .take_writer()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let master = pair.master;

    // The shell's output comes from a thread.
    let (out_tx, mut out) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    loop {
        tokio::select! {
            o = out.recv() => match o {
                Some(b) => if tx.send(Message::Binary(b.into())).await.is_err() { break },
                None => {
                    let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
                    let _ = tx.send(Message::Text(json!({"type":"exit","code":code}).to_string().into())).await;
                    break;
                }
            },
            m = rx.next() => match m {
                Some(Ok(Message::Binary(b))) => { writer.write_all(&b)?; writer.flush()?; }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    if v["type"] == "resize" {
                        let c = u16::try_from(v["cols"].as_u64().unwrap_or(100)).unwrap_or(100);
                        let r = u16::try_from(v["rows"].as_u64().unwrap_or(30)).unwrap_or(30);
                        let _ = master.resize(portable_pty::PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = child.kill();
    Ok(())
}

/// Take a command and its input from Floor, run it, and send back what it printed: frames whose
/// first byte is 1 for its output and 2 for its errors, then its exit code.
async fn command<T, R>(shell: &str, mut tx: T, mut rx: R) -> anyhow::Result<()>
where
    T: Sink<Message, Error = WsError> + Unpin,
    R: Stream<Item = Result<Message, WsError>> + Unpin,
{
    let (mut run, mut input) = (Value::Null, Vec::new());
    while run.is_null() || !input.ends_with(&[None]) {
        match rx.next().await.context("Floor went away")?? {
            Message::Text(t) => match serde_json::from_str::<Value>(&t)? {
                v if v["type"] == "eof" => input.push(None),
                v => run = v,
            },
            Message::Binary(b) => input.push(Some(b)),
            Message::Close(_) => return Ok(()),
            _ => {}
        }
    }
    let mut child = tokio::process::Command::new(shell)
        .args(["-l", "-c", run["command"].as_str().unwrap_or_default()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("can't start {shell}"))?;
    let mut stdin = child.stdin.take().context("no input")?;
    let fed = async move {
        for b in input.into_iter().flatten() {
            if stdin.write_all(&b).await.is_err() {
                break;
            }
        }
    };
    let time = Duration::from_secs(run["timeout_secs"].as_u64().unwrap_or(30));
    let done = async { tokio::join!(fed, child.wait_with_output()).1 };
    let bye = tokio::select! {
        done = tokio::time::timeout(time, done) => match done {
            Ok(out) => {
                let out = out?;
                for (which, said) in [(1u8, &out.stdout), (2, &out.stderr)] {
                    for part in said.chunks(8192) {
                        tx.send(Message::Binary([&[which], part].concat().into())).await?;
                    }
                }
                json!({ "type": "exit", "code": out.status.code().unwrap_or(1) })
            }
            Err(_) => json!({ "type": "exit", "code": null, "timed_out": true }),
        },
        // Whoever asked is gone.
        _ = rx.next() => return Ok(()),
    };
    tx.send(Message::Text(bye.to_string().into())).await?;
    Ok(())
}

/// The shell a session runs: `$SHELL`, else bash, else sh.
pub fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if std::path::Path::new("/bin/bash").exists() {
                "/bin/bash".into()
            } else {
                "/bin/sh".into()
            }
        })
}
