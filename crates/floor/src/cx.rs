//! `Cx`: what a handler reaches Floor and its database through.

use std::sync::Arc;
use std::time::Duration;

use crate::link::{Call, Reply, User};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::PgPool;

use crate::handler::BoxFuture;
use crate::{Channel, Error, Permissions, Result};

/// floord, as a backend reaches it: the Floor link in production, a fake in tests.
pub trait FloorApi: Send + Sync + 'static {
    fn call(&self, call: Call) -> BoxFuture<Result<Reply, String>>;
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
            Err(Error::forbidden(format!("you may not {perm}")))
        }
    }

    async fn call(&self, call: Call) -> Result<Reply> {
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
