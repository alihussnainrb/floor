//! Presence and the realtime hub against a real Postgres (`DATABASE_URL`). The MQTT side is
//! exercised live with `floor devices simulate --stay` (see docs/realtime.md).

use std::collections::HashSet;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor_api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_devices::presence;
use floor_identity::{AdminToken, IdentityState, keys};
use floor_realtime::RealtimeState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

fn identity(db: &PgPool) -> IdentityState {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets, ISSUER)
}

async fn project(db: &PgPool, slug: &str) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: slug.into(),
            name: slug.into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
}

/// An approved device with a throwaway key.
async fn device(db: &PgPool, slug: &str, hw: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key, claimed_at)
         SELECT $1, id, $3, 'active', $4, now() - interval '1 hour'
         FROM core.projects WHERE slug = $2",
    )
    .bind(id)
    .bind(slug)
    .bind(hw)
    .bind(vec![4u8; 65])
    .execute(db)
    .await
    .unwrap();
    id
}

fn t(secs: i64) -> OffsetDateTime {
    OffsetDateTime::now_utc() - time::Duration::seconds(600 - secs)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn presence_follows_broker_events(db: PgPool) {
    project(&db, "sl").await;
    let id = device(&db, "sl", "SL-GW-1").await;

    let c = presence::connected(&db, "sl:SL-GW-1", t(0), Some("10.0.0.7"))
        .await
        .unwrap();
    assert!(c.is_some_and(|c| c.online && c.device_id == id));
    // A second connect (session takeover) isn't a new change.
    assert!(
        presence::connected(&db, "sl:SL-GW-1", t(10), None)
            .await
            .unwrap()
            .is_none()
    );
    // The replaced session's disconnect is ignored.
    assert!(
        presence::disconnected(&db, "sl:SL-GW-1", t(11), Some("takenover"))
            .await
            .unwrap()
            .is_none()
    );
    // So is a disconnect older than the current connection.
    assert!(
        presence::disconnected(&db, "sl:SL-GW-1", t(5), Some("normal"))
            .await
            .unwrap()
            .is_none()
    );
    let off = presence::disconnected(&db, "sl:SL-GW-1", t(60), Some("keepalive_timeout"))
        .await
        .unwrap();
    assert!(off.is_some_and(|c| !c.online));
    // Unknown devices and non-device clients are ignored.
    assert!(
        presence::connected(&db, "sl:NOPE", t(70), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        presence::connected(&db, "floor", t(70), None)
            .await
            .unwrap()
            .is_none()
    );

    presence::touch(&db, &[("sl".into(), "SL-GW-1".into(), t(65))])
        .await
        .unwrap();
    presence::set_health(&db, "sl", "SL-GW-1", &json!({ "rssi_dbm": -70 }), t(66))
        .await
        .unwrap();
    let (online, seen, health): (bool, OffsetDateTime, Value) =
        sqlx::query_as("SELECT online, last_seen_at, health FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(!online);
    assert_eq!(seen.unix_timestamp(), t(66).unix_timestamp());
    assert_eq!(health["rssi_dbm"], -70);

    // The broker says it is connected after all: reconcile fixes it.
    let changes = presence::reconcile(&db, &HashSet::from(["sl:SL-GW-1".to_owned()]))
        .await
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert!(
        presence::reconcile(&db, &HashSet::from(["sl:SL-GW-1".to_owned()]))
            .await
            .unwrap()
            .is_empty()
    );

    let h = presence::history(&db, id, 24).await.unwrap();
    assert_eq!(h.drops, 1);
    assert_eq!(h.segments.last().map(|s| s.online), Some(true));
    assert_eq!(
        h.segments
            .iter()
            .rev()
            .find(|s| !s.online)
            .and_then(|s| s.reason.clone())
            .as_deref(),
        Some("keepalive_timeout")
    );
}

fn app(db: &PgPool) -> (Router, RealtimeState) {
    let state = RealtimeState::new(identity(db));
    let router = Router::new().nest("/v1", floor_realtime::http::router(state.clone()));
    (router, state)
}

async fn user_token(db: &PgPool, project: &str) -> String {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.users (id, email, name) VALUES ($1, $2, 'Test')")
        .bind(id)
        .bind(format!("{id}@example.pk"))
        .execute(db)
        .await
        .unwrap();
    let ident = identity(db);
    let key = keys::active(db, &ident.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    keys::sign(
        &key,
        &json!({ "iss": ISSUER, "sub": id, "aud": "sl-dashboard", "iat": now, "exp": now + 600,
                 "token_use": "access", "project": project, "client_id": "sl-dashboard" }),
    )
    .unwrap()
}

async fn post(app: &Router, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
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

/// The next `data:` line of an SSE body.
async fn next_event(body: &mut Body) -> Value {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event within 5 s")
            .expect("stream open")
            .unwrap();
        if let Some(bytes) = frame.data_ref() {
            let text = String::from_utf8_lossy(bytes);
            if let Some(line) = text.lines().find_map(|l| l.strip_prefix("data:")) {
                return serde_json::from_str(line.trim()).unwrap();
            }
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn users_listen_and_backends_publish(db: PgPool) {
    project(&db, "sl").await;
    project(&db, "sac").await;
    let (app, state) = app(&db);
    let user = user_token(&db, "sl").await;

    // A signed-in user of sl can listen, with the token in the query (as browsers do).
    let req = Request::builder()
        .uri(format!("/v1/projects/sl/realtime/sse?channels=app:alerts,mqtt:sl/%2B/health&access_token={user}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    assert_eq!(next_event(&mut body).await["channel"], "_ready");

    // ...but not publish; operators (and service tokens) can.
    let (status, _) = post(
        &app,
        "/v1/projects/sl/realtime/publish",
        &user,
        json!({ "channel": "app:alerts", "data": {} }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, r) = post(
        &app,
        "/v1/projects/sl/realtime/publish",
        ADMIN,
        json!({ "channel": "app:alerts", "data": { "pole": "SL-0142", "kind": "lamp_failed" } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["delivered"], 1);
    let ev = next_event(&mut body).await;
    assert_eq!(ev["channel"], "app:alerts");
    assert_eq!(ev["data"]["pole"], "SL-0142");

    // Bridged MQTT messages reach matching filters only.
    state.hub.publish(
        "sl",
        "mqtt:sl/SL-GW-1/telemetry".into(),
        json!({ "skip": true }),
    );
    state.hub.publish(
        "sl",
        "mqtt:sl/SL-GW-1/health".into(),
        json!({ "rssi_dbm": -70 }),
    );
    assert_eq!(
        next_event(&mut body).await["channel"],
        "mqtt:sl/SL-GW-1/health"
    );

    // The same user's token doesn't open another project's channels, nor another prefix.
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sac/realtime/sse?channels=devices&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sl/realtime/sse?channels=mqtt:sac/%23&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let req = Request::builder()
        .uri("/v1/projects/sl/realtime/sse?channels=devices")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // Disabled users lose access.
    sqlx::query("UPDATE identity.users SET status = 'disabled'")
        .execute(&db)
        .await
        .unwrap();
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sl/realtime/sse?channels=devices&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}
