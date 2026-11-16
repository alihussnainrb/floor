//! Worker routes, mounted by floord under `/v1`. Project routes are open to the project's
//! service clients too, so CI can deploy.

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use floor::api::{PutWorker, Worker, WorkerDetail, WorkerInvocation, WorkerLog, WorkerVersion};
use floor_core::{Error, Result};
use floor_identity::Principal;
use http_body_util::Full;
use serde::Deserialize;
use uuid::Uuid;

use crate::{MAX_WASM_BYTES, RuntimeState, invoke, workers};

/// Bodies sent to `invoke`.
const MAX_INVOKE_BODY: usize = 1024 * 1024;

pub fn operator_router(state: RuntimeState) -> Router {
    Router::new().route("/workers", get(all)).with_state(state)
}

pub fn project_router(state: RuntimeState) -> Router {
    Router::new()
        .route("/projects/{slug}/workers", get(list))
        .route(
            "/projects/{slug}/workers/{name}",
            get(detail).put(put).delete(delete),
        )
        .route(
            "/projects/{slug}/workers/{name}/versions",
            post(deploy).layer(DefaultBodyLimit::max(MAX_WASM_BYTES)),
        )
        .route(
            "/projects/{slug}/workers/{name}/versions/{number}/activate",
            post(activate),
        )
        .route(
            "/projects/{slug}/workers/{name}/invocations",
            get(invocations),
        )
        .route("/projects/{slug}/workers/{name}/logs", get(logs))
        .route("/projects/{slug}/workers/{name}/invoke", any(invoke_root))
        .route("/projects/{slug}/workers/{name}/invoke/", any(invoke_root))
        .route(
            "/projects/{slug}/workers/{name}/invoke/{*path}",
            any(invoke_path),
        )
        .with_state(state)
}

async fn all(State(s): State<RuntimeState>) -> Result<Json<Vec<Worker>>> {
    Ok(Json(workers::list(&s, None).await?))
}

async fn list(
    State(s): State<RuntimeState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Worker>>> {
    Ok(Json(workers::list(&s, Some(&slug)).await?))
}

async fn detail(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<WorkerDetail>> {
    Ok(Json(workers::get(&s, &slug, &name).await?))
}

async fn put(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
    Json(input): Json<PutWorker>,
) -> Result<Json<Worker>> {
    Ok(Json(workers::put(&s, &slug, &name, input).await?))
}

async fn delete(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    workers::delete(&s, &slug, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct DeployParams {
    #[serde(default)]
    message: String,
    /// Default true; false stores the version without switching to it.
    activate: Option<bool>,
}

/// `POST …/versions` with the component as the body (`application/wasm`).
async fn deploy(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
    Query(p): Query<DeployParams>,
    Extension(who): Extension<Principal>,
    body: Bytes,
) -> Result<(StatusCode, Json<WorkerVersion>)> {
    let v = workers::deploy(
        &s,
        &slug,
        &name,
        body.to_vec(),
        &p.message,
        &who.actor(),
        p.activate.unwrap_or(true),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn activate(
    State(s): State<RuntimeState>,
    Path((slug, name, number)): Path<(String, String, i32)>,
) -> Result<Json<Worker>> {
    Ok(Json(workers::activate(&s, &slug, &name, number).await?))
}

#[derive(Debug, Deserialize)]
struct InvocationParams {
    /// `ok`, `error`, `timeout`, `memory`, `busy`, or `failed` for anything but ok.
    outcome: Option<String>,
    limit: Option<i64>,
}

async fn invocations(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
    Query(p): Query<InvocationParams>,
) -> Result<Json<Vec<WorkerInvocation>>> {
    Ok(Json(
        workers::invocations(
            &s,
            &slug,
            &name,
            p.outcome.as_deref(),
            p.limit.unwrap_or(50),
        )
        .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct LogParams {
    invocation: Option<Uuid>,
    limit: Option<i64>,
}

async fn logs(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
    Query(p): Query<LogParams>,
) -> Result<Json<Vec<WorkerLog>>> {
    Ok(Json(
        workers::logs(&s, &slug, &name, p.invocation, p.limit.unwrap_or(200)).await?,
    ))
}

async fn invoke_root(
    State(s): State<RuntimeState>,
    Path((slug, name)): Path<(String, String)>,
    req: Request,
) -> Response {
    invoke(s, slug, name, String::new(), req).await
}

async fn invoke_path(
    State(s): State<RuntimeState>,
    Path((slug, name, path)): Path<(String, String, String)>,
    req: Request,
) -> Response {
    invoke(s, slug, name, path, req).await
}

/// Run the worker's HTTP handler directly, as `/<path>`: for testing and for calls from a
/// product's backend that don't go through a hostname.
async fn invoke(
    s: RuntimeState,
    slug: String,
    name: String,
    path: String,
    req: Request,
) -> Response {
    let Some(loaded) = s.find(&slug, &name) else {
        return Error::not_found(format!("{slug} has no running worker named {name}"))
            .into_response();
    };
    let (mut parts, body) = req.into_parts();
    let body = match axum::body::to_bytes(body, MAX_INVOKE_BODY).await {
        Ok(b) => b,
        Err(_) => {
            return Error::invalid(format!(
                "bodies sent to invoke are at most {MAX_INVOKE_BODY} bytes"
            ))
            .into_response();
        }
    };
    let pq = match parts.uri.query() {
        Some(q) => format!("/{path}?{q}"),
        None => format!("/{path}"),
    };
    parts.uri = match pq.parse() {
        Ok(u) => u,
        Err(_) => return Error::invalid("malformed path").into_response(),
    };
    // Don't hand the caller's Floor token to the worker.
    parts.headers.remove(axum::http::header::AUTHORIZATION);
    // WASI HTTP needs an authority; HTTP/2 and some clients send none.
    if !parts.headers.contains_key(axum::http::header::HOST) {
        parts.headers.insert(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("localhost"),
        );
    }
    let req = axum::http::Request::from_parts(parts, Full::new(body));
    let mut resp = invoke::http(&s, loaded, "invoke", false, req).await;
    // Marks the worker's own answer, so clients can tell its 4xx/5xx from Floor refusing the call.
    resp.headers_mut()
        .insert("x-floor-worker", axum::http::HeaderValue::from_static("1"));
    resp.map(Body::new)
}
