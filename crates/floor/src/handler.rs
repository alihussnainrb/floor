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

/// The query string: `Query<Filter>` from `?lane=3&cursor=…`.
#[derive(Debug, Clone, Default)]
pub struct Query<T>(pub T);

impl<T: DeserializeOwned + Type> FromRequest for Query<T> {
    fn input(reg: &mut Registry) -> Input {
        Input::Query {
            shape: T::shape(reg),
        }
    }

    fn from_request(req: &Request) -> Result<Self> {
        serde_urlencoded::from_str(&req.query)
            .map(Query)
            .map_err(|e| Error::bad_request(format!("the query isn't what this takes: {e}")))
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
                    $(let $a = match $a::from_request(&req) {
                        Ok(v) => v,
                        Err(e) => return e.into_response(),
                    };)*
                    (self)(cx, $($a,)*).await.into_response()
                })
            }

            fn describe(reg: &mut Registry) -> (Vec<Input>, Output) {
                (vec![$($a::input(reg)),*], R::output(reg))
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

/// One of the project's events, the ones its webhooks get: `message.received` (a WhatsApp
/// message came in), `message.status`, `device.online`, `alert.fired`, … `body` is the event's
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
