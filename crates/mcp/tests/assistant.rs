//! The console's assistant against a real Postgres (`DATABASE_URL`), Floor's core API and a fake
//! Anthropic endpoint that streams scripted replies and records what Floor sent.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use floor_mcp::assistant::{self, AssistantConfig, Endpoint};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

/// A reply block the fake streams.
enum Block {
    Thinking(&'static str),
    Text(&'static str),
    Tool(&'static str, &'static str, Value),
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<(HeaderMap, Value)>>,
    /// The replies, in order: blocks and stop reason.
    script: Mutex<Vec<(Vec<Block>, &'static str)>>,
}

fn event(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// One Messages API reply as server-sent events, the way Anthropic streams it.
fn stream(blocks: Vec<Block>, stop: &str) -> String {
    let mut out = event(
        "message_start",
        json!({"type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 100, "output_tokens": 1}
        }}),
    );
    for (i, b) in blocks.into_iter().enumerate() {
        let (start, deltas) = match b {
            Block::Thinking(sig) => (
                json!({"type": "thinking", "thinking": "", "signature": ""}),
                vec![
                    json!({"type": "thinking_delta", "thinking": "Let me look."}),
                    json!({"type": "signature_delta", "signature": sig}),
                ],
            ),
            Block::Text(t) => {
                let (a, b) = t.split_at(t.len() / 2);
                (
                    json!({"type": "text", "text": ""}),
                    vec![
                        json!({"type": "text_delta", "text": a}),
                        json!({"type": "text_delta", "text": b}),
                    ],
                )
            }
            Block::Tool(id, name, input) => (
                json!({"type": "tool_use", "id": id, "name": name, "input": {}}),
                vec![json!({"type": "input_json_delta", "partial_json": input.to_string()})],
            ),
        };
        out += &event(
            "content_block_start",
            json!({"type": "content_block_start", "index": i, "content_block": start}),
        );
        for d in deltas {
            out += &event(
                "content_block_delta",
                json!({"type": "content_block_delta", "index": i, "delta": d}),
            );
        }
        out += &event(
            "content_block_stop",
            json!({"type": "content_block_stop", "index": i}),
        );
    }
    out += &event(
        "message_delta",
        json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null},
               "usage": {"output_tokens": 20}}),
    );
    out + &event("message_stop", json!({"type": "message_stop"}))
}

async fn messages(State(f): State<Arc<Fake>>, h: HeaderMap, body: Bytes) -> Response {
    let v: Value = serde_json::from_slice(&body).unwrap();
    f.seen.lock().unwrap().push((h, v));
    let (blocks, stop) = {
        let mut s = f.script.lock().unwrap();
        assert!(
            !s.is_empty(),
            "the model was asked more often than scripted"
        );
        s.remove(0)
    };
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        stream(blocks, stop),
    )
        .into_response()
}

async fn serve(router: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    url
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Bytes) {
    call_as(app, method, uri, ADMIN, body).await
}

async fn call_as(
    app: &Router,
    method: Method,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Bytes) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let req = req
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    (status, res.into_body().collect().await.unwrap().to_bytes())
}

/// A POST that streams events: all of them, once the turn is done.
async fn events(app: &Router, uri: &str, body: Value) -> Vec<Value> {
    let (status, bytes) = call(app, Method::POST, uri, Some(body)).await;
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(status, StatusCode::OK, "{text}");
    text.lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|d| serde_json::from_str(d).unwrap())
        .collect()
}

async fn json(app: &Router, uri: &str) -> Value {
    let (status, bytes) = call(app, Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_slice(&bytes).unwrap()
}

fn kinds(evs: &[Value]) -> Vec<String> {
    evs.iter()
        .map(|e| match e["type"].as_str().unwrap() {
            "item" => format!("item:{}", e["item"]["kind"].as_str().unwrap()),
            t => t.to_owned(),
        })
        .collect()
}

/// The tool results Floor sent in the last user message of request `n`.
fn results(fake: &Fake, n: usize) -> Vec<Value> {
    let seen = fake.seen.lock().unwrap();
    let msgs = seen[n].1["messages"].as_array().unwrap().clone();
    let last = msgs.last().unwrap();
    assert_eq!(last["role"], "user");
    last["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "tool_result")
        .cloned()
        .collect()
}

fn result_text(r: &Value) -> String {
    match &r["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        other => other.to_string(),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn reads_proposes_and_waits_for_the_operator(db: PgPool) {
    let fake = Arc::new(Fake::default());
    let url = serve(
        Router::new()
            .route("/v1/messages", post(messages))
            .with_state(fake.clone()),
    )
    .await;
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let v1 = floor_core::http::router(CoreState {
        db: db.clone(),
        secrets,
    })
    .layer(axum::middleware::from_fn_with_state(
        identity.clone(),
        require_operator,
    ));
    let api = Router::new().nest("/v1", v1);
    let app = assistant::router(
        identity,
        api.clone(),
        AssistantConfig {
            anthropic: Endpoint {
                api_key: Some("sk-ant-platform".into()),
                base_url: url,
            },
            openai: Endpoint {
                api_key: None,
                base_url: "https://api.openai.com/v1".into(),
            },
            model: "claude-opus-5-5".into(),
            fallbacks: true,
            max_tokens: 16_000,
        },
    )
    .merge(api);

    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/projects",
        Some(json!({"slug": "sl", "name": "Street Lights", "hostnames": []})),
    )
    .await;
    assert!(s.is_success());

    let status = json(&app, "/v1/assistant").await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["model"], "claude-opus-5-5");

    // Reads, then a proposal: the turn stops for the operator.
    *fake.script.lock().unwrap() = vec![
        (
            vec![
                Block::Thinking("sig-1"),
                Block::Tool("toolu_1", "list_projects", json!({})),
            ],
            "tool_use",
        ),
        (
            vec![
                Block::Text("There is one project, `sl`. "),
                Block::Tool(
                    "toolu_2",
                    "propose_change",
                    json!({
                        "title": "Add Traffic Lights?",
                        "explain": "Creates project `tl` next to `sl`.",
                        "action": "Create project",
                        "method": "post",
                        "path": "/v1/projects",
                        "body": {"slug": "tl", "name": "Traffic Lights", "hostnames": []}
                    }),
                ),
            ],
            "tool_use",
        ),
    ];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({
            "project": "sl",
            "page": {"path": "/projects/sl", "title": "Overview"},
            "message": "Which projects are there? Add one for traffic lights."
        }),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "conversation",
            "item:question",
            "item:looked",
            "text",
            "text",
            "text_end",
            "item:proposal",
            "done"
        ],
        "{evs:#?}"
    );
    let id = evs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(evs[2]["item"]["label"], "Looked at the projects");
    let looked = &evs[2]["item"];
    assert_eq!(looked["id"], "toolu_1");
    assert_eq!(looked["tool"], "list_projects");
    assert_eq!(looked["input"], json!({}));
    assert_eq!(looked["ok"], true);
    assert!(looked["result"].as_str().unwrap().contains("Street Lights"));
    let proposal = &evs[6]["item"];
    assert_eq!(proposal["method"], "POST");
    assert_eq!(proposal["status"], "pending");
    assert_eq!(evs[7]["waiting"], true);
    {
        let seen = fake.seen.lock().unwrap();
        let (h, first) = &seen[0];
        assert_eq!(h["x-api-key"], "sk-ant-platform");
        assert!(
            h.get_all("anthropic-beta")
                .iter()
                .any(|v| v.to_str().unwrap().contains("server-side-fallback"))
        );
        assert_eq!(first["model"], "claude-opus-5-5");
        assert_eq!(first["stream"], true);
        assert_eq!(first["fallbacks"], "default");
        assert_eq!(first["output_config"]["effort"], "medium", "{first}");
        assert!(
            first.to_string().contains("ephemeral"),
            "prompt caching: {first}"
        );
        assert!(first.to_string().contains("propose_change"));
        // The page note and the question, as the first message.
        let q = first["messages"][0].to_string();
        assert!(
            q.contains("project `sl`") && q.contains("traffic lights"),
            "{q}"
        );
        // The second request replays the first turn, thinking signature and all.
        let second = seen[1].1["messages"].to_string();
        assert!(second.contains("sig-1"), "{second}");
    }
    let r = results(&fake, 1);
    assert_eq!(r.len(), 1);
    assert!(result_text(&r[0]).contains("Street Lights"));

    // Nothing was created yet.
    let projects = json(&app, "/v1/projects").await.to_string();
    assert!(!projects.contains("Traffic Lights"));

    // The operator approves: the change runs as them, and the model hears both results.
    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Done: `tl` is there now.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/proposals/toolu_2"),
        json!({"approve": true}),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        ["item:proposal", "text", "text", "text_end", "done"],
        "{evs:#?}"
    );
    assert_eq!(evs[0]["item"]["status"], "approved");
    assert_eq!(evs[4]["waiting"], false);
    let projects = json(&app, "/v1/projects").await.to_string();
    assert!(projects.contains("Traffic Lights"));
    let r = results(&fake, 2);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["tool_use_id"], "toolu_2");
    assert!(result_text(&r[0]).contains("approved"));

    // Deciding again is refused.
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/v1/assistant/conversations/{id}/proposals/toolu_2"),
        Some(json!({"approve": true})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // The conversation reloads as the console shows it.
    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    let shown: Vec<&str> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        shown,
        ["question", "looked", "answer", "proposal", "answer"]
    );
    assert_eq!(c["items"][3]["status"], "approved");
    assert_eq!(c["busy"], false);
    let looked = &c["items"][1];
    assert_eq!(looked["id"], "toolu_1");
    assert_eq!(looked["tool"], "list_projects");
    assert_eq!(looked["ok"], true);
    assert!(looked["result"].as_str().unwrap().contains("Street Lights"));

    // Another proposal, left undecided: the next question sets it aside.
    *fake.script.lock().unwrap() = vec![
        (
            vec![Block::Tool(
                "toolu_3",
                "propose_change",
                json!({
                    "title": "Remove Traffic Lights?",
                    "explain": "Deletes project `tl`.",
                    "action": "Delete project",
                    "method": "DELETE",
                    "path": "/v1/projects/tl"
                }),
            )],
            "tool_use",
        ),
        (vec![Block::Text("Leaving it, then.")], "end_turn"),
    ];
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/messages"),
        json!({"message": "Actually, remove it."}),
    )
    .await;
    assert_eq!(kinds(&evs), ["item:question", "item:proposal", "done"]);
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/messages"),
        json!({"message": "Never mind, keep it."}),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "item:question",
            "item:proposal",
            "text",
            "text",
            "text_end",
            "done"
        ],
        "{evs:#?}"
    );
    assert_eq!(evs[1]["item"]["status"], "declined");
    let r = results(&fake, 4);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["is_error"], true);
    assert!(
        json(&app, "/v1/projects")
            .await
            .to_string()
            .contains("Traffic Lights")
    );

    // A change the model may not propose: reads are for read_api; the assistant is off limits.
    let list = json(&app, "/v1/assistant/conversations?project=sl").await;
    assert_eq!(list["conversations"].as_array().unwrap().len(), 1);
    let (s, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/assistant/conversations/{id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let list = json(&app, "/v1/assistant/conversations").await;
    assert!(list["conversations"].as_array().unwrap().is_empty());
}

#[test]
fn labels_read_like_the_design() {
    let a = |v: Value| v.as_object().unwrap().clone();
    assert_eq!(
        assistant::label(
            "search_logs",
            &a(json!({"query": "timeout", "minutes": 360}))
        ),
        "Searched the logs for “timeout”, last 6 hours"
    );
    assert_eq!(
        assistant::label("get_project", &a(json!({"project": "sl"}))),
        "Looked at project sl"
    );
    assert_eq!(
        assistant::label(
            "list_devices",
            &a(json!({"project": "sl", "search": "clifton"}))
        ),
        "Searched sl's devices for “clifton”"
    );
    assert_eq!(
        assistant::label("read_api", &a(json!({"path": "/v1/projects/sl/devices"}))),
        "Looked at /projects/sl/devices"
    );
}

/// A customer owning `projects` in team `org`, signed in to the console.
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

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_ask_about_their_own_projects(db: PgPool) {
    let fake = Arc::new(Fake::default());
    let url = serve(
        Router::new()
            .route("/v1/messages", post(messages))
            .with_state(fake.clone()),
    )
    .await;
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let v1 = floor_core::http::router(CoreState {
        db: db.clone(),
        secrets,
    })
    .layer(axum::middleware::from_fn_with_state(
        identity.clone(),
        require_operator,
    ));
    let api = Router::new().nest("/v1", v1);
    let app = assistant::router(
        identity,
        api.clone(),
        AssistantConfig {
            anthropic: Endpoint {
                api_key: Some("sk-ant-platform".into()),
                base_url: url,
            },
            openai: Endpoint {
                api_key: None,
                base_url: "https://api.openai.com/v1".into(),
            },
            model: "claude-opus-5-5".into(),
            fallbacks: true,
            max_tokens: 16_000,
        },
    )
    .merge(api);
    for (slug, name) in [("sl", "Street Lights"), ("wt", "Water Tanks")] {
        let (s, _) = call(
            &app,
            Method::POST,
            "/v1/projects",
            Some(json!({"slug": slug, "name": name, "hostnames": []})),
        )
        .await;
        assert!(s.is_success());
    }
    let kim = customer(&db, "water", &["wt"]).await;
    let (status, _) = call_as(&app, Method::GET, "/v1/assistant", &kim, None).await;
    assert_eq!(status, StatusCode::OK);

    // She asks; the model looks at her project and at another team's, which isn't there for her.
    *fake.script.lock().unwrap() = vec![
        (
            vec![
                Block::Tool("toolu_1", "get_project", json!({"project": "wt"})),
                Block::Tool("toolu_2", "get_project", json!({"project": "sl"})),
            ],
            "tool_use",
        ),
        (vec![Block::Text("You have one project, `wt`.")], "end_turn"),
    ];
    let (status, bytes) = call_as(
        &app,
        Method::POST,
        "/v1/assistant/conversations",
        &kim,
        Some(json!({
            "project": "wt",
            "page": {"path": "/p/wt", "title": "Home"},
            "message": "What projects do I have?"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let (system, tools) = {
        let seen = fake.seen.lock().unwrap();
        let first = &seen[0].1;
        let tools: Vec<String> = first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        (first["system"].to_string(), tools)
    };
    assert!(system.contains("customer"), "{system}");
    assert!(tools.contains(&"project_alerts".to_owned()), "{tools:?}");
    assert!(!tools.contains(&"audit_log".to_owned()), "{tools:?}");
    let r = results(&fake, 1);
    assert_eq!(r.len(), 2);
    assert!(
        result_text(&r[0]).contains("Water Tanks"),
        "{}",
        result_text(&r[0])
    );
    assert!(
        !result_text(&r[1]).contains("Street Lights"),
        "{}",
        result_text(&r[1])
    );

    // Her conversations are hers: super admins' list doesn't have them, and hers does.
    let (_, mine) = call_as(&app, Method::GET, "/v1/assistant/conversations", &kim, None).await;
    let mine: Value = serde_json::from_slice(&mine).unwrap();
    assert_eq!(
        mine["conversations"].as_array().map(Vec::len),
        Some(1),
        "{mine}"
    );

    // A day's questions count wherever they're asked: also in a conversation she goes on with.
    // Deleting conversations doesn't give any back.
    let id = mine["conversations"][0]["id"].as_str().unwrap().to_owned();
    let asked: i32 = sqlx::query_scalar("SELECT asked FROM assistant.questions")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(asked, 1);
    sqlx::query("UPDATE assistant.questions SET asked = 100")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO assistant.conversations (id, user_id, title)
         SELECT gen_random_uuid(), user_id, 'Another' FROM assistant.conversations WHERE id = $1::uuid",
    )
    .bind(&id)
    .execute(&db)
    .await
    .unwrap();
    let other: String =
        sqlx::query_scalar("SELECT id::text FROM assistant.conversations WHERE title = 'Another'")
            .fetch_one(&db)
            .await
            .unwrap();
    let (status, _) = call_as(
        &app,
        Method::DELETE,
        &format!("/v1/assistant/conversations/{other}"),
        &kim,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let before = fake.seen.lock().unwrap().len();
    let more = json!({ "message": "And another?", "page": {"path": "/p/wt", "title": "Home"} });
    for uri in [
        "/v1/assistant/conversations".to_owned(),
        format!("/v1/assistant/conversations/{id}/messages"),
    ] {
        let (status, bytes) = call_as(&app, Method::POST, &uri, &kim, Some(more.clone())).await;
        assert_eq!(
            status,
            StatusCode::TOO_MANY_REQUESTS,
            "{uri}: {}",
            String::from_utf8_lossy(&bytes)
        );
    }
    assert_eq!(fake.seen.lock().unwrap().len(), before);
}

/// What the fake OpenAI-compatible endpoint saw: the path and headers, and the body.
#[derive(Default)]
struct FakeChat {
    seen: Mutex<Vec<(String, HeaderMap, Value)>>,
    /// The replies, in order, as Chat Completions chunks.
    script: Mutex<Vec<Vec<Value>>>,
}

fn chunk(delta: Value, finish: Option<&str>) -> Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 0, "model": "gpt-5",
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]
    })
}

fn usage() -> Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 0, "model": "gpt-5",
        "choices": [], "usage": {"prompt_tokens": 50, "completion_tokens": 7, "total_tokens": 57}
    })
}

async fn chat(
    State(f): State<Arc<FakeChat>>,
    uri: axum::http::Uri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let v: Value = serde_json::from_slice(&body).unwrap();
    f.seen.lock().unwrap().push((uri.path().to_owned(), h, v));
    let chunks = {
        let mut s = f.script.lock().unwrap();
        assert!(
            !s.is_empty(),
            "the model was asked more often than scripted"
        );
        s.remove(0)
    };
    let mut out: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    out += "data: [DONE]\n\n";
    ([(header::CONTENT_TYPE, "text/event-stream")], out).into_response()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_openai_compatible_model_reads_with_tools_and_streams(db: PgPool) {
    let fake = Arc::new(FakeChat::default());
    let url = serve(
        Router::new()
            .route("/v1/chat/completions", post(chat))
            .with_state(fake.clone()),
    )
    .await;
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let v1 = floor_core::http::router(CoreState {
        db: db.clone(),
        secrets,
    })
    .layer(axum::middleware::from_fn_with_state(
        identity.clone(),
        require_operator,
    ));
    let api = Router::new().nest("/v1", v1);
    let app = assistant::router(
        identity,
        api.clone(),
        AssistantConfig {
            // No Anthropic key: the model's name sends it to the OpenAI-compatible endpoint.
            anthropic: Endpoint {
                api_key: None,
                base_url: "https://api.anthropic.com".into(),
            },
            openai: Endpoint {
                api_key: Some("sk-openai-platform".into()),
                base_url: format!("{url}/v1"),
            },
            model: "openai/gpt-5".into(),
            fallbacks: true,
            max_tokens: 16_000,
        },
    )
    .merge(api);
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/projects",
        Some(json!({"slug": "sl", "name": "Street Lights", "hostnames": []})),
    )
    .await;
    assert!(s.is_success());

    let status = json(&app, "/v1/assistant").await;
    assert_eq!(status["enabled"], true, "{status}");
    assert_eq!(status["provider"], "openai");
    assert_eq!(status["model"], "openai/gpt-5");
    assert!(status.get("reason").is_none());

    // A tool call streamed in pieces, then the answer streamed in two.
    *fake.script.lock().unwrap() = vec![
        vec![
            chunk(
                json!({"role": "assistant", "content": null, "tool_calls": [{
                    "index": 0, "id": "call_1", "type": "function",
                    "function": {"name": "list_projects", "arguments": ""}
                }]}),
                None,
            ),
            chunk(
                json!({"tool_calls": [{"index": 0, "function": {"arguments": "{}"}}]}),
                None,
            ),
            chunk(json!({}), Some("tool_calls")),
            usage(),
        ],
        vec![
            chunk(
                json!({"role": "assistant", "content": "There is one "}),
                None,
            ),
            chunk(json!({"content": "project, `sl`."}), None),
            chunk(json!({}), Some("stop")),
            usage(),
        ],
    ];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({"project": "sl", "message": "Which projects are there?"}),
    )
    .await;
    let k = kinds(&evs);
    assert_eq!(
        k.first().map(String::as_str),
        Some("conversation"),
        "{evs:#?}"
    );
    assert_eq!(k.last().map(String::as_str), Some("done"), "{evs:#?}");
    assert!(k.contains(&"item:looked".to_owned()), "{evs:#?}");
    assert!(k.contains(&"text_end".to_owned()), "{evs:#?}");
    assert!(!k.contains(&"error".to_owned()), "{evs:#?}");
    let streamed: String = evs
        .iter()
        .filter(|e| e["type"] == "text")
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(streamed, "There is one project, `sl`.");

    let id = evs[0]["id"].as_str().unwrap().to_owned();
    let conv = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    let items = conv["items"].as_array().unwrap();
    assert_eq!(items.last().unwrap()["kind"], "answer", "{conv:#}");
    assert_eq!(items.last().unwrap()["text"], "There is one project, `sl`.");

    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    let (path, h, first) = &seen[0];
    assert_eq!(path, "/v1/chat/completions");
    assert_eq!(h["authorization"], "Bearer sk-openai-platform");
    assert_eq!(first["model"], "gpt-5");
    assert_eq!(first["stream"], true);
    assert!(first.to_string().contains("propose_change"), "{first}");
    // Anthropic's extras stay with Anthropic.
    assert!(first.get("reasoning_effort").is_none(), "{first}");
    assert!(first.get("fallbacks").is_none(), "{first}");
    // The second request carries the call and Floor's answer to it.
    let msgs = seen[1].2["messages"].as_array().unwrap();
    let tool = msgs
        .iter()
        .find(|m| m["role"] == "tool")
        .unwrap_or_else(|| panic!("{msgs:#?}"));
    assert_eq!(tool["tool_call_id"], "call_1");
    assert!(
        tool["content"].to_string().contains("Street Lights"),
        "{tool}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn without_the_models_key_the_assistant_says_which_to_set(db: PgPool) {
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(db, AdminToken::new(ADMIN), secrets, "http://floor.test");
    let app = assistant::router(
        identity,
        Router::new(),
        AssistantConfig {
            anthropic: Endpoint {
                api_key: Some("sk-ant-unused".into()),
                base_url: "https://api.anthropic.com".into(),
            },
            openai: Endpoint {
                api_key: None,
                base_url: "https://api.groq.com/openai/v1".into(),
            },
            model: "openai/llama-3.3-70b".into(),
            fallbacks: true,
            max_tokens: 16_000,
        },
    );
    let status = json(&app, "/v1/assistant").await;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["provider"], "openai");
    let reason = status["reason"].as_str().unwrap();
    assert!(reason.contains("FLOORD_AI__OPENAI_API_KEY"), "{reason}");
    assert!(
        reason.contains("https://api.groq.com/openai/v1"),
        "{reason}"
    );
    assert!(!reason.contains("sk-ant-unused"), "{reason}");

    let (s, body) = call(
        &app,
        Method::POST,
        "/v1/assistant/conversations",
        Some(json!({"message": "hi"})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert!(String::from_utf8_lossy(&body).contains("FLOORD_AI__OPENAI_API_KEY"));
}

/// The assistant over Floor's API and a fake Anthropic endpoint, with the project `sl`.
async fn assistant_app(db: &PgPool) -> (Router, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    let url = serve(
        Router::new()
            .route("/v1/messages", post(messages))
            .with_state(fake.clone()),
    )
    .await;
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let v1 = floor_core::http::router(CoreState {
        db: db.clone(),
        secrets,
    })
    .layer(axum::middleware::from_fn_with_state(
        identity.clone(),
        require_operator,
    ));
    let api = Router::new().nest("/v1", v1);
    let app = assistant::router(
        identity,
        api.clone(),
        AssistantConfig {
            anthropic: Endpoint {
                api_key: Some("sk-ant-platform".into()),
                base_url: url,
            },
            openai: Endpoint {
                api_key: None,
                base_url: "https://api.openai.com/v1".into(),
            },
            model: "claude-opus-5-5".into(),
            fallbacks: true,
            max_tokens: 16_000,
        },
    )
    .merge(api);
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/projects",
        Some(json!({"slug": "sl", "name": "Street Lights", "hostnames": []})),
    )
    .await;
    assert!(s.is_success());
    (app, fake)
}

/// The names of the tools in request `n`, in the order the model got them.
fn tool_names(fake: &Fake, n: usize) -> Vec<String> {
    fake.seen.lock().unwrap()[n].1["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

fn system_of(fake: &Fake, n: usize) -> String {
    fake.seen.lock().unwrap()[n].1["system"].to_string()
}

fn act_tool() -> Value {
    json!({
        "name": "act",
        "description": "Fill and press controls by their label.",
        "input_schema": {
            "type": "object",
            "properties": {"steps": {"type": "array"}},
            "required": ["steps"]
        }
    })
}

fn navigate_tool() -> Value {
    json!({
        "name": "navigate",
        "description": "Go to a console page.",
        "input_schema": {"type": "object", "properties": {"to": {"type": "string"}}}
    })
}

fn ask_tool() -> Value {
    json!({
        "name": "ask_questions",
        "description": "Ask the operator to choose.",
        "input_schema": {"type": "object", "properties": {"questions": {"type": "array"}}}
    })
}

fn rename() -> Value {
    json!({"steps": [
        {"ref": "Project name", "action": "setValue", "args": ["Atlas"]},
        {"ref": "Save", "action": "press"}
    ]})
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_ui_call_runs_in_the_browser_and_the_turn_goes_on(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    *fake.script.lock().unwrap() = vec![(
        vec![
            Block::Text("Renaming it. "),
            Block::Tool("toolu_1", "act", rename()),
        ],
        "tool_use",
    )];
    let mut shell = act_tool();
    shell["name"] = json!("shell");
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({
            "project": "sl",
            "message": "Rename this project to Atlas.",
            "ui_tools": [navigate_tool(), shell, act_tool()]
        }),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "conversation",
            "item:question",
            "text",
            "text",
            "text_end",
            "item:action",
            "done"
        ],
        "{evs:#?}"
    );
    let id = evs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        evs[5]["item"],
        json!({
            "kind": "action",
            "id": "toolu_1",
            "tool": "act",
            "label": "Set “Project name” to “Atlas” and 1 more",
            "input": rename(),
            "status": "pending"
        })
    );
    assert_eq!(evs[6]["waiting"], true);

    // The page tools follow the built-in ones; the one that isn't allowed is dropped.
    let names = tool_names(&fake, 0);
    assert_eq!(names[0], "search_docs");
    assert_eq!(
        names[names.len() - 3..],
        ["propose_change", "act", "navigate"]
    );
    assert!(!names.contains(&"shell".to_owned()), "{names:?}");
    {
        let seen = fake.seen.lock().unwrap();
        let act = seen[0].1["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "act")
            .unwrap();
        assert_eq!(act["input_schema"], act_tool()["input_schema"]);
        assert_eq!(act["description"], act_tool()["description"]);
    }
    assert!(system_of(&fake, 0).contains("page tools"));

    // Reloading shows the call, still pending, with what the browser needs to run it.
    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    let shown: Vec<&str> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["question", "answer", "action"]);
    assert_eq!(c["items"][2]["status"], "pending");
    assert_eq!(c["items"][2]["input"], rename());

    // The browser ran it and reports.
    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("It's called Atlas now.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_1"),
        json!({"ok": true, "result": "Saved the project."}),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        ["item:action", "text", "text", "text_end", "done"],
        "{evs:#?}"
    );
    assert_eq!(evs[0]["item"]["id"], "toolu_1");
    assert_eq!(evs[0]["item"]["status"], "done");
    assert_eq!(evs[0]["item"]["result"], "Saved the project.");
    assert_eq!(evs[4]["waiting"], false);
    let r = results(&fake, 1);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["tool_use_id"], "toolu_1");
    assert!(
        r[0]["is_error"].is_null() || r[0]["is_error"] == false,
        "{r:?}"
    );
    assert_eq!(result_text(&r[0]), "Saved the project.");
    // The continuation still has the page tools.
    assert_eq!(tool_names(&fake, 1), names);
    assert!(system_of(&fake, 1).contains("page tools"));

    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    let shown: Vec<&str> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["question", "answer", "action", "answer"]);
    assert_eq!(c["items"][2]["status"], "done");
    assert_eq!(c["items"][2]["result"], "Saved the project.");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_read_waits_with_the_ui_call_and_both_results_arrive_together(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    *fake.script.lock().unwrap() = vec![(
        vec![
            Block::Tool("toolu_1", "list_projects", json!({})),
            Block::Tool("toolu_2", "act", rename()),
        ],
        "tool_use",
    )];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({
            "project": "sl",
            "message": "Rename this project.",
            "ui_tools": [act_tool()]
        }),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "conversation",
            "item:question",
            "item:looked",
            "item:action",
            "done"
        ],
        "{evs:#?}"
    );
    assert_eq!(evs[4]["waiting"], true);
    // The read ran, but the model hasn't heard of it yet.
    assert_eq!(fake.seen.lock().unwrap().len(), 1);
    let id = evs[0]["id"].as_str().unwrap().to_owned();

    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Done.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_2"),
        json!({"ok": true, "result": {"saved": true, "name": "Atlas"}}),
    )
    .await;
    assert_eq!(evs.last().unwrap()["waiting"], false, "{evs:#?}");
    let r = results(&fake, 1);
    let ids: Vec<&str> = r
        .iter()
        .map(|r| r["tool_use_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["toolu_1", "toolu_2"]);
    assert!(result_text(&r[0]).contains("Street Lights"));
    // An object result reaches the model as compact JSON.
    assert_eq!(result_text(&r[1]), r#"{"name":"Atlas","saved":true}"#);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn questions_for_the_operator_round_trip_like_any_page_call(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    let questions = json!({"questions": [
        {"question": "Which project?", "options": [{"label": "sl"}, {"label": "tl"}]},
        {"question": "Which window?", "options": [{"label": "1h"}, {"label": "24h"}]}
    ]});
    *fake.script.lock().unwrap() = vec![(
        vec![
            Block::Tool("toolu_1", "read_api", json!({"path": "/v1/projects/nope"})),
            Block::Tool("toolu_2", "ask_questions", questions.clone()),
        ],
        "tool_use",
    )];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({
            "message": "Check the logs.",
            "ui_tools": [act_tool(), ask_tool()]
        }),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "conversation",
            "item:question",
            "item:looked",
            "item:action",
            "done"
        ],
        "{evs:#?}"
    );
    let id = evs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(evs[2]["item"]["id"], "toolu_1");
    assert_eq!(evs[2]["item"]["tool"], "read_api");
    assert_eq!(
        evs[2]["item"]["input"],
        json!({"path": "/v1/projects/nope"})
    );
    assert_eq!(evs[2]["item"]["ok"], false);
    assert!(!evs[2]["item"]["result"].as_str().unwrap().is_empty());
    assert_eq!(
        evs[3]["item"],
        json!({
            "kind": "action",
            "id": "toolu_2",
            "tool": "ask_questions",
            "label": "Asked you 2 questions",
            "input": questions,
            "status": "pending"
        })
    );
    assert_eq!(evs[4]["waiting"], true);
    let names = tool_names(&fake, 0);
    assert_eq!(names[names.len() - 2..], ["act", "ask_questions"]);
    assert!(system_of(&fake, 0).contains("ask_questions asks the operator"));

    // The read's outcome is already there on reload, from the results that are held back.
    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    assert_eq!(c["items"][1]["kind"], "looked");
    assert_eq!(c["items"][1]["ok"], false);
    assert!(!c["items"][1]["result"].as_str().unwrap().is_empty());
    assert_eq!(c["items"][2]["status"], "pending");
    assert_eq!(c["items"][2]["input"], questions);

    let answers = json!({"answers": [{"question": "Which project?", "answer": "sl"}]});
    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Looking at `sl`.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_2"),
        json!({"ok": true, "result": answers}),
    )
    .await;
    assert_eq!(evs[0]["item"]["status"], "done", "{evs:#?}");
    assert_eq!(evs.last().unwrap()["waiting"], false);
    let r = results(&fake, 1);
    let ids: Vec<&str> = r
        .iter()
        .map(|r| r["tool_use_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["toolu_1", "toolu_2"]);
    assert_eq!(r[0]["is_error"], true);
    assert!(result_text(&r[1]).contains("\"answer\":\"sl\""));
    assert!(tool_names(&fake, 1).contains(&"ask_questions".to_owned()));

    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    assert_eq!(c["items"][1]["ok"], false);
    assert_eq!(c["items"][2]["status"], "done");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_failed_or_stopped_ui_call_is_an_error_the_model_reads(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    *fake.script.lock().unwrap() = vec![(
        vec![
            Block::Tool("toolu_1", "act", rename()),
            Block::Tool("toolu_2", "navigate", json!({"to": "Devices"})),
        ],
        "tool_use",
    )];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({"message": "Go on.", "ui_tools": [act_tool(), navigate_tool()]}),
    )
    .await;
    assert_eq!(evs[3]["item"]["label"], "Going to Devices");
    let id = evs[0]["id"].as_str().unwrap().to_owned();

    // One call answered, one still to go: the turn waits for the browser.
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_1"),
        json!({"ok": false, "result": "No control named “Project name”."}),
    )
    .await;
    assert_eq!(kinds(&evs), ["item:action", "done"], "{evs:#?}");
    assert_eq!(evs[0]["item"]["status"], "failed");
    assert_eq!(evs[1]["waiting"], true);
    assert_eq!(fake.seen.lock().unwrap().len(), 1);

    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Understood.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_2"),
        json!({"ok": false, "cancelled": true}),
    )
    .await;
    assert_eq!(evs[0]["item"]["status"], "cancelled", "{evs:#?}");
    assert_eq!(evs.last().unwrap()["waiting"], false);
    let r = results(&fake, 1);
    assert_eq!(r.len(), 2);
    assert_eq!(r[0]["is_error"], true);
    assert_eq!(result_text(&r[0]), "No control named “Project name”.");
    assert_eq!(r[1]["is_error"], true);
    assert_eq!(
        result_text(&r[1]),
        "The operator stopped this before it ran."
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn asking_something_else_cancels_a_pending_ui_call(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    *fake.script.lock().unwrap() =
        vec![(vec![Block::Tool("toolu_1", "act", rename())], "tool_use")];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({"message": "Rename it.", "ui_tools": [act_tool(), navigate_tool()]}),
    )
    .await;
    let id = evs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(evs.last().unwrap()["waiting"], true);

    // No `ui_tools` in the question: the conversation keeps its page tools.
    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Sure.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/messages"),
        json!({"message": "Never mind. What can you do?"}),
    )
    .await;
    assert_eq!(
        kinds(&evs),
        [
            "item:question",
            "item:action",
            "text",
            "text",
            "text_end",
            "done"
        ],
        "{evs:#?}"
    );
    assert_eq!(evs[1]["item"]["id"], "toolu_1");
    assert_eq!(evs[1]["item"]["status"], "cancelled");
    assert_eq!(
        evs[1]["item"]["result"],
        "The operator asked something else instead; it was not run."
    );
    assert_eq!(evs[5]["waiting"], false);
    let r = results(&fake, 1);
    // The model's last message holds the call's result, then the new question.
    let last = fake.seen.lock().unwrap()[1].1["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["content"].as_array().unwrap().len(), 3, "{last}");
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["tool_use_id"], "toolu_1");
    assert_eq!(r[0]["is_error"], true);
    assert_eq!(
        result_text(&r[0]),
        "The operator asked something else instead; it was not run."
    );
    assert!(tool_names(&fake, 1).contains(&"act".to_owned()));

    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    assert_eq!(c["items"][1]["kind"], "action");
    assert_eq!(c["items"][1]["status"], "cancelled");

    // A cancelled call can't be answered any more.
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_1"),
        Some(json!({"ok": true, "result": "late"})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // An empty list takes the page tools away.
    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("Only reads, then.")], "end_turn"));
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/messages"),
        json!({"message": "And now?", "ui_tools": []}),
    )
    .await;
    assert_eq!(evs.last().unwrap()["type"], "done");
    let names = tool_names(&fake, 2);
    assert!(!names.contains(&"act".to_owned()), "{names:?}");
    assert_eq!(names.last().unwrap(), "propose_change");
    assert!(!system_of(&fake, 2).contains("page tools"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_ui_call_is_answered_once_and_only_by_its_owner(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    let kim = customer(&db, "water", &[]).await;
    *fake.script.lock().unwrap() = vec![(
        vec![Block::Tool("toolu_1", "snapshot", json!({}))],
        "tool_use",
    )];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({
            "message": "What's on the page?",
            "ui_tools": [{
                "name": "snapshot",
                "description": "List the controls.",
                "input_schema": {"type": "object"}
            }]
        }),
    )
    .await;
    assert_eq!(evs[2]["item"]["label"], "Looked at the page");
    let id = evs[0]["id"].as_str().unwrap().to_owned();
    let uri = format!("/v1/assistant/conversations/{id}/ui-calls/toolu_1");
    let body = || Some(json!({"ok": true, "result": "A form with a Save button."}));

    // The admin's conversation is nobody else's.
    let (s, _) = call_as(&app, Method::POST, &uri, &kim, body()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A call the conversation doesn't have.
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/v1/assistant/conversations/{id}/ui-calls/toolu_9"),
        body(),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    assert_eq!(c["items"][1]["status"], "pending");

    fake.script
        .lock()
        .unwrap()
        .push((vec![Block::Text("A form.")], "end_turn"));
    let evs = events(&app, &uri, body().unwrap()).await;
    assert_eq!(evs[0]["item"]["status"], "done");

    let (s, bytes) = call(&app, Method::POST, &uri, body()).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(
        String::from_utf8_lossy(&bytes).contains("already done"),
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    // The second answer changed nothing and didn't ask the model again.
    assert_eq!(fake.seen.lock().unwrap().len(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_page_tool_the_conversation_never_registered_is_an_unknown_tool(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    *fake.script.lock().unwrap() = vec![
        (vec![Block::Tool("toolu_1", "act", rename())], "tool_use"),
        (vec![Block::Text("I can't do that here.")], "end_turn"),
    ];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({"message": "Rename this project."}),
    )
    .await;
    let k = kinds(&evs);
    assert!(!k.contains(&"item:action".to_owned()), "{evs:#?}");
    assert_eq!(k.last().unwrap(), "done");
    assert_eq!(evs.last().unwrap()["waiting"], false);
    let names = tool_names(&fake, 0);
    assert!(!names.contains(&"act".to_owned()), "{names:?}");
    assert!(!system_of(&fake, 0).contains("page tools"));
    let r = results(&fake, 1);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["is_error"], true);
    assert!(result_text(&r[0]).contains("no tool"), "{r:?}");
    let id = evs[0]["id"].as_str().unwrap();
    let c = json(&app, &format!("/v1/assistant/conversations/{id}")).await;
    assert!(
        c["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "action")
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn page_tools_are_checked_when_the_console_sends_them(db: PgPool) {
    let (app, fake) = assistant_app(&db).await;
    let oversize = json!({
        "name": "act",
        "description": "Too much.",
        "input_schema": {"type": "object", "description": "x".repeat(9_000)}
    });
    let (s, bytes) = call(
        &app,
        Method::POST,
        "/v1/assistant/conversations",
        Some(json!({"message": "hi", "ui_tools": [oversize.clone()]})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert!(String::from_utf8_lossy(&bytes).contains("8000"));
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/assistant/conversations",
        Some(json!({"message": "hi", "ui_tools": [{
            "name": "act", "description": "x", "input_schema": "{}"
        }]})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // Nothing was started, and the model wasn't asked.
    let list = json(&app, "/v1/assistant/conversations").await;
    assert!(list["conversations"].as_array().unwrap().is_empty());
    assert!(fake.seen.lock().unwrap().is_empty());

    // Names that aren't page tools are dropped, however big their schemas: with none left,
    // the model gets the built-in tools alone.
    let mut other = oversize.clone();
    other["name"] = json!("shell");
    *fake.script.lock().unwrap() = vec![
        (vec![Block::Text("Hello.")], "end_turn"),
        (vec![Block::Text("Again.")], "end_turn"),
    ];
    let evs = events(
        &app,
        "/v1/assistant/conversations",
        json!({"message": "hi", "ui_tools": [other]}),
    )
    .await;
    assert_eq!(evs.last().unwrap()["type"], "done", "{evs:#?}");
    let names = tool_names(&fake, 0);
    assert_eq!(names.last().unwrap(), "propose_change", "{names:?}");
    assert!(!system_of(&fake, 0).contains("page tools"));
    let id = evs[0]["id"].as_str().unwrap().to_owned();

    // A question with a bad list is refused, and the conversation keeps what it had.
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/v1/assistant/conversations/{id}/messages"),
        Some(json!({"message": "hi again", "ui_tools": [oversize]})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fake.seen.lock().unwrap().len(), 1);
    let evs = events(
        &app,
        &format!("/v1/assistant/conversations/{id}/messages"),
        json!({"message": "hi again", "ui_tools": [navigate_tool()]}),
    )
    .await;
    assert_eq!(evs.last().unwrap()["type"], "done", "{evs:#?}");
    assert_eq!(tool_names(&fake, 1).last().unwrap(), "navigate");
}
