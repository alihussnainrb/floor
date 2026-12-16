//! Hooks, route flags, batched MQTT, KV atomics, locks, rate limits, small blobs, realtime
//! subscriptions and channel access, against the test harness's fake Floor.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use floor::link::TriggerSpec;
use floor::testing::TestApp;
use floor::{
    App, Audit, Auth, Cx, Error, Json, Limits, Method, MqttBatch, Permissions, RequestInfo,
    ResponseInfo, Result, RouteFlags,
};
use serde::{Deserialize, Serialize};

#[derive(Clone)]
struct Tenant(String);

async fn whoami(cx: Cx) -> Result<String> {
    Ok(cx.get::<Tenant>().map(|t| t.0).unwrap_or_default())
}

async fn open_gate(cx: Cx) -> Result<&'static str> {
    cx.audit(Audit::new("gate.opened").target("lane 3")).await?;
    Ok("open")
}

#[tokio::test]
async fn hooks_wrap_routes() {
    let after_ran = Arc::new(AtomicUsize::new(0));
    let mut app = App::new("hooks", "0.1.0");
    app.route(Method::GET, "/api/whoami", Auth::SignedIn, whoami);
    app.route(Method::GET, "/api/admin/stats", Auth::SignedIn, whoami);
    app.route_full(
        Method::POST,
        "/api/gates/open",
        Auth::SignedIn,
        Limits::default(),
        RouteFlags {
            org: true,
            audit: true,
        },
        open_gate,
    );
    app.before(None, |cx: Cx, _req: RequestInfo| async move {
        let org = cx.org().unwrap_or("none").to_owned();
        cx.set(Tenant(org));
        Ok(())
    });
    app.before(Some("/api/admin"), |cx: Cx, _req: RequestInfo| async move {
        if cx.org_role() != Some("admin") {
            return Err(Error::forbidden("admins only"));
        }
        Ok(())
    });
    let counter = after_ran.clone();
    app.after(None, move |_cx: Cx, req: RequestInfo, res: ResponseInfo| {
        let counter = counter.clone();
        async move {
            assert!(!req.route.is_empty());
            assert!(res.status >= 200);
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let t = TestApp::start(app).await;
    let token = t.sign_in(&["guard"]);

    let r = t
        .send_with(
            Method::GET,
            "/api/whoami",
            Some(&token),
            &[("x-request-id", "req-42")],
            None,
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.text(),
        "test-org",
        "a before hook's value reaches the handler"
    );
    assert_eq!(r.header("x-request-id"), Some("req-42"));

    let r = t.get("/api/admin/stats", Some(&token)).await;
    assert_eq!(r.status, 403, "the prefix hook refuses: {}", r.text());
    assert_eq!(
        r.header("x-request-id").map(str::len),
        Some(32),
        "a made-up id"
    );

    let r = t.get("/api/nope", Some(&token)).await;
    assert_eq!(r.status, 404);

    // `org`: an active organization is needed.
    let r = t
        .post("/api/gates/open", Some(&token), serde_json::json!({}))
        .await;
    assert_eq!(r.status, 403, "{}", r.text());
    let member = t.sign_in_to_org("acme", "admin", &[]);
    let r = t
        .post("/api/gates/open", Some(&member), serde_json::json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    let audited = t.audited();
    assert_eq!(audited.len(), 3, "{audited:?}");
    // The refusal is audited too.
    assert_eq!(audited[0].action, "POST /api/gates/open");
    assert_eq!(audited[0].status, Some(403));
    assert_eq!(audited[1].action, "gate.opened");
    assert_eq!(audited[1].target.as_deref(), Some("lane 3"));
    assert_eq!(audited[2].action, "POST /api/gates/open");
    assert_eq!(audited[2].status, Some(200));
    assert!(audited[2].org_id.is_some() && audited[2].actor.is_some());
    assert_eq!(audited[1].request_id, audited[2].request_id);

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        after_ran.load(Ordering::SeqCst),
        4,
        "after hooks ran for each routed response"
    );
    t.close().await;
}

#[derive(Debug, Deserialize)]
struct Reading {
    temp: f64,
}

static READINGS: AtomicUsize = AtomicUsize::new(0);
static SKIPPED: AtomicUsize = AtomicUsize::new(0);

async fn telemetry(_cx: Cx, batch: MqttBatch<Reading>) -> Result<()> {
    for m in &batch.messages {
        assert!(m.body.temp > 0.0);
        assert!(m.device.starts_with("gw-"));
    }
    READINGS.fetch_add(batch.messages.len(), Ordering::SeqCst);
    SKIPPED.fetch_add(batch.skipped, Ordering::SeqCst);
    Ok(())
}

#[tokio::test]
async fn batched_mqtt() {
    let mut app = App::new("batch", "0.1.0");
    app.mqtt_batch("+/telemetry", 500, 1000, telemetry);
    assert!(app.triggers().contains(&TriggerSpec::MqttBatch {
        filter: "+/telemetry".into(),
        max: 500,
        window_ms: 1000,
    }));
    let t = TestApp::start(app).await;
    t.mqtt_batch(
        "+/telemetry",
        &[
            ("gw-1/telemetry", serde_json::json!({ "temp": 21.5 })),
            ("gw-2/telemetry", serde_json::json!({ "temp": 22.0 })),
            ("gw-3/telemetry", serde_json::json!({ "nope": true })),
        ],
    )
    .await
    .unwrap();
    assert_eq!(READINGS.load(Ordering::SeqCst), 2);
    assert_eq!(
        SKIPPED.load(Ordering::SeqCst),
        1,
        "a bad payload doesn't fail the batch"
    );
    assert!(t.mqtt_batch("+/other", &[]).await.is_err());
    t.close().await;
}

#[test]
fn batch_settings_are_checked() {
    let mut app = App::new("batch", "0.1.0");
    app.mqtt_batch("+/t", 0, 1000, telemetry);
    assert!(app.check().is_err());
    let mut app = App::new("batch", "0.1.0");
    app.mqtt_batch("+/t", 10, 5, telemetry);
    assert!(app.check().is_err());
}

async fn coordination(cx: Cx) -> Result<Json<serde_json::Value>> {
    // Idempotency: the second set-if-absent says no.
    let first = cx
        .kv_set_nx("seen:evt-1", "1", Some(Duration::from_secs(60)))
        .await?;
    let again = cx.kv_set_nx("seen:evt-1", "1", None).await?;
    // Counters.
    cx.kv_incr("count", 5, None).await?;
    let n = cx.kv_incr("count", -2, None).await?;
    // Compare and swap.
    cx.kv_set("state", "a", None).await?;
    let swapped = cx.kv_cas("state", b"a", Some(b"b".to_vec()), None).await?;
    let stale = cx.kv_cas("state", b"a", Some(b"c".to_vec()), None).await?;
    // Locks with fencing tokens.
    let lock = cx
        .lock("ota:gw-1", Duration::from_secs(30), Duration::ZERO)
        .await?
        .expect("free");
    let busy = cx
        .lock("ota:gw-1", Duration::from_secs(30), Duration::ZERO)
        .await?;
    let renewed = lock.renew(Duration::from_secs(30)).await?;
    let first_token = lock.token();
    lock.release().await?;
    let next = cx
        .lock("ota:gw-1", Duration::from_secs(30), Duration::ZERO)
        .await?
        .expect("free again");
    // Rate limits.
    let a = cx
        .rate_limit("claims:1.2.3.4", 2, Duration::from_secs(60))
        .await?;
    let b = cx
        .rate_limit("claims:1.2.3.4", 2, Duration::from_secs(60))
        .await?;
    let c = cx
        .rate_limit("claims:1.2.3.4", 2, Duration::from_secs(60))
        .await?;
    // Small blobs.
    cx.blob_put("reports/x.json", b"{}".to_vec(), Some("application/json"))
        .await?;
    let blob = cx.blob_get("reports/x.json").await?.expect("written");
    let head = cx.blob_head("reports/x.json").await?.expect("written");
    let missing = cx.blob_get("reports/none").await?;
    Ok(Json(serde_json::json!({
        "first": first, "again": again, "n": n, "swapped": swapped, "stale": stale,
        "busy": busy.is_some(), "renewed": renewed, "fenced": next.token() > first_token,
        "rate": [a.allowed, b.allowed, c.allowed], "remaining": b.remaining,
        "retry": c.retry_after > Duration::ZERO, "denied": c.check().is_err(),
        "blob": blob.body.len(), "type": blob.content_type, "size": head.size,
        "missing": missing.is_none(),
    })))
}

#[tokio::test]
async fn kv_atomics_locks_limits_and_blobs() {
    let mut app = App::new("coord", "0.1.0");
    app.route(Method::POST, "/api/coord", Auth::Public, coordination);
    let t = TestApp::start(app).await;
    let r = t.post("/api/coord", None, serde_json::json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.json::<serde_json::Value>(),
        serde_json::json!({
            "first": true, "again": false, "n": 3, "swapped": true, "stale": false,
            "busy": false, "renewed": true, "fenced": true,
            "rate": [true, true, false], "remaining": 0, "retry": true, "denied": true,
            "blob": 2, "type": "application/json", "size": 2, "missing": true,
        })
    );
    assert_eq!(t.kv("state").as_deref(), Some(&b"b"[..]));
    t.close().await;
}

async fn limited(cx: Cx) -> Result<&'static str> {
    cx.rate_limit("one", 1, Duration::from_secs(60))
        .await?
        .check()?;
    Ok("ok")
}

#[tokio::test]
async fn a_denied_rate_limit_is_a_429_with_retry_after() {
    let mut app = App::new("limited", "0.1.0");
    app.route(Method::GET, "/api/x", Auth::Public, limited);
    let t = TestApp::start(app).await;
    assert_eq!(t.get("/api/x", None).await.status, 200);
    let r = t.get("/api/x", None).await;
    assert_eq!(r.status, 429, "{}", r.text());
    assert!(r.header("retry-after").is_some());
    t.close().await;
}

#[derive(Serialize, floor::Type)]
pub struct GateEvent {
    pub lane: u32,
}

floor::channel!(pub Gates = "gates", GateEvent, can = "gates:read", scope = org);
floor::channel!(pub Lanes = "lanes", GateEvent);

async fn publish(cx: Cx) -> Result<Json<u32>> {
    let org = cx.org_id()?.to_owned();
    Ok(Json(
        cx.publish_in(Gates, &org, &GateEvent { lane: 3 }).await?,
    ))
}

#[tokio::test]
async fn channels_declare_who_listens_and_subscriptions_hear() {
    let mut app = App::new("rt", "0.1.0");
    app.permissions(Permissions::new(&[("gates:read", &["guard", "admin"])]));
    app.channel::<Gates>("Gates");
    app.channel::<Lanes>("Lanes");
    app.route(Method::POST, "/api/publish", Auth::SignedIn, publish);
    let specs = app.triggers();
    assert!(specs.contains(&TriggerSpec::Channel {
        name: "gates".into(),
        roles: vec!["guard".into(), "admin".into()],
        permission: Some("gates:read".into()),
        org: true,
    }));
    assert!(specs.contains(&TriggerSpec::Channel {
        name: "lanes".into(),
        roles: vec![],
        permission: None,
        org: false,
    }));
    let t = TestApp::start(app).await;

    // A backend subscription, scoped to one organization.
    let cx = t.cx();
    let mut sub = cx
        .subscribe_in(&["app:gates", "mqtt:test/+/health"], Some("org-a"))
        .await
        .unwrap();
    assert_eq!(
        t.realtime("app:gates", Some("org-b"), serde_json::json!({ "lane": 1 })),
        0
    );
    assert_eq!(
        t.realtime(
            "mqtt:test/gw-1/health",
            Some("org-a"),
            serde_json::json!({ "ok": true })
        ),
        1
    );
    let m = sub.next().await.unwrap();
    assert_eq!(m.channel, "mqtt:test/gw-1/health");

    let member = t.sign_in_to_org("acme", "guard", &["gates:read"]);
    let r = t
        .post("/api/publish", Some(&member), serde_json::json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(t.published()[0].0, "app:gates");
    t.close().await;
}

#[test]
fn a_channel_needing_an_unknown_permission_is_refused() {
    let mut app = App::new("rt", "0.1.0");
    app.channel::<Gates>("Gates");
    assert!(app.check().unwrap_err().contains("gates:read"));
}

async fn guarded(_cx: Cx) -> Result<&'static str> {
    Ok("ok")
}

#[tokio::test]
async fn can_routes_accept_organization_permissions() {
    let mut app = App::new("can", "0.1.0");
    app.permissions(Permissions::new(&[("gates:open", &["admin"])]));
    app.route(Method::POST, "/api/open", Auth::Can("gates:open"), guarded);
    let t = TestApp::start(app).await;
    let outsider = t.sign_in(&["guard"]);
    let r = t
        .post("/api/open", Some(&outsider), serde_json::json!({}))
        .await;
    assert_eq!(r.status, 403);
    let member = t.sign_in_to_org("acme", "operator", &["gates:open"]);
    let r = t
        .post("/api/open", Some(&member), serde_json::json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    t.close().await;
}
