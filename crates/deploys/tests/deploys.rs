//! Deploys against a real Postgres (`DATABASE_URL`) and S3-compatible storage (`S3_*`, skipped
//! without them), with a fake GitHub that publishes an RSA key and signs OIDC tokens with it.
//! Apps (Docker) are left out here; sites go through the same routing and serving as in floord.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_data::blob::BlobConfig;
use floor_deploys::{DeploysConfig, DeploysState};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState, require_deployer, require_operator};
use http_body_util::BodyExt;
use rsa::pkcs1v15::SigningKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::traits::PublicKeyParts;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const AUDIENCE: &str = "http://floor.test";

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

async fn serve(router: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    url
}

struct Github {
    key: SigningKey<rsa::sha2::Sha256>,
    issuer: String,
}

impl Github {
    fn token(&self, claims: Value) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut c = json!({ "iss": self.issuer, "aud": AUDIENCE, "iat": now, "nbf": now, "exp": now + 300 });
        for (k, v) in claims.as_object().unwrap() {
            c[k] = v.clone();
        }
        let h =
            URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "kid": "k1", "typ": "JWT"}).to_string());
        let p = URL_SAFE_NO_PAD.encode(c.to_string());
        let sig = self.key.sign(format!("{h}.{p}").as_bytes());
        format!("{h}.{p}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if !token.is_empty() {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = match body {
        Some(v) => {
            req = req.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn upload(app: &Router, uri: &str, token: &str, body: Vec<u8>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::PUT)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/gzip")
        .body(Body::from(body))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// GET a site page through the site layer, as the gateway would send it.
async fn page(
    app: &Router,
    host: &str,
    path: &str,
    etag: Option<&str>,
) -> (StatusCode, String, Option<String>, String) {
    // As a browser asks: the SPA fallback is for clients that want HTML.
    let mut req = Request::builder()
        .uri(path)
        .header("x-forwarded-host", host)
        .header("accept", "text/html,application/xhtml+xml,*/*;q=0.8");
    if let Some(e) = etag {
        req = req.header("if-none-match", e);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let etag = res
        .headers()
        .get("etag")
        .map(|v| v.to_str().unwrap().to_owned());
    let cc = res
        .headers()
        .get("cache-control")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    (status, body, etag, cc)
}

fn site(files: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, body) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        tar.append_data(&mut h, path, body.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn sites_environments_and_rollback(db: PgPool) {
    let Some(s3) = s3_env() else {
        eprintln!("skipped: S3_* not set");
        return;
    };
    // A unique project per run: the bucket is shared.
    let slug = format!("d{}", &Uuid::now_v7().simple().to_string()[20..]);
    let prod_host = format!("dash.{slug}.test");
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: slug.clone(),
            name: "Deploys test".into(),
            hostnames: vec![prod_host.clone()],
        },
    )
    .await
    .unwrap();

    // A fake GitHub: its key set, and tokens signed with its key.
    let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048).unwrap();
    let public = key.to_public_key();
    let jwks = json!({"keys": [{
        "kty": "RSA", "kid": "k1", "alg": "RS256", "use": "sig",
        "n": URL_SAFE_NO_PAD.encode(public.n().to_bytes_be()),
        "e": URL_SAFE_NO_PAD.encode(public.e().to_bytes_be()),
    }]});
    let gh_url = serve(Router::new().route(
        "/.well-known/jwks",
        get(move || async move { axum::Json(jwks) }),
    ))
    .await;
    let github = Github {
        key: SigningKey::new(key),
        issuer: gh_url.clone(),
    };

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
            github_issuer: gh_url.clone(),
            github_audience: AUDIENCE.into(),
            apps: false,
            ..DeploysConfig::default()
        },
        identity.clone(),
        data,
        gateway.clone(),
    )
    .unwrap();
    deploys.start().await.unwrap();

    let v1 = Router::new()
        .nest("/admin", floor_deploys::http::admin_router(deploys.clone()))
        .merge(floor_deploys::http::operator_router(deploys.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_deploys::http::deployer_router(deploys.clone()).layer(
            axum::middleware::from_fn_with_state(identity.clone(), require_deployer),
        ))
        .merge(floor_deploys::http::public_router(deploys.clone()));
    let app = Router::new()
        .nest("/v1", v1)
        .fallback(|| async { (StatusCode::IM_A_TEAPOT, "the API") })
        .layer(axum::middleware::from_fn_with_state(
            deploys.clone(),
            floor_deploys::sites::serve,
        ));

    // Link the repo; its CI trades GitHub's token for a deploy token.
    let (status, r) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/repos"),
        ADMIN,
        Some(json!({"repository": "Acme/Dash", "production_branch": "main"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    let on_main = github.token(json!({"repository": "acme/dash", "ref": "refs/heads/main", "event_name": "push", "run_id": "42"}));
    let (status, t) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        "",
        Some(json!({"project": slug, "token": on_main})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["environment"], "production");
    assert_eq!(t["project"], slug.as_str());
    let prod_token = t["token"].as_str().unwrap().to_owned();
    // Pull requests, and branches no environment follows, don't deploy.
    for (git_ref, event) in [
        ("refs/pull/7/merge", "pull_request"),
        ("refs/heads/feature", "push"),
        ("refs/heads/main", "pull_request"),
    ] {
        let tok =
            github.token(json!({"repository": "acme/dash", "ref": git_ref, "event_name": event}));
        let (status, r) = call(
            &app,
            Method::POST,
            "/v1/deploy-tokens/github",
            "",
            Some(json!({"project": slug, "token": tok})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{git_ref} {event}: {r}");
    }
    // Wrong audience, unlinked repo, forged signature: refused.
    let wrong_aud = github.token(json!({"repository": "acme/dash", "aud": "https://elsewhere", "ref": "refs/heads/main", "event_name": "push"}));
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        "",
        Some(json!({"project": slug, "token": wrong_aud})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let other = github.token(
        json!({"repository": "someone/else", "ref": "refs/heads/main", "event_name": "push"}),
    );
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        "",
        Some(json!({"project": slug, "token": other})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let mut forged = on_main.clone();
    forged.replace_range(forged.len() - 6.., "AAAAAA");
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        "",
        Some(json!({"project": slug, "token": forged})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Deploy tokens open deploy routes only.
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/deploy-variables"),
        &prod_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let target = json!({"name": "dash", "kind": "site", "hostname": prod_host, "spa": true});
    let base = format!("/v1/projects/{slug}/deployments");
    // Previews are gone.
    let (status, _) = call(
        &app,
        Method::POST,
        &base,
        &prod_token,
        Some(json!({"target": target, "environment": "preview", "pr": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Production, v1.
    let (status, d1) = call(&app, Method::POST, &base, &prod_token,
        Some(json!({"target": target, "environment": "production", "branch": "main", "commit": "aaaaaaa1", "message": "first"}))).await;
    assert_eq!(status, StatusCode::CREATED, "{d1}");
    assert_eq!(d1["status"], "pending");
    assert_eq!(d1["created_by"], "github acme/dash");
    let id1 = d1["id"].as_str().unwrap().to_owned();
    let (status, d) = upload(
        &app,
        &format!("{base}/{id1}/site"),
        &prod_token,
        site(&[
            ("index.html", "<h1>v1</h1>"),
            ("assets/app-3f2c1ab9.js", "console.log(1)"),
            ("about/index.html", "about v1"),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{d}");
    assert_eq!(d["status"], "ready");
    assert_eq!(d["active"], true);
    assert_eq!(d["url"], format!("http://{prod_host}"));
    assert_eq!(d["artifact"]["files"], 3);
    // Uploading twice is refused.
    let (status, _) = upload(
        &app,
        &format!("{base}/{id1}/site"),
        &prod_token,
        site(&[("index.html", "x")]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Served: files, directories, SPA fallback, caching, 304, and the API untouched.
    let (s, body, etag, cc) = page(&app, &prod_host, "/", None).await;
    assert_eq!(
        (s, body.as_str(), cc.as_str()),
        (StatusCode::OK, "<h1>v1</h1>", "no-cache")
    );
    let (s, body, _, cc) = page(&app, &prod_host, "/assets/app-3f2c1ab9.js", None).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, "console.log(1)"));
    assert!(cc.contains("immutable"));
    assert_eq!(page(&app, &prod_host, "/about", None).await.1, "about v1");
    assert_eq!(
        page(&app, &prod_host, "/settings/team", None).await.1,
        "<h1>v1</h1>"
    );
    // A fetch or a device asking for JSON gets a JSON 404, not the SPA's HTML.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/settings/team")
                .header("x-forwarded-host", &prod_host)
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        page(&app, &prod_host, "/missing.png", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        page(&app, &prod_host, "/", etag.as_deref()).await.0,
        StatusCode::NOT_MODIFIED
    );
    assert_eq!(
        page(&app, "api.elsewhere.test", "/", None).await.0,
        StatusCode::IM_A_TEAPOT
    );
    // The gateway routes the hostname to floord.
    let routes = floor_gateway::routes::list(&gateway, Some(&slug))
        .await
        .unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].hostname, prod_host);
    assert!(routes[0].note.starts_with("Deploys: "));

    // Production v2 replaces it.
    let (_, d2) = call(
        &app,
        Method::POST,
        &base,
        &prod_token,
        Some(json!({"target": target, "environment": "production", "commit": "bbbbbbb2"})),
    )
    .await;
    let id2 = d2["id"].as_str().unwrap().to_owned();
    upload(
        &app,
        &format!("{base}/{id2}/site"),
        &prod_token,
        site(&[("index.html", "<h1>v2</h1>")]),
    )
    .await;
    assert_eq!(page(&app, &prod_host, "/", None).await.1, "<h1>v2</h1>");

    // A staging environment: a project of its own, following the staging branch, served at
    // staging.<production's address>, with production untouched.
    let staging = floor_core::projects::create_environment(
        &db,
        &slug,
        floor::api::CreateEnvironment {
            name: "staging".into(),
            hostnames: None,
        },
        None,
    )
    .await
    .unwrap();
    let stage = format!("{slug}-staging");
    let stage_host = format!("staging.{prod_host}");
    assert_eq!(staging.slug, stage);
    assert_eq!(staging.parent.as_deref(), Some(slug.as_str()));
    assert_eq!(staging.hostnames, vec![stage_host.clone()]);
    let (status, r) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{stage}/repos"),
        ADMIN,
        Some(json!({"repository": "acme/dash", "production_branch": "staging"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    // A branch deploys to one environment only.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{stage}/repos"),
        ADMIN,
        Some(json!({"repository": "acme/dash", "production_branch": "main"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // A run on staging asks for the project in floor.toml and gets the staging one.
    let on_staging = github.token(
        json!({"repository": "acme/dash", "ref": "refs/heads/staging", "event_name": "push"}),
    );
    let (status, t) = call(
        &app,
        Method::POST,
        "/v1/deploy-tokens/github",
        "",
        Some(json!({"project": slug, "token": on_staging})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["project"], stage.as_str());
    let stage_token = t["token"].as_str().unwrap().to_owned();
    // It can't deploy production.
    let (status, _) = call(
        &app,
        Method::POST,
        &base,
        &stage_token,
        Some(json!({"target": target, "environment": "production"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let stage_base = format!("/v1/projects/{stage}/deployments");
    let (status, d) = call(
        &app,
        Method::POST,
        &stage_base,
        &stage_token,
        Some(json!({"target": target, "environment": "production", "branch": "staging", "commit": "ccccccc3"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let sid = d["id"].as_str().unwrap().to_owned();
    let (status, d) = upload(
        &app,
        &format!("{stage_base}/{sid}/site"),
        &stage_token,
        site(&[("index.html", "<h1>staging</h1>")]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{d}");
    assert_eq!(d["url"], format!("http://{stage_host}"));
    assert_eq!(
        page(&app, &stage_host, "/", None).await.1,
        "<h1>staging</h1>"
    );
    assert_eq!(page(&app, &prod_host, "/", None).await.1, "<h1>v2</h1>");
    // A project with environments can't be deleted before them.
    let gone = floor_core::projects::delete(&db, &slug).await.unwrap_err();
    assert!(gone.to_string().contains("environments"), "{gone}");

    // Roll production back to v1.
    let (status, back) = call(
        &app,
        Method::POST,
        &format!("{base}/{id1}/activate"),
        &prod_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{back}");
    assert_eq!(page(&app, &prod_host, "/", None).await.1, "<h1>v1</h1>");
    assert_eq!(
        page(&app, &stage_host, "/", None).await.1,
        "<h1>staging</h1>"
    );

    // Variables per environment; secrets never shown again.
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/deploy-variables/all/API_URL"),
        ADMIN,
        Some(json!({"value": "https://api.test"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/deploy-variables/production/DB_PASSWORD"),
        ADMIN,
        Some(json!({"value": "hunter2", "secret": true})),
    )
    .await;
    call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/deploy-variables/preview/API_URL"),
        ADMIN,
        Some(json!({"value": "https://staging.test"})),
    )
    .await;
    let (_, vars) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/deploy-variables"),
        ADMIN,
        None,
    )
    .await;
    let secret = vars
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "DB_PASSWORD")
        .unwrap();
    assert!(secret["value"].is_null());
    let pid_uuid = floor_core::projects::id_for_slug(&db, &slug).await.unwrap();
    let prod = floor_deploys::variables::resolve(&deploys, pid_uuid, "production")
        .await
        .unwrap();
    assert_eq!(
        prod,
        vec![
            ("API_URL".into(), "https://api.test".into()),
            ("DB_PASSWORD".into(), "hunter2".into())
        ]
    );
    let preview = floor_deploys::variables::resolve(&deploys, pid_uuid, "preview")
        .await
        .unwrap();
    assert_eq!(
        preview,
        vec![("API_URL".into(), "https://staging.test".into())]
    );
    // The repo's deploy run gets the same values for its build, each marked secret or not,
    // with the project and environment, so the repo keeps no variable in GitHub.
    let (status, env) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/build-env"),
        &prod_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{env}");
    let env: Vec<floor::api::BuildVariable> = serde_json::from_value(env).unwrap();
    let get = |n: &str| env.iter().find(|v| v.name == n).cloned().unwrap();
    assert_eq!(get("API_URL").value, "https://api.test");
    assert!(!get("API_URL").secret);
    assert_eq!(get("DB_PASSWORD").value, "hunter2");
    assert!(get("DB_PASSWORD").secret);
    assert_eq!(get("FLOOR_PROJECT").value, slug);
    assert_eq!(get("FLOOR_ENVIRONMENT").value, "production");
    // Another project's run gets nothing.
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/projects/other/build-env",
        &prod_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Floor sets some itself; a project's own service client and log filter are its to set.
    for (name, expected) in [
        ("PORT", StatusCode::UNPROCESSABLE_ENTITY),
        ("FLOOR_URL", StatusCode::UNPROCESSABLE_ENTITY),
        ("FLOOR_LINK_TOKEN", StatusCode::UNPROCESSABLE_ENTITY),
        ("FLOOR_CLIENT_ID", StatusCode::OK),
        ("FLOOR_CLIENT_SECRET", StatusCode::OK),
        ("FLOOR_LOG", StatusCode::OK),
    ] {
        let (status, body) = call(
            &app,
            Method::PUT,
            &format!("/v1/projects/{slug}/deploy-variables/all/{name}"),
            ADMIN,
            Some(json!({"value": "1"})),
        )
        .await;
        assert_eq!(status, expected, "{name}: {body}");
    }
}
