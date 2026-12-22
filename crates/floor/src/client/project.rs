use crate::api::{
    BlobPage, ChatRequest, ChatResponse, Claim, ClaimedJob, Command, CreateLease, DeviceConfig,
    DownloadUrlRequest, Enqueue, Enqueued, FailJob, Job, KvKey, KvPage, Lease, Message,
    MessageDetail, OcrResult, PatchConfig, PushToken, RegisterPushToken, SendCommand, SendMessage,
    SignedUrl, UploadUrlRequest, ViewerLease,
};
use futures_util::Stream;
use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::client::error::{Error, Result};
use crate::client::realtime::{self, RealtimeMessage};
use crate::client::transport::{Client, key_path, query, seg};

/// Presigned uploads and downloads go straight to the store and may be large.
const TRANSFER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3600);

/// One project's (product's) APIs: `client.project("sl")`.
#[derive(Clone)]
pub struct Project {
    client: Client,
    slug: String,
}

impl Project {
    pub(crate) fn new(client: Client, slug: &str) -> Self {
        Self {
            client,
            slug: slug.to_owned(),
        }
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    fn path(&self, rest: &str) -> String {
        format!("/v1/projects/{}{rest}", seg(&self.slug))
    }

    /// Durable key-value storage.
    pub fn kv(&self) -> Kv<'_> {
        Kv(self)
    }
    /// Files in blob storage, through presigned URLs.
    pub fn blobs(&self) -> Blobs<'_> {
        Blobs(self)
    }
    /// Job queues, and a worker's claim / complete / fail.
    pub fn jobs(&self) -> Jobs<'_> {
        Jobs(self)
    }
    /// Publish and listen on realtime channels.
    pub fn realtime(&self) -> Realtime<'_> {
        Realtime(self)
    }
    /// Email, SMS and push messages; push tokens.
    pub fn messages(&self) -> Messages<'_> {
        Messages(self)
    }
    /// Devices' desired config and commands.
    pub fn devices(&self) -> Devices<'_> {
        Devices(self)
    }
    /// Hosted models and OCR.
    pub fn ai(&self) -> Ai<'_> {
        Ai(self)
    }
    /// Camera viewer leases and snapshots.
    pub fn media(&self) -> Media<'_> {
        Media(self)
    }
}

// --- KV --------------------------------------------------------------------------------------

pub struct Kv<'a>(&'a Project);

/// A value read from KV.
#[derive(Debug, Clone)]
pub struct KvValue {
    pub bytes: Vec<u8>,
    pub content_type: String,
    /// When the key expires (RFC 3339), if it has a TTL.
    pub expires_at: Option<String>,
}

impl KvValue {
    pub fn text(&self) -> std::result::Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.bytes)
    }
    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.bytes).map_err(|e| Error::Decode(e.to_string()))
    }
}

impl Kv<'_> {
    fn key(&self, key: &str) -> Result<String> {
        Ok(self.0.path(&format!("/kv/{}", key_path(key)?)))
    }

    /// The value, or `None` when the key doesn't exist (or expired).
    pub async fn get(&self, key: &str) -> Result<Option<KvValue>> {
        match self
            .0
            .client
            .bytes(Method::GET, &self.key(key)?, None)
            .await
        {
            Ok((bytes, ct, headers)) => Ok(Some(KvValue {
                bytes,
                content_type: ct.unwrap_or_else(|| "application/octet-stream".into()),
                expires_at: headers
                    .get("x-floor-expires-at")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned),
            })),
            // Only a missing key; an unknown project (`not_found`) is an error.
            Err(e) if e.code() == Some("no_such_key") => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.get(key).await?.map(|v| v.json()).transpose()
    }

    /// Store bytes with their content type; `ttl_secs` makes the key expire.
    pub async fn put(
        &self,
        key: &str,
        value: Vec<u8>,
        content_type: &str,
        ttl_secs: Option<u64>,
    ) -> Result<KvKey> {
        let path = format!(
            "{}{}",
            self.key(key)?,
            query(&[("ttl", ttl_secs.map(|t| t.to_string()))])
        );
        let req = self
            .0
            .client
            .request(Method::PUT, &path)
            .await?
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(value);
        self.0.client.json(req).await
    }

    pub async fn put_text(&self, key: &str, value: &str, ttl_secs: Option<u64>) -> Result<KvKey> {
        self.put(
            key,
            value.as_bytes().to_vec(),
            "text/plain; charset=utf-8",
            ttl_secs,
        )
        .await
    }

    pub async fn put_json<T: Serialize + ?Sized>(
        &self,
        key: &str,
        value: &T,
        ttl_secs: Option<u64>,
    ) -> Result<KvKey> {
        let body = serde_json::to_vec(value).map_err(|e| Error::Invalid(e.to_string()))?;
        self.put(key, body, "application/json", ttl_secs).await
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        self.0
            .client
            .no_content::<()>(Method::DELETE, &self.key(key)?, None)
            .await
    }

    /// One page of keys; pass the page's `next` as `after` for the next one.
    pub async fn list(
        &self,
        prefix: Option<&str>,
        after: Option<&str>,
        limit: Option<u32>,
    ) -> Result<KvPage> {
        let q = query(&[
            ("prefix", prefix.map(str::to_owned)),
            ("after", after.map(str::to_owned)),
            ("limit", limit.map(|l| l.to_string())),
        ]);
        self.0.client.get(&self.0.path(&format!("/kv{q}"))).await
    }

    /// Every key under `prefix`, following pages.
    pub async fn all_keys(&self, prefix: Option<&str>) -> Result<Vec<KvKey>> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = self.list(prefix, after.as_deref(), Some(1000)).await?;
            out.extend(page.keys);
            match page.next {
                Some(n) => after = Some(n),
                None => return Ok(out),
            }
        }
    }
}

// --- Blob storage ----------------------------------------------------------------------------

pub struct Blobs<'a>(&'a Project);

impl Blobs<'_> {
    pub async fn list(&self, prefix: Option<&str>, after: Option<&str>) -> Result<BlobPage> {
        let q = query(&[
            ("prefix", prefix.map(str::to_owned)),
            ("after", after.map(str::to_owned)),
        ]);
        self.0.client.get(&self.0.path(&format!("/blobs{q}"))).await
    }

    /// A presigned PUT (hand it to a browser, or use [`upload`](Self::upload)).
    pub async fn upload_url(&self, req: &UploadUrlRequest) -> Result<SignedUrl> {
        self.0
            .client
            .call(Method::POST, &self.0.path("/blobs/upload-url"), req)
            .await
    }

    pub async fn download_url(&self, req: &DownloadUrlRequest) -> Result<SignedUrl> {
        self.0
            .client
            .call(Method::POST, &self.0.path("/blobs/download-url"), req)
            .await
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        let path = self.0.path(&format!("/blobs/objects/{}", key_path(key)?));
        self.0
            .client
            .no_content::<()>(Method::DELETE, &path, None)
            .await
    }

    /// Upload in one request through a presigned URL.
    pub async fn upload(&self, key: &str, body: Vec<u8>, content_type: Option<&str>) -> Result<()> {
        let signed = self
            .upload_url(&UploadUrlRequest {
                key: key.to_owned(),
                size: Some(body.len() as u64),
                content_type: content_type.map(str::to_owned),
                expires_in: None,
            })
            .await?;
        // Large files take longer than the API's 60 s request timeout.
        let mut req = self
            .0
            .client
            .http()
            .put(&signed.url)
            .timeout(TRANSFER_TIMEOUT)
            .body(body);
        for (k, v) in &signed.headers {
            req = req.header(k, v);
        }
        let res = req.send().await.map_err(|source| Error::Unreachable {
            url: "blob storage".into(),
            source,
        })?;
        if !res.status().is_success() {
            return Err(Error::Api {
                status: res.status(),
                code: "store_refused".into(),
                message: res.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// The object's bytes, or `None` when there's no such key.
    pub async fn download(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let signed = self
            .download_url(&DownloadUrlRequest {
                key: key.to_owned(),
                expires_in: None,
                filename: None,
            })
            .await?;
        let res = self
            .0
            .client
            .http()
            .get(&signed.url)
            .timeout(TRANSFER_TIMEOUT)
            .send()
            .await
            .map_err(|source| Error::Unreachable {
                url: "blob storage".into(),
                source,
            })?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !res.status().is_success() {
            return Err(Error::Api {
                status: res.status(),
                code: "store_refused".into(),
                message: res.text().await.unwrap_or_default(),
            });
        }
        let b = res.bytes().await.map_err(|source| Error::Unreachable {
            url: "blob storage".into(),
            source,
        })?;
        Ok(Some(b.to_vec()))
    }
}

// --- Jobs ------------------------------------------------------------------------------------

pub struct Jobs<'a>(&'a Project);

impl Jobs<'_> {
    pub async fn enqueue(&self, queue: &str, job: &Enqueue) -> Result<Enqueued> {
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path(&format!("/queues/{}/jobs", seg(queue))),
                job,
            )
            .await
    }

    pub async fn get(&self, id: uuid::Uuid) -> Result<Job> {
        self.0
            .client
            .get(&self.0.path(&format!("/jobs/{id}")))
            .await
    }

    /// Up to `claim.limit` jobs, waiting up to `claim.wait_secs` when the queue is empty.
    pub async fn claim(&self, queue: &str, claim: &Claim) -> Result<Vec<ClaimedJob>> {
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path(&format!("/queues/{}/claim", seg(queue))),
                claim,
            )
            .await
    }

    pub async fn complete(&self, job: &ClaimedJob) -> Result<Job> {
        let body = Lease {
            lease_token: job.lease_token,
            lease_secs: None,
        };
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path(&format!("/jobs/{}/complete", job.id)),
                &body,
            )
            .await
    }

    pub async fn fail(
        &self,
        job: &ClaimedJob,
        error: &str,
        retry_in_secs: Option<u64>,
    ) -> Result<Job> {
        let body = FailJob {
            lease_token: job.lease_token,
            error: error.to_owned(),
            retry_in_secs,
        };
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path(&format!("/jobs/{}/fail", job.id)),
                &body,
            )
            .await
    }

    pub async fn extend(&self, job: &ClaimedJob, lease_secs: u32) -> Result<Job> {
        let body = Lease {
            lease_token: job.lease_token,
            lease_secs: Some(lease_secs),
        };
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path(&format!("/jobs/{}/extend", job.id)),
                &body,
            )
            .await
    }
}

// --- Realtime --------------------------------------------------------------------------------

pub struct Realtime<'a>(&'a Project);

impl Realtime<'_> {
    /// Publish on `app:<name>`, to everyone allowed on the channel.
    pub async fn publish<T: Serialize + ?Sized>(
        &self,
        channel: &str,
        data: &T,
    ) -> Result<serde_json::Value> {
        self.send(channel, None, data).await
    }

    /// Publish on `app:<name>` to one organization (its id or slug): only its members hear it.
    pub async fn publish_in<T: Serialize + ?Sized>(
        &self,
        channel: &str,
        org: &str,
        data: &T,
    ) -> Result<serde_json::Value> {
        self.send(channel, Some(org), data).await
    }

    async fn send<T: Serialize + ?Sized>(
        &self,
        channel: &str,
        org: Option<&str>,
        data: &T,
    ) -> Result<serde_json::Value> {
        #[derive(Serialize)]
        struct Body<'a, T: ?Sized> {
            channel: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            org: Option<&'a str>,
            data: &'a T,
        }
        self.0
            .client
            .call(
                Method::POST,
                &self.0.path("/realtime/publish"),
                &Body { channel, org, data },
            )
            .await
    }

    /// Listen on `channels` (`devices`, `app:<name>`, `mqtt:<filter>`). The stream ends when
    /// the connection does (Floor restarted, or the token stopped working): subscribe again.
    pub async fn subscribe(
        &self,
        channels: &[&str],
    ) -> Result<impl Stream<Item = Result<RealtimeMessage>> + use<>> {
        let q = query(&[("channels", Some(channels.join(",")))]);
        let res = self
            .0
            .client
            .stream(&self.0.path(&format!("/realtime/sse{q}")))
            .await?;
        Ok(realtime::messages(Box::pin(res.bytes_stream())))
    }
}

// --- Messages --------------------------------------------------------------------------------

pub struct Messages<'a>(&'a Project);

impl Messages<'_> {
    /// Queue a message; Floor sends it and retries. The answer is the logged message.
    pub async fn send(&self, m: &SendMessage) -> Result<Message> {
        self.0
            .client
            .call(Method::POST, &self.0.path("/messages"), m)
            .await
    }

    /// The message with its text, provider reference and push deliveries.
    pub async fn get(&self, id: uuid::Uuid) -> Result<MessageDetail> {
        self.0
            .client
            .get(&self.0.path(&format!("/messages/{id}")))
            .await
    }

    pub async fn list(&self, status: Option<&str>, limit: Option<u32>) -> Result<Vec<Message>> {
        let q = query(&[
            ("status", status.map(str::to_owned)),
            ("limit", limit.map(|l| l.to_string())),
        ]);
        self.0
            .client
            .get(&self.0.path(&format!("/messages{q}")))
            .await
    }

    /// Register an app's Expo push token for a user (`to: "user:<user>"` reaches it).
    pub async fn register_push_token(&self, t: &RegisterPushToken) -> Result<PushToken> {
        self.0
            .client
            .call(Method::PUT, &self.0.path("/push/tokens"), t)
            .await
    }

    pub async fn unregister_push_token(&self, token: &str) -> Result<()> {
        let path = self.0.path(&format!("/push/tokens/{}", seg(token)));
        self.0
            .client
            .no_content::<()>(Method::DELETE, &path, None)
            .await
    }
}

// --- Devices ---------------------------------------------------------------------------------

pub struct Devices<'a>(&'a Project);

impl Devices<'_> {
    pub async fn config(&self, hardware_id: &str) -> Result<DeviceConfig> {
        self.0
            .client
            .get(
                &self
                    .0
                    .path(&format!("/devices/{}/config", seg(hardware_id))),
            )
            .await
    }

    pub async fn patch_config(
        &self,
        hardware_id: &str,
        patch: &PatchConfig,
    ) -> Result<DeviceConfig> {
        self.0
            .client
            .call(
                Method::PATCH,
                &self
                    .0
                    .path(&format!("/devices/{}/config", seg(hardware_id))),
                patch,
            )
            .await
    }

    pub async fn send_command(&self, hardware_id: &str, cmd: &SendCommand) -> Result<Command> {
        self.0
            .client
            .call(
                Method::POST,
                &self
                    .0
                    .path(&format!("/devices/{}/commands", seg(hardware_id))),
                cmd,
            )
            .await
    }

    pub async fn commands(&self, hardware_id: &str) -> Result<Vec<Command>> {
        self.0
            .client
            .get(
                &self
                    .0
                    .path(&format!("/devices/{}/commands", seg(hardware_id))),
            )
            .await
    }
}

// --- AI --------------------------------------------------------------------------------------

pub struct Ai<'a>(&'a Project);

impl Ai<'_> {
    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse> {
        self.0
            .client
            .call(Method::POST, &self.0.path("/ai/chat"), req)
            .await
    }

    /// Read the text in an image (PNG, JPEG, WebP or BMP, up to 16 MB).
    pub async fn ocr(&self, image: Vec<u8>) -> Result<OcrResult> {
        let req = self
            .0
            .client
            .request(Method::POST, &self.0.path("/ai/ocr"))
            .await?
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(image);
        self.0.client.json(req).await
    }
}

// --- Media -----------------------------------------------------------------------------------

pub struct Media<'a>(&'a Project);

impl Media<'_> {
    pub async fn lease(&self, req: &CreateLease) -> Result<ViewerLease> {
        self.0
            .client
            .call(Method::POST, &self.0.path("/media/leases"), req)
            .await
    }

    pub async fn renew(&self, id: uuid::Uuid) -> Result<ViewerLease> {
        self.0
            .client
            .post_empty(&self.0.path(&format!("/media/leases/{id}/renew")))
            .await
    }

    pub async fn end(&self, id: uuid::Uuid) -> Result<()> {
        self.0
            .client
            .no_content::<()>(
                Method::DELETE,
                &self.0.path(&format!("/media/leases/{id}")),
                None,
            )
            .await
    }

    /// A JPEG of the camera now.
    pub async fn snapshot(&self, camera: &str) -> Result<Vec<u8>> {
        let path = self
            .0
            .path(&format!("/media/cameras/{}/snapshot", seg(camera)));
        Ok(self.0.client.bytes(Method::GET, &path, None).await?.0)
    }
}
