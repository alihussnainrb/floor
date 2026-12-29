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
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_data::blob::BlobConfig;
use floor_data::{DataConfig, DataState};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

/// `S3_ENDPOINT`, `S3_REGION`, `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, if set.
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

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    let server = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let valkey = std::env::var("VALKEY_URL").ok();
    let s3 = s3_env();
    let data = DataState::new(
        db.clone(),
        secrets.clone(),
        DataConfig {
            postgres_url: &server,
            postgres_host: None,
            valkey_url: valkey.as_deref(),
            valkey_host: None,
            blob: s3.as_ref().map(|e| BlobConfig {
                endpoint: &e[0],
                public_endpoint: None,
                region: &e[1],
                bucket: &e[2],
                access_key_id: &e[3],
                secret_access_key: &e[4],
                path_style: true,
                provider: "test",
            }),
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap();
    let project_api = floor_data::http::project_router(data.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
        .merge(floor_identity::http::operator_router(identity.clone()))
        .nest("/admin", floor_data::http::admin_router(data.clone()))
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

async fn raw(
    app: &Router,
    method: Method,
    uri: &str,
    content_type: &str,
    body: Vec<u8>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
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

fn test_state(db: &PgPool) -> DataState {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let server = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let s3 = s3_env();
    DataState::new(
        db.clone(),
        secrets,
        DataConfig {
            postgres_url: &server,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: s3.as_ref().map(|e| BlobConfig {
                endpoint: &e[0],
                public_endpoint: None,
                region: &e[1],
                bucket: &e[2],
                access_key_id: &e[3],
                secret_access_key: &e[4],
                path_style: true,
                provider: "test",
            }),
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap()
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

    // One project can't take every connection the server has.
    let (status, body) = call(
        &app,
        Method::POST,
        &base,
        Some(ADMIN),
        json!({ "connection_limit": 101 }),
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
    // A function with a built-in's name could run as the admin while an extension installs: none
    // is added until it's gone. Any other function is fine.
    sqlx::raw_sql(
        "CREATE FUNCTION public.touched() RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE FUNCTION public.quote_ident(varchar) RETURNS text LANGUAGE sql AS 'SELECT $1::text'",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let more = json!({ "add_extensions": ["citext"] });
    let (status, body) = call(&app, Method::PATCH, &base, Some(ADMIN), more.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("quote_ident"), "{body}");
    sqlx::raw_sql("DROP FUNCTION public.quote_ident(varchar)")
        .execute(&mut c)
        .await
        .unwrap();
    let (status, body) = call(&app, Method::PATCH, &base, Some(ADMIN), more).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["extensions"], json!(["pg_trgm", "citext"]));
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
    // Other prefixes, other channels and admin commands are refused, and so is what the whole
    // server shares: functions and the script cache.
    let library = "#!lua name=mine\nredis.register_function('f', function() return 1 end)";
    for (cmd, args) in [
        ("FUNCTION", vec!["LOAD".into(), library.into()]),
        ("FUNCTION", vec!["LIST".into()]),
        ("FUNCTION", vec!["FLUSH".into()]),
        ("FCALL", vec!["f".into(), "0".into()]),
        ("SCRIPT", vec!["FLUSH".into()]),
        ("SCRIPT", vec!["KILL".into()]),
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
        assert!(
            r.as_ref()
                .is_err_and(|e| e.code() == Some("NOPERM") || e.to_string().contains("NOPERM")),
            "{cmd} {args:?} should be refused: {r:?}"
        );
    }
    // Scripts still run, on the project's own keys.
    let get = "return redis.call('GET', KEYS[1])";
    let got: String = redis::cmd("EVAL")
        .arg(get)
        .arg(1)
        .arg(&key)
        .query_async(&mut c)
        .await
        .unwrap();
    assert_eq!(got, "hello");
    let theirs = redis::cmd("EVAL")
        .arg(get)
        .arg(1)
        .arg(format!("{other}:greeting"))
        .query_async::<redis::Value>(&mut c)
        .await;
    assert!(theirs.is_err(), "{theirs:?}");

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

#[sqlx::test(migrator = "MIGRATOR")]
async fn kv_lifecycle(db: PgPool) {
    let app = app(db.clone());
    let slug = project(&db).await;
    let other = project(&db).await;
    let base = format!("/v1/projects/{slug}/kv");

    // Keys may contain slashes and spaces; values keep their content type.
    let (status, _, body) = raw(
        &app,
        Method::PUT,
        &format!("{base}/config/poles/SL%200142"),
        "application/json",
        br#"{"dim":40}"#.to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let meta: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(meta["key"], "config/poles/SL 0142");
    assert_eq!(meta["size"], 10);

    let (status, headers, body) = raw(
        &app,
        Method::GET,
        &format!("{base}/config/poles/SL%200142"),
        "",
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(body, br#"{"dim":40}"#);

    // Namespaces are separate.
    let (status, _, _) = raw(
        &app,
        Method::GET,
        &format!("/v1/projects/{other}/kv/config/poles/SL%200142"),
        "",
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for k in ["a", "b", "c"] {
        let (status, _, _) = raw(
            &app,
            Method::PUT,
            &format!("{base}/list/{k}"),
            "text/plain",
            k.as_bytes().to_vec(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, page) = call(
        &app,
        Method::GET,
        &format!("{base}?prefix=list/&limit=2"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["keys"].as_array().unwrap().len(), 2);
    assert_eq!(page["next"], "list/b");
    let (_, page) = call(
        &app,
        Method::GET,
        &format!("{base}?prefix=list/&after=list/b"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(page["keys"][0]["key"], "list/c");
    assert_eq!(page["next"], Value::Null);

    // An expired key reads as missing.
    let (status, _, _) = raw(
        &app,
        Method::PUT,
        &format!("{base}/short?ttl=1"),
        "text/plain",
        b"x".to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query(
        "UPDATE data.kv_entries SET expires_at = now() - interval '1 second' WHERE key = 'short'",
    )
    .execute(&db)
    .await
    .unwrap();
    let (status, _, _) = raw(&app, Method::GET, &format!("{base}/short"), "", vec![]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = raw(&app, Method::DELETE, &format!("{base}/list/a"), "", vec![]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, ns) = call(&app, Method::GET, "/v1/admin/kv", Some(ADMIN), json!(null)).await;
    let mine = ns
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["project"] == slug.as_str())
        .unwrap();
    assert_eq!(mine["keys"], 3);

    // The live keys by how they start: list/b and list/c, config/…; the expired one isn't counted.
    let (status, groups) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/kv-prefixes"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{groups}");
    assert_eq!(
        groups,
        json!([
            { "prefix": "list/", "keys": 2, "bytes": 2, "expiring": 0 },
            { "prefix": "config/", "keys": 1, "bytes": 10, "expiring": 0 },
        ])
    );
}

/// A deleted project's files and unfinished uploads go; another's, whose name starts alike, stay.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_projects_files_go(db: PgPool) {
    use floor_data::blob;

    if s3_env().is_none() {
        eprintln!("S3_* not set; skipping");
        return;
    }
    let s = test_state(&db);
    let slug = project(&db).await;
    let other = format!("{slug}-2");
    let input = CreateProject {
        slug: other.clone(),
        name: "Another".into(),
        hostnames: vec![],
    };
    floor_core::projects::create(&db, input).await.unwrap();
    for project in [&slug, &other] {
        for key in ["a.txt", "photos/b.txt"] {
            blob::put_bytes(&s, project, key, b"x".to_vec(), "text/plain")
                .await
                .unwrap();
        }
    }
    let part = serde_json::from_value(json!({ "key": "clip.mp4", "size": 5 * 1024 * 1024 }));
    let up = blob::create_multipart(&s, &slug, part.unwrap())
        .await
        .unwrap();

    floor_core::projects::delete(&db, &slug).await.unwrap();
    let due = floor_core::projects::leftovers(&db).await.unwrap();
    let uploads = &due[0].leftovers.uploads;
    assert_eq!(uploads, &[(up.upload_id, "clip.mp4".to_owned())]);
    assert_eq!(blob::forget_project(&s, &slug, uploads).await.unwrap(), 2);
    // Done over (floord was restarted half way): nothing left, and no error.
    assert_eq!(blob::forget_project(&s, &slug, uploads).await.unwrap(), 0);
    // Never the whole bucket.
    assert!(blob::forget_project(&s, "", &[]).await.is_err());

    let kept = blob::list(&s, &other, None, None, None).await.unwrap();
    assert_eq!(kept.objects.len(), 2);
    assert_eq!(blob::forget_project(&s, &other, &[]).await.unwrap(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn blob_uploads_and_lifecycle(db: PgPool) {
    if s3_env().is_none() {
        eprintln!("S3_* not set; skipping");
        return;
    }
    let app = app(db.clone());
    let slug = project(&db).await;
    let http = reqwest::Client::new();

    // Single upload through a signed URL, straight to the store.
    let (status, signed) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/upload-url"),
        Some(ADMIN),
        json!({ "key": "photos/gate-1.jpg", "content_type": "image/jpeg", "size": 1234 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{signed}");
    // The URL is signed for 1234 bytes: the store refuses any other body.
    // A client of its own: the store may cut the connection mid-body.
    let res = reqwest::Client::new()
        .put(signed["url"].as_str().unwrap())
        .header("content-type", "image/jpeg")
        .body(vec![7u8; 100_000])
        .send()
        .await;
    // Refused with an error answer, or the store just closes the connection.
    assert!(
        res.map_or(true, |r| !r.status().is_success()),
        "a bigger body was accepted"
    );
    let res = http
        .put(signed["url"].as_str().unwrap())
        .header("content-type", "image/jpeg")
        .body(vec![7u8; 1234])
        .send()
        .await
        .unwrap();
    assert!(res.status().is_success(), "{}", res.text().await.unwrap());

    let (_, dl) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/download-url"),
        Some(ADMIN),
        json!({ "key": "photos/gate-1.jpg" }),
    )
    .await;
    let got = http.get(dl["url"].as_str().unwrap()).send().await.unwrap();
    assert_eq!(got.bytes().await.unwrap().len(), 1234);

    // An upload must say its size, and one PUT is at most 5 GiB.
    for body in [
        json!({ "key": "x.bin" }),
        json!({ "key": "x.bin", "size": 6u64 * 1024 * 1024 * 1024 }),
    ] {
        let (status, r) = call(
            &app,
            Method::POST,
            &format!("/v1/projects/{slug}/blobs/upload-url"),
            Some(ADMIN),
            body,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    }

    // Escaping the project prefix is refused.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/upload-url"),
        Some(ADMIN),
        json!({ "key": "../other/x", "size": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Multipart: two parts (5 MiB minimum except the last), resumed without keeping ETags.
    // Each part's URL is signed for its exact length.
    let (status, mp) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/multipart"),
        Some(ADMIN),
        json!({ "key": "clips/cam1.mp4", "size": 5 * 1024 * 1024 + 1000, "part_size": 5 * 1024 * 1024 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{mp}");
    assert_eq!(mp["parts"], 2);
    let upload_id = mp["upload_id"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/multipart/sign"),
        Some(ADMIN),
        json!({ "key": "clips/cam1.mp4", "upload_id": upload_id, "part_numbers": [3] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, parts) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/multipart/sign"),
        Some(ADMIN),
        json!({ "key": "clips/cam1.mp4", "upload_id": upload_id, "part_numbers": [1, 2] }),
    )
    .await;
    // A client of its own: the store may cut the connection mid-body.
    let res = reqwest::Client::new()
        .put(parts["parts"][1]["url"].as_str().unwrap())
        .body(vec![1u8; 5000])
        .send()
        .await;
    // Refused with an error answer, or the store just closes the connection.
    assert!(
        res.map_or(true, |r| !r.status().is_success()),
        "a longer last part was accepted"
    );
    for (i, size) in [(0, 5 * 1024 * 1024), (1, 1000)] {
        let res = http
            .put(parts["parts"][i]["url"].as_str().unwrap())
            .body(vec![1u8; size])
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
    }
    let (status, done) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/blobs/multipart/complete"),
        Some(ADMIN),
        json!({ "key": "clips/cam1.mp4", "upload_id": upload_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["size"], 5 * 1024 * 1024 + 1000);

    let (_, page) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/blobs"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    let keys: Vec<&str> = page["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["clips/cam1.mp4", "photos/gate-1.jpg"]);

    // The project's quota counts what's stored (a fresh floord counts it before the first
    // upload) and what's been signed since.
    let stored: u64 = page["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["size"].as_u64().unwrap())
        .sum();
    // ...and the uploads signed earlier in this test, whose URLs haven't expired (a scan
    // clears what it has seen).
    let state = test_state(&db);
    floor_data::blob::scan(&state).await.unwrap();
    let reserved: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(r.size), 0)::bigint FROM data.blob_reservations r
           JOIN core.projects p ON p.id = r.project_id WHERE p.slug = $1",
    )
    .bind(&slug)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(reserved > 0, "signed uploads are kept in Postgres");
    state
        .blob
        .as_ref()
        .unwrap()
        .set_project_quota(stored + reserved as u64 + 2000);
    let ask = |size: u64| {
        floor_data::blob::upload_url(
            &state,
            &slug,
            floor::api::UploadUrlRequest {
                key: "q.bin".into(),
                size: Some(size),
                ..Default::default()
            },
        )
    };
    assert!(ask(1500).await.is_ok());
    let refused = ask(1000).await.unwrap_err().to_string();
    assert!(refused.contains("wouldn't fit"), "{refused}");

    // Usage is counted per project prefix.
    let (status, store) = call(
        &app,
        Method::POST,
        "/v1/admin/blobs/scan",
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{store}");
    let mine = store["prefixes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["project"] == slug.as_str())
        .unwrap()
        .clone();
    assert_eq!(mine["objects"], 2);

    // A lifecycle rule removes old objects under its prefix only: two days on, the 1-day rule
    // on photos/ takes the photo and leaves the clip.
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/blob-rules"),
        Some(ADMIN),
        json!([{ "prefix": "photos/", "delete_after_days": 1 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = test_state(&db);
    assert_eq!(floor_data::blob::sweep(&state).await.unwrap(), 0);
    let later = time::OffsetDateTime::now_utc() + std::time::Duration::from_secs(2 * 86_400);
    assert_eq!(floor_data::blob::sweep_at(&state, later).await.unwrap(), 1);
    let (_, page) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/blobs"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(page["objects"].as_array().unwrap().len(), 1);
    assert_eq!(page["objects"][0]["key"], "clips/cam1.mp4");

    for key in ["clips/cam1.mp4"] {
        let (status, _) = call(
            &app,
            Method::DELETE,
            &format!("/v1/projects/{slug}/blobs/objects/{key}"),
            Some(ADMIN),
            json!(null),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn backups_off_and_drill_reports(db: PgPool) {
    let app = app(db.clone());
    // This test app has no data.backups settings.
    let (status, s) = call(
        &app,
        Method::GET,
        "/v1/admin/backups",
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["configured"], false);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/admin/backups",
        Some(ADMIN),
        json!({ "kind": "full" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Drill results are recorded either way (the drill runs outside floord).
    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/admin/backups/drills",
        Some(ADMIN),
        json!({ "ok": true, "duration_secs": 14, "backup_label": "20261112-075310F",
                "notes": "restored projects [sac,sl]" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["target"], "latest");
    assert_eq!(d["recorded_by"], "admin token");
    let (_, s) = call(
        &app,
        Method::GET,
        "/v1/admin/backups",
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(s["drills"][0]["duration_secs"], 14);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/admin/backups/drills",
        Some(ADMIN),
        json!({ "ok": true, "duration_secs": -1 }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ingest_writes_rows_into_the_project_database(db: PgPool) {
    use floor_data::ingest;

    let app = app(db.clone());
    let slug = project(&db).await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/database"),
        Some(ADMIN),
        json!({ "extensions": ["timescaledb"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let rule = json!({
        "topic": format!("{slug}/+/telemetry"), "table": "readings",
        "columns": [
            { "name": "lux", "type": "double" },
            { "name": "temp_c", "type": "double", "field": "sensors.temp" }
        ],
        "time_field": "ts", "retention_days": 30
    });
    let (status, r) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/ingest/telemetry"),
        Some(ADMIN),
        rule,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/ingest/bad"),
        Some(ADMIN),
        json!({ "topic": "other/+/x", "table": "t", "columns": [{ "name": "a", "type": "double" }] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let s = test_state(&db);
    let now = time::OffsetDateTime::now_utc();
    let topic = format!("{slug}/GW-1/telemetry");
    ingest::flush(&s).await.unwrap(); // loads the rules
    // The device's own time, a day back: inside the rule's 30-day retention, which TimescaleDB
    // may apply as soon as the policy is added (a fixed date drifts out of it as time passes).
    let ts = now.unix_timestamp() - 86_400;
    let first = format!(r#"{{"lux": 31.5, "sensors": {{"temp": 40.1}}, "ts": {ts}}}"#);
    ingest::offer(&s, &slug, &topic, first.as_bytes(), now);
    ingest::offer(&s, &slug, &topic, br#"{"lux": "32"}"#, now);
    ingest::offer(&s, &slug, &topic, b"not json", now);
    ingest::offer(&s, &slug, &topic, b"[1, 2]", now);
    ingest::offer(
        &s,
        &slug,
        &format!("{slug}/GW-1/health"),
        br#"{"lux": 1}"#,
        now,
    );
    assert_eq!(ingest::flush(&s).await.unwrap(), 2);

    let (_, conn) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/database/connection"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    let mut c = PgConnection::connect(conn["url"].as_str().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, Option<f64>, Option<f64>, i64)> = sqlx::query_as(
        "SELECT device, lux, temp_c, extract(epoch FROM time)::bigint FROM readings ORDER BY lux",
    )
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], ("GW-1".to_owned(), Some(31.5), Some(40.1), ts));
    assert_eq!(rows[1].1, Some(32.0));
    let hyper: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM timescaledb_information.hypertables WHERE hypertable_name = 'readings')",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert!(hyper);
    c.close().await.unwrap();

    let (_, r) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/ingest/telemetry"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(r["rows"], 2);
    assert_eq!(r["rejected"], 2);
    assert!(r["last_error"].is_string());

    // Deleting the rule keeps the table; then the database can go.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{slug}/ingest/telemetry"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{slug}/database?confirm={slug}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// What floord does around a restart: rules load before the broker takes connections, so the
/// first message counts; the last flush at shutdown writes what was waiting; and while the
/// project's database refuses connections the rows wait instead of being dropped.
#[sqlx::test(migrator = "MIGRATOR")]
async fn ingest_keeps_rows_across_restarts_and_database_outages(db: PgPool) {
    use floor_data::ingest;

    let app = app(db.clone());
    let slug = project(&db).await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/{slug}/database"),
        Some(ADMIN),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, r) = call(
        &app,
        Method::PUT,
        &format!("/v1/projects/{slug}/ingest/telemetry"),
        Some(ADMIN),
        json!({ "topic": format!("{slug}/+/telemetry"), "table": "readings",
                "columns": [{ "name": "lux", "type": "double" }] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let role: String = sqlx::query_scalar(
        "SELECT d.role_name FROM data.databases d JOIN core.projects p ON p.id = d.project_id
         WHERE p.slug = $1",
    )
    .bind(&slug)
    .fetch_one(&db)
    .await
    .unwrap();

    // A fresh floord: rules loaded up front, a message straight away, then shutdown.
    let s = test_state(&db);
    let now = time::OffsetDateTime::now_utc();
    let topic = format!("{slug}/GW-1/telemetry");
    ingest::load(&s).await.unwrap();
    ingest::offer(&s, &slug, &topic, br#"{"lux": 1}"#, now);
    ingest::shutdown(&s).await;

    // The project's database refuses its role (as while Postgres restarts): rows wait.
    let s = test_state(&db);
    ingest::load(&s).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER ROLE \"{role}\" CONNECTION LIMIT 0"
    )))
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename = $1")
        .bind(&role)
        .execute(&db)
        .await
        .unwrap();
    ingest::offer(&s, &slug, &topic, br#"{"lux": 2}"#, now);
    ingest::offer(&s, &slug, &topic, br#"{"lux": 3}"#, now);
    assert_eq!(ingest::flush(&s).await.unwrap(), 0);
    let (_, r) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/ingest/telemetry"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(r["rejected"], 0, "{r}");
    assert!(
        r["last_error"]
            .as_str()
            .is_some_and(|e| e.starts_with("waiting for the database")),
        "{r}"
    );

    // Back again: the waiting rows and one that arrived meanwhile are written.
    ingest::offer(&s, &slug, &topic, br#"{"lux": 4}"#, now);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER ROLE \"{role}\" CONNECTION LIMIT -1"
    )))
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(ingest::flush(&s).await.unwrap(), 3);

    let (_, conn) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{slug}/database/connection"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    let mut c = PgConnection::connect(conn["url"].as_str().unwrap())
        .await
        .unwrap();
    let lux: Vec<f64> = sqlx::query_scalar("SELECT lux FROM readings ORDER BY lux")
        .fetch_all(&mut c)
        .await
        .unwrap();
    assert_eq!(lux, [1.0, 2.0, 3.0, 4.0]);
    c.close().await.unwrap();

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/{slug}/database?confirm={slug}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// A customer whose team owns `projects`, signed in: their console session token.
async fn customer(db: &PgPool, projects: &[&str]) -> String {
    let org_id = Uuid::now_v7();
    let org = fresh_slug();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org_id)
        .bind(&org)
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
async fn customers_see_only_their_projects_data(db: PgPool) {
    let app = app(db.clone());
    let mine = project(&db).await;
    let theirs = project(&db).await;
    for slug in [&mine, &theirs] {
        let (status, body) = call(
            &app,
            Method::POST,
            &format!("/v1/projects/{slug}/database"),
            Some(ADMIN),
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let kim = customer(&db, &[&mine]).await;

    // Their project's database only, without the server's figures.
    let (status, o) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/databases"),
        Some(&kim),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{o}");
    let dbs = o["databases"].as_array().unwrap();
    assert_eq!(dbs.len(), 1, "{o}");
    assert_eq!(dbs[0]["project"], mine.as_str());
    assert!(o["connections"].is_null() && o["platform"].is_null(), "{o}");
    let (status, o) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/kv-usage"),
        Some(&kim),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{o}");
    assert!(
        o.as_array()
            .unwrap()
            .iter()
            .all(|n| n["project"] == mine.as_str()),
        "{o}"
    );
    let (status, o) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/{mine}/blob-store"),
        Some(&kim),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{o}");

    // Not another team's project, and not Floor's whole server.
    for path in [
        format!("/v1/projects/{theirs}/databases"),
        format!("/v1/projects/{theirs}/kv-usage"),
        "/v1/admin/databases".to_string(),
        "/v1/admin/kv".to_string(),
        "/v1/admin/blobs".to_string(),
    ] {
        let (status, o) = call(&app, Method::GET, &path, Some(&kim), Value::Null).await;
        assert!(
            status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
            "{path}: {status} {o}"
        );
    }

    for slug in [&mine, &theirs] {
        let (status, body) = call(
            &app,
            Method::DELETE,
            &format!("/v1/projects/{slug}/database?confirm={slug}"),
            Some(ADMIN),
            Value::Null,
        )
        .await;
        assert!(status.is_success(), "{body}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn kv_atomics_locks_and_rate_limits(db: PgPool) {
    use floor_data::{coord, kv};
    use std::time::Duration;

    let s = test_state(&db);
    let slug = project(&db).await;
    let project_id = floor_core::projects::id_for_slug(&db, &slug).await.unwrap();

    // Set-if-absent: the first writer wins.
    let first = kv::put_if(
        &s,
        &slug,
        "seen:1",
        b"a",
        None,
        Some(60),
        kv::Expect::Absent,
    )
    .await
    .unwrap();
    let second = kv::put_if(&s, &slug, "seen:1", b"b", None, None, kv::Expect::Absent)
        .await
        .unwrap();
    assert!(first.is_some() && second.is_none());
    assert_eq!(kv::get(&s, &slug, "seen:1").await.unwrap().value, b"a");

    // Compare and set.
    assert!(
        kv::put_if(
            &s,
            &slug,
            "seen:1",
            b"c",
            None,
            None,
            kv::Expect::Value(b"a")
        )
        .await
        .unwrap()
        .is_some()
    );
    assert!(
        kv::put_if(
            &s,
            &slug,
            "seen:1",
            b"d",
            None,
            None,
            kv::Expect::Value(b"a")
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(!kv::delete_if(&s, &slug, "seen:1", b"a").await.unwrap());
    assert!(kv::delete_if(&s, &slug, "seen:1", b"c").await.unwrap());

    // Counters, also under concurrency.
    assert_eq!(kv::incr(&s, &slug, "n", 5, None).await.unwrap(), 5);
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let (s, slug) = (s.clone(), slug.clone());
        tasks.push(tokio::spawn(async move {
            kv::incr(&s, &slug, "n", 1, None).await.unwrap()
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(kv::incr(&s, &slug, "n", 0, None).await.unwrap(), 25);
    kv::put(&s, &slug, "text", b"\"hi\"", Some("application/json"), None)
        .await
        .unwrap();
    assert!(
        kv::incr(&s, &slug, "text", 1, None).await.is_err(),
        "not a number"
    );

    // Locks: one holder at a time, fencing tokens grow, renew and unlock by token.
    let ttl = Duration::from_secs(30);
    let a = coord::try_lock(&db, project_id, "ota:gw-1", "engine:boot1:1", ttl)
        .await
        .unwrap()
        .unwrap();
    assert!(
        coord::try_lock(&db, project_id, "ota:gw-1", "engine:boot1:2", ttl)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        coord::renew(&db, project_id, "ota:gw-1", a, ttl)
            .await
            .unwrap()
    );
    assert!(
        !coord::unlock(&db, project_id, "ota:gw-1", a + 1000)
            .await
            .unwrap()
    );
    assert!(coord::unlock(&db, project_id, "ota:gw-1", a).await.unwrap());
    let b = coord::lock(
        &db,
        project_id,
        "ota:gw-1",
        "engine:boot1:2",
        ttl,
        Duration::from_millis(100),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(b > a, "fencing tokens grow");
    assert!(
        !coord::renew(&db, project_id, "ota:gw-1", a, ttl)
            .await
            .unwrap(),
        "the old token lost it"
    );
    // A link closing lets go of its locks; a floord restart lets go of the old run's.
    assert_eq!(
        coord::unlock_holder(&db, "engine:boot1:2").await.unwrap(),
        1
    );
    coord::try_lock(&db, project_id, "x", "engine:boot1:3", ttl)
        .await
        .unwrap()
        .unwrap();
    coord::try_lock(&db, project_id, "y", "engine:boot2:1", ttl)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(coord::unlock_stale_engines(&db, "boot2").await.unwrap(), 1);
    assert!(
        coord::try_lock(&db, project_id, "y", "engine:boot2:9", ttl)
            .await
            .unwrap()
            .is_none()
    );

    // Rate limits hold under concurrency: 30 hits on a limit of 10.
    let mut tasks = Vec::new();
    for _ in 0..30 {
        let db = db.clone();
        tasks.push(tokio::spawn(async move {
            coord::rate_limit(&db, project_id, "claims:1.2.3.4", 10, 60_000, 1)
                .await
                .unwrap()
                .allowed
        }));
    }
    let mut allowed = 0;
    for t in tasks {
        allowed += usize::from(t.await.unwrap());
    }
    assert_eq!(allowed, 10);
    let d = coord::rate_limit(&db, project_id, "claims:1.2.3.4", 10, 60_000, 1)
        .await
        .unwrap();
    assert!(!d.allowed && d.retry_after_ms > 0 && d.remaining == 0);
    assert!(
        coord::rate_limit(&db, project_id, "k", 0, 60_000, 1)
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn sql_editor_reads_writes_and_holds_writes_for_a_commit(db: PgPool) {
    let app = app(db.clone());
    let slug = project(&db).await;
    let base = format!("/v1/projects/{slug}");
    let run = |sql: &str, write: bool| json!({ "sql": sql, "write": write });

    // No database yet.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("select 1", false),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("{base}/database"),
        Some(ADMIN),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // A table, made through a write that is committed.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("create table lights (id int primary key, zone text, dim int); insert into lights values (1, 'Clifton', 100)", true),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("multiple commands"),
        "{body}"
    );
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run(
            "create table lights (id int primary key, zone text, dim int)",
            true,
        ),
    )
    .await;
    let id = body["pending"]["id"].as_str().unwrap().to_owned();
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/pending/{id}/commit"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "committed");
    // Committed once only.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/pending/{id}/commit"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run(
            "insert into lights select g, 'Clifton', 100 from generate_series(1, 1200) g",
            true,
        ),
    )
    .await;
    assert_eq!(body["rows_affected"], 1200, "{body}");
    let id = body["pending"]["id"].as_str().unwrap().to_owned();
    call(
        &app,
        Method::POST,
        &format!("{base}/sql/pending/{id}/commit"),
        Some(ADMIN),
        json!(null),
    )
    .await;

    // A read: the first 1,000 rows, the rest counted, values as Postgres spells them.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run(
            "select id, zone, dim, null as nothing from lights order by id;",
            false,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["row_count"], 1200);
    assert_eq!(body["truncated"], true);
    assert_eq!(body["rows"].as_array().unwrap().len(), 1000);
    assert_eq!(body["rows"][0], json!(["1", "Clifton", "100", null]));
    assert_eq!(body["columns"][0], json!({ "name": "id", "type": "int4" }));

    // A read can't write, not even by ending its transaction first.
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("delete from lights", false),
    )
    .await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{body}"
    );
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("select 1; delete from lights", false),
    )
    .await;
    assert!(body["error"].is_object(), "{body}");
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("commit; delete from lights", false),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("set statement_timeout = 0", false),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // An error says where.
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("select *\nfrom lamps", false),
    )
    .await;
    assert_eq!(body["error"]["code"], "42P01", "{body}");
    assert_eq!(body["error"]["line"], 2);

    // A write rolled back changes nothing.
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run(
            "update lights set dim = 70 where id <= 3 returning id, dim",
            true,
        ),
    )
    .await;
    assert_eq!(body["rows_affected"], 3, "{body}");
    assert_eq!(body["rows"][0], json!(["1", "70"]));
    let id = body["pending"]["id"].as_str().unwrap().to_owned();
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/pending/{id}/rollback"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(body["outcome"], "rolled_back");
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("select count(*) from lights where dim = 70", false),
    )
    .await;
    assert_eq!(body["rows"][0][0], "0");

    // Explain plans without running.
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/explain"),
        Some(ADMIN),
        json!({ "sql": "delete from lights" }),
    )
    .await;
    assert!(
        body["rows"][0][0].as_str().unwrap().contains("Delete on"),
        "{body}"
    );
    let (_, body) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/run"),
        Some(ADMIN),
        run("select count(*) from lights", false),
    )
    .await;
    assert_eq!(body["rows"][0][0], "1200");

    // The schema the role sees, which doesn't wait for a table someone else has locked: a long
    // `ALTER TABLE` holds this lock too.
    let (_, conn) = call(
        &app,
        Method::GET,
        &format!("{base}/database/connection"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    let mut c = PgConnection::connect(conn["url"].as_str().unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE outages (id int, day date) PARTITION BY RANGE (day);
         CREATE TABLE outages_2026 PARTITION OF outages FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');
         INSERT INTO outages SELECT i, '2026-12-22' FROM generate_series(1, 5000) i;
         CREATE TABLE fresh (id int);
         ANALYZE lights; ANALYZE outages",
    )
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::raw_sql("BEGIN; LOCK TABLE lights, outages IN ACCESS EXCLUSIVE MODE")
        .execute(&mut c)
        .await
        .unwrap();
    let schema = format!("{base}/sql/schema");
    let (status, body) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        call(&app, Method::GET, &schema, Some(ADMIN), json!(null)),
    )
    .await
    .expect("the list of tables waited for a locked table");
    sqlx::raw_sql("ROLLBACK").execute(&mut c).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    let t = body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "lights")
        .unwrap();
    assert_eq!(
        t["columns"][0],
        json!({ "name": "id", "type": "integer", "nullable": false, "primary_key": true })
    );
    // Postgres's estimates, which an analyze brings up to date: for a partitioned table, its
    // partitions'. A table that was never analyzed has none yet.
    let table = |name: &str| {
        let all = body.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap().clone()
    };
    for name in ["lights", "outages"] {
        let exact: i64 = sqlx::query_scalar(
            "SELECT coalesce((SELECT sum(pg_total_relation_size(t.relid)) FROM pg_partition_tree($1::regclass) t),
                             pg_total_relation_size($1::regclass))::bigint",
        )
        .bind(name)
        .fetch_one(&mut c)
        .await
        .unwrap();
        let size = table(name)["size_bytes"].as_i64().unwrap();
        assert!(size > 0 && size <= exact, "{name}: {size} of {exact}");
        assert!(size * 2 > exact, "{name}: {size} of {exact}");
    }
    assert_eq!(table("outages")["rows_estimate"], 5000);
    assert_eq!(table("fresh")["size_bytes"], json!(null));

    // Saved queries, one name each.
    let (status, q) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/queries"),
        Some(ADMIN),
        json!({ "name": "Quiet lights", "sql": "select 1" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{q}");
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/queries"),
        Some(ADMIN),
        json!({ "name": "Quiet lights", "sql": "select 2" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let qid = q["id"].as_str().unwrap();
    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("{base}/sql/queries/{qid}"),
        Some(ADMIN),
        json!({ "name": "Quiet lights", "sql": "select 3" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sql"], "select 3");
    let (_, list) = call(
        &app,
        Method::GET,
        &format!("{base}/sql/queries"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("{base}/sql/queries/{qid}"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Every run is in the history, with how it ended.
    let (_, runs) = call(
        &app,
        Method::GET,
        &format!("{base}/sql/history?limit=100"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    let outcomes: Vec<&str> = runs
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["outcome"].as_str().unwrap())
        .collect();
    assert!(
        outcomes.contains(&"committed")
            && outcomes.contains(&"rolled_back")
            && outcomes.contains(&"error"),
        "{outcomes:?}"
    );

    call(
        &app,
        Method::DELETE,
        &format!("{base}/database"),
        Some(ADMIN),
        json!(null),
    )
    .await;
}

/// One project's SQL can't fill Floor's memory or take every place there is to run a statement.
#[sqlx::test(migrator = "MIGRATOR")]
async fn sql_editor_keeps_one_project_within_its_share(db: PgPool) {
    let app = app(db.clone());
    let slug = project(&db).await;
    let base = format!("/v1/projects/{slug}");
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("{base}/database"),
        Some(ADMIN),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let run = |sql: &str, write: bool| {
        let (app, url) = (app.clone(), format!("{base}/sql/run"));
        let body = json!({ "sql": sql, "write": write });
        async move { call(&app, Method::POST, &url, Some(ADMIN), body).await }
    };

    // Postgres writes errors and warnings to its own log too, and GitHub's runner prints that log
    // when the job ends: for hours, with these in it.
    let quiet = format!("ALTER ROLE \"{slug}_app\" SET log_min_messages = 'panic'");
    sqlx::raw_sql(sqlx::AssertSqlSafe(quiet))
        .execute(&db)
        .await
        .unwrap();

    // One value of 200 MB: refused, whatever carries it. A long one that fits is cut.
    let huge = "repeat('x', 200000000)";
    for sql in [
        format!("select {huge}"),
        format!("do $$ begin raise exception '%', {huge}; end $$"),
        format!("do $$ begin raise warning '%', {huge}; end $$"),
    ] {
        let (status, body) = run(&sql, false).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let e = body["error"]["message"].as_str().unwrap_or_default();
        assert!(e.contains("more than 32 MB"), "{sql}: {e}");
    }
    let (_, body) = run("select repeat('x', 20000000)", false).await;
    assert_eq!(
        body["rows"][0][0].as_str().unwrap().chars().count(),
        10_001,
        "{}",
        body["error"]
    );

    // A long table: its first rows, and that there are more.
    let (_, body) = run(
        "select g, repeat('y', 1000) from generate_series(1, 200000) g",
        false,
    )
    .await;
    assert_eq!(body["rows"].as_array().unwrap().len(), 1000);
    assert_eq!(body["truncated"], true);
    assert_eq!(body["more"], true);
    let counted = body["row_count"].as_u64().unwrap();
    assert!((1000..200_000).contains(&counted), "{counted}");

    // A write cut that way changes nothing.
    let (_, body) = run("create table notes (body text)", true).await;
    let id = body["pending"]["id"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{base}/sql/pending/{id}/commit"),
        Some(ADMIN),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = run(
        &format!("insert into notes select {huge} returning body"),
        true,
    )
    .await;
    assert!(body["error"].is_object(), "{}", body["error"]);
    assert!(body["pending"].is_null());
    let (_, body) = run("select count(*) from notes", false).await;
    assert_eq!(body["rows"][0][0], "0");

    // Three at once, and the fourth waits its turn.
    let slow: Vec<_> = (0..3)
        .map(|_| tokio::spawn(run("select pg_sleep(3)", false)))
        .collect();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let (status, body) = run("select 1", false).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    for s in slow {
        let (status, body) = s.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["error"].is_null(), "{body}");
    }
    let (status, _) = run("select 1", false).await;
    assert_eq!(status, StatusCode::OK);
}
