//! Floor's events (docs/functions.md, "Events"): a signed `POST /_floor/events/<name>` each,
//! whose answer is the ack.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use bytes::Bytes;
use hmac::{Hmac, KeyInit, Mac};
use http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;

use super::manifest::{Handler, On};
use crate::link::{MqttMessage, Trigger};
use crate::response::Response;
use crate::runtime::Runtime;
use crate::{Error, handler::BoxFuture};

/// Where events come in.
pub(crate) const PATH: &str = "/_floor/events/";
/// The largest event: a batch of 5,000 messages.
pub(crate) const MAX_BODY: usize = 64 * 1024 * 1024;
/// How far a signature's time may be from the instance's clock, in seconds.
const TOLERANCE: i64 = 300;

/// The app's event handlers by name, and the key their events are signed with.
pub(crate) struct Events {
    handlers: HashMap<String, On>,
    secret: String,
}

impl Events {
    pub fn new(handlers: Vec<Handler>, secret: String) -> Self {
        Self {
            handlers: handlers.into_iter().map(|h| (h.name, h.on)).collect(),
            secret,
        }
    }

    /// One event. 2xx is done, 4xx means Floor shouldn't send it again, anything else that it
    /// should.
    pub async fn deliver(
        &self,
        rt: &Arc<Runtime>,
        name: &str,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Response {
        let header = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
        let (id, kind) = (header("floor-event-id"), header("floor-event-type"));
        let signed = Signed {
            id,
            name,
            kind,
            attempt: header("floor-attempt"),
            body: &body,
        };
        if let Err(why) = signed.check(&self.secret, header("floor-signature"), now()) {
            return refusal(401, "bad_signature", why);
        }
        let Some(&on) = self.handlers.get(name) else {
            return refusal(404, "no_handler", &format!("no event handler named {name}"));
        };
        let trigger = match read(kind, &body) {
            Ok(t) => t,
            Err(why) => return refusal(400, "bad_request", &why),
        };
        let cx = rt.cx_in(None, id.to_owned());
        let what = format!("{name} (attempt {})", signed.attempt);
        match rt
            .handle(&what, cx, |cx| Ok(run(rt, on, cx, &trigger)))
            .await
        {
            Ok(()) => Response::new(204, ""),
            // The event isn't what the handler takes, or the handler says so: the next try
            // would be the same.
            Err(Error::BadRequest(m)) => refusal(400, "bad_request", &m),
            Err(e @ Error::TooManyRequests { retry_after_secs }) => {
                refusal(429, "too_many_requests", &e.to_string())
                    .header("retry-after", &retry_after_secs.max(1).to_string())
            }
            // Everything else may pass: as with a linked backend, a job that failed is tried
            // again, whatever its error.
            Err(e) => refusal(500, "failed", &e.to_string()),
        }
    }
}

/// The handler an event is for. Its name says which, so two on overlapping filters each get
/// their own.
fn run(rt: &Runtime, on: On, cx: crate::Cx, t: &Trigger) -> BoxFuture<Result<(), Error>> {
    let (app, project) = (&rt.app, rt.project());
    match on {
        On::Mqtt(i) => (app.mqtt[i].1)(cx, project, t),
        On::Batch(i) => (app.mqtt_batches[i].handler)(cx, project, t),
        On::Device(i) => (app.device[i].1)(cx, project, t),
        On::Event(i) => (app.events[i].1)(cx, project, t),
        On::Job(i) => (app.jobs[i].2)(cx, project, t),
        On::Cron(i) => (app.cron[i].3)(cx),
        On::Every(i) => (app.every[i].2)(cx),
    }
}

/// `{ "error": { code, message } }`, as the protocol has it.
fn refusal(status: u16, code: &str, message: &str) -> Response {
    Response::json(
        status,
        &json!({ "error": { "code": code, "message": message } }),
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Everything of an event that its signature covers.
pub(super) struct Signed<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    /// As it's sent.
    pub attempt: &'a str,
    pub body: &'a [u8],
}

impl Signed<'_> {
    fn mac(&self, secret: &str, t: i64) -> Hmac<Sha256> {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
            .expect("HMAC takes any key length");
        let (id, name, kind, attempt) = (self.id, self.name, self.kind, self.attempt);
        mac.update(format!("{t}\n{id}\n{name}\n{kind}\n{attempt}\n").as_bytes());
        mac.update(self.body);
        mac
    }

    /// Checks `floor-signature` (`t=…,v1=…`, a `v1` per secret while one replaces another).
    pub fn check(&self, secret: &str, header: &str, now: i64) -> Result<(), &'static str> {
        if secret.is_empty() {
            return Err("FLOOR_EVENT_SECRET isn't set: refusing unsigned events");
        }
        let mut t = None;
        let mut sigs = Vec::new();
        for part in header.split(',') {
            match part.trim().split_once('=') {
                Some(("t", v)) => t = v.parse::<i64>().ok(),
                Some(("v1", v)) => sigs.push(v),
                _ => {}
            }
        }
        let t = t.ok_or("no floor-signature with a time")?;
        if now.abs_diff(t) > TOLERANCE.unsigned_abs() {
            return Err("the signature is too old, or the clocks disagree: a possible replay");
        }
        let mac = self.mac(secret, t);
        let matches = sigs
            .iter()
            .filter_map(|s| hex::decode(s).ok())
            .any(|s| mac.clone().verify_slice(&s).is_ok());
        if !matches {
            return Err("the signature doesn't match");
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn sign(&self, secret: &str, t: i64) -> String {
        let v1 = hex::encode(self.mac(secret, t).finalize().into_bytes());
        format!("t={t},v1={v1}")
    }
}

#[derive(Deserialize)]
struct Message {
    topic: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    payload_b64: Option<String>,
    #[serde(default)]
    retain: bool,
}

impl Message {
    fn payload(self) -> Result<(String, Vec<u8>, bool), String> {
        let payload = match (self.text, self.payload_b64) {
            (Some(t), _) => t.into_bytes(),
            (None, Some(b)) => base64::engine::general_purpose::STANDARD
                .decode(b)
                .map_err(|e| format!("payload_b64: {e}"))?,
            (None, None) => Vec::new(),
        };
        Ok((self.topic, payload, self.retain))
    }
}

/// An event's body as the trigger a linked backend would get.
pub(super) fn read(kind: &str, body: &[u8]) -> Result<Trigger, String> {
    #[derive(Deserialize)]
    struct Batch {
        filter: String,
        messages: Vec<Message>,
    }
    #[derive(Deserialize)]
    struct Device {
        event: String,
        #[serde(default)]
        device: Option<String>,
        #[serde(default)]
        data: Value,
    }
    #[derive(Deserialize)]
    struct Job {
        queue: String,
        id: String,
        #[serde(default)]
        payload: Value,
        attempt: u32,
    }
    #[derive(Deserialize)]
    struct Cron {
        name: String,
    }
    #[derive(Deserialize)]
    struct Event {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        data: Value,
    }
    fn of<'a, T: Deserialize<'a>>(kind: &str, body: &'a [u8]) -> Result<T, String> {
        serde_json::from_slice(body).map_err(|e| format!("the {kind} event's body: {e}"))
    }
    Ok(match kind {
        "mqtt.message" => {
            let (topic, payload, retain) = of::<Message>(kind, body)?.payload()?;
            Trigger::Mqtt {
                topic,
                payload,
                retain,
            }
        }
        "mqtt.batch" => {
            let b: Batch = of(kind, body)?;
            let messages = b
                .messages
                .into_iter()
                .map(|m| {
                    m.payload().map(|(topic, payload, retain)| MqttMessage {
                        topic,
                        payload,
                        retain,
                    })
                })
                .collect::<Result<_, _>>()?;
            Trigger::MqttBatch {
                filter: b.filter,
                messages,
            }
        }
        "job" => {
            let j: Job = of(kind, body)?;
            Trigger::Job {
                id: j.id,
                queue: j.queue,
                json: j.payload.to_string(),
                attempt: j.attempt,
            }
        }
        "cron" => Trigger::Tick {
            name: of::<Cron>(kind, body)?.name,
        },
        "event" => {
            let e: Event = of(kind, body)?;
            Trigger::Event {
                kind: e.kind,
                json: e.data.to_string(),
            }
        }
        k if k.starts_with("device.") => {
            let mut d: Device = of(kind, body)?;
            // Handlers read the device from the data, as on the link.
            if let (Some(device), Some(data)) = (d.device, d.data.as_object_mut()) {
                data.entry("device").or_insert(Value::from(device));
            }
            Trigger::Device {
                event: d.event,
                json: d.data.to_string(),
            }
        }
        other => return Err(format!("this framework doesn't know {other:?} events")),
    })
}
