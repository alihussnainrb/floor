//! WhatsApp numbers on Meta's Cloud API (a project's `whatsapp_cloud` providers): adding one
//! checks it with Meta, Meta's webhook (its GET challenge and `X-Hub-Signature-256`), messages
//! and files that come in, and sends with their statuses and Meta's errors. Against a real
//! Postgres (`DATABASE_URL`, see crates/core/tests/api.rs) and a fake Graph API that knows two
//! numbers, keeps media in memory and records sends.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_notify::{EmailConfig, MediaLimits, NotifyState, WhatsappConfig, media, messages};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const V: &str = "v26.0";
/// Two numbers in one business account: SL's (main and backup) and STC's.
const WABA: &str = "102030405060708";
/// A WhatsApp account (Meta's new per-number account), not the business account.
const WAAC: &str = "1687658633036276";
const SL_PNID: &str = "111111111111111";
const SL_BACKUP_PNID: &str = "222222222222222";
const STC_PNID: &str = "333333333333333";
const TOKEN: &str = "EAAGfloortestpermanenttoken0000000000";
const SL_SECRET: &str = "sl-meta-app-secret-0000000000000";
const STC_SECRET: &str = "stc-meta-app-secret-000000000000";

#[derive(Default)]
struct FakeState {
    /// Bodies posted to `/{phone_number_id}/messages`, with the number.
    sent: Vec<(String, Value)>,
    subscribed: Vec<String>,
    /// A number's sends answer this (HTTP status, Meta error code) instead.
    refuse: HashMap<String, (u16, i64)>,
    /// Media by id: (content type, bytes, the size Meta says).
    media: HashMap<String, (String, Vec<u8>, u64)>,
    /// Media ids whose bytes were downloaded.
    downloads: Vec<String>,
}

type Fake = Arc<Mutex<FakeState>>;

fn meta_error(status: u16, code: i64, message: &str) -> axum::response::Response {
    (
        StatusCode::from_u16(status).unwrap(),
        axum::Json(
            json!({ "error": { "message": message, "type": "OAuthException",
                           "code": code, "error_data": { "details": message },
                           "fbtrace_id": "Atrace" } }),
        ),
    )
        .into_response()
}

fn authed(h: &HeaderMap) -> bool {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {TOKEN}"))
}

fn number(pnid: &str) -> Option<Value> {
    let (display, name) = match pnid {
        SL_PNID => ("+92 345 5550977", "Street Lights"),
        SL_BACKUP_PNID => ("+92 321 5550471", "Street Lights"),
        STC_PNID => ("+92 300 5550100", "Smart Traffic"),
        _ => return None,
    };
    Some(
        json!({ "id": pnid, "display_phone_number": display, "verified_name": name,
                 "quality_rating": "GREEN", "code_verification_status": "VERIFIED",
                 "name_status": "APPROVED", "status": "CONNECTED" }),
    )
}

async fn fake_graph() -> (String, Fake) {
    let state: Fake = Arc::default();
    let base: Arc<Mutex<String>> = Arc::default();
    let base2 = base.clone();
    let router = Router::new()
        .route(
            &format!("/{V}/{{id}}"),
            get(
                move |State(f): State<Fake>, Path(id): Path<String>, h: HeaderMap| {
                    let base = base2.lock().unwrap().clone();
                    async move {
                        if !authed(&h) {
                            return meta_error(401, 190, "Invalid OAuth access token.");
                        }
                        if let Some(n) = number(&id) {
                            return axum::Json(n).into_response();
                        }
                        match f.lock().unwrap().media.get(&id) {
                            Some((kind, _, size)) => axum::Json(json!({
                                "messaging_product": "whatsapp", "id": id, "mime_type": kind,
                                "sha256": "abc", "file_size": size,
                                "url": format!("{base}/download/{id}"),
                            }))
                            .into_response(),
                            None => meta_error(400, 100, "Unsupported get request."),
                        }
                    }
                },
            ),
        )
        .route(
            &format!("/{V}/{{id}}/{{what}}"),
            get(
                |Path((id, what)): Path<(String, String)>, h: HeaderMap| async move {
                    if !authed(&h) {
                        return meta_error(401, 190, "Invalid OAuth access token.");
                    }
                    if id == WAAC && what == "phone_numbers" {
                        return meta_error(
                            400,
                            100,
                            "This API is not supported for this WhatsApp Business Account.",
                        );
                    }
                    if id == WABA && what == "phone_numbers" {
                        return axum::Json(json!({ "data": [
                        { "id": SL_PNID }, { "id": SL_BACKUP_PNID }, { "id": STC_PNID } ] }))
                        .into_response();
                    }
                    meta_error(400, 100, "Unsupported get request.")
                },
            )
            .post(
                |State(f): State<Fake>,
                 Path((id, what)): Path<(String, String)>,
                 h: HeaderMap,
                 body: axum::body::Bytes| async move {
                    if !authed(&h) {
                        return meta_error(401, 190, "Invalid OAuth access token.");
                    }
                    let mut f = f.lock().unwrap();
                    match what.as_str() {
                        "subscribed_apps" => {
                            f.subscribed.push(id);
                            axum::Json(json!({ "success": true })).into_response()
                        }
                        "messages" => {
                            if let Some((status, code)) = f.refuse.get(&id).copied() {
                                return meta_error(status, code, "refused by the fake");
                            }
                            let b: Value = serde_json::from_slice(&body).unwrap();
                            if b["to"] == "923009999999" {
                                return meta_error(400, 131026, "Message undeliverable");
                            }
                            f.sent.push((id, b));
                            let wamid = format!("wamid.FAKE{}", f.sent.len());
                            axum::Json(json!({ "messaging_product": "whatsapp",
                                "contacts": [{ "input": "x", "wa_id": "x" }],
                                "messages": [{ "id": wamid }] }))
                            .into_response()
                        }
                        _ => meta_error(400, 100, "Unsupported post request."),
                    }
                },
            ),
        )
        .route(
            "/download/{id}",
            get(
                |State(f): State<Fake>, Path(id): Path<String>, h: HeaderMap| async move {
                    if !authed(&h) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    let mut f = f.lock().unwrap();
                    f.downloads.push(id.clone());
                    match f.media.get(&id) {
                        Some((kind, bytes, _)) => {
                            ([(header::CONTENT_TYPE, kind.clone())], bytes.clone()).into_response()
                        }
                        None => StatusCode::NOT_FOUND.into_response(),
                    }
                },
            ),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    *base.lock().unwrap() = url.clone();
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

fn sign(secret: &str, body: &str) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// What Meta posts to a number's callback URL, with no token: signed with `secret`, or not.
async fn meta_post(app: &Router, number: &str, body: &Value, secret: Option<&str>) -> StatusCode {
    let body = body.to_string();
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/whatsapp/webhook/{number}"))
        .header("content-type", "application/json");
    if let Some(secret) = secret {
        req = req.header("x-hub-signature-256", sign(secret, &body));
    }
    app.clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap()
        .status()
}

/// A webhook delivery for one number: `value` is merged next to its metadata.
fn delivery(pnid: &str, display: &str, value: Value) -> Value {
    let mut v = json!({ "messaging_product": "whatsapp",
                        "metadata": { "display_phone_number": display, "phone_number_id": pnid } });
    for (k, x) in value.as_object().unwrap() {
        v[k] = x.clone();
    }
    json!({ "object": "whatsapp_business_account",
            "entry": [{ "id": WABA, "changes": [{ "field": "messages", "value": v }] }] })
}

fn incoming(wamid: &str, from: &str, name: &str, message: Value) -> Value {
    let mut m = json!({ "from": from, "id": wamid, "timestamp": "1765706400" });
    for (k, x) in message.as_object().unwrap() {
        m[k] = x.clone();
    }
    json!({ "contacts": [{ "profile": { "name": name }, "wa_id": from }], "messages": [m] })
}

fn sl_delivery(value: Value) -> Value {
    delivery(SL_PNID, "923455550977", value)
}

async fn setup(db: &PgPool) -> (Router, NotifyState, Fake) {
    setup_with(db, MediaLimits::default()).await
}

async fn setup_with(db: &PgPool, limits: MediaLimits) -> (Router, NotifyState, Fake) {
    let (graph, fake) = fake_graph().await;
    setup_projects(db).await;
    let notify = notify(db, limits, &graph).await;
    (app(db.clone(), notify.clone()), notify, fake)
}

async fn setup_projects(db: &PgPool) {
    let hooks = hooks(db);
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
        floor_webhooks::endpoints::create(
            &hooks,
            slug,
            floor::api::CreateWebhook {
                url: "http://127.0.0.1:9/hooks".into(),
                description: String::new(),
                events: vec!["message.*".into()],
            },
            "test",
        )
        .await
        .unwrap();
    }
}

fn hooks(db: &PgPool) -> floor_webhooks::WebhooksState {
    floor_webhooks::WebhooksState::new(db.clone(), SecretBox::from_base64(KEY).unwrap())
        .unwrap()
        .allowing_private_endpoints()
        .unwrap()
}

async fn notify(db: &PgPool, limits: MediaLimits, graph: &str) -> NotifyState {
    NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig::default(),
    )
    .unwrap()
    .with_whatsapp(WhatsappConfig {
        graph_url: graph.into(),
        graph_version: V.into(),
        public_url: "https://floor.test".into(),
    })
    .with_media_limits(limits)
    .with_webhooks(hooks(db))
}

/// Add a number to `slug`; returns the provider as the API shows it.
async fn add(app: &Router, slug: &str, pnid: &str, secret: &str, role: &str) -> Value {
    let (status, p) = call(
        app,
        Method::POST,
        &format!("/v1/projects/{slug}/messaging/providers"),
        json!({ "kind": "whatsapp_cloud", "name": format!("{slug} {role}"), "role": role,
                "settings": { "phone_number_id": pnid, "waba_id": WABA },
                "secrets": { "access_token": TOKEN, "app_secret": secret } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    p
}

/// The `kind` events stored for `slug`, once `want` of them are there.
async fn events(db: &PgPool, slug: &str, kind: &str, want: usize) -> Vec<Value> {
    for _ in 0..50 {
        let rows = events_now(db, slug, kind).await;
        if rows.len() >= want {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("fewer than {want} {kind} events for {slug}")
}

async fn events_now(db: &PgPool, slug: &str, kind: &str) -> Vec<Value> {
    sqlx::query_scalar(
        "SELECT e.data FROM webhooks.events e JOIN core.projects p ON p.id = e.project_id
         WHERE p.slug = $1 AND e.type = $2 ORDER BY e.created_at",
    )
    .bind(slug)
    .bind(kind)
    .fetch_all(db)
    .await
    .unwrap()
}

async fn media_rows(db: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notify.media")
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn adding_a_number_checks_it_with_meta(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;
    let providers = "/v1/projects/sl/messaging/providers";
    let body = |pnid: &str, token: &str| {
        json!({ "kind": "whatsapp_cloud", "name": "Gate desk",
                "settings": { "phone_number_id": pnid, "waba_id": WABA },
                "secrets": { "access_token": token, "app_secret": SL_SECRET } })
    };

    // A token Meta refuses: a clear 422 that says so, and nothing is saved.
    let (status, err) = call(
        &app,
        Method::POST,
        providers,
        body(SL_PNID, "EAAGwrongtoken000000"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(msg.contains("access token"), "{msg}");
    assert!(
        !msg.contains("EAAGwrongtoken"),
        "the token never comes back: {msg}"
    );
    // A phone number ID Meta won't show the token: says which setting, and what to check.
    let (status, err) = call(&app, Method::POST, providers, body("999999999999", TOKEN)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("phone number ID 999999999999") && msg.contains("API Setup"),
        "{msg}"
    );
    // A business account Meta won't show the token (a wrong id, or a token without it): the
    // same, pointing at WhatsApp Manager's waba_id and the token's permission.
    let (status, err) = call(
        &app,
        Method::POST,
        providers,
        json!({ "kind": "whatsapp_cloud", "name": "Gate desk",
                "settings": { "phone_number_id": SL_PNID, "waba_id": "2091510858171249" },
                "secrets": { "access_token": TOKEN, "app_secret": SL_SECRET } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    let msg = err["error"]["message"].as_str().unwrap();
    for want in [
        "business account 2091510858171249",
        "Messaging account ID",
        "whatsapp_business_management",
        "Meta said: Unsupported get request",
    ] {
        assert!(msg.contains(want), "{want}: {msg}");
    }
    assert!(!msg.contains(TOKEN), "the token never comes back: {msg}");
    // A WhatsApp account's id (Meta's new per-number account) where the business account goes:
    // says to use the Messaging account ID instead.
    let (status, err) = call(
        &app,
        Method::POST,
        providers,
        json!({ "kind": "whatsapp_cloud", "name": "Gate desk",
                "settings": { "phone_number_id": SL_PNID, "waba_id": WAAC },
                "secrets": { "access_token": TOKEN, "app_secret": SL_SECRET } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("WhatsApp account's ID") && msg.contains("Messaging account ID"),
        "{msg}"
    );
    // Settings that aren't Meta ids.
    let (status, _) = call(&app, Method::POST, providers, body("my-number", TOKEN)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Meta out of reach is Meta's trouble (502), never "internal error".
    let down = self::app(db.clone(), notify_for(&db, "http://127.0.0.1:9").await);
    let (status, err) = call(&down, Method::POST, providers, body(SL_PNID, TOKEN)).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{err}");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("couldn't check the number with Meta"),
        "{err}"
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM notify.providers")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 0);

    // The right settings: checked, saved, subscribed, and its webhook shown.
    let p = add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    assert_eq!(p["kind"], "whatsapp_cloud");
    assert_eq!(p["channel"], "whatsapp");
    assert_eq!(p["role"], "main");
    assert_eq!(p["secrets"], json!(["access_token", "app_secret"]));
    assert!(p["settings"].get("access_token").is_none());
    assert!(!p.to_string().contains(TOKEN) && !p.to_string().contains(SL_SECRET));
    let id = p["id"].as_str().unwrap();
    let n = &p["whatsapp"];
    assert_eq!(n["status"], "connected", "{p}");
    assert_eq!(n["display_phone_number"], "+92 345 5550977");
    assert_eq!(n["verified_name"], "Street Lights");
    assert_eq!(n["quality_rating"], "GREEN");
    assert_eq!(
        n["webhook_url"],
        format!("https://floor.test/v1/whatsapp/webhook/{id}")
    );
    assert!(n["verify_token"].as_str().unwrap().starts_with("floor_"));
    assert!(n["subscribed_at"].is_string(), "{n}");
    assert_eq!(p["check_error"], Value::Null, "{p}");
    assert_eq!(fake.lock().unwrap().subscribed, vec![WABA.to_owned()]);

    // One number, one provider on this Floor.
    let (status, err) = call(
        &app,
        Method::POST,
        "/v1/projects/stc/messaging/providers",
        json!({ "kind": "whatsapp_cloud", "settings": { "phone_number_id": SL_PNID, "waba_id": WABA },
                "secrets": { "access_token": TOKEN, "app_secret": STC_SECRET } }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");

    // A change of name keeps the token, the verify token and the number.
    let (status, changed) = call(
        &app,
        Method::PATCH,
        &format!("{providers}/{id}"),
        json!({ "name": "Gate desk 2" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["whatsapp"]["verify_token"], n["verify_token"]);
    // Checking again asks Meta.
    let (status, again) = call(
        &app,
        Method::POST,
        &format!("{providers}/{id}/whatsapp/check"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["status"], "connected");
    let _ = notify;
}

async fn notify_for(db: &PgPool, graph: &str) -> NotifyState {
    notify(db, MediaLimits::default(), graph).await
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn webhook_verification_and_signatures(db: PgPool) {
    let (app, _notify, _fake) = setup(&db).await;
    let p = add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    let id = p["id"].as_str().unwrap();
    let verify = p["whatsapp"]["verify_token"].as_str().unwrap();
    let get = |q: String| {
        let app = app.clone();
        async move {
            let res = app
                .oneshot(Request::builder().uri(q).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let body = res.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&body).into_owned())
        }
    };
    let url = format!("/v1/whatsapp/webhook/{id}");
    // Meta's check: the challenge back as plain text, with no bearer token.
    let (status, body) = get(format!(
        "{url}?hub.mode=subscribe&hub.verify_token={verify}&hub.challenge=1158201444"
    ))
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "1158201444");
    for q in [
        format!("{url}?hub.mode=subscribe&hub.verify_token=wrong-token&hub.challenge=1"),
        format!("{url}?hub.mode=unsubscribe&hub.verify_token={verify}&hub.challenge=1"),
        format!("{url}?hub.mode=subscribe&hub.challenge=1"),
        format!(
            "/v1/whatsapp/webhook/{}?hub.mode=subscribe&hub.verify_token={verify}&hub.challenge=1",
            Uuid::now_v7()
        ),
    ] {
        let (status, body) = get(q.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{q}");
        assert!(!body.contains('1') || body.contains("error"), "{body}");
    }
    let (_, n) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/providers/{id}/whatsapp"),
        json!({}),
    )
    .await;
    assert!(n["webhook_verified_at"].is_string(), "{n}");

    // Deliveries must carry the app secret's signature over the exact body.
    let text = sl_delivery(incoming(
        "wamid.SIG1",
        "923001234567",
        "Imran",
        json!({ "type": "text", "text": { "body": "hello" } }),
    ));
    assert_eq!(
        meta_post(&app, id, &text, None).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        meta_post(&app, id, &text, Some("someone-elses-secret")).await,
        StatusCode::UNAUTHORIZED
    );
    let body = text.to_string();
    let tampered = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(&url)
                .header("x-hub-signature-256", sign(SL_SECRET, &body))
                .body(Body::from(body.replace("hello", "hallo")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tampered.status(), StatusCode::UNAUTHORIZED);
    assert!(events_now(&db, "sl", "message.received").await.is_empty());
    assert_eq!(
        meta_post(&app, id, &text, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    assert_eq!(events(&db, "sl", "message.received", 1).await.len(), 1);
    // An unknown number's URL.
    assert_eq!(
        meta_post(&app, &Uuid::now_v7().to_string(), &text, Some(SL_SECRET)).await,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn messages_come_in_routed_and_kept_privately(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;
    let sl = add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    let stc = add(&app, "stc", STC_PNID, STC_SECRET, "main").await;
    let sl_id = sl["id"].as_str().unwrap();
    let stc_id = stc["id"].as_str().unwrap();
    let csv = b"name,cnic,phone\nAli Raza,35202-1234567-1,03001234567\n".to_vec();
    let photo = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
    {
        let mut f = fake.lock().unwrap();
        f.media.insert(
            "MEDIA_DOC".into(),
            ("text/csv".into(), csv.clone(), csv.len() as u64),
        );
        f.media.insert(
            "MEDIA_IMG".into(),
            ("image/jpeg".into(), photo.clone(), photo.len() as u64),
        );
    }

    // Text, a document with a caption, and a photo without one.
    let text = sl_delivery(incoming(
        "wamid.T1",
        "923001234567",
        "Imran",
        json!({ "type": "text", "text": { "body": "Assalam o alaikum" } }),
    ));
    assert_eq!(
        meta_post(&app, sl_id, &text, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    let doc = sl_delivery(incoming(
        "wamid.D1",
        "923001234567",
        "Imran",
        json!({ "type": "document", "document": { "id": "MEDIA_DOC", "mime_type": "text/csv",
                "filename": "../lists/guests.csv", "caption": "Guests for Friday", "sha256": "x" } }),
    ));
    assert_eq!(
        meta_post(&app, sl_id, &doc, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    let img = sl_delivery(incoming(
        "wamid.I1",
        "923001234567",
        "Imran",
        json!({ "type": "image", "image": { "id": "MEDIA_IMG", "mime_type": "image/jpeg", "sha256": "y" } }),
    ));
    assert_eq!(
        meta_post(&app, sl_id, &img, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    // Meta delivers the document again: stored and announced once.
    assert_eq!(
        meta_post(&app, sl_id, &doc, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    // A group message and a reaction aren't messages to the business.
    let group = sl_delivery(incoming(
        "wamid.G1",
        "923001234567",
        "Imran",
        json!({ "type": "text", "group_id": "120363", "text": { "body": "in a group" } }),
    ));
    assert_eq!(
        meta_post(&app, sl_id, &group, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    let reaction = sl_delivery(incoming(
        "wamid.R1",
        "923001234567",
        "Imran",
        json!({ "type": "reaction", "reaction": { "message_id": "wamid.T1", "emoji": "👍" } }),
    ));
    assert_eq!(
        meta_post(&app, sl_id, &reaction, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    // A status-only delivery (for a message Floor didn't send) makes no message.
    let statuses = sl_delivery(
        json!({ "statuses": [{ "id": "wamid.NOTOURS", "status": "delivered",
        "timestamp": "1765706400", "recipient_id": "923001234567" }] }),
    );
    assert_eq!(
        meta_post(&app, sl_id, &statuses, Some(SL_SECRET)).await,
        StatusCode::OK
    );

    let got = events(&db, "sl", "message.received", 3).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(
        events_now(&db, "sl", "message.received").await.len(),
        3,
        "once each; groups, reactions and statuses aren't messages"
    );
    let (t, d, i) = (&got[0], &got[1], &got[2]);
    // Exactly the shape products already read.
    let mut keys: Vec<&str> = t.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "caption",
            "channel",
            "from",
            "from_name",
            "id",
            "media",
            "number",
            "received_at",
            "text",
            "to",
            "type"
        ]
    );
    assert_eq!(t["channel"], "whatsapp");
    assert_eq!(t["from"], "+923001234567");
    assert_eq!(t["from_name"], "Imran");
    assert_eq!(t["to"], "+923455550977");
    assert_eq!(t["number"]["id"], sl_id);
    assert_eq!(t["number"]["label"], "sl main");
    assert_eq!(t["type"], "text");
    assert_eq!(t["text"], "Assalam o alaikum");
    assert_eq!(t["caption"], Value::Null);
    assert_eq!(t["media"], Value::Null);

    assert_eq!(d["type"], "document");
    assert_eq!(d["text"], "Guests for Friday");
    assert_eq!(d["caption"], "Guests for Friday");
    assert_eq!(d["media"]["mimetype"], "text/csv");
    assert_eq!(d["media"]["filename"], "guests.csv", "no path");
    assert_eq!(d["media"]["size"], csv.len());
    let doc_id = d["media"]["id"].as_str().unwrap().to_owned();

    assert_eq!(i["type"], "image");
    assert_eq!(i["text"], "", "never an [image] placeholder");
    assert_eq!(i["caption"], Value::Null);
    assert_eq!(i["media"]["mimetype"], "image/jpeg");
    assert_eq!(i["media"]["filename"], Value::Null);
    assert_eq!(
        fake.lock().unwrap().downloads,
        vec!["MEDIA_DOC".to_owned(), "MEDIA_IMG".to_owned()],
        "downloaded once each, with the token"
    );

    // The file is the project's: its bytes through its API, sealed at rest.
    let res = raw(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messaging/media/{doc_id}"),
        json!({}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "private, no-store");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), csv.as_slice());
    let stored: Vec<u8> = sqlx::query_scalar("SELECT bytes FROM notify.media WHERE id = $1")
        .bind(doc_id.parse::<Uuid>().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!stored.windows(5).any(|w| w == b"35202"), "sealed at rest");
    // Another project can't have it, by API or through the module.
    for uri in [
        format!("/v1/projects/stc/messaging/media/{doc_id}"),
        format!("/v1/projects/stc/messaging/media/{doc_id}/info"),
    ] {
        let (status, _) = call(&app, Method::GET, &uri, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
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

    // Routing: STC's message posted to SL's URL, signed with SL's app secret, isn't STC's (its
    // app secret didn't sign it) and isn't SL's either.
    let for_stc = delivery(
        STC_PNID,
        "923005550100",
        incoming(
            "wamid.S1",
            "923211111111",
            "Sana",
            json!({ "type": "text", "text": { "body": "for traffic" } }),
        ),
    );
    assert_eq!(
        meta_post(&app, sl_id, &for_stc, Some(SL_SECRET)).await,
        StatusCode::OK
    );
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(events_now(&db, "stc", "message.received").await.is_empty());
    assert_eq!(events_now(&db, "sl", "message.received").await.len(), 3);
    // To STC's own URL, with STC's secret, it reaches STC.
    assert_eq!(
        meta_post(&app, stc_id, &for_stc, Some(STC_SECRET)).await,
        StatusCode::OK
    );
    let s = events(&db, "stc", "message.received", 1).await;
    assert_eq!(s[0]["text"], "for traffic");
    assert_eq!(s[0]["number"]["id"], stc_id);
    assert_eq!(s[0]["to"], "+923005550100");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn files_over_the_cap_and_other_media(db: PgPool) {
    let (app, _notify, fake) = setup_with(
        &db,
        MediaLimits {
            max_bytes: 1024,
            keep_days: 1,
        },
    )
    .await;
    let sl = add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    let id = sl["id"].as_str().unwrap();
    {
        let mut f = fake.lock().unwrap();
        // Meta says it's big: never downloaded.
        f.media.insert(
            "BIG".into(),
            ("application/pdf".into(), vec![b'x'; 10], 5_000_000),
        );
        // Meta doesn't say, but the bytes run over: the download stops.
        f.media
            .insert("SNEAKY".into(), ("text/csv".into(), vec![b'x'; 4096], 0));
        f.media
            .insert("SMALL".into(), ("text/csv".into(), b"a,b\n".to_vec(), 4));
    }
    let post = |wamid: &str, m: Value| {
        let app = app.clone();
        let body = sl_delivery(incoming(wamid, "923001234567", "Imran", m));
        async move { meta_post(&app, id, &body, Some(SL_SECRET)).await }
    };
    post("wamid.B", json!({ "type": "document", "document": { "id": "BIG", "mime_type": "application/pdf", "filename": "guests.pdf", "caption": "All guests" } })).await;
    post("wamid.S", json!({ "type": "document", "document": { "id": "SNEAKY", "mime_type": "text/csv", "filename": "a.csv" } })).await;
    post("wamid.G", json!({ "type": "document", "document": { "id": "GONE", "mime_type": "text/csv", "filename": "b.csv" } })).await;
    post("wamid.V", json!({ "type": "audio", "audio": { "id": "VOICE", "mime_type": "audio/ogg; codecs=opus", "voice": true } })).await;
    post("wamid.K", json!({ "type": "document", "document": { "id": "SMALL", "mime_type": "text/csv", "filename": "c.csv" } })).await;
    post(
        "wamid.L",
        json!({ "type": "location", "location": { "latitude": 33.6, "longitude": 73.0 } }),
    )
    .await;

    let got = events(&db, "sl", "message.received", 6).await;
    assert_eq!(got[0]["media"]["error"], "too_large");
    assert_eq!(got[0]["media"]["id"], Value::Null);
    assert_eq!(got[0]["media"]["filename"], "guests.pdf");
    assert_eq!(got[0]["text"], "All guests");
    assert_eq!(got[1]["media"]["error"], "too_large");
    assert_eq!(got[2]["media"]["error"], "unavailable");
    assert_eq!(got[3]["type"], "voice");
    assert_eq!(got[3]["media"]["error"], "not_kept");
    assert_eq!(got[3]["media"]["mimetype"], "audio/ogg");
    assert_eq!(got[4]["media"]["size"], 4);
    assert!(got[4]["media"]["id"].is_string());
    assert_eq!(got[5]["type"], "location");
    assert_eq!(got[5]["media"], Value::Null);
    let downloads = fake.lock().unwrap().downloads.clone();
    assert!(!downloads.contains(&"BIG".to_owned()), "{downloads:?}");
    assert_eq!(media_rows(&db).await, 1, "only the small file is kept");
    let keeps: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now() + interval '23 hours' AND now() + interval '25 hours' FROM notify.media",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(keeps, "kept for media_keep_days");
}

async fn detail(app: &Router, id: &str) -> Value {
    call(
        app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{id}"),
        json!({}),
    )
    .await
    .1
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn sending_text_templates_statuses_and_errors(db: PgPool) {
    let (app, notify, fake) = setup(&db).await;
    // Without a number, a WhatsApp message is refused at once.
    let (status, err) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "whatsapp", "to": "+923001234567", "text": "hi" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");

    let main = add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    let backup = add(&app, "sl", SL_BACKUP_PNID, SL_SECRET, "backup").await;
    let main_id = main["id"].as_str().unwrap().to_owned();
    let send = |body: Value| {
        let app = app.clone();
        async move {
            let (status, m) = call(&app, Method::POST, "/v1/projects/sl/messages", body).await;
            // 202 for a new message, 200 for an idempotency key seen before.
            assert!(
                status == StatusCode::ACCEPTED || status == StatusCode::OK,
                "{status} {m}"
            );
            m["id"].as_str().unwrap().to_owned()
        }
    };

    // Text, through the main number.
    let text = send(
        json!({ "channel": "whatsapp", "to": "0300 1234567", "text": "Your guest is at Gate 3",
                            "idempotency_key": "gate-3-1" }),
    )
    .await;
    // The same key again is the same message.
    let again = send(
        json!({ "channel": "whatsapp", "to": "0300 1234567", "text": "Your guest is at Gate 3",
                             "idempotency_key": "gate-3-1" }),
    )
    .await;
    assert_eq!(text, again);
    messages::run_due(&notify).await.unwrap();
    {
        let f = fake.lock().unwrap();
        assert_eq!(f.sent.len(), 1);
        assert_eq!(f.sent[0].0, SL_PNID);
        assert_eq!(f.sent[0].1["to"], "923001234567");
        assert_eq!(f.sent[0].1["type"], "text");
        assert_eq!(f.sent[0].1["text"]["body"], "Your guest is at Gate 3");
    }
    let m = detail(&app, &text).await;
    assert_eq!(m["status"], "sent", "{m}");

    // Meta's statuses move it forward, never back.
    let status_of = |wamid: &str, st: &str, errors: Value| {
        sl_delivery(
            json!({ "statuses": [{ "id": wamid, "status": st, "timestamp": "1765706400",
                            "recipient_id": "923001234567", "errors": errors }] }),
        )
    };
    for st in ["delivered", "read", "delivered", "sent"] {
        assert_eq!(
            meta_post(
                &app,
                &main_id,
                &status_of("wamid.FAKE1", st, Value::Null),
                Some(SL_SECRET)
            )
            .await,
            StatusCode::OK
        );
    }
    assert_eq!(detail(&app, &text).await["status"], "read");
    // Each change once, none backwards. The webhook events are emitted from spawned tasks, so
    // they can be stored in any order: compare them as a set.
    let mut changes: Vec<String> = events(&db, "sl", "message.status", 3)
        .await
        .iter()
        .map(|e| e["status"].as_str().unwrap().to_owned())
        .collect();
    changes.sort();
    assert_eq!(changes, ["delivered", "read", "sent"]);

    // An approved template with positional variables, in Meta's language code.
    let tpl = send(
        json!({ "channel": "whatsapp", "to": "+923001234567", "template": "gate_alert",
                           "lang": "en_US", "vars": { "2": "Ali Raza", "1": "Gate 3" } }),
    )
    .await;
    messages::run_due(&notify).await.unwrap();
    {
        let f = fake.lock().unwrap();
        let body = &f.sent[1].1;
        assert_eq!(body["type"], "template");
        assert_eq!(body["template"]["name"], "gate_alert");
        assert_eq!(body["template"]["language"]["code"], "en_US");
        let params = &body["template"]["components"][0]["parameters"];
        assert_eq!(params[0]["text"], "Gate 3");
        assert_eq!(params[1]["text"], "Ali Raza");
    }
    let m = detail(&app, &tpl).await;
    assert_eq!(m["template"], "gate_alert");
    assert!(m["preview"].as_str().unwrap().contains("Gate 3"), "{m}");
    // Bad template names and languages are refused at once.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "whatsapp", "to": "+923001234567", "template": "Gate Alert!" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Text outside the 24-hour window: Meta takes it, then fails it with 131047, and the
    // message says a template is needed.
    let late =
        send(json!({ "channel": "whatsapp", "to": "+923001234567", "text": "Are you coming?" }))
            .await;
    messages::run_due(&notify).await.unwrap();
    let wamid = detail(&app, &late).await["provider_ref"].clone();
    let wamid = wamid
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| "wamid.FAKE3".into());
    meta_post(
        &app,
        &main_id,
        &status_of(
            &wamid,
            "failed",
            json!([{ "code": 131047, "title": "Re-engagement message",
                     "message": "Re-engagement message",
                     "error_data": { "details": "Message failed to send because more than 24 hours have passed since the customer last replied to this number." } }]),
        ),
        Some(SL_SECRET),
    )
    .await;
    let m = detail(&app, &late).await;
    assert_eq!(m["status"], "failed", "{m}");
    let error = m["error"].as_str().unwrap();
    assert!(
        error.contains("template") && error.contains("131047"),
        "{error}"
    );

    // A recipient Meta can't deliver to fails at once, without trying the backup.
    let undeliverable =
        send(json!({ "channel": "whatsapp", "to": "+923009999999", "text": "hello" })).await;
    messages::run_due(&notify).await.unwrap();
    let m = detail(&app, &undeliverable).await;
    assert_eq!(m["status"], "failed");
    assert!(m["error"].as_str().unwrap().contains("131026"), "{m}");
    assert_eq!(m["attempts"], 1);

    // The main number in trouble at Meta: the backup carries it.
    fake.lock()
        .unwrap()
        .refuse
        .insert(SL_PNID.into(), (500, 131000));
    let failover =
        send(json!({ "channel": "whatsapp", "to": "+923001234567", "text": "via backup" })).await;
    messages::run_due(&notify).await.unwrap();
    let m = detail(&app, &failover).await;
    assert_eq!(m["status"], "sent", "{m}");
    assert_eq!(m["provider"], backup["name"]);
    assert_eq!(fake.lock().unwrap().sent.last().unwrap().0, SL_BACKUP_PNID);
    // Both in trouble: back in the queue for a later try.
    fake.lock()
        .unwrap()
        .refuse
        .insert(SL_BACKUP_PNID.into(), (429, 130429));
    let later =
        send(json!({ "channel": "whatsapp", "to": "+923001234567", "text": "later" })).await;
    messages::run_due(&notify).await.unwrap();
    let m = detail(&app, &later).await;
    assert_eq!(m["status"], "queued", "{m}");
    assert_eq!(m["attempts"], 1);
    assert!(m["next_attempt_at"].is_string());
    // A revoked token says what to do, and the message waits for a fixed one.
    fake.lock()
        .unwrap()
        .refuse
        .insert(SL_BACKUP_PNID.into(), (401, 190));
    let revoked =
        send(json!({ "channel": "whatsapp", "to": "+923001234567", "text": "token" })).await;
    messages::run_due(&notify).await.unwrap();
    let m = detail(&app, &revoked).await;
    assert_eq!(m["status"], "queued", "{m}");
    assert!(m["error"].as_str().unwrap().contains("access token"), "{m}");
    let logged: String =
        sqlx::query_scalar("SELECT string_agg(coalesce(error, ''), ' ') FROM notify.messages")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(!logged.contains(TOKEN), "the token never reaches the log");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn openwa_numbers_stay_but_are_switched_off(db: PgPool) {
    let (app, _notify, _fake) = setup(&db).await;
    // A number from the OpenWA days, as the earlier release stored it.
    let project: Uuid = sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = 'sl'")
        .fetch_one(&db)
        .await
        .unwrap();
    let old = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO notify.providers (id, project_id, channel, kind, name, role, settings, created_by)
         VALUES ($1, $2, 'whatsapp', 'openwa', 'Old phone', 'off', '{}', 'test')",
    )
    .bind(old)
    .bind(project)
    .execute(&db)
    .await
    .unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/projects/sl/messaging", json!({})).await;
    assert_eq!(o["providers"], json!([]), "not listed");
    assert_eq!(o["whatsapp"], true);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "whatsapp", "to": "+923001234567", "text": "hi" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "never sent through"
    );
    // A Cloud API number is added next to it; the old row is still there.
    add(&app, "sl", SL_PNID, SL_SECRET, "main").await;
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM notify.providers WHERE id = $1")
        .bind(old)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}
