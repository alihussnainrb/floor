//! The Cargo, npm and binaries registries against a real Postgres (`DATABASE_URL`): publishing,
//! reading back, refusing a version twice, yanking, and who may do what.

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
        npm_scopes: vec!["@usefloor".into()],
        github: None,
        trusted: vec![],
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

    // Installing needs no token; Cargo sends one only to publish and yank.
    let (status, body) = send(
        &app,
        Method::GET,
        "/packages/cargo/config.json",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body)["auth-required"], false);
    let (status, _) = send(
        &app,
        Method::PUT,
        "/packages/cargo/api/v1/crates/new",
        None,
        cargo_publish_body("floor-sdk", "0.0.1", b"anon"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "publishing takes a token");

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
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "anyone reads the index");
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
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "anyone downloads");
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

    // Deleted: gone from the console, the index and the downloads.
    let admin = format!("Bearer {ADMIN}");
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/v1/packages/cargo/floor-sdk",
        Some(&admin),
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send(&app, Method::GET, "/v1/packages", Some(&admin), vec![]).await;
    assert_eq!(json_of(&body), json!([]));
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/cargo/fl/oo/floor-sdk",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/cargo/api/v1/crates/floor-sdk/0.1.0/download",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(
        &app,
        Method::DELETE,
        "/v1/packages/cargo/floor-sdk",
        Some(&admin),
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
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
        "/packages/npm/@usefloor%2fsdk",
        auth,
        publish("@usefloor/sdk", "1.0.0"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let (status, _) = send(
        &app,
        Method::PUT,
        "/packages/npm/@usefloor%2fsdk",
        auth,
        publish("@usefloor/sdk", "1.0.0"),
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
        "/packages/npm/@usefloor%2fsdk",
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
        "http://floor.test/packages/npm/@usefloor/sdk/-/sdk-1.0.0.tgz"
    );
    assert!(dist["integrity"].as_str().unwrap().starts_with("sha512-"));
    let (status, file) = send(
        &app,
        Method::GET,
        "/packages/npm/@usefloor/sdk/-/sdk-1.0.0.tgz",
        auth,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file, tgz);
    // Anyone installs: the document and the tarball, no token.
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/npm/@usefloor%2fsdk",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::GET,
        "/packages/npm/@usefloor/sdk/-/sdk-1.0.0.tgz",
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = send(
        &app,
        Method::GET,
        "/v1/packages/npm/@usefloor%2Fsdk",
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
            .contains("@usefloor:registry=")
    );
}

/// A tar of files, as the CLI's release workflow sends it (`tar -cf floor.tar -C dist .`).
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
        assert!(!body.contains("https://floor.inlights.ai"), "{script}");
    }

    // The console's view lists each version's files.
    let (status, body) = send(
        &app,
        Method::GET,
        "/v1/packages/binaries/floor",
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
        .uri("/v1/packages/binaries/floor/versions/0.2.0/yank")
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

/// A trusted publisher: GitHub Actions in `inlights3/floor`'s CLI release, signing in with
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
        npm_scopes: vec!["@usefloor".into()],
        github: Some(floor_packages::GithubOidc {
            issuer: "https://gh.test".into(),
            verify,
        }),
        trusted: vec![floor_packages::TrustedPublisher {
            repository: "inlights3/floor".into(),
            workflow: ".github/workflows/cli-release.yml".into(),
            packages: vec!["binaries/floor".into()],
        }],
    };
    floor_packages::http::registries(s.clone())
        .nest("/v1", floor_packages::http::operator_router(s))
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
        github_token("inlights3/floor", cli),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // Only what it's trusted with: not another program, not from another workflow or repo.
    let status = put(
        "/packages/binaries/other/1.0.0",
        github_token("inlights3/floor", cli),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let status = put(
        "/packages/binaries/floor/1.0.1",
        github_token("inlights3/floor", ".github/workflows/ci.yml"),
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
