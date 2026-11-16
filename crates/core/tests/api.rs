//! Admin API tests against a real Postgres. Needs `DATABASE_URL` pointing at a server where
//! the user may create databases (`#[sqlx::test]` makes a fresh one per test), e.g. the dev
//! compose Postgres: `postgres://floor:floor@localhost:5432/floor`.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::{ErrorBody, Project, SecretInfo};
use floor_core::{CoreState, MIGRATOR, SecretBox, secrets};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

fn secret_box() -> SecretBox {
    // base64 of 32 x 0x07
    SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap()
}

fn app(db: PgPool) -> Router {
    floor_core::http::router(CoreState {
        db,
        secrets: secret_box(),
    })
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn project_lifecycle(db: PgPool) {
    let app = app(db);

    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(json!({
            "slug": "sl",
            "name": "Street Lights",
            "hostnames": ["Street-Lights.inlights.ai.", "street-lights.inlights.ai"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let created: Project = serde_json::from_value(body).unwrap();
    assert_eq!(created.slug, "sl");
    assert_eq!(created.hostnames, vec!["street-lights.inlights.ai"]);

    let (status, body) = call(&app, Method::GET, "/projects", None).await;
    assert_eq!(status, StatusCode::OK);
    let all: Vec<Project> = serde_json::from_value(body).unwrap();
    assert_eq!(all, vec![created.clone()]);

    let (status, body) = call(
        &app,
        Method::PATCH,
        "/projects/sl",
        Some(json!({ "name": "Smart Street Lights", "hostnames": ["sl.inlights.ai"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let updated: Project = serde_json::from_value(body).unwrap();
    assert_eq!(updated.name, "Smart Street Lights");
    assert_eq!(updated.hostnames, vec!["sl.inlights.ai"]);
    assert!(updated.updated_at >= created.updated_at);
    assert_eq!(updated.color, None);

    // A colour is set, kept when other fields change, refused when it isn't #rrggbb, and
    // cleared with "".
    let patch = |body| call(&app, Method::PATCH, "/projects/sl", Some(body));
    let (status, body) = patch(json!({ "color": "#DC6803" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["color"], "#dc6803");
    let (_, body) = patch(json!({ "name": "Street lights" })).await;
    assert_eq!(body["color"], "#dc6803");
    let (status, _) = patch(json!({ "color": "orange" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, body) = patch(json!({ "color": "" })).await;
    assert_eq!(body["color"], Value::Null);

    // An environment is a project of its own under it, at staging.<each address>.
    let env = |body| call(&app, Method::POST, "/projects/sl/environments", Some(body));
    let (status, body) = env(json!({ "name": "Staging" })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let staging: Project = serde_json::from_value(body).unwrap();
    assert_eq!(staging.slug, "sl-staging");
    assert_eq!(staging.parent.as_deref(), Some("sl"));
    assert_eq!(staging.environment, "staging");
    assert_eq!(staging.name, "Street lights");
    assert_eq!(staging.hostnames, vec!["staging.sl.inlights.ai"]);
    let (status, _) = env(json!({ "name": "staging" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "one staging per project");
    let (status, _) = env(json!({ "name": "production" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects/sl-staging/environments",
        Some(json!({ "name": "qa" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no environments of environments"
    );
    let (status, _) = call(&app, Method::DELETE, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "its environments go first");
    let (status, _) = call(&app, Method::DELETE, "/projects/sl-staging", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = call(&app, Method::DELETE, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, Method::GET, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let err: ErrorBody = serde_json::from_value(body).unwrap();
    assert_eq!(err.error.code, "not_found");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn conflicts_and_validation(db: PgPool) {
    let app = app(db);
    let create = |slug: &str, host: &str| json!({ "slug": slug, "name": "X", "hostnames": [host] });

    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("sac", "a.inlights.ai")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("sac", "b.inlights.ai")),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Hostname already routed to `sac`; the failed insert must not leave a half-made project.
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("stc", "a.inlights.ai")),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::GET, "/projects/stc", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for bad in [create("S", "c.inlights.ai"), create("ok", "not a host")] {
        let (status, body) = call(&app, Method::POST, "/projects", Some(bad)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn secrets_are_write_only_and_versioned(db: PgPool) {
    let app = app(db.clone());
    call(
        &app,
        Method::POST,
        "/projects",
        Some(json!({ "slug": "sac", "name": "SAC" })),
    )
    .await;

    let (status, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/OPENWA_API_KEY",
        Some(json!({ "value": "first" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert_eq!(info.version, 1);

    let (_, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/OPENWA_API_KEY",
        Some(json!({ "value": "second" })),
    )
    .await;
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert_eq!(info.version, 2);

    let (status, body) = call(&app, Method::GET, "/projects/sac/secrets", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.to_string().contains("second"),
        "list must never return values"
    );
    let list: Vec<SecretInfo> = serde_json::from_value(body).unwrap();
    assert_eq!(list.len(), 1);

    // Stored encrypted, readable only through `reveal`.
    let raw: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM core.secrets")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!raw.windows(6).any(|w| w == b"second"));
    let project_id = floor_core::projects::id_for_slug(&db, "sac").await.unwrap();
    let value = secrets::reveal(&db, &secret_box(), project_id, "OPENWA_API_KEY")
        .await
        .unwrap();
    assert_eq!(value.as_deref(), Some("second"));

    let (status, _) = call(
        &app,
        Method::DELETE,
        "/projects/sac/secrets/OPENWA_API_KEY",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/projects/sac/secrets/OPENWA_API_KEY",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/lowercase",
        Some(json!({ "value": "x" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
