//! Device positions, trails and geofences against a real Postgres with PostGIS (`DATABASE_URL`).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_devices::iot::{IotState, operator_router};
use floor_devices::telemetry::Telemetry;
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

const TRUCK: &str = r#"name = "Refrigerated truck"
version = 1

[telemetry.box_c]
unit = "°C"

[telemetry.gps_lat]
unit = "°"

[telemetry.gps_lon]
unit = "°"

[telemetry.gps_kmh]
unit = "km/h"
"#;

const ROOM: &str = r#"name = "Cold room"
version = 1

[telemetry.room_c]
unit = "°C"
"#;

fn app(db: PgPool, telemetry: Telemetry) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets,
        "http://floor.test",
    );
    operator_router(IotState { db, telemetry }).layer(axum::middleware::from_fn_with_state(
        identity,
        require_operator,
    ))
}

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

async fn device(db: &PgPool, n: u8, hw: &str, kind: &str) -> Uuid {
    let id = Uuid::now_v7();
    let mut key = vec![4u8; 65];
    key[1] = n;
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, kind, status, public_key, labels)
         SELECT $1, id, $2, $3, 'active', $4, '{}' FROM core.projects WHERE slug = 'cc'",
    )
    .bind(id)
    .bind(hw)
    .bind(kind)
    .bind(key)
    .execute(db)
    .await
    .unwrap();
    id
}

/// A truck reports where it is, `secs` seconds after `t0`.
fn report(telemetry: &Telemetry, t0: i64, secs: i64, lat: f64, lon: f64) {
    telemetry.offer(
        "cc",
        "TRK-12",
        json!({ "ts": t0 + secs, "box_c": 3.5, "gps_lat": lat, "gps_lon": lon, "gps_kmh": 40 })
            .to_string()
            .as_bytes(),
        OffsetDateTime::now_utc(),
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn positions_trails_and_geofences(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "cc".into(),
            name: "Cold chain".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let telemetry = Telemetry::new(db.clone());
    let app = app(db.clone(), telemetry.clone());
    for (kind, src) in [("refrigerated-truck", TRUCK), ("cold-room", ROOM)] {
        let (s, b) = call(
            &app,
            Method::PUT,
            &format!("/projects/cc/device-types/{kind}"),
            json!({ "source": src }),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{b}");
    }
    device(&db, 1, "TRK-12", "refrigerated-truck").await;
    let room = device(&db, 2, "CR-N-05", "cold-room").await;

    // Floor suggests the GPS fields before the type's position is saved; the map does too.
    let (s, b) = call(
        &app,
        Method::GET,
        "/projects/cc/device-types/refrigerated-truck/position",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["saved"], false);
    assert_eq!(b["position"]["lat"], "gps_lat");
    let (_, map) = call(&app, Method::GET, "/projects/cc/map", Value::Null).await;
    let truck = map["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["slug"] == "refrigerated-truck")
        .unwrap();
    assert_eq!(truck["suggested"], json!(["gps_lat", "gps_lon"]));

    // A field the type doesn't have is refused.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/cc/device-types/refrigerated-truck/position",
        json!({ "source": "reported", "lat": "gps_lat", "lon": "lon" }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/cc/device-types/refrigerated-truck/position",
        json!({ "source": "reported", "lat": "gps_lat", "lon": "gps_lon", "speed": "gps_kmh",
                "min_move_m": 25 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["saved"], true);
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/cc/device-types/cold-room/position",
        json!({ "source": "set" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    // A depot, about 1.1 km square, with a 30 s wait before a crossing counts.
    let depot = json!({
        "title": "North depot",
        "shape": "polygon",
        "points": [[-0.15, 51.51], [-0.135, 51.51], [-0.135, 51.52], [-0.15, 51.52]],
        "device_type": "refrigerated-truck",
        "dwell_secs": 30,
    });
    let (s, b) = call(&app, Method::POST, "/projects/cc/geofences", depot.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    assert_eq!(b["name"], "north-depot");
    assert!(b["area_m2"].as_f64().unwrap() > 1_000_000.0);
    // A bow tie is refused.
    let (s, _) = call(
        &app,
        Method::POST,
        "/projects/cc/geofences",
        json!({ "title": "Bad", "shape": "polygon",
                "points": [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]] }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // A circle around the harbour.
    let (s, b) = call(
        &app,
        Method::POST,
        "/projects/cc/geofences",
        json!({ "title": "Harbour", "shape": "circle", "points": [[-0.10, 51.50]],
                "radius_m": 500 }),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");

    // The truck starts inside the depot, then drives out: one fix outside isn't enough, the
    // next one 40 s later is. A fix at 0, 0 (no GPS lock) is ignored.
    let t0 = OffsetDateTime::now_utc().unix_timestamp() - 600;
    let mut events = telemetry.subscribe();
    report(&telemetry, t0, 0, 51.515, -0.14);
    telemetry.drain().await.unwrap();
    report(&telemetry, t0, 60, 51.515, -0.13);
    telemetry.drain().await.unwrap();
    report(&telemetry, t0, 70, 0.0, 0.0);
    telemetry.drain().await.unwrap();
    let crossings: i64 = sqlx::query_scalar("SELECT count(*) FROM geo.crossings")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(crossings, 0, "not out for 30 s yet");
    report(&telemetry, t0, 100, 51.515, -0.12);
    telemetry.drain().await.unwrap();
    let (s, b) = call(
        &app,
        Method::GET,
        "/projects/cc/geofences/crossings",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let list = b.as_array().unwrap();
    assert_eq!(list.len(), 1, "{b}");
    assert_eq!(list[0]["device"], "TRK-12");
    assert_eq!(list[0]["arrived"], false);
    assert_eq!(
        OffsetDateTime::parse(
            list[0]["at"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339
        )
        .unwrap()
        .unix_timestamp(),
        t0 + 60,
        "it left when it was first seen outside"
    );

    // The rules engine got the truck's side of the depot with each fix.
    let mut sides = Vec::new();
    while let Ok(r) = events.try_recv() {
        if let Some((_, v)) = r.values.iter().find(|(f, _)| f == "geofence.north-depot") {
            sides.push(*v);
        }
    }
    assert_eq!(sides, vec![1.0, 1.0, 0.0]);

    // Three trail points, each more than 25 m from the last.
    let (s, trail) = call(
        &app,
        Method::GET,
        "/projects/cc/devices/TRK-12/trail?hours=1",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{trail}");
    assert_eq!(trail.as_array().unwrap().len(), 3, "{trail}");

    // A truck reports its own position, so it can't be placed by hand; a cold room can, and
    // lands inside the harbour circle at once (the geofence watches every type).
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/cc/devices/TRK-12/position",
        json!({ "lat": 51.5, "lon": -0.1 }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, b) = call(
        &app,
        Method::PUT,
        &format!("/projects/cc/devices/{room}/position"),
        json!({ "lat": 51.5, "lon": -0.1001 }),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{b}");

    let (s, map) = call(&app, Method::GET, "/projects/cc/map", Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{map}");
    let devices = map["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let room = devices
        .iter()
        .find(|d| d["hardware_id"] == "CR-N-05")
        .unwrap();
    assert_eq!(room["source"], "set");
    assert_eq!(room["geofences"], json!(["harbour"]));
    let truck = devices
        .iter()
        .find(|d| d["hardware_id"] == "TRK-12")
        .unwrap();
    assert_eq!(truck["source"], "reported");
    assert_eq!(truck["speed_kmh"], 40.0);
    assert!((truck["lon"].as_f64().unwrap() + 0.12).abs() < 1e-9);
    let fences = map["geofences"].as_array().unwrap();
    let harbour = fences.iter().find(|g| g["name"] == "harbour").unwrap();
    assert_eq!(harbour["inside"], 1);
    let north = fences.iter().find(|g| g["name"] == "north-depot").unwrap();
    assert_eq!(north["inside"], 0);
    assert_eq!(north["crossings_today"].as_i64().unwrap() <= 1, true);
    assert_eq!(map["settings"]["basemap"], "openfreemap");

    // Moving the depot over the truck puts it inside without a crossing.
    let mut moved = depot.clone();
    moved["points"] = json!([
        [-0.125, 51.51],
        [-0.11, 51.51],
        [-0.11, 51.52],
        [-0.125, 51.52]
    ]);
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/cc/geofences/north-depot",
        moved,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["inside"], 1);
    let crossings: i64 = sqlx::query_scalar("SELECT count(*) FROM geo.crossings")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(crossings, 1);

    // The basemap: a provider's style needs its URL.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/cc/map/settings",
        json!({ "basemap": "style", "units": "km" }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, b) = call(
        &app,
        Method::PUT,
        "/projects/cc/map/settings",
        json!({ "basemap": "style", "style_url": "https://api.example.com/style.json?key={key}",
                "style_key": "pk_test", "theme": "dark", "units": "mi",
                "start_view": { "lat": 51.5, "lon": -0.12, "zoom": 11 } }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["theme"], "dark");
    assert_eq!(b["start_view"]["zoom"], 11.0);

    // A type with no position takes its devices off the map; deleting a geofence is fine
    // while no rule uses it.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/cc/device-types/cold-room/position",
        json!({ "source": "none" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, map) = call(&app, Method::GET, "/projects/cc/map", Value::Null).await;
    assert_eq!(map["devices"].as_array().unwrap().len(), 1);
    let (s, _) = call(
        &app,
        Method::DELETE,
        "/projects/cc/geofences/harbour",
        Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}
