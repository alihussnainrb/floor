//! An app served as a function on a Unix socket, with a stand-in for Floor's bindings on another.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{Value, json};
use tokio::net::{UnixListener, UnixStream};

use super::events::{Signed, read};
use super::{Config, manifest};
use crate::app::Permissions;
use crate::link::{Call, Reply, Trigger};
use crate::prelude::*;
use crate::{App, Auth};

const SECRET: &str = "whsec_test";
const ISSUER: &str = "https://floor.test";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

// --- tokens ------------------------------------------------------------------------------------

struct Key(SigningKey, &'static str);

impl Key {
    fn new(seed: u8, kid: &'static str) -> Self {
        Self(SigningKey::from_slice(&[seed; 32]).unwrap(), kid)
    }

    fn jwk(&self) -> Value {
        let p = self.0.verifying_key().to_sec1_point(false);
        let b = p.as_bytes();
        let part = |r: std::ops::Range<usize>| URL_SAFE_NO_PAD.encode(&b[r]);
        json!({ "kty": "EC", "crv": "P-256", "kid": self.1, "x": part(1..33), "y": part(33..65) })
    }

    /// A user's token, with `over` on top of its claims.
    fn token(&self, over: Value) -> String {
        let mut c = json!({
            "iss": ISSUER, "sub": "u1", "project": "gate", "token_use": "access",
            "exp": now() + 600, "roles": ["guard"], "org": "acme", "org_id": "o1",
        });
        for (k, v) in over.as_object().unwrap() {
            c[k] = v.clone();
        }
        let b64 = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
        let head = json!({ "alg": "ES256", "kid": self.1 });
        let signed = format!("{}.{}", b64(head), b64(c));
        let s: Signature = self.0.sign(signed.as_bytes());
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(s.to_bytes()))
    }
}

// --- Floor's side --------------------------------------------------------------------------------

#[derive(Default)]
struct Floor {
    calls: Mutex<Vec<Call>>,
    kv: Mutex<HashMap<String, Vec<u8>>>,
    jwks: Mutex<Value>,
    jwks_reads: Mutex<usize>,
    /// Answers every call with this instead.
    refuse: Mutex<Option<(u16, Value)>>,
}

impl Floor {
    async fn answer(&self, req: hyper::Request<hyper::body::Incoming>) -> (u16, Vec<u8>) {
        if req.uri().path() == "/v1/jwks" {
            *self.jwks_reads.lock().unwrap() += 1;
            return (200, self.jwks.lock().unwrap().to_string().into_bytes());
        }
        assert_eq!(req.uri().path(), "/v1/call");
        let body = req.into_body().collect().await.unwrap().to_bytes();
        let call: Call = crate::link::decode(&body).unwrap();
        self.calls.lock().unwrap().push(call.clone());
        if let Some((status, v)) = self.refuse.lock().unwrap().clone() {
            return (status, v.to_string().into_bytes());
        }
        let reply = match call {
            Call::KvSet { key, value, .. } => {
                self.kv.lock().unwrap().insert(key, value);
                Reply::Done
            }
            Call::DeviceGet { device } if device == "gw-1" => {
                Reply::Json(json!({ "org_id": "o7", "org": "seven" }).to_string())
            }
            other => {
                let why = format!("no {other:?} here");
                let e = json!({ "error": { "code": "not_found", "message": why } });
                return (404, e.to_string().into_bytes());
            }
        };
        (200, crate::link::to_bytes(&reply).unwrap())
    }
}

struct World {
    floor: Arc<Floor>,
    dir: tempfile::TempDir,
    stop: tokio::sync::watch::Sender<bool>,
    served: tokio::task::JoinHandle<anyhow::Result<()>>,
}

async fn world(app: App, keys: &[&Key]) -> World {
    let dir = tempfile::tempdir().unwrap();
    let floor = Arc::new(Floor::default());
    let listener = UnixListener::bind(dir.path().join("bindings.sock")).unwrap();
    let f = floor.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let f = f.clone();
            let svc = service_fn(move |req| {
                let f = f.clone();
                async move {
                    let (status, body) = f.answer(req).await;
                    hyper::Response::builder()
                        .status(status)
                        .body(Full::new(Bytes::from(body)))
                }
            });
            tokio::spawn(
                hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(s), svc),
            );
        }
    });
    let jwks = json!({ "keys": keys.iter().map(|k| k.jwk()).collect::<Vec<_>>() });
    let at = |name: &str| format!("unix:{}", dir.path().join(name).display());
    let config = Config {
        listen: at("fn.sock"),
        bindings: at("bindings.sock"),
        project: "gate".into(),
        issuer: ISSUER.into(),
        jwks: jwks.to_string(),
        event_secret: SECRET.into(),
        database_url: None,
    };
    *floor.jwks.lock().unwrap() = jwks;
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let served = tokio::spawn(super::serve_until(app, config, stopped));
    let w = World {
        floor,
        dir,
        stop,
        served,
    };
    for _ in 0..200 {
        if UnixStream::connect(w.dir.path().join("fn.sock"))
            .await
            .is_ok()
        {
            return w;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it doesn't serve");
}

impl World {
    async fn send(&self, req: http::request::Builder, body: impl Into<Bytes>) -> (u16, Value) {
        let s = UnixStream::connect(self.dir.path().join("fn.sock"))
            .await
            .unwrap();
        let (mut c, conn) = hyper::client::conn::http1::handshake(TokioIo::new(s))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = req.header("host", "gate").body(Full::new(body.into()));
        let r = c.send_request(req.unwrap()).await.unwrap();
        let status = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        let text = || Value::from(String::from_utf8_lossy(&b).into_owned());
        (
            status,
            serde_json::from_slice(&b).unwrap_or_else(|_| text()),
        )
    }

    async fn get(&self, path: &str, token: Option<&str>) -> (u16, Value) {
        let mut req = http::Request::get(path);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        self.send(req, "").await
    }

    async fn event(&self, name: &str, kind: &str, body: Value) -> (u16, Value) {
        let body = body.to_string();
        let e = Signed {
            id: "evt_1",
            name,
            kind,
            attempt: "1",
            body: body.as_bytes(),
        };
        let signature = e.sign(SECRET, now());
        self.signed(name, kind, &signature, body).await
    }

    async fn signed(&self, name: &str, kind: &str, sig: &str, body: String) -> (u16, Value) {
        let req = http::Request::post(format!("/_floor/events/{name}"))
            .header("floor-event-id", "evt_1")
            .header("floor-event-type", kind)
            .header("floor-attempt", "1")
            .header("floor-signature", sig);
        self.send(req, body).await
    }
}

// --- the app -------------------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct Read {
    plate: String,
}

async fn read_event(cx: Cx, m: Mqtt<Read>) -> Result<()> {
    match m.body.plate.as_str() {
        "gone" => return Err(Error::not_found("no such visit")),
        "wrong" => return Err(Error::bad_request("not a plate")),
        "panic" => panic!("a bug"),
        _ => {}
    }
    cx.kv_set(&m.device, m.body.plate.into_bytes(), None).await
}

async fn whoami(cx: Cx) -> Result<Json<Value>> {
    let u = cx.user()?;
    Ok(Json(
        json!({ "sub": u.sub, "kind": u.kind, "org": u.org, "org_id": u.org_id }),
    ))
}

async fn anyone(cx: Cx) -> Result<Json<Value>> {
    Ok(Json(json!({ "signed_in": cx.user().is_ok() })))
}

async fn slow(cx: Cx) -> Result<Json<Value>> {
    tokio::time::sleep(Duration::from_millis(400)).await;
    cx.kv_set("slow", b"done".to_vec(), None).await?;
    Ok(Json(json!("done")))
}

async fn tick(cx: Cx) -> Result<()> {
    cx.kv_set("tick", b"1".to_vec(), None).await
}

fn app() -> App {
    let mut a = App::new("gate", "1.0.0");
    a.route(http::Method::GET, "/api/me", Auth::SignedIn, whoami);
    a.route(http::Method::GET, "/api/device", Auth::Device, whoami);
    a.route(http::Method::GET, "/api/open", Auth::Public, anyone);
    a.route(http::Method::GET, "/api/slow", Auth::Public, slow);
    a.route(
        http::Method::GET,
        "/api/visits/{id}",
        Auth::Can("visits:read"),
        anyone,
    );
    a.mqtt("+/events", read_event);
    a.mqtt("+/events", read_event);
    a.every("sweep.sweep", 300_000, tick);
    a.cron("prune.prune", "15 3 * * *", Some("Asia/Karachi"), tick);
    a.permissions(Permissions::new(&[(
        "visits:read",
        &["admin", "guard", "org:visitor"],
    )]));
    a
}

fn message(plate: &str) -> Value {
    json!({ "topic": "gate/gw-1/events", "text": json!({ "plate": plate }).to_string() })
}

// --- the tests -----------------------------------------------------------------------------------

#[test]
fn a_signature_is_the_one_the_protocol_shows() {
    let e = Signed {
        id: "evt_1",
        name: "mqtt.events",
        kind: "mqtt.message",
        attempt: "1",
        body: br#"{"topic":"gate/dev-1/events"}"#,
    };
    let t = 1_700_000_000;
    let v1 = "c5609865e695abb940b1e010f2cc5a19e97ba4cc98a4b79acb83c7bfcb616816";
    let sig = format!("t={t},v1={v1}");
    assert_eq!(e.sign(SECRET, t), sig);
    assert!(e.check(SECRET, &sig, t + 299).is_ok());
    // While a secret is replaced there are two, and either will do.
    let two = format!("t={t},v1={},v1={v1}", "0".repeat(64));
    assert!(e.check(SECRET, &two, t).is_ok());
    for (secret, header, at) in [
        (SECRET, sig.as_str(), t + 301),
        (SECRET, sig.as_str(), t - 301),
        ("another", sig.as_str(), t),
        ("", sig.as_str(), t),
        (SECRET, "", t),
        (SECRET, "t=1700000000", t),
        (SECRET, "t=1700000000,v1=zz", t),
    ] {
        assert!(
            e.check(secret, header, at).is_err(),
            "{secret:?} {header:?}"
        );
    }
    // Nothing of what's signed can be changed: not the event, nor whose it is.
    for other in [
        Signed {
            id: "evt_2",
            ..copy(&e)
        },
        Signed {
            name: "mqtt.other",
            ..copy(&e)
        },
        Signed {
            kind: "job",
            ..copy(&e)
        },
        Signed {
            attempt: "2",
            ..copy(&e)
        },
        Signed {
            body: b"{}",
            ..copy(&e)
        },
    ] {
        assert!(other.check(SECRET, &sig, t).is_err());
    }
}

fn copy<'a>(e: &Signed<'a>) -> Signed<'a> {
    Signed { ..*e }
}

#[test]
fn bodies_become_the_links_triggers() {
    let of = |kind: &str, v: Value| read(kind, v.to_string().as_bytes()).unwrap();
    let b64 = json!({ "topic": "gate/d/x", "payload_b64": "/wA=", "retain": true });
    let (topic, retain) = ("gate/d/x".to_owned(), true);
    assert_eq!(
        of("mqtt.message", b64),
        Trigger::Mqtt {
            topic,
            payload: vec![255, 0],
            retain
        }
    );
    let t = of(
        "device.online",
        json!({ "event": "online", "device": "gw-1", "org": null, "data": { "ip": "x" } }),
    );
    let Trigger::Device { event, json } = t else {
        panic!("{t:?}")
    };
    assert_eq!(event, "online");
    let data: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(data, json!({ "ip": "x", "device": "gw-1" }));
    assert_eq!(
        of(
            "job",
            json!({ "queue": "q", "id": "7", "payload": { "a": 1 }, "attempt": 3 })
        ),
        Trigger::Job {
            id: "7".into(),
            queue: "q".into(),
            json: r#"{"a":1}"#.into(),
            attempt: 3
        }
    );
    assert_eq!(
        of(
            "event",
            json!({ "id": "e", "type": "alert.fired", "data": [1] })
        ),
        Trigger::Event {
            kind: "alert.fired".into(),
            json: "[1]".into()
        }
    );
    assert!(read("mqtt.message", b"{}").is_err());
    assert!(read("sunrise", b"{}").unwrap_err().contains("sunrise"));
}

#[tokio::test]
async fn an_events_answer_says_whether_to_send_it_again() {
    let w = world(app(), &[]).await;
    let (kind, name) = ("mqtt.message", "mqtt.events");
    assert_eq!(w.event(name, kind, message("LEB-1")).await.0, 204);
    assert_eq!(w.floor.kv.lock().unwrap()["gw-1"], b"LEB-1");
    // Both handlers on the filter have their own.
    assert_eq!(
        w.event("mqtt.events-2", kind, message("LEB-2")).await.0,
        204
    );
    let cron = json!({ "name": "x", "scheduled_at": "2026-12-24T03:15:00Z" });
    assert_eq!(w.event("prune.prune", "cron", cron.clone()).await.0, 204);
    assert_eq!(w.event("every.sweep.sweep", "cron", cron).await.0, 204);
    assert_eq!(w.floor.kv.lock().unwrap()["tick"], b"1");

    // Never again: it isn't what the handler takes, or the handler says it's wrong.
    let odd = json!({ "topic": "gate/gw-1/events", "text": "hello" });
    let (status, r) = w.event(name, kind, odd).await;
    assert_eq!(
        (status, &r["error"]["code"]),
        (400, &json!("bad_request")),
        "{r}"
    );
    assert_eq!(w.event(name, kind, message("wrong")).await.0, 400);
    // Again: it may work then, as a linked backend's job is tried again.
    for plate in ["gone", "panic"] {
        assert_eq!(w.event(name, kind, message(plate)).await.0, 500, "{plate}");
    }
    let busy = json!({ "error": { "code": "too_many", "message": "slow down" } });
    *w.floor.refuse.lock().unwrap() = Some((429, busy));
    let (status, r) = w.event(name, kind, message("LEB-3")).await;
    assert_eq!(status, 500, "{r}");

    let calls = w.floor.calls.lock().unwrap().len();
    let body = message("LEB-4").to_string();
    let (status, r) = w.signed(name, kind, "t=1,v1=00", body).await;
    assert_eq!(
        (status, &r["error"]["code"]),
        (401, &json!("bad_signature"))
    );
    let (status, r) = w.event("mqtt.nobody", kind, message("LEB-5")).await;
    assert_eq!((status, &r["error"]["code"]), (404, &json!("no_handler")));
    assert_eq!(w.floor.calls.lock().unwrap().len(), calls);
}

#[tokio::test]
async fn callers_are_checked_without_asking_floor() {
    let (k1, k2) = (Key::new(1, "k1"), Key::new(2, "k2"));
    let w = world(app(), &[&k1]).await;
    let ok = k1.token(json!({}));
    let (status, me) = w.get("/api/me", Some(&ok)).await;
    assert_eq!(status, 200, "{me}");
    assert_eq!(
        me,
        json!({ "sub": "u1", "kind": "user", "org": "acme", "org_id": "o1" })
    );
    assert_eq!(w.get("/api/visits/1", Some(&ok)).await.0, 200);
    let clerk = k1.token(json!({ "roles": ["clerk"] }));
    assert_eq!(w.get("/api/visits/1", Some(&clerk)).await.0, 403);
    assert_eq!(w.get("/api/me", None).await.0, 401);

    let forged = {
        let (head, sig) = ok.rsplit_once('.').unwrap();
        let (h, _) = head.split_once('.').unwrap();
        let admin = json!({
            "iss": ISSUER, "sub": "u1", "project": "gate", "token_use": "access",
            "exp": now() + 600, "roles": ["admin"],
        });
        format!("{h}.{}.{sig}", URL_SAFE_NO_PAD.encode(admin.to_string()))
    };
    let unsigned = {
        let b64 = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
        let (_, rest) = ok.split_once('.').unwrap();
        format!("{}.{rest}", b64(json!({ "alg": "none", "kid": "k1" })))
    };
    for (what, t) in [
        ("another project's", k1.token(json!({ "project": "other" }))),
        (
            "another issuer's",
            k1.token(json!({ "iss": "https://evil.test" })),
        ),
        ("ended", k1.token(json!({ "exp": now() - 31 }))),
        (
            "for refreshing",
            k1.token(json!({ "token_use": "refresh" })),
        ),
        ("changed", forged),
        ("unsigned", unsigned),
        (
            "by another key of the same name",
            Key::new(9, "k1").token(json!({})),
        ),
        ("no token", "x".into()),
    ] {
        assert_eq!(w.get("/api/me", Some(&t)).await.0, 401, "{what}");
        // A public route takes it as nobody's.
        let (status, r) = w.get("/api/open", Some(&t)).await;
        assert_eq!((status, r), (200, json!({ "signed_in": false })), "{what}");
    }
    assert!(w.floor.calls.lock().unwrap().is_empty());
    assert_eq!(*w.floor.jwks_reads.lock().unwrap(), 0);

    // The keys were rotated: it reads them once, and not for every bad token.
    *w.floor.jwks.lock().unwrap() = json!({ "keys": [k1.jwk(), k2.jwk()] });
    let next = k2.token(json!({}));
    let (a, b) = tokio::join!(w.get("/api/me", Some(&next)), w.get("/api/me", Some(&next)));
    assert_eq!((a.0, b.0), (200, 200));
    let nobody = Key::new(3, "k3");
    for n in 0..5 {
        let t = nobody.token(json!({ "n": n }));
        assert_eq!(w.get("/api/me", Some(&t)).await.0, 401);
    }
    assert_eq!(*w.floor.jwks_reads.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_devices_organization_is_what_floor_says() {
    let k = Key::new(1, "k1");
    let w = world(app(), &[&k]).await;
    let token = |id: &str| {
        k.token(json!({ "token_use": "device", "sub": format!("device:{id}"), "hardware_id": id }))
    };
    // Not the token's: `acme` is what it was in when it signed in.
    let (status, me) = w.get("/api/device", Some(&token("gw-1"))).await;
    assert_eq!(status, 200, "{me}");
    assert_eq!((&me["org"], &me["org_id"]), (&json!("seven"), &json!("o7")));
    let (status, me) = w.get("/api/device", Some(&token("gw-2"))).await;
    assert_eq!((status, &me["org"]), (200, &Value::Null));
    assert_eq!(w.get("/api/device", Some(&k.token(json!({})))).await.0, 403);
    assert_eq!(w.get("/api/me", Some(&token("gw-1"))).await.0, 403);
    assert_eq!(
        w.floor.calls.lock().unwrap().len(),
        2,
        "asked once a minute"
    );

    // Floor doesn't answer: that isn't the token's fault, and it isn't "in no organization".
    let e = json!({ "error": { "code": "internal", "message": "internal error" } });
    *w.floor.refuse.lock().unwrap() = Some((500, e));
    assert_eq!(w.get("/api/device", Some(&token("gw-3"))).await.0, 502);
}

#[tokio::test]
async fn stopping_finishes_what_it_has() {
    let w = world(app(), &[]).await;
    let (answer, ()) = tokio::join!(w.get("/api/slow", None), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        w.stop.send(true).unwrap();
    });
    assert_eq!(answer, (200, json!("done")));
    assert_eq!(w.floor.kv.lock().unwrap()["slow"], b"done");
    let served = tokio::time::timeout(Duration::from_secs(2), w.served).await;
    served.expect("it stops").unwrap().unwrap();
}

#[test]
fn the_manifest_says_what_the_app_is() {
    let m = manifest(&app(), "dist/gate").unwrap();
    assert_eq!(
        (&m["protocol"], &m["runtime"]),
        (&json!(1), &json!("native"))
    );
    assert_eq!(m["entry"], "dist/gate");
    assert_eq!(
        m["routes"][4],
        json!({
            "method": "GET", "path": "/api/visits/{id}", "access": { "can": "visits:read" },
            "body_bytes": 1_048_576, "timeout_ms": 60_000,
        })
    );
    assert_eq!(
        m["events"],
        json!([
            { "name": "mqtt.events", "mqtt": "+/events" },
            { "name": "mqtt.events-2", "mqtt": "+/events" },
            { "name": "prune.prune", "cron": "15 3 * * *", "timezone": "Asia/Karachi" },
            { "name": "every.sweep.sweep", "cron": "*/5 * * * *", "timezone": "UTC" },
        ])
    );
    assert_eq!(
        m["permissions"]["visits:read"],
        json!({ "roles": ["admin", "guard"], "org_roles": ["visitor"] })
    );
}

#[test]
fn what_needs_a_process_that_stays_is_refused_with_why() {
    async fn live(_cx: Cx, _s: Socket) -> Result<()> {
        Ok(())
    }
    async fn watch(_cx: Cx, _s: crate::Stop) -> Result<()> {
        Ok(())
    }
    let refused = |change: fn(&mut App)| {
        let mut a = app();
        change(&mut a);
        manifest(&a, "dist/gate").unwrap_err()
    };
    let says = refused(|a| a.ws("/api/live", Auth::SignedIn, live));
    assert!(says.contains("#[ws] /api/live"), "{says}");
    let says = refused(|a| a.background("watch", watch));
    assert!(says.contains("#[background] \"watch\""), "{says}");
    for ms in [30_000, 90_000, 7 * 60_000, 5 * 3_600_000] {
        let mut a = app();
        a.every("odd", ms, tick);
        let says = manifest(&a, "dist/gate").unwrap_err();
        assert!(says.contains("\"odd\""), "{ms}: {says}");
    }
}
