//! What a backend's calls do: Floor's modules, in process, for the backend's own project.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor::api::{
    ChatRequest, Claim, CreateCamera, CreateClaimCodes, CreateLease, DeviceClaim,
    DeviceTokenRequest, DownloadUrlRequest, Enqueue, FailJob, Lease, PatchConfig, PutCron,
    SendCommand, SendMessage, UploadUrlRequest,
};
use floor::link::{Call, Reply, User};
use floor_core::SecretBox;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{CronSpec, JobRef, Who};

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A job claimed for a backend.
#[derive(Debug, Clone)]
pub struct ClaimedJob {
    pub job: JobRef,
    pub json: String,
    pub attempt: u32,
    /// Its queue won't retry it if this attempt fails.
    pub last: bool,
    /// How many attempts its queue makes.
    pub tries: u32,
    /// Since when it could have been claimed, when that's known.
    pub due: Option<time::OffsetDateTime>,
}

/// How long a backend has for a job before its queue gives it to someone else.
pub const JOB_LEASE_SECS: u32 = 300;

/// The engine's view of the rest of floord (a fake one in tests).
pub trait Services: Send + Sync + 'static {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>>;

    /// Whether `project` is still the project `id`, not deleted and not another by its name. An
    /// error when that can't be told now.
    fn is_project<'a>(&'a self, project: &'a str, id: Uuid) -> BoxFut<'a, Result<bool, String>>;

    /// Device events for `project` as they happen: (`online`, the hub's JSON). `None` when
    /// there's no realtime hub.
    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>>;

    /// The project's events as they happen. `None` when nothing emits them.
    fn project_events(
        &self,
        _project: &str,
    ) -> Option<mpsc::UnboundedReceiver<crate::ProjectEvent>> {
        None
    }

    /// The organizations (slugs) of those of `devices` that are in one, from the registry.
    fn device_orgs<'a>(
        &'a self,
        _who: &'a Who,
        _devices: &'a [String],
    ) -> BoxFut<'a, Result<HashMap<String, String>, String>> {
        Box::pin(async { Ok(HashMap::new()) })
    }

    /// The id of one of the project's organizations, by its id or slug.
    fn org_id<'a>(&'a self, _who: &'a Who, org: &'a str) -> BoxFut<'a, Result<String, String>> {
        Box::pin(async move { Ok(org.to_owned()) })
    }

    /// The public keys Floor signs tokens with, as a JWKS document.
    fn jwks(&self) -> BoxFut<'_, Result<Value, String>> {
        Box::pin(async { Ok(json!({ "keys": [] })) })
    }

    /// Who Floor's tokens say they're from.
    fn issuer(&self) -> String {
        String::new()
    }

    /// Adds a job, as [`Call::Enqueue`] does but with everything the API takes; its id.
    fn enqueue<'a>(
        &'a self,
        who: &'a Who,
        queue: &'a str,
        job: Enqueue,
    ) -> BoxFut<'a, Result<String, String>> {
        Box::pin(async move {
            let call = Call::Enqueue {
                queue: queue.to_owned(),
                json: job.payload.to_string(),
                delay_secs: job.delay_secs,
            };
            match self.call(who, call).await? {
                Reply::Job { id } => Ok(id),
                _ => Ok(String::new()),
            }
        })
    }

    /// Up to `limit` ready jobs from `queue`, waiting a while for one.
    fn claim_jobs<'a>(
        &'a self,
        _project: &'a str,
        _queue: &'a str,
        _limit: u32,
    ) -> BoxFut<'a, Result<Vec<ClaimedJob>, String>> {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            Err("queues aren't available".into())
        })
    }

    /// Makes the project's backend cron entries (`floor.<name>`) exactly `crons`.
    fn sync_cron<'a>(
        &'a self,
        _project: &'a str,
        _crons: &'a [CronSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    /// Makes the project's declared realtime channels exactly `channels` (a version went live).
    fn sync_channels<'a>(
        &'a self,
        _project: &'a str,
        _channels: &'a [crate::ChannelSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    /// The engine started as `boot`: whatever earlier runs' connections held is let go.
    fn engine_started<'a>(&'a self, _boot: &'a str) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }

    /// A backend's link closed: its locks are let go.
    fn link_closed<'a>(&'a self, _who: &'a Who) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }

    /// The project's realtime messages as they're published, for a backend's subscription.
    /// `None` when there's no hub.
    fn realtime(
        &self,
        _project: &str,
    ) -> Option<tokio::sync::broadcast::Receiver<std::sync::Arc<floor_realtime::hub::Msg>>> {
        None
    }

    /// Completes the job, or (with an error) fails it so its queue retries it.
    fn finish_job<'a>(
        &'a self,
        _project: &'a str,
        _job: JobRef,
        _error: Option<String>,
    ) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }

    /// Fails the job for good: its handler refused it, so trying again won't help.
    fn reject_job<'a>(&'a self, project: &'a str, job: JobRef, why: String) -> BoxFut<'a, ()> {
        self.finish_job(project, job, Some(why))
    }

    /// Hands back a claimed job that nothing ran: it can be claimed again after `after`, and this
    /// claim doesn't count as one of its attempts.
    fn release_job<'a>(
        &'a self,
        project: &'a str,
        job: JobRef,
        _after: Duration,
        why: String,
    ) -> BoxFut<'a, ()> {
        self.finish_job(project, job, Some(why))
    }
}

/// floord's modules.
pub struct FloorServices {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub realtime: floor_realtime::RealtimeState,
    pub data: Option<floor_data::DataState>,
    pub jobs: Option<floor_jobs::JobsState>,
    pub notify: Option<floor_notify::NotifyState>,
    pub ai: Option<floor_ai::AiState>,
    pub media: Option<floor_media::MediaState>,
    pub webhooks: Option<floor_webhooks::WebhooksState>,
    /// Each project's own users (`cx.grant`, `cx.person`, `cx.disable_person`).
    pub auth: Option<floor_auth::AuthState>,
    pub orgs: OrgNames,
}

/// Organizations' slugs by id, kept for a minute: every device event names its device's.
#[derive(Default)]
pub struct OrgNames(Mutex<HashMap<String, (String, Instant)>>);

impl OrgNames {
    const KEEP: Duration = Duration::from_secs(60);
    const MOST: usize = 10_000;

    fn get(&self, id: &str) -> Option<String> {
        let all = self.0.lock().expect("org names");
        all.get(id)
            .filter(|(_, at)| at.elapsed() < Self::KEEP)
            .map(|(slug, _)| slug.clone())
    }

    fn put(&self, id: String, slug: String) {
        let mut all = self.0.lock().expect("org names");
        if all.len() >= Self::MOST {
            all.retain(|_, (_, at)| at.elapsed() < Self::KEEP);
        }
        if all.len() < Self::MOST {
            all.insert(id, (slug, Instant::now()));
        }
    }
}

/// A person's access, as a backend gives it (`floor::Access`).
#[derive(serde::Deserialize)]
struct AccessInput {
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    org: Option<String>,
    role: Option<String>,
}

/// A failed call's answer: `<kind>: <message>` for refusals (`invalid`, `not_found`,
/// `conflict`, `forbidden`, `unauthorized`, `too_many`), which the backend's crate reads back as
/// a 400, 404, 409, 403, 401 or 429; anything else is Floor failing.
fn msg(e: floor_core::Error) -> String {
    use floor_core::Error as E;
    match e {
        E::Internal(e) => {
            tracing::warn!(error = %e, "a backend's call failed");
            "internal error".into()
        }
        E::Invalid(m) => format!("invalid: {m}"),
        E::NotFound(m) => format!("not_found: {m}"),
        E::Conflict(m) => format!("conflict: {m}"),
        E::Forbidden(m) => format!("forbidden: {m}"),
        E::Unauthorized => "unauthorized: unauthorized".into(),
        E::TooManyRequests(m) => format!("too_many: {m}"),
        other => other.to_string(),
    }
}

fn ttl(secs: Option<u64>) -> Option<i64> {
    secs.map(|t| t.min(i64::MAX as u64) as i64)
}

fn json_arg(s: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(s).map_err(|e| format!("{what} isn't JSON: {e}"))
}

fn input<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(s).map_err(|e| format!("{what}: {e}"))
}

fn json_reply(v: &impl serde::Serialize) -> Result<Reply, String> {
    serde_json::to_string(v)
        .map(Reply::Json)
        .map_err(|e| format!("encoding the answer: {e}"))
}

/// Who did it, in Floor's logs: the backend's deployment.
fn lease_id(id: &str) -> Result<uuid::Uuid, String> {
    id.parse().map_err(|_| format!("{id:?} isn't a lease id"))
}

/// A file's id from `message.received`'s `media.id`; anything else is no file at all.
fn media_id(id: &str) -> Result<uuid::Uuid, String> {
    id.parse()
        .map_err(|_| "not_found: no such file in this project".to_owned())
}

fn actor(who: &Who) -> String {
    format!(
        "backend:{}",
        who.deployment.as_deref().unwrap_or(who.project.as_str())
    )
}

impl FloorServices {
    /// A backend's audit entry, into the project's audit log beside the API's own.
    async fn audit(&self, who: &Who, e: floor::link::AuditEntry) -> Result<(), String> {
        let cap = |s: Option<String>, n: usize| s.map(|v| v.chars().take(n).collect::<String>());
        if e.action.trim().is_empty() {
            return Err("invalid: an audit entry needs an action".into());
        }
        let details: Option<Value> = match e.details.as_deref() {
            Some(d) if d.len() > 4096 => {
                return Err("invalid: audit details are at most 4 KiB of JSON".into());
            }
            Some(d) => Some(json_arg(d, "the audit details")?),
            None => None,
        };
        let action = e.action.chars().take(200).collect::<String>();
        let (method, route) = match action.split_once(' ') {
            Some((m, r)) if m.chars().all(|c| c.is_ascii_uppercase()) && r.starts_with('/') => {
                (m.to_owned(), r.to_owned())
            }
            _ => ("-".to_owned(), "-".to_owned()),
        };
        let mut target = cap(e.target, 200).unwrap_or_default();
        if let Some(org) = cap(e.org_id, 100) {
            target = if target.is_empty() {
                format!("org:{org}")
            } else {
                format!("{target} (org:{org})")
            };
        }
        sqlx::query(
            "INSERT INTO ops.audit
                (actor, action, method, route, target, project, client, ip, status, request_id,
                 details)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(cap(e.actor, 200).unwrap_or_else(|| actor(who)))
        .bind(&action)
        .bind(method)
        .bind(route)
        .bind(target)
        .bind(&who.project)
        .bind(actor(who))
        .bind(cap(e.ip, 64))
        .bind(i32::from(e.status.unwrap_or(200)))
        .bind(cap(e.request_id, 100))
        .bind(details)
        .execute(&self.db)
        .await
        .map_err(|e| msg(e.into()))?;
        Ok(())
    }

    async fn run(&self, who: &Who, call: Call) -> Result<Reply, String> {
        let project = who.project.as_str();
        match call {
            Call::RealtimePublish { channel, json } => {
                if channel
                    .strip_prefix("app:")
                    .is_none_or(|n| n.is_empty() || n.len() > 100)
                {
                    return Err("backends publish on app:<name> channels".into());
                }
                let data = json_arg(&json, "the message")?;
                Ok(Reply::Delivered(
                    self.realtime.hub.publish(project, channel, data) as u32,
                ))
            }
            Call::MqttPublish {
                topic,
                payload,
                retain,
            } => {
                let topic = if topic.starts_with(&format!("{project}/")) {
                    topic
                } else {
                    format!("{project}/{topic}")
                };
                if !floor_mqtt::topic::valid_name(&topic) {
                    return Err(format!("{topic:?} isn't a topic name"));
                }
                // A ring tells the device where to open a shell to: only Floor sends one.
                if floor_realtime::connect::is_ring(&topic) {
                    return Err("only Floor rings a device for a Connect session".into());
                }
                self.realtime
                    .bridge
                    .publish_for_backend(&topic, &payload, retain)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::DeviceCommand {
                device,
                name,
                args,
                timeout_secs,
            } => {
                let input = SendCommand {
                    name,
                    args: json_arg(&args, "the command's args")?,
                    timeout_secs,
                };
                let actor = format!("backend:{}", who.deployment.as_deref().unwrap_or(project));
                let (cmd, topic, message) = floor_devices::control::create_command(
                    &self.db, project, &device, input, &actor,
                )
                .await
                .map_err(msg)?;
                if let Err(e) = self.realtime.bridge.publish(&topic, &message, false).await {
                    let _ = floor_devices::control::mark_unsent(
                        &self.db,
                        cmd.id,
                        "not sent: Floor wasn't connected to the broker",
                    )
                    .await;
                    return Err(msg(e));
                }
                self.realtime.hub.publish(
                    project,
                    "devices".into(),
                    json!({ "type": "device.command", "command": cmd }),
                );
                Ok(Reply::Command {
                    id: cmd.id.to_string(),
                })
            }
            Call::KvGet { key } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                match floor_data::kv::get(data, project, &key).await {
                    Ok(e) => Ok(Reply::Value(Some(e.value))),
                    Err(floor_core::Error::NotFound(_)) => Ok(Reply::Value(None)),
                    Err(e) => Err(msg(e)),
                }
            }
            Call::KvSet {
                key,
                value,
                ttl_secs,
            } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                floor_data::kv::put(
                    data,
                    project,
                    &key,
                    &value,
                    None,
                    ttl_secs.map(|t| t.min(i64::MAX as u64) as i64),
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::KvDelete { key } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                floor_data::kv::delete(data, project, &key)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::Enqueue {
                queue,
                json,
                delay_secs,
            } => {
                let jobs = self.jobs.as_ref().ok_or("queues aren't available")?;
                let payload = json_arg(&json, "the payload")?;
                let e = floor_jobs::queues::enqueue(
                    jobs,
                    project,
                    &queue,
                    Enqueue {
                        payload,
                        delay_secs,
                        max_attempts: None,
                        dedupe_key: None,
                    },
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Job {
                    id: e.job.id.to_string(),
                })
            }
            Call::Secret { name } => {
                let v = floor_core::secrets::reveal(&self.db, &self.secrets, who.project_id, &name)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Text(v))
            }
            Call::VerifyUser { token } => self
                .verify_user(who, &token)
                .await
                .map(|u| Reply::User(Box::new(u))),
            Call::Notify { json } => {
                let notify = self.notify.as_ref().ok_or("messages aren't available")?;
                let body: SendMessage = input(&json, "the message")?;
                let (m, _) = floor_notify::messages::send(notify, project, body, &actor(who))
                    .await
                    .map_err(msg)?;
                json_reply(&m)
            }
            Call::BlobUploadUrl { json } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                let req: UploadUrlRequest = input(&json, "the upload")?;
                json_reply(
                    &floor_data::blob::upload_url(data, project, req)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::BlobDownloadUrl { json } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                let req: DownloadUrlRequest = input(&json, "the download")?;
                json_reply(
                    &floor_data::blob::download_url(data, project, req)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::BlobDelete { key } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                floor_data::blob::delete(data, project, &key, &actor(who))
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::DeviceGet { device } => {
                let id: Option<uuid::Uuid> = sqlx::query_scalar(
                    "SELECT d.id FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
                     WHERE p.slug = $1 AND d.hardware_id = $2",
                )
                .bind(project)
                .bind(&device)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| msg(e.into()))?;
                let id = id.ok_or_else(|| {
                    format!("not_found: no device {device:?} in project {project:?}")
                })?;
                json_reply(
                    &floor_devices::registry::get(&self.db, id)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::DeviceConfig { device, json } => {
                let patch: PatchConfig = input(&json, "the config change")?;
                json_reply(
                    &self
                        .realtime
                        .patch_device_config(project, &device, patch, &actor(who))
                        .await
                        .map_err(msg)?,
                )
            }
            Call::AiChat { json } => {
                let ai = self.ai.as_ref().ok_or("AI isn't available")?;
                let req: ChatRequest = input(&json, "the chat request")?;
                json_reply(&ai.chat(project, req, &actor(who)).await.map_err(msg)?)
            }
            Call::AiOcr { .. } => Err("invalid: Floor no longer reads text in images (OCR)".into()),
            Call::DeviceList { status } => {
                if let Some(s) = &status
                    && !["pending", "active", "revoked"].contains(&s.as_str())
                {
                    return Err(format!(
                        "{s:?} isn't a device status (pending, active, revoked)"
                    ));
                }
                json_reply(
                    &floor_devices::registry::list(&self.db, Some(project), status.as_deref())
                        .await
                        .map_err(msg)?,
                )
            }
            Call::DeviceApprove {
                device,
                fingerprint,
            } => {
                let id = self.device_id(project, &device).await?;
                json_reply(
                    &floor_devices::registry::approve(
                        &self.db,
                        id,
                        fingerprint.as_deref(),
                        &actor(who),
                    )
                    .await
                    .map_err(msg)?,
                )
            }
            Call::DeviceRevoke { device } => {
                let id = self.device_id(project, &device).await?;
                json_reply(
                    &floor_devices::registry::revoke(&self.db, id, &actor(who))
                        .await
                        .map_err(msg)?,
                )
            }
            Call::DeviceClaimCodes { json } => {
                let req: CreateClaimCodes = input(&json, "the claim codes")?;
                let made = floor_devices::codes::create(&self.db, project, req, &actor(who))
                    .await
                    .map_err(msg)?;
                json_reply(&json!({ "codes": made.codes }))
            }
            Call::CameraList => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                json_reply(
                    &floor_media::cameras::list(media, Some(project))
                        .await
                        .map_err(msg)?,
                )
            }
            Call::LeaseOpen { json } => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                let mut req: CreateLease = input(&json, "the lease")?;
                // A lease that never lapses is for operators' walls, not a product's viewers.
                req.pinned = false;
                json_reply(
                    &floor_media::leases::create(media, project, req, &actor(who))
                        .await
                        .map_err(msg)?,
                )
            }
            Call::LeaseRenew { id } => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                let id = lease_id(&id)?;
                json_reply(
                    &floor_media::leases::renew(media, project, id)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::LeaseEnd { id } => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                floor_media::leases::end(media, project, lease_id(&id)?)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::UserAccess { json } => {
                let a: AccessInput = input(&json, "the access")?;
                json_reply(&self.grant(who, a).await?)
            }
            Call::CameraRegister { json } => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                let cam: CreateCamera = input(&json, "the camera")?;
                // The device must be this project's; the media module looks it up in `project`.
                json_reply(
                    &floor_media::cameras::create(media, project, cam)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::CameraRemove { name } => {
                let media = self.media.as_ref().ok_or("cameras aren't available")?;
                floor_media::cameras::delete(media, project, &name)
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::DeviceClaim { json } => {
                let mut v = json_arg(&json, "the claim")?;
                // Always for the backend's own project, whatever the device sent.
                v["project"] = Value::String(project.to_owned());
                let claim: DeviceClaim =
                    serde_json::from_value(v).map_err(|e| format!("the claim: {e}"))?;
                let r = floor_devices::protocol::claim(&self.db, claim)
                    .await
                    .map_err(msg)?;
                json_reply(&r)
            }
            Call::DeviceToken { json, audience } => {
                let req: DeviceTokenRequest = input(&json, "the token request")?;
                if let Some(a) = &audience
                    && (a.len() > 500 || !(a.starts_with("https://") || a.starts_with("http://")))
                {
                    return Err("audience is the backend's token URL (http or https)".into());
                }
                match floor_devices::protocol::token_refusable(
                    &self.realtime.identity,
                    req,
                    Some(floor_devices::protocol::ForBackend {
                        project,
                        audience: audience.as_deref(),
                    }),
                )
                .await
                .map_err(msg)?
                {
                    Ok(t) => json_reply(&t),
                    // The backend's crate reads the code back as a typed refusal.
                    Err(r) => Err(format!("device:{}: {}", r.code(), r.message())),
                }
            }
            Call::BlobGet { key } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                match floor_data::blob::get_small(data, project, &key)
                    .await
                    .map_err(msg)?
                {
                    Some(o) => Ok(Reply::Blob {
                        body: o.body,
                        content_type: o.content_type,
                        etag: o.etag,
                    }),
                    None => Ok(Reply::Value(None)),
                }
            }
            Call::BlobPut {
                key,
                body,
                content_type,
            } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                floor_data::blob::put_small(data, project, &key, body, content_type.as_deref())
                    .await
                    .map_err(msg)?;
                Ok(Reply::Done)
            }
            Call::BlobHead { key } => {
                let data = self.data.as_ref().ok_or("blob storage isn't available")?;
                json_reply(
                    &floor_data::blob::head(data, project, &key)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::KvSetNx {
                key,
                value,
                ttl_secs,
            } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                let done = floor_data::kv::put_if(
                    data,
                    project,
                    &key,
                    &value,
                    None,
                    ttl(ttl_secs),
                    floor_data::kv::Expect::Absent,
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Flag(done.is_some()))
            }
            Call::KvCas {
                key,
                expected,
                value,
                ttl_secs,
            } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                let done = match value {
                    Some(v) => floor_data::kv::put_if(
                        data,
                        project,
                        &key,
                        &v,
                        None,
                        ttl(ttl_secs),
                        floor_data::kv::Expect::Value(&expected),
                    )
                    .await
                    .map_err(msg)?
                    .is_some(),
                    None => floor_data::kv::delete_if(data, project, &key, &expected)
                        .await
                        .map_err(msg)?,
                };
                Ok(Reply::Flag(done))
            }
            Call::KvIncr { key, by, ttl_secs } => {
                let data = self.data.as_ref().ok_or("KV isn't available")?;
                Ok(Reply::Number(
                    floor_data::kv::incr(data, project, &key, by, ttl(ttl_secs))
                        .await
                        .map_err(msg)?,
                ))
            }
            Call::Lock {
                name,
                ttl_ms,
                wait_ms,
            } => {
                if who.link.is_empty() {
                    return Err("locks need a backend's link".into());
                }
                let token = floor_data::coord::lock(
                    &self.db,
                    who.project_id,
                    &name,
                    &who.link,
                    std::time::Duration::from_millis(ttl_ms),
                    std::time::Duration::from_millis(wait_ms),
                )
                .await
                .map_err(msg)?;
                Ok(Reply::Lock(token))
            }
            Call::LockRenew {
                name,
                token,
                ttl_ms,
            } => Ok(Reply::Flag(
                floor_data::coord::renew(
                    &self.db,
                    who.project_id,
                    &name,
                    token,
                    std::time::Duration::from_millis(ttl_ms),
                )
                .await
                .map_err(msg)?,
            )),
            Call::Unlock { name, token } => Ok(Reply::Flag(
                floor_data::coord::unlock(&self.db, who.project_id, &name, token)
                    .await
                    .map_err(msg)?,
            )),
            Call::RateLimit {
                key,
                limit,
                window_ms,
                cost,
            } => json_reply(
                &floor_data::coord::rate_limit(
                    &self.db,
                    who.project_id,
                    &key,
                    limit,
                    window_ms,
                    cost,
                )
                .await
                .map_err(msg)?,
            ),
            Call::RealtimePublishIn { channel, org, json } => {
                if channel
                    .strip_prefix("app:")
                    .is_none_or(|n| n.is_empty() || n.len() > 100)
                {
                    return Err("backends publish on app:<name> channels".into());
                }
                if org.is_empty() || org.len() > 100 {
                    return Err("invalid: name the organization by its id".into());
                }
                let data = json_arg(&json, "the message")?;
                Ok(Reply::Delivered(
                    self.realtime.hub.publish_in(project, channel, &org, data) as u32,
                ))
            }
            // The engine's connection handles these itself (it holds the subscriptions).
            Call::Subscribe { .. } | Call::Unsubscribe { .. } => {
                Err("subscriptions go through the backend's link".into())
            }
            Call::DeviceSetOrg { device, org } => json_reply(
                &self
                    .realtime
                    .set_device_org(project, &device, org.as_deref(), &actor(who))
                    .await
                    .map_err(msg)?,
            ),
            Call::DeviceListIn { status, org } => {
                let org = floor_devices::registry::org_id(&self.db, who.project_id, &org)
                    .await
                    .map_err(msg)?;
                json_reply(
                    &floor_devices::registry::list_in_org(
                        &self.db,
                        project,
                        org,
                        status.as_deref(),
                    )
                    .await
                    .map_err(msg)?,
                )
            }
            Call::Audit { json } => {
                let e: floor::link::AuditEntry = input(&json, "the audit entry")?;
                self.audit(who, e).await?;
                Ok(Reply::Done)
            }
            Call::UserGet { email } => json_reply(&self.person(project, &email).await?),
            Call::UserStatus { email, active } => {
                json_reply(&self.set_status(who, &email, active).await?)
            }
            Call::MediaInfo { id } => {
                let notify = self.notify.as_ref().ok_or("messages aren't available")?;
                let id = media_id(&id)?;
                json_reply(
                    &floor_notify::media::info(notify, project, id)
                        .await
                        .map_err(msg)?,
                )
            }
            Call::MediaRead { id, offset, len } => {
                let notify = self.notify.as_ref().ok_or("messages aren't available")?;
                let id = media_id(&id)?;
                let bytes = floor_notify::media::read(notify, project, id, offset, u64::from(len))
                    .await
                    .map_err(msg)?;
                Ok(Reply::Value(Some(bytes)))
            }
        }
    }

    async fn device_id(&self, project: &str, device: &str) -> Result<uuid::Uuid, String> {
        let id: Option<uuid::Uuid> = sqlx::query_scalar(
            "SELECT d.id FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
             WHERE p.slug = $1 AND d.hardware_id = $2",
        )
        .bind(project)
        .bind(device)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| msg(e.into()))?;
        id.ok_or_else(|| format!("not_found: no device {device:?} in project {project:?}"))
    }

    fn auth(&self) -> Result<&floor_auth::AuthState, String> {
        self.auth
            .as_ref()
            .ok_or_else(|| "Auth isn't available".to_string())
    }

    /// Disables or enables one of the project's own users (Auth).
    async fn set_status(&self, who: &Who, email: &str, active: bool) -> Result<Value, String> {
        let u = floor_auth::backend::set_status(
            self.auth()?,
            who.project.as_str(),
            email,
            active,
            &actor(who),
        )
        .await
        .map_err(msg)?;
        Ok(person_json(&u))
    }

    /// One of the project's own users by email; null when the project has no such user.
    async fn person(&self, project: &str, email: &str) -> Result<Value, String> {
        Ok(floor_auth::backend::person(self.auth()?, project, email)
            .await
            .map_err(msg)?
            .map_or(Value::Null, |u| person_json(&u)))
    }

    /// Gives one of the project's users `role` (or none); makes the account, with an invite
    /// link the backend sends, when the project doesn't have them yet.
    async fn grant(&self, who: &Who, a: AccessInput) -> Result<Value, String> {
        let email = a.email.trim().to_lowercase();
        let g = floor_auth::backend::grant(
            self.auth()?,
            who.project.as_str(),
            floor_auth::backend::Grant {
                email: email.clone(),
                name: a.name,
                org: a.org,
                role: a.role,
            },
            &actor(who),
        )
        .await
        .map_err(msg)?;
        Ok(match g.user {
            None => json!({ "user_id": "", "email": email, "role": null, "status": "none" }),
            Some(u) => json!({
                "user_id": u.id.to_string(),
                "email": u.email,
                "role": u.role,
                "status": u.status,
                "invite_url": g.invite_url,
            }),
        })
    }

    /// A bearer token, checked the way Floor checks product tokens: signed by Floor, unexpired,
    /// for this project, a user's access token or a service client's.
    async fn verify_user(&self, who: &Who, token: &str) -> Result<User, String> {
        let unauthorized = || "the token isn't valid for this project".to_string();
        let identity = &self.realtime.identity;
        let claims = floor_identity::keys::verify(&identity.db, token, &identity.issuer)
            .await
            .map_err(|_| unauthorized())?;
        if claims["project"].as_str() != Some(who.project.as_str()) {
            return Err(unauthorized());
        }
        let expires_at = claims["exp"].as_i64().ok_or_else(unauthorized)?;
        if expires_at <= time::OffsetDateTime::now_utc().unix_timestamp() {
            return Err(unauthorized());
        }
        let text = |k: &str| claims[k].as_str().map(str::to_owned);
        let kind = match claims["token_use"].as_str() {
            Some("access") => "user",
            Some("service") => "service",
            // A device of this project, by its Floor device token (sub `device:<id>`).
            Some("device") => "device",
            _ => return Err(unauthorized()),
        };
        // A device's organization is its registry entry's, not a claim: devices move.
        let (mut org, mut org_id) = (text("org"), text("org_id"));
        if kind == "device" {
            let row: Option<(Option<uuid::Uuid>, Option<String>)> = sqlx::query_as(
                "SELECT d.org_id, o.slug FROM devices.devices d
                   LEFT JOIN auth.orgs o ON o.id = d.org_id
                  WHERE d.project_id = $1 AND d.hardware_id = $2",
            )
            .bind(who.project_id)
            .bind(claims["hardware_id"].as_str().unwrap_or_default())
            .fetch_optional(&self.db)
            .await
            .map_err(|e| msg(e.into()))?;
            if let Some((id, slug)) = row {
                org_id = id.map(|i| i.to_string());
                org = slug;
            }
        }
        // What their organization role allows is read now, not from the token: taking a
        // permission away, or giving it back, reaches people without waiting for their next one.
        let org_permissions = match text("org_role") {
            Some(role) if kind == "user" => {
                floor_auth::orgs::role_permissions(&self.db, who.project_id, &role)
                    .await
                    .map_err(msg)?
            }
            _ => Vec::new(),
        };
        Ok(User {
            sub: text("sub").ok_or_else(unauthorized)?,
            kind: kind.into(),
            org,
            roles: claims["roles"]
                .as_array()
                .map(|r| {
                    r.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            device: if kind == "device" {
                Some(text("hardware_id").ok_or_else(unauthorized)?)
            } else {
                None
            },
            email: text("email"),
            name: text("name"),
            expires_at,
            org_id,
            org_role: text("org_role"),
            org_permissions,
            email_verified: claims["email_verified"].as_bool().unwrap_or_default(),
        })
    }
}

impl Services for FloorServices {
    fn call<'a>(&'a self, who: &'a Who, call: Call) -> BoxFut<'a, Result<Reply, String>> {
        Box::pin(self.run(who, call))
    }

    fn is_project<'a>(&'a self, project: &'a str, id: Uuid) -> BoxFut<'a, Result<bool, String>> {
        Box::pin(async move {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM core.projects WHERE id = $1 AND slug = $2)",
            )
            .bind(id)
            .bind(project)
            .fetch_one(&self.db)
            .await
            .map_err(|e| e.to_string())
        })
    }

    fn sync_channels<'a>(
        &'a self,
        project: &'a str,
        channels: &'a [crate::ChannelSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let list = channels
                .iter()
                .map(|c| floor_realtime::access::ChannelAccess {
                    name: c.name.clone(),
                    roles: c.roles.clone(),
                    permission: c.permission.clone(),
                    org: c.org,
                    from_settings: false,
                })
                .collect();
            floor_realtime::access::set_channels(&self.realtime, project, list)
                .await
                .map_err(msg)
        })
    }

    fn engine_started<'a>(&'a self, boot: &'a str) -> BoxFut<'a, ()> {
        Box::pin(async move {
            match floor_data::coord::unlock_stale_engines(&self.db, boot).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(locks = n, "let go of locks held before floord restarted"),
                Err(e) => tracing::warn!(error = %e, "letting go of stale locks failed"),
            }
        })
    }

    fn link_closed<'a>(&'a self, who: &'a Who) -> BoxFut<'a, ()> {
        Box::pin(async move {
            if who.link.is_empty() {
                return;
            }
            match floor_data::coord::unlock_holder(&self.db, &who.link).await {
                Ok(0) => {}
                Ok(n) => {
                    tracing::info!(project = %who.project, locks = n, "a backend went away: its locks are free")
                }
                Err(e) => {
                    tracing::warn!(project = %who.project, error = %e, "freeing a backend's locks failed")
                }
            }
        })
    }

    fn realtime(
        &self,
        project: &str,
    ) -> Option<tokio::sync::broadcast::Receiver<std::sync::Arc<floor_realtime::hub::Msg>>> {
        Some(self.realtime.hub.subscribe(project))
    }

    fn device_orgs<'a>(
        &'a self,
        who: &'a Who,
        devices: &'a [String],
    ) -> BoxFut<'a, Result<HashMap<String, String>, String>> {
        Box::pin(async move {
            let hub = &self.realtime.hub;
            if !hub.knows_device_orgs() {
                // Just started: the hub hasn't read them yet, and "no organization" would be
                // wrong for devices that have one.
                let rows: Vec<(String, String)> = sqlx::query_as(
                    "SELECT d.hardware_id, o.slug FROM devices.devices d
                       JOIN auth.orgs o ON o.id = d.org_id
                      WHERE d.project_id = $1 AND d.hardware_id = ANY($2)",
                )
                .bind(who.project_id)
                .bind(devices)
                .fetch_all(&self.db)
                .await
                .map_err(|e| msg(e.into()))?;
                return Ok(rows.into_iter().collect());
            }
            // The hub hears of a move at once; only the organizations' names are kept a while.
            let ids: Vec<(&String, String)> = devices
                .iter()
                .filter_map(|d| Some((d, hub.device_org(&who.project, d)?.to_string())))
                .collect();
            let mut names: HashMap<&str, String> = HashMap::new();
            let mut unknown: Vec<uuid::Uuid> = Vec::new();
            for (_, id) in &ids {
                if names.contains_key(id.as_str()) {
                    continue;
                }
                match self.orgs.get(id) {
                    Some(slug) => {
                        names.insert(id, slug);
                    }
                    None => unknown.extend(id.parse::<uuid::Uuid>()),
                }
            }
            if !unknown.is_empty() {
                unknown.sort_unstable();
                unknown.dedup();
                let rows: Vec<(uuid::Uuid, String)> =
                    sqlx::query_as("SELECT id, slug FROM auth.orgs WHERE id = ANY($1)")
                        .bind(&unknown)
                        .fetch_all(&self.db)
                        .await
                        .map_err(|e| msg(e.into()))?;
                for (id, slug) in rows {
                    self.orgs.put(id.to_string(), slug.clone());
                    if let Some((_, key)) = ids.iter().find(|(_, i)| *i == id.to_string()) {
                        names.insert(key, slug);
                    }
                }
            }
            Ok(ids
                .iter()
                .filter_map(|(d, id)| Some(((*d).clone(), names.get(id.as_str())?.clone())))
                .collect())
        })
    }

    fn org_id<'a>(&'a self, who: &'a Who, org: &'a str) -> BoxFut<'a, Result<String, String>> {
        Box::pin(async move {
            floor_devices::registry::org_id(&self.db, who.project_id, org)
                .await
                .map(|id| id.to_string())
                .map_err(msg)
        })
    }

    fn jwks(&self) -> BoxFut<'_, Result<Value, String>> {
        Box::pin(async { floor_identity::keys::jwks(&self.db).await.map_err(msg) })
    }

    fn issuer(&self) -> String {
        self.realtime.identity.issuer.clone()
    }

    fn enqueue<'a>(
        &'a self,
        who: &'a Who,
        queue: &'a str,
        job: Enqueue,
    ) -> BoxFut<'a, Result<String, String>> {
        Box::pin(async move {
            let jobs = self.jobs.as_ref().ok_or("queues aren't available")?;
            floor_jobs::queues::enqueue(jobs, &who.project, queue, job)
                .await
                .map(|e| e.job.id.to_string())
                .map_err(msg)
        })
    }

    fn reject_job<'a>(&'a self, project: &'a str, job: JobRef, why: String) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let Some(jobs) = &self.jobs else { return };
            if let Err(e) = floor_jobs::queues::reject(jobs, project, job.id, job.lease, &why).await
            {
                tracing::warn!(project, job = %job.id, queue = %job.queue, error = %e, "failing a refused job failed");
            }
        })
    }

    fn release_job<'a>(
        &'a self,
        project: &'a str,
        job: JobRef,
        after: Duration,
        why: String,
    ) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let Some(jobs) = &self.jobs else { return };
            if let Err(e) =
                floor_jobs::queues::release(jobs, project, job.id, job.lease, after, &why).await
            {
                tracing::warn!(project, job = %job.id, queue = %job.queue, error = %e, "handing a job back to its queue failed");
            }
        })
    }

    fn project_events(
        &self,
        project: &str,
    ) -> Option<mpsc::UnboundedReceiver<crate::ProjectEvent>> {
        let mut live = self.webhooks.as_ref()?.listen();
        let (tx, rx) = mpsc::unbounded_channel();
        let project = project.to_owned();
        tokio::spawn(async move {
            loop {
                match live.recv().await {
                    Ok(e) if e.project == project => {
                        let e = crate::ProjectEvent::new(e.id, e.kind.clone(), e.at, &e.data);
                        if tx.send(e).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!(missed = n, "the engine fell behind on project events");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        Some(rx)
    }

    fn device_events(&self, project: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>> {
        let mut hub = self.realtime.hub.subscribe(project);
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                match hub.recv().await {
                    Ok(m) if m.channel == "devices" => {
                        let Some(kind) = m.data["type"]
                            .as_str()
                            .and_then(|t| t.strip_prefix("device."))
                        else {
                            continue;
                        };
                        if tx.send((kind.to_owned(), m.data.to_string())).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!(missed = n, "the engine fell behind on device events");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        Some(rx)
    }

    fn sync_cron<'a>(
        &'a self,
        project: &'a str,
        crons: &'a [CronSpec],
    ) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let Some(jobs) = &self.jobs else {
                return if crons.is_empty() {
                    Ok(())
                } else {
                    Err("cron isn't available".into())
                };
            };
            for c in crons {
                floor_jobs::cron::put(
                    jobs,
                    project,
                    &c.entry(),
                    PutCron {
                        schedule: c.schedule.clone(),
                        timezone: c.timezone.clone(),
                        queue: floor::link::cron_queue(&c.name),
                        payload: json!({ "cron": c.name }),
                        enabled: true,
                    },
                )
                .await
                .map_err(msg)?;
            }
            let keep: Vec<String> = crons.iter().map(CronSpec::entry).collect();
            for e in floor_jobs::cron::list(jobs, Some(project))
                .await
                .map_err(msg)?
            {
                if e.name.starts_with("floor.") && !keep.contains(&e.name) {
                    floor_jobs::cron::delete(jobs, project, &e.name)
                        .await
                        .map_err(msg)?;
                }
            }
            Ok(())
        })
    }

    fn claim_jobs<'a>(
        &'a self,
        project: &'a str,
        queue: &'a str,
        limit: u32,
    ) -> BoxFut<'a, Result<Vec<ClaimedJob>, String>> {
        Box::pin(async move {
            let Some(jobs) = &self.jobs else {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                return Err("queues aren't available".into());
            };
            let claimed = floor_jobs::queues::claim(
                jobs,
                project,
                queue,
                Claim {
                    limit: Some(limit.clamp(1, 100)),
                    lease_secs: Some(JOB_LEASE_SECS),
                    wait_secs: Some(20),
                },
            )
            .await
            .map_err(msg)?;
            Ok(claimed
                .into_iter()
                .map(|j| ClaimedJob {
                    job: JobRef {
                        id: j.id,
                        lease: j.lease_token,
                        queue: j.queue,
                    },
                    json: j.payload.to_string(),
                    attempt: j.attempt.max(1) as u32,
                    last: j.attempt >= j.max_attempts,
                    tries: j.max_attempts.max(1) as u32,
                    due: j.run_at,
                })
                .collect())
        })
    }

    fn finish_job<'a>(
        &'a self,
        project: &'a str,
        job: JobRef,
        error: Option<String>,
    ) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let Some(jobs) = &self.jobs else { return };
            let r = match error {
                None => floor_jobs::queues::complete(
                    jobs,
                    project,
                    job.id,
                    Lease {
                        lease_token: job.lease,
                        lease_secs: None,
                    },
                )
                .await
                .map(|_| ()),
                Some(error) => floor_jobs::queues::fail(
                    jobs,
                    project,
                    job.id,
                    FailJob {
                        lease_token: job.lease,
                        error,
                        retry_in_secs: None,
                    },
                )
                .await
                .map(|_| ()),
            };
            if let Err(e) = r {
                tracing::warn!(project, job = %job.id, queue = %job.queue, error = %e, "finishing a backend's job failed");
            }
        })
    }
}

/// A project's user as a backend sees it (`floor::services::Person`).
fn person_json(u: &floor::api::AuthUser) -> Value {
    json!({
        "user_id": u.id.to_string(),
        "email": u.email,
        "name": u.name,
        "status": u.status,
        "role": u.role,
        "org": u.org,
    })
}
