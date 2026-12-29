//! The GitHub App against a fake GitHub that records every call (`DATABASE_URL` and `S3_*`;
//! skipped without S3): a push to the staging branch deploys the staging environment and
//! reports a check run and a GitHub deployment named after it, with statuses; webhooks are
//! signed, and a closed pull request has no previews to remove. Listing the App's
//! repositories needs only `DATABASE_URL`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_data::blob::BlobConfig;
use floor_deploys::github::GithubApp;
use floor_deploys::{DeploysConfig, DeploysState};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState, require_deployer, require_operator};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use rsa::pkcs1v15::SigningKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::traits::PublicKeyParts;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const AUDIENCE: &str = "http://floor.test";
const SECRET: &str = "webhook-secret-for-tests";

/// (method, path, authorization, body)
type Call = (String, String, String, Value);

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<Call>>,
    jwks: Mutex<Value>,
}

async fn github(
    State(f): State<Arc<Fake>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = uri.path().to_owned();
    if path == "/.well-known/jwks" {
        return axum::Json(f.jwks.lock().unwrap().clone()).into_response();
    }
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    f.calls
        .lock()
        .unwrap()
        .push((method.to_string(), path.clone(), auth, v));
    // Branches' files: acme/plain is built for Floor only on staging, in a folder
    // (backend/floor.toml); every other repository has a floor.toml at its root.
    if path.contains("/git/trees/") {
        let tree = match path.as_str() {
            "/repos/acme/plain/git/trees/staging" => {
                json!([{"path": "backend", "type": "tree"}, {"path": "backend/floor.toml", "type": "blob"}])
            }
            "/repos/acme/plain/git/trees/main" => {
                json!([{"path": "README.md", "type": "blob"}])
            }
            _ => json!([{"path": "floor.toml", "type": "blob"}]),
        };
        return axum::Json(json!({"tree": tree, "truncated": false})).into_response();
    }
    if path == "/repos/acme/plain/contents/backend/floor.toml" {
        let text = "project = \"sl\"\n\n[backend]\nmount = \"lights.example.com/api\"\nmemory_mb = 256\n\n\
                    [[sites]]\nname = \"dashboard\"\ndir = \"web/dist\"\nhostname = \"lights.example.com\"\n\n\
                    [[apps]]\nname = \"alerts\"\ndir = \"alerts\"\nrun = \"./alerts\"\nsoon = true\n";
        // Wrapped, as GitHub wraps it.
        let b64 = base64::engine::general_purpose::STANDARD.encode(text);
        let wrapped: Vec<&str> = b64
            .as_bytes()
            .chunks(60)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect();
        return axum::Json(json!({"encoding": "base64", "content": wrapped.join("\n")}))
            .into_response();
    }
    if path == "/repos/acme/plain" {
        return axum::Json(json!({"full_name": "acme/plain", "default_branch": "main"}))
            .into_response();
    }
    if path == "/repos/acme/plain/branches" {
        return axum::Json(json!([
            {"name": "staging", "commit": {"sha": "b2"}},
            {"name": "main", "commit": {"sha": "a1"}},
        ]))
        .into_response();
    }
    let answer = if path.ends_with("/installation") {
        json!({"id": 77})
    } else if path.ends_with("/access_tokens") {
        json!({"token": "ghs_test", "expires_at": "2099-01-01T00:00:00Z"})
    } else if path.ends_with("/check-runs") {
        json!({"id": 1001})
    } else if path.ends_with("/deployments") {
        json!({"id": 2001})
    } else if path.ends_with("/comments") && method == Method::POST {
        json!({"id": 3001})
    } else {
        json!({})
    };
    axum::Json(answer).into_response()
}

fn s3_env() -> Option<[String; 5]> {
    let get = |k: &str| std::env::var(k).ok();
    Some([
        get("S3_ENDPOINT")?,
        get("S3_REGION").unwrap_or_else(|| "auto".into()),
        get("S3_BUCKET")?,
        get("S3_ACCESS_KEY_ID")?,
        get("S3_SECRET_ACCESS_KEY")?,
    ])
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, String)],
    body: Body,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, v);
    }
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn site(body: &str) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut h = tar::Header::new_gnu();
    h.set_size(body.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    tar.append_data(&mut h, "index.html", body.as_bytes())
        .unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256={hex}")
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn reports_to_github_for_an_environment(db: PgPool) {
    let Some(s3) = s3_env() else {
        eprintln!("skipped: S3_* not set");
        return;
    };
    let root = format!("g{}", &Uuid::now_v7().simple().to_string()[20..]);
    let prod_host = format!("dash.{root}.test");
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: root.clone(),
            name: "GitHub test".into(),
            hostnames: vec![prod_host.clone()],
        },
    )
    .await
    .unwrap();
    // The staging environment, which the staging branch deploys.
    let slug = floor_core::projects::create_environment(
        &db,
        &root,
        floor::api::CreateEnvironment {
            name: "staging".into(),
            hostnames: None,
        },
        None,
    )
    .await
    .unwrap()
    .slug;

    // One fake GitHub: Actions' OIDC keys and the REST API.
    let fake = Arc::new(Fake::default());
    let oidc_key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048).unwrap();
    let public = oidc_key.to_public_key();
    *fake.jwks.lock().unwrap() = json!({"keys": [{"kty": "RSA", "kid": "k1", "alg": "RS256",
        "n": URL_SAFE_NO_PAD.encode(public.n().to_bytes_be()), "e": URL_SAFE_NO_PAD.encode(public.e().to_bytes_be())}]});
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gh = format!("http://{}", l.local_addr().unwrap());
    let router = Router::new().fallback(github).with_state(fake.clone());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    let app_key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048).unwrap();
    let app_pem =
        rsa::pkcs1::EncodeRsaPrivateKey::to_pkcs1_pem(&app_key, rsa::pkcs8::LineEnding::LF)
            .unwrap();

    let secrets = SecretBox::from_base64(KEY).unwrap();
    let url = std::env::var("DATABASE_URL").unwrap();
    let data = floor_data::DataState::new(
        db.clone(),
        secrets.clone(),
        floor_data::DataConfig {
            postgres_url: &url,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: Some(BlobConfig {
                endpoint: &s3[0],
                public_endpoint: None,
                region: &s3[1],
                bucket: &s3[2],
                access_key_id: &s3[3],
                secret_access_key: &s3[4],
                path_style: true,
                provider: "test",
            }),
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        AUDIENCE,
    );
    floor_identity::keys::ensure_active(&db, &secrets)
        .await
        .unwrap();
    let gateway = GatewayState::new(
        db.clone(),
        secrets.clone(),
        GatewayConfig::off("http://127.0.0.1:1".into()),
    )
    .unwrap();
    let deploys = DeploysState::new(
        db.clone(),
        secrets.clone(),
        DeploysConfig {
            github_issuer: gh.clone(),
            github_audience: AUDIENCE.into(),
            apps: false,
            ..DeploysConfig::default()
        },
        identity.clone(),
        data,
        gateway,
    )
    .unwrap()
    .with_github(GithubApp::new(42, &app_pem, SECRET, &gh).unwrap());
    deploys.start().await.unwrap();
    let app = Router::new().nest(
        "/v1",
        Router::new()
            .nest("/admin", floor_deploys::http::admin_router(deploys.clone()))
            .merge(floor_deploys::http::operator_router(deploys.clone()))
            .layer(axum::middleware::from_fn_with_state(
                identity.clone(),
                require_operator,
            ))
            .merge(floor_deploys::http::deployer_router(deploys.clone()).layer(
                axum::middleware::from_fn_with_state(identity.clone(), require_deployer),
            ))
            .merge(floor_deploys::http::public_router(deploys.clone())),
    );
    let admin = [
        ("authorization", format!("Bearer {ADMIN}")),
        ("content-type", "application/json".into()),
    ];

    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/repos"),
        &admin,
        Body::from(json!({"repository": "acme/dash", "production_branch": "staging"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // Only a repository built for Floor (a floor.toml on the branch) may be linked.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/repos"),
        &admin,
        Body::from(json!({"repository": "acme/plain", "production_branch": "main"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body.to_string().contains("no floor.toml on main"), "{body}");
    // New project offers the branches, the default first, and which are built for Floor.
    let (status, b) = call(
        &app,
        Method::GET,
        "/v1/github/repositories/acme/plain/branches",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["default_branch"], "main");
    assert_eq!(
        b["branches"],
        json!([
            {"name": "main", "floor_toml": false},
            {"name": "staging", "floor_toml": true},
        ])
    );
    // Picking a branch fills New project in from its floor.toml: the project, and what it
    // deploys. A key this Floor doesn't know (`soon`) is the CLI's business, not a problem here.
    let (status, f) = call(
        &app,
        Method::GET,
        "/v1/github/repositories/acme/plain/floor-toml?branch=staging",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{f}");
    assert_eq!(f["path"], "backend/floor.toml");
    assert_eq!(f["project"], "sl");
    assert_eq!(f["problem"], Value::Null);
    assert_eq!(
        f["targets"],
        json!([
            {"name": "api", "kind": "backend", "hostname": "lights.example.com/api", "dir": null, "memory_mb": 256},
            {"name": "dashboard", "kind": "site", "hostname": "lights.example.com", "dir": "web/dist", "memory_mb": null},
            {"name": "alerts", "kind": "app", "hostname": null, "dir": "alerts", "memory_mb": null},
        ])
    );
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/github/repositories/acme/plain/floor-toml?branch=main",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A floor.toml in a folder (backend/floor.toml) counts: staging links.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/repos"),
        &admin,
        Body::from(json!({"repository": "acme/plain", "production_branch": "staging"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // A push to staging signs in (naming the project in floor.toml) and deploys staging.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let claims = json!({"iss": gh, "aud": AUDIENCE, "iat": now, "exp": now + 300,
        "repository": "acme/dash", "ref": "refs/heads/staging", "event_name": "push"});
    let h = URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "kid": "k1"}).to_string());
    let c = URL_SAFE_NO_PAD.encode(claims.to_string());
    let sig = SigningKey::<rsa::sha2::Sha256>::new(oidc_key).sign(format!("{h}.{c}").as_bytes());
    let oidc = format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()));
    let (_, t) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        &[("content-type", "application/json".into())],
        Body::from(json!({"project": root, "token": oidc}).to_string()),
    )
    .await;
    assert_eq!(t["project"], slug.as_str(), "{t}");
    let ci = [
        (
            "authorization",
            format!("Bearer {}", t["token"].as_str().unwrap()),
        ),
        ("content-type", "application/json".into()),
    ];
    let (status, d) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/deployments"),
        &ci,
        Body::from(
            json!({"target": {"name": "dash", "kind": "site", "hostname": prod_host},
            "environment": "production", "branch": "staging",
            "commit": "abcdef1234567", "ci_url": "https://github.test/run/9"})
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let id = d["id"].as_str().unwrap().to_owned();
    let (status, d) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/deployments/{id}/site"),
        &[ci[0].clone()],
        Body::from(site("<h1>staging</h1>")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{d}");

    // GitHub hears about it (in the background).
    let saw = |f: &dyn Fn(&Call) -> bool| fake.calls.lock().unwrap().iter().any(f);
    for _ in 0..100 {
        if saw(&|(_, p, _, v)| p.contains("/check-runs") && v["conclusion"] == "success")
            && saw(&|(_, p, _, v)| p.ends_with("/statuses") && v["state"] == "success")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let calls = fake.calls.lock().unwrap().clone();
    // The App's JWT finds the installation; the installation token does the rest.
    let (_, _, auth, _) = calls
        .iter()
        .find(|c| c.1 == "/repos/acme/dash/installation")
        .expect("installation lookup");
    assert!(auth.starts_with("Bearer ey"));
    let created = calls
        .iter()
        .find(|c| c.0 == "POST" && c.1 == "/repos/acme/dash/check-runs")
        .expect("check run");
    assert_eq!(created.2, "Bearer ghs_test");
    assert_eq!(created.3["name"], "Floor · dash");
    assert_eq!(created.3["head_sha"], "abcdef1234567");
    // Reports run in the background: one check run and deployment, never two, and no
    // pull-request comment.
    let posts = |p: &str| calls.iter().filter(|c| c.0 == "POST" && c.1 == p).count();
    assert_eq!(posts("/repos/acme/dash/check-runs"), 1);
    assert_eq!(posts("/repos/acme/dash/deployments"), 1);
    assert!(!calls.iter().any(|c| c.1.contains("/comments")));
    let done = calls
        .iter()
        .find(|c| c.1.contains("/check-runs") && c.3["conclusion"] == "success")
        .expect("completed check");
    assert_eq!(done.3["details_url"], format!("http://staging.{prod_host}"));
    let dep = calls
        .iter()
        .find(|c| c.1 == "/repos/acme/dash/deployments")
        .expect("GitHub deployment");
    assert_eq!(dep.3["environment"], "Staging (dash)");
    assert_eq!(dep.3["transient_environment"], false);
    assert_eq!(dep.3["production_environment"], false);
    assert!(
        calls
            .iter()
            .any(|c| c.1.ends_with("/deployments/2001/statuses")
                && c.3["state"] == "success"
                && c.3["log_url"] == "https://github.test/run/9")
    );
    drop(calls);

    // The webhook: a bad signature is refused; a closed pull request has nothing to remove.
    let payload =
        json!({"action": "closed", "number": 4, "repository": {"full_name": "Acme/dash"}})
            .to_string();
    let hook = |sig: String| {
        vec![
            ("x-github-event", "pull_request".to_owned()),
            ("x-hub-signature-256", sig),
            ("content-type", "application/json".into()),
        ]
    };
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/github/webhook",
        &hook(sign("wrong", payload.as_bytes())),
        Body::from(payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, r) = call(
        &app,
        Method::POST,
        "/v1/github/webhook",
        &hook(sign(SECRET, payload.as_bytes())),
        Body::from(payload),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["ignored"], "no previews to remove");
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/deployments/{id}"),
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(d["status"], "ready");

    // Installations: removing the repo from the App forgets its installation.
    let payload = json!({"action": "removed", "installation": {"id": 77},
        "repositories_removed": [{"full_name": "acme/dash"}]})
    .to_string();
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/github/webhook",
        &[
            ("x-github-event", "installation_repositories".into()),
            ("x-hub-signature-256", sign(SECRET, payload.as_bytes())),
        ],
        Body::from(payload),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let inst: Option<i64> = sqlx::query_scalar(
        "SELECT installation_id FROM deploys.repos WHERE repository = 'acme/dash'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(inst, None);
}

/// A fake GitHub for listing: two installations, one of which GitHub refuses a token for.
async fn listing(
    State(f): State<Arc<Fake>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> (StatusCode, axum::Json<Value>) {
    let path = uri.path().to_owned();
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    f.calls.lock().unwrap().push((
        method.to_string(),
        uri.to_string(),
        auth.clone(),
        Value::Null,
    ));
    let repo = |name: &str, private: bool, pushed: &str| json!({"full_name": name, "private": private, "pushed_at": pushed, "default_branch": "main"});
    let (status, answer) = match (method.as_str(), path.as_str()) {
        ("GET", "/app") => (
            StatusCode::OK,
            json!({"html_url": "https://github.test/apps/floor"}),
        ),
        ("GET", "/app/installations") => (
            StatusCode::OK,
            json!([
                {"id": 78, "account": {"login": "zeta", "type": "User"}},
                {"id": 77, "account": {"login": "Acme", "type": "Organization"},
                 "html_url": "https://github.test/organizations/Acme/settings/installations/77"},
            ]),
        ),
        ("POST", "/app/installations/77/access_tokens") => {
            (StatusCode::CREATED, json!({"token": "ghs_77"}))
        }
        ("POST", "/app/installations/78/access_tokens") => (
            StatusCode::FORBIDDEN,
            json!({"message": "This installation has been suspended"}),
        ),
        ("GET", "/installation/repositories") if auth == "Bearer ghs_77" => (
            StatusCode::OK,
            json!({"total_count": 3, "repositories": [
                repo("Acme/safer", true, "2026-11-01T10:00:00Z"),
                repo("Acme/street-lights", true, "2026-11-12T10:00:00Z"),
                repo("Acme/dash", false, "2026-11-10T10:00:00Z"),
            ]}),
        ),
        ("GET", "/repos/Acme/street-lights/git/trees/main") => (
            StatusCode::OK,
            json!({"tree": [{"path": "floor.toml", "type": "blob"}], "truncated": false}),
        ),
        _ => (StatusCode::NOT_FOUND, json!({"message": "Not Found"})),
    };
    (status, axum::Json(answer))
}

/// Deploys' operator and deployer routes without S3 (nothing here stores files).
fn operator_routes(db: &PgPool, github: Option<GithubApp>) -> Router {
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let url = std::env::var("DATABASE_URL").unwrap();
    let data = floor_data::DataState::new(
        db.clone(),
        secrets.clone(),
        floor_data::DataConfig {
            postgres_url: &url,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: None,
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        AUDIENCE,
    );
    let gateway = GatewayState::new(
        db.clone(),
        secrets.clone(),
        GatewayConfig::off("http://127.0.0.1:1".into()),
    )
    .unwrap();
    let mut deploys = DeploysState::new(
        db.clone(),
        secrets,
        DeploysConfig {
            apps: false,
            ..DeploysConfig::default()
        },
        identity.clone(),
        data,
        gateway,
    )
    .unwrap();
    if let Some(g) = github {
        deploys = deploys.with_github(g);
    }
    Router::new().nest(
        "/v1",
        Router::new()
            .nest("/admin", floor_deploys::http::admin_router(deploys.clone()))
            .merge(floor_deploys::http::operator_router(deploys.clone()))
            .layer(axum::middleware::from_fn_with_state(
                identity.clone(),
                require_operator,
            ))
            .merge(floor_deploys::http::deployer_router(deploys).layer(
                axum::middleware::from_fn_with_state(identity, require_deployer),
            )),
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn repositories_without_the_app(db: PgPool) {
    let app = operator_routes(&db, None);
    let admin = [("authorization", format!("Bearer {ADMIN}"))];
    let (status, r) = call(
        &app,
        Method::GET,
        "/v1/github/repositories",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        r,
        json!({"configured": false, "install_url": null, "accounts": []})
    );
    // Operators only.
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/github/repositories",
        &[],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn lists_the_apps_repositories(db: PgPool) {
    let slug = format!("g{}", &Uuid::now_v7().simple().to_string()[20..]);
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: slug.clone(),
            name: "Listing test".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    // dash's main deploys to the project, and its staging branch to the staging environment.
    let staging = floor_core::projects::create_environment(
        &db,
        &slug,
        floor::api::CreateEnvironment {
            name: "staging".into(),
            hostnames: Some(vec![]),
        },
        None,
    )
    .await
    .unwrap();
    for (project, branch) in [(staging.slug.as_str(), "staging"), (slug.as_str(), "main")] {
        sqlx::query(
            "INSERT INTO deploys.repos (project_id, repository, production_branch)
             SELECT id, 'acme/dash', $2 FROM core.projects WHERE slug = $1",
        )
        .bind(project)
        .bind(branch)
        .execute(&db)
        .await
        .unwrap();
    }

    let fake = Arc::new(Fake::default());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gh = format!("http://{}", l.local_addr().unwrap());
    let router = Router::new().fallback(listing).with_state(fake.clone());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048).unwrap();
    let pem =
        rsa::pkcs1::EncodeRsaPrivateKey::to_pkcs1_pem(&key, rsa::pkcs8::LineEnding::LF).unwrap();
    let app = operator_routes(&db, Some(GithubApp::new(42, &pem, SECRET, &gh).unwrap()));
    let admin = [("authorization", format!("Bearer {ADMIN}"))];

    let (status, r) = call(
        &app,
        Method::GET,
        "/v1/github/repositories",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["configured"], true);
    assert_eq!(
        r["install_url"],
        "https://github.test/apps/floor/installations/new"
    );
    let accounts = r["accounts"].as_array().unwrap();
    // By login, whatever its case.
    assert_eq!(accounts[0]["login"], "Acme");
    assert_eq!(accounts[0]["kind"], "Organization");
    assert_eq!(
        accounts[0]["settings_url"],
        "https://github.test/organizations/Acme/settings/installations/77"
    );
    assert_eq!(accounts[0]["error"], Value::Null);
    // An account GitHub refuses says why, and the others still list.
    assert_eq!(accounts[1]["login"], "zeta");
    assert!(
        accounts[1]["error"].as_str().unwrap().contains("suspended"),
        "{}",
        accounts[1]
    );
    assert_eq!(accounts[1]["repositories"], json!([]));

    // Newest push first; which branches deploy to which environments, production first; and
    // whether it has a floor.toml.
    let repos = accounts[0]["repositories"].as_array().unwrap();
    let names: Vec<&str> = repos
        .iter()
        .map(|r| r["full_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Acme/street-lights", "Acme/dash", "Acme/safer"]);
    assert_eq!(repos[0]["floor_toml"], true);
    assert_eq!(repos[0]["links"], json!([]));
    assert_eq!(repos[0]["private"], true);
    assert_eq!(repos[0]["default_branch"], "main");
    assert_eq!(repos[0]["pushed_at"], "2026-11-12T10:00:00Z");
    assert_eq!(repos[1]["floor_toml"], false);
    assert_eq!(
        repos[1]["links"],
        json!([
            {"branch": "main", "project": slug, "environment": "production", "root": slug},
            {"branch": "staging", "project": staging.slug, "environment": "staging", "root": slug},
        ])
    );
    assert_eq!(repos[1]["private"], false);
    assert_eq!(repos[2]["floor_toml"], false);

    let calls = fake.calls.lock().unwrap().clone();
    // The App's JWT lists installations; each installation's own token lists its repositories
    // and reads floor.toml on the default branch.
    let inst = calls
        .iter()
        .find(|c| c.1.starts_with("/app/installations?"))
        .unwrap();
    assert!(inst.2.starts_with("Bearer ey"));
    assert!(inst.1.contains("per_page=100"));
    let toml = calls
        .iter()
        .find(|c| c.1.starts_with("/repos/Acme/street-lights/git/trees/"))
        .unwrap();
    assert_eq!(
        toml.1,
        "/repos/Acme/street-lights/git/trees/main?recursive=1"
    );
    assert_eq!(toml.2, "Bearer ghs_77");
    let n = calls.len();
    drop(calls);

    // Asked again: the token, the App's page and the floor.toml answers are reused until the
    // next push.
    let (status, again) = call(
        &app,
        Method::GET,
        "/v1/github/repositories",
        &admin,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        again["accounts"][0]["repositories"],
        r["accounts"][0]["repositories"]
    );
    let calls = fake.calls.lock().unwrap().clone();
    let later = &calls[n..];
    assert!(
        later.iter().all(|c| !c.1.contains("/contents/")
            && c.1 != "/app"
            && c.1 != "/app/installations/77/access_tokens"),
        "{later:?}"
    );
}

/// A customer of team `org`, which owns `projects`, signed in: their console session token.
async fn customer(db: &PgPool, org: &str, projects: &[&str]) -> String {
    let org_id = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org_id)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role)
         VALUES ($1, $2, 'Owner', $3, true, 'owner')",
    )
    .bind(user_id)
    .bind(format!("owner@{org}.example.com"))
    .bind(org_id)
    .execute(db)
    .await
    .unwrap();
    let projects: Vec<String> = projects.iter().map(|p| p.to_string()).collect();
    sqlx::query("UPDATE core.projects SET org_id = $1 WHERE slug = ANY($2)")
        .bind(org_id)
        .bind(&projects)
        .execute(db)
        .await
        .unwrap();
    let mut conn = db.acquire().await.unwrap();
    floor_identity::sessions::create(
        &mut conn,
        user_id,
        floor_identity::sessions::Kind::Console,
        false,
        None,
    )
    .await
    .unwrap()
    .token
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_link_only_their_teams_repositories(db: PgPool) {
    let app = operator_routes(&db, None);
    for (slug, name) in [("sl", "Street Lights"), ("wt", "Water Tanks")] {
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: slug.into(),
                name: name.into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
    }
    let stage = floor_core::projects::create_environment(
        &db,
        "wt",
        floor::api::CreateEnvironment {
            name: "staging".into(),
            hostnames: Some(vec![]),
        },
        None,
    )
    .await
    .unwrap()
    .slug;
    // Super admins linked each team's repository to its production.
    for (project, repo) in [("sl", "acme/lights"), ("wt", "kestrel/tanks")] {
        sqlx::query(
            "INSERT INTO deploys.repos (project_id, repository, production_branch)
             SELECT id, $2, 'main' FROM core.projects WHERE slug = $1",
        )
        .bind(project)
        .bind(repo)
        .execute(&db)
        .await
        .unwrap();
    }
    let kim = customer(&db, "water", &["wt", &stage]).await;
    let as_kim = [
        ("authorization", format!("Bearer {kim}")),
        ("content-type", "application/json".into()),
    ];
    let link = |repo: &str| {
        Body::from(json!({"repository": repo, "production_branch": "staging"}).to_string())
    };

    // Their own repository, on their staging environment's branch.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{stage}/repos"),
        &as_kim,
        link("Kestrel/Tanks"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Another team's, or one Floor's App reads that no project of theirs has: super admins only.
    for repo in ["acme/lights", "acme/anything"] {
        let (status, body) = call(
            &app,
            Method::POST,
            &format!("/v1/projects/{stage}/repos"),
            &as_kim,
            link(repo),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{repo}: {body}");
    }
    // Their projects' lists; another team's project isn't there; Floor-wide lists are super admins'.
    let (status, repos) = call(
        &app,
        Method::GET,
        "/v1/projects/wt/repos",
        &as_kim,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repos}");
    assert_eq!(repos[0]["repository"], "kestrel/tanks");
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/projects/wt/deployments",
        &as_kim,
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for path in ["/v1/projects/sl/repos", "/v1/projects/sl/deployments"] {
        let (status, _) = call(&app, Method::GET, path, &as_kim, Body::empty()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    for path in [
        "/v1/admin/repos",
        "/v1/admin/deployments",
        "/v1/github/repositories",
        "/v1/github/repositories/acme/plain/floor-toml?branch=staging",
    ] {
        let (status, _) = call(&app, Method::GET, path, &as_kim, Body::empty()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}
