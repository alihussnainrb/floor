//! `Cx`: what a handler reaches Floor and its database through.

use std::sync::Arc;
use std::time::Duration;

use crate::link::{AuditEntry, Call, RealtimeMessage, Reply, User};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::PgPool;

use crate::handler::BoxFuture;
use crate::{Channel, Error, Permissions, Result};

/// floord, as a backend reaches it: the Floor link in production, a fake in tests.
pub trait FloorApi: Send + Sync + 'static {
    fn call(&self, call: Call) -> BoxFuture<Result<Reply, String>>;

    /// The project's realtime messages on `channels` (with `org`, only that organization's and
    /// unscoped ones), until the receiver is dropped. Over the link, a subscription survives
    /// the link being made again: its reader gets `_resubscribed` when that happened (messages
    /// in between are missed) and `_lagged` when it fell behind.
    fn subscribe(
        &self,
        _channels: Vec<String>,
        _org: Option<String>,
    ) -> BoxFuture<Result<tokio::sync::mpsc::Receiver<RealtimeMessage>, String>> {
        Box::pin(async { Err("realtime subscriptions need Floor's link".to_owned()) })
    }
}

/// What one request (or trigger) carries besides its caller: its id, and what hooks put
/// there for the handler ([`Cx::set`], [`Cx::get`]).
#[derive(Default)]
pub(crate) struct Scope {
    pub request_id: String,
    pub ext: std::sync::Mutex<http::Extensions>,
}

pub(crate) struct Shared {
    pub project: String,
    pub db: Option<PgPool>,
    pub floor: Arc<dyn FloorApi>,
    pub permissions: Permissions,
}

/// The handle every handler gets first. Cheap to clone.
#[derive(Clone)]
pub struct Cx {
    pub(crate) shared: Arc<Shared>,
    pub(crate) user: Option<Arc<User>>,
    pub(crate) scope: Arc<Scope>,
}

/// An object read with [`Cx::blob_get`].
#[derive(Debug, Clone)]
pub struct Blob {
    pub body: bytes::Bytes,
    pub content_type: Option<String>,
    pub etag: Option<String>,
}

/// An object's size, type and ETag ([`Cx::blob_head`]).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct BlobInfo {
    pub size: u64,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
}

/// One hit's decision from [`Cx::rate_limit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub struct RateLimit {
    pub allowed: bool,
    /// Hits still allowed in the window after this one.
    pub remaining: u64,
    /// When denied, how long until it would be allowed.
    #[serde(rename = "retry_after_ms", with = "millis")]
    pub retry_after: Duration,
    pub limit: u64,
}

mod millis {
    use std::time::Duration;

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        let ms = <u64 as serde::Deserialize>::deserialize(d)?;
        Ok(Duration::from_millis(ms))
    }
}

impl RateLimit {
    /// 429 with `Retry-After` when denied.
    pub fn check(self) -> Result<()> {
        if self.allowed {
            Ok(())
        } else {
            Err(Error::TooManyRequests {
                retry_after_secs: self.retry_after.as_millis().div_ceil(1000).max(1) as u64,
            })
        }
    }
}

/// A held lock ([`Cx::lock`]). Its fencing token grows with every acquisition of the name: pass
/// it to what the lock guards and refuse older ones, so a holder that paused past its TTL
/// can't clobber its successor. Let go with [`Lock::release`]; dropped without that, it's let
/// go in the background (and floord lets go of every lock of a backend whose link closes).
pub struct Lock {
    cx: Cx,
    name: String,
    token: i64,
    released: bool,
}

impl Lock {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn token(&self) -> i64 {
        self.token
    }

    /// Keeps holding it for `ttl` from now; `false` when it was lost (it ran out and someone
    /// else took it): stop what it guards.
    pub async fn renew(&self, ttl: Duration) -> Result<bool> {
        match self
            .cx
            .call(Call::LockRenew {
                name: self.name.clone(),
                token: self.token,
                ttl_ms: ttl.as_millis() as u64,
            })
            .await?
        {
            Reply::Flag(b) => Ok(b),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    /// Lets go now; `false` when it wasn't held anymore.
    pub async fn release(mut self) -> Result<bool> {
        self.released = true;
        match self
            .cx
            .call(Call::Unlock {
                name: self.name.clone(),
                token: self.token,
            })
            .await?
        {
            Reply::Flag(b) => Ok(b),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let (cx, name, token) = (self.cx.clone(), std::mem::take(&mut self.name), self.token);
            rt.spawn(async move {
                let _ = cx.call(Call::Unlock { name, token }).await;
            });
        }
    }
}

/// A realtime subscription ([`Cx::subscribe`]); ends when dropped.
pub struct Subscription {
    rx: tokio::sync::mpsc::Receiver<RealtimeMessage>,
}

impl Subscription {
    /// The next message; `None` once it ended. `channel` is `_lagged` (`{"missed": n}`) when
    /// this reader fell behind, `_resubscribed` after the link to Floor was made again
    /// (messages in between were missed: reload what you show).
    pub async fn next(&mut self) -> Option<RealtimeMessage> {
        self.rx.recv().await
    }
}

/// An entry for the project's audit log ([`Cx::audit`]).
#[derive(Debug, Clone, Default)]
pub struct Audit {
    action: String,
    target: Option<String>,
    details: Option<serde_json::Value>,
}

impl Audit {
    /// `gate.opened`, `device.moved`, …
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            ..Self::default()
        }
    }

    /// What it acted on: a lane, a device's hardware id.
    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Anything else worth keeping (at most 8 KiB as JSON).
    pub fn details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
}

impl Cx {
    /// The project's database, as its own role. Panics when the backend has no `DATABASE_URL`.
    pub fn db(&self) -> &PgPool {
        self.shared
            .db
            .as_ref()
            .expect("this backend has no database (set DATABASE_URL)")
    }

    /// The project's slug (`sac`, or `sac-staging` in an environment).
    pub fn project(&self) -> &str {
        &self.shared.project
    }

    /// Who's calling: a signed-in user or a service client. 401 when nobody is.
    pub fn user(&self) -> Result<&User> {
        self.user
            .as_deref()
            .ok_or_else(|| Error::Unauthorized("sign in first".into()))
    }

    /// The calling device's hardware id, on a `device` route. 403 for anyone else.
    pub fn device(&self) -> Result<&str> {
        self.user()?
            .device
            .as_deref()
            .ok_or_else(|| Error::forbidden("only a device may call this"))
    }

    /// The caller's organization's slug: with Auth organizations on, the one active in their
    /// session. 403 when they're not in one.
    pub fn org(&self) -> Result<&str> {
        self.user()?
            .org
            .as_deref()
            .ok_or_else(|| Error::forbidden("you aren't in an organization"))
    }

    /// The id of the organization active in the caller's session (Auth organizations). 403
    /// when none is.
    pub fn org_id(&self) -> Result<&str> {
        self.user()?
            .org_id
            .as_deref()
            .ok_or_else(|| Error::forbidden("choose an organization first"))
    }

    /// The caller's role in their active organization, if one is active.
    pub fn org_role(&self) -> Option<&str> {
        self.user.as_deref().and_then(|u| u.org_role.as_deref())
    }

    /// What the caller's role allows in their active organization (`feature:action`, and
    /// Floor's `sys:…`); empty when none is active.
    pub fn org_permissions(&self) -> &[String] {
        self.user
            .as_deref()
            .map_or(&[][..], |u| u.org_permissions.as_slice())
    }

    /// Whether the caller may `resource:action`: their project roles allow it (the backend's
    /// permissions), or their role in their active organization does.
    pub fn can(&self, perm: &str) -> bool {
        self.user.as_deref().is_some_and(|u| {
            self.shared.permissions.allows(&u.roles, perm)
                || u.org_permissions.iter().any(|p| p == perm)
        })
    }

    /// 403 unless the caller may `resource:action` (see [`Cx::can`]).
    pub fn require(&self, perm: &str) -> Result<()> {
        if self.can(perm) {
            Ok(())
        } else {
            Err(Error::forbidden(format!("you need the {perm} permission")))
        }
    }

    pub(crate) async fn call(&self, call: Call) -> Result<Reply> {
        self.shared.floor.call(call).await.map_err(from_floor)
    }

    /// Publishes on a realtime channel; returns how many listeners got it.
    pub async fn publish<C: Channel>(&self, _channel: C, message: &C::Message) -> Result<u32> {
        self.publish_to(C::NAME, message).await
    }

    /// Publishes on `app:<name>` without a declared channel.
    pub async fn publish_to(&self, name: &str, message: &impl Serialize) -> Result<u32> {
        let json = serde_json::to_string(message)?;
        match self
            .call(Call::RealtimePublish {
                channel: format!("app:{name}"),
                json,
            })
            .await?
        {
            Reply::Delivered(n) => Ok(n),
            _ => Ok(0),
        }
    }

    /// Publishes over MQTT inside the project's prefix: `dev-1/config`.
    pub async fn mqtt_publish(
        &self,
        topic: &str,
        payload: impl Into<Vec<u8>>,
        retain: bool,
    ) -> Result<()> {
        self.call(Call::MqttPublish {
            topic: topic.to_owned(),
            payload: payload.into(),
            retain,
        })
        .await
        .map(|_| ())
    }

    /// Sends a device a command; Floor tracks its ack. Returns the command's id.
    pub async fn command(&self, device: &str, name: &str, args: &impl Serialize) -> Result<String> {
        let args = serde_json::to_string(args)?;
        match self
            .call(Call::DeviceCommand {
                device: device.to_owned(),
                name: name.to_owned(),
                args,
                timeout_secs: None,
            })
            .await?
        {
            Reply::Command { id } => Ok(id),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    pub async fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        match self
            .call(Call::KvGet {
                key: key.to_owned(),
            })
            .await?
        {
            Reply::Value(v) => Ok(v),
            _ => Ok(None),
        }
    }

    pub async fn kv_get_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        match self.kv_get(key).await? {
            Some(v) => Ok(Some(serde_json::from_slice(&v)?)),
            None => Ok(None),
        }
    }

    /// Sets a key; with `ttl`, it goes away after that long.
    pub async fn kv_set(
        &self,
        key: &str,
        value: impl Into<Vec<u8>>,
        ttl: Option<Duration>,
    ) -> Result<()> {
        let call = Call::KvSet {
            key: key.to_owned(),
            value: value.into(),
            ttl_secs: ttl.map(|t| t.as_secs().max(1)),
        };
        self.call(call).await.map(|_| ())
    }

    pub async fn kv_set_json(
        &self,
        key: &str,
        value: &impl Serialize,
        ttl: Option<Duration>,
    ) -> Result<()> {
        self.kv_set(key, serde_json::to_vec(value)?, ttl).await
    }

    pub async fn kv_delete(&self, key: &str) -> Result<()> {
        self.call(Call::KvDelete {
            key: key.to_owned(),
        })
        .await
        .map(|_| ())
    }

    /// Adds a job to one of the project's queues; returns its id.
    pub async fn enqueue(&self, queue: &str, payload: &impl Serialize) -> Result<String> {
        self.enqueue_after(queue, payload, None).await
    }

    pub async fn enqueue_after(
        &self,
        queue: &str,
        payload: &impl Serialize,
        delay: Option<Duration>,
    ) -> Result<String> {
        let json = serde_json::to_string(payload)?;
        let call = Call::Enqueue {
            queue: queue.to_owned(),
            json,
            delay_secs: delay.map(|d| d.as_secs()),
        };
        match self.call(call).await? {
            Reply::Job { id } => Ok(id),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    async fn call_json<T: DeserializeOwned>(&self, call: Call) -> Result<T> {
        match self.call(call).await? {
            Reply::Json(j) => Ok(serde_json::from_str(&j)?),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    /// Sends an email, an SMS or a push notification through Floor, which queues
    /// it and retries; see [`crate::Notification`].
    pub async fn notify(&self, message: crate::Notification) -> Result<crate::services::Sent> {
        let json = serde_json::to_string(&message)?;
        self.call_json(Call::Notify { json }).await
    }

    /// Files that came in with messages: a WhatsApp image or document's `media.id` from a
    /// `message.received` event gets its bytes, type and name. Only the project's own files,
    /// kept for a while (30 days by default), never at a URL.
    ///
    /// ```ignore
    /// if let Some(id) = e.body["media"]["id"].as_str() {
    ///     let file = cx.media().get(id).await?;   // file.bytes, file.mimetype, file.filename
    /// }
    /// ```
    pub fn media(&self) -> Media<'_> {
        Media { cx: self }
    }

    /// A URL the caller uploads one object to, straight to the project's blob storage.
    pub async fn upload_url(&self, upload: crate::Upload) -> Result<crate::services::SignedUrl> {
        let json = serde_json::to_string(&upload)?;
        self.call_json(Call::BlobUploadUrl { json }).await
    }

    /// A URL to download `key` from, valid for `expires` (Floor's default is an hour).
    pub async fn download_url(
        &self,
        key: &str,
        expires: Option<Duration>,
    ) -> Result<crate::services::SignedUrl> {
        let json = serde_json::to_string(&serde_json::json!({
            "key": key,
            "expires_in": expires.map(|d| d.as_secs().max(1)),
        }))?;
        self.call_json(Call::BlobDownloadUrl { json }).await
    }

    /// [`download_url`](Self::download_url) that downloads under `filename` (a
    /// `Content-Disposition: attachment`), not the key's last part.
    pub async fn download_url_as(
        &self,
        key: &str,
        filename: &str,
        expires: Option<Duration>,
    ) -> Result<crate::services::SignedUrl> {
        let json = serde_json::to_string(&serde_json::json!({
            "key": key,
            "expires_in": expires.map(|d| d.as_secs().max(1)),
            "filename": filename,
        }))?;
        self.call_json(Call::BlobDownloadUrl { json }).await
    }

    pub async fn delete_blob(&self, key: &str) -> Result<()> {
        self.call(Call::BlobDelete {
            key: key.to_owned(),
        })
        .await
        .map(|_| ())
    }

    /// One of the project's devices by hardware id: whether it's online, its health, …
    pub async fn device_info(&self, hardware_id: &str) -> Result<crate::services::DeviceInfo> {
        self.call_json(Call::DeviceGet {
            device: hardware_id.to_owned(),
        })
        .await
    }

    /// Changes some of a device's desired config (the others stay); Floor publishes it
    /// retained on `<device>/config`, so the device gets it now or when it next connects.
    pub async fn set_device_config(
        &self,
        hardware_id: &str,
        set: serde_json::Map<String, serde_json::Value>,
        remove: &[&str],
    ) -> Result<crate::services::DeviceConfig> {
        let json = serde_json::to_string(&serde_json::json!({ "set": set, "remove": remove }))?;
        self.call_json(Call::DeviceConfig {
            device: hardware_id.to_owned(),
            json,
        })
        .await
    }

    /// Asks a model, through Floor's AI module; see [`crate::Chat`].
    pub async fn chat(&self, chat: crate::Chat) -> Result<crate::services::ChatAnswer> {
        let json = serde_json::to_string(&chat)?;
        self.call_json(Call::AiChat { json }).await
    }

    /// The text in a JPEG or PNG, through Floor's OCR service.
    pub async fn ocr(&self, image: impl Into<Vec<u8>>) -> Result<crate::services::Ocr> {
        self.call_json(Call::AiOcr {
            image: image.into(),
        })
        .await
    }

    /// The project's devices; `status` is `pending`, `active` or `revoked`, or `None` for all.
    pub async fn devices(&self, status: Option<&str>) -> Result<Vec<crate::services::DeviceInfo>> {
        self.call_json(Call::DeviceList {
            status: status.map(str::to_owned),
        })
        .await
    }

    /// Approves a pending device. With `fingerprint` (what a person compared with the device),
    /// only while the device still has that key.
    pub async fn approve_device(
        &self,
        hardware_id: &str,
        fingerprint: Option<&str>,
    ) -> Result<crate::services::DeviceInfo> {
        self.call_json(Call::DeviceApprove {
            device: hardware_id.to_owned(),
            fingerprint: fingerprint.map(str::to_owned),
        })
        .await
    }

    /// Rejects a pending device or revokes an active one: it gets no new tokens and is
    /// disconnected at once.
    pub async fn revoke_device(&self, hardware_id: &str) -> Result<crate::services::DeviceInfo> {
        self.call_json(Call::DeviceRevoke {
            device: hardware_id.to_owned(),
        })
        .await
    }

    /// New claim codes for device labels; see [`crate::ClaimCodes`].
    pub async fn claim_codes(
        &self,
        codes: crate::ClaimCodes,
    ) -> Result<crate::services::CreatedClaimCodes> {
        let json = serde_json::to_string(&codes)?;
        self.call_json(Call::DeviceClaimCodes { json }).await
    }

    /// The project's cameras.
    pub async fn cameras(&self) -> Result<Vec<crate::services::CameraInfo>> {
        self.call_json(Call::CameraList).await
    }

    /// Opens a viewer lease on some of the project's cameras, for `viewer` (a person's name,
    /// shown in the console). The cameras push while it's renewed; hand the lease's token and
    /// WHEP URLs to the player.
    pub async fn open_lease(
        &self,
        cameras: &[&str],
        viewer: &str,
    ) -> Result<crate::services::Lease> {
        let json = serde_json::to_string(&serde_json::json!({
            "cameras": cameras, "viewer": viewer,
        }))?;
        self.call_json(Call::LeaseOpen { json }).await
    }

    /// Keeps a lease open (before its `expires_at`).
    pub async fn renew_lease(&self, id: &str) -> Result<crate::services::Lease> {
        self.call_json(Call::LeaseRenew { id: id.to_owned() }).await
    }

    pub async fn end_lease(&self, id: &str) -> Result<()> {
        self.call(Call::LeaseEnd { id: id.to_owned() })
            .await
            .map(|_| ())
    }

    /// Gives one of this project's users a role, making their account (and an invite link,
    /// `invite_url`, for you to send) when the project doesn't have them yet, or takes it away
    /// ([`crate::Access::remove`]), which also ends their sessions. Only this project's users:
    /// other projects' and Floor's operators are apart.
    pub async fn grant(&self, access: crate::Access) -> Result<crate::services::Granted> {
        let json = serde_json::to_string(&access)?;
        self.call_json(Call::UserAccess { json }).await
    }

    /// Registers a camera that one of the project's devices pushes; see [`crate::Camera`].
    pub async fn register_camera(
        &self,
        camera: crate::Camera,
    ) -> Result<crate::services::CameraInfo> {
        let json = serde_json::to_string(&camera)?;
        self.call_json(Call::CameraRegister { json }).await
    }

    pub async fn remove_camera(&self, name: &str) -> Result<()> {
        self.call(Call::CameraRemove {
            name: name.to_owned(),
        })
        .await
        .map(|_| ())
    }

    /// Passes on a device's claim (what it POSTed: `hardware_id`, `public_key`, `claim_code`,
    /// …) for this project, for firmware that claims through the product's own API.
    pub async fn claim_device(
        &self,
        claim: &serde_json::Value,
    ) -> Result<crate::services::Claimed> {
        let json = serde_json::to_string(claim)?;
        self.call_json(Call::DeviceClaim { json }).await
    }

    /// Passes on a device's token request (`{ assertion, firmware_version }`): one of this
    /// project's devices proves its key and gets its Floor device token. `audience` is the URL
    /// the device signed its assertion for when that's the product's own
    /// (`https://sac.example.com/api/devices/token`).
    pub async fn device_token(
        &self,
        request: &serde_json::Value,
        audience: Option<&str>,
    ) -> Result<crate::services::DeviceToken> {
        let json = serde_json::to_string(request)?;
        self.call_json(Call::DeviceToken {
            json,
            audience: audience.map(str::to_owned),
        })
        .await
    }

    /// One of this project's users by email: their status (`invited`, `active`, `disabled`)
    /// and role. `None` when the project has no user with that address.
    pub async fn person(&self, email: &str) -> Result<Option<crate::services::Person>> {
        self.call_json(Call::UserGet {
            email: email.to_owned(),
        })
        .await
    }

    /// Disables one of this project's users: they can't sign in, and their sessions end. A 404
    /// when the project has no user with that address.
    pub async fn disable_person(&self, email: &str) -> Result<crate::services::Person> {
        self.call_json(Call::UserStatus {
            email: email.to_owned(),
            active: false,
        })
        .await
    }

    /// Lets a disabled person sign in again (the same rule as [`disable_person`](Self::disable_person)).
    pub async fn enable_person(&self, email: &str) -> Result<crate::services::Person> {
        self.call_json(Call::UserStatus {
            email: email.to_owned(),
            active: true,
        })
        .await
    }

    // ------------------------------------------------------------ request scope

    /// This request's id: the caller's `x-request-id` when it sent a sane one, else one
    /// made up. It's on the response, in the logs, and in audit entries.
    pub fn request_id(&self) -> &str {
        &self.scope.request_id
    }

    /// Puts a value on this request for later hooks and the handler (`hooks.rs`).
    pub fn set<T: Clone + Send + Sync + 'static>(&self, value: T) {
        self.scope.ext.lock().expect("request scope").insert(value);
    }

    /// A value a hook put on this request.
    pub fn get<T: Clone + Send + Sync + 'static>(&self) -> Option<T> {
        self.scope
            .ext
            .lock()
            .expect("request scope")
            .get::<T>()
            .cloned()
    }

    // ------------------------------------------------------------ small blobs

    /// A small object (at most 3 MiB) from the project's blob storage, or `None`. For bigger
    /// ones hand out [`download_url`](Self::download_url).
    pub async fn blob_get(&self, key: &str) -> Result<Option<Blob>> {
        match self
            .call(Call::BlobGet {
                key: key.to_owned(),
            })
            .await?
        {
            Reply::Blob {
                body,
                content_type,
                etag,
            } => Ok(Some(Blob {
                body: body.into(),
                content_type,
                etag,
            })),
            _ => Ok(None),
        }
    }

    /// Writes a small object (at most 3 MiB), replacing any; it counts toward the project's
    /// storage quota (a 409 when it's full).
    pub async fn blob_put(
        &self,
        key: &str,
        body: impl Into<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<()> {
        self.call(Call::BlobPut {
            key: key.to_owned(),
            body: body.into(),
            content_type: content_type.map(str::to_owned),
        })
        .await
        .map(|_| ())
    }

    /// An object's size, type and ETag, or `None` when there's none.
    pub async fn blob_head(&self, key: &str) -> Result<Option<BlobInfo>> {
        self.call_json(Call::BlobHead {
            key: key.to_owned(),
        })
        .await
    }

    // ------------------------------------------------------------ KV atomics

    /// Sets `key` only if it's absent (or expired); whether it did. With `ttl` it goes away
    /// after that long: an idempotency key, a dedupe marker.
    pub async fn kv_set_nx(
        &self,
        key: &str,
        value: impl Into<Vec<u8>>,
        ttl: Option<Duration>,
    ) -> Result<bool> {
        match self
            .call(Call::KvSetNx {
                key: key.to_owned(),
                value: value.into(),
                ttl_secs: ttl.map(|t| t.as_secs().max(1)),
            })
            .await?
        {
            Reply::Flag(b) => Ok(b),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    /// Replaces `key`'s value with `new` (or deletes it, with `None`) only while it is exactly
    /// `expected`; whether it did. Read, change, `kv_cas`, and read again when it says `false`.
    pub async fn kv_cas(
        &self,
        key: &str,
        expected: &[u8],
        new: Option<Vec<u8>>,
        ttl: Option<Duration>,
    ) -> Result<bool> {
        match self
            .call(Call::KvCas {
                key: key.to_owned(),
                expected: expected.to_vec(),
                value: new,
                ttl_secs: ttl.map(|t| t.as_secs().max(1)),
            })
            .await?
        {
            Reply::Flag(b) => Ok(b),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    /// Adds `by` (negative subtracts) to the integer at `key`, absent counting as 0; the new
    /// value. `ttl` applies when this creates the key (a counter per window). A 409 when the
    /// value isn't an integer or would overflow.
    pub async fn kv_incr(&self, key: &str, by: i64, ttl: Option<Duration>) -> Result<i64> {
        match self
            .call(Call::KvIncr {
                key: key.to_owned(),
                by,
                ttl_secs: ttl.map(|t| t.as_secs().max(1)),
            })
            .await?
        {
            Reply::Number(n) => Ok(n),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    // ------------------------------------------------------------ locks and limits

    /// Takes the project-wide lock `name` for `ttl` (1 s to 1 h), waiting up to `wait` (at
    /// most 25 s) for whoever holds it; `None` when it's still held then. Renew a long
    /// holding before its `ttl` runs out.
    pub async fn lock(&self, name: &str, ttl: Duration, wait: Duration) -> Result<Option<Lock>> {
        match self
            .call(Call::Lock {
                name: name.to_owned(),
                ttl_ms: ttl.as_millis() as u64,
                wait_ms: wait.as_millis() as u64,
            })
            .await?
        {
            Reply::Lock(Some(token)) => Ok(Some(Lock {
                cx: self.clone(),
                name: name.to_owned(),
                token,
                released: false,
            })),
            Reply::Lock(None) => Ok(None),
            other => Err(Error::Floor(format!("unexpected reply {other:?}"))),
        }
    }

    /// One hit against `limit` per `window` (a sliding window) for `key`: `login:<email>`,
    /// `claim:<ip>`. `.check()?` answers 429 with `Retry-After` when it's denied.
    pub async fn rate_limit(&self, key: &str, limit: u64, window: Duration) -> Result<RateLimit> {
        self.rate_limit_cost(key, limit, window, 1).await
    }

    /// [`rate_limit`](Self::rate_limit) for a hit that costs `cost` (a batch of 50 counts 50).
    pub async fn rate_limit_cost(
        &self,
        key: &str,
        limit: u64,
        window: Duration,
        cost: u64,
    ) -> Result<RateLimit> {
        self.call_json(Call::RateLimit {
            key: key.to_owned(),
            limit,
            window_ms: window.as_millis() as u64,
            cost,
        })
        .await
    }

    // ------------------------------------------------------------ realtime

    /// Publishes on an organization-scoped channel to one organization's members (by its id,
    /// [`Cx::org_id`]); returns how many listeners got it.
    pub async fn publish_in<C: Channel>(
        &self,
        _channel: C,
        org_id: &str,
        message: &C::Message,
    ) -> Result<u32> {
        self.publish_to_in(C::NAME, org_id, message).await
    }

    /// [`publish_in`](Self::publish_in) on `app:<name>` without a declared channel.
    pub async fn publish_to_in(
        &self,
        name: &str,
        org_id: &str,
        message: &impl Serialize,
    ) -> Result<u32> {
        let json = serde_json::to_string(message)?;
        match self
            .call(Call::RealtimePublishIn {
                channel: format!("app:{name}"),
                org: org_id.to_owned(),
                json,
            })
            .await?
        {
            Reply::Delivered(n) => Ok(n),
            _ => Ok(0),
        }
    }

    /// The project's realtime messages on `channels` (`app:alerts`, `devices`,
    /// `mqtt:<project>/+/telemetry`), every organization's. The backend is trusted: when it
    /// passes messages on to a person (a `#[ws]` route), use
    /// [`subscribe_for_caller`](Self::subscribe_for_caller) or check what they may see.
    pub async fn subscribe(&self, channels: &[&str]) -> Result<Subscription> {
        self.subscribe_in(channels, None).await
    }

    /// [`subscribe`](Self::subscribe) to one organization's messages (and unscoped ones).
    pub async fn subscribe_in(
        &self,
        channels: &[&str],
        org_id: Option<&str>,
    ) -> Result<Subscription> {
        if channels.is_empty() || channels.len() > 32 {
            return Err(Error::bad_request("subscribe to 1 to 32 channels"));
        }
        let rx = self
            .shared
            .floor
            .subscribe(
                channels.iter().map(|c| (*c).to_owned()).collect(),
                org_id.map(str::to_owned),
            )
            .await
            .map_err(from_floor)?;
        Ok(Subscription { rx })
    }

    /// [`subscribe`](Self::subscribe) scoped to the caller: only their active organization's
    /// messages and unscoped ones (a 403 when they have none). Which channels they may see is
    /// still the handler's to check (`cx.require("gates:read")?`).
    pub async fn subscribe_for_caller(&self, channels: &[&str]) -> Result<Subscription> {
        let org = self.org_id()?.to_owned();
        self.subscribe_in(channels, Some(&org)).await
    }

    // ------------------------------------------------------------ devices by organization

    /// Puts a device in one of the project's organizations (by id or slug), or takes it out
    /// with `None`. Its realtime messages then go only to that organization's members.
    pub async fn set_device_org(
        &self,
        hardware_id: &str,
        org: Option<&str>,
    ) -> Result<crate::services::DeviceInfo> {
        self.call_json(Call::DeviceSetOrg {
            device: hardware_id.to_owned(),
            org: org.map(str::to_owned),
        })
        .await
    }

    /// The devices in one organization (by id or slug); `status` as for [`devices`](Self::devices).
    pub async fn devices_in(
        &self,
        org: &str,
        status: Option<&str>,
    ) -> Result<Vec<crate::services::DeviceInfo>> {
        self.call_json(Call::DeviceListIn {
            status: status.map(str::to_owned),
            org: org.to_owned(),
        })
        .await
    }

    // ------------------------------------------------------------ audit

    /// Writes to the project's audit log (the console's Audit page), with who did it, their
    /// organization and this request's id.
    pub async fn audit(&self, entry: Audit) -> Result<()> {
        let details = match entry.details {
            Some(d) => {
                let s = serde_json::to_string(&d)?;
                if s.len() > 8 * 1024 {
                    return Err(Error::bad_request(
                        "an audit entry's details are at most 8 KiB",
                    ));
                }
                Some(s)
            }
            None => None,
        };
        self.write_audit(AuditEntry {
            action: entry.action,
            target: entry.target,
            details,
            ..AuditEntry::default()
        })
        .await
    }

    pub(crate) async fn write_audit(&self, mut e: AuditEntry) -> Result<()> {
        if let Some(u) = self.user.as_deref() {
            e.actor.get_or_insert_with(|| match &u.device {
                Some(d) => format!("device:{d}"),
                None => u.sub.clone(),
            });
            if e.org_id.is_none() {
                e.org_id = u.org_id.clone();
            }
        }
        if e.request_id.is_none() && !self.scope.request_id.is_empty() {
            e.request_id = Some(self.scope.request_id.clone());
        }
        let json = serde_json::to_string(&e)?;
        self.call(Call::Audit { json }).await.map(|_| ())
    }

    /// What the caller's roles allow, from the backend's permissions (for a `/me` answer).
    pub fn permissions(&self) -> Vec<&str> {
        self.user
            .as_deref()
            .map(|u| self.shared.permissions.for_roles(&u.roles))
            .unwrap_or_default()
    }

    /// One of the project's secrets.
    pub async fn secret(&self, name: &str) -> Result<Option<String>> {
        match self
            .call(Call::Secret {
                name: name.to_owned(),
            })
            .await?
        {
            Reply::Text(v) => Ok(v),
            _ => Ok(None),
        }
    }
}

/// A call's refusal as its own error (`not_found: …` is a 404, `conflict: …` a 409, …), so
/// `?` answers the backend's caller with it; anything else is Floor failing (502).
pub(crate) fn from_floor(m: String) -> Error {
    if let Some(r) = crate::DeviceRefusal::from_floor(&m) {
        return Error::Device(r);
    }
    let Some((kind, rest)) = m.split_once(": ") else {
        return Error::Floor(m);
    };
    let rest = rest.to_owned();
    match kind {
        "invalid" => Error::BadRequest(rest),
        "not_found" => Error::NotFound(rest),
        "conflict" => Error::Conflict(rest),
        "forbidden" => Error::Forbidden(rest),
        "unauthorized" => Error::Unauthorized(rest),
        _ => Error::Floor(m),
    }
}

/// Files that came in with the project's messages; see [`Cx::media`].
pub struct Media<'a> {
    cx: &'a Cx,
}

/// How much of a file one call reads (the link's frames are 4 MiB).
const MEDIA_CHUNK: u32 = 2 * 1024 * 1024;

impl Media<'_> {
    /// What the file is, without its bytes.
    pub async fn info(&self, id: &str) -> Result<crate::services::MediaInfo> {
        self.cx
            .call_json(Call::MediaInfo { id: id.to_owned() })
            .await
    }

    /// The file: its bytes, type and name. A file of another project, or one deleted after its
    /// time, is not found.
    pub async fn get(&self, id: &str) -> Result<crate::services::MediaFile> {
        let info = self.info(id).await?;
        let mut bytes = Vec::with_capacity(usize::try_from(info.size).unwrap_or(0));
        while (bytes.len() as u64) < info.size {
            let call = Call::MediaRead {
                id: id.to_owned(),
                offset: bytes.len() as u64,
                len: MEDIA_CHUNK,
            };
            match self.cx.call(call).await? {
                Reply::Value(Some(chunk)) if !chunk.is_empty() => bytes.extend_from_slice(&chunk),
                Reply::Value(_) => break,
                other => return Err(Error::Floor(format!("unexpected reply {other:?}"))),
            }
        }
        if bytes.len() as u64 != info.size {
            return Err(Error::Floor(format!(
                "the file is {} bytes but {} came",
                info.size,
                bytes.len()
            )));
        }
        Ok(crate::services::MediaFile {
            id: info.id,
            mimetype: info.mimetype,
            filename: info.filename,
            bytes,
        })
    }
}
