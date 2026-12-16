//! What `Cx`'s Floor services take and give back: messages, blob URLs, devices, cameras, AI
//! and people's access.
//!
//! These mirror Floor's own API (the shapes `/v1/projects/{slug}/…` takes), with only the fields
//! a backend needs; unknown fields in Floor's answers are ignored.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A message to send: an email, an SMS, a push notification or a WhatsApp message, through the
/// project's providers. Start with [`Notification::email`], [`Notification::sms`],
/// [`Notification::push`] or [`Notification::whatsapp`], then a template or a text.
///
/// ```ignore
/// cx.notify(Notification::email("ali@example.com").template("visit-approved").var("plate", "LEB-4821")).await?;
/// cx.notify(Notification::sms("+923001234567").text("Gate 3 is open")).await?;
/// cx.notify(Notification::whatsapp("+923001234567").template("gate-alert").var("1", "Gate 3")).await?;
/// ```
#[derive(floor_macros::Type, Debug, Clone, Default, Serialize, Deserialize)]
pub struct Notification {
    /// `email`, `sms`, `push` or `whatsapp`.
    pub channel: Option<String>,
    /// An address, a phone number (E.164) or a push token, as the channel needs.
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// `en` or `ur`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub vars: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// The same key again (within 30 days) sends nothing new and returns the first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// Push only: JSON for the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Notification {
    fn on(channel: &str, to: impl Into<String>) -> Self {
        Self {
            channel: Some(channel.into()),
            to: to.into(),
            ..Self::default()
        }
    }

    pub fn email(to: impl Into<String>) -> Self {
        Self::on("email", to)
    }

    pub fn sms(to: impl Into<String>) -> Self {
        Self::on("sms", to)
    }

    pub fn push(to: impl Into<String>) -> Self {
        Self::on("push", to)
    }

    /// A WhatsApp message to a phone number (`+923001234567`), from the project's main number
    /// (its backup when the main one can't send).
    pub fn whatsapp(to: impl Into<String>) -> Self {
        Self::on("whatsapp", to)
    }

    pub fn template(mut self, name: impl Into<String>) -> Self {
        self.template = Some(name.into());
        self
    }

    pub fn var(mut self, name: impl Into<String>, value: impl Serialize) -> Self {
        self.vars.insert(
            name.into(),
            serde_json::to_value(value).unwrap_or(Value::Null),
        );
        self
    }

    /// Email only: the sender's address (the provider's own when unset). SMS goes out from the
    /// provider's number.
    pub fn from(mut self, from: impl Into<String>) -> Self {
        self.from = Some(from.into());
        self
    }

    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = Some(lang.into());
        self
    }

    pub fn subject(mut self, s: impl Into<String>) -> Self {
        self.subject = Some(s.into());
        self
    }

    pub fn text(mut self, s: impl Into<String>) -> Self {
        self.text = Some(s.into());
        self
    }

    pub fn html(mut self, s: impl Into<String>) -> Self {
        self.html = Some(s.into());
        self
    }

    pub fn idempotency_key(mut self, k: impl Into<String>) -> Self {
        self.idempotency_key = Some(k.into());
        self
    }

    pub fn data(mut self, v: impl Serialize) -> Self {
        self.data = serde_json::to_value(v).ok();
        self
    }
}

/// A message Floor took: it is queued and sent (with retries) by Floor's notify module.
#[derive(floor_macros::Type, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub id: String,
    pub channel: String,
    /// `queued`, `sent`, `delivered`, … (usually `queued` at first).
    pub status: String,
}

/// A file that came in with a message (a WhatsApp image or document), without its bytes:
/// [`crate::Cx::media`]'s `info`.
#[derive(floor_macros::Type, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// The `media.id` of a `message.received` event.
    pub id: String,
    /// The message it came with.
    #[serde(default)]
    pub message_id: Option<String>,
    pub mimetype: String,
    #[serde(default)]
    pub filename: Option<String>,
    /// Bytes.
    pub size: u64,
    /// RFC 3339: when Floor deletes it.
    pub expires_at: String,
}

/// A file that came in with a message, with its bytes: [`crate::Cx::media`]'s `get`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    pub id: String,
    pub mimetype: String,
    pub filename: Option<String>,
    pub bytes: Vec<u8>,
}

/// A presigned request to blob storage: send `method` to `url` with `headers`.
#[derive(floor_macros::Type, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUrl {
    pub url: String,
    pub method: String,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    /// RFC 3339.
    pub expires_at: String,
}

/// An upload URL's terms. The upload must be exactly `size` bytes (it counts toward the
/// project's quota), and, with `content_type`, send that type.
#[derive(floor_macros::Type, Debug, Clone, Default, Serialize, Deserialize)]
pub struct Upload {
    pub key: String,
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Seconds; Floor's default is 900.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}

impl Upload {
    pub fn new(key: impl Into<String>, size: u64) -> Self {
        Self {
            key: key.into(),
            size: Some(size),
            ..Self::default()
        }
    }

    pub fn content_type(mut self, t: impl Into<String>) -> Self {
        self.content_type = Some(t.into());
        self
    }

    pub fn expires_in(mut self, d: std::time::Duration) -> Self {
        self.expires_in = Some(d.as_secs().max(1));
        self
    }
}

/// One of the project's devices, as Floor knows it.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub hardware_id: String,
    pub name: String,
    pub kind: String,
    /// `pending`, `active` or `revoked`.
    pub status: String,
    /// Its key's SHA-256, for comparing with the device before approving it.
    #[serde(default)]
    pub key_fingerprint: String,
    /// Connected to Floor's broker now.
    pub online: bool,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub firmware_version: Option<String>,
    /// What it last published on its `health` topic.
    #[serde(default)]
    pub health: Option<Value>,
    #[serde(default)]
    pub labels: Map<String, Value>,
    /// The organization it belongs to (its id and slug), when it's in one.
    #[serde(default)]
    pub org_id: Option<String>,
    #[serde(default)]
    pub org: Option<String>,
}

/// A device's config after a change: what Floor wants it to have (published retained).
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub device: String,
    pub version: i32,
    pub desired: Map<String, Value>,
    #[serde(default)]
    pub reported: Option<Map<String, Value>>,
}

/// A model call through Floor (the project's key, limits and usage log).
///
/// ```ignore
/// let a = cx.chat(Chat::new("Summarise these visits: …").system("Be brief")).await?;
/// ```
#[derive(floor_macros::Type, Debug, Clone, Default, Serialize, Deserialize)]
pub struct Chat {
    /// Floor's default model when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(floor_macros::Type, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// `user` or `assistant`.
    pub role: String,
    pub content: String,
}

impl Chat {
    /// One user message.
    pub fn new(prompt: impl Into<String>) -> Self {
        Self::default().user(prompt)
    }

    pub fn user(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage {
            role: "user".into(),
            content: content.into(),
        });
        self
    }

    pub fn assistant(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage {
            role: "assistant".into(),
            content: content.into(),
        });
        self
    }

    pub fn system(mut self, s: impl Into<String>) -> Self {
        self.system = Some(s.into());
        self
    }

    pub fn model(mut self, m: impl Into<String>) -> Self {
        self.model = Some(m.into());
        self
    }

    pub fn max_tokens(mut self, n: u32) -> Self {
        self.max_tokens = Some(n);
        self
    }

    /// How hard the model thinks: `low`, `medium` or `high`, for models that take it.
    pub fn effort(mut self, effort: impl Into<String>) -> Self {
        self.effort = Some(effort.into());
        self
    }
}

#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct ChatAnswer {
    pub text: String,
    /// The model that answered.
    pub model: String,
    #[serde(default)]
    pub stop_reason: Option<String>,
}

/// Text found in an image.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Ocr {
    /// Lines joined with newlines.
    pub text: String,
    #[serde(default)]
    pub lines: Vec<OcrLine>,
}

#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
    /// `[x0, y0, x1, y1]` in pixels.
    #[serde(rename = "box")]
    pub bbox: [u32; 4],
}

/// New claim codes for devices: printed on their labels, each lets a device join the project.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct ClaimCodes {
    /// How many codes to make (1-500).
    pub count: u32,
    #[serde(default)]
    pub label: String,
    /// Devices that claim with one of these join as active, without an approval.
    #[serde(default)]
    pub auto_approve: bool,
    /// Uses per code; Floor's default is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_uses: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<u32>,
    /// The Auth organization (id or slug) devices claiming with these codes join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

impl ClaimCodes {
    pub fn new(count: u32) -> Self {
        Self {
            count,
            label: String::new(),
            auto_approve: false,
            max_uses: None,
            expires_in_days: None,
            org: None,
        }
    }

    /// Devices that claim with these codes belong to this organization (id or slug).
    pub fn org(mut self, org: impl Into<String>) -> Self {
        self.org = Some(org.into());
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn auto_approve(mut self) -> Self {
        self.auto_approve = true;
        self
    }

    pub fn max_uses(mut self, n: i32) -> Self {
        self.max_uses = Some(n);
        self
    }

    pub fn expires_in_days(mut self, days: u32) -> Self {
        self.expires_in_days = Some(days);
        self
    }
}

/// Claim codes just made. `codes` are shown only now: Floor keeps their hashes.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct CreatedClaimCodes {
    pub codes: Vec<String>,
}

/// One of the project's cameras.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct CameraInfo {
    /// Unique in the project, e.g. `gate-1-entry`.
    pub name: String,
    pub label: String,
    /// The device that pushes it (its hardware id).
    pub device: String,
    /// `live`, `weak`, `starting`, `offline` or `idle`.
    pub status: String,
    /// Push only while someone holds a viewer lease.
    pub on_demand: bool,
    pub record: bool,
    /// Viewers watching now.
    pub readers: i64,
}

/// A viewer lease: some cameras pushing for a viewer, while it's renewed.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Lease {
    pub id: String,
    pub viewer: String,
    pub cameras: Vec<LeaseCamera>,
    /// Bearer token for the players: read (WHEP) on these cameras only.
    pub token: String,
    /// RFC 3339.
    pub token_expires_at: String,
    /// Renew before this (RFC 3339).
    #[serde(default)]
    pub expires_at: Option<String>,
    pub renew_every_secs: u64,
}

#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct LeaseCamera {
    pub name: String,
    pub label: String,
    /// POST an SDP offer here with `Authorization: Bearer <token>` (WHEP).
    pub whep_url: String,
}

/// A person's access to this project: a role, given by the backend.
///
/// ```ignore
/// let a = cx.grant(Access::new("ayesha@example.com", "warden").name("Ayesha Khan").org("stc")).await?;
/// if let Some(url) = a.invite_url { /* send it: they set a password there */ }
/// ```
#[derive(floor_macros::Type, Debug, Clone, Default, Serialize, Deserialize)]
pub struct Access {
    pub email: String,
    /// Their name, for someone Floor doesn't know yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Their organization's slug, for someone Floor doesn't know yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    /// One of the project's roles; `None` takes their access to this project away.
    pub role: Option<String>,
}

impl Access {
    pub fn new(email: impl Into<String>, role: impl Into<String>) -> Self {
        Self {
            email: email.into(),
            role: Some(role.into()),
            ..Self::default()
        }
    }

    /// No role in this project any more (their sessions end; the account stays).
    pub fn remove(email: impl Into<String>) -> Self {
        Self {
            email: email.into(),
            ..Self::default()
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn org(mut self, org: impl Into<String>) -> Self {
        self.org = Some(org.into());
        self
    }
}

/// What a grant did.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Granted {
    /// The user's id in this project (a token's `sub`).
    pub user_id: String,
    pub email: String,
    /// Their role in this project now, if any.
    pub role: Option<String>,
    /// `invited` until they set a password, then `active`.
    pub status: String,
    /// The invite link, when this grant made the account: the project's own page (its first
    /// redirect URL) with `#type=invite&token=…`. Send it to them; it works once.
    #[serde(default)]
    pub invite_url: Option<String>,
}

/// A camera to register: a stream one of the project's devices pushes.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Camera {
    /// Unique in the project, e.g. `gate-1-entry`.
    pub name: String,
    #[serde(default)]
    pub label: String,
    /// The hardware id of the device that pushes it.
    pub device: String,
    /// Its path under the device, e.g. `cam1`.
    pub stream: String,
    /// Push only while someone holds a viewer lease (the default).
    pub on_demand: bool,
    pub record: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_days: Option<i32>,
}

impl Camera {
    pub fn new(
        name: impl Into<String>,
        device: impl Into<String>,
        stream: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            label: String::new(),
            device: device.into(),
            stream: stream.into(),
            on_demand: true,
            record: false,
            record_days: None,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Push all the time, not only while watched.
    pub fn always_on(mut self) -> Self {
        self.on_demand = false;
        self
    }

    /// Keep recordings for `days`.
    pub fn record(mut self, days: i32) -> Self {
        self.record = true;
        self.record_days = Some(days);
        self
    }
}

/// A device's claim as Floor answered it.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Claimed {
    pub device_id: String,
    /// `pending` (waiting for an approval) or `active`.
    pub status: String,
    pub key_fingerprint: String,
}

/// A device token: the device's credentials for Floor's MQTT broker and media server.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct DeviceToken {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: i64,
    /// Use as the MQTT username, with the token as the password.
    pub mqtt_username: String,
    pub mqtt_topics: String,
    pub media_path: String,
}

/// A person as Floor knows them.
#[derive(floor_macros::Type, Debug, Clone, Serialize, Deserialize)]
pub struct Person {
    pub user_id: String,
    pub email: String,
    pub name: String,
    /// `invited` (no password yet), `active` or `disabled`.
    pub status: String,
    /// Their role in this project, if any.
    pub role: Option<String>,
    #[serde(default)]
    pub org: Option<String>,
}
