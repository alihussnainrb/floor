//! Device rules against a real Postgres (`DATABASE_URL`): typed telemetry goes through the
//! engine, which fires and clears per device; a replay over stored readings agrees.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_devices::iot::IotState;
use floor_devices::telemetry::Telemetry;
use floor_identity::{AdminToken, IdentityState, require_operator};
use floor_ops::{OpsConfig, OpsState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

const TYPE: &str = r#"name = "Controller v3"
version = 1

[telemetry.power_w]
unit = "W"

[telemetry.lamp_on]
type = "bool"
"#;

const RULE: &str = r#"name     = "lamp-under-power"
severity = "critical"

[trigger]
telemetry   = "power_w"
device_type = "controller-v3"

[condition]
when    = "power_w < 60"
for     = "10m"
only_if = "lamp_on"

[group]
by          = "device_id"
clear_after = "5m"

[[action]]
type  = "open_alert"
title = "Pole {pole} lamp drawing {power_w} W"

[[action]]
type = "webhook"
"#;

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {ADMIN}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn device(db: &PgPool, n: u8, hw: &str, pole: &str) -> Uuid {
    let id = Uuid::now_v7();
    let mut key = vec![4u8; 65];
    key[1] = n;
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, kind, status, public_key, labels)
         SELECT $1, id, $2, 'controller-v3', 'active', $3, $4 FROM core.projects WHERE slug = 'sl'",
    )
    .bind(id)
    .bind(hw)
    .bind(key)
    .bind(json!({ "pole": pole }))
    .execute(db)
    .await
    .unwrap();
    id
}

/// Send readings through telemetry and the rules, as floord does.
async fn feed(ops: &OpsState, telemetry: &Telemetry, readings: &[(&str, i64, f64)]) {
    let mut rx = telemetry.subscribe();
    for (hw, ts, power) in readings {
        let body = json!({ "ts": ts, "power_w": power, "lamp_on": true }).to_string();
        telemetry.offer("sl", hw, body.as_bytes(), OffsetDateTime::now_utc());
    }
    telemetry.drain().await.unwrap();
    while let Ok(r) = rx.try_recv() {
        floor_ops::rules::on_reading(ops, &r).await.unwrap();
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn rules_fire_clear_and_replay(db: PgPool) {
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
    let telemetry = Telemetry::new(db.clone());
    let ops = OpsState::new(db.clone(), OpsConfig::default())
        .unwrap()
        .with_telemetry(telemetry.clone());
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        "http://floor.test",
    );
    let app = Router::new()
        .nest("/admin", floor_ops::http::admin_router(ops.clone()))
        .merge(floor_ops::http::operator_router(ops.clone()))
        .merge(floor_devices::iot::operator_router(IotState {
            db: db.clone(),
            telemetry: telemetry.clone(),
        }))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ));

    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/controller-v3",
        json!({ "source": TYPE }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    device(&db, 1, "A-1", "2210").await;
    device(&db, 2, "B-1", "2211").await;

    // A rule on a field the type doesn't have is refused; the real one is checked and saved.
    let (s, _) = call(
        &app,
        Method::POST,
        "/projects/sl/rules/check",
        json!({ "source": RULE.replace("power_w", "volts") }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, c) = call(
        &app,
        Method::POST,
        "/projects/sl/rules/check",
        json!({ "source": RULE }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["devices"], 2);
    assert!(
        c["source"]
            .as_str()
            .unwrap()
            .contains("clear_after = \"5m\"")
    );
    let (s, r) = call(
        &app,
        Method::PUT,
        "/projects/sl/rules/lamp-under-power",
        json!({ "source": RULE }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["version"], 1);

    // A-1 draws 4 W for 20 minutes, every 2 minutes, then 85 W; B-1 is fine throughout.
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let mut low = Vec::new();
    for m in (20..=40).rev().step_by(2) {
        low.push(("A-1", now - m * 60, 4.0));
        low.push(("B-1", now - m * 60, 90.0));
    }
    feed(&ops, &telemetry, &low).await;
    let (_, r) = call(
        &app,
        Method::GET,
        "/projects/sl/rules/lamp-under-power",
        json!(null),
    )
    .await;
    let firing = r["firing"].as_array().unwrap();
    assert_eq!(firing.len(), 1, "{r}");
    assert_eq!(firing[0]["device"], "A-1");
    assert_eq!(firing[0]["title"], "Pole 2210 lamp drawing 4 W");
    assert_eq!(
        firing[0]["actions"],
        json!(["alert opened", "rule.fired to 0 endpoints"])
    );
    let since = OffsetDateTime::parse(
        firing[0]["since"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(since.unix_timestamp(), now - 40 * 60);
    let (state, summary): (String, String) = sqlx::query_as(
        "SELECT a.state, r.summary FROM ops.alerts a JOIN ops.alert_rules r ON r.id = a.rule_id
         WHERE r.kind = 'device'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((state.as_str(), summary.as_str()), ("firing", "{{title}}"));
    // Device alerts show with the others, but their rule isn't a metrics rule.
    let (_, o) = call(&app, Method::GET, "/admin/alerts", json!(null)).await;
    assert_eq!(o["active"][0]["summary"], "Pole 2210 lamp drawing 4 W");
    assert!(
        o["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["name"] != "sl/lamp-under-power")
    );

    // Back to 85 W: clears once it has been back 5 minutes.
    let back: Vec<_> = (8..=18)
        .rev()
        .step_by(2)
        .map(|m| ("A-1", now - m * 60, 85.0))
        .collect();
    feed(&ops, &telemetry, &back).await;
    let (_, r) = call(
        &app,
        Method::GET,
        "/projects/sl/rules/lamp-under-power",
        json!(null),
    )
    .await;
    assert_eq!(r["firing"], json!([]));
    assert_eq!(r["recent"].as_array().unwrap().len(), 1);
    assert_eq!(r["fired_30d"], 1);
    let state: String = sqlx::query_scalar("SELECT state FROM ops.alerts")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(state, "resolved");

    // Replaying the day finds the same firing, and a stricter rule finds none.
    let (s, t) = call(
        &app,
        Method::POST,
        "/projects/sl/rules/test",
        json!({ "source": RULE, "hours": 24 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["devices"], 2);
    assert_eq!(t["fires"].as_array().unwrap().len(), 1);
    assert_eq!(t["fires"][0]["device"], "A-1");
    assert!(t["fires"][0]["cleared_at"].is_string());
    let (_, t) = call(
        &app,
        Method::POST,
        "/projects/sl/rules/test",
        json!({ "source": RULE.replace("for     = \"10m\"", "for = \"30m\""), "hours": 24 }),
    )
    .await;
    assert_eq!(t["fires"], json!([]));

    // Off is a new version; the list shows it; the old version's file is kept.
    let (s, r) = call(
        &app,
        Method::PATCH,
        "/projects/sl/rules/lamp-under-power",
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["version"], 2);
    assert!(r["source"].as_str().unwrap().contains("enabled  = false"));
    let (_, l) = call(&app, Method::GET, "/projects/sl/rules", json!(null)).await;
    assert_eq!(l[0]["enabled"], false);
    let (_, v) = call(
        &app,
        Method::GET,
        "/projects/sl/rules/lamp-under-power/versions/1",
        json!(null),
    )
    .await;
    assert_eq!(v["source"], RULE);

    // A file whose name differs from the address is refused; deleting takes its alert rule.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/sl/rules/other",
        json!({ "source": RULE }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = call(
        &app,
        Method::DELETE,
        "/projects/sl/rules/lamp-under-power",
        json!(null),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ops.alert_rules WHERE kind = 'device'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

const TRUCK: &str = r#"name = "Truck"
version = 1

[telemetry.lat]
unit = "°"

[telemetry.lon]
unit = "°"
"#;

const LEFT_DEPOT: &str = r#"name = "truck-left-depot"

[trigger]
geofence    = "depot"
device_type = "truck"

[condition]
when = "outside"
for  = "2m"

[group]
clear_after = "0s"

[[action]]
type  = "open_alert"
title = "{device} left the depot"
"#;

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_geofence_rule_fires_once_a_truck_stays_out(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Fleet".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let telemetry = Telemetry::new(db.clone());
    let ops = OpsState::new(db.clone(), OpsConfig::default())
        .unwrap()
        .with_telemetry(telemetry.clone());
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        "http://floor.test",
    );
    let app = Router::new()
        .nest("/admin", floor_ops::http::admin_router(ops.clone()))
        .merge(floor_ops::http::operator_router(ops.clone()))
        .merge(floor_devices::iot::operator_router(IotState {
            db: db.clone(),
            telemetry: telemetry.clone(),
        }))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ));
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/truck",
        json!({ "source": TRUCK }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/truck/position",
        json!({ "source": "reported", "lat": "lat", "lon": "lon" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, kind, status, public_key, labels)
         SELECT $1, id, 'TRK-1', 'truck', 'active', $2, '{}' FROM core.projects WHERE slug = 'sl'",
    )
    .bind(Uuid::now_v7())
    .bind(vec![4u8; 65])
    .execute(&db)
    .await
    .unwrap();

    // A rule on a geofence that doesn't exist is refused.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/sl/rules/truck-left-depot",
        json!({ "source": LEFT_DEPOT }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, b) = call(
        &app,
        Method::POST,
        "/projects/sl/geofences",
        json!({ "title": "Depot", "shape": "circle", "points": [[10.0, 50.0]], "radius_m": 300,
                "dwell_secs": 0 }),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/sl/rules/truck-left-depot",
        json!({ "source": LEFT_DEPOT }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    // Inside, out for a minute and back, then out for good: it fires once, two minutes after
    // the truck left the second time.
    let t0 = OffsetDateTime::now_utc().unix_timestamp() - 3600;
    let fixes = [
        (0, 50.0),
        (60, 50.01),
        (120, 50.0),
        (300, 50.01),
        (360, 50.01),
        (450, 50.01),
    ];
    let mut rx = telemetry.subscribe();
    for (secs, lat) in fixes {
        let body = json!({ "ts": t0 + secs, "lat": lat, "lon": 10.0 }).to_string();
        telemetry.offer("sl", "TRK-1", body.as_bytes(), OffsetDateTime::now_utc());
        telemetry.drain().await.unwrap();
        while let Ok(r) = rx.try_recv() {
            floor_ops::rules::on_reading(&ops, &r).await.unwrap();
        }
    }
    let fired: Vec<(String, OffsetDateTime)> =
        sqlx::query_as("SELECT title, since FROM rules.firings ORDER BY fired_at")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(fired[0].0, "TRK-1 left the depot");
    assert_eq!(fired[0].1.unix_timestamp(), t0 + 300);

    // The rule counts the geofence's crossings, and its replay agrees.
    let (s, b) = call(
        &app,
        Method::GET,
        "/projects/sl/rules/truck-left-depot",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["readings_24h"], 3, "{b}");
    let (s, b) = call(
        &app,
        Method::POST,
        "/projects/sl/rules/test",
        json!({ "source": LEFT_DEPOT }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["fires"].as_array().unwrap().len(), 1, "{b}");
    let (_, g) = call(
        &app,
        Method::GET,
        "/projects/sl/geofences/depot",
        Value::Null,
    )
    .await;
    assert_eq!(g["rules"][0]["name"], "truck-left-depot");
    assert_eq!(g["rules"][0]["inside"], false);
    // A geofence a rule uses can't be deleted.
    let (s, _) = call(
        &app,
        Method::DELETE,
        "/projects/sl/geofences/depot",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
}
