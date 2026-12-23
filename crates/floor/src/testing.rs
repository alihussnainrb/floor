//! Testing a backend: its handlers against a real Postgres (a fresh database with its
//! migrations) and a fake Floor that records what they asked of it.
//!
//! ```ignore
//! #[tokio::test]
//! async fn an_event_opens_the_gate() {
//!     let t = floor::testing::TestApp::start(my_backend::app()).await;
//!     t.mqtt("dev-1/events", &serde_json::json!({ "plate": "LEB-4821" })).await.unwrap();
//!     assert!(t.commands().iter().any(|(device, name)| device == "dev-1" && name == "open_gate"));
//!     let token = t.sign_in(&["guard"]);
//!     let r = t.get("/api/visits", Some(&token)).await;
//!     assert_eq!(r.status, 200);
//!     t.close().await;
//! }
//! ```
//!
//! The database comes from `FLOOR_TEST_DATABASE_URL` (a server where the test may create
//! databases, e.g. `postgres://floor:floor@127.0.0.1:5432/postgres`): each `TestApp` makes its
//! own, applies the app's migrations, and drops it on `close`.
//!
//! A WhatsApp message with a file, as Floor delivers it: keep the file with `add_media`, then
//! send the event with its id; the handler reads it back with `cx.media().get(id)`.
//!
//! ```ignore
//! let id = t.add_media("text/csv", Some("guests.csv"), b"name,cnic\nAli,35202-1234567-1\n");
//! t.event("message.received", serde_json::json!({
//!     "id": "m-1", "channel": "whatsapp", "from": "+923001234567", "type": "document",
//!     "text": "Guests for Friday", "caption": "Guests for Friday",
//!     "media": { "id": id, "mimetype": "text/csv", "filename": "guests.csv", "size": 37 },
//! })).await.unwrap();
//! ```

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::link::{Reply, Trigger, User};
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::PgPool;

pub use crate::link::Call;

use crate::App;
use crate::cx::FloorApi;
use crate::handler::BoxFuture;
use crate::runtime::Runtime;

/// The project tests run as.
pub const PROJECT: &str = "test";

/// Floor, faked: answers calls and remembers them.
#[derive(Default)]
pub struct FakeFloor {
    calls: Mutex<Vec<Call>>,
    kv: Mutex<HashMap<String, Vec<u8>>>,
    secrets: Mutex<HashMap<String, String>>,
    users: Mutex<HashMap<String, User>>,
    devices: Mutex<HashMap<String, serde_json::Value>>,
    configs: Mutex<HashMap<String, serde_json::Map<String, serde_json::Value>>>,
    cameras: Mutex<Vec<serde_json::Value>>,
    /// People given access, by lower-case email: (role, status).
    access: Mutex<HashMap<String, (Option<String>, String)>>,
    /// Every call fails as if Floor were down (`t.floor_unreachable`).
    unreachable: std::sync::atomic::AtomicBool,
    answers: Mutex<std::collections::VecDeque<String>>,
    /// Files that came in with messages (`add_media`), by id: (info JSON, bytes).
    media: Mutex<HashMap<String, (serde_json::Value, Vec<u8>)>>,
    next: AtomicU64,
    blobs: Mutex<HashMap<String, Stored>>,
    /// Locks held: name → (token, until).
    locks: Mutex<HashMap<String, (i64, std::time::Instant)>>,
    lock_tokens: AtomicU64,
    /// Rate-limit hits: key → (when, cost).
    hits: Mutex<HashMap<String, Vec<(std::time::Instant, u64)>>>,
    subs: Mutex<Vec<FakeSub>>,
}

/// A small object: its bytes and type.
type Stored = (Vec<u8>, Option<String>);

struct FakeSub {
    channels: Vec<String>,
    org: Option<String>,
    tx: tokio::sync::mpsc::Sender<crate::link::RealtimeMessage>,
}

impl FakeFloor {
    /// Hands a realtime message to the backend's subscriptions that want it.
    fn fan_out(&self, channel: &str, org: Option<&str>, json: &str) -> u32 {
        let mut subs = self.subs.lock().unwrap();
        subs.retain(|s| !s.tx.is_closed());
        let mut n = 0;
        for s in subs.iter() {
            let wanted = s.channels.iter().any(|c| {
                c == channel
                    || c.strip_prefix("mqtt:").is_some_and(|f| {
                        channel
                            .strip_prefix("mqtt:")
                            .is_some_and(|t| crate::runtime::topic_matches(f, t))
                    })
            });
            let org_ok = match (&s.org, org) {
                (Some(want), Some(got)) => want == got,
                _ => true,
            };
            if wanted
                && org_ok
                && s.tx
                    .try_send(crate::link::RealtimeMessage {
                        channel: channel.to_owned(),
                        json: json.to_owned(),
                        at: 0,
                    })
                    .is_ok()
            {
                n += 1;
            }
        }
        n
    }
}

impl FloorApi for FakeFloor {
    fn subscribe(
        &self,
        channels: Vec<String>,
        org: Option<String>,
    ) -> BoxFuture<Result<tokio::sync::mpsc::Receiver<crate::link::RealtimeMessage>, String>> {
        let r = if self.unreachable.load(Ordering::Relaxed) {
            Err("Floor is unreachable (the test said so)".to_owned())
        } else {
            let (tx, rx) = tokio::sync::mpsc::channel(crate::link::SUB_BUFFER);
            self.subs
                .lock()
                .unwrap()
                .push(FakeSub { channels, org, tx });
            Ok(rx)
        };
        Box::pin(async move { r })
    }

    fn call(&self, call: Call) -> BoxFuture<Result<Reply, String>> {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        if self.unreachable.load(Ordering::Relaxed) {
            return Box::pin(async { Err("Floor is unreachable (the test said so)".to_owned()) });
        }
        let reply = match &call {
            Call::RealtimePublish { channel, json } => {
                self.fan_out(channel, None, json);
                Ok(Reply::Delivered(1))
            }
            Call::RealtimePublishIn { channel, org, json } => {
                self.fan_out(channel, Some(org), json);
                Ok(Reply::Delivered(1))
            }
            Call::BlobGet { key } => Ok(match self.blobs.lock().unwrap().get(key) {
                Some((body, ct)) => Reply::Blob {
                    body: body.clone(),
                    content_type: ct.clone(),
                    etag: Some(format!(
                        "\"{}\"",
                        fingerprint(&String::from_utf8_lossy(body))
                    )),
                },
                None => Reply::Value(None),
            }),
            Call::BlobPut {
                key,
                body,
                content_type,
            } => {
                if body.len() > 3 << 20 {
                    Err("invalid: small objects are at most 3 MiB; upload bigger ones with a signed URL".into())
                } else {
                    self.blobs
                        .lock()
                        .unwrap()
                        .insert(key.clone(), (body.clone(), content_type.clone()));
                    Ok(Reply::Done)
                }
            }
            Call::BlobHead { key } => Ok(Reply::Json(
                match self.blobs.lock().unwrap().get(key) {
                    Some((body, ct)) => serde_json::json!({
                        "size": body.len(), "content_type": ct,
                        "etag": format!("\"{}\"", fingerprint(&String::from_utf8_lossy(body))),
                    }),
                    None => serde_json::Value::Null,
                }
                .to_string(),
            )),
            Call::KvSetNx { key, value, .. } => {
                let mut kv = self.kv.lock().unwrap();
                let absent = !kv.contains_key(key);
                if absent {
                    kv.insert(key.clone(), value.clone());
                }
                Ok(Reply::Flag(absent))
            }
            Call::KvCas {
                key,
                expected,
                value,
                ..
            } => {
                let mut kv = self.kv.lock().unwrap();
                let matches = kv.get(key) == Some(expected);
                if matches {
                    match value {
                        Some(v) => kv.insert(key.clone(), v.clone()),
                        None => kv.remove(key),
                    };
                }
                Ok(Reply::Flag(matches))
            }
            Call::KvIncr { key, by, .. } => {
                let mut kv = self.kv.lock().unwrap();
                let now = match kv.get(key) {
                    None => Ok(0),
                    Some(v) => std::str::from_utf8(v)
                        .ok()
                        .and_then(|t| t.trim().parse::<i64>().ok())
                        .ok_or_else(|| format!("conflict: {key} isn't an integer")),
                };
                match now.and_then(|n| {
                    n.checked_add(*by)
                        .ok_or_else(|| format!("conflict: {key} would overflow"))
                }) {
                    Ok(n) => {
                        kv.insert(key.clone(), n.to_string().into_bytes());
                        Ok(Reply::Number(n))
                    }
                    Err(e) => Err(e),
                }
            }
            Call::Lock { name, ttl_ms, .. } => {
                // The fake doesn't wait: a held lock is refused at once.
                let now = std::time::Instant::now();
                let mut locks = self.locks.lock().unwrap();
                match locks.get(name) {
                    Some((_, until)) if *until > now => Ok(Reply::Lock(None)),
                    _ => {
                        let token = self.lock_tokens.fetch_add(1, Ordering::Relaxed) as i64 + 1;
                        locks.insert(
                            name.clone(),
                            (token, now + std::time::Duration::from_millis(*ttl_ms)),
                        );
                        Ok(Reply::Lock(Some(token)))
                    }
                }
            }
            Call::LockRenew {
                name,
                token,
                ttl_ms,
            } => {
                let now = std::time::Instant::now();
                let mut locks = self.locks.lock().unwrap();
                Ok(Reply::Flag(match locks.get_mut(name) {
                    Some((t, until)) if t == token && *until > now => {
                        *until = now + std::time::Duration::from_millis(*ttl_ms);
                        true
                    }
                    _ => false,
                }))
            }
            Call::Unlock { name, token } => {
                let mut locks = self.locks.lock().unwrap();
                let held = locks.get(name).is_some_and(|(t, _)| t == token);
                if held {
                    locks.remove(name);
                }
                Ok(Reply::Flag(held))
            }
            Call::RateLimit {
                key,
                limit,
                window_ms,
                cost,
            } => {
                let now = std::time::Instant::now();
                let window = std::time::Duration::from_millis(*window_ms);
                let mut hits = self.hits.lock().unwrap();
                let h = hits.entry(key.clone()).or_default();
                h.retain(|(at, _)| now.duration_since(*at) < window);
                let used: u64 = h.iter().map(|(_, c)| c).sum();
                let allowed = used + cost <= *limit;
                if allowed {
                    h.push((now, *cost));
                }
                let retry = if allowed {
                    0
                } else {
                    h.first().map_or(0, |(at, _)| {
                        window.saturating_sub(now.duration_since(*at)).as_millis() as u64
                    })
                };
                Ok(Reply::Json(
                    serde_json::json!({
                        "allowed": allowed,
                        "remaining": limit.saturating_sub(used + if allowed { *cost } else { 0 }),
                        "retry_after_ms": retry, "limit": limit,
                    })
                    .to_string(),
                ))
            }
            Call::Subscribe { .. } | Call::Unsubscribe { .. } => {
                Err("subscriptions go through FloorApi::subscribe".into())
            }
            Call::DeviceSetOrg { device, org } => {
                match self.devices.lock().unwrap().get_mut(device) {
                    Some(d) => {
                        d["org_id"] = org.clone().into();
                        d["org"] = org.clone().into();
                        Ok(Reply::Json(d.to_string()))
                    }
                    None => Err(format!(
                        "not_found: no device {device:?} in project {PROJECT:?}"
                    )),
                }
            }
            Call::DeviceListIn { status, org } => {
                let devices = self.devices.lock().unwrap();
                let mut list: Vec<_> = devices
                    .values()
                    .filter(|d| d["org_id"] == org.as_str() || d["org"] == org.as_str())
                    .filter(|d| status.as_deref().is_none_or(|s| d["status"] == s))
                    .cloned()
                    .collect();
                list.sort_by_key(|d| d["hardware_id"].as_str().unwrap_or_default().to_owned());
                Ok(Reply::Json(serde_json::Value::from(list).to_string()))
            }
            Call::Audit { .. } => Ok(Reply::Done),
            Call::MqttPublish { .. } => Ok(Reply::Done),
            Call::DeviceCommand { .. } => Ok(Reply::Command {
                id: format!("cmd-{n}"),
            }),
            Call::KvGet { key } => Ok(Reply::Value(self.kv.lock().unwrap().get(key).cloned())),
            Call::KvSet { key, value, .. } => {
                self.kv.lock().unwrap().insert(key.clone(), value.clone());
                Ok(Reply::Done)
            }
            Call::KvDelete { key } => {
                self.kv.lock().unwrap().remove(key);
                Ok(Reply::Done)
            }
            Call::Enqueue { .. } => Ok(Reply::Job {
                id: format!("job-{n}"),
            }),
            Call::Secret { name } => {
                Ok(Reply::Text(self.secrets.lock().unwrap().get(name).cloned()))
            }
            Call::VerifyUser { token } => match self.users.lock().unwrap().get(token) {
                Some(u) => Ok(Reply::User(Box::new(u.clone()))),
                None => Err("the token isn't valid for this project".into()),
            },
            Call::Notify { json } => {
                let m: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                Ok(Reply::Json(
                    serde_json::json!({
                        "id": format!("msg-{n}"),
                        "channel": m["channel"].as_str().unwrap_or("email"),
                        "status": "queued",
                    })
                    .to_string(),
                ))
            }
            Call::BlobUploadUrl { json } | Call::BlobDownloadUrl { json } => {
                let r: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let up = matches!(call, Call::BlobUploadUrl { .. });
                Ok(Reply::Json(
                    serde_json::json!({
                        "url": format!("https://blob.test/{PROJECT}/{}?signed", r["key"].as_str().unwrap_or("")),
                        "method": if up { "PUT" } else { "GET" },
                        "headers": {},
                        "expires_at": "2099-01-01T00:00:00Z",
                    })
                    .to_string(),
                ))
            }
            Call::BlobDelete { .. } => Ok(Reply::Done),
            Call::DeviceGet { device } => match self.devices.lock().unwrap().get(device) {
                Some(d) => Ok(Reply::Json(d.to_string())),
                None => Err(format!(
                    "not_found: no device {device:?} in project {PROJECT:?}"
                )),
            },
            Call::DeviceConfig { device, json } => {
                let p: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let mut configs = self.configs.lock().unwrap();
                let c = configs.entry(device.clone()).or_default();
                if let Some(set) = p["set"].as_object() {
                    c.extend(set.clone());
                }
                for k in p["remove"].as_array().into_iter().flatten() {
                    c.remove(k.as_str().unwrap_or_default());
                }
                Ok(Reply::Json(
                    serde_json::json!({ "device": device, "version": n + 1, "desired": c })
                        .to_string(),
                ))
            }
            Call::AiChat { .. } => {
                let text = self.answers.lock().unwrap().pop_front().unwrap_or_default();
                Ok(Reply::Json(
                    serde_json::json!({ "text": text, "model": "fake", "stop_reason": "end_turn" })
                        .to_string(),
                ))
            }
            Call::MediaInfo { id } => match self.media.lock().unwrap().get(id) {
                Some((info, _)) => Ok(Reply::Json(info.to_string())),
                None => Err("not_found: no such file in this project".into()),
            },
            Call::MediaRead { id, offset, len } => match self.media.lock().unwrap().get(id) {
                Some((_, bytes)) => {
                    let start = usize::try_from(*offset)
                        .unwrap_or(usize::MAX)
                        .min(bytes.len());
                    let end = start
                        .saturating_add((*len).min(2 * 1024 * 1024) as usize)
                        .min(bytes.len());
                    Ok(Reply::Value(Some(bytes[start..end].to_vec())))
                }
                None => Err("not_found: no such file in this project".into()),
            },
            Call::AiOcr { .. } => Err("invalid: Floor no longer reads text in images (OCR)".into()),
            Call::DeviceList { status } => {
                let devices = self.devices.lock().unwrap();
                let mut list: Vec<_> = devices
                    .values()
                    .filter(|d| status.as_deref().is_none_or(|s| d["status"] == s))
                    .cloned()
                    .collect();
                list.sort_by_key(|d| d["hardware_id"].as_str().unwrap_or_default().to_owned());
                Ok(Reply::Json(serde_json::Value::from(list).to_string()))
            }
            Call::DeviceApprove { device, .. } | Call::DeviceRevoke { device } => {
                let to = if matches!(call, Call::DeviceApprove { .. }) {
                    "active"
                } else {
                    "revoked"
                };
                match self.devices.lock().unwrap().get_mut(device) {
                    Some(d) if to == "active" && d["status"] != "pending" => Err(format!(
                        "conflict: only pending devices can be approved; this one is {}",
                        d["status"]
                    )),
                    Some(d) => {
                        d["status"] = to.into();
                        Ok(Reply::Json(d.to_string()))
                    }
                    None => Err(format!(
                        "not_found: no device {device:?} in project {PROJECT:?}"
                    )),
                }
            }
            Call::DeviceClaimCodes { json } => {
                let r: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let count = r["count"].as_u64().unwrap_or(1);
                let codes: Vec<String> = (0..count).map(|i| format!("TEST-{n}-{i}")).collect();
                Ok(Reply::Json(
                    serde_json::json!({ "codes": codes }).to_string(),
                ))
            }
            Call::CameraList => Ok(Reply::Json(
                serde_json::Value::from(self.cameras.lock().unwrap().clone()).to_string(),
            )),
            Call::LeaseOpen { json } => {
                let r: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let known = self.cameras.lock().unwrap().clone();
                let mut cameras = Vec::new();
                let mut missing = None;
                for c in r["cameras"].as_array().into_iter().flatten() {
                    let name = c.as_str().unwrap_or_default();
                    match known.iter().find(|k| k["name"] == name) {
                        Some(cam) => cameras.push(serde_json::json!({
                            "name": name, "label": cam["label"],
                            "whep_url": format!("https://media.test/{PROJECT}/{name}/whep"),
                        })),
                        None => missing = Some(name.to_owned()),
                    }
                }
                match missing {
                    Some(name) => Err(format!(
                        "not_found: no camera {name:?} in project {PROJECT:?}"
                    )),
                    None => Ok(Reply::Json(lease(
                        &format!("lease-{n}"),
                        &r["viewer"],
                        cameras,
                    ))),
                }
            }
            Call::LeaseRenew { id } => Ok(Reply::Json(lease(id, &"".into(), vec![]))),
            Call::LeaseEnd { .. } => Ok(Reply::Done),
            Call::CameraRegister { json } => match serde_json::from_str::<crate::Camera>(json) {
                Err(e) => Err(format!("the camera: {e}")),
                Ok(c) => {
                    let mut cams = self.cameras.lock().unwrap();
                    if cams.iter().any(|k| k["name"] == c.name.as_str()) {
                        Err(format!("conflict: camera {:?} already exists", c.name))
                    } else {
                        let v = serde_json::json!({
                            "name": c.name, "label": c.label, "device": c.device,
                            "status": "idle", "on_demand": c.on_demand, "record": c.record,
                            "readers": 0,
                        });
                        cams.push(v.clone());
                        Ok(Reply::Json(v.to_string()))
                    }
                }
            },
            Call::CameraRemove { name } => {
                self.cameras
                    .lock()
                    .unwrap()
                    .retain(|k| k["name"] != name.as_str());
                Ok(Reply::Done)
            }
            Call::DeviceClaim { json } => {
                // Like Floor: a new device is pending (active with a claim code); the same key
                // again is a no-op; a revoked device that claims with a new key starts over;
                // another key for an active or pending device is a conflict.
                let c: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let hw = c["hardware_id"].as_str().unwrap_or_default().to_owned();
                let key = c["public_key"].to_string();
                let fresh = if c["claim_code"].is_string() {
                    "active"
                } else {
                    "pending"
                };
                let mut devices = self.devices.lock().unwrap();
                let outcome = if hw.is_empty() {
                    Err("hardware_id is needed".to_owned())
                } else {
                    match devices.get_mut(&hw) {
                        None => {
                            devices.insert(
                                hw.clone(),
                                serde_json::json!({
                                    "hardware_id": hw, "name": hw, "kind": "test", "status": fresh,
                                    "online": false, "health": null, "labels": {},
                                    "key_fingerprint": fingerprint(&key), "public_key": key,
                                }),
                            );
                            Ok(())
                        }
                        Some(d) if d["public_key"] == key.as_str() || d["public_key"].is_null() => {
                            d["public_key"] = key.clone().into();
                            Ok(())
                        }
                        Some(d) if d["status"] == "revoked" => {
                            d["status"] = fresh.into();
                            d["public_key"] = key.clone().into();
                            d["key_fingerprint"] = fingerprint(&key).into();
                            Ok(())
                        }
                        Some(_) => Err(format!(
                            "conflict: {hw} is already claimed with another key"
                        )),
                    }
                };
                outcome.map(|()| {
                    let d = &devices[&hw];
                    Reply::Json(
                        serde_json::json!({
                            "device_id": format!("device-{hw}"), "status": d["status"],
                            "key_fingerprint": d["key_fingerprint"],
                        })
                        .to_string(),
                    )
                })
            }
            Call::DeviceToken { json, .. } => {
                // The fake reads the device from the assertion's `iss` (`<project>/<hw>`), from a
                // real ES256 JWT (not checking its signature) or from the bare `"test/<hw>"`.
                let r: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
                let assertion = r["assertion"].as_str().unwrap_or_default();
                let hw = assertion_device(assertion).unwrap_or_default();
                match self.devices.lock().unwrap().get(&hw) {
                    Some(d) if d["status"] == "active" => Ok(Reply::Json(
                        serde_json::json!({
                            "access_token": format!("device-token-{hw}"), "token_type": "Bearer",
                            "expires_in": 3600, "mqtt_username": format!("{PROJECT}:{hw}"),
                            "mqtt_topics": format!("{PROJECT}/{hw}/#"),
                            "media_path": format!("{PROJECT}/{hw}"),
                        })
                        .to_string(),
                    )),
                    Some(d) if d["status"] == "pending" => {
                        Err("device:pending: this device is waiting for approval".into())
                    }
                    Some(_) => {
                        Err("device:revoked: this device was revoked; it must claim again".into())
                    }
                    None => Err(
                        "device:unauthorized: the assertion isn't valid for a device Floor knows"
                            .into(),
                    ),
                }
            }
            Call::UserStatus { email, active } => {
                let email = email.trim().to_lowercase();
                let mut access = self.access.lock().unwrap();
                match access.get_mut(&email) {
                    None => Err(format!("not_found: {PROJECT} has no user {email}")),
                    Some((role, status)) if status == "invited" && *active => Err(format!(
                        "conflict: an invited user becomes active by using their invite link ({})",
                        role.as_deref().unwrap_or_default()
                    )),
                    Some((role, status)) => {
                        *status = if *active { "active" } else { "disabled" }.into();
                        Ok(Reply::Json(
                            serde_json::json!({
                                "user_id": format!("user-{email}"), "email": email, "name": email,
                                "status": status, "role": role, "org": null,
                            })
                            .to_string(),
                        ))
                    }
                }
            }
            Call::UserGet { email } => {
                let email = email.trim().to_lowercase();
                let found = self.access.lock().unwrap().get(&email).cloned();
                Ok(Reply::Json(
                    match found {
                        Some((role, status)) => serde_json::json!({
                            "user_id": format!("user-{email}"), "email": email, "name": email,
                            "status": status, "role": role, "org": null,
                        }),
                        None => serde_json::Value::Null,
                    }
                    .to_string(),
                ))
            }
            Call::UserAccess { json } => match serde_json::from_str::<crate::Access>(json) {
                Err(e) => Err(format!("the access: {e}")),
                Ok(a) => {
                    let email = a.email.trim().to_lowercase();
                    let mut access = self.access.lock().unwrap();
                    let new = !access.contains_key(&email);
                    if new && a.role.is_none() {
                        Ok(Reply::Json(
                            serde_json::json!({
                                "user_id": "", "email": email, "role": null, "status": "none",
                            })
                            .to_string(),
                        ))
                    } else {
                        let status = if new {
                            "invited".to_owned()
                        } else {
                            access[&email].1.clone()
                        };
                        access.insert(email.clone(), (a.role.clone(), status.clone()));
                        Ok(Reply::Json(
                            serde_json::json!({
                                "user_id": format!("user-{email}"), "email": email,
                                "role": a.role, "status": status,
                                "invite_url": new.then(|| format!("https://app.test/#type=invite&token=fal_{n}")),
                            })
                            .to_string(),
                        ))
                    }
                }
            },
        };
        if !matches!(call, Call::VerifyUser { .. }) {
            self.calls.lock().unwrap().push(call);
        }
        Box::pin(async move { reply })
    }
}

/// The hardware id an assertion names: its `iss` is `<project>/<hardware_id>`.
fn assertion_device(assertion: &str) -> Option<String> {
    use base64::Engine;
    let iss = match assertion.split('.').collect::<Vec<_>>()[..] {
        [_, payload, _] => {
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(payload.trim_end_matches('='))
                .ok()?;
            let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
            claims["iss"].as_str()?.to_owned()
        }
        _ => assertion.to_owned(),
    };
    iss.rsplit_once('/').map(|(_, hw)| hw.to_owned())
}

fn fingerprint(key: &str) -> String {
    use sha2::Digest;
    hex_of(&sha2::Sha256::digest(key.as_bytes())[..8])
}

fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn lease(id: &str, viewer: &serde_json::Value, cameras: Vec<serde_json::Value>) -> String {
    serde_json::json!({
        "id": id, "viewer": viewer, "cameras": cameras, "token": format!("lease-token-{id}"),
        "token_expires_at": "2099-01-01T00:00:00Z", "expires_at": "2099-01-01T00:00:00Z",
        "renew_every_secs": 30,
    })
    .to_string()
}

/// One field of [`TestApp::post_form`].
#[derive(Debug, Clone)]
pub struct FormPart {
    pub name: String,
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

impl FormPart {
    pub fn text(name: &str, value: &str) -> Self {
        Self {
            name: name.into(),
            filename: None,
            content_type: None,
            data: value.as_bytes().to_vec(),
        }
    }

    pub fn file(name: &str, filename: &str, content_type: &str, data: &[u8]) -> Self {
        Self {
            name: name.into(),
            filename: Some(filename.into()),
            content_type: Some(content_type.into()),
            data: data.to_vec(),
        }
    }
}

/// A response in a test.
#[derive(Debug, Clone)]
pub struct TestResponse {
    pub status: u16,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl TestResponse {
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not the JSON expected ({e}): {}", self.text()))
    }

    /// A response header, by its lower-case name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// The caller's end of a WebSocket in a test.
pub struct TestSocket(crate::ws::Socket);

impl TestSocket {
    pub async fn send_text(&mut self, t: &str) {
        self.0.send_text(t).await.expect("the socket is open");
    }

    pub async fn send_json(&mut self, v: &impl Serialize) {
        self.0.send_json(v).await.expect("the socket is open");
    }

    /// The next text message; None once the backend closed it.
    pub async fn recv_text(&mut self) -> Option<String> {
        match self.0.recv().await? {
            crate::ws::Message::Text(t) => Some(t),
            crate::ws::Message::Binary(b) => Some(String::from_utf8_lossy(&b).into_owned()),
        }
    }

    pub async fn recv_json(&mut self) -> Option<serde_json::Value> {
        let t = self.recv_text().await?;
        Some(serde_json::from_str(&t).unwrap_or_else(|e| panic!("not JSON ({e}): {t}")))
    }

    pub async fn close(self) {
        self.0.close().await;
    }
}

/// A backend under test.
pub struct TestApp {
    rt: Arc<Runtime>,
    pub floor: Arc<FakeFloor>,
    db: Option<(PgPool, String, String)>,
    users: AtomicU64,
}

impl TestApp {
    /// Starts `app` with a fresh database (when it has migrations or `FLOOR_TEST_DATABASE_URL`
    /// is set; else `DATABASE_URL`, as Floor's own tests use) and a fake Floor. Panics with
    /// what's missing.
    pub async fn start(app: App) -> Self {
        let admin = std::env::var("FLOOR_TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .ok();
        let db = match (&admin, app.migrations.clone()) {
            (None, Some(_)) => panic!(
                "this backend has migrations: set FLOOR_TEST_DATABASE_URL to a Postgres the tests may create databases on, \
                 e.g. postgres://floor:floor@127.0.0.1:5432/postgres"
            ),
            (None, None) => None,
            (Some(admin), migrations) => {
                let name = format!("floor_test_{}", uuid::Uuid::now_v7().simple());
                let server = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(1)
                    .connect(admin)
                    .await
                    .expect("FLOOR_TEST_DATABASE_URL");
                sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
                    .execute(&server)
                    .await
                    .expect("creating the test database");
                server.close().await;
                let url = with_database(admin, &name);
                let pool = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(4)
                    .connect(&url)
                    .await
                    .expect("the test database");
                if let Some(m) = migrations {
                    m.run(&pool)
                        .await
                        .unwrap_or_else(|e| panic!("applying the migrations: {e}"));
                }
                Some((pool, name, admin.clone()))
            }
        };
        let floor = Arc::new(FakeFloor::default());
        let rt = Runtime::new(
            app,
            PROJECT.into(),
            db.as_ref().map(|d| d.0.clone()),
            floor.clone(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        Self {
            rt: Arc::new(rt),
            floor,
            db,
            users: AtomicU64::new(1),
        }
    }

    /// A Cx as a trigger handler gets one (no caller), for calling Floor from a test.
    pub fn cx(&self) -> crate::Cx {
        self.rt.cx(None)
    }

    /// The test database.
    pub fn db(&self) -> &PgPool {
        &self.db.as_ref().expect("this test has no database").0
    }

    /// A bearer token for a user with `roles` in the organization `test-org`.
    pub fn sign_in(&self, roles: &[&str]) -> String {
        let n = self.users.load(Ordering::Relaxed);
        self.sign_in_user(&format!("00000000-0000-0000-0000-{n:012}"), roles)
    }

    /// The same for the user whose id is `id`, to test what they may do with their own records.
    pub fn sign_in_user(&self, id: &str, roles: &[&str]) -> String {
        let n = self.users.fetch_add(1, Ordering::Relaxed);
        self.sign_in_as(User {
            sub: id.to_owned(),
            kind: "user".into(),
            org: Some("test-org".into()),
            roles: roles.iter().map(|r| (*r).to_owned()).collect(),
            device: None,
            email: Some(format!("user{n}@test")),
            email_verified: true,
            name: Some(format!("User {n}")),
            expires_at: i64::MAX / 2,
            ..User::default()
        })
    }

    /// A bearer token for a project user whose active organization is `org`, where their role
    /// `org_role` allows `permissions` (as Floor Auth's organizations put in a token).
    pub fn sign_in_to_org(&self, org: &str, org_role: &str, permissions: &[&str]) -> String {
        let n = self.users.fetch_add(1, Ordering::Relaxed);
        self.sign_in_as(User {
            sub: format!("00000000-0000-0000-0000-{n:012}"),
            kind: "user".into(),
            org: Some(org.into()),
            email: Some(format!("user{n}@test")),
            email_verified: true,
            name: Some(format!("User {n}")),
            expires_at: i64::MAX / 2,
            org_id: Some(format!("00000000-0000-0000-0001-{n:012}")),
            org_role: Some(org_role.into()),
            org_permissions: permissions.iter().map(|p| (*p).to_owned()).collect(),
            ..User::default()
        })
    }

    /// A bearer token for the project's device `hardware_id`, as Floor's device protocol issues.
    pub fn sign_in_device(&self, hardware_id: &str) -> String {
        let n = self.users.fetch_add(1, Ordering::Relaxed);
        self.sign_in_as(User {
            sub: format!("device:00000000-0000-0000-0000-{n:012}"),
            kind: "device".into(),
            org: None,
            roles: vec![],
            device: Some(hardware_id.into()),
            email: None,
            name: None,
            expires_at: i64::MAX / 2,
            ..User::default()
        })
    }

    pub fn sign_in_as(&self, user: User) -> String {
        let token = format!("test-token-{}", self.users.fetch_add(1, Ordering::Relaxed));
        self.floor.users.lock().unwrap().insert(token.clone(), user);
        token
    }

    pub fn set_secret(&self, name: &str, value: &str) {
        self.floor
            .secrets
            .lock()
            .unwrap()
            .insert(name.into(), value.into());
    }

    pub async fn send(
        &self,
        method: Method,
        path_and_query: &str,
        token: Option<&str>,
        json: Option<serde_json::Value>,
    ) -> TestResponse {
        self.send_with(method, path_and_query, token, &[], json)
            .await
    }

    /// [`send`](Self::send) with request headers (`If-None-Match`, …).
    pub async fn send_with(
        &self,
        method: Method,
        path_and_query: &str,
        token: Option<&str>,
        extra: &[(&str, &str)],
        json: Option<serde_json::Value>,
    ) -> TestResponse {
        let body = json.map(|v| {
            (
                "application/json",
                Bytes::from(serde_json::to_vec(&v).unwrap()),
            )
        });
        self.send_body(method, path_and_query, token, extra, body)
            .await
    }

    /// A request with any body: `content_type` and its bytes (an image, CSV, …).
    pub async fn send_raw(
        &self,
        method: Method,
        path_and_query: &str,
        token: Option<&str>,
        content_type: &str,
        body: impl Into<Bytes>,
    ) -> TestResponse {
        self.send_body(
            method,
            path_and_query,
            token,
            &[],
            Some((content_type, body.into())),
        )
        .await
    }

    /// A `multipart/form-data` POST, as a browser's `FormData` sends it: text fields and files.
    ///
    /// ```ignore
    /// let r = t.post_form("/api/documents", Some(&token), &[
    ///     FormPart::text("title", "Insurance"),
    ///     FormPart::file("document", "policy.pdf", "application/pdf", b"%PDF-1.7 ..."),
    /// ]).await;
    /// ```
    pub async fn post_form(
        &self,
        path_and_query: &str,
        token: Option<&str>,
        parts: &[FormPart],
    ) -> TestResponse {
        let boundary = "floor-test-boundary-7MA4YWxkTrZu0gW";
        let mut body = Vec::new();
        for p in parts {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            match &p.filename {
                Some(f) => body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{}\"; filename=\"{f}\"\r\n",
                        p.name
                    )
                    .as_bytes(),
                ),
                None => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{}\"\r\n", p.name).as_bytes(),
                ),
            }
            if let Some(ct) = &p.content_type {
                body.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
            }
            body.extend_from_slice(b"\r\n");
            body.extend_from_slice(&p.data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        let ct = format!("multipart/form-data; boundary={boundary}");
        self.send_body(
            Method::POST,
            path_and_query,
            token,
            &[],
            Some((&ct, Bytes::from(body))),
        )
        .await
    }

    async fn send_body(
        &self,
        method: Method,
        path_and_query: &str,
        token: Option<&str>,
        extra: &[(&str, &str)],
        body: Option<(&str, Bytes)>,
    ) -> TestResponse {
        let (path, query) = path_and_query
            .split_once('?')
            .unwrap_or((path_and_query, ""));
        let mut headers = HeaderMap::new();
        for (k, v) in extra {
            headers.insert(
                http::header::HeaderName::from_bytes(k.as_bytes()).expect("a header name"),
                HeaderValue::from_str(v).expect("a header value"),
            );
        }
        if let Some(t) = token {
            headers.insert(
                http::header::AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
            );
        }
        let body = match body {
            Some((ct, bytes)) => {
                headers.insert(
                    http::header::CONTENT_TYPE,
                    HeaderValue::from_str(ct).expect("a content type"),
                );
                bytes
            }
            None => Bytes::new(),
        };
        let r = self.rt.http(method, path, query, headers, body).await;
        TestResponse {
            status: r.status,
            headers: r
                .headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                .collect(),
            body: r.body,
        }
    }

    pub async fn get(&self, path: &str, token: Option<&str>) -> TestResponse {
        self.send(Method::GET, path, token, None).await
    }

    pub async fn post(
        &self,
        path: &str,
        token: Option<&str>,
        json: serde_json::Value,
    ) -> TestResponse {
        self.send(Method::POST, path, token, Some(json)).await
    }

    /// Opens one of the backend's WebSockets as `token`'s holder, over an in-memory pipe. A
    /// refusal (401, 403, 404) comes back as the response the caller would have got.
    pub async fn ws(&self, path: &str, token: Option<&str>) -> Result<TestSocket, TestResponse> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let mut headers = HeaderMap::new();
        if let Some(t) = token {
            headers.insert(
                http::header::AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
            );
        }
        let (handler, cx, params) = match self.rt.ws_open(path, query, &headers).await {
            Ok(open) => open,
            Err(r) => {
                return Err(TestResponse {
                    status: r.status,
                    headers: r.headers,
                    body: r.body,
                });
            }
        };
        let io_tx = match crate::ws::open(handler, cx, params, query, path.to_owned()).await {
            crate::ws::Opened::Accepted(io_tx) => io_tx,
            crate::ws::Opened::Refused(r) => {
                return Err(TestResponse {
                    status: r.status,
                    headers: r.headers,
                    body: r.body,
                });
            }
        };
        let (server, client) = tokio::io::duplex(64 * 1024);
        let server: Box<dyn crate::ws::Io> = Box::new(server);
        let _ = io_tx.send(server);
        let socket = crate::ws::Socket::new(
            client,
            tokio_tungstenite::tungstenite::protocol::Role::Client,
            vec![],
            "",
        )
        .await;
        Ok(TestSocket(socket))
    }

    /// An MQTT message on `topic` (inside the project: `dev-1/events`).
    pub async fn mqtt(&self, topic: &str, body: &impl Serialize) -> Result<(), String> {
        let topic = if topic.starts_with(&format!("{PROJECT}/")) {
            topic.to_owned()
        } else {
            format!("{PROJECT}/{topic}")
        };
        let payload = serde_json::to_vec(body).unwrap();
        self.rt
            .trigger(Trigger::Mqtt {
                topic,
                payload,
                retain: false,
            })
            .await
    }

    /// A tick, by its name (`ocr_sweep.sweep` for `jobs/ocr-sweep.rs`'s `sweep`).
    pub async fn tick(&self, name: &str) -> Result<(), String> {
        self.rt.trigger(Trigger::Tick { name: name.into() }).await
    }

    /// A run of the `#[cron]` handler named `name` (`reports.nightly` for `jobs/reports.rs`'s
    /// `nightly`), as Floor's cron would start it.
    pub async fn cron(&self, name: &str) -> Result<(), String> {
        self.job(
            &crate::link::cron_queue(name),
            &serde_json::json!({ "cron": name }),
        )
        .await
    }

    /// Adds a device to the fake Floor, for `cx.device_info`: online, approved, with `health`.
    pub fn add_device(&self, hardware_id: &str, health: serde_json::Value) {
        self.floor.devices.lock().unwrap().insert(
            hardware_id.to_owned(),
            serde_json::json!({
                "hardware_id": hardware_id, "name": hardware_id, "kind": "test",
                "status": "active", "online": true, "health": health, "labels": {},
            }),
        );
    }

    /// Adds a device waiting for approval, for `cx.devices` and `cx.approve_device`.
    pub fn add_pending_device(&self, hardware_id: &str) {
        self.floor.devices.lock().unwrap().insert(
            hardware_id.to_owned(),
            serde_json::json!({
                "hardware_id": hardware_id, "name": hardware_id, "kind": "test",
                "status": "pending", "online": false, "health": null, "labels": {},
            }),
        );
    }

    /// Adds a camera, for `cx.cameras` and `cx.open_lease`.
    pub fn add_camera(&self, name: &str, label: &str) {
        self.floor.cameras.lock().unwrap().push(serde_json::json!({
            "name": name, "label": label, "device": "cam-device", "status": "live",
            "on_demand": true, "record": false, "readers": 0,
        }));
    }

    /// From now on every call to Floor fails as it does when Floor is down (`Error::Floor`, a
    /// 502); `false` brings it back.
    pub fn floor_unreachable(&self, down: bool) {
        self.floor.unreachable.store(down, Ordering::Relaxed);
    }

    /// A person's Floor status (`invited`, `active`, `disabled`), as `cx.person` reports it:
    /// `active` once they've used their invite link. They must have been given access first.
    pub fn set_person_status(&self, email: &str, status: &str) {
        if let Some((_, s)) = self
            .floor
            .access
            .lock()
            .unwrap()
            .get_mut(&email.trim().to_lowercase())
        {
            *s = status.to_owned();
        }
    }

    /// Revokes a device in the fake Floor, as an operator would.
    pub fn revoke_device(&self, hardware_id: &str) {
        if let Some(d) = self.floor.devices.lock().unwrap().get_mut(hardware_id) {
            d["status"] = "revoked".into();
        }
    }

    /// A person's role in the project after `cx.grant`: `Some(None)` when they were given
    /// access and it was taken away, `None` when they were never given any.
    pub fn access(&self, email: &str) -> Option<Option<String>> {
        self.floor
            .access
            .lock()
            .unwrap()
            .get(&email.trim().to_lowercase())
            .map(|(role, _)| role.clone())
    }

    /// What the next `cx.chat` answers (in order; an empty answer once they run out).
    pub fn answer_chat(&self, text: &str) {
        self.floor
            .answers
            .lock()
            .unwrap()
            .push_back(text.to_owned());
    }

    /// Keeps a file as Floor keeps one that came in with a WhatsApp message; returns its id, the
    /// `media.id` to put in a `message.received` event for `cx.media().get(id)`. Ids that weren't
    /// added (another project's, say) are not found.
    pub fn add_media(&self, mimetype: &str, filename: Option<&str>, bytes: &[u8]) -> String {
        let n = self.floor.next.fetch_add(1, Ordering::Relaxed);
        let id = format!("00000000-0000-7000-8000-{n:012x}");
        let info = serde_json::json!({
            "id": id, "message_id": null, "mimetype": mimetype, "filename": filename,
            "size": bytes.len(), "created_at": "2026-12-14T00:00:00Z",
            "expires_at": "2099-01-01T00:00:00Z",
        });
        self.floor
            .media
            .lock()
            .unwrap()
            .insert(id.clone(), (info, bytes.to_vec()));
        id
    }

    /// The messages the backend sent through `cx.notify`.
    pub fn sent(&self) -> Vec<crate::Notification> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Notify { json } => serde_json::from_str(&json).ok(),
                _ => None,
            })
            .collect()
    }

    /// A job on `queue` with `body`.
    pub async fn job(&self, queue: &str, body: &impl Serialize) -> Result<(), String> {
        let json = serde_json::to_string(body).unwrap();
        self.rt
            .trigger(Trigger::Job {
                id: uuid::Uuid::now_v7().to_string(),
                queue: queue.into(),
                json,
                attempt: 1,
            })
            .await
    }

    /// A device event (`online`, …) with the hub's JSON.
    pub async fn device(&self, event: &str, data: serde_json::Value) -> Result<(), String> {
        self.rt
            .trigger(Trigger::Device {
                event: event.into(),
                json: data.to_string(),
            })
            .await
    }

    /// One of the project's events (`message.received`, …) with its data.
    pub async fn event(&self, kind: &str, data: serde_json::Value) -> Result<(), String> {
        self.rt
            .trigger(Trigger::Event {
                kind: kind.into(),
                json: data.to_string(),
            })
            .await
    }

    /// A batch of MQTT messages for the `#[mqtt(…, batch = …)]` handler of `filter` (inside the
    /// project: `+/telemetry`): each (topic inside the project, JSON body).
    pub async fn mqtt_batch(
        &self,
        filter: &str,
        messages: &[(&str, serde_json::Value)],
    ) -> Result<(), String> {
        let abs = |t: &str| {
            if t.starts_with(&format!("{PROJECT}/")) {
                t.to_owned()
            } else {
                format!("{PROJECT}/{t}")
            }
        };
        self.rt
            .trigger(Trigger::MqttBatch {
                filter: abs(filter),
                messages: messages
                    .iter()
                    .map(|(t, v)| crate::link::MqttMessage {
                        topic: abs(t),
                        payload: serde_json::to_vec(v).unwrap(),
                        retain: false,
                    })
                    .collect(),
            })
            .await
    }

    /// A realtime message on `channel` (`devices`, `app:alerts`, `mqtt:test/dev-1/health`), as
    /// Floor would hand it to the backend's subscriptions; `org` is the organization it's in.
    /// How many subscriptions got it.
    pub fn realtime(&self, channel: &str, org: Option<&str>, data: serde_json::Value) -> u32 {
        self.floor.fan_out(channel, org, &data.to_string())
    }

    /// Puts a device (added with [`add_device`](Self::add_device)) in an organization.
    pub fn set_device_org(&self, hardware_id: &str, org: &str) {
        if let Some(d) = self.floor.devices.lock().unwrap().get_mut(hardware_id) {
            d["org_id"] = org.into();
            d["org"] = org.into();
        }
    }

    /// What the backend wrote to the audit log, in order.
    pub fn audited(&self) -> Vec<crate::link::AuditEntry> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Audit { json } => serde_json::from_str(&json).ok(),
                _ => None,
            })
            .collect()
    }

    /// A small object the backend wrote with `cx.blob_put`, or one to read: (body, type).
    pub fn blob(&self, key: &str) -> Option<(Vec<u8>, Option<String>)> {
        self.floor.blobs.lock().unwrap().get(key).cloned()
    }

    pub fn put_blob(&self, key: &str, body: &[u8], content_type: Option<&str>) {
        self.floor
            .blobs
            .lock()
            .unwrap()
            .insert(key.into(), (body.to_vec(), content_type.map(str::to_owned)));
    }

    /// A value in the fake KV store.
    pub fn kv(&self, key: &str) -> Option<Vec<u8>> {
        self.floor.kv.lock().unwrap().get(key).cloned()
    }

    /// Everything the backend asked of Floor, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.floor.calls.lock().unwrap().clone()
    }

    /// The device commands sent: (device, command).
    pub fn commands(&self) -> Vec<(String, String)> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::DeviceCommand { device, name, .. } => Some((device, name)),
                _ => None,
            })
            .collect()
    }

    /// What was published on realtime channels: (`app:<name>`, the message).
    pub fn published(&self) -> Vec<(String, serde_json::Value)> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::RealtimePublish { channel, json }
                | Call::RealtimePublishIn { channel, json, .. } => {
                    Some((channel, serde_json::from_str(&json).unwrap_or_default()))
                }
                _ => None,
            })
            .collect()
    }

    /// Drops the test database.
    pub async fn close(self) {
        if let Some((pool, name, admin)) = self.db {
            pool.close().await;
            if let Ok(server) = sqlx::postgres::PgPoolOptions::new()
                .max_connections(1)
                .connect(&admin)
                .await
            {
                let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                    "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
                )))
                .execute(&server)
                .await;
                server.close().await;
            }
        }
    }
}

/// `postgres://…/postgres?x` with another database name.
fn with_database(url: &str, name: &str) -> String {
    let (base, query) = url
        .split_once('?')
        .map(|(b, q)| (b, Some(q)))
        .unwrap_or((url, None));
    let base = match base.rfind('/') {
        Some(i) if base[..i].contains("://") && i > base.find("://").unwrap() + 2 => &base[..i],
        _ => base,
    };
    match query {
        Some(q) => format!("{base}/{name}?{q}"),
        None => format!("{base}/{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::with_database;

    #[test]
    fn database_urls() {
        assert_eq!(
            with_database("postgres://a:b@h:5432/postgres", "t1"),
            "postgres://a:b@h:5432/t1"
        );
        assert_eq!(
            with_database("postgres://a:b@h:5432/postgres?sslmode=disable", "t1"),
            "postgres://a:b@h:5432/t1?sslmode=disable"
        );
    }
}
