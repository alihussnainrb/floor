//! Push notifications against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs)
//! and a fake Expo push service.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::post;
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_notify::{EmailConfig, NotifyState, PushConfig, push};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

#[derive(Default)]
struct Expo {
    sent: Vec<Value>,
    auth: Vec<String>,
    /// ticket id → token, to answer receipts.
    tickets: Vec<(String, String)>,
    down: bool,
}

type Fake = Arc<Mutex<Expo>>;

async fn fake_expo() -> (String, Fake) {
    let state: Fake = Arc::default();
    let router = Router::new()
        .route(
            "/--/api/v2/push/send",
            post(|State(f): State<Fake>, h: HeaderMap, axum::Json(batch): axum::Json<Vec<Value>>| async move {
                let mut f = f.lock().unwrap();
                if f.down {
                    return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({ "errors": [{ "code": "INTERNAL", "message": "down for a moment" }] })));
                }
                f.auth.push(h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned());
                let mut data = Vec::new();
                for m in batch {
                    let to = m["to"].as_str().unwrap_or_default().to_owned();
                    f.sent.push(m);
                    if to.contains("gone") && !to.contains("late") {
                        data.push(json!({ "status": "error", "message": format!("\"{to}\" is not a registered push notification recipient"),
                                          "details": { "error": "DeviceNotRegistered" } }));
                    } else {
                        let id = format!("ticket-{}", f.tickets.len() + 1);
                        f.tickets.push((id.clone(), to));
                        data.push(json!({ "status": "ok", "id": id }));
                    }
                }
                (StatusCode::OK, axum::Json(json!({ "data": data })))
            }),
        )
        .route(
            "/--/api/v2/push/getReceipts",
            post(|State(f): State<Fake>, axum::Json(b): axum::Json<Value>| async move {
                let f = f.lock().unwrap();
                let mut data = serde_json::Map::new();
                for id in b["ids"].as_array().unwrap() {
                    let id = id.as_str().unwrap();
                    let Some((_, to)) = f.tickets.iter().find(|(t, _)| t == id) else { continue };
                    let r = if to.contains("late-gone") {
                        json!({ "status": "error", "message": "The device cannot receive push notifications anymore", "details": { "error": "DeviceNotRegistered" } })
                    } else {
                        json!({ "status": "ok" })
                    };
                    data.insert(id.to_owned(), r);
                }
                axum::Json(json!({ "data": data }))
            }),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, state)
}

fn app(db: PgPool, notify: NotifyState) -> Router {
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let project_api = floor_notify::http::project_router(notify.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest("/admin", floor_notify::http::admin_router(notify.clone()))
        .merge(floor_notify::http::operator_router(notify))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project_api);
    Router::new().nest("/v1", v1)
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn tokens_send_receipts_and_dead_devices(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let (url, expo) = fake_expo().await;
    let notify = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig::default(),
    )
    .unwrap()
    .with_push(PushConfig {
        expo_url: url,
        access_token: Some("expo-test".into()),
        receipt_after: Duration::ZERO,
    })
    .unwrap();
    let app = app(db.clone(), notify.clone());
    let register = |token: &'static str, user: &'static str, device: &'static str| {
        let app = app.clone();
        async move {
            call(
                &app,
                Method::PUT,
                "/v1/projects/sl/push/tokens",
                json!({ "token": token, "user": user, "platform": "android", "device": device }),
            )
            .await
        }
    };

    // The product's backend registers its app's devices, per person.
    let (status, t) = register("ExponentPushToken[crew42phone]", "42", "Pixel 8").await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["user"], "42");
    register("ExponentPushToken[crew42late-gone]", "42", "Old tablet").await;
    register("ExponentPushToken[crew7gone]", "7", "Galaxy A14").await;
    let (status, _) = register("not-an-expo-token", "42", "").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, list) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/push/tokens?user=42",
        json!({}),
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 2);

    // A person with no device can't be sent to.
    let (status, err) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "push", "to": "user:99", "text": "x" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no registered device"),
        "{err}"
    );

    // To all of a person's devices, with a title and data for the app.
    let (status, m42) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "push", "to": "user:42", "subject": "Fault at SL-GW-0217", "text": "Switch 3 is not responding",
                "data": { "screen": "fault", "device": "SL-GW-0217" } }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m42}");
    let (_, m7) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "push", "to": "user:7", "text": "Shift starts at 18:00" }),
    )
    .await;
    assert_eq!(push::run_due(&notify).await.unwrap(), 2);
    {
        let e = expo.lock().unwrap();
        assert_eq!(e.auth[0], "Bearer expo-test");
        let first = e
            .sent
            .iter()
            .find(|m| m["to"] == "ExponentPushToken[crew42phone]")
            .unwrap();
        assert_eq!(first["title"], "Fault at SL-GW-0217");
        assert_eq!(first["body"], "Switch 3 is not responding");
        assert_eq!(first["data"]["screen"], "fault");
    }
    let id42 = m42["id"].as_str().unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{id42}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "sent", "{d}");
    assert_eq!(d["events"][1]["note"], "sent to 2 devices");
    assert_eq!(d["data"]["device"], "SL-GW-0217");
    // Expo says user 7's app is gone: the message fails and the device is retired.
    let (_, d7) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m7["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d7["status"], "failed");
    assert!(
        d7["error"]
            .as_str()
            .unwrap()
            .starts_with("DeviceNotRegistered"),
        "{d7}"
    );
    let (_, t7) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/push/tokens?user=7",
        json!({}),
    )
    .await;
    assert!(!t7[0]["disabled_at"].is_null());

    // Receipts: delivered to Google for the phone; the old tablet turns out to be gone too.
    assert_eq!(push::check_receipts(&notify).await.unwrap(), 1);
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{id42}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "delivered", "{d}");
    let devices = d["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let phone = devices.iter().find(|x| x["device"] == "Pixel 8").unwrap();
    assert_eq!(phone["status"], "delivered");
    let tablet = devices
        .iter()
        .find(|x| x["device"] == "Old tablet")
        .unwrap();
    assert_eq!(tablet["status"], "failed");
    let (_, active) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/push/tokens?user=42",
        json!({}),
    )
    .await;
    assert_eq!(
        active
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["disabled_at"].is_null())
            .count(),
        1
    );

    // Registering a retired device again (the app came back) puts it back in use.
    register("ExponentPushToken[crew7gone]", "7", "").await;
    let (_, t7) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/push/tokens?user=7",
        json!({}),
    )
    .await;
    assert!(t7[0]["disabled_at"].is_null());
    assert_eq!(
        t7[0]["device"], "Galaxy A14",
        "an empty device name keeps the old one"
    );

    // Push templates: the subject is the title.
    let (status, t) = call(
        &app,
        Method::PUT,
        "/v1/projects/sl/templates/sl_shift_reminder",
        json!({ "channel": "push", "content": { "en": { "subject": "Shift reminder", "text": "Your shift at {{site}} starts at {{time}}." } },
                "variables": [ { "name": "site", "required": true }, { "name": "time", "required": true } ] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let (status, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "push", "to": "user:42", "template": "sl_shift_reminder", "vars": { "site": "Gulberg III", "time": "18:00" } }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(m["subject"], "Shift reminder");

    // Expo down: tried again later, not failed.
    expo.lock().unwrap().down = true;
    push::run_due(&notify).await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "queued", "{d}");
    assert_eq!(d["attempts"], 1);
    assert!(d["error"].as_str().unwrap().contains("503"), "{d}");

    // The product forgets a device when its person signs out.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/projects/sl/push/tokens/ExponentPushToken[crew42phone]",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
