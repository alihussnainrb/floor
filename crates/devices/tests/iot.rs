//! Device types and typed telemetry against a real Postgres (`DATABASE_URL`).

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

const V1: &str = r#"name = "Controller v3"
version = 1
description = "Lamp controller with power metering"

[telemetry.lamp_w]
unit = "W"
type = "float"
expect_on = [80, 95]

[telemetry.temp_c]
unit = "°C"
alert_over = 70
alert_for = "10m"

[settings.report_every]
type = "duration"
default = "300s"

[commands.reboot]
args = ["delay_s: int 0..600"]
confirm = true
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

async fn device(db: &PgPool, n: u8, hw: &str, area: &str) -> Uuid {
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
    .bind(json!({ "area": area }))
    .execute(db)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn types_versions_and_telemetry(db: PgPool) {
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
    let app = app(db.clone(), telemetry.clone());

    // Version 1, then a check that refuses a skipped version number.
    let (s, body) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/controller-v3",
        json!({ "source": V1 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["telemetry"][0]["name"], "lamp_w");
    let v3 = V1.replace("version = 1", "version = 3");
    let (s, body) = call(
        &app,
        Method::POST,
        "/projects/sl/device-types/controller-v3/check",
        json!({ "source": v3 }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // Version 2 renames lamp_w: breaking, and devices still sending lamp_w are read as power_w.
    let v2 = V1.replace("version = 1", "version = 2").replace(
        "[telemetry.lamp_w]",
        "[telemetry.power_w]\nrenamed_from = \"lamp_w\"",
    );
    let (s, body) = call(
        &app,
        Method::POST,
        "/projects/sl/device-types/controller-v3/check",
        json!({ "source": v2 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["change"], "breaking");
    assert_eq!(body["changes"], json!(["Renamed lamp_w to power_w"]));
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/controller-v3",
        json!({ "source": v2 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let a1 = device(&db, 1, "A-1", "Gulberg").await;
    device(&db, 2, "A-2", "Gulberg").await;
    device(&db, 3, "B-1", "DHA").await;

    // Three reports each over the last 10 minutes; A-1 is on version 1 and says lamp_w.
    let now = OffsetDateTime::now_utc().unix_timestamp();
    for (i, t) in [now - 600, now - 300, now - 60].iter().enumerate() {
        let i = i as f64;
        telemetry.offer(
            "sl",
            "A-1",
            json!({ "ts": t, "v": 1, "lamp_w": 80.0 + i, "temp_c": 40 })
                .to_string()
                .as_bytes(),
            OffsetDateTime::now_utc(),
        );
        telemetry.offer(
            "sl",
            "A-2",
            json!({ "ts": t, "v": 2, "power_w": 90.0 + i })
                .to_string()
                .as_bytes(),
            OffsetDateTime::now_utc(),
        );
        telemetry.offer(
            "sl",
            "B-1",
            json!({ "ts": t * 1000, "power_w": 4.0 })
                .to_string()
                .as_bytes(),
            OffsetDateTime::now_utc(),
        );
    }
    // Not JSON, an unknown device and a field the type doesn't have: none stored.
    telemetry.offer("sl", "A-1", b"nope", OffsetDateTime::now_utc());
    telemetry.offer("sl", "X-9", br#"{"power_w": 1}"#, OffsetDateTime::now_utc());
    telemetry.offer(
        "sl",
        "A-1",
        br#"{"humidity": 1}"#,
        OffsetDateTime::now_utc(),
    );
    let mut events = telemetry.subscribe();
    assert_eq!(telemetry.drain().await.unwrap(), 12);
    let first = events.try_recv().unwrap();
    assert_eq!(first.hardware_id, "A-1");
    assert_eq!(first.values[0].0, "power_w");

    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM telemetry.points")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 12, "9 power_w and 3 temp_c");
    let v: Option<i32> =
        sqlx::query_scalar("SELECT type_version FROM devices.devices WHERE id = $1")
            .bind(a1)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(v, Some(1));

    // Raw, by area: Gulberg is the average of A-1's and A-2's averages.
    let (s, r) = call(
        &app,
        Method::POST,
        "/projects/sl/telemetry/query",
        json!({ "field": "power_w", "group_by": "label:area", "range": "1h", "type": "controller-v3" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["tier"], "raw");
    assert_eq!(r["unit"], "W");
    let groups = r["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["key"], "DHA");
    let gulberg = &groups[1];
    assert_eq!(gulberg["points"].as_array().unwrap().len(), 3);
    assert_eq!(gulberg["points"][2][1], 87.0);
    assert_eq!(gulberg["now"]["devices"], 2);
    assert_eq!(gulberg["now"]["reporting"], 2);
    assert_eq!(gulberg["now"]["min_device"], "A-1");
    assert!(
        r["sql"]
            .as_str()
            .unwrap()
            .contains("d.labels ->> 'area' as area")
    );

    // One device's own chart, from raw readings and from rollups below.
    let (s, r) = call(
        &app,
        Method::POST,
        "/projects/sl/telemetry/query",
        json!({ "field": "power_w", "range": "1h", "devices": ["A-2", "X-9"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let points = r["groups"][0]["points"].as_array().unwrap();
    let values: Vec<f64> = points.iter().map(|p| p[1].as_f64().unwrap()).collect();
    assert_eq!(values, [90.0, 91.0, 92.0]);

    // Rolled up, a day reads 5-minute buckets.
    telemetry.roll_up().await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM telemetry.rollup_1h")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(n >= 4, "hourly rollups: {n}");
    let (s, r) = call(
        &app,
        Method::POST,
        "/projects/sl/telemetry/query",
        json!({ "field": "power_w", "agg": "max", "range": "24h", "compare_usual": true }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["tier"], "5m");
    assert_eq!(r["groups"][0]["key"], "all");
    let top = r["groups"][0]["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p[1].as_f64().unwrap())
        .fold(0.0, f64::max);
    assert_eq!(top, 92.0);
    let (_, r) = call(
        &app,
        Method::POST,
        "/projects/sl/telemetry/query",
        json!({ "field": "power_w", "agg": "max", "range": "24h", "devices": ["B-1"] }),
    )
    .await;
    let points = r["groups"][0]["points"].as_array().unwrap();
    assert!(!points.is_empty());
    assert!(points.iter().all(|p| p[1] == 4.0), "{r}");

    // The type page shows the fleet's median now and devices per version.
    let (_, t) = call(
        &app,
        Method::GET,
        "/projects/sl/device-types/controller-v3",
        json!(null),
    )
    .await;
    assert_eq!(t["devices"], 3);
    assert_eq!(t["devices_unversioned"], 1);
    assert_eq!(t["versions"][0]["version"], 2);
    assert_eq!(t["versions"][0]["devices"], 1);
    let power = t["now"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["field"] == "power_w")
        .unwrap();
    assert_eq!(power["median"], 82.0);

    let (_, c) = call(
        &app,
        Method::GET,
        "/projects/sl/telemetry/catalog",
        json!(null),
    )
    .await;
    assert_eq!(c["label_keys"], json!(["area"]));
    assert_eq!(c["fields"][0]["types"], json!(["controller-v3"]));

    // Retention: hourly can't be shorter than 5-minute rollups.
    let (s, _) = call(
        &app,
        Method::PUT,
        "/projects/sl/telemetry/retention",
        json!({ "raw_days": 14, "rollup_days": 365, "hourly_days": 60 }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, r) = call(
        &app,
        Method::PUT,
        "/projects/sl/telemetry/retention",
        json!({ "raw_days": 14, "rollup_days": 365, "hourly_days": null }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["raw_days"], 14);
    floor_devices::telemetry::compact(&db).await.unwrap();

    // A type with devices can't be deleted.
    let (s, _) = call(
        &app,
        Method::DELETE,
        "/projects/sl/device-types/controller-v3",
        json!(null),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
}

/// A device's backlog: it's told Floor has it only once it's stored, sending it twice changes
/// nothing, and days-old readings redo their own device's rollups, not the whole fleet's.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_backlog_is_kept_once_and_rolled_up_for_its_device(db: PgPool) {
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
    let app = app(db.clone(), telemetry.clone());
    let (s, body) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/controller-v3",
        json!({ "source": V1 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let a = device(&db, 1, "A-1", "Gulberg").await;
    let b = device(&db, 2, "B-1", "DHA").await;

    // What B-1's rollup says two days ago isn't what its readings (none left) would give.
    let now = OffsetDateTime::now_utc();
    let old = (now.unix_timestamp() - 2 * 86_400) / 300 * 300;
    sqlx::query(
        "INSERT INTO telemetry.rollup_5m (project_id, device_id, field, bucket, n, sum, min, max)
         SELECT project_id, id, 'lamp_w', to_timestamp($2), 5, 50, 10, 10
         FROM devices.devices WHERE id = $1",
    )
    .bind(b)
    .bind(old as f64)
    .execute(&db)
    .await
    .unwrap();

    let batch: Vec<Vec<u8>> = (0..3)
        .map(|i| {
            json!({ "ts": (old + i) * 1000, "lamp_w": 60.0 + i as f64 })
                .to_string()
                .into_bytes()
        })
        .collect();
    for _ in 0..2 {
        let sender = {
            let (t, batch) = (telemetry.clone(), batch.clone());
            tokio::spawn(async move { t.keep("sl", "A-1", batch, now).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!sender.is_finished(), "nothing is stored yet");
        assert_eq!(telemetry.drain().await.unwrap(), 3);
        assert!(sender.await.unwrap());
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM telemetry.points")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 3, "sent twice, kept once");

    telemetry.roll_up().await.unwrap();
    let rollup = |id: Uuid| {
        let db = db.clone();
        async move {
            sqlx::query_as::<_, (i64, f64)>(
                "SELECT n::int8, max FROM telemetry.rollup_5m
                 WHERE device_id = $1 AND field = 'lamp_w' AND bucket = to_timestamp($2)",
            )
            .bind(id)
            .bind(old as f64)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(rollup(a).await, (3, 62.0));
    assert_eq!(rollup(b).await, (5, 10.0), "B-1 sent nothing: untouched");

    // A reading the database won't take costs nobody else theirs.
    sqlx::query("ALTER TABLE telemetry.points ADD CHECK (value <> 13)")
        .execute(&db)
        .await
        .unwrap();
    telemetry.spawn();
    let batch = |from: i64, bad: Option<i64>| -> Vec<Vec<u8>> {
        (0..200)
            .map(|i| {
                let w = if bad == Some(i) { 13.0 } else { 50.0 };
                json!({ "ts": (from + i) * 1000, "lamp_w": w })
                    .to_string()
                    .into_bytes()
            })
            .collect()
    };
    let start = now.unix_timestamp() - 3000;
    let (x, y) = tokio::join!(
        telemetry.keep("sl", "A-1", batch(start, Some(77)), now),
        telemetry.keep("sl", "B-1", batch(start, None), now),
    );
    assert!(x && y);
    let count = |id: Uuid| {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM telemetry.points WHERE device_id = $1 AND value = 50",
        )
        .bind(id)
        .fetch_one(&db)
    };
    assert_eq!(count(a).await.unwrap(), 199);
    assert_eq!(count(b).await.unwrap(), 200);
}

/// Postgres restarts behind something that still takes connections and then closes them (a
/// pooler, a load balancer, Docker's port forwarding): what devices sent meanwhile waits.
#[sqlx::test(migrator = "MIGRATOR")]
async fn telemetry_waits_while_the_database_restarts(
    pool: sqlx::postgres::PgPoolOptions,
    direct: sqlx::postgres::PgConnectOptions,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let up = std::sync::Arc::new(AtomicBool::new(true));
    let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = front.local_addr().unwrap().port();
    let to = (direct.get_host().to_owned(), direct.get_port());
    let is_up = up.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = front.accept().await {
            if !is_up.load(Ordering::SeqCst) {
                continue;
            }
            let (to, is_up) = (to.clone(), is_up.clone());
            tokio::spawn(async move {
                let mut server = tokio::net::TcpStream::connect(to).await.unwrap();
                let down = async {
                    while is_up.load(Ordering::SeqCst) {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                    () = down => {}
                }
            });
        }
    });
    let db = pool
        .connect_with(direct.clone().host("127.0.0.1").port(port))
        .await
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
    let telemetry = Telemetry::new(db.clone());
    let app = app(db.clone(), telemetry.clone());
    let (s, body) = call(
        &app,
        Method::PUT,
        "/projects/sl/device-types/controller-v3",
        json!({ "source": V1 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    device(&db, 1, "A-1", "Gulberg").await;
    telemetry.spawn();

    let now = OffsetDateTime::now_utc();
    let reading = |i: i64| {
        vec![
            json!({ "ts": (now.unix_timestamp() - i) * 1000, "lamp_w": 50 })
                .to_string()
                .into_bytes(),
        ]
    };
    assert!(telemetry.keep("sl", "A-1", reading(0), now).await);
    up.store(false, Ordering::SeqCst);
    let waiting = {
        let (t, r) = (telemetry.clone(), reading(1));
        tokio::spawn(async move { t.keep("sl", "A-1", r, now).await })
    };
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert!(
        !waiting.is_finished(),
        "nothing took it, so it can't be told"
    );
    up.store(true, Ordering::SeqCst);
    let told = tokio::time::timeout(std::time::Duration::from_secs(20), waiting).await;
    assert!(told.unwrap().unwrap());
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM telemetry.points")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 2);
}
