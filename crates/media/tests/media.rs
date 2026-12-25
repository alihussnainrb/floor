//! Media against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs) and a fake
//! MediaMTX API that records what Floor configures and reports the paths the test sets.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::{delete, get, patch, post};
use base64::Engine;
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_media::{MediaConfig, MediaState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

#[derive(Default)]
struct FakeMtx {
    /// path → (ready, bytes received, readers)
    paths: Mutex<HashMap<String, (bool, u64, usize)>>,
    /// path → its configuration
    configured: Mutex<HashMap<String, Value>>,
    /// Every request carried a Floor token allowing the API.
    unauthorized: Mutex<usize>,
}

fn authorized(fake: &FakeMtx, headers: &HeaderMap) {
    let ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(claims)
        .is_some_and(|c| c["mediamtx_permissions"] == json!([{ "action": "api" }]));
    if !ok {
        *fake.unauthorized.lock().unwrap() += 1;
    }
}

async fn paths(State(f): State<Arc<FakeMtx>>, h: HeaderMap) -> axum::Json<Value> {
    authorized(&f, &h);
    let items: Vec<Value> = f
        .paths
        .lock()
        .unwrap()
        .iter()
        .map(|(name, (ready, bytes, readers))| {
            json!({ "name": name, "ready": ready, "bytesReceived": bytes, "tracks": ["H264"],
                    "readers": vec![json!({"type": "webRTCSession"}); *readers] })
        })
        .collect();
    axum::Json(json!({ "itemCount": items.len(), "items": items }))
}

async fn config_list(State(f): State<Arc<FakeMtx>>, h: HeaderMap) -> axum::Json<Value> {
    authorized(&f, &h);
    let mut items: Vec<Value> = vec![json!({ "name": "all_others" })];
    items.extend(
        f.configured
            .lock()
            .unwrap()
            .keys()
            .map(|k| json!({ "name": k })),
    );
    axum::Json(json!({ "items": items }))
}

async fn config_add(
    State(f): State<Arc<FakeMtx>>,
    h: HeaderMap,
    Path(name): Path<String>,
    axum::Json(conf): axum::Json<Value>,
) -> StatusCode {
    authorized(&f, &h);
    let mut c = f.configured.lock().unwrap();
    if c.contains_key(&name) {
        return StatusCode::BAD_REQUEST;
    }
    c.insert(name, conf);
    StatusCode::OK
}

async fn config_patch(
    State(f): State<Arc<FakeMtx>>,
    h: HeaderMap,
    Path(name): Path<String>,
    axum::Json(conf): axum::Json<Value>,
) -> StatusCode {
    authorized(&f, &h);
    f.configured.lock().unwrap().insert(name, conf);
    StatusCode::OK
}

async fn config_delete(
    State(f): State<Arc<FakeMtx>>,
    h: HeaderMap,
    Path(name): Path<String>,
) -> StatusCode {
    authorized(&f, &h);
    match f.configured.lock().unwrap().remove(&name) {
        Some(_) => StatusCode::OK,
        None => StatusCode::NOT_FOUND,
    }
}

async fn fake_mtx() -> (String, Arc<FakeMtx>) {
    let f = Arc::new(FakeMtx::default());
    let app = Router::new()
        .route("/v3/paths/list", get(paths))
        .route("/v3/config/paths/list", get(config_list))
        .route("/v3/config/paths/add/{*name}", post(config_add))
        .route("/v3/config/paths/patch/{*name}", patch(config_patch))
        .route("/v3/config/paths/delete/{*name}", delete(config_delete))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, f)
}

/// A JWT's claims, unverified.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).unwrap_or("");
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn pushed(db: &PgPool) -> Value {
    sqlx::query_scalar(
        "SELECT desired -> 'media.push' FROM devices.devices WHERE hardware_id = 'SL-CAM-01'",
    )
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn cameras_leases_push_and_recording(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let project_id = floor_core::projects::id_for_slug(&db, "sl").await.unwrap();
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key)
         VALUES ($1, $2, 'SL-CAM-01', 'active', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(vec![4u8; 65])
    .execute(&db)
    .await
    .unwrap();

    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let realtime = floor_realtime::RealtimeState::new(identity.clone());
    let (mtx_url, fake) = fake_mtx().await;
    let config = MediaConfig {
        api_url: mtx_url,
        whep_base: "https://media.floor.test".into(),
        ffmpeg: None,
        lease_ttl: Duration::from_secs(2),
        grace: Duration::from_secs(1),
        ..MediaConfig::dev()
    };
    let media =
        MediaState::new(db.clone(), secrets, config, realtime, "http://floor.test").unwrap();
    let project = floor_media::http::project_router(media.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = Router::new()
        .nest("/admin", floor_media::http::admin_router(media.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project);
    let app = Router::new().nest("/v1", v1);

    // Cameras: one on demand, one recorded.
    let (status, bad) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/media/cameras",
        json!({"name": "gate-1", "device": "NOPE", "stream": "cam1"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (status, c1) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/media/cameras",
        json!({"name": "gate-1", "label": "Gate 1 entry", "device": "SL-CAM-01", "stream": "cam1"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{c1}");
    assert_eq!(c1["path"], "sl/SL-CAM-01/cam1");
    assert_eq!(c1["status"], "idle");
    let (status, _) = call(&app, Method::POST, "/v1/projects/sl/media/cameras",
        json!({"name": "gate-2", "device": "SL-CAM-01", "stream": "cam2", "record": true, "record_days": 3})).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/media/cameras",
        json!({"name": "gate-x", "device": "SL-CAM-01", "stream": "cam1"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The recorded camera pushes all the time and MediaMTX records it.
    media.tick().await;
    assert_eq!(pushed(&db).await, json!(["cam2"]));
    {
        let conf = fake.configured.lock().unwrap();
        let c = &conf["sl/SL-CAM-01/cam2"];
        assert_eq!(c["record"], true);
        assert_eq!(c["recordDeleteAfter"], "72h");
        assert_eq!(c["recordFormat"], "fmp4");
    }

    // A viewer lease makes gate-1 push; its token reads gate-1 only.
    let (status, lease) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/media/leases",
        json!({"cameras": ["gate-1"], "viewer": "Bilal"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{lease}");
    assert_eq!(pushed(&db).await, json!(["cam1", "cam2"]));
    assert_eq!(
        lease["cameras"][0]["whep_url"],
        "https://media.floor.test/sl/SL-CAM-01/cam1/whep"
    );
    assert_eq!(lease["renew_every_secs"], 1);
    assert_eq!(lease["held_by"], "admin token");
    let c = claims(lease["token"].as_str().unwrap());
    assert_eq!(c["token_use"], "viewer");
    assert_eq!(
        c["mediamtx_permissions"],
        json!([{ "action": "read", "path": "sl/SL-CAM-01/cam1" }, { "action": "playback", "path": "sl/SL-CAM-01/cam1" }])
    );
    let (_, c1) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/media/cameras/gate-1",
        Value::Null,
    )
    .await;
    assert_eq!(c1["status"], "starting");
    assert_eq!(c1["leases"], 1);

    // MediaMTX reports it publishing: live, with a bitrate on the next poll.
    fake.paths
        .lock()
        .unwrap()
        .insert("sl/SL-CAM-01/cam1".into(), (true, 0, 1));
    media.tick().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    fake.paths
        .lock()
        .unwrap()
        .insert("sl/SL-CAM-01/cam1".into(), (true, 100_000, 1));
    media.tick().await;
    let (_, c1) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/media/cameras/gate-1",
        Value::Null,
    )
    .await;
    assert_eq!(c1["status"], "live", "{c1}");
    assert!(c1["bitrate_kbps"].as_i64().unwrap() > 300, "{c1}");
    assert_eq!(c1["readers"], 1);
    assert_eq!(c1["tracks"], json!(["H264"]));

    // Renewing keeps it; letting it lapse stops gate-1 after the grace period.
    let id = lease["id"].as_str().unwrap();
    let (status, renewed) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/media/leases/{id}/renew"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(renewed["token"], lease["token"]);
    tokio::time::sleep(Duration::from_millis(2200)).await;
    media.tick().await;
    assert_eq!(
        pushed(&db).await,
        json!(["cam1", "cam2"]),
        "still within the grace period"
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    media.tick().await;
    assert_eq!(pushed(&db).await, json!(["cam2"]));
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/media/leases/{id}/renew"),
        Value::Null,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a lapsed lease can't be renewed"
    );

    // A pinned lease (a control-room wall) outlives the TTL until ended.
    let (_, wall) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/media/leases",
        json!({"cameras": ["gate-1", "gate-2"], "viewer": "Control room wall", "pinned": true}),
    )
    .await;
    assert_eq!(wall["expires_at"], Value::Null);
    tokio::time::sleep(Duration::from_millis(2200)).await;
    media.tick().await;
    assert_eq!(pushed(&db).await, json!(["cam1", "cam2"]));
    let (_, open) = call(&app, Method::GET, "/v1/admin/media/leases", Value::Null).await;
    assert_eq!(open.as_array().unwrap().len(), 1);
    assert_eq!(open[0]["token"], "", "listing never hands out tokens");

    // Recording off: MediaMTX forgets the path; with the wall gone nothing pushes.
    let (_, c2) = call(
        &app,
        Method::PATCH,
        "/v1/projects/sl/media/cameras/gate-2",
        json!({"record": false}),
    )
    .await;
    assert_eq!(c2["record"], false);
    let wall_id = wall["id"].as_str().unwrap();
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/sl/media/leases/{wall_id}"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    media.tick().await;
    media.tick().await;
    assert_eq!(pushed(&db).await, json!([]));
    let configured: HashSet<String> = fake.configured.lock().unwrap().keys().cloned().collect();
    assert!(configured.is_empty(), "{configured:?}");

    // Snapshots need ffmpeg; the overview adds it all up.
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/media/cameras/gate-1/snapshot",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, o) = call(&app, Method::GET, "/v1/admin/media", Value::Null).await;
    assert_eq!(o["mediamtx"], true);
    assert_eq!(o["cameras"], 2);
    // Still "publishing" in the fake, but no new bytes: 0 kbps reads as a weak signal.
    assert_eq!(o["weak"], 1, "{o}");
    assert_eq!(o["leases"], 0);
    assert_eq!(
        *fake.unauthorized.lock().unwrap(),
        0,
        "every API call carried an api token"
    );

    // Removing a camera removes its leases' rows too.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/projects/sl/media/cameras/gate-2",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/media/cameras",
        Value::Null,
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

/// Floor runs MediaMTX's unit itself: started with the first camera, stopped after the last.
#[sqlx::test(migrator = "MIGRATOR")]
async fn mediamtx_runs_only_while_a_project_has_a_camera(db: PgPool) {
    use std::os::unix::fs::PermissionsExt;

    let (mtx_url, _mtx) = fake_mtx().await;
    let dir = std::env::temp_dir().join(format!("floor-media-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let (systemctl, asked) = (dir.join("systemctl"), dir.join("asked"));
    let script = |exit: i32| {
        // Written beside it and moved: a file being written can't be run.
        let new = dir.join("new");
        std::fs::write(
            &new,
            format!(
                "#!/bin/sh\necho \"$2 $3\" >> {}\nexit {exit}\n",
                asked.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&new, &systemctl).unwrap();
    };
    let asked = || {
        let lines = std::fs::read_to_string(&asked).unwrap_or_default();
        let _ = std::fs::remove_file(&asked);
        lines.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    script(0);

    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let s = MediaState::new(
        db.clone(),
        secrets,
        MediaConfig {
            api_url: mtx_url,
            unit: Some("mediamtx.service".into()),
            systemctl: systemctl.clone(),
            ..MediaConfig::dev()
        },
        floor_realtime::RealtimeState::new(identity),
        "http://floor.test",
    )
    .unwrap();
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let project_id = floor_core::projects::id_for_slug(&db, "sl").await.unwrap();
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key)
         VALUES ($1, $2, 'SL-CAM-01', 'active', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(vec![4u8; 65])
    .execute(&db)
    .await
    .unwrap();

    // No camera: stopped once, and off rather than down.
    s.tick().await;
    s.tick().await;
    assert_eq!(asked(), ["stop mediamtx.service"]);
    let o = floor_media::cameras::overview(&s).await.unwrap();
    assert!(!o.mediamtx && !o.needed);

    // The first camera starts it, and it's answering in the same round.
    let camera = floor::api::CreateCamera {
        name: "gate-1".into(),
        label: String::new(),
        device: "SL-CAM-01".into(),
        stream: "cam1".into(),
        on_demand: true,
        record: false,
        record_days: None,
    };
    floor_media::cameras::create(&s, "sl", camera)
        .await
        .unwrap();
    s.tick().await;
    s.tick().await;
    assert_eq!(asked(), ["start mediamtx.service"]);
    let o = floor_media::cameras::overview(&s).await.unwrap();
    assert!(o.mediamtx && o.needed);

    // The last one gone stops it; one that couldn't be stopped is tried again.
    floor_media::cameras::delete(&s, "sl", "gate-1")
        .await
        .unwrap();
    script(1);
    s.tick().await;
    script(0);
    s.tick().await;
    s.tick().await;
    assert_eq!(asked(), ["stop mediamtx.service", "stop mediamtx.service"]);
    let o = floor_media::cameras::overview(&s).await.unwrap();
    assert!(!o.mediamtx && !o.needed);
    let _ = std::fs::remove_dir_all(&dir);
}
