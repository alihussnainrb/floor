//! A copy of every project's files off the server: each object in blob storage, encrypted, in an
//! S3 bucket (`data.backups.files`; docs/backups.md). For a server whose blob storage is on its
//! own disk (Garage), where the files would otherwise have one copy.
//!
//! Every hour floord walks both stores' listings side by side, which both give in the order of the
//! keys, so it needs little memory however many files there are and keeps no list of its own. It
//! copies what is missing or older, then deletes the copies of files that are gone. The bucket
//! keeps what is deleted for 14 more days (`deploy/aws/backups-bucket.sh`).
//!
//! A copy is `<prefix>/<the object's key>`: the name can be read in the bucket, the contents can't
//! without Floor's master key.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering as Atomic};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, anyhow};
use floor::api::FilesBackup;
use floor_core::crypto::{FILE_HEADER_LEN, FILE_PIECE, FileCipher, SecretBox, sealed_file_len};
use floor_core::{Error, Result};
use rusty_s3::S3Action;
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, GetObject, PutObject,
    UploadPart,
};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::DataState;
use crate::blob::{BlobConfig, Store, host, unanswered};

const EVERY: Duration = Duration::from_secs(3600);
/// A file changed this shortly before its copy was made is copied again: it may have changed while
/// it was read, and the two stores' clocks differ.
const SLACK: time::Duration = time::Duration::minutes(15);
/// More than half of the files gone at once looks like a store that lost them, not like people
/// deleting: their copies stay this long, with an error, before they go too.
const HOLD: time::Duration = time::Duration::days(7);
const HOLD_OVER: u64 = 100;
/// Without a finished pass for this long, something is wrong whatever it says.
const LATE: time::Duration = time::Duration::hours(26);
/// Files copied at once, and how many MiB of them are in memory.
const AT_ONCE: usize = 8;
const MEMORY_MIB: u32 = 72;
const PART: usize = 16 * 1024 * 1024;
/// S3 takes 10,000 parts.
const PARTS: u64 = 9_000;
const SIGNED_FOR: Duration = Duration::from_secs(3600);
/// Copies read back and compared with their files in each pass.
const CHECKED: usize = 10;
const CHECKED_BYTES: u64 = 32 * 1024 * 1024;
/// A pass gives up after this many files that couldn't be copied.
const MAX_FAILED: u64 = 50;

pub struct Files {
    to: Store,
    prefix: String,
    http: reqwest::Client,
    running: Mutex<Option<OffsetDateTime>>,
    copied: AtomicU64,
}

impl Files {
    /// `to` is the bucket the copies go to, `prefix` the folder in it.
    pub fn new(to: &BlobConfig<'_>, prefix: &str) -> anyhow::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            to: Arc::into_inner(Store::new(to)?).expect("a new store has one owner"),
            prefix: format!("{}/", prefix.trim_matches('/')),
            // No limit on a whole file, which can be big: only on waiting for its next bytes.
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(60))
                .build()?,
            running: Mutex::default(),
            copied: AtomicU64::new(0),
        }))
    }
}

struct Entry {
    key: String,
    size: u64,
    modified: OffsetDateTime,
}

fn changed_at(listed: Option<&str>) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(listed?, &Rfc3339).ok()
}

/// A store's listing, one object at a time, in the order of the keys.
struct Walk<'a> {
    store: &'a Store,
    prefix: &'a str,
    page: VecDeque<Entry>,
    next: Option<String>,
    started: bool,
    last: Option<String>,
    seen: u64,
}

impl<'a> Walk<'a> {
    fn new(store: &'a Store, prefix: &'a str) -> Self {
        Self {
            store,
            prefix,
            page: VecDeque::new(),
            next: None,
            started: false,
            last: None,
            seen: 0,
        }
    }

    async fn next(&mut self) -> Result<Option<Entry>> {
        while self.page.is_empty() {
            if self.started && self.next.is_none() {
                return Ok(None);
            }
            let token = self.next.take();
            let page = retry(|| self.store.list(self.prefix, token.as_deref(), 1000)).await?;
            self.started = true;
            self.next = page.next_continuation_token;
            for o in page.contents {
                let modified = changed_at(o.last_modified.as_deref())
                    .with_context(|| format!("a listing's time {:?}", o.last_modified))?;
                self.page.push_back(Entry {
                    key: o.key.strip_prefix(self.prefix).unwrap_or(&o.key).into(),
                    size: o.size.unwrap_or(0),
                    modified,
                });
            }
        }
        let e = self.page.pop_front();
        if let Some(e) = &e {
            // Out of order, files would look gone that aren't.
            if self.last.as_ref().is_some_and(|l| *l >= e.key) {
                return Err(anyhow!("a store didn't list its files in order").into());
            }
            self.last = Some(e.key.clone());
            self.seen += 1;
        }
        Ok(e)
    }
}

/// Try a request again after 1, 4 and 15 seconds, unless the answer is that there's no such thing.
async fn retry<T, F: Future<Output = Result<T>>>(mut request: impl FnMut() -> F) -> Result<T> {
    let mut waits = [1, 4, 15].into_iter();
    loop {
        match request().await {
            Err(e) if !matches!(e, Error::NotFound(_)) => match waits.next() {
                Some(secs) => tokio::time::sleep(Duration::from_secs(secs)).await,
                None => return Err(e),
            },
            done => return done,
        }
    }
}

/// Without its URL: that is a signed one.
fn lost(e: reqwest::Error, what: &'static str) -> Error {
    Error::Internal(anyhow::Error::from(e.without_url()).context(what))
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    /// Files to the bucket.
    Seal,
    /// The bucket's copies back to files.
    Open,
}

/// Turns what arrives of a file into what is written of it.
struct Turn<'a> {
    secrets: &'a SecretBox,
    name: &'a str,
    direction: Direction,
    cipher: Option<FileCipher>,
    waiting: Vec<u8>,
}

impl Turn<'_> {
    fn add(&mut self, bytes: &[u8], out: &mut Vec<u8>) -> anyhow::Result<()> {
        self.waiting.extend_from_slice(bytes);
        self.start(out)?;
        let piece = self.piece();
        // One stays back until more comes: the last piece has to say that it is.
        let mut done = 0;
        while self.cipher.is_some() && self.waiting.len() - done > piece {
            self.turn(done..done + piece, false, out)?;
            done += piece;
        }
        self.waiting.drain(..done);
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        self.start(out)?;
        self.turn(0..self.waiting.len(), true, out)
    }

    fn piece(&self) -> usize {
        match self.direction {
            Direction::Seal => FILE_PIECE,
            Direction::Open => FILE_PIECE + 16,
        }
    }

    fn start(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        if self.cipher.is_some() {
            return Ok(());
        }
        match self.direction {
            Direction::Seal => {
                let (header, cipher) = self.secrets.seal_file(self.name)?;
                out.extend_from_slice(&header);
                self.cipher = Some(cipher);
            }
            Direction::Open if self.waiting.len() >= FILE_HEADER_LEN => {
                let header: Vec<u8> = self.waiting.drain(..FILE_HEADER_LEN).collect();
                self.cipher = Some(self.secrets.open_file(self.name, &header)?);
            }
            Direction::Open => {}
        }
        Ok(())
    }

    fn turn(
        &mut self,
        range: std::ops::Range<usize>,
        last: bool,
        out: &mut Vec<u8>,
    ) -> anyhow::Result<()> {
        let cipher = self.cipher.as_mut().context("the copy is cut off")?;
        let piece = &self.waiting[range];
        out.extend(match self.direction {
            Direction::Seal => cipher.seal(piece, last)?,
            Direction::Open => cipher.open(piece, last)?,
        });
        Ok(())
    }
}

/// One end of a copy.
struct End<'a> {
    store: &'a Store,
    key: String,
}

/// Copy one object, sealing or opening it on the way.
async fn copy(
    http: &reqwest::Client,
    secrets: &SecretBox,
    name: &str,
    direction: Direction,
    from: &End<'_>,
    to: &End<'_>,
) -> Result<()> {
    let url =
        GetObject::new(&from.store.bucket, Some(&from.store.creds), &from.key).sign(SIGNED_FOR);
    let mut res = opened(http.get(url)).await?;
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let size = res
        .content_length()
        .ok_or_else(|| anyhow!("blob storage didn't say how long {} is", from.key))?;
    let part = PART.max(usize::try_from(size / PARTS).unwrap_or(usize::MAX));
    let mut turn = Turn {
        secrets,
        name,
        direction,
        cipher: None,
        waiting: Vec::new(),
    };
    let mut out = Vec::new();
    let mut upload: Option<Upload<'_>> = None;
    let mut read = 0u64;
    let done = async {
        while let Some(bytes) = res
            .chunk()
            .await
            .map_err(|e| lost(e, "reading from blob storage"))?
        {
            read += bytes.len() as u64;
            turn.add(&bytes, &mut out)?;
            if out.len() >= part {
                let u = match &mut upload {
                    Some(u) => u,
                    none => none.insert(Upload::begin(http, to, &content_type).await?),
                };
                u.part(std::mem::take(&mut out)).await?;
            }
        }
        if read != size {
            return Err(anyhow!("{} ended after {read} of {size} bytes", from.key).into());
        }
        turn.finish(&mut out)?;
        match &mut upload {
            Some(u) => {
                u.part(std::mem::take(&mut out)).await?;
                u.complete().await
            }
            None => {
                let url = PutObject::new(&to.store.bucket, Some(&to.store.creds), &to.key)
                    .sign(SIGNED_FOR);
                let put = http.put(url).header("content-type", &content_type);
                opened(put.body(std::mem::take(&mut out))).await.map(|_| ())
            }
        }
    }
    .await;
    if let (Err(_), Some(u)) = (&done, &upload) {
        u.abort().await;
    }
    done
}

/// Send a request, and have its answer only when that is a good one.
async fn opened(req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let res = req.send().await.map_err(unanswered)?;
    let status = res.status();
    let from = host(res.url());
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(Error::not_found("no such object"));
    }
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        let code = body
            .split("<Code>")
            .nth(1)
            .and_then(|r| r.split("</Code>").next())
            .unwrap_or("");
        return Err(anyhow!("{from} answered {status} {code}").into());
    }
    Ok(res)
}

/// A file too big for one request.
struct Upload<'a> {
    http: &'a reqwest::Client,
    to: &'a End<'a>,
    id: String,
    parts: Vec<String>,
}

impl<'a> Upload<'a> {
    async fn begin(http: &'a reqwest::Client, to: &'a End<'a>, content_type: &str) -> Result<Self> {
        let url = CreateMultipartUpload::new(&to.store.bucket, Some(&to.store.creds), &to.key)
            .sign(SIGNED_FOR);
        let body = opened(http.post(url).header("content-type", content_type))
            .await?
            .text()
            .await
            .map_err(|e| lost(e, "starting an upload"))?;
        let id = CreateMultipartUpload::parse_response(&body)
            .map_err(|e| anyhow!("unreadable multipart response: {e}"))?
            .upload_id()
            .to_owned();
        Ok(Self {
            http,
            to,
            id,
            parts: Vec::new(),
        })
    }

    async fn part(&mut self, body: Vec<u8>) -> Result<()> {
        let n = u16::try_from(self.parts.len() + 1).context("too many parts")?;
        let (bucket, creds) = (&self.to.store.bucket, &self.to.store.creds);
        let url = UploadPart::new(bucket, Some(creds), &self.to.key, n, &self.id).sign(SIGNED_FOR);
        let res = opened(self.http.put(url).body(body)).await?;
        let etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .context("a part without an ETag")?;
        self.parts.push(etag.to_owned());
        Ok(())
    }

    async fn complete(&self) -> Result<()> {
        let action = CompleteMultipartUpload::new(
            &self.to.store.bucket,
            Some(&self.to.store.creds),
            &self.to.key,
            &self.id,
            self.parts.iter().map(String::as_str),
        );
        let url = action.sign(SIGNED_FOR);
        let body = opened(self.http.post(url).body(action.body()))
            .await?
            .text()
            .await
            .map_err(|e| lost(e, "finishing an upload"))?;
        // S3 can say 200 first and fail after.
        if body.contains("<Error>") {
            return Err(anyhow!("blob storage couldn't put a file's parts together").into());
        }
        Ok(())
    }

    async fn abort(&self) {
        let (bucket, creds) = (&self.to.store.bucket, &self.to.store.creds);
        let url =
            AbortMultipartUpload::new(bucket, Some(creds), &self.to.key, &self.id).sign(SIGNED_FOR);
        // The bucket drops what is left of it after a week anyway.
        let _ = self.http.delete(url).send().await;
    }
}

/// What copies files in the background: several at once, in a bounded amount of memory.
struct Copies {
    files: Arc<Files>,
    store: Arc<Store>,
    secrets: SecretBox,
    direction: Direction,
    memory: Arc<Semaphore>,
    tasks: JoinSet<Result<()>>,
    copied: u64,
    failed: u64,
    first_error: Option<Error>,
}

impl Copies {
    fn new(
        files: &Arc<Files>,
        store: &Arc<Store>,
        secrets: &SecretBox,
        direction: Direction,
    ) -> Self {
        files.copied.store(0, Atomic::Relaxed);
        Self {
            files: files.clone(),
            store: store.clone(),
            secrets: secrets.clone(),
            direction,
            memory: Arc::new(Semaphore::new(MEMORY_MIB as usize)),
            tasks: JoinSet::new(),
            copied: 0,
            failed: 0,
            first_error: None,
        }
    }

    async fn add(&mut self, key: String, size: u64) -> Result<()> {
        while self.tasks.len() >= AT_ONCE {
            self.one_done().await;
        }
        if self.failed >= MAX_FAILED {
            return Err(self.error());
        }
        // A part and the pieces around it, or the whole file when it is smaller.
        let part = (PART as u64).max(size / PARTS);
        let mib = u32::try_from(size.min(part) / (1024 * 1024) + 2)
            .unwrap_or(MEMORY_MIB)
            .min(MEMORY_MIB);
        let room = self.memory.clone().acquire_many_owned(mib).await;
        let room = room.map_err(|e| Error::Internal(e.into()))?;
        let (files, store, secrets, direction) = (
            self.files.clone(),
            self.store.clone(),
            self.secrets.clone(),
            self.direction,
        );
        self.tasks.spawn(async move {
            let _room = room;
            let here = End {
                store: &store,
                key: key.clone(),
            };
            let there = End {
                store: &files.to,
                key: format!("{}{key}", files.prefix),
            };
            let (from, to) = match direction {
                Direction::Seal => (&here, &there),
                Direction::Open => (&there, &here),
            };
            match retry(|| copy(&files.http, &secrets, &key, direction, from, to)).await {
                Ok(()) => {
                    files.copied.fetch_add(1, Atomic::Relaxed);
                    Ok(())
                }
                // Deleted since it was listed.
                Err(Error::NotFound(_)) if direction == Direction::Seal => Ok(()),
                Err(e) => {
                    tracing::warn!(%key, error = %e, "a file wasn't copied");
                    Err(e)
                }
            }
        });
        Ok(())
    }

    async fn one_done(&mut self) {
        match self.tasks.join_next().await {
            None => {}
            Some(Ok(Ok(()))) => self.copied += 1,
            Some(Ok(Err(e))) => self.failed(e),
            Some(Err(e)) => self.failed(Error::Internal(e.into())),
        }
    }

    fn failed(&mut self, e: Error) {
        self.failed += 1;
        self.first_error.get_or_insert(e);
    }

    fn error(&mut self) -> Error {
        let why = match self.first_error.take() {
            Some(Error::Internal(e)) => format!("{e:#}"),
            Some(e) => e.to_string(),
            None => "no reason given".into(),
        };
        anyhow!("{} files weren't copied: {why}", self.failed).into()
    }

    /// Wait for all of them; how many were copied.
    async fn finish(&mut self) -> Result<u64> {
        while !self.tasks.is_empty() {
            self.one_done().await;
        }
        if self.failed > 0 {
            return Err(self.error());
        }
        Ok(self.copied)
    }
}

struct Pass {
    files: u64,
    bytes: u64,
    copied: u64,
    deleted: u64,
    checked: usize,
}

/// Bring the copies up to date.
async fn pass(s: &DataState, files: &Arc<Files>, slack: time::Duration) -> Result<Pass> {
    let store = s.blob.as_ref().ok_or_else(|| {
        Error::conflict("there is no blob storage to back up (no data.blob settings)")
    })?;
    let mut copies = Copies::new(files, store, &s.secrets, Direction::Seal);
    let mut here = Walk::new(store, "");
    let mut there = Walk::new(&files.to, &files.prefix);
    let (mut file, mut copy) = (here.next().await?, there.next().await?);
    let mut gone: Vec<String> = Vec::new();
    let mut sample: Vec<Entry> = Vec::new();
    let (mut bytes, mut same) = (0u64, 0u64);
    loop {
        let order = match (&file, &copy) {
            (None, None) => break,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(f), Some(c)) => f.key.cmp(&c.key),
        };
        if order == Ordering::Greater {
            gone.extend(copy.take().map(|c| c.key));
            copy = there.next().await?;
            continue;
        }
        let f = file.take().expect("a file on this side");
        bytes += f.size;
        let current = order == Ordering::Equal
            && copy.as_ref().is_some_and(|c| {
                c.size == sealed_file_len(f.size) && f.modified <= c.modified - slack
            });
        if order == Ordering::Equal {
            copy = there.next().await?;
        }
        if !current {
            copies.add(f.key, f.size).await?;
        } else if f.size <= CHECKED_BYTES {
            // Any of them as likely as another, without knowing how many there will be.
            same += 1;
            if sample.len() < CHECKED {
                sample.push(f);
            } else if let Some(slot) = sample.get_mut(random_below(same)?) {
                *slot = f;
            }
        }
        file = here.next().await?;
    }
    let copied = copies.finish().await?;
    let checked = sample.len();
    for f in sample {
        check(s, files, store, &f).await?;
    }
    let deleted = gone.len() as u64;
    delete(s, files, gone, here.seen, there.seen).await?;
    Ok(Pass {
        files: here.seen,
        bytes,
        copied,
        deleted,
        checked,
    })
}

fn random_below(n: u64) -> Result<usize> {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).map_err(|e| anyhow!("os rng: {e}"))?;
    Ok(usize::try_from(u64::from_le_bytes(b) % n.max(1)).unwrap_or(usize::MAX))
}

/// Read a file and its copy, and compare them.
async fn check(s: &DataState, files: &Files, store: &Store, f: &Entry) -> Result<()> {
    let get = async |store: &Store, key: &str| {
        let url = GetObject::new(&store.bucket, Some(&store.creds), key).sign(SIGNED_FOR);
        let res = opened(files.http.get(url)).await?;
        res.bytes()
            .await
            .map_err(|e| lost(e, "reading from blob storage"))
    };
    let there = format!("{}{}", files.prefix, f.key);
    let file = match retry(|| get(store, &f.key)).await {
        Err(Error::NotFound(_)) => return Ok(()),
        r => r?,
    };
    let copy = retry(|| get(&files.to, &there)).await?;
    let mut turn = Turn {
        secrets: &s.secrets,
        name: &f.key,
        direction: Direction::Open,
        cipher: None,
        waiting: Vec::new(),
    };
    let mut opened = Vec::with_capacity(file.len());
    let read = turn
        .add(&copy, &mut opened)
        .and_then(|()| turn.finish(&mut opened));
    if read.is_ok() && opened == file {
        return Ok(());
    }
    // Changed since it was listed: the next pass copies it.
    let newer = store.list(&f.key, None, 1).await?.contents;
    if newer.first().is_none_or(|o| {
        o.key != f.key
            || o.size != Some(f.size)
            || changed_at(o.last_modified.as_deref()) != Some(f.modified)
    }) {
        return Ok(());
    }
    // The next pass makes a new one.
    files.to.delete_keys(vec![there]).await?;
    tracing::error!(key = %f.key, "the copy of a file wasn't the file");
    Err(anyhow!(
        "a copy that was read back wasn't its file any more; the next pass copies it again"
    )
    .into())
}

/// Delete the copies of files that are gone, unless it looks like the store lost them.
async fn delete(
    s: &DataState,
    files: &Files,
    gone: Vec<String>,
    kept: u64,
    copies: u64,
) -> Result<()> {
    let n = gone.len() as u64;
    let suspicious = n > 0 && (kept == 0 || (n > HOLD_OVER && n * 2 > copies));
    let since: Option<OffsetDateTime> = sqlx::query_scalar(
        "INSERT INTO data.files_backup (held_since) VALUES (CASE WHEN $1 THEN now() END)
         ON CONFLICT (one) DO UPDATE
            SET held_since = CASE WHEN $1 THEN coalesce(files_backup.held_since, now()) END
         RETURNING held_since",
    )
    .bind(suspicious)
    .fetch_one(&s.db)
    .await?;
    if let Some(since) = since
        && OffsetDateTime::now_utc() - since < HOLD
    {
        return Err(anyhow!(
            "{n} of {copies} files are gone from blob storage. Their copies are kept until {}: if \
             it lost them, restore them before then (docs/backups.md)",
            (since + HOLD).date()
        )
        .into());
    }
    for keys in gone.chunks(1000) {
        let keys: Vec<String> = keys
            .iter()
            .map(|k| format!("{}{k}", files.prefix))
            .collect();
        retry(|| files.to.delete_keys(keys.clone())).await?;
    }
    Ok(())
}

fn plain(e: &Error) -> String {
    match e {
        Error::Internal(e) => format!("{e:#}"),
        e => e.to_string(),
    }
}

/// One pass, and what came of it, for the console and the next start of floord.
pub async fn run(s: &DataState) -> Result<Option<String>> {
    run_with(s, SLACK).await
}

/// [`run`], copying again what changed less than `slack` before its copy was made.
pub async fn run_with(s: &DataState, slack: time::Duration) -> Result<Option<String>> {
    let Some(files) = &s.files_backup else {
        return Ok(None);
    };
    let started = OffsetDateTime::now_utc();
    {
        let mut running = files.running.lock().expect("files backup lock");
        if running.is_some() {
            return Err(Error::conflict("the files are being copied already"));
        }
        *running = Some(started);
    }
    let done = pass(s, files, slack).await;
    *files.running.lock().expect("files backup lock") = None;
    match done {
        Ok(p) => {
            // As of the start: what came up since then is the next pass's.
            sqlx::query(
                "INSERT INTO data.files_backup (complete_at, files, bytes) VALUES ($1, $2, $3)
                 ON CONFLICT (one) DO UPDATE SET complete_at = EXCLUDED.complete_at,
                    files = EXCLUDED.files, bytes = EXCLUDED.bytes, error = NULL",
            )
            .bind(started)
            .bind(i64::try_from(p.files).unwrap_or(i64::MAX))
            .bind(i64::try_from(p.bytes).unwrap_or(i64::MAX))
            .execute(&s.db)
            .await?;
            Ok(Some(format!(
                "{} files, {} copied, {} deleted, {} copies read back",
                p.files, p.copied, p.deleted, p.checked
            )))
        }
        Err(e) => {
            sqlx::query(
                "INSERT INTO data.files_backup (error) VALUES (left($1, 500))
                 ON CONFLICT (one) DO UPDATE SET error = EXCLUDED.error",
            )
            .bind(plain(&e))
            .execute(&s.db)
            .await?;
            Err(e)
        }
    }
}

pub fn spawn_worker(s: DataState) {
    if s.files_backup.is_none() {
        return;
    }
    tokio::spawn(async move {
        // Let floord, and what starts with it, settle.
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            floor_jobs::platform::run(&s.db, "files.backup", "hourly", run(&s)).await;
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// When every file had a copy last; `None` when they aren't copied, or not all of them yet.
pub async fn complete_at(s: &DataState) -> Result<Option<OffsetDateTime>> {
    Ok(status(s).await?.and_then(|f| f.complete_at))
}

/// `None` when floord has no `data.backups.files` settings.
pub async fn status(s: &DataState) -> Result<Option<FilesBackup>> {
    let Some(files) = &s.files_backup else {
        return Ok(None);
    };
    type Row = (
        Option<OffsetDateTime>,
        Option<i64>,
        Option<i64>,
        Option<String>,
    );
    let row: Option<Row> =
        sqlx::query_as("SELECT complete_at, files, bytes, error FROM data.files_backup")
            .fetch_optional(&s.db)
            .await?;
    let (complete_at, count, bytes, error) = row.unwrap_or_default();
    let running_since = *files.running.lock().expect("files backup lock");
    let late = complete_at.is_some_and(|t| OffsetDateTime::now_utc() - t > LATE);
    Ok(Some(FilesBackup {
        ok: error.is_none() && !late,
        complete_at,
        files: count,
        bytes,
        running_since,
        copied: running_since.map(|_| files.copied.load(Atomic::Relaxed)),
        error,
    }))
}

/// Put every file that is missing here back from its copy, for `floord files-restore`. Those that
/// are here already, with the size their copy says, stay as they are, so it can run again.
pub async fn restore(s: &DataState, progress: impl Fn(u64)) -> Result<u64> {
    let (Some(files), Some(store)) = (&s.files_backup, &s.blob) else {
        return Err(Error::conflict(
            "floord needs both data.blob and data.backups.files settings",
        ));
    };
    let mut copies = Copies::new(files, store, &s.secrets, Direction::Open);
    let mut here = Walk::new(store, "");
    let mut there = Walk::new(&files.to, &files.prefix);
    let mut file = here.next().await?;
    while let Some(c) = there.next().await? {
        while file.as_ref().is_some_and(|f| f.key < c.key) {
            file = here.next().await?;
        }
        let have = file
            .as_ref()
            .is_some_and(|f| f.key == c.key && sealed_file_len(f.size) == c.size);
        if !have {
            copies.add(c.key, c.size).await?;
        }
        if there.seen.is_multiple_of(1000) {
            progress(there.seen);
        }
    }
    copies.finish().await
}
