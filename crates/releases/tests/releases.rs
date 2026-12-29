//! Releases against a real Postgres (`DATABASE_URL`) and S3-compatible storage (`S3_ENDPOINT`,
//! `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, `S3_REGION`; skipped without them),
//! with offers to devices captured instead of published to a broker.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_data::blob::BlobConfig;
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_releases::ReleasesState;
use http_body_util::BodyExt;
use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::EncodePublicKey;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

/// What was published: (topic, payload, retain).
type Sent = Arc<Mutex<Vec<(String, Vec<u8>, bool)>>>;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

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

fn sign(key: &SigningKey, bytes: &[u8]) -> String {
    let sig: Signature = key.sign_prehash(&Sha256::digest(bytes)).unwrap();
    base64::engine::general_purpose::STANDARD.encode(sig.to_der().as_bytes())
}

async fn put(url: &Value, bytes: Vec<u8>) {
    let mut req = reqwest::Client::new().put(url["url"].as_str().unwrap());
    for (k, v) in url["headers"].as_object().unwrap() {
        req = req.header(k, v.as_str().unwrap());
    }
    let res = req.body(bytes).send().await.unwrap();
    assert!(res.status().is_success(), "{}", res.status());
}

async fn add_device(db: &PgPool, project: Uuid, hw: &str, kind: &str, labels: Value) {
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, kind, status, public_key, labels, firmware_version)
         VALUES ($1, $2, $3, $4, 'active', $5, $6, '3.0.10')",
    )
    .bind(Uuid::now_v7())
    .bind(project)
    .bind(hw)
    .bind(kind)
    .bind(vec![4u8; 65])
    .bind(labels)
    .execute(db)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn upload_verify_and_roll_out_in_rings(db: PgPool) {
    let Some(s3) = s3_env() else {
        eprintln!("skipped: S3_* not set");
        return;
    };
    // A unique project per run: the bucket is shared.
    let slug = format!("r{}", &Uuid::now_v7().simple().to_string()[20..]);
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: slug.clone(),
            name: "Releases test".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let project = floor_core::projects::id_for_slug(&db, &slug).await.unwrap();
    for hw in ["GW-1", "GW-2", "GW-3"] {
        add_device(&db, project, hw, "sl-gateway", json!({})).await;
    }
    add_device(
        &db,
        project,
        "GW-B",
        "sl-gateway",
        json!({ "channel": "beta" }),
    )
    .await;
    add_device(&db, project, "SW-1", "sl-switch", json!({})).await;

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
        "http://floor.test",
    );
    let realtime = floor_realtime::RealtimeState::new(identity.clone());
    let sent: Sent = Arc::default();
    let sink = sent.clone();
    let news: Arc<Mutex<Vec<floor_releases::RolloutNews>>> = Arc::default();
    let heard = news.clone();
    let rel = ReleasesState::new(db.clone(), secrets, Some(data), realtime)
        .unwrap()
        .with_publisher(Arc::new(move |t, p, r| {
            sink.lock().unwrap().push((t, p, r))
        }))
        .with_listener(Arc::new(move |n| {
            heard.lock().unwrap().push(n);
            Box::pin(async {})
        }));
    let project_api = floor_releases::http::project_router(rel.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = Router::new()
        .nest("/admin", floor_releases::http::admin_router(rel.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project_api);
    let app = Router::new().nest("/v1", v1);
    let p = |rest: &str| format!("/v1/projects/{slug}{rest}");

    // A signing key; announcing needs one, and a signature that matches it.
    let key = SigningKey::from_slice(&[9u8; 32]).unwrap();
    let pem = key
        .verifying_key()
        .to_public_key_pem(Default::default())
        .unwrap();
    let firmware = b"\x7fESP firmware image 3.0.11 \x00\x01\x02".repeat(5000);
    let announce = |version: &str, sig: String, bytes: &[u8]| {
        json!({ "target": "sl-gateway", "kind": "firmware", "version": version, "channel": "stable",
                "notes": "fixes MQTT reconnect", "size_bytes": bytes.len(),
                "sha256": hex::encode(Sha256::digest(bytes)), "signature": sig })
    };
    let (status, _) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.11", sign(&key, &firmware), &firmware),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "no key yet");
    let (status, bad) = call(
        &app,
        Method::POST,
        &p("/signing-keys"),
        json!({"name": "sl-fw-2026", "public_key": "nope"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (status, k) = call(
        &app,
        Method::POST,
        &p("/signing-keys"),
        json!({"name": "sl-fw-2026", "public_key": pem}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{k}");
    assert_eq!(k["fingerprint"].as_str().unwrap().len(), 64);
    let other = SigningKey::from_slice(&[3u8; 32]).unwrap();
    let (status, bad) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.11", sign(&other, &firmware), &firmware),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");

    // Announce, upload, verify.
    let (status, created) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.11", sign(&key, &firmware), &firmware),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["release"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["release"]["status"], "pending");
    let (status, early) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/verify")),
        Value::Null,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "nothing uploaded yet: {early}"
    );
    put(&created["upload"], firmware.clone()).await;
    let (status, r) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/verify")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["status"], "verified");
    assert_eq!(r["signed_by"], "sl-fw-2026");
    let (status, _) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.11", sign(&key, &firmware), &firmware),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "versions are unique");

    // A different file than announced is rejected.
    let (_, swapped) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.12", sign(&key, &firmware), &firmware),
    )
    .await;
    let swapped_id = swapped["release"]["id"].as_str().unwrap().to_owned();
    // The upload URL is signed for the announced size: the store refuses another length.
    let res = reqwest::Client::new()
        .put(swapped["upload"]["url"].as_str().unwrap())
        .body(b"something else entirely".to_vec())
        .send()
        .await;
    assert!(res.map_or(true, |r| !r.status().is_success()));
    // Same length, other bytes: the hash check catches it.
    let mut other = firmware.clone();
    other[0] ^= 0xff;
    put(&swapped["upload"], other).await;
    let (_, r2) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{swapped_id}/verify")),
        Value::Null,
    )
    .await;
    assert_eq!(r2["status"], "rejected");
    assert!(r2["problem"].as_str().unwrap().contains("SHA-256"), "{r2}");
    let (status, _) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{swapped_id}/rollout")),
        json!({}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "rejected releases don't roll out"
    );

    // Roll out: stable reaches all four gateways (the beta one too), not the switch.
    let (status, ro) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/rollout")),
        json!({"rings": [25, 100], "soak_minutes": 0, "fail_percent": 50, "install_minutes": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{ro}");
    assert_eq!(ro["total"], 4);
    assert_eq!(ro["rings"][0]["devices"], 1);
    assert_eq!(ro["rings"][1]["devices"], 3);
    let offers: Vec<(String, Value)> = sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, p, retain)| t.ends_with("/ota") && !p.is_empty() && *retain)
        .map(|(t, p, _)| (t.clone(), serde_json::from_slice(p).unwrap()))
        .collect();
    assert_eq!(offers.len(), 1, "ring 1 only");
    let (topic, offer) = &offers[0];
    let first_hw = topic.split('/').nth(1).unwrap().to_owned();
    assert_eq!(offer["version"], "3.0.11");
    assert_eq!(offer["sha256"], hex::encode(Sha256::digest(&firmware)));
    assert_eq!(offer["key"], "sl-fw-2026");
    // The device can download it through the offer's link.
    let got = reqwest::get(offer["url"].as_str().unwrap())
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(got.as_ref(), firmware.as_slice());

    // It installs; ring 1 is done and (no soak) ring 2 opens.
    let report = |hw: String, state: Value| {
        let rel = rel.clone();
        let slug = slug.clone();
        async move {
            rel.status(&slug, &hw, state.to_string().as_bytes())
                .await
                .unwrap()
        }
    };
    report(
        first_hw.clone(),
        json!({"release": id, "state": "downloading", "progress": 40}),
    )
    .await;
    report(
        first_hw.clone(),
        json!({"release": id, "state": "installed", "version": "3.0.11"}),
    )
    .await;
    let fw: String = sqlx::query_scalar(
        "SELECT firmware_version FROM devices.devices WHERE hardware_id = $1 AND project_id = $2",
    )
    .bind(&first_hw)
    .bind(project)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(fw, "3.0.11");
    // The device's own page: what it installed, not every release for its type.
    let (status, ups) = call(
        &app,
        Method::GET,
        &p(&format!("/devices/{first_hw}/updates")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ups}");
    assert_eq!(ups[0]["version"], "3.0.11");
    assert_eq!(ups[0]["state"], "installed");
    let (status, _) = call(&app, Method::GET, &p("/devices/none/updates"), Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    rel.tick().await.unwrap();
    rel.tick().await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &p(&format!("/releases/{id}")),
        Value::Null,
    )
    .await;
    assert_eq!(d["rollout"]["ring"], 2, "{d}");
    let offered: Vec<String> = d["devices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["state"] == "offered")
        .map(|x| x["device"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(offered.len(), 3);

    // Two of the three roll back: past 50% failed of attempted, it pauses itself.
    report(
        offered[0].clone(),
        json!({"release": id, "state": "rolled_back", "error": "watchdog reset"}),
    )
    .await;
    report(
        offered[1].clone(),
        json!({"release": id, "state": "failed", "error": "flash write error"}),
    )
    .await;
    rel.tick().await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &p(&format!("/releases/{id}")),
        Value::Null,
    )
    .await;
    assert_eq!(d["rollout"]["state"], "paused", "{d}");
    assert!(
        d["rollout"]["paused_reason"]
            .as_str()
            .unwrap()
            .contains("2 of 4"),
        "{d}"
    );
    let timeline: Vec<String> = d["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        timeline.iter().any(|m| m.contains("watchdog reset")),
        "{timeline:?}"
    );
    assert!(
        timeline.iter().any(|m| m.starts_with("Paused itself")),
        "{timeline:?}"
    );

    {
        let news = news.lock().unwrap();
        let paused: Vec<_> = news.iter().filter(|n| n.kind == "release.paused").collect();
        assert_eq!(paused.len(), 1, "{news:?}");
        assert_eq!(paused[0].project, slug);
        assert_eq!(paused[0].started_by, "admin token");
        assert_eq!(paused[0].data["failed"], 2);
        assert_eq!(paused[0].data["target"], "sl-gateway");
        assert!(
            paused[0].data["reason"]
                .as_str()
                .unwrap()
                .contains("2 of 4"),
            "{paused:?}"
        );
    }

    // Resuming accepts those two; the last device then stays silent past install_minutes.
    let (status, resumed) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/rollout/resume")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resumed["state"], "rolling", "{resumed}");
    sqlx::query("UPDATE releases.targets SET offered_at = now() - interval '2 minutes' WHERE release_id = $1 AND state = 'offered'")
        .bind(Uuid::parse_str(&id).unwrap())
        .execute(&db)
        .await
        .unwrap();
    rel.tick().await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &p(&format!("/releases/{id}")),
        Value::Null,
    )
    .await;
    // One new failure of one new attempt: over the threshold again.
    assert_eq!(d["rollout"]["state"], "paused", "{d}");
    assert!(
        d["rollout"]["paused_reason"]
            .as_str()
            .unwrap()
            .contains("since it was resumed"),
        "{d}"
    );
    assert!(d["devices"].as_array().unwrap().iter().any(|x| {
        x["error"]
            .as_str()
            .is_some_and(|e| e.contains("no report within 1 min"))
    }));
    let (status, _) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/rollout/abort")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::POST,
        &p(&format!("/releases/{id}/rollout/resume")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "aborted is final");

    // Lists, keys, cleanup.
    let (_, all) = call(&app, Method::GET, "/v1/admin/releases", Value::Null).await;
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == id.as_str())
    );
    let (status, _) = call(
        &app,
        Method::DELETE,
        &p("/signing-keys/sl-fw-2026"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Method::POST,
        &p("/releases"),
        announce("3.0.13", sign(&key, &firmware), &firmware),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the revoked key no longer counts"
    );
    for rid in [&id, &swapped_id] {
        let (status, _) = call(
            &app,
            Method::DELETE,
            &p(&format!("/releases/{rid}")),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}
