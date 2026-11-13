//! The GitHub App against a fake GitHub that records every call (`DATABASE_URL` and `S3_*`;
//! skipped without S3): a preview deployed from a pull request's run reports a check run, a
//! GitHub deployment with statuses and one PR comment, and the signed `pull_request closed`
//! webhook removes the preview.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_api::CreateProject;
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
) -> axum::Json<Value> {
    let path = uri.path().to_owned();
    if path == "/.well-known/jwks" {
        return axum::Json(f.jwks.lock().unwrap().clone());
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
    axum::Json(answer)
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
async fn reports_to_github_and_closes_previews(db: PgPool) {
    let Some(s3) = s3_env() else {
        eprintln!("skipped: S3_* not set");
        return;
    };
    let slug = format!("g{}", &Uuid::now_v7().simple().to_string()[20..]);
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: slug.clone(),
            name: "GitHub test".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();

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
            preview_domain: Some("preview.test".into()),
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
        floor_deploys::http::operator_router(deploys.clone())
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
        Body::from(json!({"repository": "inlights/dash"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // A pull request's run signs in and deploys its preview.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let claims = json!({"iss": gh, "aud": AUDIENCE, "iat": now, "exp": now + 300,
        "repository": "inlights/dash", "ref": "refs/pull/4/merge", "event_name": "pull_request"});
    let h = URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "kid": "k1"}).to_string());
    let c = URL_SAFE_NO_PAD.encode(claims.to_string());
    let sig = SigningKey::<rsa::sha2::Sha256>::new(oidc_key).sign(format!("{h}.{c}").as_bytes());
    let oidc = format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()));
    let (_, t) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        &[("content-type", "application/json".into())],
        Body::from(json!({"project": slug, "token": oidc}).to_string()),
    )
    .await;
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
            json!({"target": {"name": "dash", "kind": "site"}, "environment": "preview", "pr": 4,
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
        Body::from(site("<h1>pr 4</h1>")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{d}");

    // GitHub hears about it (in the background).
    let saw = |f: &dyn Fn(&Call) -> bool| fake.calls.lock().unwrap().iter().any(f);
    for _ in 0..100 {
        if saw(&|(_, p, _, v)| p.contains("/check-runs") && v["conclusion"] == "success")
            && saw(&|(m, p, _, v)| {
                m == "PATCH"
                    && p.ends_with("/issues/comments/3001")
                    && v["body"].as_str().unwrap_or("").contains("Ready")
            })
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let calls = fake.calls.lock().unwrap().clone();
    // The App's JWT finds the installation; the installation token does the rest.
    let (_, _, auth, _) = calls
        .iter()
        .find(|c| c.1 == "/repos/inlights/dash/installation")
        .expect("installation lookup");
    assert!(auth.starts_with("Bearer ey"));
    let created = calls
        .iter()
        .find(|c| c.0 == "POST" && c.1 == "/repos/inlights/dash/check-runs")
        .expect("check run");
    assert_eq!(created.2, "Bearer ghs_test");
    assert_eq!(created.3["name"], "Floor · dash");
    assert_eq!(created.3["head_sha"], "abcdef1234567");
    // Reports run in the background: one check run, deployment and comment, never two.
    let posts = |p: &str| calls.iter().filter(|c| c.0 == "POST" && c.1 == p).count();
    assert_eq!(posts("/repos/inlights/dash/check-runs"), 1);
    assert_eq!(posts("/repos/inlights/dash/deployments"), 1);
    assert_eq!(posts("/repos/inlights/dash/issues/4/comments"), 1);
    let done = calls
        .iter()
        .find(|c| c.1.contains("/check-runs") && c.3["conclusion"] == "success")
        .expect("completed check");
    assert_eq!(
        done.3["details_url"],
        format!("http://dash-{slug}-pr-4.preview.test")
    );
    let dep = calls
        .iter()
        .find(|c| c.1 == "/repos/inlights/dash/deployments")
        .expect("GitHub deployment");
    assert_eq!(dep.3["environment"], "Preview #4 (dash)");
    assert_eq!(dep.3["transient_environment"], true);
    assert!(
        calls
            .iter()
            .any(|c| c.1.ends_with("/deployments/2001/statuses")
                && c.3["state"] == "success"
                && c.3["log_url"] == "https://github.test/run/9")
    );
    let comments: Vec<_> = calls.iter().filter(|c| c.1.contains("/comments")).collect();
    assert_eq!(comments[0].0, "POST");
    assert_eq!(comments[0].1, "/repos/inlights/dash/issues/4/comments");
    assert!(
        comments[0].3["body"]
            .as_str()
            .unwrap()
            .starts_with("<!-- floor-previews -->")
    );
    assert!(
        comments.iter().skip(1).all(|c| c.0 == "PATCH"),
        "one comment, edited"
    );
    let n_comments = comments.len();
    drop(calls);

    // The webhook: a bad signature is refused; the PR closing removes the preview.
    let payload =
        json!({"action": "closed", "number": 4, "repository": {"full_name": "InLights/dash"}})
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
    // GitHub gets its answer at once; the previews go in the background.
    assert_eq!(r["removing"], true);
    let mut status = Value::Null;
    for _ in 0..100 {
        let (_, d) = call(
            &app,
            Method::GET,
            &format!("/v1/projects/{slug}/deployments/{id}"),
            &admin,
            Body::empty(),
        )
        .await;
        status = d["status"].clone();
        if status == "removed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(status, "removed");
    for _ in 0..100 {
        if fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.1.contains("/comments"))
            .count()
            > n_comments
            && saw(&|(_, p, _, v)| p.ends_with("/statuses") && v["state"] == "inactive")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let calls = fake.calls.lock().unwrap().clone();
    let last = calls
        .iter()
        .rev()
        .find(|c| c.1.contains("/comments"))
        .unwrap();
    assert!(
        last.3["body"].as_str().unwrap().contains("Removed"),
        "{}",
        last.3
    );
    assert!(
        calls
            .iter()
            .any(|c| c.1.ends_with("/statuses") && c.3["state"] == "inactive")
    );

    // Installations: removing the repo from the App forgets its installation.
    let payload = json!({"action": "removed", "installation": {"id": 77},
        "repositories_removed": [{"full_name": "inlights/dash"}]})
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
        "SELECT installation_id FROM deploys.repos WHERE repository = 'inlights/dash'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(inst, None);
}
