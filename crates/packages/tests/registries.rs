//! The floor CLI's releases against a real Postgres (`DATABASE_URL`): publishing, reading back,
//! refusing a version twice, yanking, and who may do what.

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
        github: None,
        trusted: vec![],
    };
    floor_packages::http::registries(s.clone())
        .nest("/v1/admin", floor_packages::http::admin_router(s))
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

fn hex_sha256(b: &[u8]) -> String {
    use sha2::Digest as _;
    let d = sha2::Sha256::digest(b);
    d.iter().map(|x| format!("{x:02x}")).collect()
}

fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, name, *data).unwrap();
    }
    b.into_inner().unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn binaries_registry(db: PgPool) {
    let app = app(db);
    let admin = format!("Bearer {ADMIN}");
    let admin = Some(admin.as_str());
    const LINUX: &str = "floor-0.2.0-x86_64-unknown-linux-gnu.tar.gz";
    const WINDOWS: &str = "floor-0.2.0-x86_64-pc-windows-msvc.zip";
    let sums = format!(
        "{}  {LINUX}\n{}  {WINDOWS}\n",
        hex_sha256(b"linux build"),
        hex_sha256(b"windows build")
    );
    let release = tar_of(&[
        (LINUX, b"linux build"),
        (WINDOWS, b"windows build"),
        ("SHA256SUMS", sums.as_bytes()),
    ]);

    // Nothing yet.
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/latest",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Publishing needs an operator.
    let put = "/packages/binaries/floor/0.2.0?description=The%20floor%20command-line%20tool";
    let (status, _) = send(&app, Method::PUT, put, None, release.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A SHA256SUMS that doesn't match its files is refused.
    let lying = tar_of(&[
        (LINUX, b"something else"),
        (WINDOWS, b"windows build"),
        ("SHA256SUMS", sums.as_bytes()),
    ]);
    let (status, body) = send(&app, Method::PUT, put, admin, lying).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&body)
    );

    // So is a file with a path.
    let pathy = tar_of(&[("bin/floor", b"x")]);
    let (status, _) = send(&app, Method::PUT, put, admin, pathy).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, body) = send(&app, Method::PUT, put, admin, release.clone()).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(json_of(&body)["files"].as_array().unwrap().len(), 2);

    // Versions never change.
    let (status, _) = send(&app, Method::PUT, put, admin, release).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // An older one and a prerelease, published after it, don't become the latest.
    for v in ["0.1.0", "0.3.0-rc.1"] {
        let r = tar_of(&[(
            &*format!("floor-{v}-x86_64-unknown-linux-gnu.tar.gz"),
            b"old",
        )]);
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/packages/binaries/floor/{v}"),
            admin,
            r,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    // Anyone downloads, no token.
    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/latest",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"0.2.0\n");
    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/0.2.0/SHA256SUMS",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // By name, as sha256sum -c reads it.
    assert_eq!(
        String::from_utf8(body).unwrap(),
        format!(
            "{}  {WINDOWS}\n{}  {LINUX}\n",
            hex_sha256(b"windows build"),
            hex_sha256(b"linux build")
        )
    );
    let (status, body) = send(
        &app,
        Method::GET,
        &format!("/packages/binaries/floor/0.2.0/{LINUX}"),
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"linux build");
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/0.2.0/floor-0.2.0-riscv.tar.gz",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The installers, pointed at this Floor.
    for script in ["/install.sh", "/install.ps1"] {
        let (status, body) = send(&app, Method::GET, script, None, vec![]).await;
        assert_eq!(status, StatusCode::OK);
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains("http://floor.test"), "{script}");
        assert!(!body.contains("https://app.usefloor.dev"), "{script}");
    }

    // The console's view lists each version's files.
    let (status, body) = send(
        &app,
        Method::GET,
        "/v1/admin/packages/binaries/floor",
        admin,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let d = json_of(&body);
    assert_eq!(d["package"]["registry"], "binaries");
    assert_eq!(d["package"]["description"], "The floor command-line tool");
    assert_eq!(d["package"]["latest"], "0.2.0");
    assert!(
        d["install"]
            .as_str()
            .unwrap()
            .contains("http://floor.test/install.sh")
    );
    let v020 = d["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == "0.2.0")
        .unwrap();
    assert_eq!(v020["files"].as_array().unwrap().len(), 2);
    assert_eq!(v020["files"][1]["name"], LINUX);

    // Yanked: the newest falls back to the one before, and the yanked one still downloads.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/admin/packages/binaries/floor/versions/0.2.0/yank")
        .header("authorization", format!("Bearer {ADMIN}"))
        .header("content-type", "application/json")
        .body(Body::from(json!({"yanked": true}).to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (_, body) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/latest",
        None,
        vec![],
    )
    .await;
    assert_eq!(body, b"0.1.0\n");
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/packages/binaries/floor/0.2.0/{LINUX}"),
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// A trusted publisher: GitHub Actions in `alihussnainrb/floor`'s CLI release, signing in with
/// GitHub's OIDC token. The checker here only reads the claims; the real one is the deploys
/// module's (GitHub's signature, issuer, audience).
fn app_trusting(db: PgPool) -> Router {
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let verify: floor_packages::VerifyGithub = std::sync::Arc::new(|token: String| {
        Box::pin(async move {
            let payload = token.split('.').nth(1).unwrap_or_default().to_owned();
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(payload)
                .map_err(|_| floor_core::Error::Unauthorized)?;
            serde_json::from_slice(&bytes).map_err(|_| floor_core::Error::Unauthorized)
        })
    });
    let s = PackagesState {
        db,
        identity,
        public_url: "http://floor.test".into(),
        github: Some(floor_packages::GithubOidc {
            issuer: "https://gh.test".into(),
            verify,
        }),
        trusted: vec![floor_packages::TrustedPublisher {
            repository: "alihussnainrb/floor".into(),
            workflow: ".github/workflows/cli-release.yml".into(),
            packages: vec!["binaries/floor".into()],
        }],
    };
    floor_packages::http::registries(s.clone())
        .nest("/v1/admin", floor_packages::http::admin_router(s))
}

fn github_token(repository: &str, workflow: &str) -> String {
    let enc = |v: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.sig",
        enc(json!({"alg": "RS256", "kid": "k"})),
        enc(json!({
            "iss": "https://gh.test",
            "repository": repository,
            "job_workflow_ref": format!("{repository}/{workflow}@refs/tags/cli-v1.0.0"),
        }))
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn trusted_publishers_publish_with_githubs_token(db: PgPool) {
    let app = app_trusting(db);
    const LINUX: &str = "floor-1.0.0-x86_64-unknown-linux-gnu.tar.gz";
    let sums = format!("{}  {LINUX}\n", hex_sha256(b"linux build"));
    let release = tar_of(&[(LINUX, b"linux build"), ("SHA256SUMS", sums.as_bytes())]);
    let put = |path: &'static str, token: String| {
        let (app, release) = (app.clone(), release.clone());
        async move {
            let auth = format!("Bearer {token}");
            send(&app, Method::PUT, path, Some(auth.as_str()), release)
                .await
                .0
        }
    };
    let cli = ".github/workflows/cli-release.yml";

    // The CLI release publishes the floor CLI, with no secret.
    let status = put(
        "/packages/binaries/floor/1.0.0",
        github_token("alihussnainrb/floor", cli),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // Only what it's trusted with: not another program, not from another workflow or repo.
    let status = put(
        "/packages/binaries/other/1.0.0",
        github_token("alihussnainrb/floor", cli),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let status = put(
        "/packages/binaries/floor/1.0.1",
        github_token("alihussnainrb/floor", ".github/workflows/ci.yml"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let status = put(
        "/packages/binaries/floor/1.0.2",
        github_token("someone/floor", cli),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Anyone installs what it published.
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/binaries/floor/latest",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}
