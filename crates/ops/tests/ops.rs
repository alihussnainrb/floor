//! The audit log and alerts against a real Postgres (`DATABASE_URL`) and a fake
//! VictoriaMetrics that answers each PromQL query with whatever the test set for it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{Method, Request, StatusCode};
use axum::routing::post;
use axum::{Form, Json, Router};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use floor_ops::{OpsConfig, OpsState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

type Answers = Arc<Mutex<HashMap<String, Value>>>;

async fn vm_query(
    State(a): State<Answers>,
    Form(f): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let q = f.get("query").cloned().unwrap_or_default();
    if q.contains("bad(") {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(
                json!({"status": "error", "errorType": "bad_data", "error": "cannot parse \"bad(\""}),
            ),
        );
    }
    let result = a.lock().unwrap().get(&q).cloned().unwrap_or(json!([]));
    (
        StatusCode::OK,
        Json(json!({"status": "success", "data": {"resultType": "vector", "result": result}})),
    )
}

async fn serve(router: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    url
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {ADMIN}"))
        .header("user-agent", "floor-cli/0.1.0");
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

fn series(labels: Value, v: &str) -> Value {
    json!([{"metric": labels, "value": [1, v]}])
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn audit_and_alerts(db: PgPool) {
    let answers: Answers = Arc::default();
    let vm = serve(
        Router::new()
            .route("/api/v1/query", post(vm_query))
            .with_state(answers.clone()),
    )
    .await;
    let ops = OpsState::new(
        db.clone(),
        OpsConfig {
            victoriametrics_url: Some(vm),
            ..OpsConfig::default()
        },
    )
    .unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let v1 = floor_ops::http::operator_router(ops.clone())
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .layer(axum::middleware::from_fn_with_state(
            db.clone(),
            floor_ops::audit::record,
        ));
    let app = Router::new().nest("/v1", v1);

    // The six rules that ship with Floor.
    let (status, o) = call(&app, Method::GET, "/v1/alerts", None).await;
    assert_eq!(status, StatusCode::OK, "{o}");
    assert_eq!(o["rules"].as_array().unwrap().len(), 6);

    // A rule whose query VictoriaMetrics rejects is refused, and the refusal is audited.
    let (status, e) = call(
        &app,
        Method::PUT,
        "/v1/alerts/rules/Broken",
        Some(json!({"expr": "bad(", "severity": "warning"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // Gateways down: fires at once (for 0 minutes).
    answers.lock().unwrap().insert(
        "floor_gateway_down == 1".into(),
        series(
            json!({"__name__": "floor_gateway_down", "project": "sl", "device": "SL-GW-0217"}),
            "1",
        ),
    );
    let (status, r) = call(
        &app,
        Method::PUT,
        "/v1/alerts/rules/Gateway%20down",
        Some(json!({
            "expr": "floor_gateway_down == 1", "severity": "critical",
            "summary": "{{device}} in {{project}} is down"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    // And a slow one that waits 5 minutes before firing.
    answers.lock().unwrap().insert(
        "floor_slow > 1".into(),
        series(json!({"route": "/x"}), "2.5"),
    );
    let (status, _) = call(
        &app,
        Method::PUT,
        "/v1/alerts/rules/Slow",
        Some(json!({"expr": "floor_slow > 1", "severity": "warning", "for_minutes": 5})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/alerts", None).await;
    let active = o["active"].as_array().unwrap();
    assert_eq!(active.len(), 2, "{o}");
    let down = active.iter().find(|a| a["rule"] == "Gateway down").unwrap();
    assert_eq!(down["state"], "firing");
    assert_eq!(down["severity"], "critical");
    assert_eq!(down["summary"], "SL-GW-0217 in sl is down");
    assert_eq!(down["labels"]["device"], "SL-GW-0217");
    assert!(down["labels"].get("__name__").is_none());
    let slow = active.iter().find(|a| a["rule"] == "Slow").unwrap();
    assert_eq!(slow["state"], "pending");
    assert_eq!(o["metrics_ok"], true);
    // Built-in rules whose metrics don't exist yet simply match nothing.
    assert!(
        o["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["problem"].is_null())
    );

    // Acknowledge and silence.
    let id = down["id"].as_str().unwrap().to_owned();
    let (status, a) = call(
        &app,
        Method::POST,
        &format!("/v1/alerts/{id}/acknowledge"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert_eq!(a["acknowledged_by"], "admin token");
    let (status, a) = call(
        &app,
        Method::POST,
        &format!("/v1/alerts/{id}/silence"),
        Some(json!({"minutes": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert!(a["silenced_until"].is_string());

    // The gateway comes back: resolved; evaluating again changes nothing.
    answers.lock().unwrap().remove("floor_gateway_down == 1");
    // Missing for one pass isn't resolved (no flapping); missing for 2 minutes is.
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/alerts", None).await;
    assert_eq!(o["active"].as_array().unwrap().len(), 2);
    sqlx::query("UPDATE ops.alerts SET last_seen_at = now() - interval '3 minutes'")
        .execute(&db)
        .await
        .unwrap();
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/alerts", None).await;
    assert_eq!(o["active"].as_array().unwrap().len(), 1);
    let recent = o["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["state"], "resolved");

    // Built-in rules can't be deleted; others can.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/alerts/rules/Disk%20filling",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::DELETE, "/v1/alerts/rules/Slow", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The audit log has the changes (not the reads), newest first. Writes land in the background.
    let mut events = Value::Null;
    for _ in 0..50 {
        let (_, e) = call(&app, Method::GET, "/v1/audit", None).await;
        if e.as_array().is_some_and(|a| a.len() >= 7) {
            events = e;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let events = events.as_array().expect("audit events");
    assert_eq!(events.len(), 7, "{events:#?}");
    assert!(events.iter().all(|e| e["method"] != "GET"));
    let created = events
        .iter()
        .find(|e| e["target"] == "Gateway down")
        .unwrap();
    assert_eq!(created["action"], "alerts.rules.set");
    assert_eq!(created["actor"], "admin token");
    assert_eq!(created["client"], "cli");
    assert_eq!(created["status"], 200);
    let refused = events.iter().find(|e| e["target"] == "Broken").unwrap();
    assert_eq!(refused["status"], 422);
    assert!(
        refused["error"].as_str().unwrap().contains("PromQL"),
        "{refused}"
    );
    let acked = events
        .iter()
        .find(|e| e["action"] == "alerts.acknowledge")
        .unwrap();
    assert_eq!(acked["target"], id);
    let conflict = events.iter().find(|e| e["status"] == 409).unwrap();
    assert!(conflict["error"].as_str().unwrap().contains("turn it off"));

    // Filters.
    let (_, e) = call(&app, Method::GET, "/v1/audit?result=refused", None).await;
    assert_eq!(e.as_array().unwrap().len(), 2);
    let (_, e) = call(&app, Method::GET, "/v1/audit?q=silence", None).await;
    assert_eq!(e.as_array().unwrap().len(), 1);
    let (_, actors) = call(&app, Method::GET, "/v1/audit/actors", None).await;
    assert_eq!(actors, json!(["admin token"]));
}
