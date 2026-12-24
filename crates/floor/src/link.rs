//! The Floor link: how floord's engine and a product's backend talk.
//!
//! One connection per running backend, over a Unix socket on a Floor server (TCP on a laptop).
//! Every message is a frame: a big-endian `u32` length, then the message in postcard.
//!
//! ```text
//! backend → floord   Hello { token, triggers }     who it is, and what it wants to hear
//! floord → backend   Welcome { project }           or Refused { reason }
//! backend → floord   Ready                         started: it takes over the project's triggers
//! floord → backend   Trigger { id, trigger }       an MQTT message, a device event, a tick
//! backend → floord   Ack { id, error }             done with it (at least once: unacked ones
//!                                                  go to the next backend if this one drops)
//! backend → floord   Call { id, call }             publish, send a device command, KV, …
//! floord → backend   Reply { id, result }
//! floord → backend   Drain                         a newer version took over: finish and stop
//! ```
//!
//! User data (MQTT payloads, JSON) travels as bytes or strings inside the frames, so the
//! envelope stays binary and small. F0 measured the JSON version of this link: the encoding was
//! a visible part of each event's CPU (docs/framework-f0.md).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// The protocol version a backend says it speaks in its hello.
pub const VERSION: u16 = 1;
/// The largest frame either side accepts.
pub const MAX_FRAME: usize = 4 * 1024 * 1024;
/// How long a backend waits for floord to answer a call.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// What a backend wants to hear, sent in its hello.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerSpec {
    /// MQTT messages matching `filter` inside the project's prefix: `+/events` means
    /// `<project>/+/events`.
    Mqtt { filter: String },
    /// Device events: `online`, `offline`, `health`, `config`, `command`; empty means all.
    Device { events: Vec<String> },
    /// A tick every `millis` (100 or more), one run at a time: skipped while the last runs.
    Every { name: String, millis: u64 },
    /// Jobs from one of the project's queues, up to `concurrency` at a time. An ack completes
    /// the job; an error fails it, and the queue retries it with backoff.
    Job { queue: String, concurrency: u16 },
    /// A cron schedule (five fields, or `@daily` and the like) in `timezone` (the
    /// project's when `None`). Floor keeps it as the project's cron entry `floor.<name>`, which puts a job
    /// on the queue [`cron_queue`]`(name)` at each time; the backend gets those as jobs, one at a
    /// time, so a run that falls during a swap or a restart still happens.
    Cron {
        name: String,
        schedule: String,
        timezone: Option<String>,
    },
    /// The project's events, the ones its webhooks get (`message.received`, `alert.fired`, …):
    /// event types, `prefix.*` or `*`; empty means all.
    Event { patterns: Vec<String> },
    // Variants below were added later: an older floord refuses a hello that has them.
    /// Who may listen on the realtime channel `app:<name>`: users with one of `roles`, or whose
    /// active organization's role allows `permission`. With `org`, messages are published into
    /// one organization (`cx.publish_in`) and only its members hear them. Sent only for
    /// channels that declare access; others stay open to every signed-in user.
    Channel {
        name: String,
        roles: Vec<String>,
        permission: Option<String>,
        org: bool,
    },
    /// MQTT messages on `filter`, delivered in batches: one trigger (and one ack) per up to
    /// `max` messages, or whatever arrived within `window_ms` of the batch's first message.
    MqttBatch {
        filter: String,
        max: u32,
        window_ms: u64,
    },
}

/// One MQTT message in a [`Trigger::MqttBatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MqttMessage {
    pub topic: String,
    pub payload: Vec<u8>,
    pub retain: bool,
}

/// The queue a cron trigger's runs arrive on.
pub fn cron_queue(name: &str) -> String {
    format!("floor.cron.{name}")
}

/// Whether an event of type `kind` matches `patterns` (`message.received`, `message.*`, `*`);
/// none matches all.
pub fn event_matches(patterns: &[String], kind: &str) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|p| {
            p == "*"
                || p == kind
                || p.strip_suffix(".*").is_some_and(|prefix| {
                    kind.starts_with(prefix) && kind[prefix.len()..].starts_with('.')
                })
        })
}

/// An event type, `prefix.*` or `*`: lower-case words joined by dots.
pub fn valid_event_pattern(p: &str) -> bool {
    p == "*"
        || p.strip_suffix(".*").unwrap_or(p).split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

/// Something for the backend to handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// An MQTT message; `topic` is the full topic (`sac/dev-1/events`).
    Mqtt {
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    },
    /// A device event; `json` is what the realtime hub's `devices` channel carries.
    Device {
        event: String,
        json: String,
    },
    Tick {
        name: String,
    },
    /// A queue job; `json` is its payload, `attempt` counts from 1.
    Job {
        id: String,
        queue: String,
        json: String,
        attempt: u32,
    },
    /// One of the project's events; `kind` is its type (`message.received`), `json` its data,
    /// as a webhook's `data` carries it.
    Event {
        kind: String,
        json: String,
    },
    /// MQTT messages for the batched handler of `filter` (absolute, `sac/+/telemetry`), oldest
    /// first; acked (or redelivered) together.
    MqttBatch {
        filter: String,
        messages: Vec<MqttMessage>,
    },
}

/// Something a backend asks floord to do, for its own project only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Call {
    /// Publish on the project's realtime hub; `channel` is `app:<name>`, `json` the message.
    RealtimePublish {
        channel: String,
        json: String,
    },
    /// Publish over MQTT; `topic` is inside the project's prefix (`dev-1/config` or
    /// `sac/dev-1/config`).
    MqttPublish {
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    },
    /// Send a device a command; Floor tracks its ack and timeout. `args` is JSON.
    DeviceCommand {
        device: String,
        name: String,
        args: String,
        timeout_secs: Option<u32>,
    },
    KvGet {
        key: String,
    },
    KvSet {
        key: String,
        value: Vec<u8>,
        ttl_secs: Option<u64>,
    },
    KvDelete {
        key: String,
    },
    /// Add a job to one of the project's queues; `json` is its payload.
    Enqueue {
        queue: String,
        json: String,
        delay_secs: Option<u64>,
    },
    /// One of the project's secrets.
    Secret {
        name: String,
    },
    /// Who a request's bearer token belongs to: a user's access token or a service client's
    /// token, signed by Floor and for this backend's project.
    VerifyUser {
        token: String,
    },
    /// Send an email, SMS or push notification; `json` is the body of
    /// `POST /v1/projects/{slug}/messages`. Replies with the message as JSON.
    Notify {
        json: String,
    },
    /// A presigned upload URL for the project's blob storage; `json` is an upload URL request
    /// (`key`, `size`, `content_type`, `expires_in`). Replies with the signed URL as JSON.
    BlobUploadUrl {
        json: String,
    },
    /// A presigned download URL; `json` is `{ key, expires_in }`.
    BlobDownloadUrl {
        json: String,
    },
    BlobDelete {
        key: String,
    },
    /// One of the project's devices, by hardware id, as JSON (presence and health included).
    DeviceGet {
        device: String,
    },
    /// Change a device's desired config; `json` is `{ set: {…}, remove: […] }`. Floor saves it
    /// and publishes it retained. Replies with the device's config as JSON.
    DeviceConfig {
        device: String,
        json: String,
    },
    /// A model call through Floor's AI module (the project's limits and usage log); `json` is a
    /// chat request. Replies with the answer as JSON.
    AiChat {
        json: String,
    },
    /// Retired: Floor's OCR was removed, and floord answers with an error. The variant stays
    /// because postcard numbers them by position: without it, backends built earlier would have
    /// every call below read as another one.
    #[doc(hidden)]
    AiOcr {
        image: Vec<u8>,
    },
    /// The project's devices, as JSON; `status` is `pending`, `active` or `revoked`, or all.
    DeviceList {
        status: Option<String>,
    },
    /// Approve a pending device. With `fingerprint`, only while its key still has it.
    DeviceApprove {
        device: String,
        fingerprint: Option<String>,
    },
    /// Reject a pending device or revoke an active one; it's disconnected at once.
    DeviceRevoke {
        device: String,
    },
    /// New claim codes; `json` is a claim codes request. Replies with the codes, shown once.
    DeviceClaimCodes {
        json: String,
    },
    /// The project's cameras, as JSON.
    CameraList,
    /// A viewer lease on some cameras; `json` is a lease request. Replies with the lease and
    /// the token its player uses.
    LeaseOpen {
        json: String,
    },
    LeaseRenew {
        id: String,
    },
    LeaseEnd {
        id: String,
    },
    /// Give a person a role in this project (inviting them when Floor doesn't know them yet),
    /// or take it away; `json` is `{ email, name, org, role }`. Replies with the access as JSON.
    UserAccess {
        json: String,
    },
    /// Register one of the project's cameras; `json` is a camera (`name`, `label`, `device`,
    /// `stream`, `on_demand`, `record`, `record_days`). Replies with it as JSON.
    CameraRegister {
        json: String,
    },
    CameraRemove {
        name: String,
    },
    /// A device's claim, passed on by the backend: `json` is what the device sent (its
    /// `hardware_id`, `public_key` JWK, `claim_code`, …), for this project.
    DeviceClaim {
        json: String,
    },
    /// A device's token request, passed on by the backend: its signed `assertion` may be
    /// addressed to `audience` (the backend's own token URL) as well as to Floor's.
    DeviceToken {
        json: String,
        audience: Option<String>,
    },
    /// What Floor knows of a person, by email, as JSON: their status and role in this project.
    UserGet {
        email: String,
    },
    /// Disable or enable a person whose access is this project's alone (never an operator).
    /// Disabling ends their sessions. Replies with the person as JSON.
    UserStatus {
        email: String,
        active: bool,
    },
    /// What a file that came in with a message is (`message.received`'s `media.id`), as JSON:
    /// its type, name and size. The project's own files only.
    MediaInfo {
        id: String,
    },
    /// Up to `len` bytes (2 MiB at most, under the frame limit) of such a file from `offset`, as
    /// [`Reply::Value`].
    MediaRead {
        id: String,
        offset: u64,
        len: u32,
    },
    // Calls below were added later: an older floord fails them as unknown.
    /// A small object (at most 3 MiB) from the project's blob storage: [`Reply::Blob`], or
    /// `Value(None)` when there's none.
    BlobGet {
        key: String,
    },
    /// Writes a small object (at most 3 MiB); it counts toward the project's quota.
    BlobPut {
        key: String,
        body: Vec<u8>,
        content_type: Option<String>,
    },
    /// An object's size, type and ETag as JSON, or `null`.
    BlobHead {
        key: String,
    },
    /// Sets the key only if it's absent (or expired): [`Reply::Flag`], whether it did.
    KvSetNx {
        key: String,
        value: Vec<u8>,
        ttl_secs: Option<u64>,
    },
    /// Replaces the key's value only while it is exactly `expected`; `value: None` deletes it
    /// instead. [`Reply::Flag`], whether it did.
    KvCas {
        key: String,
        expected: Vec<u8>,
        value: Option<Vec<u8>>,
        ttl_secs: Option<u64>,
    },
    /// Adds `by` to the number at `key` (absent is 0): [`Reply::Number`], the new value. `ttl_secs`
    /// applies when this creates the key.
    KvIncr {
        key: String,
        by: i64,
        ttl_secs: Option<u64>,
    },
    /// Takes the lock `name` for this connection, waiting up to `wait_ms`: [`Reply::Lock`] with
    /// its fencing token, or none when someone else holds it.
    Lock {
        name: String,
        ttl_ms: u64,
        wait_ms: u64,
    },
    /// Extends a held lock: [`Reply::Flag`], `false` when it was lost.
    LockRenew {
        name: String,
        token: i64,
        ttl_ms: u64,
    },
    /// Lets go of a held lock: [`Reply::Flag`].
    Unlock {
        name: String,
        token: i64,
    },
    /// One hit against a sliding-window limit; replies its decision as JSON.
    RateLimit {
        key: String,
        limit: u64,
        window_ms: u64,
        cost: u64,
    },
    /// Publishes on `app:<name>` to one organization's members only (by its id).
    RealtimePublishIn {
        channel: String,
        org: String,
        json: String,
    },
    /// Starts sending the project's realtime messages on `channels` as
    /// [`ToBackend::Realtime`] frames tagged `sub` (the backend picks it, unique per link).
    /// With `org`, only that organization's messages and unscoped ones.
    Subscribe {
        sub: u64,
        channels: Vec<String>,
        org: Option<String>,
    },
    Unsubscribe {
        sub: u64,
    },
    /// Puts a device in an organization (by id or slug), or takes it out (`None`). Replies with
    /// the device as JSON.
    DeviceSetOrg {
        device: String,
        org: Option<String>,
    },
    /// The project's devices in one organization (by id or slug), as JSON.
    DeviceListIn {
        status: Option<String>,
        org: String,
    },
    /// An entry for the project's audit log; `json` is an [`AuditEntry`].
    Audit {
        json: String,
    },
}

/// What a backend writes to its project's audit log (`#[post(…, audit)]`, `cx.audit`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// `POST /api/gates/{lane}/open`, or a name the backend picks (`gate.opened`).
    pub action: String,
    /// What it acted on (`lane 3`, a device's hardware id).
    #[serde(default)]
    pub target: Option<String>,
    /// Who: the caller's `sub`, or `device:<hardware id>`.
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub org_id: Option<String>,
    /// The HTTP status, for requests.
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    /// Anything else worth keeping, as JSON text (4 KiB at most).
    #[serde(default)]
    pub details: Option<String>,
}

/// A caller, as Floor vouches for them.
///
/// Fields are only ever added at the end. A floord from before a field sends a shorter user, and
/// [`Reply::User`] is the last thing in its frame, so each side reads what the other knows: an
/// older backend ignores the extra bytes, a newer one fills what's missing with its default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct User {
    /// The user's id, or `client:<id>` for a service client.
    pub sub: String,
    /// `user`, `service` or `device`.
    pub kind: String,
    /// The organization's slug: the active organization of a project user's session (with Auth
    /// organizations on), else the one they belong to.
    pub org: Option<String>,
    pub roles: Vec<String>,
    /// The device's hardware id, when a device is calling (`kind` is `device`).
    pub device: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
    /// When the token runs out (Unix seconds).
    pub expires_at: i64,
    /// The active organization's id (Auth organizations).
    pub org_id: Option<String>,
    /// Their role in the active organization.
    pub org_role: Option<String>,
    /// What that role allows there (`feature:action`, and Floor's `sys:…`).
    pub org_permissions: Vec<String>,
    /// They showed that `email` is theirs. A project can let people sign up without that, and
    /// then `email` is only what they typed: don't give rights by it.
    pub email_verified: bool,
}

/// [`User`]'s fields in order: the first [`USER_REQUIRED`] are in every floord's users.
const USER_FIELDS: &[&str] = &[
    "sub",
    "kind",
    "org",
    "roles",
    "device",
    "email",
    "name",
    "expires_at",
    "org_id",
    "org_role",
    "org_permissions",
    "email_verified",
];
const USER_REQUIRED: usize = 8;

/// The same fields by name, for self-describing formats (JSON in tests and tools).
#[derive(Deserialize)]
struct UserByName {
    sub: String,
    kind: String,
    #[serde(default)]
    org: Option<String>,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<String>,
    expires_at: i64,
    #[serde(default)]
    org_id: Option<String>,
    #[serde(default)]
    org_role: Option<String>,
    #[serde(default)]
    org_permissions: Vec<String>,
    #[serde(default)]
    email_verified: bool,
}

impl<'de> Deserialize<'de> for User {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = User;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a Floor user")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<User, A::Error> {
                use serde::de::Error;
                macro_rules! need {
                    ($i:expr) => {
                        seq.next_element()?
                            .ok_or_else(|| A::Error::invalid_length($i, &"a Floor user"))?
                    };
                }
                // Added later: a floord from before them ends the user here.
                macro_rules! later {
                    () => {
                        seq.next_element().ok().flatten().unwrap_or_default()
                    };
                }
                Ok(User {
                    sub: need!(0),
                    kind: need!(1),
                    org: need!(2),
                    roles: need!(3),
                    device: need!(4),
                    email: need!(5),
                    name: need!(6),
                    expires_at: need!(USER_REQUIRED - 1),
                    org_id: later!(),
                    org_role: later!(),
                    org_permissions: later!(),
                    email_verified: later!(),
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<User, A::Error> {
                let u = UserByName::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(User {
                    sub: u.sub,
                    kind: u.kind,
                    org: u.org,
                    roles: u.roles,
                    device: u.device,
                    email: u.email,
                    name: u.name,
                    expires_at: u.expires_at,
                    org_id: u.org_id,
                    org_role: u.org_role,
                    org_permissions: u.org_permissions,
                    email_verified: u.email_verified,
                })
            }
        }
        d.deserialize_struct("User", USER_FIELDS, V)
    }
}

/// floord's answer to a [`Call`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Done,
    /// How many realtime listeners got the message.
    Delivered(u32),
    /// The command's id, to match its ack later.
    Command {
        id: String,
    },
    Value(Option<Vec<u8>>),
    Text(Option<String>),
    /// The job's id.
    Job {
        id: String,
    },
    /// Boxed: a user is much bigger than the other answers (the wire is the same).
    User(Box<User>),
    /// A JSON answer (a message, a signed URL, a device, …).
    Json(String),
    // Answers below were added later, for the calls added later.
    Flag(bool),
    Number(i64),
    /// A lock's fencing token, or none when it's held by someone else.
    Lock(Option<i64>),
    Blob {
        body: Vec<u8>,
        content_type: Option<String>,
        etag: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: u16,
    /// The link token floord issued for this backend (it names the project).
    pub token: String,
    pub triggers: Vec<TriggerSpec>,
    /// For people: what this is, e.g. `sac api 1.5.0`.
    pub name: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub version: u16,
    pub project: String,
    pub deployment: Option<String>,
}

/// From a backend to floord.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToFloor {
    Hello(Hello),
    Ready,
    Ack { id: u64, error: Option<String> },
    Call { id: u64, call: Call },
}

/// From floord to a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToBackend {
    Welcome(Welcome),
    Refused {
        reason: String,
    },
    Trigger {
        id: u64,
        trigger: Trigger,
    },
    Reply {
        id: u64,
        result: Result<Reply, String>,
    },
    Drain,
    /// A realtime message for the subscription `sub` (`channel` `_lagged` when the backend fell
    /// behind and messages were skipped). Sent only to backends that subscribed.
    Realtime {
        sub: u64,
        channel: String,
        json: String,
        at: i64,
    },
}

/// A realtime message, as a subscription gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeMessage {
    pub channel: String,
    pub json: String,
    /// Unix milliseconds.
    pub at: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("link i/o: {0}")]
    Io(#[from] std::io::Error),
    #[error("link encoding: {0}")]
    Encoding(#[from] postcard::Error),
    #[error("a {0}-byte frame is over the link's limit")]
    TooLarge(usize),
    #[error("floord refused the backend: {0}")]
    Refused(String),
    #[error("the link closed")]
    Closed,
    #[error("no answer from floord in time")]
    Timeout,
    #[error("{0}")]
    Call(String),
    #[error("link protocol: {0}")]
    Protocol(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A message as a frame: its length, then its postcard bytes.
pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>> {
    let body = postcard::to_stdvec(msg)?;
    if body.len() > MAX_FRAME {
        return Err(Error::TooLarge(body.len()));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// A message's postcard bytes without a frame, for an HTTP body (`POST /v1/call` of the bindings,
/// docs/functions.md); [`decode`] reads them.
pub fn to_bytes<T: Serialize>(msg: &T) -> Result<Vec<u8>> {
    Ok(postcard::to_stdvec(msg)?)
}

pub fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    Ok(postcard::from_bytes(body)?)
}

/// The next frame's body, or `None` when the other side closed cleanly between frames.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(Error::TooLarge(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok(Some(body))
}

/// The link over a WebSocket: the same byte stream, carried in binary messages. floord serves
/// it at `/v1/link` on its API, for backends that can't reach its socket (`floor dev` on a
/// laptop against a Floor server).
#[cfg(feature = "link-ws")]
pub mod ws {
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
    use tokio_tungstenite::tungstenite::Message;

    use super::{Error, MAX_FRAME, Result};

    /// Connects and returns a stream the link runs over.
    pub async fn connect(url: &str) -> Result<DuplexStream> {
        let (socket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| Error::Protocol(format!("connecting to {url}: {e}")))?;
        let (mine, theirs) = tokio::io::duplex(MAX_FRAME + 4);
        let (mut rd, mut wr) = tokio::io::split(theirs);
        let (mut sink, mut stream) = socket.split();
        // WebSocket → link.
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                match msg {
                    Message::Binary(b) => {
                        if wr.write_all(&b).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            let _ = wr.shutdown().await;
        });
        // Link → WebSocket.
        tokio::spawn(async move {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if sink
                            .send(Message::Binary(buf[..n].to_vec().into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            let _ = sink.close().await;
        });
        Ok(mine)
    }
}

/// What reaches a backend, besides call replies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    Trigger {
        id: u64,
        trigger: Trigger,
    },
    /// A newer version took over: no more triggers will come. Finish what's running, then stop.
    Drain,
}

type Waiters = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Reply, String>>>>>;

/// Messages a subscription keeps waiting for its reader before it skips (and says `_lagged`).
pub const SUB_BUFFER: usize = 1024;

/// Realtime subscriptions on this link: where each one's messages go, and how many it missed
/// since it last kept up.
type Subs = Arc<Mutex<HashMap<u64, (mpsc::Sender<RealtimeMessage>, u64)>>>;

/// A backend's side of the link.
pub struct Client {
    out: mpsc::Sender<Vec<u8>>,
    waiters: Waiters,
    subs: Subs,
    next: AtomicU64,
    pub welcome: Welcome,
}

impl Client {
    /// Connects to floord at `addr` (`unix:/run/floor/link.sock`, `host:port`, or with the `ws`
    /// feature `wss://app.usefloor.dev/v1/link` through its API), says hello and waits to be
    /// welcomed. Triggers and drain arrive on the returned channel.
    pub async fn connect(addr: &str, hello: Hello) -> Result<(Self, mpsc::Receiver<Incoming>)> {
        if addr.starts_with("ws://") || addr.starts_with("wss://") {
            #[cfg(feature = "link-ws")]
            {
                return Self::start(ws::connect(addr).await?, hello).await;
            }
            #[cfg(not(feature = "link-ws"))]
            {
                return Err(Error::Protocol(
                    "a WebSocket link needs floor-link's ws feature".into(),
                ));
            }
        }
        if let Some(path) = addr.strip_prefix("unix:") {
            #[cfg(unix)]
            {
                let s = tokio::net::UnixStream::connect(path).await?;
                return Self::start(s, hello).await;
            }
            #[cfg(not(unix))]
            {
                let _ = path;
                return Err(Error::Protocol(
                    "Unix sockets need Unix; use host:port".into(),
                ));
            }
        }
        let s = tokio::net::TcpStream::connect(addr).await?;
        s.set_nodelay(true)?;
        Self::start(s, hello).await
    }

    /// The same over any stream (tests use an in-memory one).
    pub async fn start<S>(stream: S, hello: Hello) -> Result<(Self, mpsc::Receiver<Incoming>)>
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (mut rd, mut wr) = tokio::io::split(stream);
        wr.write_all(&encode(&ToFloor::Hello(hello))?).await?;
        let welcome = match read_frame(&mut rd)
            .await?
            .map(|b| decode::<ToBackend>(&b))
            .transpose()?
        {
            Some(ToBackend::Welcome(w)) => w,
            Some(ToBackend::Refused { reason }) => return Err(Error::Refused(reason)),
            Some(other) => {
                return Err(Error::Protocol(format!(
                    "expected a welcome, got {other:?}"
                )));
            }
            None => return Err(Error::Closed),
        };

        let (out, mut out_rx) = mpsc::channel::<Vec<u8>>(1024);
        tokio::spawn(async move {
            while let Some(frame) = out_rx.recv().await {
                if wr.write_all(&frame).await.is_err() {
                    break;
                }
            }
            let _ = wr.shutdown().await;
        });

        let waiters: Waiters = Arc::default();
        let subs: Subs = Arc::default();
        let (tx, incoming) = mpsc::channel(1024);
        let w = waiters.clone();
        let sb = subs.clone();
        tokio::spawn(async move {
            loop {
                let msg = match read_frame(&mut rd).await {
                    Ok(Some(body)) => match decode::<ToBackend>(&body) {
                        Ok(m) => m,
                        Err(e) => {
                            tracing::warn!(error = %e, "a frame from floord didn't decode");
                            break;
                        }
                    },
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!(error = %e, "the link to floord failed");
                        break;
                    }
                };
                match msg {
                    ToBackend::Trigger { id, trigger } => {
                        if tx.send(Incoming::Trigger { id, trigger }).await.is_err() {
                            break;
                        }
                    }
                    ToBackend::Drain => {
                        let _ = tx.send(Incoming::Drain).await;
                    }
                    ToBackend::Reply { id, result } => {
                        if let Some(waiter) = w.lock().expect("link waiters").remove(&id) {
                            let _ = waiter.send(result);
                        }
                    }
                    ToBackend::Realtime {
                        sub,
                        channel,
                        json,
                        at,
                    } => deliver(&sb, sub, RealtimeMessage { channel, json, at }),
                    ToBackend::Welcome(_) | ToBackend::Refused { .. } => {}
                }
            }
            // Calls still waiting won't get an answer, and subscriptions end (their readers
            // see the end, and can subscribe again on the next link).
            w.lock().expect("link waiters").clear();
            sb.lock().expect("link subscriptions").clear();
        });

        Ok((
            Self {
                out,
                waiters,
                subs,
                next: AtomicU64::new(1),
                welcome,
            },
            incoming,
        ))
    }

    /// Starts a realtime subscription to `channels` (`app:alerts`, `devices`,
    /// `mqtt:<project>/+/telemetry`); with `org`, only that organization's messages and unscoped
    /// ones. Its messages come on the receiver until [`Client::unsubscribe`] or the link ends.
    pub async fn subscribe(
        &self,
        channels: Vec<String>,
        org: Option<String>,
    ) -> Result<(u64, mpsc::Receiver<RealtimeMessage>)> {
        let sub = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(SUB_BUFFER);
        // Registered first: floord may send messages before its reply arrives.
        self.subs
            .lock()
            .expect("link subscriptions")
            .insert(sub, (tx, 0));
        match self.call(Call::Subscribe { sub, channels, org }).await {
            Ok(_) => Ok((sub, rx)),
            Err(e) => {
                self.subs.lock().expect("link subscriptions").remove(&sub);
                Err(e)
            }
        }
    }

    /// Ends a subscription; its receiver sees the end.
    pub async fn unsubscribe(&self, sub: u64) -> Result<()> {
        if self
            .subs
            .lock()
            .expect("link subscriptions")
            .remove(&sub)
            .is_some()
        {
            self.call(Call::Unsubscribe { sub }).await?;
        }
        Ok(())
    }

    async fn send(&self, msg: &ToFloor) -> Result<()> {
        self.out.send(encode(msg)?).await.map_err(|_| Error::Closed)
    }

    /// Started and ready: floord makes this backend the project's live one.
    pub async fn ready(&self) -> Result<()> {
        self.send(&ToFloor::Ready).await
    }

    /// Done with trigger `id`; an error is recorded and the trigger isn't sent again.
    pub async fn ack(&self, id: u64, result: std::result::Result<(), String>) -> Result<()> {
        self.send(&ToFloor::Ack {
            id,
            error: result.err(),
        })
        .await
    }

    pub async fn call(&self, call: Call) -> Result<Reply> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().expect("link waiters").insert(id, tx);
        if let Err(e) = self.send(&ToFloor::Call { id, call }).await {
            self.waiters.lock().expect("link waiters").remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(Ok(reply))) => Ok(reply),
            Ok(Ok(Err(e))) => Err(Error::Call(e)),
            Ok(Err(_)) => Err(Error::Closed),
            Err(_) => {
                self.waiters.lock().expect("link waiters").remove(&id);
                Err(Error::Timeout)
            }
        }
    }
}

/// One realtime message to its subscription. A reader that fell [`SUB_BUFFER`] behind misses
/// messages, then gets `_lagged` with how many before the next one that fits.
fn deliver(subs: &Subs, sub: u64, m: RealtimeMessage) {
    let mut subs = subs.lock().expect("link subscriptions");
    let Some((tx, missed)) = subs.get_mut(&sub) else {
        return;
    };
    if *missed > 0 && tx.capacity() >= 2 {
        let lagged = RealtimeMessage {
            channel: "_lagged".into(),
            json: format!("{{\"missed\":{missed}}}"),
            at: m.at,
        };
        if tx.try_send(lagged).is_ok() {
            *missed = 0;
        }
    }
    match tx.try_send(m) {
        Ok(()) => {}
        Err(mpsc::error::TrySendError::Full(_)) => *missed += 1,
        // The reader went away without unsubscribing: floord stops when it's told.
        Err(mpsc::error::TrySendError::Closed(_)) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A user as floord sent it before Auth organizations.
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct OldUser {
        sub: String,
        kind: String,
        org: Option<String>,
        roles: Vec<String>,
        device: Option<String>,
        email: Option<String>,
        name: Option<String>,
        expires_at: i64,
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum OldReply {
        Done,
        Delivered(u32),
        Command { id: String },
        Value(Option<Vec<u8>>),
        Text(Option<String>),
        Job { id: String },
        User(OldUser),
        Json(String),
    }

    #[derive(Serialize, Deserialize, Debug)]
    enum OldToBackend {
        Welcome(Welcome),
        Refused {
            reason: String,
        },
        Trigger {
            id: u64,
            trigger: Trigger,
        },
        Reply {
            id: u64,
            result: Result<OldReply, String>,
        },
        Drain,
    }

    #[test]
    fn users_cross_versions() {
        let new = User {
            sub: "u1".into(),
            kind: "user".into(),
            org: Some("gulberg".into()),
            roles: vec!["resident".into()],
            device: None,
            email: Some("a@b.pk".into()),
            name: Some("Ayesha".into()),
            expires_at: 1_900_000_000,
            org_id: Some("0193".into()),
            org_role: Some("admin".into()),
            org_permissions: vec!["sys:members:manage".into(), "gates:open".into()],
            email_verified: true,
        };
        // A new floord's reply, read by an older backend: the extra fields are ignored.
        let bytes = postcard::to_allocvec(&ToBackend::Reply {
            id: 7,
            result: Ok(Reply::User(Box::new(new.clone()))),
        })
        .unwrap();
        let old: OldToBackend = postcard::from_bytes(&bytes).unwrap();
        let OldToBackend::Reply {
            id: 7,
            result: Ok(OldReply::User(u)),
        } = old
        else {
            panic!("{old:?}")
        };
        assert_eq!(u.org.as_deref(), Some("gulberg"));
        assert_eq!(u.expires_at, 1_900_000_000);

        // An older floord's reply, read by a new backend: the new fields are empty.
        let bytes = postcard::to_allocvec(&OldToBackend::Reply {
            id: 8,
            result: Ok(OldReply::User(u)),
        })
        .unwrap();
        let read: ToBackend = postcard::from_bytes(&bytes).unwrap();
        let ToBackend::Reply {
            id: 8,
            result: Ok(Reply::User(u)),
        } = read
        else {
            panic!("{read:?}")
        };
        assert_eq!(u.name.as_deref(), Some("Ayesha"));
        assert_eq!(u.org_id, None);
        assert!(u.org_permissions.is_empty());
        assert!(!u.email_verified);

        // Same version both ways, and JSON by name.
        let bytes = postcard::to_allocvec(&new).unwrap();
        assert_eq!(postcard::from_bytes::<User>(&bytes).unwrap(), new);
        let json = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<User>(&json).unwrap(), new);
        let short: User =
            serde_json::from_str(r#"{"sub":"u","kind":"user","expires_at":1}"#).unwrap();
        assert_eq!(short.org_role, None);
    }

    #[test]
    fn frames_round_trip() {
        let msgs = vec![
            ToFloor::Hello(Hello {
                version: VERSION,
                token: "fl1_x".into(),
                triggers: vec![
                    TriggerSpec::Mqtt {
                        filter: "+/events".into(),
                    },
                    TriggerSpec::Device {
                        events: vec!["online".into()],
                    },
                    TriggerSpec::Every {
                        name: "sweep".into(),
                        millis: 2000,
                    },
                ],
                name: "sac api".into(),
                pid: 42,
            }),
            ToFloor::Ready,
            ToFloor::Ack {
                id: 7,
                error: Some("no lane".into()),
            },
            ToFloor::Call {
                id: 8,
                call: Call::MqttPublish {
                    topic: "dev-1/cmd".into(),
                    payload: vec![1, 2, 3],
                    retain: false,
                },
            },
        ];
        for m in msgs {
            let frame = encode(&m).unwrap();
            let len = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
            assert_eq!(len, frame.len() - 4);
            assert_eq!(decode::<ToFloor>(&frame[4..]).unwrap(), m);
        }
    }

    #[test]
    fn an_event_frame_is_small() {
        // The F0 gate event, as floord would send it.
        let payload =
            br#"{"event_id":"ev-1","lane_id":3,"device":"dev-2","plate":"LEB-4821","conf":0.91}"#
                .to_vec();
        let frame = encode(&ToBackend::Trigger {
            id: 123_456,
            trigger: Trigger::Mqtt {
                topic: "sac/dev-2/events".into(),
                payload: payload.clone(),
                retain: false,
            },
        })
        .unwrap();
        // The envelope adds a few bytes to the topic and payload.
        assert!(
            frame.len() < payload.len() + "sac/dev-2/events".len() + 16,
            "{}",
            frame.len()
        );
    }

    #[tokio::test]
    async fn too_large_frames_are_refused() {
        let mut bytes: &[u8] = &((MAX_FRAME as u32) + 1).to_be_bytes();
        assert!(matches!(
            read_frame(&mut bytes).await,
            Err(Error::TooLarge(_))
        ));
    }

    #[tokio::test]
    async fn client_handshake_triggers_and_calls() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        // A tiny floord: welcomes, sends one trigger, answers one call, checks the ack.
        let floord = tokio::spawn(async move {
            let (mut rd, mut wr) = tokio::io::split(b);
            let hello: ToFloor = decode(&read_frame(&mut rd).await.unwrap().unwrap()).unwrap();
            assert!(matches!(hello, ToFloor::Hello(ref h) if h.token == "t"));
            wr.write_all(
                &encode(&ToBackend::Welcome(Welcome {
                    version: VERSION,
                    project: "sac".into(),
                    deployment: None,
                }))
                .unwrap(),
            )
            .await
            .unwrap();
            wr.write_all(
                &encode(&ToBackend::Trigger {
                    id: 1,
                    trigger: Trigger::Tick { name: "t".into() },
                })
                .unwrap(),
            )
            .await
            .unwrap();
            let mut acked = false;
            while let Some(body) = read_frame(&mut rd).await.unwrap() {
                match decode::<ToFloor>(&body).unwrap() {
                    ToFloor::Call { id, .. } => {
                        wr.write_all(
                            &encode(&ToBackend::Reply {
                                id,
                                result: Ok(Reply::Delivered(2)),
                            })
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    ToFloor::Ack { id: 1, error: None } => {
                        acked = true;
                        break;
                    }
                    _ => {}
                }
            }
            acked
        });

        let hello = Hello {
            version: VERSION,
            token: "t".into(),
            triggers: vec![],
            name: "test".into(),
            pid: 1,
        };
        let (client, mut incoming) = Client::start(a, hello).await.unwrap();
        assert_eq!(client.welcome.project, "sac");
        let Some(Incoming::Trigger { id, trigger }) = incoming.recv().await else {
            panic!("no trigger")
        };
        assert_eq!(trigger, Trigger::Tick { name: "t".into() });
        let reply = client
            .call(Call::RealtimePublish {
                channel: "app:x".into(),
                json: "{}".into(),
            })
            .await
            .unwrap();
        assert_eq!(reply, Reply::Delivered(2));
        client.ack(id, Ok(())).await.unwrap();
        assert!(floord.await.unwrap());
    }
}
