//! Feature requests against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs):
//! asking from the landing page's form, and a super admin triaging them in the admin panel.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    )
    .hosted(true);
    let core = CoreState { db, secrets };
    floor_core::http::router(core)
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
        .merge(floor_identity::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_identity::http::public_router(identity))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = app
        .clone()
        .oneshot(
            req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ask_then_triage(db: PgPool) {
    let app = app(db.clone());

    // The landing page's form: no sign-in.
    let (status, _) = call(
        &app,
        Method::POST,
        "/feature-requests",
        None,
        Some(json!({
            "title": "A dark console theme",
            "detail": "It would help at night.",
            "email": "Maya@Example.com",
            "name": "Maya Chen"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // A bad address or a missing title is refused with what to fix.
    let (status, body) = call(
        &app,
        Method::POST,
        "/feature-requests",
        None,
        Some(json!({ "title": "x", "email": "nope" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, _) = call(
        &app,
        Method::POST,
        "/feature-requests",
        None,
        Some(json!({ "title": " ", "email": "maya@example.com" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A super admin sees it (the address normalised) and counts it.
    let (status, list) = call(
        &app,
        Method::GET,
        "/admin/feature-requests",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["new"], 1);
    assert_eq!(list["requests"][0]["email"], "maya@example.com");
    let id = list["requests"][0]["id"].as_str().unwrap().to_owned();

    // Triaging: a status and a note, kept together.
    let (status, one) = call(
        &app,
        Method::PATCH,
        &format!("/admin/feature-requests/{id}"),
        Some(ADMIN),
        Some(json!({ "status": "planned", "note": "Next release." })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["status"], "planned");
    assert_eq!(one["note"], "Next release.");
    let (_, list) = call(
        &app,
        Method::GET,
        "/admin/feature-requests?status=planned",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(list["requests"].as_array().unwrap().len(), 1);
    // A status that isn't one is refused.
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/admin/feature-requests/{id}"),
        Some(ADMIN),
        Some(json!({ "status": "maybe" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_super_admins_triage(db: PgPool) {
    let app = app(db.clone());
    let (status, _) = call(&app, Method::GET, "/admin/feature-requests", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
