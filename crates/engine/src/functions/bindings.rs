//! The bindings: how a function calls Floor (docs/functions.md, "The bindings").
//!
//! floord opens one Unix socket per running instance and answers HTTP on it. Which socket a call
//! came in on says whose it is: there's no token to steal, and nothing a function sends can name
//! another project. The calls are the link's ([`crate::services`]), with JSON on both sides.
//!
//! One project can't use up floord: each kind of call has a rate per project, and only so many
//! run at once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use base64::Engine as _;
use bytes::Bytes;
use floor::api::Enqueue;
use floor::link::{Call, Reply};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::Version;
use crate::{ChannelSpec, EngineState, Services, Who};

/// The largest call: a KV value of almost 1 MiB, with room for how JSON escapes it.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Calls one project may have running at once; more wait a little.
const MAX_OPEN: usize = 64;
const OPEN_WAIT: Duration = Duration::from_secs(5);
/// Tries at a compare-and-set whose key keeps changing under it.
const CAS_TRIES: usize = 5;

/// What a project's functions may ask per second, by kind of call; twice that in a burst.
fn per_second(kind: &str) -> u32 {
    match kind {
        "kv" => 2_000,
        "realtime" | "mqtt" => 1_000,
        "devices" | "queues" | "locks" | "rate-limits" => 500,
        "commands" | "files" => 100,
        "secrets" => 50,
        "messages" => 20,
        _ => 100,
    }
}

struct Bucket {
    left: f64,
    at: Instant,
}

/// One project's use of the bindings, over all its instances.
pub(super) struct Limits {
    buckets: Mutex<HashMap<&'static str, Bucket>>,
    open: tokio::sync::Semaphore,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            buckets: Mutex::default(),
            open: tokio::sync::Semaphore::new(MAX_OPEN),
        }
    }
}

impl Limits {
    fn take(&self, kind: &'static str, now: Instant) -> bool {
        let rate = f64::from(per_second(kind));
        let mut all = self.buckets.lock().expect("bindings limits");
        let b = all.entry(kind).or_insert(Bucket {
            left: rate * 2.0,
            at: now,
        });
        let since = now.saturating_duration_since(b.at).as_secs_f64();
        b.left = (b.left + since * rate).min(rate * 2.0);
        b.at = now;
        if b.left < 1.0 {
            return false;
        }
        b.left -= 1.0;
        true
    }
}

/// A call's refusal: `{ "error": { code, message, retryable } }`.
#[derive(Debug)]
struct Refusal {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl Refusal {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "invalid",
            message: message.into(),
        }
    }

    fn busy(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "too_many",
            message: message.into(),
        }
    }

    /// Floor's refusals say what they are first (`not_found: …`, see [`crate::services`]).
    fn from_call(e: String) -> Self {
        let (status, code, message) = match e.split_once(": ") {
            Some(("invalid", m)) => (StatusCode::BAD_REQUEST, "invalid", m),
            Some(("not_found", m)) => (StatusCode::NOT_FOUND, "not_found", m),
            Some(("conflict", m)) => (StatusCode::CONFLICT, "conflict", m),
            Some(("forbidden", m)) => (StatusCode::FORBIDDEN, "forbidden", m),
            Some(("unauthorized", m)) => (StatusCode::UNAUTHORIZED, "unauthorized", m),
            Some(("too_many", m)) => (StatusCode::TOO_MANY_REQUESTS, "too_many", m),
            _ if e.ends_with("t available") => {
                (StatusCode::SERVICE_UNAVAILABLE, "unavailable", e.as_str())
            }
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal", e.as_str()),
        };
        Self {
            status,
            code,
            message: message.to_owned(),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let retryable =
            self.status.is_server_error() || self.status == StatusCode::TOO_MANY_REQUESTS;
        let body = json!({
            "error": { "code": self.code, "message": self.message, "retryable": retryable }
        });
        (self.status, axum::Json(body)).into_response()
    }
}

type Answer = Result<Response, Refusal>;

/// Whose socket this is.
struct Caller {
    services: Arc<dyn Services>,
    who: Who,
    /// The channels its manifest declares.
    channels: Vec<ChannelSpec>,
    project: Arc<super::Project>,
}

type S = State<Arc<Caller>>;

impl Caller {
    async fn call(&self, c: Call) -> Result<Reply, Refusal> {
        self.services
            .call(&self.who, c)
            .await
            .map_err(Refusal::from_call)
    }

    /// Refuses a message to everybody on a channel that's per organization: every organization
    /// would hear it. An event from a device that's in no organization is the usual way to get
    /// here.
    fn needs_org(&self, channel: &str) -> Result<(), Refusal> {
        if self.channels.iter().any(|c| c.name == channel && c.org) {
            return Err(Refusal::invalid(format!(
                "channel {channel:?} is per organization: say which with `org`"
            )));
        }
        Ok(())
    }
}

fn read<T: DeserializeOwned>(body: &Bytes) -> Result<T, Refusal> {
    serde_json::from_slice(body).map_err(|e| Refusal::invalid(format!("the body: {e}")))
}

fn ok(v: &Value) -> Answer {
    Ok(axum::Json(v).into_response())
}

fn done() -> Answer {
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// A reply that's JSON already.
fn passed_on(r: Reply) -> Answer {
    match r {
        Reply::Json(text) => {
            Ok(([(header::CONTENT_TYPE, "application/json")], text).into_response())
        }
        _ => Err(unexpected()),
    }
}

fn unexpected() -> Refusal {
    Refusal::from_call("Floor gave an answer that doesn't fit the call".into())
}

// --- realtime and MQTT -------------------------------------------------------------------------

#[derive(Deserialize)]
struct Publish {
    channel: String,
    data: Value,
    #[serde(default)]
    org: Option<String>,
}

async fn realtime(State(s): S, body: Bytes) -> Answer {
    let p: Publish = read(&body)?;
    let name = p.channel.strip_prefix("app:").unwrap_or(&p.channel);
    if name.is_empty() || name.len() > 100 {
        return Err(Refusal::invalid("a channel's name is 1-100 characters"));
    }
    let org = match p.org.as_deref().filter(|o| !o.is_empty()) {
        Some(o) => Some(
            s.services
                .org_id(&s.who, o)
                .await
                .map_err(Refusal::from_call)?,
        ),
        None => {
            s.needs_org(name)?;
            None
        }
    };
    let (channel, json) = (format!("app:{name}"), p.data.to_string());
    let call = match org {
        Some(org) => Call::RealtimePublishIn { channel, org, json },
        None => Call::RealtimePublish { channel, json },
    };
    match s.call(call).await? {
        Reply::Delivered(n) => ok(&json!({ "delivered": n })),
        _ => Err(unexpected()),
    }
}

#[derive(Deserialize)]
struct MqttPublish {
    topic: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    payload_b64: Option<String>,
    #[serde(default)]
    retain: bool,
}

async fn mqtt(State(s): S, body: Bytes) -> Answer {
    let p: MqttPublish = read(&body)?;
    let payload = match (p.text, p.payload_b64) {
        (Some(_), Some(_)) => {
            return Err(Refusal::invalid("text or payload_b64, not both"));
        }
        (Some(t), None) => t.into_bytes(),
        (None, Some(b)) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .map_err(|e| Refusal::invalid(format!("payload_b64: {e}")))?,
        // Empty and retained clears what's retained.
        (None, None) => Vec::new(),
    };
    let prefix = format!("{}/", s.who.project);
    let topic = if p.topic.starts_with(&prefix) {
        p.topic
    } else {
        format!("{prefix}{}", p.topic)
    };
    if topic.len() == prefix.len() || !floor_mqtt::topic::valid_name(&topic) {
        return Err(Refusal::invalid(format!("{topic:?} isn't a topic name")));
    }
    s.call(Call::MqttPublish {
        topic,
        payload,
        retain: p.retain,
    })
    .await?;
    done()
}

// --- devices -----------------------------------------------------------------------------------

async fn device(State(s): S, Path(device): Path<String>) -> Answer {
    passed_on(s.call(Call::DeviceGet { device }).await?)
}

#[derive(Deserialize)]
struct Command {
    name: String,
    #[serde(default)]
    args: Option<Value>,
    #[serde(default)]
    timeout_secs: Option<u32>,
}

async fn command(State(s): S, Path(device): Path<String>, body: Bytes) -> Answer {
    let c: Command = read(&body)?;
    let call = Call::DeviceCommand {
        device: device.clone(),
        name: c.name.clone(),
        args: c.args.unwrap_or_else(|| json!({})).to_string(),
        timeout_secs: c.timeout_secs,
    };
    match s.call(call).await? {
        Reply::Command { id } => ok(&json!({
            "id": id, "device": device, "name": c.name, "status": "sent"
        })),
        _ => Err(unexpected()),
    }
}

async fn config(State(s): S, Path(device): Path<String>, body: Bytes) -> Answer {
    let change: Value = read(&body)?;
    let call = Call::DeviceConfig {
        device,
        json: change.to_string(),
    };
    passed_on(s.call(call).await?)
}

// --- KV ----------------------------------------------------------------------------------------

/// A stored value as JSON. Values written through the bindings are; one written another way (the
/// API, the CLI) that isn't is given as text.
fn stored(bytes: &[u8]) -> Result<Value, Refusal> {
    if let Ok(v) = serde_json::from_slice(bytes) {
        return Ok(v);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(Value::from(text)),
        Err(_) => Err(Refusal {
            status: StatusCode::CONFLICT,
            code: "not_json",
            message: "this key holds bytes, not JSON or text".into(),
        }),
    }
}

/// Equal to someone who reads them: `1` and `1.0` are, and so are objects in any order.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

async fn kv_raw(s: &Caller, key: &str) -> Result<Option<Vec<u8>>, Refusal> {
    match s.call(Call::KvGet { key: key.into() }).await? {
        Reply::Value(v) => Ok(v),
        _ => Err(unexpected()),
    }
}

async fn kv_get(State(s): S, Path(key): Path<String>) -> Answer {
    match kv_raw(&s, &key).await? {
        Some(v) => ok(&json!({ "value": stored(&v)? })),
        None => Err(Refusal::from_call(format!("not_found: no key {key:?}"))),
    }
}

#[derive(Deserialize)]
struct Put {
    value: Value,
    #[serde(default)]
    ttl_secs: Option<u64>,
}

async fn kv_put(State(s): S, Path(key): Path<String>, body: Bytes) -> Answer {
    let p: Put = read(&body)?;
    s.call(Call::KvSet {
        key,
        value: p.value.to_string().into_bytes(),
        ttl_secs: p.ttl_secs,
    })
    .await?;
    done()
}

async fn kv_delete(State(s): S, Path(key): Path<String>) -> Answer {
    s.call(Call::KvDelete { key }).await?;
    done()
}

#[derive(Deserialize)]
struct Incr {
    #[serde(default)]
    by: Option<i64>,
    #[serde(default)]
    ttl_secs: Option<u64>,
}

async fn kv_incr(State(s): S, Path(key): Path<String>, body: Bytes) -> Answer {
    let i: Incr = read(&body)?;
    let call = Call::KvIncr {
        key,
        by: i.by.unwrap_or(1),
        ttl_secs: i.ttl_secs,
    };
    match s.call(call).await? {
        Reply::Number(n) => ok(&json!({ "value": n })),
        _ => Err(unexpected()),
    }
}

#[derive(Deserialize)]
struct Cas {
    /// What the caller last read: `null` when there was nothing.
    #[serde(default)]
    expected: Value,
    value: Value,
    #[serde(default)]
    ttl_secs: Option<u64>,
}

async fn kv_cas(State(s): S, Path(key): Path<String>, body: Bytes) -> Answer {
    let c: Cas = read(&body)?;
    let value = c.value.to_string().into_bytes();
    let flag = |r: Reply| match r {
        Reply::Flag(f) => Ok(f),
        _ => Err(unexpected()),
    };
    // The store compares bytes, and JSON has many ways to write one value: compare what's there
    // as JSON, then swap exactly those bytes. If they changed in between, look again.
    for _ in 0..CAS_TRIES {
        let swapped = match kv_raw(&s, &key).await? {
            None if c.expected.is_null() => flag(
                s.call(Call::KvSetNx {
                    key: key.clone(),
                    value: value.clone(),
                    ttl_secs: c.ttl_secs,
                })
                .await?,
            )?,
            Some(now) if same(&stored(&now)?, &c.expected) => flag(
                s.call(Call::KvCas {
                    key: key.clone(),
                    expected: now,
                    value: Some(value.clone()),
                    ttl_secs: c.ttl_secs,
                })
                .await?,
            )?,
            _ => return ok(&json!({ "ok": false })),
        };
        if swapped {
            return ok(&json!({ "ok": true }));
        }
    }
    ok(&json!({ "ok": false }))
}

// --- locks and rate limits ---------------------------------------------------------------------

/// Seconds, whole or not, as the store's milliseconds.
fn millis(what: &str, secs: f64) -> Result<u64, Refusal> {
    if !secs.is_finite() || secs <= 0.0 || secs > 1e9 {
        return Err(Refusal::invalid(format!("{what} is a number of seconds")));
    }
    Ok((secs * 1000.0).round() as u64)
}

#[derive(Deserialize)]
struct LockFor {
    ttl_secs: f64,
}

async fn lock(State(s): S, Path(name): Path<String>, body: Bytes) -> Answer {
    let l: LockFor = read(&body)?;
    let call = Call::Lock {
        name: name.clone(),
        ttl_ms: millis("ttl_secs", l.ttl_secs)?,
        wait_ms: 0,
    };
    match s.call(call).await? {
        // As text: it's a number JavaScript might round one day.
        Reply::Lock(Some(token)) => ok(&json!({ "token": token.to_string() })),
        Reply::Lock(None) => Err(Refusal {
            status: StatusCode::CONFLICT,
            code: "locked",
            message: format!("{name:?} is held by someone else"),
        }),
        _ => Err(unexpected()),
    }
}

#[derive(Deserialize)]
struct Token {
    #[serde(default)]
    token: String,
}

async fn unlock(State(s): S, Path(name): Path<String>, q: Query<Token>) -> Answer {
    let token = q
        .token
        .parse()
        .map_err(|_| Refusal::invalid("?token= is the lock's token"))?;
    // Lost already (its time ran out, someone else has it): there's nothing to let go of.
    s.call(Call::Unlock { name, token }).await?;
    done()
}

#[derive(Deserialize)]
struct Rate {
    limit: u64,
    window_secs: f64,
}

async fn rate_limit(State(s): S, Path(key): Path<String>, body: Bytes) -> Answer {
    let r: Rate = read(&body)?;
    let call = Call::RateLimit {
        key,
        limit: r.limit,
        window_ms: millis("window_secs", r.window_secs)?,
        cost: 1,
    };
    let Reply::Json(text) = s.call(call).await? else {
        return Err(unexpected());
    };
    let d: Value = serde_json::from_str(&text).map_err(|_| unexpected())?;
    let retry = d["retry_after_ms"].as_u64().unwrap_or(0).div_ceil(1000);
    ok(&json!({
        "allowed": d["allowed"], "remaining": d["remaining"], "retry_after_secs": retry
    }))
}

// --- queues, files, messages, secrets ----------------------------------------------------------

#[derive(Deserialize)]
struct Add {
    #[serde(default)]
    payload: Value,
    #[serde(default)]
    delay_secs: Option<u64>,
    #[serde(default)]
    dedup_key: Option<String>,
}

async fn enqueue(State(s): S, Path(queue): Path<String>, body: Bytes) -> Answer {
    let a: Add = read(&body)?;
    let job = Enqueue {
        payload: a.payload,
        delay_secs: a.delay_secs,
        max_attempts: None,
        dedupe_key: a.dedup_key,
    };
    let id = s
        .services
        .enqueue(&s.who, &queue, job)
        .await
        .map_err(Refusal::from_call)?;
    ok(&json!({ "id": id }))
}

async fn upload_url(State(s): S, body: Bytes) -> Answer {
    let v: Value = read(&body)?;
    passed_on(
        s.call(Call::BlobUploadUrl {
            json: v.to_string(),
        })
        .await?,
    )
}

async fn download_url(State(s): S, body: Bytes) -> Answer {
    let v: Value = read(&body)?;
    passed_on(
        s.call(Call::BlobDownloadUrl {
            json: v.to_string(),
        })
        .await?,
    )
}

async fn delete_file(State(s): S, Path(key): Path<String>) -> Answer {
    s.call(Call::BlobDelete { key }).await?;
    done()
}

async fn message(State(s): S, body: Bytes) -> Answer {
    let v: Value = read(&body)?;
    passed_on(
        s.call(Call::Notify {
            json: v.to_string(),
        })
        .await?,
    )
}

async fn secret(State(s): S, Path(name): Path<String>) -> Answer {
    match s.call(Call::Secret { name }).await? {
        Reply::Text(v) => ok(&json!({ "value": v })),
        _ => Err(unexpected()),
    }
}

/// Floor's public token keys as they are now: an instance starts with them, and asks again when
/// a token names one it doesn't know.
async fn jwks(State(s): S) -> Answer {
    ok(&s.services.jwks().await.map_err(Refusal::from_call)?)
}

// --- the link's calls --------------------------------------------------------------------------

/// The path of [`linked`], which counts against its call's own rate and not one for all of them.
const CALL: &str = "/v1/call";

/// Which rate a call counts against and what the metrics say it was, put on its answer.
#[derive(Clone, Copy)]
struct Kind(&'static str);

/// The kind of one of the link's calls: the same as its JSON twin's, where it has one. `None` is
/// a call that needs a link: a subscription's messages have nowhere to go here, and a function
/// checks tokens itself.
fn kind_of(c: &Call) -> Option<&'static str> {
    Some(match c {
        Call::Subscribe { .. } | Call::Unsubscribe { .. } | Call::VerifyUser { .. } => return None,
        Call::RealtimePublish { .. } | Call::RealtimePublishIn { .. } => "realtime",
        Call::MqttPublish { .. } => "mqtt",
        Call::DeviceCommand { .. } => "commands",
        Call::KvGet { .. }
        | Call::KvSet { .. }
        | Call::KvSetNx { .. }
        | Call::KvCas { .. }
        | Call::KvIncr { .. }
        | Call::KvDelete { .. } => "kv",
        Call::Lock { .. } | Call::LockRenew { .. } | Call::Unlock { .. } => "locks",
        Call::RateLimit { .. } => "rate-limits",
        Call::Enqueue { .. } => "queues",
        Call::Secret { .. } => "secrets",
        Call::Notify { .. } => "messages",
        Call::BlobUploadUrl { .. }
        | Call::BlobDownloadUrl { .. }
        | Call::BlobDelete { .. }
        | Call::BlobGet { .. }
        | Call::BlobPut { .. }
        | Call::BlobHead { .. }
        | Call::MediaInfo { .. }
        | Call::MediaRead { .. } => "files",
        Call::DeviceGet { .. }
        | Call::DeviceConfig { .. }
        | Call::DeviceList { .. }
        | Call::DeviceListIn { .. }
        | Call::DeviceSetOrg { .. }
        | Call::DeviceApprove { .. }
        | Call::DeviceRevoke { .. }
        | Call::DeviceClaimCodes { .. }
        | Call::DeviceClaim { .. }
        | Call::DeviceToken { .. } => "devices",
        _ => "other",
    })
}

/// One of the link's calls as it is on the link, in postcard, and its reply the same way: how
/// the Rust framework calls Floor, so that everything a linked backend can do, a function can.
async fn linked(State(s): S, body: Bytes) -> Response {
    let call: Call = match floor::link::decode(&body) {
        Ok(c) => c,
        Err(_) => {
            return Refusal {
                status: StatusCode::NOT_FOUND,
                code: "no_such_call",
                message: "this Floor doesn't know that call: it's older than the framework".into(),
            }
            .into_response();
        }
    };
    let Some(kind) = kind_of(&call) else {
        return Refusal::invalid("functions don't have this call").into_response();
    };
    let answer = if s.project.limits.take(kind, Instant::now()) {
        run_linked(&s, call).await
    } else {
        Err(over(kind))
    };
    let mut res = answer.into_response();
    res.extensions_mut().insert(Kind(kind));
    res
}

async fn run_linked(s: &Caller, mut call: Call) -> Answer {
    match &mut call {
        Call::RealtimePublish { channel, .. } => {
            s.needs_org(channel.strip_prefix("app:").unwrap_or(channel))?;
        }
        // By its slug too: as an id it'd be nobody's, and the message would go nowhere.
        Call::RealtimePublishIn { org, .. } => {
            let id = s.services.org_id(&s.who, org).await;
            *org = id.map_err(Refusal::from_call)?;
        }
        _ => {}
    }
    let reply = s.call(call).await?;
    let bytes = floor::link::to_bytes(&reply)
        .map_err(|e| Refusal::from_call(format!("the reply can't be sent: {e}")))?;
    Ok(([(header::CONTENT_TYPE, "application/x-postcard")], bytes).into_response())
}

fn over(kind: &'static str) -> Refusal {
    Refusal::busy(format!(
        "over {} {kind} calls a second for this project",
        per_second(kind)
    ))
}

// --- the socket --------------------------------------------------------------------------------

/// The kind of call, for its rate and the metrics.
fn kind(path: &str) -> &'static str {
    let mut parts = path.strip_prefix("/v1/").unwrap_or_default().split('/');
    match parts.next().unwrap_or_default() {
        "realtime" => "realtime",
        "mqtt" => "mqtt",
        "devices" if path.ends_with("/commands") => "commands",
        "devices" => "devices",
        "kv" => "kv",
        "locks" => "locks",
        "rate-limits" => "rate-limits",
        "queues" => "queues",
        "files" => "files",
        "messages" => "messages",
        "secrets" => "secrets",
        "jwks" => "jwks",
        _ => "other",
    }
}

/// Every call goes through here: its rate, its place among those running, its count.
async fn admit(State(s): S, req: Request<Body>, next: Next) -> Response {
    let path = req.uri().path();
    let kind = kind(path);
    // What a call of the link's is, its body says: `linked` counts it.
    let res = if path == CALL || s.project.limits.take(kind, Instant::now()) {
        match tokio::time::timeout(OPEN_WAIT, s.project.limits.open.acquire()).await {
            Ok(Ok(_open)) => next.run(req).await,
            _ => Refusal::busy(format!(
                "this project already has {MAX_OPEN} calls to Floor running"
            ))
            .into_response(),
        }
    } else {
        over(kind).into_response()
    };
    let kind = res.extensions().get::<Kind>().map_or(kind, |k| k.0);
    metrics::counter!("floor_functions_bindings_total",
    "project" => s.who.project.clone(), "call" => kind,
    "outcome" => match res.status().as_u16() {
        200..400 => "ok",
        429 => "limited",
        400..500 => "refused",
        _ => "failed",
    })
    .increment(1);
    res
}

fn router(caller: Arc<Caller>) -> Router {
    Router::new()
        .route("/v1/realtime/publish", post(realtime))
        .route("/v1/mqtt/publish", post(mqtt))
        .route("/v1/devices/{id}", get(device))
        .route("/v1/devices/{id}/commands", post(command))
        .route("/v1/devices/{id}/config", patch(config))
        .route("/v1/kv/{key}", get(kv_get).put(kv_put).delete(kv_delete))
        .route("/v1/kv/{key}/incr", post(kv_incr))
        .route("/v1/kv/{key}/cas", post(kv_cas))
        .route("/v1/locks/{key}", post(lock).delete(unlock))
        .route("/v1/rate-limits/{key}", post(rate_limit))
        .route("/v1/queues/{queue}/jobs", post(enqueue))
        .route("/v1/files/upload-url", post(upload_url))
        .route("/v1/files/download-url", post(download_url))
        .route("/v1/files/{key}", delete(delete_file))
        .route("/v1/messages", post(message))
        .route("/v1/secrets/{name}", get(secret))
        .route("/v1/jwks", get(jwks))
        .route(CALL, post(linked))
        // Not `not_found`: a function would take that for a key or a device that isn't there.
        .fallback(async || Refusal {
            status: StatusCode::NOT_FOUND,
            code: "no_such_call",
            message: "the bindings have no such call".into(),
        })
        .method_not_allowed_fallback(async || Refusal {
            status: StatusCode::METHOD_NOT_ALLOWED,
            code: "no_such_call",
            message: "the bindings have this path, but not with this method".into(),
        })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(axum::middleware::from_fn_with_state(caller.clone(), admit))
        .with_state(caller)
}

/// The bindings of `version` running in somebody's `floor dev`.
pub(super) fn router_for(engine: &EngineState, who: Who, version: &Version) -> Router {
    router(Arc::new(Caller {
        services: engine.services().clone(),
        who,
        channels: version.manifest.channels.clone(),
        project: engine.functions().project_or_new(&version.project),
    }))
}

/// An instance's open bindings. Dropping it closes the socket and lets go of the locks taken
/// over it, as when a backend's link closes.
#[cfg(unix)]
pub struct OpenBindings {
    path: std::path::PathBuf,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

#[cfg(unix)]
impl Drop for OpenBindings {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

#[cfg(unix)]
impl EngineState {
    /// Opens the bindings for one instance of `version` at `path`, a socket only that instance
    /// may reach: whoever can connect to it is that project. The caller sees to that with the
    /// folder it's in.
    pub fn open_bindings(
        &self,
        version: &Version,
        path: &std::path::Path,
    ) -> std::io::Result<OpenBindings> {
        use std::os::unix::fs::PermissionsExt as _;

        let _ = std::fs::remove_file(path);
        let listener = tokio::net::UnixListener::bind(path)?;
        // The instance runs as a user of its own.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
        let who = Who {
            project: version.project.clone(),
            project_id: version.project_id,
            deployment: Some(version.deployment.clone()),
            // `engine:<this run>:…`, like a link: after a restart its locks are let go too.
            link: format!(
                "engine:{}:fn-{}",
                self.inner.boot,
                uuid::Uuid::now_v7().simple()
            ),
        };
        let services = self.services().clone();
        let caller = Arc::new(Caller {
            services: services.clone(),
            who: who.clone(),
            channels: version.manifest.channels.clone(),
            project: self.functions().project_or_new(&version.project),
        });
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let served = axum::serve(listener, router(caller)).with_graceful_shutdown(async {
                let _ = stopped.await;
            });
            if let Err(e) = served.await {
                tracing::warn!(project = %who.project, error = %e, "a function's bindings stopped");
            }
            services.link_closed(&who).await;
        });
        Ok(OpenBindings {
            path: path.to_owned(),
            stop: Some(stop),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_compared_as_values() {
        for (a, b, eq) in [
            ("1", "1.0", true),
            (r#"{"a":1,"b":[2]}"#, r#"{"b":[2.0],"a":1}"#, true),
            (r#"{"a":1}"#, r#"{"a":1,"b":null}"#, false),
            ("null", "false", false),
            (r#""1""#, "1", false),
        ] {
            let (x, y): (Value, Value) = (
                serde_json::from_str(a).unwrap(),
                serde_json::from_str(b).unwrap(),
            );
            assert_eq!(same(&x, &y), eq, "{a} and {b}");
        }
    }

    #[test]
    fn values_written_another_way_are_text() {
        assert_eq!(stored(b"{\"a\":1}").unwrap(), json!({ "a": 1 }));
        assert_eq!(stored(b"open sesame").unwrap(), json!("open sesame"));
        assert!(stored(&[0xff, 0x00]).is_err());
    }

    #[test]
    fn a_rate_refills_with_time_and_kinds_are_apart() {
        let l = Limits::default();
        let t0 = Instant::now();
        let burst = 2 * per_second("messages");
        for n in 0..burst {
            assert!(l.take("messages", t0), "{n}");
        }
        assert!(!l.take("messages", t0));
        assert!(l.take("kv", t0));
        assert!(l.take("messages", t0 + Duration::from_millis(60)));
        assert!(!l.take("messages", t0 + Duration::from_millis(60)));
    }

    #[test]
    fn refusals_get_their_status() {
        for (e, status, code) in [
            ("not_found: no device", 404, "not_found"),
            ("invalid: ttl", 400, "invalid"),
            ("too_many: slow down", 429, "too_many"),
            ("KV isn't available", 503, "unavailable"),
            ("internal error", 500, "internal"),
        ] {
            let r = Refusal::from_call(e.into());
            assert_eq!((r.status.as_u16(), r.code), (status, code), "{e}");
        }
    }
}
