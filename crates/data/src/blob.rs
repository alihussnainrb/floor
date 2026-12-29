//! Blob storage on any S3-compatible store (Cloudflare R2 in production, Garage when data must
//! stay in Pakistan). One bucket; each project's objects live under `<project>/`.
//!
//! File bytes never pass through floord. Floor signs short-lived URLs (single PUT/GET, or one
//! per part of an S3 multipart upload for large and resumable uploads) and clients talk to the
//! store directly. Floor itself lists, deletes, counts usage every 15 minutes and applies
//! per-prefix lifecycle rules every hour.
//!
//! Every upload URL is signed for an exact size (`Content-Length`), so the store refuses any
//! other body. A project's uploads count against its quota: what the last scan counted, plus
//! the uploads signed since.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, anyhow};
use floor::api::{
    BlobObject, BlobPage, BlobPrefix, BlobRule, BlobStore, CompleteMultipart, CreateMultipart,
    DownloadUrlRequest, Multipart, MultipartRef, SignParts, SignedPart, SignedParts, SignedUrl,
    UploadUrlRequest,
};
use floor_core::{Error, Result, projects};
use reqwest::Url;
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, DeleteObject,
    DeleteObjects, GetObject, HeadBucket, HeadObject, ListObjectsV2, ListParts, ObjectIdentifier,
    PutObject, UploadPart,
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use time::OffsetDateTime;

use crate::DataState;

const MAX_KEY_BYTES: usize = 900;
const MAX_EXPIRES: u64 = 7 * 24 * 3600;
const SERVER_SIGN: Duration = Duration::from_secs(60);
const SCAN_EVERY: Duration = Duration::from_secs(15 * 60);
const SWEEP_EVERY: Duration = Duration::from_secs(3600);
const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
/// One PUT at most (S3's limit); bigger files go up in parts.
pub const MAX_PUT_BYTES: u64 = 5 * GIB;
const MIN_PART_BYTES: u64 = 5 * MIB;
const MAX_PART_BYTES: u64 = 5 * GIB;
const MAX_PARTS: u64 = 10_000;
const DEFAULT_PART_BYTES: u64 = 16 * MIB;
/// What each project may keep in blob storage unless `data.blob.project_quota_gib` says.
pub const DEFAULT_PROJECT_QUOTA: u64 = 50 * GIB;
/// A multipart upload not finished within this is dropped from the quota (and its record).
const UPLOAD_DAYS: i64 = 7;

pub struct BlobConfig<'a> {
    /// Where floord reaches the store, e.g. `http://127.0.0.1:3900`.
    pub endpoint: &'a str,
    /// Where clients reach it (signed URLs are bound to this host); defaults to `endpoint`.
    pub public_endpoint: Option<&'a str>,
    pub region: &'a str,
    pub bucket: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
    /// Path-style URLs (`host/bucket/key`); Garage and most self-hosted stores need them.
    pub path_style: bool,
    /// Shown in the console, e.g. `Cloudflare R2` or `Garage`.
    pub provider: &'a str,
}

#[derive(Default, Clone)]
struct Usage {
    scanned_at: Option<OffsetDateTime>,
    /// First path segment → (bytes, objects).
    by_prefix: HashMap<String, (u64, u64)>,
}

pub struct Store {
    pub(crate) bucket: Bucket,
    public: Bucket,
    pub(crate) creds: Credentials,
    http: reqwest::Client,
    provider: String,
    usage: RwLock<Usage>,
    /// Bytes each project may keep.
    quota: AtomicU64,
    /// Held from a quota check until its upload is counted, so two uploads can't both fit
    /// in the same room.
    reserving: tokio::sync::Mutex<()>,
}

/// A request that got no answer. Without its URL: that is a signed one.
pub(crate) fn unanswered(e: reqwest::Error) -> Error {
    let from = e.url().map(host).unwrap_or_default();
    Error::Internal(anyhow::Error::from(e.without_url()).context(format!("no answer from {from}")))
}

/// Which store a message is about.
pub(crate) fn host(url: &reqwest::Url) -> String {
    url.host_str().unwrap_or("blob storage").into()
}

impl Store {
    pub fn new(cfg: &BlobConfig<'_>) -> anyhow::Result<Arc<Self>> {
        let style = if cfg.path_style {
            UrlStyle::Path
        } else {
            UrlStyle::VirtualHost
        };
        let bucket_at = |endpoint: &str| -> anyhow::Result<Bucket> {
            let url: Url = endpoint.parse().context("blob endpoint is not a URL")?;
            Bucket::new(url, style, cfg.bucket.to_owned(), cfg.region.to_owned())
                .map_err(|e| anyhow!("blob bucket: {e}"))
        };
        Ok(Arc::new(Self {
            bucket: bucket_at(cfg.endpoint)?,
            public: bucket_at(cfg.public_endpoint.unwrap_or(cfg.endpoint))?,
            creds: Credentials::new(cfg.access_key_id, cfg.secret_access_key),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(5))
                .build()?,
            provider: cfg.provider.to_owned(),
            usage: RwLock::default(),
            quota: AtomicU64::new(DEFAULT_PROJECT_QUOTA),
            reserving: tokio::sync::Mutex::const_new(()),
        }))
    }

    /// Bytes each project may keep in blob storage.
    pub fn set_project_quota(&self, bytes: u64) {
        self.quota.store(bytes, Ordering::Relaxed);
    }

    pub(crate) async fn send(&self, req: reqwest::RequestBuilder) -> Result<String> {
        let res = req.send().await.map_err(unanswered)?;
        let status = res.status();
        let from = host(res.url());
        let body = res.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(Error::not_found("no such object or upload"));
        }
        if !status.is_success() {
            let code = body
                .split("<Code>")
                .nth(1)
                .and_then(|r| r.split("</Code>").next())
                .unwrap_or("");
            return Err(anyhow!("{from} answered {status} {code}").into());
        }
        Ok(body)
    }

    pub(crate) async fn list(
        &self,
        prefix: &str,
        token: Option<&str>,
        max: usize,
    ) -> Result<rusty_s3::actions::ListObjectsV2Response> {
        let mut action = ListObjectsV2::new(&self.bucket, Some(&self.creds));
        action.with_prefix(prefix);
        action.with_max_keys(max);
        if let Some(t) = token {
            action.with_continuation_token(t);
        }
        let body = self.send(self.http.get(action.sign(SERVER_SIGN))).await?;
        ListObjectsV2::parse_response(&body)
            .map_err(|e| Error::Internal(anyhow!("unreadable list response: {e}")))
    }

    pub(crate) async fn delete_keys(&self, keys: Vec<String>) -> Result<()> {
        for chunk in keys.chunks(1000) {
            let ids: Vec<ObjectIdentifier> = chunk
                .iter()
                .map(|k| ObjectIdentifier::new(k.clone()))
                .collect();
            let mut action = DeleteObjects::new(&self.bucket, Some(&self.creds), ids.iter());
            action.set_quiet(true);
            let url = action.sign(SERVER_SIGN);
            let (body, md5) = action.body_with_md5();
            self.send(self.http.post(url).header("content-md5", md5).body(body))
                .await?;
        }
        Ok(())
    }
}

fn store(s: &DataState) -> Result<&Arc<Store>> {
    s.blob
        .as_ref()
        .ok_or_else(|| Error::conflict("blob storage is off: floord has no data.blob settings"))
}

/// Keys are relative to the project's prefix: 1-900 bytes, no control characters, no leading
/// `/`, no `.`/`..` segments.
fn check_key(key: &str) -> Result<()> {
    let ok = !key.is_empty()
        && key.len() <= MAX_KEY_BYTES
        && !key.starts_with('/')
        && !key.chars().any(char::is_control)
        // A `\` would be a folder separator in Windows downloads (`floor storage get`).
        && !key.contains('\\')
        && !key.split('/').any(|seg| seg == "." || seg == "..");
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "blob keys are 1-{MAX_KEY_BYTES} bytes, with no control characters, leading '/' or '.'/'..' segments"
        )))
    }
}

fn full_key(slug: &str, key: &str) -> Result<String> {
    check_key(key)?;
    Ok(format!("{slug}/{key}"))
}

fn expiry(requested: Option<u64>, default: u64) -> Result<(Duration, OffsetDateTime)> {
    let secs = requested.unwrap_or(default);
    if !(1..=MAX_EXPIRES).contains(&secs) {
        return Err(Error::invalid("expires_in must be 1-604800 seconds"));
    }
    Ok((
        Duration::from_secs(secs),
        OffsetDateTime::now_utc() + Duration::from_secs(secs),
    ))
}

async fn existing_project(s: &DataState, slug: &str) -> Result<()> {
    projects::id_for_slug(&s.db, slug).await.map(|_| ())
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / GIB as f64)
}

/// Count `size` bytes against the project until a scan that starts after `until`.
async fn reserve(
    s: &DataState,
    project_id: uuid::Uuid,
    size: u64,
    until: OffsetDateTime,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO data.blob_reservations (project_id, size, expires_at) VALUES ($1, $2, $3)",
    )
    .bind(project_id)
    .bind(i64::try_from(size).unwrap_or(i64::MAX))
    .bind(until)
    .execute(&s.db)
    .await?;
    Ok(())
}

/// Whether `size` more bytes fit in the project's quota: what the last scan counted, plus
/// single uploads signed since and multipart uploads in progress. Call it holding
/// `st.reserving`, and count the upload before letting go.
async fn check_quota(
    s: &DataState,
    st: &Store,
    slug: &str,
    project_id: uuid::Uuid,
    size: u64,
) -> Result<()> {
    // A Free team that has used its files for the month adds no more until it starts over.
    if floor_core::meter::stopped(slug, "file_bytes") {
        return Err(floor_core::meter::stopped_error("files"));
    }
    // Nothing counted yet (floord just started): count first rather than let anything in.
    if st.usage.read().expect("usage lock").scanned_at.is_none() {
        scan(s).await?;
    }
    let in_parts: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(size), 0)::bigint FROM data.blob_uploads
          WHERE project_id = $1 AND created_at > now() - make_interval(days => $2)",
    )
    .bind(project_id)
    .bind(UPLOAD_DAYS as i32)
    .fetch_one(&s.db)
    .await?;
    let stored = st
        .usage
        .read()
        .expect("usage lock")
        .by_prefix
        .get(slug)
        .map_or(0, |u| u.0);
    // Signed since a scan began that started after the URL expired (`data.blob_reservations`).
    let signed: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(size), 0)::bigint FROM data.blob_reservations WHERE project_id = $1",
    )
    .bind(project_id)
    .fetch_one(&s.db)
    .await?;
    let used = stored + u64::try_from(signed).unwrap_or(0) + u64::try_from(in_parts).unwrap_or(0);
    let quota = st.quota.load(Ordering::Relaxed);
    if used.saturating_add(size) > quota {
        return Err(Error::conflict(format!(
            "{slug} keeps up to {} in blob storage and has {} (counting uploads in progress); \
             this {} wouldn't fit. Delete files first",
            gib(quota),
            gib(used),
            gib(size)
        )));
    }
    Ok(())
}

pub async fn list(
    s: &DataState,
    slug: &str,
    prefix: Option<&str>,
    after: Option<&str>,
    limit: Option<usize>,
) -> Result<BlobPage> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let base = format!("{slug}/");
    let prefix = format!("{base}{}", prefix.unwrap_or(""));
    let res = st
        .list(&prefix, after, limit.unwrap_or(100).clamp(1, 1000))
        .await?;
    Ok(BlobPage {
        objects: res
            .contents
            .into_iter()
            .map(|o| BlobObject {
                key: o.key.strip_prefix(&base).unwrap_or(&o.key).to_owned(),
                size: o.size.unwrap_or(0),
                last_modified: o.last_modified,
                etag: o.etag,
            })
            .collect(),
        next: res.next_continuation_token,
    })
}

pub async fn upload_url(s: &DataState, slug: &str, req: UploadUrlRequest) -> Result<SignedUrl> {
    let st = store(s)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let key = full_key(slug, &req.key)?;
    let (ttl, expires_at) = expiry(req.expires_in, 900)?;
    let size = req.size.ok_or_else(|| {
        Error::invalid(
            "say the upload's size in bytes (`size`): the URL is signed for exactly that",
        )
    })?;
    if size > MAX_PUT_BYTES {
        return Err(Error::invalid(format!(
            "one upload is at most {}; send bigger files in parts (`/blobs/multipart`)",
            gib(MAX_PUT_BYTES)
        )));
    }
    let _reserving = st.reserving.lock().await;
    check_quota(s, st, slug, project_id, size).await?;
    let mut action = PutObject::new(&st.public, Some(&st.creds), &key);
    // Signed: the store refuses a body of any other length. Clients send it themselves
    // (browsers may not set it), so it isn't in `headers`.
    action
        .headers_mut()
        .insert("content-length", size.to_string());
    reserve(s, project_id, size, expires_at).await?;
    let mut headers = BTreeMap::new();
    if let Some(ct) = req.content_type.as_deref().filter(|c| !c.is_empty()) {
        action.headers_mut().insert("content-type", ct.to_owned());
        headers.insert("Content-Type".to_owned(), ct.to_owned());
    }
    Ok(SignedUrl {
        url: action.sign(ttl).to_string(),
        method: "PUT".into(),
        headers,
        expires_at,
    })
}

pub async fn download_url(s: &DataState, slug: &str, req: DownloadUrlRequest) -> Result<SignedUrl> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, &req.key)?;
    let (ttl, expires_at) = expiry(req.expires_in, 3600)?;
    let mut get = GetObject::new(&st.public, Some(&st.creds), &key);
    if let Some(name) = &req.filename {
        get.query_mut()
            .insert("response-content-disposition", attachment(name)?);
    }
    Ok(SignedUrl {
        url: get.sign(ttl).to_string(),
        method: "GET".into(),
        headers: BTreeMap::new(),
        expires_at,
    })
}

/// `attachment; filename="…"; filename*=UTF-8''…`: a plain-ASCII name for old clients and the
/// exact one for the rest.
fn attachment(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 255 || name.chars().any(char::is_control) {
        return Err(Error::invalid(
            "filename must be 1-255 characters, no control characters",
        ));
    }
    let ascii: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' | '/' => '_',
            c if c.is_ascii() => c,
            _ => '_',
        })
        .collect();
    let mut exact = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            exact.push(b as char);
        } else {
            exact.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{exact}"
    ))
}

pub async fn delete(s: &DataState, slug: &str, key: &str, actor: &str) -> Result<()> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, key)?;
    let url = DeleteObject::new(&st.bucket, Some(&st.creds), &key).sign(SERVER_SIGN);
    st.send(st.http.delete(url)).await?;
    tracing::info!(project = %slug, %key, %actor, "blob deleted");
    Ok(())
}

pub async fn create_multipart(
    s: &DataState,
    slug: &str,
    req: CreateMultipart,
) -> Result<Multipart> {
    let st = store(s)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let key = full_key(slug, &req.key)?;
    let size = req
        .size
        .filter(|&n| n > 0)
        .ok_or_else(|| Error::invalid("say the file's size in bytes (`size`)"))?;
    let part_size = req.part_size.unwrap_or(DEFAULT_PART_BYTES);
    if !(MIN_PART_BYTES..=MAX_PART_BYTES).contains(&part_size) {
        return Err(Error::invalid("part_size is 5 MiB to 5 GiB"));
    }
    let parts = size.div_ceil(part_size);
    if parts > MAX_PARTS {
        return Err(Error::invalid(format!(
            "{parts} parts is more than S3's 10,000; use parts of at least {} bytes",
            size.div_ceil(MAX_PARTS)
        )));
    }
    let _reserving = st.reserving.lock().await;
    check_quota(s, st, slug, project_id, size).await?;
    let content_type = req.content_type.as_deref().filter(|c| !c.is_empty());
    let mut action = CreateMultipartUpload::new(&st.bucket, Some(&st.creds), &key);
    if let Some(ct) = content_type {
        action.headers_mut().insert("content-type", ct.to_owned());
    }
    let mut post = st.http.post(action.sign(SERVER_SIGN));
    if let Some(ct) = content_type {
        post = post.header("content-type", ct);
    }
    let body = st.send(post).await?;
    let res = CreateMultipartUpload::parse_response(&body)
        .map_err(|e| Error::Internal(anyhow!("unreadable multipart response: {e}")))?;
    let upload_id = res.upload_id().to_owned();
    sqlx::query(
        "INSERT INTO data.blob_uploads (upload_id, project_id, key, size, part_size)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&upload_id)
    .bind(project_id)
    .bind(&req.key)
    .bind(size as i64)
    .bind(part_size as i64)
    .execute(&s.db)
    .await?;
    Ok(Multipart {
        key: req.key,
        upload_id,
        part_size,
        parts: parts as u16,
    })
}

/// The declared size and part size of an upload in progress.
async fn declared(s: &DataState, slug: &str, key: &str, upload_id: &str) -> Result<(u64, u64)> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT u.size, u.part_size FROM data.blob_uploads u
           JOIN core.projects p ON p.id = u.project_id
          WHERE u.upload_id = $1 AND p.slug = $2 AND u.key = $3",
    )
    .bind(upload_id)
    .bind(slug)
    .bind(key)
    .fetch_optional(&s.db)
    .await?;
    let (size, part) = row.ok_or_else(|| {
        Error::not_found("no such upload in progress; start it again with its size")
    })?;
    Ok((size as u64, part as u64))
}

/// Forget an upload in progress (completed or aborted).
async fn forget_upload(s: &DataState, upload_id: &str) {
    if let Err(e) = sqlx::query("DELETE FROM data.blob_uploads WHERE upload_id = $1")
        .bind(upload_id)
        .execute(&s.db)
        .await
    {
        tracing::warn!(error = %e, "forgetting a finished upload failed");
    }
}

pub async fn sign_parts(s: &DataState, slug: &str, req: SignParts) -> Result<SignedParts> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, &req.key)?;
    let (ttl, expires_at) = expiry(req.expires_in, 3600)?;
    if req.part_numbers.is_empty() || req.part_numbers.len() > 1000 {
        return Err(Error::invalid("sign 1-1000 parts at a time"));
    }
    let (size, part_size) = declared(s, slug, &req.key, &req.upload_id).await?;
    let parts = size.div_ceil(part_size);
    if req
        .part_numbers
        .iter()
        .any(|&n| n == 0 || u64::from(n) > parts)
    {
        return Err(Error::invalid(format!("this upload has parts 1-{parts}")));
    }
    Ok(SignedParts {
        parts: req
            .part_numbers
            .iter()
            .map(|&n| {
                // Every part is exactly `part_size` but the last, which is what's left.
                let len = if u64::from(n) < parts {
                    part_size
                } else {
                    size - part_size * (parts - 1)
                };
                let mut action =
                    UploadPart::new(&st.public, Some(&st.creds), &key, n, &req.upload_id);
                action
                    .headers_mut()
                    .insert("content-length", len.to_string());
                SignedPart {
                    part_number: n,
                    url: action.sign(ttl).to_string(),
                }
            })
            .collect(),
        expires_at,
    })
}

/// The parts the store already has, in order (lets a client resume).
async fn stored_parts(st: &Store, key: &str, upload_id: &str) -> Result<Vec<(u16, String, u64)>> {
    let mut out = Vec::new();
    let mut marker: Option<u16> = None;
    loop {
        let mut action = ListParts::new(&st.bucket, Some(&st.creds), key, upload_id);
        if let Some(m) = marker {
            action
                .query_mut()
                .insert("part-number-marker", m.to_string());
        }
        let body = st.send(st.http.get(action.sign(SERVER_SIGN))).await?;
        let res = ListParts::parse_response(&body)
            .map_err(|e| Error::Internal(anyhow!("unreadable parts response: {e}")))?;
        out.extend(res.parts.into_iter().map(|p| (p.number, p.etag, p.size)));
        match res.next_part_number_marker {
            Some(m) if Some(m) != marker => marker = Some(m),
            _ => break,
        }
    }
    out.sort_by_key(|p| p.0);
    Ok(out)
}

pub async fn list_parts(
    s: &DataState,
    slug: &str,
    req: MultipartRef,
) -> Result<Vec<floor::api::UploadedPart>> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, &req.key)?;
    Ok(stored_parts(st, &key, &req.upload_id)
        .await?
        .into_iter()
        .map(|(part_number, etag, _)| floor::api::UploadedPart { part_number, etag })
        .collect())
}

pub async fn complete_multipart(
    s: &DataState,
    slug: &str,
    req: CompleteMultipart,
) -> Result<BlobObject> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, &req.key)?;
    let mut parts: Vec<(u16, String)> = if req.parts.is_empty() {
        stored_parts(st, &key, &req.upload_id)
            .await?
            .into_iter()
            .map(|(n, e, _)| (n, e))
            .collect()
    } else {
        req.parts
            .into_iter()
            .map(|p| (p.part_number, p.etag))
            .collect()
    };
    parts.sort_by_key(|p| p.0);
    // S3 numbers the ETags it is given 1..n, so the parts must be exactly that.
    if parts.is_empty()
        || parts
            .iter()
            .enumerate()
            .any(|(i, p)| usize::from(p.0) != i + 1)
    {
        return Err(Error::invalid(
            "parts must be numbered 1, 2, 3, … with none missing; upload the missing parts first",
        ));
    }
    let action = CompleteMultipartUpload::new(
        &st.bucket,
        Some(&st.creds),
        &key,
        &req.upload_id,
        parts.iter().map(|p| p.1.as_str()),
    );
    let url = action.sign(SERVER_SIGN);
    let (declared_size, _) = declared(s, slug, &req.key, &req.upload_id)
        .await
        .unwrap_or((0, 0));
    st.send(st.http.post(url).body(action.body())).await?;
    {
        // Counted until the next scan (which sees the object), not dropped from the quota when
        // its upload record goes.
        let _reserving = st.reserving.lock().await;
        let project_id = projects::id_for_slug(&s.db, slug).await?;
        reserve(s, project_id, declared_size, OffsetDateTime::now_utc()).await?;
        forget_upload(s, &req.upload_id).await;
    }
    let size = list(s, slug, Some(&req.key), None, Some(1))
        .await?
        .objects
        .into_iter()
        .find(|o| o.key == req.key);
    size.ok_or_else(|| Error::Internal(anyhow!("completed upload is not listed")))
}

pub async fn abort_multipart(s: &DataState, slug: &str, req: MultipartRef) -> Result<()> {
    let st = store(s)?;
    existing_project(s, slug).await?;
    let key = full_key(slug, &req.key)?;
    let url = AbortMultipartUpload::new(&st.bucket, Some(&st.creds), &key, &req.upload_id)
        .sign(SERVER_SIGN);
    st.send(st.http.delete(url)).await?;
    forget_upload(s, &req.upload_id).await;
    Ok(())
}

// --- lifecycle rules -------------------------------------------------------------------------

fn check_rule(r: &BlobRule) -> Result<()> {
    if r.prefix.len() > 200 || r.prefix.starts_with('/') || r.prefix.chars().any(char::is_control) {
        return Err(Error::invalid(format!(
            "rule prefix {:?} must be up to 200 bytes with no leading '/'",
            r.prefix
        )));
    }
    if !(1..=3650).contains(&r.delete_after_days) {
        return Err(Error::invalid("delete_after_days must be 1-3650"));
    }
    Ok(())
}

pub async fn rules(s: &DataState, slug: &str) -> Result<Vec<BlobRule>> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<(String, i32)> = sqlx::query_as(
        "SELECT prefix, delete_after_days FROM data.blob_rules WHERE project_id = $1 ORDER BY prefix",
    )
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(prefix, delete_after_days)| BlobRule {
            prefix,
            delete_after_days,
        })
        .collect())
}

/// Replace the project's rules.
pub async fn set_rules(
    s: &DataState,
    slug: &str,
    rules_in: Vec<BlobRule>,
    actor: &str,
) -> Result<Vec<BlobRule>> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    for r in &rules_in {
        check_rule(r)?;
    }
    let mut prefixes: Vec<&str> = rules_in.iter().map(|r| r.prefix.as_str()).collect();
    prefixes.sort_unstable();
    if prefixes.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::invalid("each prefix may have one rule"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM data.blob_rules WHERE project_id = $1")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    for r in &rules_in {
        sqlx::query(
            "INSERT INTO data.blob_rules (project_id, prefix, delete_after_days, created_by)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(project_id)
        .bind(&r.prefix)
        .bind(r.delete_after_days)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(project = %slug, %actor, rules = rules_in.len(), "blob lifecycle rules set");
    rules(s, slug).await
}

/// Delete objects older than their rule allows; returns how many went.
pub async fn sweep(s: &DataState) -> Result<usize> {
    sweep_at(s, OffsetDateTime::now_utc()).await
}

/// [`sweep`] as if it were `now` (tests move the clock forward).
pub async fn sweep_at(s: &DataState, now: OffsetDateTime) -> Result<usize> {
    let Some(st) = s.blob.as_ref() else {
        return Ok(0);
    };
    let rows: Vec<(String, String, i32)> = sqlx::query_as(
        "SELECT p.slug, r.prefix, r.delete_after_days
         FROM data.blob_rules r JOIN core.projects p ON p.id = r.project_id",
    )
    .fetch_all(&s.db)
    .await?;
    let mut removed = 0;
    for (slug, prefix, days) in rows {
        let cutoff = now - Duration::from_secs(u64::from(days.unsigned_abs()) * 86_400);
        let full = format!("{slug}/{prefix}");
        let mut token: Option<String> = None;
        loop {
            let page = st.list(&full, token.as_deref(), 1000).await?;
            let old: Vec<String> = page
                .contents
                .into_iter()
                .filter(|o| {
                    o.last_modified
                        .as_deref()
                        .and_then(|t| {
                            OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339)
                                .ok()
                        })
                        .is_some_and(|t| t < cutoff)
                })
                .map(|o| o.key)
                .collect();
            removed += old.len();
            if !old.is_empty() {
                st.delete_keys(old).await?;
            }
            match page.next_continuation_token {
                Some(t) => token = Some(t),
                None => break,
            }
        }
    }
    if removed > 0 {
        tracing::info!(objects = removed, "blob lifecycle rules applied");
    }
    Ok(removed)
}

// --- usage -----------------------------------------------------------------------------------

/// Count bytes and objects under every top-level prefix (one pass over the bucket).
pub async fn scan(s: &DataState) -> Result<()> {
    let st = store(s)?;
    let started = OffsetDateTime::now_utc();
    let mut by_prefix: HashMap<String, (u64, u64)> = HashMap::new();
    let mut token: Option<String> = None;
    loop {
        let page = st.list("", token.as_deref(), 1000).await?;
        for o in page.contents {
            let top = o.key.split('/').next().unwrap_or("").to_owned();
            let e = by_prefix.entry(top).or_default();
            e.0 += o.size.unwrap_or(0);
            e.1 += 1;
        }
        match page.next_continuation_token {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    *st.usage.write().expect("usage lock") = Usage {
        scanned_at: Some(OffsetDateTime::now_utc()),
        by_prefix,
    };
    // This scan counted whatever went up through URLs that expired before it began.
    sqlx::query("DELETE FROM data.blob_reservations WHERE expires_at < $1")
        .bind(started)
        .execute(&s.db)
        .await?;
    // Uploads never finished: abort them in the store (their parts take room, unlisted), then
    // forget them.
    let stale: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT u.upload_id, p.slug, u.key FROM data.blob_uploads u
           JOIN core.projects p ON p.id = u.project_id
          WHERE u.created_at < now() - make_interval(days => $1)",
    )
    .bind(UPLOAD_DAYS as i32)
    .fetch_all(&s.db)
    .await?;
    for (upload_id, slug, key) in stale {
        let url = AbortMultipartUpload::new(
            &st.bucket,
            Some(&st.creds),
            &format!("{slug}/{key}"),
            &upload_id,
        )
        .sign(SERVER_SIGN);
        match st.send(st.http.delete(url)).await {
            Ok(_) | Err(Error::NotFound(_)) => forget_upload(s, &upload_id).await,
            Err(e) => {
                tracing::warn!(error = %e, %slug, %key, "aborting an unfinished upload failed")
            }
        }
    }
    Ok(())
}

pub async fn store_info(s: &DataState) -> Result<BlobStore> {
    let slugs: Vec<String> = sqlx::query_scalar("SELECT slug FROM core.projects ORDER BY slug")
        .fetch_all(&s.db)
        .await?;
    let rule_rows: Vec<(String, String, i32)> = sqlx::query_as(
        "SELECT p.slug, r.prefix, r.delete_after_days
         FROM data.blob_rules r JOIN core.projects p ON p.id = r.project_id ORDER BY r.prefix",
    )
    .fetch_all(&s.db)
    .await?;
    let Some(st) = s.blob.as_ref() else {
        return Ok(BlobStore {
            configured: false,
            provider: String::new(),
            bucket: String::new(),
            endpoint: String::new(),
            reachable: false,
            error: None,
            total_bytes: None,
            total_objects: None,
            scanned_at: None,
            backed_up_at: None,
            prefixes: vec![],
        });
    };
    let head = HeadBucket::new(&st.bucket, Some(&st.creds)).sign(SERVER_SIGN);
    let (reachable, error) = match st.http.head(head).send().await {
        Ok(r) if r.status().is_success() => (true, None),
        Ok(r) => (
            false,
            Some(format!("the store answered {} for the bucket", r.status())),
        ),
        // Without the URL: it is a presigned one, with the access key id and a signature in it.
        Err(e) => (
            false,
            Some(format!("{:#}", anyhow::Error::from(e.without_url()))),
        ),
    };
    let usage = st.usage.read().expect("usage lock").clone();
    let scanned = usage.scanned_at.is_some();
    let mut prefixes: Vec<BlobPrefix> = slugs
        .into_iter()
        .map(|slug| {
            let u = usage.by_prefix.get(&slug).copied();
            BlobPrefix {
                rules: rule_rows
                    .iter()
                    .filter(|r| r.0 == slug)
                    .map(|r| BlobRule {
                        prefix: r.1.clone(),
                        delete_after_days: r.2,
                    })
                    .collect(),
                bytes: scanned.then(|| u.map_or(0, |u| u.0)),
                objects: scanned.then(|| u.map_or(0, |u| u.1)),
                project: slug,
            }
        })
        .collect();
    prefixes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.project.cmp(&b.project)));
    Ok(BlobStore {
        configured: true,
        provider: st.provider.clone(),
        bucket: st.bucket.name().to_owned(),
        endpoint: st.public.base_url().to_string(),
        reachable,
        error,
        total_bytes: scanned.then(|| usage.by_prefix.values().map(|u| u.0).sum()),
        total_objects: scanned.then(|| usage.by_prefix.values().map(|u| u.1).sum()),
        scanned_at: usage.scanned_at,
        backed_up_at: crate::files_backup::complete_at(s).await?,
        prefixes,
    })
}

/// Count usage every 15 minutes and apply lifecycle rules every hour.
/// An object Floor read for itself (a deployed site's file).
pub struct Object {
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub etag: Option<String>,
}

/// Write an object through floord: for Floor's own files (deployed sites), not product uploads,
/// which go straight to the store with signed URLs.
pub async fn put_bytes(
    s: &DataState,
    slug: &str,
    key: &str,
    body: Vec<u8>,
    content_type: &str,
) -> Result<()> {
    let st = store(s)?;
    let key = full_key(slug, key)?;
    let url = PutObject::new(&st.bucket, Some(&st.creds), &key).sign(SERVER_SIGN);
    st.send(
        st.http
            .put(url)
            .header("content-type", content_type)
            .body(body),
    )
    .await?;
    Ok(())
}

/// An object's ETag, or `None` when it doesn't exist.
pub async fn etag(s: &DataState, slug: &str, key: &str) -> Result<Option<String>> {
    let st = store(s)?;
    let key = full_key(slug, key)?;
    let url = HeadObject::new(&st.bucket, Some(&st.creds), &key).sign(SERVER_SIGN);
    let res = st.http.head(url).send().await.map_err(|e| {
        Error::Internal(anyhow::Error::from(e).context("reading from blob storage"))
    })?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(Error::Internal(anyhow!(
            "blob storage answered {}",
            res.status()
        )));
    }
    Ok(res
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned))
}

/// Read an object through floord; `None` when it doesn't exist.
pub async fn get_bytes(s: &DataState, slug: &str, key: &str) -> Result<Option<Object>> {
    let st = store(s)?;
    let key = full_key(slug, key)?;
    let url = GetObject::new(&st.bucket, Some(&st.creds), &key).sign(SERVER_SIGN);
    let res = st.http.get(url).send().await.map_err(|e| {
        Error::Internal(anyhow::Error::from(e).context("reading from blob storage"))
    })?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(Error::Internal(anyhow!(
            "blob storage answered {}",
            res.status()
        )));
    }
    let header = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (content_type, etag) = (header("content-type"), header("etag"));
    let body = res
        .bytes()
        .await
        .map_err(|e| Error::Internal(anyhow::Error::from(e).context("reading from blob storage")))?
        .to_vec();
    Ok(Some(Object {
        body,
        content_type,
        etag,
    }))
}

/// The largest object a backend reads or writes through floord (`cx.blob_get`, `cx.blob_put`):
/// it travels in one link frame. Bigger files go through signed URLs.
pub const MAX_SMALL_BYTES: usize = 3 << 20;

/// What a HEAD of an object tells.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ObjectInfo {
    pub size: u64,
    pub content_type: Option<String>,
    pub etag: Option<String>,
}

/// An object's size, type and ETag, or `None` when it doesn't exist.
pub async fn head(s: &DataState, slug: &str, key: &str) -> Result<Option<ObjectInfo>> {
    let st = store(s)?;
    let key = full_key(slug, key)?;
    let url = HeadObject::new(&st.bucket, Some(&st.creds), &key).sign(SERVER_SIGN);
    let res = st.http.head(url).send().await.map_err(|e| {
        Error::Internal(anyhow::Error::from(e).context("reading from blob storage"))
    })?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(Error::Internal(anyhow!(
            "blob storage answered {}",
            res.status()
        )));
    }
    let header = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    Ok(Some(ObjectInfo {
        size: header("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        content_type: header("content-type"),
        etag: header("etag"),
    }))
}

/// A backend reading a small object (a signature, a config file): refused past
/// [`MAX_SMALL_BYTES`] before the body is fetched.
pub async fn get_small(s: &DataState, slug: &str, key: &str) -> Result<Option<Object>> {
    let Some(info) = head(s, slug, key).await? else {
        return Ok(None);
    };
    if info.size > MAX_SMALL_BYTES as u64 {
        return Err(Error::invalid(format!(
            "{key} is {} bytes; read objects over {} MiB with a download URL",
            info.size,
            MAX_SMALL_BYTES >> 20
        )));
    }
    let obj = get_bytes(s, slug, key).await?;
    if obj.as_ref().is_some_and(|o| o.body.len() > MAX_SMALL_BYTES) {
        return Err(Error::invalid(format!(
            "{key} grew past {} MiB while it was read; use a download URL",
            MAX_SMALL_BYTES >> 20
        )));
    }
    Ok(obj)
}

/// A backend writing a small object: checked against the project's quota like an upload URL.
pub async fn put_small(
    s: &DataState,
    slug: &str,
    key: &str,
    body: Vec<u8>,
    content_type: Option<&str>,
) -> Result<()> {
    if body.len() > MAX_SMALL_BYTES {
        return Err(Error::invalid(format!(
            "write objects over {} MiB with an upload URL",
            MAX_SMALL_BYTES >> 20
        )));
    }
    let content_type = content_type
        .filter(|c| !c.is_empty())
        .unwrap_or("application/octet-stream");
    if content_type.len() > 200 || content_type.chars().any(char::is_control) {
        return Err(Error::invalid("that isn't a content type"));
    }
    let st = store(s)?;
    full_key(slug, key)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    {
        let _reserving = st.reserving.lock().await;
        check_quota(s, st, slug, project_id, body.len() as u64).await?;
        // Counted until the next scan sees the object itself.
        reserve(
            s,
            project_id,
            body.len() as u64,
            OffsetDateTime::now_utc() + Duration::from_secs(900),
        )
        .await?;
    }
    put_bytes(s, slug, key, body, content_type).await
}

/// Stream a large object (map data, gigabytes) to a local file, calling `progress` with the
/// bytes so far. No overall timeout, only one between reads. Returns the size.
pub async fn download_to_file(
    s: &DataState,
    slug: &str,
    key: &str,
    path: &std::path::Path,
    progress: impl Fn(u64, Option<u64>),
) -> Result<u64> {
    use tokio::io::AsyncWriteExt;
    let st = store(s)?;
    let key = full_key(slug, key)?;
    let url = GetObject::new(&st.bucket, Some(&st.creds), &key).sign(Duration::from_secs(3600));
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| Error::Internal(e.into()))?;
    let mut res = client.get(url).send().await.map_err(|e| {
        Error::Internal(anyhow::Error::from(e).context("reading from blob storage"))
    })?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(Error::not_found(format!("no object {key}")));
    }
    if !res.status().is_success() {
        return Err(Error::Internal(anyhow!(
            "blob storage answered {}",
            res.status()
        )));
    }
    let total = res.content_length();
    let mut file = tokio::fs::File::create(path)
        .await
        .with_context(|| format!("creating {}", path.display()))?;
    let mut n: u64 = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|e| Error::Internal(anyhow::Error::from(e).context("reading from blob storage")))?
    {
        file.write_all(&chunk)
            .await
            .with_context(|| format!("writing {}", path.display()))?;
        n += chunk.len() as u64;
        progress(n, total);
    }
    file.flush().await.context("writing the download")?;
    Ok(n)
}

/// Delete every object under `prefix` (relative to the project). Returns how many.
pub async fn delete_prefix(s: &DataState, slug: &str, prefix: &str) -> Result<usize> {
    let st = store(s)?;
    delete_under(st, &full_key(slug, prefix)?).await
}

/// Delete every object whose key starts with `prefix`. Returns how many.
async fn delete_under(st: &Store, prefix: &str) -> Result<usize> {
    let mut token: Option<String> = None;
    let mut n = 0;
    loop {
        let page = st.list(prefix, token.as_deref(), 1000).await?;
        let keys: Vec<String> = page.contents.iter().map(|o| o.key.clone()).collect();
        n += keys.len();
        if !keys.is_empty() {
            st.delete_keys(keys).await?;
        }
        match page.next_continuation_token {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    Ok(n)
}

/// A deleted project: abort its unfinished `uploads` (id, key), whose parts take room without
/// being listed, and delete every file it had. Returns how many files went.
pub async fn forget_project(
    s: &DataState,
    slug: &str,
    uploads: &[(String, String)],
) -> Result<usize> {
    let Some(st) = s.blob.as_ref() else {
        return Ok(0);
    };
    // With an empty one this would be the whole bucket.
    floor_core::validate::slug(slug)?;
    for (upload_id, key) in uploads {
        let key = format!("{slug}/{key}");
        let url = AbortMultipartUpload::new(&st.bucket, Some(&st.creds), &key, upload_id)
            .sign(SERVER_SIGN);
        match st.send(st.http.delete(url)).await {
            Ok(_) | Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let n = delete_under(st, &format!("{slug}/")).await?;
    let mut usage = st.usage.write().expect("usage lock");
    usage.by_prefix.remove(slug);
    Ok(n)
}

pub fn spawn_workers(s: DataState) {
    if s.blob.is_none() {
        return;
    }
    let scanner = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SCAN_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&scanner.db, "blob.usage", "every 15 min", async {
                scan(&scanner).await?;
                Ok(None)
            })
            .await;
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "blob.lifecycle", "hourly", async {
                let n = sweep(&s).await?;
                Ok((n > 0).then(|| format!("{n} old files deleted")))
            })
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::check_key;

    #[test]
    fn keys() {
        for ok in ["photos/2026/11/a.jpg", "firmware/sl-gw-3.0.11.bin", "a"] {
            assert!(check_key(ok).is_ok(), "{ok}");
        }
        for bad in ["", "/abs", "a/../b", "./x", "a\nb", &"k".repeat(901)] {
            assert!(check_key(bad).is_err(), "{bad:?}");
        }
    }
}
