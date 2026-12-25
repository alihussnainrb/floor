//! The audit log, metrics and alerts against a real Postgres (`DATABASE_URL`): samplings are
//! written to floord's metrics store and the rules' PromQL is evaluated over them.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use floor_ops::{OpsConfig, OpsState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

/// Write one sampling, in Prometheus' text format, as floord's sampler does.
async fn sample(ops: &OpsState, text: &str) {
    let points = floor_ops::tsdb::parse_exposition(text);
    ops.tsdb
        .record(time::OffsetDateTime::now_utc(), points)
        .await
        .unwrap();
    // Each sampling has its own time.
    tokio::time::sleep(Duration::from_millis(5)).await;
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

#[sqlx::test(migrator = "MIGRATOR")]
async fn audit_and_alerts(db: PgPool) {
    let ops = OpsState::new(db.clone(), OpsConfig::default()).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let v1 = Router::new()
        .nest("/admin", floor_ops::http::admin_router(ops.clone()))
        .merge(floor_ops::http::operator_router(ops.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .layer(axum::middleware::from_fn_with_state(
            db.clone(),
            floor_ops::audit::record,
        ));
    let app = Router::new().nest("/v1", v1);

    // The eight rules that ship with Floor.
    let (status, o) = call(&app, Method::GET, "/v1/admin/alerts", None).await;
    assert_eq!(status, StatusCode::OK, "{o}");
    let rules = o["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 8);
    assert!(
        rules
            .iter()
            .any(|r| r["name"] == "Backend dropping triggers")
    );

    // A rule whose query isn't valid PromQL is refused, and the refusal is audited.
    let (status, e) = call(
        &app,
        Method::PUT,
        "/v1/admin/alerts/rules/Broken",
        Some(json!({"expr": "bad(", "severity": "warning"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // Gateways down: fires at once (for 0 minutes). And a slow route.
    sample(
        &ops,
        "floor_gateway_down{project=\"sl\",device=\"SL-GW-0217\"} 1
         floor_gateway_down{project=\"sl\",device=\"SL-GW-0001\"} 0
         floor_slow{route=\"/x\"} 2.5
         floor_requests_total{route=\"/x\"} 100
",
    )
    .await;
    let (status, r) = call(
        &app,
        Method::PUT,
        "/v1/admin/alerts/rules/Gateway%20down",
        Some(json!({
            "expr": "floor_gateway_down == 1", "severity": "critical",
            "summary": "{{device}} in {{project}} is down"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    // And a slow one that waits 5 minutes before firing.
    let (status, _) = call(
        &app,
        Method::PUT,
        "/v1/admin/alerts/rules/Slow",
        Some(json!({"expr": "floor_slow > 1", "severity": "warning", "for_minutes": 5})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/admin/alerts", None).await;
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
        &format!("/v1/admin/alerts/{id}/acknowledge"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert_eq!(a["acknowledged_by"], "admin token");
    let (status, a) = call(
        &app,
        Method::POST,
        &format!("/v1/admin/alerts/{id}/silence"),
        Some(json!({"minutes": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert!(a["silenced_until"].is_string());

    // The charts read the same samples: a rate, and a sum.
    sample(
        &ops,
        "floor_gateway_down{project=\"sl\",device=\"SL-GW-0217\"} 1
         floor_slow{route=\"/x\"} 2.5
         floor_requests_total{route=\"/x\"} 160
",
    )
    .await;
    let (status, r) = call(
        &app,
        Method::GET,
        "/v1/admin/metrics/query?query=sum(rate(floor_requests_total%5B5m%5D))%20%3E%200",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["resultType"], "vector");
    assert_eq!(r["result"].as_array().unwrap().len(), 1, "{r}");
    let (status, r) = call(
        &app,
        Method::GET,
        "/v1/admin/metrics/query_range?query=count(floor_gateway_down)&minutes=60",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["resultType"], "matrix");
    let values = r["result"][0]["values"].as_array().unwrap();
    assert_eq!(values.last().unwrap()[1], "2", "{r}");
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/admin/metrics/query?query=rate(x)",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // The gateway comes back: resolved; evaluating again changes nothing.
    sample(
        &ops,
        "floor_gateway_down{project=\"sl\",device=\"SL-GW-0217\"} 0
         floor_slow{route=\"/x\"} 2.5
",
    )
    .await;
    // Missing for one pass isn't resolved (no flapping); missing for 2 minutes is.
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/admin/alerts", None).await;
    assert_eq!(o["active"].as_array().unwrap().len(), 2);
    sqlx::query("UPDATE ops.alerts SET last_seen_at = now() - interval '3 minutes'")
        .execute(&db)
        .await
        .unwrap();
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let (_, o) = call(&app, Method::GET, "/v1/admin/alerts", None).await;
    assert_eq!(o["active"].as_array().unwrap().len(), 1);
    let recent = o["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["state"], "resolved");

    // Built-in rules can't be deleted; others can.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/admin/alerts/rules/Disk%20filling",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::DELETE, "/v1/admin/alerts/rules/Slow", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The audit log has the changes (not the reads), newest first. Writes land in the background.
    let mut events = Value::Null;
    for _ in 0..50 {
        let (_, e) = call(&app, Method::GET, "/v1/admin/audit", None).await;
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
    let (_, e) = call(&app, Method::GET, "/v1/admin/audit?result=refused", None).await;
    assert_eq!(e.as_array().unwrap().len(), 2);
    let (_, e) = call(&app, Method::GET, "/v1/admin/audit?q=silence", None).await;
    assert_eq!(e.as_array().unwrap().len(), 1);
    let (_, actors) = call(&app, Method::GET, "/v1/admin/audit/actors", None).await;
    assert_eq!(actors, json!(["admin token"]));
}

/// A project's page has its own alerts, however many another project has at the same time.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_noisy_neighbour_hides_nothing(db: PgPool) {
    let ops = OpsState::new(db.clone(), OpsConfig::default()).unwrap();
    let app = Router::new()
        .nest("/v1", floor_ops::http::operator_router(ops.clone()))
        .nest("/v1/admin", floor_ops::http::admin_router(ops));
    for slug in ["quiet", "noisy"] {
        sqlx::query("INSERT INTO core.projects (id, slug, name) VALUES ($1, $2, $2)")
            .bind(uuid::Uuid::now_v7())
            .bind(slug)
            .execute(&db)
            .await
            .unwrap();
    }
    // One resolved an hour ago in the quiet project; two hundred since in the noisy one.
    for (project, count, minutes) in [("quiet", 1, 60), ("noisy", 200, 5)] {
        sqlx::query(
            "INSERT INTO ops.alerts
                 (id, rule_id, fingerprint, labels, state, started_at, fired_at, resolved_at, last_seen_at)
             SELECT gen_random_uuid(), (SELECT id FROM ops.alert_rules ORDER BY name LIMIT 1),
                    $1 || n, jsonb_build_object('project', $1), 'resolved',
                    now() - interval '2 hours', now() - interval '2 hours',
                    now() - make_interval(mins => $3), now()
               FROM generate_series(1, $2) n",
        )
        .bind(project)
        .bind(count)
        .bind(minutes)
        .execute(&db)
        .await
        .unwrap();
    }
    let recent = |path: &'static str| {
        let app = app.clone();
        async move {
            let (status, o) = call(&app, Method::GET, path, None).await;
            assert_eq!(status, StatusCode::OK, "{o}");
            let listed = o["recent"].as_array().unwrap().clone();
            (listed, o["recent_total"].as_i64().unwrap())
        }
    };
    let (quiet, total) = recent("/v1/projects/quiet/alerts").await;
    assert_eq!((quiet.len(), total), (1, 1));
    assert_eq!(quiet[0]["labels"]["project"], "quiet");
    let (noisy, total) = recent("/v1/projects/noisy/alerts").await;
    assert_eq!((noisy.len(), total), (50, 200));
    let (all, total) = recent("/v1/admin/alerts").await;
    assert_eq!((all.len(), total), (50, 201));
}

/// What a handler notes overrides what the route says, and root routers (the registries)
/// keep their own paths.
#[sqlx::test(migrator = "MIGRATOR")]
async fn handlers_notes_and_root_routes(db: PgPool) {
    use axum::Extension;
    use axum::routing::{post, put};
    use floor_core::AuditNote;

    let v1 = Router::new()
        .route(
            "/projects",
            post(|| async {
                (
                    StatusCode::CREATED,
                    Extension(AuditNote::project("maps")),
                    "{}",
                )
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            db.clone(),
            floor_ops::audit::record,
        ));
    let root = Router::new()
        .route(
            "/packages/binaries/{name}/{version}",
            put(|| async {
                (
                    Extension(AuditNote {
                        actor: Some("alihussnainrb/floor (GitHub Actions)".into()),
                        action: Some("packages.publish".into()),
                        project: None,
                        target: Some("binaries · floor 0.6.0".into()),
                    }),
                    "{}",
                )
            }),
        )
        .route("/oauth/token", post(|| async { "{}" }))
        .layer(axum::middleware::from_fn_with_state(
            db.clone(),
            floor_ops::audit::record_root,
        ));
    let app = Router::new().nest("/v1", v1).merge(root);
    for (method, path) in [
        (Method::POST, "/v1/projects"),
        (Method::PUT, "/packages/binaries/floor/0.6.0"),
        (Method::POST, "/oauth/token"),
    ] {
        let (status, _) = call(&app, method, path, Some(json!({}))).await;
        assert!(status.is_success(), "{path}: {status}");
    }

    // Writes land in the background.
    for _ in 0..50 {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ops.audit")
            .fetch_one(&db)
            .await
            .unwrap();
        if n >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let rows: Vec<_> = sqlx::query_as::<_, (String, String, Option<String>, String, String)>(
        "SELECT actor, action, project, route, target FROM ops.audit ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2, "token exchanges aren't audited: {rows:#?}");
    let created = rows.iter().find(|r| r.3 == "/v1/projects").unwrap();
    assert_eq!(created.1, "projects.create");
    assert_eq!(created.2.as_deref(), Some("maps"));
    let published = rows
        .iter()
        .find(|r| r.3 == "/packages/binaries/{name}/{version}")
        .unwrap();
    assert_eq!(published.0, "alihussnainrb/floor (GitHub Actions)");
    assert_eq!(published.1, "packages.publish");
    assert_eq!(published.4, "binaries · floor 0.6.0");
}

/// A customer of team `org`, which owns `projects`, signed in: their console session token.
async fn customer(db: &PgPool, org: &str, projects: &[&str]) -> String {
    let org_id = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org_id)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    let user_id = uuid::Uuid::now_v7();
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

async fn call_as(app: &Router, method: Method, path: &str, token: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_see_only_their_projects_alerts(db: PgPool) {
    let ops = OpsState::new(db.clone(), OpsConfig::default()).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    );
    let v1 = Router::new()
        .nest("/admin", floor_ops::http::admin_router(ops.clone()))
        .merge(floor_ops::http::operator_router(ops.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ));
    let app = Router::new().nest("/v1", v1);
    for (slug, name) in [("sl", "Street Lights"), ("wt", "Water Tanks")] {
        floor_core::projects::create(
            &db,
            floor::api::CreateProject {
                slug: slug.into(),
                name: name.into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
    }
    sample(
        &ops,
        "floor_gateway_down{project=\"sl\",device=\"SL-GW-0217\"} 1
         floor_gateway_down{project=\"wt\",device=\"WT-GW-0001\"} 1
",
    )
    .await;
    let (status, _) = call(
        &app,
        Method::PUT,
        "/v1/admin/alerts/rules/Gateway%20down",
        Some(json!({ "expr": "floor_gateway_down == 1", "severity": "critical" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    floor_ops::alerts::evaluate(&ops).await.unwrap();
    let kim = customer(&db, "water", &["wt"]).await;

    // Their project's alerts only, with Floor's rules and without Floor's on-call contacts.
    let (status, o) = call_as(&app, Method::GET, "/v1/projects/wt/alerts", &kim).await;
    assert_eq!(status, StatusCode::OK, "{o}");
    let active = o["active"].as_array().unwrap();
    assert_eq!(active.len(), 1, "{o}");
    assert_eq!(active[0]["labels"]["project"], "wt");
    assert!(
        o["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "Gateway down")
    );
    // What watches the server itself isn't theirs to see.
    let named = |n: &str| {
        o["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == n)
    };
    assert!(named("Device offline"), "{o}");
    assert!(!named("Backup missed") && !named("Disk filling"), "{o}");
    assert_eq!(o["recipients"], json!([]));
    let wt_alert = active[0]["id"].as_str().unwrap().to_owned();
    let (_, all) = call(&app, Method::GET, "/v1/admin/alerts", None).await;
    assert_eq!(all["active"].as_array().unwrap().len(), 2);

    // Another team's project: not found. Floor's own views and the on-call controls: super admins only.
    for path in [
        "/v1/projects/sl/alerts",
        "/v1/projects/sl/logs",
        "/v1/projects/sl/logs/hits",
    ] {
        let (status, _) = call_as(&app, Method::GET, path, &kim).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    for (method, path) in [
        (Method::GET, "/v1/admin/alerts".to_owned()),
        (Method::GET, "/v1/admin/logs".to_owned()),
        (Method::GET, "/v1/admin/logs/hits".to_owned()),
        (Method::GET, "/v1/admin/metrics/query?query=up".to_owned()),
        (Method::GET, "/v1/admin/audit".to_owned()),
        (
            Method::POST,
            format!("/v1/admin/alerts/{wt_alert}/acknowledge"),
        ),
    ] {
        let (status, _) = call_as(&app, method.clone(), &path, &kim).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }

    // Their own project's alert they acknowledge from the project; another project's they can't.
    let sl_alert = all["active"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["labels"]["project"] == "sl")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for path in [
        format!("/v1/projects/wt/alerts/{sl_alert}/acknowledge"),
        format!("/v1/projects/sl/alerts/{sl_alert}/acknowledge"),
    ] {
        let (status, _) = call_as(&app, Method::POST, &path, &kim).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, a) = call_as(
        &app,
        Method::POST,
        &format!("/v1/projects/wt/alerts/{wt_alert}/acknowledge"),
        &kim,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert!(a["acknowledged_by"].as_str().unwrap().contains('@'), "{a}");
}

/// An update or an outage of floord's own: the time it was away is remembered across restarts.
#[sqlx::test(migrator = "MIGRATOR")]
async fn time_away_is_remembered(db: PgPool) {
    let config = || OpsConfig {
        metrics_days: 7,
        ..OpsConfig::default()
    };
    // Postgres keeps microseconds.
    let now = time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .unwrap();
    let ago = |m: i64| now - time::Duration::minutes(m);
    let points = || floor_ops::tsdb::parse_exposition("floor_up 1\n");

    let ops = OpsState::new(db.clone(), config()).unwrap();
    assert_eq!(ops.tsdb.away(now).await.unwrap(), []);
    for m in [241, 240] {
        ops.tsdb.record(ago(m), points()).await.unwrap();
    }

    // Back after four hours, before and after the first sampling.
    let ops = OpsState::new(db.clone(), config()).unwrap();
    let away = [(ago(240), ago(1))];
    assert_eq!(ops.tsdb.away(ago(1)).await.unwrap(), away);
    ops.tsdb.record(ago(1), points()).await.unwrap();
    assert_eq!(ops.tsdb.away(now).await.unwrap(), away);

    // And after another, quick restart.
    let ops = OpsState::new(db, config()).unwrap();
    assert_eq!(ops.tsdb.away(now).await.unwrap(), away);
}
