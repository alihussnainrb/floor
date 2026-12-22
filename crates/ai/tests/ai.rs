//! The AI gateway against a real Postgres (`DATABASE_URL`) and fake providers: an Anthropic
//! Messages endpoint, an OpenAI-compatible one and the OCR worker, each recording what Floor sent.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::post;
use floor::api::CreateProject;
use floor_ai::{AiConfig, AiState, Provider};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<(HeaderMap, Value)>>,
    /// The next answers' statuses (then 200).
    statuses: Mutex<Vec<u16>>,
}

fn next_status(f: &Fake) -> StatusCode {
    let mut s = f.statuses.lock().unwrap();
    StatusCode::from_u16(if s.is_empty() { 200 } else { s.remove(0) }).unwrap()
}

async fn messages(
    State(f): State<Arc<Fake>>,
    h: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    let v: Value = serde_json::from_slice(&body).unwrap();
    f.seen.lock().unwrap().push((h, v.clone()));
    let status = next_status(&f);
    if !status.is_success() {
        return (
            status,
            axum::Json(
                json!({"type": "error", "error": {"type": "rate_limit_error", "message": "slow down"}}),
            ),
        );
    }
    (
        status,
        axum::Json(json!({
            "id": "msg_01", "type": "message", "role": "assistant", "model": v["model"],
            "content": [
                {"type": "thinking", "thinking": "", "signature": "sig"},
                {"type": "text", "text": "SL-GW-0142 is offline since 21:40."}
            ],
            "stop_reason": "end_turn", "stop_sequence": null,
            "usage": {"input_tokens": 42, "output_tokens": 11}
        })),
    )
}

async fn chat_completions(
    State(f): State<Arc<Fake>>,
    h: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    let v: Value = serde_json::from_slice(&body).unwrap();
    f.seen.lock().unwrap().push((h, v.clone()));
    (
        StatusCode::OK,
        axum::Json(json!({
            "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": v["model"],
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "Salaam"}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 7, "completion_tokens": 2, "total_tokens": 9}
        })),
    )
}

async fn ocr(
    State(f): State<Arc<Fake>>,
    h: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    f.seen
        .lock()
        .unwrap()
        .push((h, json!({ "bytes": body.len() })));
    (
        StatusCode::OK,
        axum::Json(json!({
            "width": 420, "height": 130, "ms": 12, "text": "LEB 1234",
            "lines": [{"text": "LEB", "confidence": 0.99, "box": [41, 39, 174, 89]},
                      {"text": "1234", "confidence": 1.0, "box": [162, 39, 330, 89]}]
        })),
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
    uri: &str,
    body: Body,
    ct: &str,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", ct)
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(body)
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn chat(app: &Router, body: Value) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        "/v1/projects/sl/ai/chat",
        Body::from(body.to_string()),
        "application/json",
    )
    .await
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn chat_ocr_limits_and_usage(db: PgPool) {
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
    let anthropic = Arc::new(Fake::default());
    let openai = Arc::new(Fake::default());
    let worker = Arc::new(Fake::default());
    let a_url = serve(
        Router::new()
            .route("/v1/messages", post(messages))
            .with_state(anthropic.clone()),
    )
    .await;
    let o_url = serve(
        Router::new()
            .route("/v1/chat/completions", post(chat_completions))
            .with_state(openai.clone()),
    )
    .await;
    let w_url = serve(
        Router::new()
            .route("/ocr", post(ocr))
            .with_state(worker.clone()),
    )
    .await;

    let secrets = SecretBox::from_base64(KEY).unwrap();
    let config = AiConfig {
        anthropic: Provider {
            api_key: Some("sk-ant-platform".into()),
            base_url: a_url,
        },
        openai: Provider {
            api_key: None,
            base_url: format!("{o_url}/v1"),
        },
        ocr_url: Some(w_url),
        ocr_token: Some("worker-secret".into()),
        ..AiConfig::default()
    };
    let ai = AiState::new(db.clone(), secrets.clone(), config).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let project = floor_ai::http::project_router(ai.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = Router::new()
        .nest("/admin", floor_ai::http::admin_router(ai.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project);
    let app = Router::new().nest("/v1", v1);

    // Claude, the default model, with floord's key, effort, and refusal fallbacks.
    let (status, r) = chat(
        &app,
        json!({
            "system": "You explain street-light faults in one sentence.",
            "messages": [{"role": "user", "content": "Why is SL-GW-0142 red?"}],
            "effort": "low", "max_tokens": 300
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["text"], "SL-GW-0142 is offline since 21:40.");
    assert_eq!(r["model"], "claude-opus-5-5");
    assert_eq!(r["provider"], "anthropic");
    assert_eq!(r["usage"]["input_tokens"], 42);
    assert_eq!(r["usage"]["output_tokens"], 11);
    {
        let seen = anthropic.seen.lock().unwrap();
        let (h, body) = &seen[0];
        assert_eq!(h["x-api-key"], "sk-ant-platform");
        assert!(h["anthropic-version"].to_str().unwrap().len() >= 10);
        assert!(
            h.get_all("anthropic-beta").iter().any(|v| v
                .to_str()
                .unwrap()
                .contains("server-side-fallback-2026-07-01")),
            "{h:?}"
        );
        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["max_tokens"], 300);
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["output_config"]["effort"], "low");
        assert!(
            body.get("temperature").is_none(),
            "no sampling parameters: {body}"
        );
        let system = body["system"].to_string();
        assert!(system.contains("street-light faults"), "{system}");
        assert_eq!(body["messages"][0]["role"], "user");
    }

    // A project's own key wins; a multi-turn conversation keeps its order.
    floor_core::secrets::put(
        &db,
        &secrets,
        "sl",
        "ANTHROPIC_API_KEY",
        "sk-ant-project",
        true,
    )
    .await
    .unwrap();
    let (status, _) = chat(
        &app,
        json!({
            "model": "claude-haiku-5-5",
            "messages": [
                {"role": "user", "content": "Hi"},
                {"role": "assistant", "content": "Hello"},
                {"role": "user", "content": "Status?"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    {
        let seen = anthropic.seen.lock().unwrap();
        let (h, body) = &seen[1];
        assert_eq!(h["x-api-key"], "sk-ant-project");
        assert!(body.get("fallbacks").is_none(), "Haiku takes no fallbacks");
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
    }

    // Provider errors become Floor's.
    anthropic.statuses.lock().unwrap().push(429);
    let (status, e) = chat(
        &app,
        json!({"messages": [{"role": "user", "content": "x"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("slow down"),
        "{e}"
    );
    for bad in ["gpt-9", "anthropic/", "openai/"] {
        let (status, _) = chat(
            &app,
            json!({"model": bad, "messages": [{"role": "user", "content": "x"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    // anthropic/<model>: the Anthropic API under that name (an Anthropic-compatible endpoint),
    // without Claude's fallbacks.
    let (status, r) = chat(
        &app,
        json!({"model": "anthropic/kimi-k2", "messages": [{"role": "user", "content": "x"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["provider"], "anthropic");
    {
        let seen = anthropic.seen.lock().unwrap();
        let (_, body) = seen.last().unwrap();
        assert_eq!(body["model"], "kimi-k2");
        assert!(body.get("fallbacks").is_none(), "{body}");
    }
    let (status, _) = chat(
        &app,
        json!({"messages": [{"role": "system", "content": "x"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // OpenAI-compatible needs a key: none yet, then the project's.
    let ask = json!({"model": "openai/llama-3.3-70b", "system": "Answer in Urdu.", "messages": [{"role": "user", "content": "Hello"}]});
    let (status, e) = chat(&app, ask.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("OPENAI_API_KEY")
    );
    floor_core::secrets::put(&db, &secrets, "sl", "OPENAI_API_KEY", "gsk-project", true)
        .await
        .unwrap();
    let (status, r) = chat(&app, ask).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["text"], "Salaam");
    assert_eq!(r["provider"], "openai");
    {
        let seen = openai.seen.lock().unwrap();
        let (h, body) = &seen[0];
        assert_eq!(h["authorization"], "Bearer gsk-project");
        assert_eq!(body["model"], "llama-3.3-70b");
        assert_eq!(body["messages"][0]["role"], "system");
    }

    // OCR goes to the worker with its token.
    let (status, o) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/ai/ocr",
        Body::from(vec![0x89u8, b'P', b'N', b'G']),
        "image/png",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{o}");
    assert_eq!(o["text"], "LEB 1234");
    assert_eq!(o["lines"][1]["box"], json!([162, 39, 330, 89]));
    assert_eq!(
        worker.seen.lock().unwrap()[0].0["authorization"],
        "Bearer worker-secret"
    );

    // Usage, then limits.
    let (_, u) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/ai/usage",
        Body::empty(),
        "application/json",
    )
    .await;
    // Recorded: two Claude answers, the 429, the anthropic/kimi-k2 answer, the
    // OpenAI-compatible answer and the image. Requests refused before reaching a provider (bad
    // model, role, no key) aren't usage.
    assert_eq!(u["requests"], 6, "{u}");
    assert_eq!(u["failed"], 1, "{u}");
    assert_eq!(u["images"], 1);
    assert_eq!(u["month_tokens"], 42 + 11 + 42 + 11 + 42 + 11 + 7 + 2);
    let (status, l) = call(
        &app,
        Method::PUT,
        "/v1/admin/ai/limits/sl",
        Body::from(json!({"monthly_tokens": 100, "monthly_images": 1}).to_string()),
        "application/json",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{l}");
    let (status, e) = chat(
        &app,
        json!({"messages": [{"role": "user", "content": "x"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("token limit")
    );
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/ai/ocr",
        Body::from(vec![1u8]),
        "image/png",
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    let (_, ov) = call(
        &app,
        Method::GET,
        "/v1/admin/ai",
        Body::empty(),
        "application/json",
    )
    .await;
    assert_eq!(ov["providers"], json!(["anthropic"]));
    assert_eq!(ov["default_model"], "claude-opus-5-5");
    assert_eq!(ov["requests_24h"], 6);
}
