//! The gate on `floor test`: a real Postgres (FLOOR_TEST_DATABASE_URL), a fake Floor.

use floor::testing::TestApp;
use serde_json::{Value, json};

async fn app() -> TestApp {
    TestApp::start(gate::app()).await
}

fn event(id: &str, lane: i64, plate: &str) -> Value {
    json!({ "event_id": id, "lane_id": lane, "plate": plate })
}

#[tokio::test]
async fn sql_and_rust_migrations_run_in_version_order() {
    let t = app().await;
    let applied: Vec<(i64, String)> =
        sqlx::query_as("select version, description from _sqlx_migrations order by version")
            .fetch_all(t.db())
            .await
            .unwrap();
    assert_eq!(applied, vec![(1, "gate".into()), (2, "plate loose".into())]);
    // Again: nothing to do.
    let again = gate::app();
    let m = again.migration_steps().expect("the gate has migrations");
    assert!(m.run(t.db()).await.unwrap().is_empty());
    t.close().await;
}

#[tokio::test]
async fn guards_watch_the_gate_over_a_websocket() {
    let t = app().await;
    // Checked like a route, before the upgrade.
    assert_eq!(
        t.ws("/api/live", None).await.err().map(|r| r.status),
        Some(401)
    );
    let user = t.sign_in(&["user"]);
    assert_eq!(
        t.ws("/api/live", Some(&user)).await.err().map(|r| r.status),
        Some(403)
    );
    assert_eq!(
        t.ws("/api/nothing", Some(&user))
            .await
            .err()
            .map(|r| r.status),
        Some(404)
    );

    let guard = t.sign_in(&["guard"]);
    // A browser's way: the token in the query.
    let mut ws = t
        .ws(&format!("/api/live?access_token={guard}"), None)
        .await
        .expect("it opens");
    assert_eq!(ws.recv_json().await, Some(json!({ "inside": 0 })));
    let admin = t.sign_in(&["admin"]);
    t.post(
        "/api/vehicles",
        Some(&admin),
        json!({ "plate": "LEB-4821" }),
    )
    .await;
    t.mqtt("dev-1/events", &event("e1", 1, "LEB-4821"))
        .await
        .unwrap();
    ws.send_text("refresh").await;
    assert_eq!(ws.recv_json().await, Some(json!({ "inside": 1 })));
    ws.send_text("hello").await;
    assert_eq!(ws.recv_text().await.as_deref(), Some("send \"refresh\""));
    ws.close().await;
    t.close().await;
}

#[tokio::test]
async fn routes_keep_their_own_limits() {
    let t = app().await;
    let admin = t.sign_in(&["admin"]);
    let big = "X".repeat(20_000);
    let r = t
        .post("/api/vehicles", Some(&admin), json!({ "plate": big }))
        .await;
    assert_eq!(r.status, 413, "{}", r.text());
    let d: Value = serde_json::from_str(&gate::app().describe().to_string()).unwrap();
    let post = d["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "/api/vehicles" && r["method"] == "POST")
        .unwrap()
        .clone();
    assert_eq!(
        (post["body_limit"].as_u64(), post["timeout_ms"].as_u64()),
        (Some(16 << 10), Some(10_000))
    );
    let get = d["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "/api/visits")
        .unwrap()
        .clone();
    assert_eq!(
        (get["body_limit"].as_u64(), get["timeout_ms"].as_u64()),
        (Some(1 << 20), Some(60_000))
    );
    t.close().await;
}

#[tokio::test]
async fn routes_say_who_may_call_them() {
    let t = app().await;
    assert_eq!(t.get("/api/health", None).await.status, 200);
    // No token, a token Floor doesn't vouch for, the wrong role.
    assert_eq!(t.get("/api/visits", None).await.status, 401);
    assert_eq!(t.get("/api/visits", Some("forged")).await.status, 401);
    let user = t.sign_in(&["user"]);
    assert_eq!(t.get("/api/visits", Some(&user)).await.status, 403);
    let guard = t.sign_in(&["guard"]);
    assert_eq!(t.get("/api/visits", Some(&guard)).await.status, 200);
    // Guards read visits but don't register vehicles.
    assert_eq!(
        t.post(
            "/api/vehicles",
            Some(&guard),
            json!({ "plate": "LEB-4821" })
        )
        .await
        .status,
        403
    );
    assert_eq!(t.get("/api/nothing", Some(&guard)).await.status, 404);
    t.close().await;
}

#[tokio::test]
async fn a_known_plate_opens_the_gate_and_a_stranger_does_not() {
    let t = app().await;
    let admin = t.sign_in(&["admin"]);
    let r = t
        .post(
            "/api/vehicles",
            Some(&admin),
            json!({ "plate": "LEB-4821" }),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    // The same plate twice: a conflict, not a 500.
    assert_eq!(
        t.post(
            "/api/vehicles",
            Some(&admin),
            json!({ "plate": "leb 4821" })
        )
        .await
        .status,
        409
    );
    // A body that isn't what it takes: 400 naming the field.
    let bad = t
        .post("/api/vehicles", Some(&admin), json!({ "number": 1 }))
        .await;
    assert_eq!(bad.status, 400);
    assert!(bad.text().contains("plate"), "{}", bad.text());

    // In through lane 1 (dev-1): the gate opens and the lane card goes out.
    t.mqtt("dev-1/events", &event("e1", 1, "LEB-4821"))
        .await
        .unwrap();
    assert_eq!(
        t.commands(),
        vec![("dev-1".to_owned(), "open_gate".to_owned())]
    );
    let published = t.published();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, "app:lanes");
    assert_eq!(published[0].1["action"], "open");

    // The same event again (at least once): nothing new.
    t.mqtt("dev-1/events", &event("e1", 1, "LEB-4821"))
        .await
        .unwrap();
    assert_eq!(t.commands().len(), 1);

    // A stranger: a visit, no barrier.
    t.mqtt("dev-1/events", &event("e2", 1, "ZZZ-0001"))
        .await
        .unwrap();
    assert_eq!(t.commands().len(), 1);
    assert_eq!(t.published().last().unwrap().1["action"], "stranger");

    // Out through lane 2 closes the known car's visit.
    t.mqtt("dev-1/events", &event("e3", 2, "LEB-4821"))
        .await
        .unwrap();

    let guard = t.sign_in(&["guard"]);
    let page: Value = t.get("/api/visits", Some(&guard)).await.json();
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let car = items.iter().find(|v| v["plate"] == "LEB-4821").unwrap();
    assert_eq!(car["status"], "done");
    let one = t
        .get(&format!("/api/visits/{}", car["id"]), Some(&guard))
        .await;
    assert_eq!(one.status, 200);
    assert_eq!(t.get("/api/visits/999999", Some(&guard)).await.status, 404);
    // A path parameter that isn't a number.
    assert_eq!(t.get("/api/visits/abc", Some(&guard)).await.status, 400);

    // A lane on another device is refused (the ack says why).
    let e = t
        .mqtt("dev-9/events", &event("e4", 1, "LEB-4821"))
        .await
        .unwrap_err();
    assert!(e.contains("isn't on dev-9"), "{e}");
    t.close().await;
}

#[tokio::test]
async fn guards_open_gates_by_hand() {
    let t = app().await;
    let guard = t.sign_in(&["guard"]);
    let r = t.post("/api/gates/1/open", Some(&guard), json!({})).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(
        t.commands(),
        vec![("dev-1".to_owned(), "open_gate".to_owned())]
    );
    assert_eq!(
        t.post("/api/gates/7/open", Some(&guard), json!({}))
            .await
            .status,
        404
    );
    t.close().await;
}

#[tokio::test]
async fn ticks_jobs_and_device_events_run() {
    let t = app().await;
    t.tick("sweep.sweep").await.unwrap();
    assert!(t.tick("nope").await.is_err());

    // The nightly prune: edge event ids older than 30 days go, newer ones stay.
    sqlx::query(
        "insert into edge_events (event_id, lane_id, action, at) values
         ('old', 1, 'open', now() - interval '31 days'), ('new', 1, 'open', now())",
    )
    .execute(t.db())
    .await
    .unwrap();
    t.cron("prune.prune").await.unwrap();
    let left: Vec<String> =
        sqlx::query_scalar("select event_id from edge_events order by event_id")
            .fetch_all(t.db())
            .await
            .unwrap();
    assert_eq!(left, ["new"]);
    sqlx::query("delete from edge_events")
        .execute(t.db())
        .await
        .unwrap();

    // A receipt for a visit that exists, and for one that doesn't (the queue retries it).
    t.mqtt("dev-1/events", &event("e1", 1, "ABC-123"))
        .await
        .unwrap();
    let visit: i64 = sqlx::query_scalar("select id from visits")
        .fetch_one(t.db())
        .await
        .unwrap();
    t.job("receipts", &json!({ "visit": visit })).await.unwrap();
    assert!(
        t.job("receipts", &json!({ "visit": 424242 }))
            .await
            .unwrap_err()
            .contains("gone")
    );

    t.device(
        "online",
        json!({ "type": "device.online", "device": "dev-1" }),
    )
    .await
    .unwrap();
    let kv: Vec<_> = t
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            floor_link_call @ floor::testing::Call::KvSet { .. } => Some(floor_link_call),
            _ => None,
        })
        .collect();
    assert_eq!(kv.len(), 2, "{kv:?}");
    t.close().await;
}

#[test]
fn the_manifest_lists_everything() {
    let d = gate::app().describe();
    let routes: Vec<String> = d["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["method"].as_str().unwrap(),
                r["path"].as_str().unwrap()
            )
        })
        .collect();
    for r in [
        "GET /api/health",
        "GET /api/visits",
        "GET /api/visits/{id}",
        "POST /api/gates/{lane}/open",
        "POST /api/vehicles",
    ] {
        assert!(routes.contains(&r.to_owned()), "{r} in {routes:?}");
    }
    assert_eq!(d["mqtt"], json!(["+/events"]));
    assert_eq!(
        d["every"],
        json!([{ "name": "sweep.sweep", "millis": 30000 }])
    );
    assert_eq!(
        d["jobs"],
        json!([{ "queue": "receipts", "concurrency": 2 }])
    );
    assert_eq!(
        d["cron"],
        json!([{ "name": "prune.prune", "schedule": "15 3 * * *", "timezone": null }])
    );
    assert_eq!(d["device"], json!([["online", "offline"]]));
    assert_eq!(d["migrations"], json!(["1_gate", "2_plate_loose"]));
}

#[test]
fn the_client_is_typed() {
    let app = gate::app();
    let ts = app.typescript();
    for want in [
        "export interface Visit {\n  id: number\n  plate: string\n  vehicle_id?: number | null\n",
        "export interface Page {\n  before?: number | null\n  limit?: number\n}",
        "export interface LaneCard {",
        // GET /api/visits takes an optional query; /api/visits/{id} its id; POST a body.
        "get: (query?: Page, options?: CallOptions) => call<Visits>(\"GET\", `/api/visits`, \"json\", { query, ...options }),",
        "$id: {\n      get: (id: number, options?: CallOptions) => call<Visit>(\"GET\", `/api/visits/${encodeURIComponent(String(id))}`, \"json\", { ...options }),",
        "post: (body: NewVehicle, options?: CallOptions) => call<Vehicle>(\"POST\", `/api/vehicles`, \"json\", { body, ...options }),",
        "get: (options?: CallOptions) => call<string>(\"GET\", `/api/health`, \"text\", { ...options }),",
        "lanes: \"app:lanes\" as Channel<LaneCard>,",
        "\"gates:open\": [\"admin\", \"guard\"],",
    ] {
        assert!(ts.contains(want), "missing:\n{want}\n\nin:\n{ts}");
    }

    let api = app.openapi();
    let visit = &api["paths"]["/api/visits/{id}"]["get"];
    assert_eq!(visit["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(visit["x-floor-auth"], json!({ "can": "visits:read" }));
    assert_eq!(
        visit["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Visit"
    );
    assert_eq!(api["paths"]["/api/health"]["get"]["security"], json!([]));
    let query: Vec<&str> = api["paths"]["/api/visits"]["get"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(query, ["before", "limit"]);
    assert_eq!(
        api["components"]["schemas"]["Vehicle"]["required"],
        json!(["id", "plate", "allowed"])
    );

    let zod = app.zod("./floor.gen");
    assert!(zod.contains(
        "export const NewVehicleSchema: z.ZodType<T.NewVehicle> = z.object({ plate: z.string(), allowed: z.boolean().optional() })"
    ));
}
