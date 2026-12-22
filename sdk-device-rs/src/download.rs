//! Downloading a release over a link that breaks: going on from where it was.

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;

use crate::connection::jittered;
use crate::{Error, Result};

/// How long to put up with a bad link.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    /// Nothing arrived for this long: that connection is dead, make another.
    pub(crate) stall: Duration,
    /// Nothing arrived for this long, however many connections were tried: give up.
    pub(crate) give_up: Duration,
    /// Between tries: this, doubled each time nothing came, up to a minute.
    pub(crate) pause: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            stall: Duration::from_secs(30),
            give_up: Duration::from_secs(600),
            pause: Duration::from_secs(1),
        }
    }
}

enum Broke {
    /// Worth another try.
    Link(String),
    Fatal(Error),
}

/// Where the download is.
struct Progress<'a, W, F> {
    out: &'a mut W,
    hash: Sha256,
    got: u64,
    size: u64,
    report: F,
}

impl<W: AsyncWrite + Unpin, F: FnMut(u64, u64)> Progress<'_, W, F> {
    async fn take(&mut self, chunk: &[u8]) -> Result<(), Broke> {
        if self.size > 0 && self.got + chunk.len() as u64 > self.size {
            return Err(Broke::Fatal(Error::Update(format!(
                "the download is longer than the {} bytes offered",
                self.size
            ))));
        }
        self.out
            .write_all(chunk)
            .await
            .map_err(|e| Broke::Fatal(Error::Update(format!("writing the image: {e}"))))?;
        self.hash.update(chunk);
        self.got += chunk.len() as u64;
        (self.report)(self.got, self.size);
        Ok(())
    }

    /// One request, from where we are to the end of the file or until the link breaks.
    async fn attempt(
        &mut self,
        http: &reqwest::Client,
        url: &str,
        stall: Duration,
    ) -> Result<(), Broke> {
        let stalled = |_| Broke::Link(format!("nothing arrived for {} s", stall.as_secs()));
        let link = |e: reqwest::Error| Broke::Link(e.without_url().to_string());
        let mut req = http.get(url);
        if self.got > 0 {
            req = req.header(RANGE, format!("bytes={}-", self.got));
        }
        let mut res = tokio::time::timeout(stall, req.send())
            .await
            .map_err(stalled)?
            .map_err(link)?;
        let status = res.status();
        // What we already have of what's coming.
        let mut skip = match status {
            StatusCode::PARTIAL_CONTENT => {
                let from = res
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(range_start);
                match from {
                    Some(from) if from <= self.got => self.got - from,
                    _ => {
                        return Err(Broke::Fatal(Error::Update(
                            "the server sent another part of the file than asked for".into(),
                        )));
                    }
                }
            }
            // It doesn't do ranges: the whole file again.
            s if s.is_success() => self.got,
            s if s.is_server_error()
                || s == StatusCode::REQUEST_TIMEOUT
                || s == StatusCode::TOO_MANY_REQUESTS =>
            {
                return Err(Broke::Link(format!("the download answered {s}")));
            }
            StatusCode::FORBIDDEN | StatusCode::GONE => {
                return Err(Broke::Fatal(Error::Update(format!(
                    "the download answered {status}: the link has probably expired (they last 7 days); \
                     offer the release again"
                ))));
            }
            s => {
                return Err(Broke::Fatal(Error::Update(format!(
                    "the download answered {s}"
                ))));
            }
        };
        while let Some(chunk) = tokio::time::timeout(stall, res.chunk())
            .await
            .map_err(stalled)?
            .map_err(link)?
        {
            let known = skip.min(chunk.len() as u64);
            skip -= known;
            let new = &chunk[known as usize..];
            if !new.is_empty() {
                self.take(new).await?;
            }
        }
        if self.size > 0 && self.got < self.size {
            return Err(Broke::Link(format!(
                "it ended after {} of {} bytes",
                self.got, self.size
            )));
        }
        Ok(())
    }
}

/// `bytes 100-199/200` starts at 100.
fn range_start(v: &str) -> Option<u64> {
    v.trim()
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// Download `url` into `out`, which already has `have` bytes of it (hashed in `hash`). `size`
/// is 0 when unknown. Returns the whole file's SHA-256.
#[expect(clippy::too_many_arguments, reason = "one caller, and a name for each")]
pub(crate) async fn fetch<W: AsyncWrite + Unpin>(
    http: &reqwest::Client,
    url: &str,
    size: u64,
    have: u64,
    hash: Sha256,
    out: &mut W,
    report: impl FnMut(u64, u64),
    patience: Patience,
) -> Result<[u8; 32]> {
    let mut p = Progress {
        out,
        hash,
        got: have,
        size,
        report,
    };
    let mut moved = Instant::now();
    let mut pause = patience.pause;
    while size == 0 || p.got < size {
        let before = p.got;
        match p.attempt(http, url, patience.stall).await {
            Ok(()) => break,
            Err(Broke::Fatal(e)) => return Err(e),
            Err(Broke::Link(why)) => {
                if p.got > before {
                    moved = Instant::now();
                    pause = patience.pause;
                } else if moved.elapsed() >= patience.give_up {
                    return Err(Error::Update(format!(
                        "gave up after {} minutes without progress, at {} of {size} bytes: {why}",
                        patience.give_up.as_secs() / 60,
                        p.got
                    )));
                }
                tracing::info!(got = p.got, size, %why, "the download broke off; going on shortly");
                tokio::time::sleep(jittered(pause)).await;
                pause = (pause * 2).min(Duration::from_secs(60));
            }
        }
    }
    p.out
        .flush()
        .await
        .map_err(|e| Error::Update(format!("writing the image: {e}")))?;
    Ok(p.hash.finalize().into())
}

/// A download on its way to a file.
pub(crate) struct Part {
    pub(crate) file: tokio::fs::File,
    path: PathBuf,
    /// What's there already, and its hash so far.
    pub(crate) len: u64,
    pub(crate) hash: Sha256,
}

impl Part {
    /// The part of `path` that's already there, for the release with this SHA-256. Parts of
    /// other releases for the same path are removed: nobody will finish them.
    pub(crate) async fn open(path: &Path, sha256: &str, size: u64) -> Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| Error::Update(format!("{} is no file name", path.display())))?
            .to_string_lossy()
            .into_owned();
        let tag: String = sha256
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(16)
            .collect::<String>()
            .to_ascii_lowercase();
        let dir = path.parent().unwrap_or(Path::new(""));
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        tokio::fs::create_dir_all(dir).await?;
        let mine = format!("{name}.{tag}.part");
        let mut entries = tokio::fs::read_dir(dir).await?;
        while let Some(e) = entries.next_entry().await? {
            let other = e.file_name().to_string_lossy().into_owned();
            let between = other
                .strip_prefix(&name)
                .and_then(|r| r.strip_prefix('.'))
                .and_then(|r| r.strip_suffix(".part"));
            // Ours look like `<name>.<16 hex>.part`; leave anything else alone.
            if other != mine
                && between
                    .is_some_and(|b| b.len() == 16 && b.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                let _ = tokio::fs::remove_file(e.path()).await;
            }
        }
        let path = dir.join(mine);
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .await?;
        let mut hash = Sha256::new();
        let mut len = 0;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            len += n as u64;
        }
        let mut part = Self {
            file,
            path,
            len,
            hash,
        };
        if size > 0 && part.len > size {
            part.clear().await?;
        }
        Ok(part)
    }

    pub(crate) async fn clear(&mut self) -> Result<()> {
        self.file.set_len(0).await?;
        self.file.rewind().await?;
        self.len = 0;
        self.hash = Sha256::new();
        Ok(())
    }

    pub(crate) async fn remove(self) {
        let _ = tokio::fs::remove_file(&self.path).await;
    }

    pub(crate) async fn finish(self, to: &Path) -> Result<()> {
        self.file.sync_all().await?;
        drop(self.file);
        tokio::fs::rename(&self.path, to).await?;
        Ok(())
    }
}
