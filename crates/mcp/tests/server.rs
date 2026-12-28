//! The MCP server as a client sees it, for a customer and for Floor's admin token, against a
//! real Postgres (`DATABASE_URL`). Projects and sign-in are Floor's own API; what other parts of
//! Floor answer (alerts, logs, devices…) is made up here, behind the same check of who's asking.

use axum::body::Body;
use axum::extract::{Path, RawQuery};
use axum::http::{Method, Request, StatusCode, header};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::ai_tools::ThroughMcp;
use floor_identity::{AdminToken, IdentityState, require_operator, require_superuser};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const PASSWORD: &str = "correct horse battery";

fn device(n: u32) -> Value {
    json!({
        "id": format!("00000000-0000-0000-0000-{n:012}"),
        "project": "sl",
        "hardware_id": format!("SL-GW-{n:04}"),
        "name": format!("Gateway {n}"),
        "kind": "ESP32 gateway",
        "status": "active",
        "key_fingerprint": "ab:cd",
        "labels": { "site": "Clifton" },
        "claim_code_hint": null,
        "claim_code_registered": false,
        "firmware_version": if n < 30 { "1.4.1" } else { "1.4.2" },
        "claimed_at": "2026-12-01T00:00:00Z",
        "approved_at": "2026-12-01T00:00:00Z",
        "approved_by": "admin token",
        "last_token_at": null,
        "token_count": 1,
        "mqtt_topics": "sl/#",
        "online": n >= 3,
        "connected_at": null,
        "last_seen_at": "2026-12-22T07:00:00Z",
        "client_ip": null,
        "health": null,
        "health_at": null,
        "type_version": null,
        "org_id": null,
        "org": null
    })
}

const SHELL: &str = "01a2a6e2-b328-7552-9519-185468cd1b68";

/// How a command on a device went.
fn ran(code: i32, stdout: &str, stderr: &str) -> Value {
    json!({
        "session": SHELL, "exit_code": code, "stopped": null, "stdout": stdout,
        "stderr": stderr, "cut": false, "duration_ms": 840
    })
}

/// Stand-ins for the parts of Floor's API the tools read.
fn others() -> Router {
    let of = |what: &'static str| {
        get(move |Path(slug): Path<String>| async move { Json(json!([{ what: slug }])) })
    };
    Router::new()
        .route("/projects/{slug}/alerts", of("alerts"))
        .route("/projects/{slug}/queues", of("queues"))
        .route("/projects/{slug}/releases", of("releases"))
        .route("/projects/{slug}/deployments", of("deployments"))
        .route(
            "/projects/{slug}/auth/settings",
            get(|Path(slug): Path<String>| async move {
                Json(json!({ "orgs": { "on": slug == "sl", "permissions_from": "code" } }))
            }),
        )
        .route(
            "/projects/{slug}/auth/roles",
            get(|| async {
                Json(json!({
                    "roles": [{ "key": "guard", "permissions": ["gates:open"], "members": 8 }],
                    "checks": { "gates:open": ["POST /api/gates/{lane}/open"] }
                }))
            }),
        )
        .route(
            "/projects/{slug}/functions",
            get(|Path(slug): Path<String>| async move {
                if slug == "quiet" {
                    return Json(json!({ "live": null, "events": null, "instances": [], "lines": [] }));
                }
                Json(json!({
                    "live": { "deployment": "01a2", "runtime": "bun" },
                    "events": { "deployment": "01a2", "waiting": 0, "handlers": [{ "name": "mqtt.events", "ok": 7 }] },
                    "instances": [],
                    "lines": [{ "at": "2026-12-24T07:19:04Z", "from": "function", "text": "opened in-1" }]
                }))
            }),
        )
        .route(
            "/projects/{slug}/functions/calls",
            // (What it was asked comes back as where the next page starts.)
            get(|RawQuery(q): RawQuery| async move {
                Json(json!({
                    "calls": [{
                        "id": "01a2", "at": "2026-12-26T14:32:06.511Z", "kind": "request",
                        "what": "/api/zones", "method": "GET", "result": "failed", "status": 500,
                        "attempt": 1, "max_attempts": 1, "took_ms": 41
                    }],
                    "next": q, "left_out": 0
                }))
            }),
        )
        .route(
            "/projects/{slug}/functions/calls/{id}",
            get(|Path((_, id)): Path<(String, String)>| async move {
                Json(json!({ "id": id, "lines": [{ "text": "no rows" }] }))
            }),
        )
        .route(
            "/projects/{slug}/logs",
            get(|Path(slug): Path<String>| async move {
                if slug == "quiet" {
                    return Json(json!([]));
                }
                Json(json!([{
                    "time": "2026-12-22T07:19:04.219328Z",
                    "level": "error",
                    "source": "floor-app-sl-api",
                    "message": "GET /api/sites",
                    "fields": { "status": "500", "unit": "floor-app@01a2.service" }
                }]))
            }),
        )
        .route(
            "/projects/{slug}/devices",
            get(|RawQuery(q): RawQuery| async move {
                // The filters are Floor's own work (crates/devices/tests/list.rs): what it was
                // asked comes back as the next cursor.
                match q.as_deref() {
                    None => Json(json!((0..1000).map(device).collect::<Vec<_>>())),
                    Some(q) => {
                        let page: Vec<Value> = (0..50).map(device).collect();
                        Json(json!({ "devices": page, "next": q }))
                    }
                }
            }),
        )
        .route(
            "/projects/{slug}/domains",
            get(|Path(slug): Path<String>| async move {
                Json(json!({
                    "domains": [{
                        "hostname": "app.example.com",
                        "state": "needs_proof",
                        "proof": {
                            "kind": "TXT", "name": "_floor.app", "value": format!("floor-domain={slug}")
                        }
                    }],
                    "limit": 25,
                    "may_change": true
                }))
            }),
        )
        .route(
            "/projects/{slug}/fleet/counts",
            get(|| async {
                Json(json!({
                    "total": 1000, "online": 997, "offline": 3, "pending": 0, "revoked": 0,
                    "kinds": [{ "name": "ESP32 gateway", "devices": 1000 }],
                    "firmware": [{ "name": "1.4.2", "devices": 970 }, { "name": "1.4.1", "devices": 30 }],
                    "orgs": []
                }))
            }),
        )
        .route(
            "/projects/{slug}/devices/{hw}",
            get(|| async { Json(device(7)) }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/config",
            get(|| async { Json(json!({ "version": 3 })) }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect",
            get(|| async {
                Json(json!({ "online": true, "answers": true, "screen": true, "ai_tools": false, "open": 0 }))
            }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/screenshot",
            post(
                |Extension(_): Extension<ThroughMcp>, Json(body): Json<Value>| async move {
                    if body["max_side"] == 100 {
                        let why = json!({ "error": "SL-GW-0007 doesn't show its screen" });
                        return (StatusCode::CONFLICT, Json(why));
                    }
                    assert_eq!(body["max_side"], 1568);
                    let picture = json!({
                        "session": SHELL, "media_type": "image/jpeg", "width": 1568,
                        "height": 882, "size": 3, "data": "/9j/"
                    });
                    (StatusCode::OK, Json(picture))
                },
            ),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/logs",
            get(|q: RawQuery| async move { Json(ran(0, &q.0.unwrap(), "")) }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/check",
            get(|| async { Json(ran(0, "== system ==\n", "")) }),
        )
        // The rest is asked by an AI tool, whichever way it signed in, and says so.
        .route(
            "/projects/{slug}/devices/{hw}/connect/run",
            post(
                |Extension(tool): Extension<ThroughMcp>, Json(body): Json<Value>| async move {
                    assert_eq!(tool.0, "claude-code/2.1");
                    assert_eq!(body, json!({ "command": "ls /nope", "timeout_secs": 5 }));
                    Json(ran(2, "", "ls: /nope: No such file or directory\n"))
                },
            ),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/read-file",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "session": SHELL, "path": body["path"], "size": 5, "content": "gate\n"
                }))
            }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/write-file",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["content"], "naïve");
                Json(json!({ "session": SHELL, "path": body["path"], "size": 6 }))
            }),
        )
        .route(
            "/projects/{slug}/devices/{hw}/connect/shell",
            post(|| async {
                let said = json!({
                    "session": SHELL, "output": "pi@gw:~$ ", "left_out": 0, "ended": null
                });
                (StatusCode::CREATED, Json(said))
            }),
        )
        .route(
            "/projects/{slug}/connect/shells/{id}",
            post(
                |Path((_, id)): Path<(String, String)>, Json(body): Json<Value>| async move {
                    assert_eq!(id, SHELL);
                    Json(json!({
                        "session": SHELL, "output": body["text"], "left_out": 7,
                        "ended": "the shell exited"
                    }))
                },
            )
            .delete(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            "/projects/{slug}/sql/schema",
            get(|| async {
                Json(json!([{
                    "schema": "public", "name": "orders", "kind": "table", "rows_estimate": 12,
                    "columns": [
                        { "name": "id", "type": "bigint", "nullable": false, "primary_key": true },
                        { "name": "note", "type": "text", "nullable": true, "primary_key": false }
                    ]
                }]))
            }),
        )
        .route(
            "/projects/{slug}/sql/run",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["write"], false);
                let broken = body["sql"] == "SELEC 1";
                Json(json!({
                    "columns": [{ "name": "id", "type": "int8" }, { "name": "note", "type": "text" }],
                    "rows": if broken { json!([]) } else { json!([["1", null], ["2", "hi"]]) },
                    "row_count": if broken { 0 } else { 2 },
                    "truncated": false, "rows_affected": 0, "ms": 1, "pending": null,
                    "error": broken.then(|| json!({
                        "message": "syntax error at or near \"SELEC\"",
                        "code": "42601", "line": 1, "column": 1
                    }))
                }))
            }),
        )
}

/// The same for Floor's own API, which is its super users'.
fn floors() -> Router {
    let all = |what: &'static str| get(move || async move { Json(json!([{ what: "all" }])) });
    Router::new()
        .route("/alerts", all("alerts"))
        .route("/queues", all("queues"))
        .route("/releases", all("releases"))
        .route("/deployments", all("deployments"))
        .route("/backups", all("backups"))
}

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let admin = floor_identity::http::admin_router(identity.clone())
        .merge(floors())
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_superuser,
        ));
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .merge(floor_identity::http::operator_router(identity.clone()))
        .merge(others())
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .nest("/admin", admin)
        .merge(floor_identity::http::public_router(identity.clone()));
    let api = Router::new().nest("/v1", v1);
    floor_mcp::router(identity, api.clone(), vec!["floor.test".into()]).merge(api)
}

async fn api(app: &Router, method: Method, uri: &str, token: &str, body: Value) -> Value {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(
        status.is_success(),
        "{uri}: {status} {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// An MCP client. No session: Floor keeps none between requests.
struct Client {
    app: Router,
    token: String,
    /// A session id from before a restart, as a client that still holds one sends it.
    stale: Option<&'static str>,
}

impl Client {
    async fn connect(app: &Router, token: &str) -> Self {
        let mut c = Self {
            app: app.clone(),
            token: token.to_owned(),
            stale: None,
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" }
        });
        let r = c.request("initialize", hello).await;
        assert_eq!(r["result"]["serverInfo"]["name"], "floor");
        c.post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        c
    }

    async fn post(&self, body: Value) -> String {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::HOST, "floor.test")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::USER_AGENT, "claude-code/2.1")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token));
        if body["method"] != "initialize" {
            req = req.header("mcp-protocol-version", "2025-06-18");
        }
        if let Some(id) = self.stale {
            req = req.header("mcp-session-id", id);
        }
        let req = req.body(Body::from(body.to_string())).unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        assert!(res.status().is_success(), "{}", res.status());
        assert!(!res.headers().contains_key("mcp-session-id"));
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let text = self.post(body).await;
        let answer: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: no answer in {text}"));
        assert_eq!(answer["id"], 1, "{text}");
        answer
    }

    async fn tools(&mut self) -> Vec<String> {
        let r = self.request("tools/list", json!({})).await;
        r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The tool's text, and whether it said it failed.
    async fn call(&mut self, tool: &str, args: Value) -> (String, bool) {
        let r = self
            .request("tools/call", json!({ "name": tool, "arguments": args }))
            .await;
        let result = &r["result"];
        (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{tool}: {r}"))
                .to_owned(),
            result["isError"] == true,
        )
    }

    async fn ok(&mut self, tool: &str, args: Value) -> String {
        let (text, failed) = self.call(tool, args).await;
        assert!(!failed, "{tool}: {text}");
        text
    }
}

/// A customer whose team has the projects `sl` and `quiet`; `other` is someone else's. Their
/// console session.
async fn seed(app: &Router, db: &PgPool) -> String {
    for slug in ["yarrel", "elsewhere"] {
        api(
            app,
            Method::POST,
            "/v1/admin/orgs",
            ADMIN,
            json!({ "slug": slug, "name": slug }),
        )
        .await;
    }
    for (slug, org) in [
        ("sl", "yarrel"),
        ("quiet", "yarrel"),
        ("other", "elsewhere"),
    ] {
        api(
            app,
            Method::POST,
            "/v1/projects",
            ADMIN,
            json!({ "slug": slug, "name": slug, "hostnames": [] }),
        )
        .await;
        sqlx::query(
            "UPDATE core.projects SET org_id = (SELECT id FROM identity.orgs WHERE slug = $2)
              WHERE slug = $1",
        )
        .bind(slug)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    }
    api(
        app,
        Method::POST,
        "/v1/admin/users",
        ADMIN,
        json!({ "email": "ayesha@example.com", "name": "Ayesha", "org": "yarrel", "password": PASSWORD }),
    )
    .await;
    sqlx::query("UPDATE identity.users SET customer = true, team_role = 'owner'")
        .execute(db)
        .await
        .unwrap();
    let login = api(
        app,
        Method::POST,
        "/v1/auth/login",
        "",
        json!({ "email": "ayesha@example.com", "password": PASSWORD }),
    )
    .await;
    login["token"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_customer_reads_all_their_projects_or_one(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    let mut c = Client::connect(&app, &token).await;

    let tools = c.tools().await;
    for theirs in ["alerts", "queues", "list_releases", "list_devices"] {
        assert!(tools.iter().any(|t| t == theirs), "{theirs}");
    }
    assert!(
        !tools
            .iter()
            .any(|t| t == "query_metrics" || t == "audit_log" || t == "backup_status")
    );

    // Without a project, each of theirs in turn, and never someone else's.
    for (tool, what) in [
        ("alerts", "alerts"),
        ("queues", "queues"),
        ("list_releases", "releases"),
        ("list_deployments", "deployments"),
    ] {
        let text = c.ok(tool, json!({})).await;
        for slug in ["sl", "quiet"] {
            let part = format!("## {slug}\n[{{\"{what}\":\"{slug}\"}}]");
            assert!(text.contains(&part), "{tool}: {text}");
        }
        assert!(!text.contains("other"), "{tool}: {text}");

        let one = c.ok(tool, json!({ "project": "sl" })).await;
        assert_eq!(one, format!("[{{\"{what}\":\"sl\"}}]"));
        let (text, failed) = c.call(tool, json!({ "project": "other" })).await;
        assert!(failed && text.contains("404"), "{tool}: {text}");
    }

    // Logs come as lines.
    let line = "2026-12-22T07:19:04.219Z error floor-app-sl-api: GET /api/sites status=500";
    let one = c.ok("search_logs", json!({ "project": "sl" })).await;
    assert_eq!(one.trim_end(), line);
    let both = c.ok("search_logs", json!({ "minutes": 5 })).await;
    assert!(both.contains(&format!("## sl\n{line}")), "{both}");
    assert!(
        both.contains("## quiet\nNo lines match in the last 5 minutes."),
        "{both}"
    );

    // How their functions do, with what they printed.
    let text = c.ok("get_functions", json!({ "project": "sl" })).await;
    assert!(text.contains(r#""name":"mqtt.events""#), "{text}");
    assert!(
        text.ends_with("2026-12-24T07:19:04Z function: opened in-1"),
        "{text}"
    );
    let text = c.ok("get_functions", json!({ "project": "quiet" })).await;
    assert!(text.starts_with("No functions are live"), "{text}");
    let (text, failed) = c.call("get_functions", json!({ "project": "other" })).await;
    assert!(failed && text.contains("404"), "{text}");

    // Their calls, a line each, and one of them.
    let args = json!({ "project": "sl", "result": "failed", "search": "zone 6", "limit": 500, "cold": true });
    let text = c.ok("list_function_calls", args).await;
    assert!(
        text.starts_with(
            "2026-12-26T14:32:06.511Z request GET /api/zones: failed 500, 41 ms id 01a2\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("\"limit=100&result=failed&q=zone%206&cold=true\""),
        "{text}"
    );
    let args = json!({ "project": "sl", "id": "01a2" });
    let text = c.ok("get_function_call", args).await;
    assert!(text.contains("no rows"), "{text}");

    // What they may not read says where theirs is.
    let args = json!({ "method": "GET", "path": "/v1/admin/alerts" });
    let (text, failed) = c.call("call_api", args).await;
    assert!(failed && text.contains("/v1/projects/{slug}/"), "{text}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_large_fleet_is_counted_and_listed_briefly(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    let mut c = Client::connect(&app, &token).await;

    let text = c.ok("list_devices", json!({ "project": "sl" })).await;
    assert!(text.len() < 20_000, "{}", text.len());
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["matching"], 1000);
    assert_eq!(v["by_state"], json!({ "offline": 3, "online": 997 }));
    assert_eq!(v["by_firmware"], json!({ "1.4.1": 30, "1.4.2": 970 }));
    assert_eq!(v["devices"].as_array().unwrap().len(), 50);

    assert_eq!(v["by_type"], json!({ "ESP32 gateway": 1000 }));
    assert_eq!(v["next"], "limit=50");

    let args = json!({
        "project": "sl", "state": "Offline", "search": "model town", "type": "ESP32 gateway",
        "limit": 9000, "cursor": "abc"
    });
    let v: Value = serde_json::from_str(&c.ok("list_devices", args).await).unwrap();
    assert_eq!(
        v["next"],
        "online=false&search=model%20town&kind=ESP32%20gateway&limit=500&cursor=abc"
    );

    let args = json!({ "project": "sl", "device": "SL-GW-0007" });
    let v: Value = serde_json::from_str(&c.ok("get_device", args).await).unwrap();
    assert_eq!(v["device"]["hardware_id"], "SL-GW-0007");
    assert_eq!(v["config"]["version"], 3);

    // The whole list through call_api is too long: it keeps whole devices, and says so.
    let args = json!({ "method": "GET", "path": "/v1/projects/sl/devices" });
    let text = c.ok("call_api", args).await;
    let (list, note) = text.split_once('\n').unwrap();
    let list: Vec<Value> = serde_json::from_str(list).unwrap();
    assert!(
        note.contains(&format!("the first {} of 1000", list.len())),
        "{note}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_runs_floor_sees_all_of_it(db: PgPool) {
    let app = app(db.clone());
    seed(&app, &db).await;
    let mut c = Client::connect(&app, ADMIN).await;
    let tools = c.tools().await;
    assert!(tools.iter().any(|t| t == "query_metrics"));
    assert!(tools.iter().any(|t| t == "audit_log"));
    assert!(tools.iter().any(|t| t == "backup_status"));
    // The docs' page lists every tool.
    let page = include_str!("../../../site/docs/build/mcp.md");
    let missing: Vec<_> = tools
        .iter()
        .filter(|t| !page.contains(&format!("`{t}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "add to site/docs/build/mcp.md: {missing:?}"
    );
    assert_eq!(c.ok("alerts", json!({})).await, r#"[{"alerts":"all"}]"#);
    assert_eq!(
        c.ok("queues", json!({ "project": "sl" })).await,
        r#"[{"queues":"sl"}]"#
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn without_a_token_it_says_where_to_sign_in(db: PgPool) {
    let app = app(db);
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::HOST, "floor.test")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let sign_in = res.headers()[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(sign_in.contains("http://floor.test/.well-known/oauth-protected-resource/mcp"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn it_says_who_may_do_what(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    let mut c = Client::connect(&app, &token).await;
    let domains = c.ok("list_domains", json!({ "project": "sl" })).await;
    assert!(domains.contains("needs_proof"), "{domains}");
    assert!(domains.contains("floor-domain=sl"), "{domains}");
    let roles = c.ok("list_roles", json!({ "project": "sl" })).await;
    let roles: Value = serde_json::from_str(&roles).unwrap();
    assert!(roles["project_roles"].is_array(), "{roles}");
    assert_eq!(roles["permissions_from"], "code");
    let orgs = &roles["organization_roles"];
    assert_eq!(orgs["roles"][0]["permissions"], json!(["gates:open"]));
    assert_eq!(
        orgs["checks"]["gates:open"][0],
        "POST /api/gates/{lane}/open"
    );
    // Without organizations, their roles mean nothing: they'd only mislead.
    let roles = c.ok("list_roles", json!({ "project": "quiet" })).await;
    let roles: Value = serde_json::from_str(&roles).unwrap();
    assert_eq!(roles["organizations"], false);
    assert!(roles.get("organization_roles").is_none(), "{roles}");
    // Somebody else's project isn't there.
    let (text, failed) = c.call("list_roles", json!({ "project": "other" })).await;
    assert!(failed && text.contains("404"), "{text}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_restart_disconnects_nobody(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    // A client that connected to the floord before this one: its session id means nothing here.
    let mut c = Client {
        app: app.clone(),
        token,
        stale: Some("7f3c0a52-0000-4000-8000-000000000000"),
    };
    assert!(c.ok("list_projects", json!({})).await.contains("quiet"));
    // There is no stream to hold open: clients that ask are told so, and go on without.
    let req = Request::builder()
        .uri("/mcp")
        .header(header::HOST, "floor.test")
        .header(header::ACCEPT, "text/event-stream")
        .header(header::AUTHORIZATION, format!("Bearer {}", c.token))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn it_reads_a_database_and_finds_endpoints(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    let mut c = Client::connect(&app, &token).await;
    assert_eq!(
        c.ok("database_tables", json!({ "project": "sl" })).await,
        "public.orders (about 12 rows): id bigint primary key, note text null\n"
    );
    let args = json!({ "project": "sl", "sql": "SELECT id, note FROM orders" });
    assert_eq!(
        c.ok("run_sql", args).await,
        "[\"id\",\"note\"]\n[\"1\",null]\n[\"2\",\"hi\"]\n(2 rows)"
    );
    // What Postgres refuses is a failed call, with its reason.
    let (text, failed) = c
        .call("run_sql", json!({ "project": "sl", "sql": "SELEC 1" }))
        .await;
    assert!(failed && text.contains("syntax error"), "{text}");
    let (text, failed) = c
        .call("run_sql", json!({ "project": "other", "sql": "SELECT 1" }))
        .await;
    assert!(failed && text.contains("404"), "{text}");

    let found = c.ok("list_api", json!({ "query": "rollout pause" })).await;
    assert_eq!(
        found,
        "POST /v1/projects/{slug}/releases/{id}/rollout/pause"
    );

    // Every tool says what it is and whether it only reads.
    let r = c.request("tools/list", json!({})).await;
    for t in r["result"]["tools"].as_array().unwrap() {
        let hints = &t["annotations"];
        assert!(hints["title"].is_string(), "{t}");
        let changes = [
            "call_api",
            "device_exec",
            "device_write_file",
            "device_shell_open",
            "device_shell",
            "device_shell_close",
        ];
        let name = t["name"].as_str().unwrap();
        assert_eq!(hints["readOnlyHint"], !changes.contains(&name), "{t}");
    }
}

/// Floor Connect: what a device says comes back as it would look in a terminal.
#[sqlx::test(migrator = "MIGRATOR")]
async fn it_works_on_a_device(db: PgPool) {
    let app = app(db.clone());
    let token = seed(&app, &db).await;
    let mut c = Client::connect(&app, &token).await;
    let on = |more: Value| {
        let mut args = json!({ "project": "sl", "device": "SL-GW-0007" });
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    let device: Value = serde_json::from_str(&c.ok("get_device", on(json!({}))).await).unwrap();
    assert_eq!(device["connect"]["answers"], true);

    let logs = on(json!({ "unit": "ssh", "lines": 20, "contains": "a b" }));
    assert_eq!(
        c.ok("device_logs", logs).await,
        "unit=ssh&lines=20&contains=a%20b\n[exit code 0 after 0.8 s]"
    );
    assert_eq!(
        c.ok("device_diagnostics", on(json!({}))).await,
        "== system ==\n[exit code 0 after 0.8 s]"
    );
    // A picture comes as one, with a line about it.
    let r = c
        .request(
            "tools/call",
            json!({ "name": "device_screenshot", "arguments": on(json!({})) }),
        )
        .await;
    assert_eq!(
        r["result"]["content"],
        json!([
            { "type": "text", "text": "SL-GW-0007's screen, 1568 by 882 pixels here." },
            { "type": "image", "data": "/9j/", "mimeType": "image/jpeg" }
        ])
    );
    let (text, failed) = c
        .call("device_screenshot", on(json!({ "max_side": 100 })))
        .await;
    assert!(failed && text.contains("doesn't show its screen"), "{text}");
    // A command that fails is still an answer.
    let run = on(json!({ "command": "ls /nope", "timeout_secs": 5 }));
    assert_eq!(
        c.ok("device_exec", run).await,
        "[errors]\nls: /nope: No such file or directory\n[exit code 2 after 0.8 s]"
    );
    let file = on(json!({ "path": "/etc/hostname" }));
    assert_eq!(c.ok("device_read_file", file).await, "gate\n");
    let file = on(json!({ "path": "/tmp/x", "content": "naïve" }));
    assert_eq!(
        c.ok("device_write_file", file).await,
        "Wrote 6 bytes to /tmp/x."
    );
    assert_eq!(
        c.ok("device_shell_open", on(json!({}))).await,
        format!("pi@gw:~$ \n[shell {SHELL} is open]")
    );
    let typed = json!({ "project": "sl", "shell": SHELL, "text": "exit\n" });
    assert_eq!(
        c.ok("device_shell", typed).await,
        format!("[… 7 older bytes left out …]\nexit\n[shell {SHELL} is closed: the shell exited]")
    );
    assert_eq!(
        c.ok(
            "device_shell_close",
            json!({ "project": "sl", "shell": SHELL })
        )
        .await,
        "The shell is closed."
    );
}
