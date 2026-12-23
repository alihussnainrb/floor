//! Webhooks against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs) and a local
//! receiver that records what Floor posts.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_webhooks::WebhooksState;
use floor_webhooks::deliver::{run_due, signature};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

fn app(db: PgPool, hooks: WebhooksState) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let project_api = floor_webhooks::http::project_router(hooks.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest("/admin", floor_webhooks::http::admin_router(hooks))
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

/// What the receiver saw, and the status codes it answers with (in order, then 200).
#[derive(Default)]
struct Receiver {
    seen: Mutex<Vec<(HeaderMap, String)>>,
    answers: Mutex<Vec<u16>>,
}

async fn receive(
    State(r): State<Arc<Receiver>>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, String) {
    r.seen
        .lock()
        .unwrap()
        .push((headers, String::from_utf8(body.to_vec()).unwrap()));
    let mut answers = r.answers.lock().unwrap();
    let code = if answers.is_empty() {
        200
    } else {
        answers.remove(0)
    };
    (
        StatusCode::from_u16(code).unwrap(),
        format!("answered {code}"),
    )
}

async fn receiver() -> (String, Arc<Receiver>) {
    let r = Arc::new(Receiver::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hooks", listener.local_addr().unwrap());
    let router = Router::new()
        .route("/hooks", axum::routing::post(receive))
        .with_state(r.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, r)
}

async fn setup(db: &PgPool) -> (Router, WebhooksState) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let hooks = WebhooksState::new(db.clone(), secrets)
        .unwrap()
        .allowing_private_endpoints()
        .unwrap();
    (app(db.clone(), hooks.clone()), hooks)
}

/// Make every retrying delivery due now (skip backoff).
async fn due_now(db: &PgPool) {
    sqlx::query("UPDATE webhooks.deliveries SET next_attempt_at = now() WHERE status = 'retrying'")
        .execute(db)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn signed_delivery_and_filters(db: PgPool) {
    let (app, hooks) = setup(&db).await;
    let (url, rx) = receiver().await;

    let (status, bad) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": "ftp://x", "events": [] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (status, bad) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": url, "events": ["Device.*"] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");

    let (status, created) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": url, "description": "Lights backend", "events": ["device.*"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let secret = created["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("whsec_"));
    assert_eq!(
        created["endpoint"]["secret_hint"],
        secret[secret.len() - 4..]
    );
    let id = created["endpoint"]["id"].as_str().unwrap().to_owned();

    // Only matching events are queued.
    assert_eq!(hooks.emit("sl", "message.received", json!({})).await, 0);
    assert_eq!(
        hooks
            .emit("sl", "device.offline", json!({ "device": "SL-GW-0142" }))
            .await,
        1
    );
    assert_eq!(run_due(&hooks).await.unwrap(), 1);

    let seen = rx.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let (headers, body) = &seen[0];
    assert_eq!(headers["floor-event"], "device.offline");
    let sig = headers["floor-signature"].to_str().unwrap();
    let t: i64 = sig
        .strip_prefix("t=")
        .and_then(|s| s.split(',').next())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        sig,
        signature(secret.as_bytes(), t, body),
        "the receiver can check the signature"
    );
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["type"], "device.offline");
    assert_eq!(body["project"], "sl");
    assert_eq!(body["data"]["device"], "SL-GW-0142");

    let (_, log) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/webhook-deliveries",
        json!({}),
    )
    .await;
    assert_eq!(log[0]["status"], "delivered");
    assert_eq!(log[0]["last_status_code"], 200);
    assert_eq!(log[0]["id"], headers["floor-delivery"].to_str().unwrap());

    // One endpoint's log, and the page after a delivery.
    let last = log[0]["id"].as_str().unwrap().to_owned();
    let other = uuid::Uuid::nil();
    for (query, n) in [
        (format!("endpoint={id}"), 1),
        (format!("endpoint={other}"), 0),
        (format!("before={last}"), 0),
    ] {
        let (status, page) = call(
            &app,
            Method::GET,
            &format!("/v1/projects/sl/webhook-deliveries?{query}"),
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page.as_array().unwrap().len(), n, "{query}");
    }

    let (_, ep) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/webhooks/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(ep["deliveries_24h"], 1);
    assert_eq!(ep["delivered_24h"], 1);

    // Rotating the secret signs with the new one.
    let (_, rotated) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/webhooks/{id}/secret"),
        json!({}),
    )
    .await;
    let new_secret = rotated["secret"].as_str().unwrap().to_owned();
    assert_ne!(new_secret, secret);
    let (status, sent) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/webhooks/{id}/test"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    run_due(&hooks).await.unwrap();
    let (headers, body) = rx.seen.lock().unwrap()[1].clone();
    assert_eq!(
        headers["floor-event"], "webhook.test",
        "a test goes out whatever the filter"
    );
    let sig = headers["floor-signature"].to_str().unwrap().to_owned();
    let t: i64 = sig[2..sig.find(',').unwrap()].parse().unwrap();
    assert_eq!(sig, signature(new_secret.as_bytes(), t, &body));

    // A disabled endpoint gets nothing.
    let (_, ep) = call(
        &app,
        Method::PATCH,
        &format!("/v1/projects/sl/webhooks/{id}"),
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(ep["enabled"], false);
    assert_eq!(hooks.emit("sl", "device.online", json!({})).await, 0);
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/webhooks/{id}/test"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/sl/webhooks/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, all) = call(&app, Method::GET, "/v1/admin/webhooks", json!({})).await;
    assert_eq!(all, json!([]));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn retries_fail_and_redeliver(db: PgPool) {
    let (app, hooks) = setup(&db).await;
    let (url, rx) = receiver().await;
    let (_, created) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": url }),
    )
    .await;
    let endpoint = created["endpoint"]["id"].as_str().unwrap().to_owned();

    // Two failures, then success: delivered on attempt 3, with the backoff in between.
    *rx.answers.lock().unwrap() = vec![500, 503];
    hooks
        .emit(
            "sl",
            "device.command",
            json!({ "command": { "name": "reboot" } }),
        )
        .await;
    run_due(&hooks).await.unwrap();
    let (_, log) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/webhook-deliveries?status=retrying",
        json!({}),
    )
    .await;
    assert_eq!(log.as_array().unwrap().len(), 1, "{log}");
    assert_eq!(log[0]["attempts"], 1);
    assert_eq!(log[0]["last_status_code"], 500);
    assert_eq!(log[0]["last_error"], "HTTP 500");
    assert_eq!(
        run_due(&hooks).await.unwrap(),
        0,
        "not due until the backoff passes"
    );
    due_now(&db).await;
    run_due(&hooks).await.unwrap();
    due_now(&db).await;
    run_due(&hooks).await.unwrap();
    let id = log[0]["id"].as_str().unwrap().to_owned();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/webhook-deliveries/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "delivered");
    assert_eq!(d["attempts"], 3);
    assert_eq!(d["last_response"], "answered 200");
    assert_eq!(d["body"]["data"]["command"]["name"], "reboot");
    assert_eq!(rx.seen.lock().unwrap().len(), 3);
    let ids: Vec<String> = rx
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|(h, _)| h["floor-delivery"].to_str().unwrap().to_owned())
        .collect();
    assert!(
        ids.iter().all(|i| *i == id),
        "retries carry the same delivery id"
    );

    // Out of attempts: failed, then redelivered by hand.
    *rx.answers.lock().unwrap() = vec![500; 8];
    hooks.emit("sl", "device.offline", json!({})).await;
    for _ in 0..8 {
        due_now(&db).await;
        run_due(&hooks).await.unwrap();
    }
    let (_, failed) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/webhook-deliveries?status=failed",
        json!({}),
    )
    .await;
    assert_eq!(failed.as_array().unwrap().len(), 1, "{failed}");
    assert_eq!(failed[0]["attempts"], 8);
    assert!(failed[0]["next_attempt_at"].is_null());
    let (_, ep) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/webhooks/{endpoint}"),
        json!({}),
    )
    .await;
    assert_eq!(ep["failed"], 1);

    let (status, r) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhook-deliveries/redeliver-failed",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["requeued"], 1);
    run_due(&hooks).await.unwrap();
    let fid = failed[0]["id"].as_str().unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/webhook-deliveries/{fid}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "delivered");
    assert_eq!(
        d["attempts"], 1,
        "a redelivery starts a fresh set of attempts"
    );

    // An unreachable endpoint records why.
    let (_, dead) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": "http://127.0.0.1:9/hooks", "events": ["device.online"] }),
    )
    .await;
    assert!(dead["secret"].is_string());
    hooks.emit("sl", "device.online", json!({})).await;
    run_due(&hooks).await.unwrap();
    let (_, log) = call(
        &app,
        Method::GET,
        "/v1/admin/webhooks/deliveries?status=retrying",
        json!({}),
    )
    .await;
    assert_eq!(log[0]["last_error"], "couldn't connect", "{log}");
    assert!(log[0]["last_status_code"].is_null());
}

/// An endpoint's answer is read up to a point, however long it is, and the delivery is done.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_long_answer_is_cut_short(db: PgPool) {
    let (app, hooks) = setup(&db).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hooks", listener.local_addr().unwrap());
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = sent.clone();
    let router = Router::new().route(
        "/hooks",
        axum::routing::post(move || async move {
            let chunk = axum::body::Bytes::from(vec![b'x'; 64 * 1024]);
            // 256 MiB.
            let long = futures_util::stream::iter((0..4096).map(move |_| {
                counted.fetch_add(chunk.len(), std::sync::atomic::Ordering::Relaxed);
                Ok::<_, std::io::Error>(chunk.clone())
            }));
            Body::from_stream(long)
        }),
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/webhooks",
        json!({ "url": url }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    hooks.emit("sl", "device.command", json!({})).await;
    tokio::time::timeout(Duration::from_secs(5), run_due(&hooks))
        .await
        .expect("done without reading it all")
        .unwrap();
    let (_, log) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/webhook-deliveries?status=delivered",
        json!({}),
    )
    .await;
    assert_eq!(log.as_array().unwrap().len(), 1, "{log}");
    let id = log[0]["id"].as_str().unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/webhook-deliveries/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(d["last_response"].as_str().unwrap().len(), 2048);
    let sent = sent.load(std::sync::atomic::Ordering::Relaxed);
    assert!(sent < 32 * 1024 * 1024, "{sent} bytes were taken");
}

/// A project with many endpoints takes its part of the deliveries under way, not all of them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_project_leaves_room_for_the_others(db: PgPool) {
    let (app, hooks) = setup(&db).await;
    let (url, _rx) = receiver().await;
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "cta".into(),
            name: "City Traffic".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    for (project, endpoints) in [("sl", 6), ("cta", 1)] {
        for n in 0..endpoints {
            let (status, r) = call(
                &app,
                Method::POST,
                &format!("/v1/projects/{project}/webhooks"),
                json!({ "url": format!("{url}?n={n}") }),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{r}");
        }
    }
    for project in ["sl", "cta"] {
        for _ in 0..4 {
            hooks.emit(project, "device.command", json!({})).await;
        }
    }
    // 24 of sl's are due and 4 of cta's: 16 and 4 go.
    assert_eq!(run_due(&hooks).await.unwrap(), 20);
    // What's under way counts.
    sqlx::query(
        "UPDATE webhooks.deliveries SET status = 'delivering'
          WHERE id IN (SELECT d.id FROM webhooks.deliveries d
                         JOIN webhooks.endpoints e ON e.id = d.endpoint_id
                         JOIN core.projects p ON p.id = e.project_id
                        WHERE p.slug = 'sl' AND d.status = 'delivered' LIMIT 13)",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(run_due(&hooks).await.unwrap() <= 3);
}
