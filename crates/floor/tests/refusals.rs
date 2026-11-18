//! Refusals a backend can tell apart: a device's token request, Floor's own answers (409, 404),
//! Floor being down, a WebSocket refused before its upgrade, and people disabled from the
//! backend. All on the fake Floor.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::testing::TestApp;
use floor::ws::Upgrade;
use floor::{App, Auth, Cx, DeviceRefusal, Error, Json, Method, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// A device's assertion shaped like a real one (header.claims.signature); the fake reads `iss`.
fn assertion(hw: &str) -> String {
    let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.{}",
        part(json!({ "alg": "ES256", "typ": "JWT" })),
        part(json!({ "iss": format!("test/{hw}"), "aud": "https://sac.test/api/devices/token" })),
        URL_SAFE_NO_PAD.encode([7u8; 64]),
    )
}

#[derive(Deserialize, floor::Type)]
struct Hw {
    hw: String,
    key: String,
}

/// The product's own device endpoints, passing through to Floor.
async fn claim(cx: Cx, Json(b): Json<Hw>) -> Result<Json<Value>> {
    let c = cx
        .claim_device(&json!({ "hardware_id": b.hw, "public_key": { "k": b.key } }))
        .await?;
    Ok(Json(json!({ "status": c.status })))
}

async fn token(cx: Cx, Json(b): Json<Hw>) -> Result<Json<Value>> {
    match cx
        .device_token(&json!({ "assertion": assertion(&b.hw) }), None)
        .await
    {
        Ok(t) => Ok(Json(json!({ "mqtt": t.mqtt_username }))),
        // Told apart without reading messages; `?` would answer with the same status.
        Err(Error::Device(DeviceRefusal::Pending)) => Ok(Json(json!({ "refused": "pending" }))),
        Err(e) => Err(e),
    }
}

async fn approve(cx: Cx, Json(b): Json<Hw>) -> Result<Json<Value>> {
    let d = cx.approve_device(&b.hw, None).await?;
    Ok(Json(json!({ "status": d.status })))
}

#[derive(Deserialize)]
struct Lanes {
    lanes: Vec<i64>,
}

/// Refuses before upgrading when the query asks for a lane the caller can't watch.
async fn live(cx: Cx, up: Upgrade) -> Result<()> {
    let q: Lanes = up.query()?;
    if q.lanes.contains(&9) && !cx.can("lanes:all") {
        return Err(Error::forbidden("lane 9 isn't yours"));
    }
    let mut socket = up.accept().await?;
    socket.send_json(&json!({ "lanes": q.lanes })).await?;
    while socket.recv().await.is_some() {}
    Ok(())
}

#[derive(Deserialize, floor::Type)]
struct Who {
    email: String,
    active: bool,
}

async fn status(cx: Cx, Json(w): Json<Who>) -> Result<Json<Value>> {
    let p = if w.active {
        cx.enable_person(&w.email).await?
    } else {
        cx.disable_person(&w.email).await?
    };
    Ok(Json(json!({ "status": p.status })))
}

async fn invite(cx: Cx) -> Result<Json<Value>> {
    cx.grant(floor::Access::new("imran@example.com", "guard").name("Imran"))
        .await?;
    Ok(Json(json!({})))
}

fn app() -> App {
    let mut app = App::new("refusals", "0.1.0");
    app.route(Method::POST, "/api/devices/claim", Auth::Public, claim);
    app.route(Method::POST, "/api/devices/token", Auth::Public, token);
    app.route(Method::POST, "/api/devices/approve", Auth::Public, approve);
    app.route(Method::POST, "/api/people/status", Auth::Public, status);
    app.route(Method::POST, "/api/people/invite", Auth::Public, invite);
    app.ws("/api/live", Auth::SignedIn, live);
    app.permissions(floor::Permissions::new(&[("lanes:all", &["admin"])]));
    app
}

#[tokio::test]
async fn devices_people_sockets_and_floor_down() {
    let t = TestApp::start(app()).await;
    let post = |path: &'static str, body: Value| {
        let t = &t;
        async move { t.post(path, None, body).await }
    };

    // A new device waits for approval; its token request says so, typed.
    let r = post("/api/devices/claim", json!({ "hw": "nano-1", "key": "a" })).await;
    assert_eq!(r.json::<Value>(), json!({ "status": "pending" }));
    let r = post("/api/devices/token", json!({ "hw": "nano-1", "key": "a" })).await;
    assert_eq!(r.json::<Value>(), json!({ "refused": "pending" }));
    // Approved, a real-looking assertion gets a token.
    post(
        "/api/devices/approve",
        json!({ "hw": "nano-1", "key": "a" }),
    )
    .await;
    let r = post("/api/devices/token", json!({ "hw": "nano-1", "key": "a" })).await;
    assert_eq!(r.json::<Value>(), json!({ "mqtt": "test:nano-1" }));
    // Approving it again is Floor's 409, not a 502.
    let r = post(
        "/api/devices/approve",
        json!({ "hw": "nano-1", "key": "a" }),
    )
    .await;
    assert_eq!(r.status, 409, "{}", r.text());
    // Revoked: 403 through `?`. Another key while it's active is a conflict; once revoked, a
    // claim with a new key starts it over.
    let r = post("/api/devices/claim", json!({ "hw": "nano-1", "key": "b" })).await;
    assert_eq!(r.status, 409);
    t.revoke_device("nano-1");
    let r = post("/api/devices/token", json!({ "hw": "nano-1", "key": "a" })).await;
    assert_eq!(r.status, 403);
    assert!(r.text().contains("revoked"));
    let r = post("/api/devices/claim", json!({ "hw": "nano-1", "key": "b" })).await;
    assert_eq!(r.json::<Value>(), json!({ "status": "pending" }));
    // A device Floor doesn't know: 401.
    let r = post("/api/devices/token", json!({ "hw": "ghost", "key": "a" })).await;
    assert_eq!(r.status, 401);
    // An unknown device to approve: 404.
    let r = post("/api/devices/approve", json!({ "hw": "ghost", "key": "a" })).await;
    assert_eq!(r.status, 404);

    // A socket refused before its upgrade answers 403; an allowed one opens.
    let guard = t.sign_in(&["guard"]);
    let refused = t
        .ws("/api/live?lanes=1&lanes=9", Some(&guard))
        .await
        .err()
        .expect("refused");
    assert_eq!(refused.status, 403);
    assert!(refused.text().contains("lane 9"));
    let bad = t
        .ws("/api/live?lanes=x", Some(&guard))
        .await
        .err()
        .expect("a 400");
    assert_eq!(bad.status, 400);
    let mut s = t
        .ws("/api/live?lanes=1&lanes=2", Some(&guard))
        .await
        .unwrap();
    assert_eq!(s.recv_json().await.unwrap(), json!({ "lanes": [1, 2] }));
    s.close().await;
    let admin = t.sign_in(&["admin"]);
    let mut s = t.ws("/api/live?lanes=9", Some(&admin)).await.unwrap();
    assert_eq!(s.recv_json().await.unwrap(), json!({ "lanes": [9] }));
    s.close().await;

    // People: disabled and enabled from the backend.
    post("/api/people/invite", json!({})).await;
    let r = post(
        "/api/people/status",
        json!({ "email": "imran@example.com", "active": true }),
    )
    .await;
    assert_eq!(r.status, 409, "an invited person activates with their link");
    t.set_person_status("imran@example.com", "active");
    let r = post(
        "/api/people/status",
        json!({ "email": "imran@example.com", "active": false }),
    )
    .await;
    assert_eq!(r.json::<Value>(), json!({ "status": "disabled" }));
    let r = post(
        "/api/people/status",
        json!({ "email": "imran@example.com", "active": true }),
    )
    .await;
    assert_eq!(r.json::<Value>(), json!({ "status": "active" }));
    let r = post(
        "/api/people/status",
        json!({ "email": "nobody@example.com", "active": false }),
    )
    .await;
    assert_eq!(r.status, 404);

    // Floor down: every call is a 502, and it comes back.
    t.floor_unreachable(true);
    let r = post("/api/devices/token", json!({ "hw": "nano-1", "key": "a" })).await;
    assert_eq!(r.status, 502);
    t.floor_unreachable(false);
    let r = post(
        "/api/devices/approve",
        json!({ "hw": "nano-1", "key": "b" }),
    )
    .await;
    assert_eq!(r.json::<Value>(), json!({ "status": "active" }));
    t.close().await;
}
