//! Project databases and caches against a real Postgres (`DATABASE_URL`, as a superuser) and,
//! when `VALKEY_URL` is set, a real Valkey (as its `default` user).
//!
//! Databases and Valkey users are server-wide, so every test uses fresh project slugs and
//! removes what it made.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use floor_api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_data::{DataConfig, DataState};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    let server = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let valkey = std::env::var("VALKEY_URL").ok();
    let data = DataState::new(
        db.clone(),
        secrets.clone(),
        DataConfig {
            postgres_url: &server,
            postgres_host: None,
            valkey_url: valkey.as_deref(),
            valkey_host: None,
        },
    )
    .unwrap();
    let project_api = floor_data::http::project_router(data.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .merge(floor_identity::http::operator_router(identity.clone()))
        .merge(floor_data::http::operator_router(data))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(project_api);
    Router::new()
        .merge(floor_identity::oidc::router(identity))
        .nest("/v1", v1)
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let res = app
        .clone()
        .oneshot(b.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A slug no other test run uses, e.g. `t3f9a0c1d`.
fn fresh_slug() -> String {
    let id = Uuid::now_v7().simple().to_string();
    format!("t{}", &id[id.len() - 8..])
}

async fn project(db: &PgPool) -> String {
    let slug = fresh_slug();
    floor_core::projects::create(
        db,
        CreateProject {
            slug: slug.clone(),
            name: "Test".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    slug
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn database_lifecycle(db: PgPool) {
    let app = app(db.clone());
    let slug = project(&db).await;
    let base = format!("/v1/projects/{slug}/database");

    let (status, body) = call(
        &app,
        Method::POST,
        &base,
        Some(ADMIN),
        json!({ "extensions": ["pg_trgm", "plpython3u"] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let (status, body) = call(
        &app,
        Method::POST,
        &base,
        Some(ADMIN),
        json!({ "extensions": ["pg_trgm"], "connection_limit": 5 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["name"], slug.as_str());
    assert_eq!(body["role"], format!("{slug}_app"));
    assert_eq!(body["present"], true);
    assert_eq!(body["extensions"], json!(["pg_trgm"]));

    let (status, _) = call(&app, Method::POST, &base, Some(ADMIN), json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The project role owns its database and has the extension it asked for.
    let (status, conn) = call(
        &app,
        Method::GET,
        &format!("{base}/connection"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{conn}");
    let url = conn["url"].as_str().unwrap().to_owned();
    let mut c = PgConnection::connect(&url).await.unwrap();
    sqlx::raw_sql("CREATE TABLE readings (id bigint PRIMARY KEY, note text)")
        .execute(&mut c)
        .await
        .unwrap();
    let sim: f32 = sqlx::query_scalar("SELECT similarity('street', 'streets')")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert!(sim > 0.5);
    let is_super: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert!(!is_super);
    c.close().await.unwrap();

    // ...but can't reach Floor's own database.
    let floor_db: String = sqlx::query_scalar("SELECT current_database()::text")
        .fetch_one(&db)
        .await
        .unwrap();
    let elsewhere = url.rsplit_once('/').unwrap().0.to_owned() + "/" + &floor_db;
    assert!(PgConnection::connect(&elsewhere).await.is_err());

    // A project with a database can't be deleted.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{slug}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Rotating the password retires the old one.
    let (status, rotated) = call(
        &app,
        Method::POST,
        &format!("{base}/rotate-password"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(PgConnection::connect(&url).await.is_err());
    let c = PgConnection::connect(rotated["url"].as_str().unwrap())
        .await
        .unwrap();
    c.close().await.unwrap();

    let (status, _) = call(&app, Method::DELETE, &base, Some(ADMIN), json!(null)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("{base}?confirm={slug}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, &base, Some(ADMIN), json!(null)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)
             OR EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1 || '_app')",
    )
    .bind(&slug)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(!left);
}

async fn service_token(app: &Router, slug: &str) -> String {
    let client_id = format!("{slug}-backend");
    let (status, body) = call(
        app,
        Method::POST,
        &format!("/v1/projects/{slug}/clients"),
        Some(ADMIN),
        json!({ "client_id": client_id, "name": "Backend", "kind": "service" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let secret = body["secret"].as_str().unwrap();
    let req = Request::builder()
        .method(Method::POST)
        .uri("/oauth/token")
        .header("content-type", "application/x-www-form-urlencoded")
        .header(
            "authorization",
            format!("Basic {}", STANDARD.encode(format!("{client_id}:{secret}"))),
        )
        .body(Body::from("grant_type=client_credentials"))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["access_token"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn service_tokens_reach_only_their_project(db: PgPool) {
    let app = app(db.clone());
    let mine = project(&db).await;
    let other = project(&db).await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{mine}/database"),
        Some(ADMIN),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = service_token(&app, &mine).await;

    let (status, conn) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/database/connection"),
        Some(&token),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{conn}");
    assert_eq!(conn["namespace"], mine.as_str());

    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{other}/database/connection"),
        Some(&token),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Operator routes don't take service tokens.
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/database"),
        Some(&token),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/database/connection"),
        Some("not-a-token"),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Deleting the client cuts its tokens off at once.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{mine}/clients/{mine}-backend"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/database/connection"),
        Some(&token),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{mine}/database?confirm={mine}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn cache_lifecycle(db: PgPool) {
    if std::env::var("VALKEY_URL").is_err() {
        eprintln!("VALKEY_URL not set; skipping");
        return;
    }
    let app = app(db.clone());
    let slug = project(&db).await;
    let other = project(&db).await;
    let base = format!("/v1/projects/{slug}/cache");

    let (status, body) = call(&app, Method::POST, &base, Some(ADMIN), json!(null)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["key_prefix"], format!("{slug}:"));
    assert_eq!(body["present"], true);

    let (status, conn) = call(
        &app,
        Method::GET,
        &format!("{base}/connection"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let client = redis::Client::open(conn["url"].as_str().unwrap()).unwrap();
    let mut c = client.get_multiplexed_async_connection().await.unwrap();
    let key = format!("{slug}:greeting");
    redis::cmd("SET")
        .arg(&key)
        .arg("hello")
        .query_async::<()>(&mut c)
        .await
        .unwrap();
    // Other prefixes, other channels and admin commands are refused.
    for (cmd, args) in [
        ("SET", vec![format!("{other}:x"), "1".into()]),
        ("PUBLISH", vec![format!("{other}:events"), "hi".into()]),
        ("FLUSHALL", vec![]),
        ("KEYS", vec!["*".into()]),
        ("CONFIG", vec!["GET".into(), "*".into()]),
    ] {
        let r = redis::cmd(cmd)
            .arg(&args)
            .query_async::<redis::Value>(&mut c)
            .await;
        assert!(r.is_err(), "{cmd} should be refused");
    }

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("{base}?confirm={slug}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The user and its keys are gone.
    let admin = redis::Client::open(std::env::var("VALKEY_URL").unwrap()).unwrap();
    let mut a = admin.get_multiplexed_async_connection().await.unwrap();
    let exists: i64 = redis::cmd("EXISTS")
        .arg(&key)
        .query_async(&mut a)
        .await
        .unwrap();
    assert_eq!(exists, 0);
    let users: Vec<String> = redis::cmd("ACL")
        .arg("USERS")
        .query_async(&mut a)
        .await
        .unwrap();
    assert!(!users.contains(&slug));
}
