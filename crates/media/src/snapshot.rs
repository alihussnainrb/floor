//! Snapshots: one JPEG frame through ffmpeg from MediaMTX's RTSP listener. An idle on-demand
//! camera is woken with a short internal lease and waited for (up to 15 s).

use std::process::Stdio;
use std::time::{Duration, Instant};

use bytes::Bytes;
use floor_core::{Error, Result};
use tokio::io::AsyncReadExt;

use crate::{MediaState, cameras, leases};

/// A snapshot this fresh is served again instead of taking a new one.
pub const DEFAULT_MAX_AGE: Duration = Duration::from_secs(10);
const WAKE_WAIT: Duration = Duration::from_secs(15);
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_JPEG: usize = 8 * 1024 * 1024;

pub async fn take(s: &MediaState, slug: &str, name: &str, max_age: Duration) -> Result<Bytes> {
    let Some(ffmpeg) = s.config.ffmpeg.clone() else {
        return Err(Error::invalid("snapshots are off: media.ffmpeg isn't set"));
    };
    let cam = cameras::row(s, slug, name).await?;
    if let Some((at, jpeg)) = s.snapshots.lock().expect("snapshots lock").get(&cam.id)
        && at.elapsed() <= max_age
    {
        return Ok(jpeg.clone());
    }
    let path = cam.path();
    let mut woke = None;
    if !s.path_ready(&path) {
        woke = Some(leases::internal(s, slug, name, "snapshot").await?);
        let deadline = Instant::now() + WAKE_WAIT;
        while !s.path_ready(&path) {
            if Instant::now() >= deadline {
                if let Some(id) = woke {
                    let _ = leases::end(s, slug, id).await;
                }
                return Err(Error::Conflict(format!(
                    "{name} didn't start publishing within {} s; is its device online?",
                    WAKE_WAIT.as_secs()
                )));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            s.tick().await;
        }
    }
    let result = grab(s, &ffmpeg, slug, &path).await;
    if let Some(id) = woke {
        let _ = leases::end(s, slug, id).await;
    }
    let jpeg = result?;
    s.snapshots
        .lock()
        .expect("snapshots lock")
        .insert(cam.id, (Instant::now(), jpeg.clone()));
    Ok(jpeg)
}

async fn grab(s: &MediaState, ffmpeg: &str, slug: &str, path: &str) -> Result<Bytes> {
    let (token, _) = leases::viewer_token(s, "floord:snapshot", slug, &[path.to_owned()]).await?;
    let base = s.config.rtsp_url.trim_end_matches('/');
    // MediaMTX takes the JWT from the query on RTSP.
    let url = format!("{base}/{path}?jwt={token}");
    let mut child = tokio::process::Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-rtsp_transport",
            "tcp",
            "-i",
            &url,
            "-frames:v",
            "1",
            "-q:v",
            "4",
            "-f",
            "image2",
            "-c:v",
            "mjpeg",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| anyhow::anyhow!("starting ffmpeg ({ffmpeg}): {e}"))?;
    let mut out = child.stdout.take().expect("piped stdout");
    let mut err = child.stderr.take().expect("piped stderr");
    let run = async {
        let mut jpeg = Vec::new();
        let mut msg = String::new();
        let mut limited = (&mut out).take(MAX_JPEG as u64);
        let (a, b) = tokio::join!(limited.read_to_end(&mut jpeg), err.read_to_string(&mut msg));
        a?;
        b?;
        let status = child.wait().await?;
        anyhow::Ok((status, jpeg, msg))
    };
    let (status, jpeg, msg) = tokio::time::timeout(FFMPEG_TIMEOUT, run)
        .await
        .map_err(|_| Error::Conflict("no frame within 15 s".into()))??;
    if !status.success() || !jpeg.starts_with(&[0xFF, 0xD8]) {
        let msg = msg.lines().last().unwrap_or("no output").to_owned();
        // The token is in the URL ffmpeg may echo; never pass it on.
        let msg = msg.replace(&token, "<token>");
        return Err(Error::Internal(anyhow::anyhow!("ffmpeg failed: {msg}")));
    }
    Ok(Bytes::from(jpeg))
}
