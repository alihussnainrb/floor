//! Extractors (what a handler takes) and the traits that turn `async fn`s into handlers.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::link::Trigger;
use bytes::Bytes;
use http::{HeaderMap, Method};
use serde::de::DeserializeOwned;

use crate::response::{IntoResponse, Json, Response};
use crate::types::{Registry, Shape, Type};
use crate::{Cx, Error, Result};

/// What a route takes, for the client: one entry per extractor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Input {
    Body {
        shape: Shape,
    },
    Query {
        shape: Shape,
    },
    Path {
        shape: Shape,
    },
    /// The raw body.
    Bytes,
    /// A `multipart/form-data` body: fields and files.
    Form,
    /// Nothing the client sends on purpose (headers).
    Other,
}

/// What a route answers, for the client.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    Json {
        status: u16,
        shape: Shape,
    },
    Text,
    Empty,
    /// A `Response` built by hand.
    Unknown,
}

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// A request as a route's extractors see it: the whole body is read first.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    /// Path parameters in order: `{id}` in `/api/visits/{id}`.
    pub params: Vec<(String, String)>,
    pub body: Bytes,
}

/// Something a route takes from its request.
pub trait FromRequest: Sized {
    fn from_request(req: &Request) -> Result<Self>;

    /// The same with the caller at hand, for what depends on who is asking.
    #[doc(hidden)]
    fn from_call(_cx: &Cx, req: &Request) -> Result<Self> {
        Self::from_request(req)
    }

    /// It's the caller's [`crate::Limit`].
    #[doc(hidden)]
    const LIMIT: bool = false;

    /// What the client sends for it.
    fn input(_reg: &mut Registry) -> Input {
        Input::Other
    }
}

impl<T: DeserializeOwned + Type> FromRequest for Json<T> {
    fn input(reg: &mut Registry) -> Input {
        Input::Body {
            shape: T::shape(reg),
        }
    }

    fn from_request(req: &Request) -> Result<Self> {
        if req.body.is_empty() {
            return Err(Error::bad_request("the request needs a JSON body"));
        }
        serde_json::from_slice(&req.body)
            .map(Json)
            .map_err(|e| Error::bad_request(format!("the body isn't what this takes: {e}")))
    }
}

/// The query string: `Query<Filter>` from `?lane=3&cursor=…`. A repeated key fills a `Vec`
/// field (`?vehicle=1&vehicle=2` is `vehicle: Vec<i64>`), as the generated client sends arrays.
#[derive(Debug, Clone, Default)]
pub struct Query<T>(pub T);

/// Parses a query string the way `Query<T>` does.
pub(crate) fn parse_query<T: DeserializeOwned>(query: &str) -> Result<T> {
    serde_html_form::from_str(query)
        .map_err(|e| Error::bad_request(format!("the query isn't what this takes: {e}")))
}

/// The query string as it came (`lanes=1&lanes=2`), for parsing by hand.
#[derive(Debug, Clone, Default)]
pub struct RawQuery(pub String);

impl FromRequest for RawQuery {
    fn from_request(req: &Request) -> Result<Self> {
        Ok(RawQuery(req.query.clone()))
    }
}

impl<T: DeserializeOwned + Type> FromRequest for Query<T> {
    fn input(reg: &mut Registry) -> Input {
        Input::Query {
            shape: T::shape(reg),
        }
    }

    fn from_request(req: &Request) -> Result<Self> {
        parse_query(&req.query).map(Query)
    }
}

/// Path parameters: `Path<i64>` for one, `Path<(Uuid, String)>` for two, or a struct by name.
#[derive(Debug, Clone)]
pub struct Path<T>(pub T);

/// A parameter as JSON: a number where it is one, else a string; whichever `T` accepts.
fn param_values(raw: &str) -> Vec<serde_json::Value> {
    let mut v = vec![serde_json::Value::String(raw.to_owned())];
    if let Ok(n) = raw.parse::<i64>() {
        v.insert(0, n.into());
    } else if let Ok(f) = raw.parse::<f64>() {
        v.insert(0, f.into());
    }
    v
}

impl<T: DeserializeOwned + Type> FromRequest for Path<T> {
    fn input(reg: &mut Registry) -> Input {
        Input::Path {
            shape: T::shape(reg),
        }
    }

    fn from_request(req: &Request) -> Result<Self> {
        let bad =
            |name: &str| Error::bad_request(format!("{name} in the path isn't what this takes"));
        if req.params.len() == 1 {
            let (name, raw) = &req.params[0];
            for v in param_values(raw) {
                if let Ok(t) = serde_json::from_value::<T>(v) {
                    return Ok(Path(t));
                }
            }
            return Err(bad(name));
        }
        // Several: a struct by name, else a tuple in order. Each tries number then string.
        let mut obj = serde_json::Map::new();
        let mut list = Vec::new();
        for (name, raw) in &req.params {
            let v = param_values(raw).into_iter().next().unwrap_or_default();
            obj.insert(name.clone(), v.clone());
            list.push(v);
        }
        if let Ok(t) = serde_json::from_value::<T>(serde_json::Value::Object(obj)) {
            return Ok(Path(t));
        }
        if let Ok(t) = serde_json::from_value::<T>(serde_json::Value::Array(list)) {
            return Ok(Path(t));
        }
        // Strings everywhere, for ids that look like numbers.
        let strings: Vec<serde_json::Value> =
            req.params.iter().map(|(_, r)| r.clone().into()).collect();
        serde_json::from_value::<T>(serde_json::Value::Array(strings))
            .map(Path)
            .map_err(|_| bad("a parameter"))
    }
}

/// The raw body.
#[derive(Debug, Clone)]
pub struct Body(pub Bytes);

impl FromRequest for Body {
    fn input(_reg: &mut Registry) -> Input {
        Input::Bytes
    }

    fn from_request(req: &Request) -> Result<Self> {
        Ok(Body(req.body.clone()))
    }
}

/// A `multipart/form-data` body: an upload form's fields and files, in order.
///
/// ```ignore
/// #[post(can = "visits:write", body = "10mb")]
/// pub async fn post(cx: Cx, form: Multipart) -> Result<Created<Json<Doc>>> {
///     let file = form.file("document").ok_or_else(|| Error::bad_request("a document is needed"))?;
///     let title = form.text("title").unwrap_or_default();
///     …
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct Multipart {
    pub parts: Vec<Part>,
}

/// One field or file of a [`Multipart`] body.
#[derive(Debug, Clone)]
pub struct Part {
    /// The form field's name.
    pub name: String,
    /// The file's name, for a file.
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub data: Bytes,
}

impl Part {
    /// The data as text (lossy UTF-8).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.data).into_owned()
    }
}

impl Multipart {
    /// The first part named `name`.
    pub fn get(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// Every part named `name` (`files[]`, repeated fields).
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Part> + 'a {
        self.parts.iter().filter(move |p| p.name == name)
    }

    /// A text field's value.
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(Part::text)
    }

    /// A file field: a part named `name` that has a file name.
    pub fn file(&self, name: &str) -> Option<&Part> {
        self.parts
            .iter()
            .find(|p| p.name == name && p.filename.is_some())
    }

    /// Parses a `multipart/form-data` body with `boundary`.
    pub fn parse(boundary: &str, body: &[u8]) -> Result<Self> {
        let bad = |m: &str| Error::bad_request(format!("the form isn't multipart/form-data: {m}"));
        let delim = format!("--{boundary}");
        let next = format!("\r\n--{boundary}");
        let first =
            memchr::memmem::find(body, delim.as_bytes()).ok_or_else(|| bad("no boundary"))?;
        let mut at = first + delim.len();
        let mut parts = Vec::new();
        loop {
            let rest = &body[at..];
            if rest.starts_with(b"--") {
                break;
            }
            let rest = rest
                .strip_prefix(b"\r\n")
                .ok_or_else(|| bad("a boundary isn't followed by a line break"))?;
            let head_end = memchr::memmem::find(rest, b"\r\n\r\n")
                .ok_or_else(|| bad("a part has no end to its headers"))?;
            let head = std::str::from_utf8(&rest[..head_end])
                .map_err(|_| bad("a part's headers aren't UTF-8"))?;
            let data_start = head_end + 4;
            // The part ends at the next boundary line: the boundary followed by a line break or
            // by `--`. Data may hold lines that only start like it.
            let data = &rest[data_start..];
            let mut data_len = None;
            for i in memchr::memmem::find_iter(data, next.as_bytes()) {
                let after = &data[i + next.len()..];
                if after.starts_with(b"\r\n") || after.starts_with(b"--") {
                    data_len = Some(i);
                    break;
                }
            }
            let data_len = data_len.ok_or_else(|| bad("a part isn't closed"))?;
            let (mut name, mut filename, mut content_type) = (None, None, None);
            for line in head.split("\r\n") {
                let Some((k, v)) = line.split_once(':') else {
                    continue;
                };
                let v = v.trim();
                if k.eq_ignore_ascii_case("content-disposition") {
                    name = disposition_param(v, "name");
                    filename = disposition_param(v, "filename");
                } else if k.eq_ignore_ascii_case("content-type") {
                    content_type = Some(v.to_owned());
                }
            }
            let offset = at + 2 + data_start;
            parts.push(Part {
                name: name.ok_or_else(|| bad("a part has no name"))?,
                filename,
                content_type,
                data: Bytes::copy_from_slice(&body[offset..offset + data_len]),
            });
            at = offset + data_len + next.len();
            if parts.len() > 1000 {
                return Err(bad("more than 1000 parts"));
            }
        }
        Ok(Self { parts })
    }
}

/// `name="x"` (or `name=x`) from a Content-Disposition value.
fn disposition_param(v: &str, key: &str) -> Option<String> {
    v.split(';').skip(1).find_map(|p| {
        let (k, val) = p.trim().split_once('=')?;
        if !k.trim().eq_ignore_ascii_case(key) {
            return None;
        }
        let val = val.trim();
        let val = val
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(val);
        Some(val.replace("\\\"", "\""))
    })
}

impl FromRequest for Multipart {
    fn input(_reg: &mut Registry) -> Input {
        Input::Form
    }

    fn from_request(req: &Request) -> Result<Self> {
        let ct = req
            .headers
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let (kind, params) = ct.split_once(';').unwrap_or((ct, ""));
        if !kind.trim().eq_ignore_ascii_case("multipart/form-data") {
            return Err(Error::bad_request(
                "send this as multipart/form-data (a FormData body)",
            ));
        }
        let boundary = params
            .split(';')
            .find_map(|p| {
                let (k, v) = p.trim().split_once('=')?;
                k.eq_ignore_ascii_case("boundary")
                    .then(|| v.trim().trim_matches('"').to_owned())
            })
            .filter(|b| !b.is_empty() && b.len() <= 70)
            .ok_or_else(|| Error::bad_request("the multipart body has no boundary"))?;
        Multipart::parse(&boundary, &req.body)
    }
}

/// The request's headers.
#[derive(Debug, Clone)]
pub struct Headers(pub HeaderMap);

impl FromRequest for Headers {
    fn from_request(req: &Request) -> Result<Self> {
        Ok(Headers(req.headers.clone()))
    }
}

pub(crate) type HttpFn = Arc<dyn Fn(Cx, Request) -> BoxFuture<Response> + Send + Sync>;

/// An `async fn(Cx, extractors…) -> impl IntoResponse`.
pub trait Handler<T>: Clone + Send + Sync + Sized + 'static {
    fn call(self, cx: Cx, req: Request) -> BoxFuture<Response>;
    /// What it takes and answers, for the client.
    fn describe(reg: &mut Registry) -> (Vec<Input>, Output);
    /// Whether it takes a [`crate::Limit`].
    fn takes_limit() -> bool {
        false
    }
}

macro_rules! handler {
    ($($a:ident),*) => {
        #[allow(non_snake_case, unused_variables)]
        impl<F, Fut, R, $($a,)*> Handler<($($a,)*)> for F
        where
            F: Fn(Cx, $($a,)*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = R> + Send + 'static,
            R: IntoResponse,
            $($a: FromRequest + Send + 'static,)*
        {
            fn call(self, cx: Cx, req: Request) -> BoxFuture<Response> {
                Box::pin(async move {
                    $(let $a = match $a::from_call(&cx, &req) {
                        Ok(v) => v,
                        Err(e) => return e.into_response(),
                    };)*
                    (self)(cx, $($a,)*).await.into_response()
                })
            }

            fn describe(reg: &mut Registry) -> (Vec<Input>, Output) {
                (vec![$($a::input(reg)),*], R::output(reg))
            }

            fn takes_limit() -> bool {
                false $(|| $a::LIMIT)*
            }
        }
    };
}

handler!();
handler!(A1);
handler!(A1, A2);
handler!(A1, A2, A3);
handler!(A1, A2, A3, A4);
handler!(A1, A2, A3, A4, A5);
handler!(A1, A2, A3, A4, A5, A6);

// ---------------------------------------------------------------- triggers

/// An MQTT message with a JSON body: `Mqtt<EdgeEvents>`.
#[derive(Debug, Clone)]
pub struct Mqtt<T> {
    /// The full topic, `sac/dev-1/events`.
    pub topic: String,
    /// The topic's level after the project: the device, by Floor's topic layout.
    pub device: String,
    pub body: T,
    pub retain: bool,
}

/// An MQTT message as bytes.
#[derive(Debug, Clone)]
pub struct MqttRaw {
    pub topic: String,
    pub device: String,
    pub payload: Bytes,
    pub retain: bool,
}

/// A queue job with a JSON body.
#[derive(Debug, Clone)]
pub struct Job<T> {
    pub id: String,
    /// This attempt's number, from 1.
    pub attempt: u32,
    pub body: T,
}

/// A device event: `online`, `offline`, `health`, `config` or `command`.
#[derive(Debug, Clone)]
pub struct DeviceEvent {
    pub event: String,
    /// The device's hardware id, when the event names one.
    pub device: Option<String>,
    /// What the realtime hub's `devices` channel carries.
    pub data: serde_json::Value,
}

/// One of the project's events, the ones its webhooks get: `message.status` (an email, SMS or
/// push was sent or failed), `device.online`, `alert.fired`, … `body` is the event's
/// data, as a webhook's `data` carries it.
#[derive(Debug, Clone)]
pub struct Event<T = serde_json::Value> {
    /// Its type, e.g. `message.received`.
    pub kind: String,
    pub body: T,
}

/// Something a trigger handler takes from its trigger.
pub trait FromTrigger: Sized {
    fn from_trigger(project: &str, t: &Trigger) -> Result<Self>;
}

fn device_of(project: &str, topic: &str) -> String {
    topic
        .strip_prefix(project)
        .and_then(|t| t.strip_prefix('/'))
        .unwrap_or(topic)
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned()
}

impl<T: DeserializeOwned> FromTrigger for Mqtt<T> {
    fn from_trigger(project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::Mqtt {
            topic,
            payload,
            retain,
        } = t
        else {
            return Err(Error::bad_request("not an MQTT message"));
        };
        let body = serde_json::from_slice(payload).map_err(|e| {
            Error::bad_request(format!("the message on {topic} isn't what this takes: {e}"))
        })?;
        Ok(Self {
            topic: topic.clone(),
            device: device_of(project, topic),
            body,
            retain: *retain,
        })
    }
}

impl FromTrigger for MqttRaw {
    fn from_trigger(project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::Mqtt {
            topic,
            payload,
            retain,
        } = t
        else {
            return Err(Error::bad_request("not an MQTT message"));
        };
        Ok(Self {
            topic: topic.clone(),
            device: device_of(project, topic),
            payload: Bytes::copy_from_slice(payload),
            retain: *retain,
        })
    }
}

impl<T: DeserializeOwned> FromTrigger for Job<T> {
    fn from_trigger(_project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::Job {
            id, json, attempt, ..
        } = t
        else {
            return Err(Error::bad_request("not a job"));
        };
        let body = serde_json::from_str(json)
            .map_err(|e| Error::bad_request(format!("job {id} isn't what this takes: {e}")))?;
        Ok(Self {
            id: id.clone(),
            attempt: *attempt,
            body,
        })
    }
}

impl FromTrigger for DeviceEvent {
    fn from_trigger(_project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::Device { event, json } = t else {
            return Err(Error::bad_request("not a device event"));
        };
        let data: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let device = data["device"].as_str().map(str::to_owned);
        Ok(Self {
            event: event.clone(),
            device,
            data,
        })
    }
}

impl<T: DeserializeOwned> FromTrigger for Event<T> {
    fn from_trigger(_project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::Event { kind, json } = t else {
            return Err(Error::bad_request("not one of the project's events"));
        };
        let body = serde_json::from_str(json).map_err(|e| {
            Error::bad_request(format!("the {kind} event isn't what this takes: {e}"))
        })?;
        Ok(Self {
            kind: kind.clone(),
            body,
        })
    }
}

/// A batch of MQTT messages with JSON bodies, for `#[mqtt("+/telemetry", batch = 500, window =
/// "1s")]`: up to `batch` messages, or what arrived within `window` of the first, oldest first.
/// Messages that don't parse as `T` are left out and counted in `skipped` (one bad payload
/// doesn't fail the rest). The batch is acked as one: an `Err` is recorded for all of it and it
/// isn't sent again, so write idempotently.
#[derive(Debug, Clone)]
pub struct MqttBatch<T> {
    pub messages: Vec<Mqtt<T>>,
    /// Messages whose payload wasn't a `T`.
    pub skipped: usize,
}

/// A batch of MQTT messages as bytes (see [`MqttBatch`]).
#[derive(Debug, Clone)]
pub struct MqttBatchRaw {
    pub messages: Vec<MqttRaw>,
}

impl<T: DeserializeOwned> FromTrigger for MqttBatch<T> {
    fn from_trigger(project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::MqttBatch { messages, .. } = t else {
            return Err(Error::bad_request("not a batch of MQTT messages"));
        };
        let mut out = Vec::with_capacity(messages.len());
        let mut skipped = 0;
        for m in messages {
            match serde_json::from_slice(&m.payload) {
                Ok(body) => out.push(Mqtt {
                    topic: m.topic.clone(),
                    device: device_of(project, &m.topic),
                    body,
                    retain: m.retain,
                }),
                Err(e) => {
                    skipped += 1;
                    tracing::debug!(topic = %m.topic, error = %e, "a batched message isn't what this takes");
                }
            }
        }
        if skipped > 0 {
            tracing::warn!(
                "{skipped} of {} batched messages didn't parse and were skipped",
                messages.len()
            );
        }
        Ok(Self {
            messages: out,
            skipped,
        })
    }
}

impl FromTrigger for MqttBatchRaw {
    fn from_trigger(project: &str, t: &Trigger) -> Result<Self> {
        let Trigger::MqttBatch { messages, .. } = t else {
            return Err(Error::bad_request("not a batch of MQTT messages"));
        };
        Ok(Self {
            messages: messages
                .iter()
                .map(|m| MqttRaw {
                    topic: m.topic.clone(),
                    device: device_of(project, &m.topic),
                    payload: Bytes::copy_from_slice(&m.payload),
                    retain: m.retain,
                })
                .collect(),
        })
    }
}

pub(crate) type TriggerFn =
    Arc<dyn Fn(Cx, &str, &Trigger) -> BoxFuture<Result<(), String>> + Send + Sync>;
pub(crate) type TickFn = Arc<dyn Fn(Cx) -> BoxFuture<Result<(), String>> + Send + Sync>;
pub(crate) type BackgroundFn = Arc<dyn Fn(Cx, Stop) -> BoxFuture<Result<(), String>> + Send + Sync>;

/// An `async fn(Cx, Mqtt<T> | MqttRaw | Job<T> | DeviceEvent) -> Result<()>`.
pub trait TriggerHandler<A>: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx, project: &str, t: &Trigger) -> BoxFuture<Result<(), String>>;
}

impl<F, Fut, A> TriggerHandler<A> for F
where
    F: Fn(Cx, A) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
    A: FromTrigger + Send + 'static,
{
    fn call(self, cx: Cx, project: &str, t: &Trigger) -> BoxFuture<Result<(), String>> {
        let arg = A::from_trigger(project, t);
        Box::pin(async move {
            let arg = arg.map_err(|e| e.to_string())?;
            (self)(cx, arg).await.map_err(|e| e.to_string())
        })
    }
}

/// An `async fn(Cx) -> Result<()>`: a tick.
pub trait TickHandler: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx) -> BoxFuture<Result<(), String>>;
}

impl<F, Fut> TickHandler for F
where
    F: Fn(Cx) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx) -> BoxFuture<Result<(), String>> {
        Box::pin(async move { (self)(cx).await.map_err(|e| e.to_string()) })
    }
}

/// Tells a background task to stop: a newer version took over, or the backend is stopping.
#[derive(Debug, Clone)]
pub struct Stop(pub(crate) tokio::sync::watch::Receiver<bool>);

impl Stop {
    pub fn is_stopped(&self) -> bool {
        *self.0.borrow()
    }

    /// Waits until it's time to stop.
    pub async fn stopped(&mut self) {
        while !*self.0.borrow() {
            if self.0.changed().await.is_err() {
                return;
            }
        }
    }
}

/// An `async fn(Cx, Stop) -> Result<()>`: a background task.
pub trait BackgroundHandler: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx, stop: Stop) -> BoxFuture<Result<(), String>>;
}

impl<F, Fut> BackgroundHandler for F
where
    F: Fn(Cx, Stop) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx, stop: Stop) -> BoxFuture<Result<(), String>> {
        Box::pin(async move { (self)(cx, stop).await.map_err(|e| e.to_string()) })
    }
}
