//! Cargo's and npm's registries against a real Postgres (`DATABASE_URL`): publishing, reading
//! back, refusing a version twice, yanking, and who may do what.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine as _;
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState};
use floor_packages::PackagesState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn app(db: PgPool) -> Router {
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let s = PackagesState {
        db,
        identity,
        public_url: "http://floor.test".into(),
        npm_scopes: vec!["@inlights".into()],
    };
    floor_packages::http::registries(s.clone())
        .nest("/v1", floor_packages::http::operator_router(s))
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    auth: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        req = req.header("authorization", a);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

fn json_of(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap_or(Value::Null)
}

fn cargo_publish_body(name: &str, vers: &str, file: &[u8]) -> Vec<u8> {
    let meta =
        json!({"name": name, "vers": vers, "deps": [], "features": {}, "description": "test"})
            .to_string();
    let mut body = (meta.len() as u32).to_le_bytes().to_vec();
    body.extend_from_slice(meta.as_bytes());
    body.extend_from_slice(&(file.len() as u32).to_le_bytes());
    body.extend_from_slice(file);
    body
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn cargo_registry(db: PgPool) {
    let app = app(db);
    // Cargo sends its token bare.
    let auth = Some(ADMIN);

    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/cargo/config.json",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "nothing without a token");
    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/cargo/config.json",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body)["auth-required"], true);

    let put = |vers: &str, file: &'static [u8]| {
        send(
            &app,
            Method::PUT,
            "/packages/cargo/api/v1/crates/new",
            auth,
            cargo_publish_body("Floor-SDK", vers, file),
        )
    };
    let (status, body) = put("0.1.0", b"first").await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let (status, _) = put("0.2.0", b"second").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = put("0.1.0", b"again").await;
    assert_eq!(status, StatusCode::CONFLICT, "a version is published once");
    assert!(String::from_utf8_lossy(&body).contains("errors"));
    // `floor_sdk` counts as the same name.
    let (status, _) = send(
        &app,
        Method::PUT,
        "/packages/cargo/api/v1/crates/new",
        auth,
        cargo_publish_body("floor_sdk", "9.0.0", b"x"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/cargo/fl/oo/floor-sdk",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let lines: Vec<Value> = String::from_utf8_lossy(&body)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["vers"], "0.1.0");
    assert_eq!(lines[0]["name"], "floor-sdk");
    let (status, file) = send(
        &app,
        Method::GET,
        "/packages/cargo/api/v1/crates/floor-sdk/0.1.0/download",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file, b"first");
    assert_eq!(
        lines[0]["cksum"],
        hex_sha256(b"first"),
        "the index's checksum is the file's"
    );

    // Yanked: still in the index (lockfiles keep working), marked.
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/packages/cargo/api/v1/crates/floor-sdk/0.2.0/yank",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = send(
        &app,
        Method::GET,
        "/packages/cargo/fl/oo/floor-sdk",
        auth,
        vec![],
    )
    .await;
    assert!(String::from_utf8_lossy(&body).contains("\"yanked\":true"));

    // The console's view: the latest that isn't yanked.
    let (_, body) = send(
        &app,
        Method::GET,
        "/v1/packages",
        Some(&format!("Bearer {ADMIN}")),
        vec![],
    )
    .await;
    let list = json_of(&body);
    assert_eq!(list[0]["name"], "floor-sdk");
    assert_eq!(list[0]["latest"], "0.1.0");
    assert_eq!(list[0]["versions"], 2);
}

fn hex_sha256(b: &[u8]) -> String {
    use sha2::Digest as _;
    let d = sha2::Sha256::digest(b);
    d.iter().map(|x| format!("{x:02x}")).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn npm_registry(db: PgPool) {
    let app = app(db);
    let auth = Some(format!("Bearer {ADMIN}"));
    let auth = auth.as_deref();
    let tgz = b"fake tarball bytes".to_vec();
    let publish = |name: &str, version: &str| {
        json!({
            "name": name,
            "description": "test",
            "dist-tags": {"latest": version},
            "versions": {version: {"name": name, "version": version, "dist": {}}},
            "_attachments": {"sdk.tgz": {"data": base64::engine::general_purpose::STANDARD.encode(&tgz)}},
        })
        .to_string()
        .into_bytes()
    };
    let (status, body) = send(
        &app,
        Method::PUT,
        "/packages/npm/@inlights%2fsdk",
        auth,
        publish("@inlights/sdk", "1.0.0"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let (status, _) = send(
        &app,
        Method::PUT,
        "/packages/npm/@inlights%2fsdk",
        auth,
        publish("@inlights/sdk", "1.0.0"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Only the scopes Floor owns.
    let (status, _) = send(
        &app,
        Method::PUT,
        "/packages/npm/react",
        auth,
        publish("react", "99.0.0"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/npm/@inlights%2fsdk",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let doc = json_of(&body);
    assert_eq!(doc["dist-tags"]["latest"], "1.0.0");
    let dist = &doc["versions"]["1.0.0"]["dist"];
    assert_eq!(
        dist["tarball"],
        "http://floor.test/packages/npm/@inlights/sdk/-/sdk-1.0.0.tgz"
    );
    assert!(dist["integrity"].as_str().unwrap().starts_with("sha512-"));
    let (status, file) = send(
        &app,
        Method::GET,
        "/packages/npm/@inlights/sdk/-/sdk-1.0.0.tgz",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file, tgz);
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/npm/@inlights%2fsdk",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = send(
        &app,
        Method::GET,
        "/v1/packages/npm/@inlights%2Fsdk",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let detail = json_of(&body);
    assert_eq!(detail["versions"][0]["version"], "1.0.0");
    assert!(
        detail["install"]
            .as_str()
            .unwrap()
            .contains("@inlights:registry=")
    );
}
