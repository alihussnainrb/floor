//! WhatsApp numbers (a project's `openwa` providers), messages and the files that come in with
//! them, against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs) and a fake OpenWA
//! that keeps sessions and media in memory and records sends.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use base64::Engine;
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_notify::{EmailConfig, MediaLimits, NotifyState, WhatsappConfig, media, whatsapp};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const OPENWA_KEY: &str = "fake-openwa-key";
const SECRET: &str = "openwa-webhook-secret-for-tests";
const PROVIDERS: &str = "/v1/projects/sl/messaging/providers";

#[derive(Default)]
struct FakeState {
    sessions: HashMap<String, Value>,
    sent: Vec<(String, String, String)>,
    webhooks: Vec<Value>,
    pairing: Vec<String>,
    not_on_whatsapp: Vec<String>,
    /// Stored media by message id: (content type, bytes).
    media: HashMap<String, (String, Vec<u8>)>,
    /// Media downloads asked for, as (session, chat, message).
    downloads: Vec<(String, String, String)>,
}

type Fake = Arc<Mutex<FakeState>>;

fn authed(h: &HeaderMap) -> bool {
    h.get("x-api-key").and_then(|v| v.to_str().ok()) == Some(OPENWA_KEY)
}

fn deny() -> (StatusCode, axum::Json<Value>) {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(json!({ "statusCode": 401, "message": "bad key" })),
    )
}

async fn fake_openwa() -> (String, Fake) {
    let state: Fake = Arc::default();
    type R = (StatusCode, axum::Json<Value>);
    let router = Router::new()
        .route(
            "/api/sessions",
            post(|State(f): State<Fake>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                if !authed(&h) {
                    return deny();
                }
                let mut f = f.lock().unwrap();
                let id = format!("sess-{}", f.sessions.len() + 1);
                let s = json!({ "id": id, "name": b["name"], "status": "created" });
                f.sessions.insert(id, s.clone());
                (StatusCode::CREATED, axum::Json(s))
            }),
        )
        .route(
            "/api/sessions/{id}",
            get(|State(f): State<Fake>, Path(id): Path<String>| async move {
                match f.lock().unwrap().sessions.get(&id) {
                    Some(s) => (StatusCode::OK, axum::Json(s.clone())),
                    None => (StatusCode::NOT_FOUND, axum::Json(json!({ "message": "no session" }))),
                }
            })
            .delete(|State(f): State<Fake>, Path(id): Path<String>| async move {
                f.lock().unwrap().sessions.remove(&id);
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/api/sessions/{id}/start",
            post(|State(f): State<Fake>, Path(id): Path<String>| async move {
                let mut f = f.lock().unwrap();
                let s = f.sessions.get_mut(&id).unwrap();
                if s["status"] != "ready" {
                    s["status"] = json!("qr_ready");
                }
                (StatusCode::OK, axum::Json(s.clone()))
            }),
        )
        .route(
            "/api/sessions/{id}/qr",
            get(|State(f): State<Fake>, Path(id): Path<String>| async move {
                let f = f.lock().unwrap();
                if f.sessions[&id]["status"] == "qr_ready" {
                    (StatusCode::OK, axum::Json(json!({ "qrCode": "data:image/png;base64,iVBORw0KGgo=", "status": "qr_ready" })))
                } else {
                    (StatusCode::BAD_REQUEST, axum::Json(json!({ "message": "QR not ready" })))
                }
            }),
        )
        .route(
            "/api/sessions/{id}/pairing-code",
            post(|State(f): State<Fake>, axum::Json(b): axum::Json<Value>| async move {
                f.lock().unwrap().pairing.push(b["phoneNumber"].as_str().unwrap_or_default().to_owned());
                (StatusCode::CREATED, axum::Json(json!({ "pairingCode": "K7QF29XM", "status": "qr_ready" })))
            }),
        )
        .route(
            "/api/sessions/{id}/logout",
            post(|State(f): State<Fake>, Path(id): Path<String>| async move {
                let mut f = f.lock().unwrap();
                let s = f.sessions.get_mut(&id).unwrap();
                s["status"] = json!("disconnected");
                s["phone"] = Value::Null;
                (StatusCode::OK, axum::Json(s.clone()))
            }),
        )
        .route(
            "/api/sessions/{id}/contacts/check/{number}",
            get(|State(f): State<Fake>, Path((_, n)): Path<(String, String)>| async move {
                let exists = !f.lock().unwrap().not_on_whatsapp.contains(&n);
                axum::Json(json!({ "number": n, "exists": exists, "whatsappId": format!("{n}@c.us") }))
            }),
        )
        .route(
            "/api/sessions/{id}/contacts/{contact}/phone",
            get(|Path((_, contact)): Path<(String, String)>| async move {
                let phone = (contact == "60322899562543@lid").then_some("923001234567");
                axum::Json(json!({ "contactId": contact, "phone": phone }))
            }),
        )
        .route(
            "/api/sessions/{id}/messages/send-text",
            post(|State(f): State<Fake>, Path(id): Path<String>, axum::Json(b): axum::Json<Value>| async move {
                let mut f = f.lock().unwrap();
                if f.sessions[&id]["status"] != "ready" {
                    let r: R = (StatusCode::CONFLICT, axum::Json(json!({ "message": "session not ready" })));
                    return r;
                }
                let chat = b["chatId"].as_str().unwrap_or_default().to_owned();
                f.sent.push((id, chat.clone(), b["text"].as_str().unwrap_or_default().to_owned()));
                let n = f.sent.len();
                (StatusCode::CREATED, axum::Json(json!({ "messageId": format!("true_{chat}_M{n}"), "timestamp": 1 })))
            }),
        )
        .route(
            "/api/sessions/{id}/messages/{chat}/{message}/media",
            get(|State(f): State<Fake>, h: HeaderMap, Path((id, chat, message)): Path<(String, String, String)>| async move {
                if !authed(&h) {
                    return deny().into_response();
                }
                let mut f = f.lock().unwrap();
                f.downloads.push((id, chat, message.clone()));
                match f.media.get(&message) {
                    Some((kind, bytes)) => ([(header::CONTENT_TYPE, kind.clone())], bytes.clone()).into_response(),
                    None => (StatusCode::NOT_FOUND, axum::Json(json!({ "message": "no media stored" }))).into_response(),
                }
            }),
        )
        .route(
            "/api/sessions/{id}/webhooks",
            get(|State(f): State<Fake>, Path(id): Path<String>| async move {
                let f = f.lock().unwrap();
                axum::Json(Value::Array(f.webhooks.iter().filter(|w| w["sessionId"] == id.as_str()).cloned().collect()))
            })
            .post(|State(f): State<Fake>, Path(id): Path<String>, axum::Json(mut b): axum::Json<Value>| async move {
                b["sessionId"] = json!(id);
                f.lock().unwrap().webhooks.push(b.clone());
                (StatusCode::CREATED, axum::Json(b))
            }),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, state)
}

fn set_session(f: &Fake, id: &str, status: &str, phone: Option<&str>) {
    let mut f = f.lock().unwrap();
    let s = f.sessions.get_mut(id).unwrap();
    s["status"] = json!(status);
    s["phone"] = phone.map_or(Value::Null, |p| json!(p));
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
        .merge(floor_notify::http::operator_router(notify.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project_api)
        .merge(floor_notify::http::public_router(notify));
    Router::new().nest("/v1", v1)
}

async fn raw(app: &Router, method: Method, uri: &str, body: Value) -> axum::response::Response {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    app.clone().oneshot(req).await.unwrap()
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let res = raw(app, method, uri, body).await;
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// What OpenWA posts to floord, signed.
async fn openwa_event(
    app: &Router,
    event: &str,
    session: &str,
    data: Value,
    secret: &str,
) -> StatusCode {
    let body = json!({ "event": event, "timestamp": "2026-12-14T10:00:00Z", "sessionId": session,
                       "idempotencyKey": Uuid::now_v7(), "deliveryId": Uuid::now_v7(), "data": data })
    .to_string();
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/whatsapp/openwa-events")
        .header("content-type", "application/json")
        .header(
            "x-openwa-signature",
            format!("sha256={}", hex::encode(mac.finalize().into_bytes())),
        )
        .body(Body::from(body))
        .unwrap();
    app.clone().oneshot(req).await.unwrap().status()
}

async fn setup(db: &PgPool) -> (Router, NotifyState, Fake) {
    setup_with(db, MediaLimits::default()).await
}

async fn setup_with(db: &PgPool, limits: MediaLimits) -> (Router, NotifyState, Fake) {
    for (slug, name) in [("sl", "Street Lights"), ("stc", "Smart Traffic")] {
        floor_core::projects::create(
            db,
            CreateProject {
                slug: slug.into(),
                name: name.into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
    }
    let (url, fake) = fake_openwa().await;
    let hooks =
        floor_webhooks::WebhooksState::new(db.clone(), SecretBox::from_base64(KEY).unwrap())
            .unwrap()
            .allowing_private_endpoints()
            .unwrap();
    floor_webhooks::endpoints::create(
        &hooks,
        "sl",
        floor::api::CreateWebhook {
            url: "http://127.0.0.1:9/hooks".into(),
            description: String::new(),
            events: vec!["message.*".into()],
        },
        "test",
    )
    .await
    .unwrap();
    let notify = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig::default(),
    )
    .unwrap()
    .with_whatsapp(WhatsappConfig {
        openwa_url: url,
        api_key: OPENWA_KEY.into(),
        webhook_secret: SECRET.into(),
        callback_url: "http://floord.test/v1/whatsapp/openwa-events".into(),
    })
    .unwrap()
    .with_media_limits(limits)
    .with_webhooks(hooks);
    (app(db.clone(), notify.clone()), notify, fake)
}

/// Add a WhatsApp number for `sl` and link it as `phone`; returns (provider id, OpenWA session).
async fn linked(
    app: &Router,
    notify: &NotifyState,
    fake: &Fake,
    name: &str,
    role: &str,
    phone: &str,
) -> (String, String) {
    let (status, p) = call(
        app,
        Method::POST,
        PROVIDERS,
        json!({ "kind": "openwa", "name": name, "role": role }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let id = p["id"].as_str().unwrap().to_owned();
    let session = p["settings"]["session"].as_str().unwrap().to_owned();
    set_session(fake, &session, "ready", Some(phone));
    whatsapp::reconcile_one(notify, id.parse().unwrap())
        .await
        .unwrap();
    (id, session)
}

fn number(id: &str) -> String {
    format!("{PROVIDERS}/{id}/whatsapp")
}

/// The `kind` events stored for products, once `want` of them are there.
async fn events(db: &PgPool, kind: &str, want: usize) -> Vec<Value> {
    // Webhook events are queued from spawned tasks; give them a moment.
    for _ in 0..50 {
        let rows: Vec<Value> = sqlx::query_scalar(
            "SELECT data FROM webhooks.events WHERE type = $1 ORDER BY created_at",
        )
        .bind(kind)
        .fetch_all(db)
        .await
        .unwrap();
        if rows.len() >= want {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("fewer than {want} {kind} events")
}

async fn media_rows(db: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notify.media")
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn link_warm_up_send_and_receive(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;

    // Adding a number makes an OpenWA session, starts it and registers Floor's webhook.
    let (status, p) = call(
        &app,
        Method::POST,
        PROVIDERS,
        json!({ "kind": "openwa", "name": "SL fault alerts",
                "settings": { "purpose": "Fault alerts and crew replies" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(p["channel"], "whatsapp");
    assert_eq!(p["role"], "main");
    assert_eq!(p["whatsapp"]["status"], "pending_link", "{p}");
    let id = p["id"].as_str().unwrap().to_owned();
    let session = p["settings"]["session"].as_str().unwrap().to_owned();
    {
        let f = fake.lock().unwrap();
        assert_eq!(f.webhooks.len(), 1);
        assert_eq!(
            f.webhooks[0]["url"],
            "http://floord.test/v1/whatsapp/openwa-events"
        );
        assert_eq!(f.webhooks[0]["secret"], SECRET);
        assert!(
            f.webhooks[0]["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e == "message.received")
        );
    }
    let (_, link) = call(
        &app,
        Method::GET,
        &format!("{}/link", number(&id)),
        json!({}),
    )
    .await;
    assert_eq!(link["status"], "pending_link");
    assert!(
        link["qr"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let (status, code) = call(
        &app,
        Method::POST,
        &format!("{}/pairing-code", number(&id)),
        json!({ "phone": "0345 5550977" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{code}");
    assert_eq!(code["code"], "K7QF29XM");
    assert_eq!(
        fake.lock().unwrap().pairing,
        vec!["923455550977"],
        "local numbers get Pakistan's code"
    );

    // The phone links: OpenWA says ready, Floor follows (on its 15 s round or a session event).
    set_session(&fake, &session, "ready", Some("923455550977"));
    assert_eq!(
        openwa_event(
            &app,
            "session.status",
            &session,
            json!({ "status": "ready" }),
            SECRET
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let (_, n) = call(&app, Method::GET, &number(&id), json!({})).await;
    assert_eq!(n["status"], "connected", "{n}");
    assert_eq!(n["phone"], "+923455550977");
    assert_eq!(n["cap_today"], 20);
    // The provider is now usable, and lists its number.
    let (_, p) = call(&app, Method::GET, &format!("{PROVIDERS}/{id}"), json!({})).await;
    assert_eq!(p["whatsapp"]["phone"], "+923455550977", "{p}");

    // Warm-up from now, sending around the clock for the test.
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/warmup", number(&id)),
        json!({ "start": "now", "quiet_hours": false }),
    )
    .await;
    assert_eq!(n["status"], "warming", "{n}");
    assert_eq!(n["warmup_day"], 1);

    // Products send by template (variables "1", "2", … as SAC's are) or text, with
    // idempotency keys; Floor picks the number when it goes out.
    let (status, t) = call(
        &app,
        Method::PUT,
        "/v1/projects/sl/templates/sl_fault_alert",
        json!({ "channel": "whatsapp", "content": { "en": { "text": "Switch {{2}} at {{1}} is not responding." } },
                "variables": [ { "name": "1", "required": true }, { "name": "2", "required": true } ] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let alert = json!({ "channel": "whatsapp", "to": "+92 300 1234567", "template": "sl_fault_alert",
                        "vars": { "1": "SL-GW-0217", "2": 3 }, "idempotency_key": "alert-0217-3" });
    let (status, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        alert.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(m["to"], "+923001234567");
    let (_, again) = call(&app, Method::POST, "/v1/projects/sl/messages", alert).await;
    assert_eq!(again["id"], m["id"], "the same key is the same message");
    assert_eq!(whatsapp::run_due(&notify).await.unwrap(), 1);
    let mid = m["id"].as_str().unwrap().to_owned();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{mid}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "sent", "{d}");
    assert_eq!(d["from"], "+923455550977");
    assert_eq!(d["provider"], "SL fault alerts");
    assert_eq!(
        fake.lock().unwrap().sent,
        vec![(
            session.clone(),
            "923001234567@c.us".to_owned(),
            "Switch 3 at SL-GW-0217 is not responding.".to_owned()
        )]
    );

    // The next message waits for the number's pacing gap.
    let (_, m2) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "whatsapp", "to": "923001234567", "text": "Second" }),
    )
    .await;
    whatsapp::run_due(&notify).await.unwrap();
    let (_, d2) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{}", m2["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d2["status"], "queued");
    assert_eq!(d2["error"], "pacing on SL fault alerts");

    // Acks move the message forward (never back); a bad signature is refused.
    let wa_id = "true_923001234567@c.us_M1";
    assert_eq!(
        openwa_event(
            &app,
            "message.ack",
            &session,
            json!({ "messageId": wa_id, "status": "read", "ack": 3 }),
            "wrong-secret-wrong-secret"
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        openwa_event(
            &app,
            "message.ack",
            &session,
            json!({ "messageId": wa_id, "status": "read", "ack": 3 }),
            SECRET
        )
        .await,
        StatusCode::NO_CONTENT
    );
    openwa_event(
        &app,
        "message.ack",
        &session,
        json!({ "messageId": wa_id, "status": "delivered", "ack": 2 }),
        SECRET,
    )
    .await;
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{mid}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "read");
    let mut statuses: Vec<String> = events(&db, "message.status", 2)
        .await
        .iter()
        .map(|e| e["status"].as_str().unwrap().to_owned())
        .collect();
    // Queued from separate tasks, so under load they can land in either order.
    statuses.sort();
    assert_eq!(statuses, vec!["read", "sent"]);

    // A reply comes in once, however often OpenWA delivers it, and reaches the product.
    let reply = json!({ "id": "false_923001234567@c.us_IN1", "from": "923001234567@c.us", "to": "923455550977@c.us",
                        "body": "OK, crew on the way", "type": "chat", "fromMe": false, "isGroup": false,
                        "contact": { "pushName": "Imran (crew)" } });
    openwa_event(&app, "message.received", &session, reply.clone(), SECRET).await;
    openwa_event(&app, "message.received", &session, reply, SECRET).await;
    openwa_event(
        &app,
        "message.received",
        &session,
        json!({ "id": "x", "from": "120363@g.us", "body": "group chatter", "isGroup": true }),
        SECRET,
    )
    .await;
    // WhatsApp's private ids: OpenWA knows this one's number; an unknown one is kept as is.
    openwa_event(&app, "message.received", &session, json!({ "id": "IN2", "from": "60322899562543@lid", "body": "Test", "type": "text", "fromMe": false, "isGroup": false }), SECRET).await;
    openwa_event(&app, "message.received", &session, json!({ "id": "IN3", "from": "99999999999999@lid", "body": "Who am I", "type": "text", "fromMe": false, "isGroup": false }), SECRET).await;
    // WhatsApp's own notices (from 0@c.us) aren't replies.
    openwa_event(&app, "message.received", &session, json!({ "id": "IN4", "from": "0@c.us", "body": "Edit your sent messages", "type": "text", "fromMe": false, "isGroup": false }), SECRET).await;
    let (_, inbox) = call(&app, Method::GET, "/v1/messages?status=received", json!({})).await;
    // Newest first: the unknown id, the resolved one, then the crew's reply.
    assert_eq!(inbox.as_array().unwrap().len(), 3, "{inbox}");
    assert_eq!(inbox[0]["from"], "99999999999999@lid");
    assert_eq!(inbox[1]["from"], "+923001234567");
    assert_eq!(inbox[1]["preview"], "Test");
    assert_eq!(inbox[2]["from"], "+923001234567");
    assert_eq!(inbox[2]["from_name"], "Imran (crew)");
    assert_eq!(inbox[2]["direction"], "in");
    let received = events(&db, "message.received", 3).await;
    assert_eq!(received.len(), 3);
    assert_eq!(received[0]["text"], "OK, crew on the way");
    assert_eq!(received[0]["type"], "text", "OpenWA's chat is text");
    assert_eq!(received[0]["caption"], Value::Null);
    assert_eq!(received[0]["media"], Value::Null);
    assert_eq!(received[0]["number"]["label"], "SL fault alerts");
    assert_eq!(received[0]["number"]["id"], id);
    assert_eq!(received[1]["from"], "+923001234567");
    let (_, n) = call(&app, Method::GET, &number(&id), json!({})).await;
    assert_eq!(n["sent_today"], 1);
    assert_eq!(n["delivered_7d"], 1);
    assert_eq!(n["replies_7d"], 3);

    // Someone without WhatsApp fails at once.
    sqlx::query("UPDATE notify.wa_numbers SET next_send_at = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE notify.messages SET status = 'failed' WHERE id = $1")
        .bind(m2["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .execute(&db)
        .await
        .unwrap();
    fake.lock()
        .unwrap()
        .not_on_whatsapp
        .push("923009999999".into());
    let (_, m3) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "whatsapp", "to": "+923009999999", "text": "Hello" }),
    )
    .await;
    whatsapp::run_due(&notify).await.unwrap();
    let (_, d3) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{}", m3["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d3["status"], "failed");
    assert_eq!(d3["error"], "this number isn't on WhatsApp");

    // A project with no number can't send WhatsApp.
    let (status, err) = call(
        &app,
        Method::POST,
        "/v1/projects/stc/messages",
        json!({ "channel": "whatsapp", "to": "+923001234567", "text": "x" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no WhatsApp number"),
        "{err}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn files_that_come_in_are_kept_for_the_project(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;
    let (id, session) = linked(&app, &notify, &fake, "SL bot", "main", "923455550977").await;

    // A guest list as a document, its bytes inline in the event and its caption in `body`
    // (where OpenWA puts it).
    let csv = b"name,cnic,phone\nAli,35202-1234567-1,03001234567\n".to_vec();
    let document = json!({
        "id": "false_923001234567@c.us_DOC1", "from": "923001234567@c.us", "chatId": "923001234567@c.us",
        "body": "Guests for Friday", "type": "document", "fromMe": false, "isGroup": false,
        "contact": { "pushName": "Host" },
        "media": { "mimetype": "text/csv", "filename": "guests.csv", "sizeBytes": csv.len(),
                   "data": base64::engine::general_purpose::STANDARD.encode(&csv) },
    });
    assert_eq!(
        openwa_event(&app, "message.received", &session, document, SECRET).await,
        StatusCode::NO_CONTENT
    );

    // A photo whose bytes OpenWA left out of the event (too big to inline): Floor downloads it.
    let photo = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6, 7, 8];
    fake.lock().unwrap().media.insert(
        "false_923001234567@c.us_IMG1".into(),
        ("image/jpeg".into(), photo.clone()),
    );
    let image = json!({
        "id": "false_923001234567@c.us_IMG1", "from": "923001234567@c.us", "chatId": "923001234567@c.us",
        "body": "", "type": "image", "fromMe": false, "isGroup": false,
        "media": { "mimetype": "image/jpeg", "omitted": true, "sizeBytes": photo.len() },
    });
    openwa_event(&app, "message.received", &session, image, SECRET).await;
    assert_eq!(
        fake.lock().unwrap().downloads,
        vec![(
            session.clone(),
            "923001234567@c.us".to_owned(),
            "false_923001234567@c.us_IMG1".to_owned()
        )],
        "only the left-out photo is downloaded"
    );

    // Products hear both, with the file's id, type, name and size; the caption is the text.
    let received = events(&db, "message.received", 2).await;
    let doc = &received[0];
    assert_eq!(doc["type"], "document");
    assert_eq!(doc["text"], "Guests for Friday");
    assert_eq!(doc["caption"], "Guests for Friday");
    assert_eq!(doc["from"], "+923001234567");
    assert_eq!(doc["number"]["id"], id);
    assert_eq!(doc["media"]["mimetype"], "text/csv");
    assert_eq!(doc["media"]["filename"], "guests.csv");
    assert_eq!(doc["media"]["size"], csv.len());
    assert_eq!(doc["media"].get("error"), None);
    let img = &received[1];
    assert_eq!(img["type"], "image");
    assert_eq!(
        img["text"], "",
        "no caption, no text (and never a placeholder)"
    );
    assert_eq!(img["caption"], Value::Null);
    assert_eq!(img["media"]["mimetype"], "image/jpeg");
    assert_eq!(img["media"]["filename"], Value::Null);
    assert_eq!(img["media"]["size"], photo.len());
    assert_eq!(media_rows(&db).await, 2);

    // The project downloads them by id: the bytes, privately.
    let doc_id = doc["media"]["id"].as_str().unwrap().to_owned();
    let res = raw(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{doc_id}"),
        json!({}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let h = res.headers();
    assert_eq!(h[header::CONTENT_TYPE], "text/csv");
    assert!(
        h[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=\"guests.csv\"")
    );
    assert_eq!(h[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), csv.as_slice());
    let img_id = img["media"]["id"].as_str().unwrap().to_owned();
    let res = raw(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{img_id}"),
        json!({}),
    )
    .await;
    assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), photo.as_slice());
    let (status, info) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{doc_id}/info"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["filename"], "guests.csv");
    assert_eq!(info["size"], csv.len());
    assert_eq!(info["message_id"], doc["id"]);
    // What a backend's `cx.media().info` reads (floor::services::MediaInfo).
    assert_eq!(info["id"], doc_id.as_str());
    assert_eq!(info["mimetype"], "text/csv");
    assert!(info["expires_at"].is_string(), "{info}");

    // Stored sealed: the database never holds the list in the clear.
    let stored: Vec<u8> = sqlx::query_scalar("SELECT bytes FROM notify.media WHERE id = $1")
        .bind(doc_id.parse::<Uuid>().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(
        !stored.windows(5).any(|w| w == b"35202"),
        "file bytes are sealed at rest"
    );

    // The message itself keeps the type, caption and file.
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{}", doc["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["text"], "Guests for Friday");
    assert_eq!(d["data"]["type"], "document");
    assert_eq!(d["data"]["media"]["id"], doc_id.as_str());

    // Another project can't have them, by API or through the module.
    for uri in [
        format!("/v1/projects/stc/messaging/media/{doc_id}"),
        format!("/v1/projects/stc/messaging/media/{doc_id}/info"),
    ] {
        let (status, err) = call(&app, Method::GET, &uri, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {err}");
    }
    assert!(
        media::get(&notify, "stc", doc_id.parse().unwrap())
            .await
            .is_err()
    );
    assert!(
        media::read(&notify, "stc", doc_id.parse().unwrap(), 0, 10)
            .await
            .is_err()
    );
    // A backend reads in chunks.
    assert_eq!(
        media::read(&notify, "sl", doc_id.parse().unwrap(), 5, 4)
            .await
            .unwrap(),
        csv[5..9].to_vec()
    );

    // Files go after their time.
    sqlx::query("UPDATE notify.media SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(doc_id.parse::<Uuid>().unwrap())
        .execute(&db)
        .await
        .unwrap();
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{doc_id}"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "expired files aren't served");
    assert_eq!(media::sweep(&notify).await.unwrap(), 1);
    assert_eq!(media_rows(&db).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn oversized_missing_and_other_media(db: PgPool) {
    let (app, notify, fake) = setup_with(
        &db,
        MediaLimits {
            max_bytes: 1024,
            keep_days: 1,
        },
    )
    .await;
    let (_, session) = linked(&app, &notify, &fake, "SL bot", "main", "923455550977").await;
    let msg = |id: &str, kind: &str, body: &str, media: Value| {
        json!({ "id": id, "from": "923001234567@c.us", "chatId": "923001234567@c.us", "body": body,
                "type": kind, "fromMe": false, "isGroup": false, "media": media })
    };

    // OpenWA says how big it is: over the cap, so not downloaded at all.
    openwa_event(&app, "message.received", &session,
        msg("BIG1", "document", "All guests", json!({ "mimetype": "application/pdf", "filename": "guests.pdf", "omitted": true, "sizeBytes": 50_000_000 })),
        SECRET).await;
    // OpenWA doesn't say: the download stops at the cap.
    fake.lock()
        .unwrap()
        .media
        .insert("BIG2".into(), ("image/png".into(), vec![7; 4096]));
    openwa_event(
        &app,
        "message.received",
        &session,
        msg(
            "BIG2",
            "image",
            "",
            json!({ "mimetype": "image/png", "omitted": true }),
        ),
        SECRET,
    )
    .await;
    // Inline, but over the cap.
    openwa_event(
        &app,
        "message.received",
        &session,
        msg(
            "BIG3",
            "document",
            "",
            json!({ "mimetype": "text/csv", "filename": "a.csv",
            "data": base64::engine::general_purpose::STANDARD.encode(vec![b'x'; 2048]) }),
        ),
        SECRET,
    )
    .await;
    // OpenWA no longer has it.
    openwa_event(
        &app,
        "message.received",
        &session,
        msg(
            "GONE",
            "document",
            "",
            json!({ "mimetype": "text/csv", "filename": "b.csv", "omitted": true }),
        ),
        SECRET,
    )
    .await;
    // A voice note: described, not kept; its type passes through.
    openwa_event(
        &app,
        "message.received",
        &session,
        msg(
            "VOICE",
            "voice",
            "",
            json!({ "mimetype": "audio/ogg; codecs=opus", "sizeBytes": 900 }),
        ),
        SECRET,
    )
    .await;
    // A document's caption in its own field.
    openwa_event(
        &app,
        "message.received",
        &session,
        msg(
            "SMALL",
            "documentMessage",
            "",
            json!({ "mimetype": "text/csv", "filename": "../../c.csv",
            "data": base64::engine::general_purpose::STANDARD.encode(b"a,b\n") }),
        )
        .as_object()
        .cloned()
        .map(|mut o| {
            o.insert("caption".into(), json!("Two guests"));
            Value::Object(o)
        })
        .unwrap(),
        SECRET,
    )
    .await;

    let received = events(&db, "message.received", 6).await;
    let by_id = |n: usize| &received[n];
    assert_eq!(by_id(0)["media"]["error"], "too_large");
    assert_eq!(by_id(0)["media"]["id"], Value::Null);
    assert_eq!(by_id(0)["media"]["filename"], "guests.pdf");
    assert_eq!(by_id(0)["text"], "All guests");
    assert_eq!(by_id(1)["media"]["error"], "too_large");
    assert_eq!(by_id(1)["type"], "image");
    assert_eq!(by_id(2)["media"]["error"], "too_large");
    assert_eq!(by_id(3)["media"]["error"], "unavailable");
    assert_eq!(by_id(4)["type"], "voice");
    assert_eq!(by_id(4)["text"], "");
    assert_eq!(by_id(4)["media"]["error"], "not_kept");
    assert_eq!(by_id(4)["media"]["mimetype"], "audio/ogg");
    assert_eq!(by_id(5)["type"], "document");
    assert_eq!(by_id(5)["text"], "Two guests");
    assert_eq!(by_id(5)["caption"], "Two guests");
    assert_eq!(by_id(5)["media"]["filename"], "c.csv");
    assert_eq!(by_id(5)["media"]["size"], 4);
    assert_eq!(
        fake.lock().unwrap().downloads.len(),
        2,
        "the over-cap photo and the missing file; never the one OpenWA said was too big"
    );
    assert_eq!(media_rows(&db).await, 1, "only the small file is kept");
    let keeps: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now() + interval '23 hours' AND now() + interval '25 hours' FROM notify.media",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(keeps, "kept for media_keep_days");

    // An unknown or malformed id is just not found.
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{}", Uuid::now_v7()),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn caps_failover_reconnects_and_logouts(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;
    let (primary, p_session) =
        linked(&app, &notify, &fake, "SL primary", "main", "923455550977").await;
    let (backup, b_session) =
        linked(&app, &notify, &fake, "SL backup", "backup", "923215550471").await;
    for id in [&primary, &backup] {
        call(
            &app,
            Method::POST,
            &format!("{}/warmup", number(id)),
            json!({ "start": "now", "quiet_hours": false }),
        )
        .await;
    }
    // A full cap of 1 on the primary: its second send of the day spills to the backup.
    let (status, n) = call(
        &app,
        Method::PATCH,
        &number(&primary),
        json!({ "full_cap": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{n}");
    let send = |text: &'static str| {
        let app = app.clone();
        async move {
            call(
                &app,
                Method::POST,
                "/v1/projects/sl/messages",
                json!({ "channel": "whatsapp", "to": "+923001234567", "text": text }),
            )
            .await
            .1
        }
    };
    send("one").await;
    whatsapp::run_due(&notify).await.unwrap();
    send("two").await;
    whatsapp::run_due(&notify).await.unwrap();
    {
        let f = fake.lock().unwrap();
        assert_eq!(f.sent.len(), 2);
        assert_eq!(f.sent[0].0, p_session);
        assert_eq!(
            f.sent[1].0, b_session,
            "cap reached on the primary, so the backup sent"
        );
    }

    // The primary's phone drops: Floor reconnects, then gives up after 5 tries.
    call(
        &app,
        Method::PATCH,
        &number(&primary),
        json!({ "full_cap": 1000 }),
    )
    .await;
    set_session(&fake, &p_session, "disconnected", Some("923455550977"));
    whatsapp::reconcile_one(&notify, primary.parse().unwrap())
        .await
        .unwrap();
    let (_, n) = call(&app, Method::GET, &number(&primary), json!({})).await;
    assert_eq!(n["status"], "reconnecting", "{n}");
    assert_eq!(n["reconnect_attempts"], 1);
    for _ in 0..6 {
        set_session(&fake, &p_session, "disconnected", Some("923455550977"));
        whatsapp::reconcile_one(&notify, primary.parse().unwrap())
            .await
            .unwrap();
    }
    let (_, n) = call(&app, Method::GET, &number(&primary), json!({})).await;
    assert_eq!(n["status"], "disconnected", "{n}");
    // The provider's check says so.
    let (_, p) = call(
        &app,
        Method::GET,
        &format!("{PROVIDERS}/{primary}"),
        json!({}),
    )
    .await;
    assert_eq!(p["whatsapp"]["status"], "disconnected");
    // Meanwhile the backup carries the project's messages.
    sqlx::query("UPDATE notify.wa_numbers SET next_send_at = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    send("three").await;
    whatsapp::run_due(&notify).await.unwrap();
    assert_eq!(fake.lock().unwrap().sent[2].0, b_session);

    // Reconnecting by hand brings it back.
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/reconnect", number(&primary)),
        json!({}),
    )
    .await;
    assert_eq!(n["status"], "reconnecting");
    set_session(&fake, &p_session, "ready", Some("923455550977"));
    whatsapp::reconcile_one(&notify, primary.parse().unwrap())
        .await
        .unwrap();
    let (_, n) = call(&app, Method::GET, &number(&primary), json!({})).await;
    assert_eq!(n["status"], "warming");
    assert_eq!(n["reconnect_attempts"], 0);

    // WhatsApp unlinks the backup: it wants a new scan, which is a logout.
    set_session(&fake, &b_session, "qr_ready", None);
    whatsapp::reconcile_one(&notify, backup.parse().unwrap())
        .await
        .unwrap();
    let (_, n) = call(&app, Method::GET, &number(&backup), json!({})).await;
    assert_eq!(n["status"], "logged_out");
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/relink", number(&backup)),
        json!({}),
    )
    .await;
    assert_eq!(n["status"], "pending_link");

    // Pausing, skipping warm-up, and removing.
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/pause", number(&primary)),
        json!({ "paused": true }),
    )
    .await;
    assert_eq!(n["status"], "paused");
    assert_eq!(n["paused_reason"], "Paused by admin token");
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/pause", number(&primary)),
        json!({ "paused": false }),
    )
    .await;
    assert_eq!(n["status"], "warming");
    let (_, n) = call(
        &app,
        Method::POST,
        &format!("{}/skip-warmup", number(&primary)),
        json!({}),
    )
    .await;
    assert_eq!(n["status"], "active");
    assert_eq!(n["cap_today"], 1000);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("{PROVIDERS}/{backup}"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!fake.lock().unwrap().sessions.contains_key(&b_session));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM notify.wa_numbers")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, 1);

    // Number routes are the project's own: another project can't see this one.
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/stc/messaging/providers/{primary}/whatsapp"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn adopting_a_linked_session(db: PgPool) {
    let (app, _notify, fake) = setup(&db).await;
    // A phone OpenWA already has linked (from before WhatsApp was a provider).
    fake.lock().unwrap().sessions.insert(
        "sac-staging".into(),
        json!({ "id": "sac-staging", "name": "sac-staging", "status": "ready", "phone": "923455550977" }),
    );
    let (status, p) = call(
        &app,
        Method::POST,
        PROVIDERS,
        json!({ "kind": "openwa", "name": "SAC bot", "settings": { "session": "sac-staging" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(p["settings"]["session"], "sac-staging");
    assert_eq!(
        p["whatsapp"]["status"], "connected",
        "linked already, no scan"
    );
    assert_eq!(p["whatsapp"]["phone"], "+923455550977");
    assert_eq!(fake.lock().unwrap().sessions.len(), 1, "no new session");

    // One number per session; a session OpenWA doesn't have is refused.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/stc/messaging/providers",
        json!({ "kind": "openwa", "settings": { "session": "sac-staging" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, e) = call(
        &app,
        Method::POST,
        PROVIDERS,
        json!({ "kind": "openwa", "role": "backup", "settings": { "session": "nope" } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // The session can't be swapped under a number.
    let id = p["id"].as_str().unwrap();
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("{PROVIDERS}/{id}"),
        json!({ "settings": { "session": "other" } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whatsapp_needs_openwa(db: PgPool) {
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
    let notify = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig::default(),
    )
    .unwrap();
    let app = app(db, notify);
    let (status, e) = call(
        &app,
        Method::POST,
        PROVIDERS,
        json!({ "kind": "openwa", "name": "SL bot" }),
    )
    .await;
    assert!(status.is_client_error() || status.is_server_error(), "{e}");
    assert_ne!(status, StatusCode::CREATED);
    // Events are refused rather than taken on trust.
    let status = openwa_event(&app, "message.received", "sess-1", json!({}), SECRET).await;
    assert_ne!(status, StatusCode::NO_CONTENT);
}
