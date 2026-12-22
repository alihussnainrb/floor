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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OtaOffer;
    use crate::connection::Publisher;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::net::{TcpListener, TcpStream};

    /// What the server does with one request.
    #[derive(Debug, Clone, Copy)]
    enum Act {
        /// Send this many bytes of the body, then hang up.
        Cut(usize),
        /// Send this many, then nothing more.
        Stall(usize),
        All,
        /// The whole file, whatever was asked for.
        NoRanges,
        /// Another file of the same length.
        Damaged,
        Status(u16),
    }

    struct Server {
        url: String,
        /// Where each request began.
        asked: Arc<Mutex<Vec<u64>>>,
    }

    fn image() -> Vec<u8> {
        (0..1_000_000u32).map(|n| (n * 7 / 5) as u8).collect()
    }

    async fn serve(acts: Vec<Act>) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fw.bin?sig=secret", l.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            let mut n = 0;
            loop {
                let (s, _) = l.accept().await.unwrap();
                let act = acts[n.min(acts.len() - 1)];
                n += 1;
                tokio::spawn(answer(s, act, log.clone()));
            }
        });
        Server { url, asked }
    }

    async fn answer(mut s: TcpStream, act: Act, log: Arc<Mutex<Vec<u64>>>) {
        let mut buf = vec![0; 8192];
        let n = s.read(&mut buf).await.unwrap_or(0);
        let head = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        let from: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("range: bytes="))
            .and_then(|r| r.trim_end_matches('-').parse().ok())
            .unwrap_or(0);
        log.lock().unwrap().push(from as u64);
        let mut file = image();
        let total = file.len();
        let (status, from) = match act {
            Act::Status(code) => {
                let _ = s_write(
                    &mut s,
                    &format!(
                        "HTTP/1.1 {code} No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    ),
                )
                .await;
                return;
            }
            Act::NoRanges => ("200 OK", 0),
            _ if from > 0 => ("206 Partial Content", from),
            _ => ("200 OK", 0),
        };
        if let Act::Damaged = act {
            file[500] ^= 1;
        }
        let range = if from > 0 {
            format!("content-range: bytes {from}-{}/{total}\r\n", total - 1)
        } else {
            String::new()
        };
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\n{range}connection: close\r\n\r\n",
            total - from
        );
        let _ = s_write(&mut s, &head).await;
        let body = &file[from..];
        match act {
            Act::Cut(n) => {
                let _ = s.write_all(&body[..n.min(body.len())]).await;
            }
            Act::Stall(n) => {
                let _ = s.write_all(&body[..n.min(body.len())]).await;
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
            _ => {
                let _ = s.write_all(body).await;
            }
        }
        let _ = s.shutdown().await;
    }

    async fn s_write(s: &mut TcpStream, text: &str) -> std::io::Result<()> {
        s.write_all(text.as_bytes()).await
    }

    fn quick() -> Patience {
        Patience {
            stall: Duration::from_millis(300),
            give_up: Duration::from_millis(800),
            pause: Duration::from_millis(20),
        }
    }

    fn sha(data: &[u8]) -> String {
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn offer(url: &str) -> OtaOffer {
        let v =
            json!({ "release": "r1", "url": url, "sha256": sha(&image()), "size": image().len() });
        OtaOffer::parse(v.to_string().as_bytes(), Publisher::detached()).unwrap()
    }

    async fn get(s: &Server, out: &mut Vec<u8>) -> Result<[u8; 32]> {
        let http = reqwest::Client::new();
        let size = image().len() as u64;
        fetch(
            &http,
            &s.url,
            size,
            0,
            Sha256::new(),
            out,
            |_, _| {},
            quick(),
        )
        .await
    }

    #[tokio::test]
    async fn a_download_goes_on_from_where_it_broke_off() {
        let s = serve(vec![
            Act::Cut(200_000),
            Act::Status(503),
            Act::Stall(100_000),
            Act::NoRanges,
        ])
        .await;
        let mut out = Vec::new();
        let digest = get(&s, &mut out).await.unwrap();
        assert!(out == image());
        assert_eq!(digest, <[u8; 32]>::from(Sha256::digest(image())));
        let asked = s.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 4);
        assert_eq!(asked[0], 0);
        assert!(asked[1] > 0 && asked[1] <= 200_000 && asked[2] == asked[1]);
        assert!(asked[3] > asked[2] && asked[3] <= 300_000);
    }

    #[tokio::test]
    async fn a_download_that_doesnt_move_gives_up_and_a_refused_one_at_once() {
        let s = serve(vec![Act::Cut(1_000), Act::Status(502)]).await;
        let e = get(&s, &mut Vec::new()).await.unwrap_err().to_string();
        assert!(e.contains("gave up") && e.contains("502"), "{e}");
        assert!(s.asked.lock().unwrap().len() > 3);

        let s = serve(vec![Act::Status(403)]).await;
        let e = get(&s, &mut Vec::new()).await.unwrap_err().to_string();
        assert!(e.contains("expired"), "{e}");
        assert_eq!(s.asked.lock().unwrap().len(), 1);
        // The signed link is a secret: not in any error.
        assert!(!e.contains("sig="));
    }

    #[tokio::test]
    async fn a_file_goes_on_after_a_restart_and_starts_over_when_damaged() {
        let dir = std::env::temp_dir().join(format!("floor-ota-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("image.bin");
        let part = dir.join(format!("image.bin.{}.part", &sha(&image())[..16]));

        // The power went with 300,000 bytes on disk; an older release's part lies around too.
        std::fs::write(&part, &image()[..300_000]).unwrap();
        let stale = dir.join("image.bin.0123456789abcdef.part");
        std::fs::write(&stale, b"old").unwrap();
        std::fs::write(dir.join("image.bin.notes.part"), b"not ours").unwrap();
        let s = serve(vec![Act::All]).await;
        let mut last = 0;
        offer(&s.url)
            .download_file(&path, |got, size| {
                assert!(got > last && size == 1_000_000);
                last = got;
            })
            .await
            .unwrap();
        assert_eq!(*s.asked.lock().unwrap(), [300_000]);
        assert!(std::fs::read(&path).unwrap() == image() && !part.exists() && !stale.exists());
        assert!(dir.join("image.bin.notes.part").exists());

        // What was there is damaged: noticed at the end, and once more from nothing.
        let mut bad = image()[..300_000].to_vec();
        bad[7] ^= 1;
        std::fs::write(&part, &bad).unwrap();
        let s = serve(vec![Act::All]).await;
        offer(&s.url).download_file(&path, |_, _| {}).await.unwrap();
        assert_eq!(*s.asked.lock().unwrap(), [300_000, 0]);
        assert!(std::fs::read(&path).unwrap() == image());

        // The server has another file: refused, and nothing left behind.
        std::fs::remove_file(&path).unwrap();
        let s = serve(vec![Act::Damaged]).await;
        let e = offer(&s.url).download_file(&path, |_, _| {}).await;
        assert!(e.unwrap_err().to_string().contains("SHA-256"));
        assert!(!path.exists() && !part.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
