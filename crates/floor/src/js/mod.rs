//! TypeScript handlers (feature `js`): a backend's `api/**/*.ts` files run in one V8 isolate
//! (`deno_core`) inside the backend's process. The build step strips their types and embeds the
//! JavaScript; at start the isolate gets its own thread, loads them with `floor:app`
//! (`floor_app.js`) and serves the routes the build step registered.
//!
//! - A request goes to the isolate as JSON (`op_floor_next`) and comes back the same way
//!   (`op_floor_respond`).
//! - `floor:app` calls (`db.query`, `publish`, `kv`, `can`) come back to Rust through
//!   `op_floor_call` and run on the backend's own runtime, with the caller's `Cx`: the same
//!   database pool, Floor link and permissions as a Rust route.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use deno_core::{JsRuntime, ModuleSpecifier, OpState, RuntimeOptions, StaticModuleLoader, op2};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::handler::Request;
use crate::{Cx, Error, Response};

/// What the build step embeds: each module's `file:///…` specifier and JavaScript, and the
/// entry that serves the routes.
#[derive(Clone)]
pub struct JsBundle {
    pub modules: Vec<(&'static str, &'static str)>,
    pub entry: &'static str,
}

const FLOOR_APP: &str = include_str!("floor_app.js");

struct Job {
    json: String,
    reply: oneshot::Sender<String>,
}

/// The callers whose requests are in the isolate now, by the id their JS context carries.
#[derive(Default)]
struct Callers {
    next: AtomicU64,
    cxs: Mutex<HashMap<u64, Cx>>,
}

/// The isolate's side of the backend.
pub(crate) struct JsEngine {
    jobs: mpsc::UnboundedSender<Job>,
    callers: Arc<Callers>,
}

// What the ops find in OpState.
struct Jobs(Rc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Job>>>);
struct Replies(Rc<RefCell<HashMap<u64, oneshot::Sender<String>>>>);
struct Back {
    callers: Arc<Callers>,
    main: tokio::runtime::Handle,
}

#[op2]
#[string]
async fn op_floor_next(state: Rc<RefCell<OpState>>) -> String {
    let (jobs, replies) = {
        let s = state.borrow();
        (
            s.borrow::<Jobs>().0.clone(),
            s.borrow::<Replies>().0.clone(),
        )
    };
    let Some(job) = jobs.lock().await.recv().await else {
        // The backend is stopping: nothing more will come.
        std::future::pending::<()>().await;
        unreachable!()
    };
    let mut v: Value = serde_json::from_str(&job.json).unwrap_or_default();
    let id = v["id"].as_u64().unwrap_or_default();
    replies.borrow_mut().insert(id, job.reply);
    v["id"] = json!(id);
    v.to_string()
}

#[op2(fast)]
fn op_floor_respond(state: &mut OpState, #[string] json: &str) {
    let id = serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| v["id"].as_u64())
        .unwrap_or_default();
    if let Some(tx) = state.borrow::<Replies>().0.borrow_mut().remove(&id) {
        let _ = tx.send(json.to_owned());
    }
}

#[op2]
#[string]
async fn op_floor_call(state: Rc<RefCell<OpState>>, #[string] json: String) -> String {
    let (callers, main) = {
        let s = state.borrow();
        let b = s.borrow::<Back>();
        (b.callers.clone(), b.main.clone())
    };
    // On the backend's runtime: its database pool and Floor link live there.
    main.spawn(async move { run_call(&callers, &json).await })
        .await
        .unwrap_or_else(|e| {
            json!({ "error": format!("the call failed: {e}"), "status": 500 }).to_string()
        })
}

deno_core::extension!(
    floor_js,
    ops = [op_floor_next, op_floor_respond, op_floor_call]
);

impl JsEngine {
    /// Starts the isolate on a thread of its own and loads the bundle.
    pub(crate) fn start(bundle: JsBundle) -> Result<Arc<Self>, String> {
        let main = tokio::runtime::Handle::try_current()
            .map_err(|_| "TypeScript handlers start inside the backend's runtime".to_owned())?;
        let (tx, rx) = mpsc::unbounded_channel();
        let callers = Arc::new(Callers::default());
        let back = Back {
            callers: callers.clone(),
            main,
        };
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::Builder::new()
            .name("floor-js".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                rt.block_on(run_isolate(bundle, rx, back, ready_tx));
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv()
            .map_err(|_| "the TypeScript isolate didn't start".to_owned())??;
        Ok(Arc::new(Self { jobs: tx, callers }))
    }

    /// Runs the TypeScript route `key` ("GET /api/x") for this request.
    pub(crate) async fn handle(&self, key: &str, cx: Cx, req: Request) -> Response {
        let id = self.callers.next.fetch_add(1, Ordering::Relaxed) + 1;
        let user = cx.user().ok().map(|u| {
            json!({ "sub": u.sub, "kind": u.kind, "org": u.org, "roles": u.roles, "email": u.email,
                    "name": u.name, "device": u.device })
        });
        self.callers.cxs.lock().expect("callers").insert(id, cx);
        let query: HashMap<String, String> =
            serde_urlencoded::from_str(&req.query).unwrap_or_default();
        let headers: HashMap<String, String> = req
            .headers
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let body = if req.body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&req.body)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&req.body).into_owned()))
        };
        let job = json!({
            "id": id, "cx": id, "key": key, "method": req.method.as_str(), "path": req.path,
            "query": query, "params": req.params.iter().cloned().collect::<HashMap<_, _>>(),
            "headers": headers, "body": body, "user": user,
        });
        let (reply, answer) = oneshot::channel();
        let sent = self.jobs.send(Job {
            json: job.to_string(),
            reply,
        });
        let out = match sent {
            Ok(()) => answer.await.ok(),
            Err(_) => None,
        };
        self.callers.cxs.lock().expect("callers").remove(&id);
        let Some(out) = out else {
            return Error::Internal(anyhow::anyhow!("the TypeScript isolate stopped"))
                .into_response();
        };
        let v: Value = serde_json::from_str(&out).unwrap_or_default();
        let status = v["status"].as_u64().unwrap_or(500) as u16;
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            if status >= 500 {
                tracing::error!(key, error = e, "a TypeScript handler failed");
                return Response::json(status, &json!({ "error": "internal error" }));
            }
            return Response::json(status, &json!({ "error": e }));
        }
        if status == 204 {
            return Response::new(204, "");
        }
        Response::json(status, &v["json"])
    }
}

use crate::response::IntoResponse as _;

async fn run_isolate(
    bundle: JsBundle,
    rx: mpsc::UnboundedReceiver<Job>,
    back: Back,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let spec = |s: &str| ModuleSpecifier::parse(s).map_err(|e| format!("{s}: {e}"));
    let mut modules = vec![];
    let mut push = |s: &str, code: &'static str| -> Result<(), String> {
        modules.push((spec(s)?, deno_core::ModuleCodeString::from_static(code)));
        Ok(())
    };
    if let Err(e) = push("floor:app", FLOOR_APP).and_then(|_| {
        bundle
            .modules
            .iter()
            .try_for_each(|(s, code)| push(s, code))
    }) {
        let _ = ready.send(Err(e));
        return;
    }
    let mut js = JsRuntime::new(RuntimeOptions {
        module_loader: Some(Rc::new(StaticModuleLoader::new(modules))),
        extensions: vec![floor_js::init()],
        ..Default::default()
    });
    {
        let state = js.op_state();
        let mut s = state.borrow_mut();
        s.put(Jobs(Rc::new(tokio::sync::Mutex::new(rx))));
        s.put(Replies(Rc::default()));
        s.put(back);
    }
    let entry = match spec("file:///floor-entry.js") {
        Ok(e) => e,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let id = match js
        .load_main_es_module_from_code(
            &entry,
            deno_core::ModuleCodeString::from_static(bundle.entry),
        )
        .await
    {
        Ok(id) => id,
        Err(e) => {
            let _ = ready.send(Err(format!("loading the TypeScript handlers: {e}")));
            return;
        }
    };
    let evaluated = js.mod_evaluate(id);
    let _ = ready.send(Ok(()));
    if let Err(e) = js.run_event_loop(Default::default()).await {
        tracing::error!(error = %e, "the TypeScript isolate stopped");
    }
    let _ = evaluated.await;
}

/// One `floor:app` call: `{cx, kind, args}` → `{value}` or `{error, status}`.
async fn run_call(callers: &Callers, json: &str) -> String {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let cx = v["cx"]
        .as_u64()
        .and_then(|id| callers.cxs.lock().expect("callers").get(&id).cloned());
    let Some(cx) = cx else {
        return json!({ "error": "this request has finished", "status": 500 }).to_string();
    };
    let args = &v["args"];
    let result: crate::Result<Value> = async {
        match v["kind"].as_str().unwrap_or_default() {
            "db.query" => db_query(&cx, args).await,
            "db.execute" => db_execute(&cx, args).await,
            "publish" => {
                let channel = args["channel"].as_str().unwrap_or_default();
                Ok(json!(cx.publish_to(channel, &args["message"]).await?))
            }
            "kv.get" => {
                let bytes = cx.kv_get(args["key"].as_str().unwrap_or_default()).await?;
                Ok(bytes.map_or(Value::Null, |b| {
                    serde_json::from_slice(&b)
                        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&b).into_owned()))
                }))
            }
            "kv.set" => {
                let ttl = args["ttl_secs"]
                    .as_u64()
                    .map(std::time::Duration::from_secs);
                cx.kv_set(
                    args["key"].as_str().unwrap_or_default(),
                    args["value"].to_string(),
                    ttl,
                )
                .await?;
                Ok(Value::Null)
            }
            "kv.delete" => {
                cx.kv_delete(args["key"].as_str().unwrap_or_default())
                    .await?;
                Ok(Value::Null)
            }
            "can" => Ok(json!(
                cx.can(args["permission"].as_str().unwrap_or_default())
            )),
            other => Err(Error::bad_request(format!("floor:app has no {other:?}"))),
        }
    }
    .await;
    match result {
        Ok(value) => json!({ "value": value }).to_string(),
        Err(e) => json!({ "error": e.to_string(), "status": e.status() }).to_string(),
    }
}

/// `$1`, `$2`, … bound by their JSON type: a whole number as int8, other numbers as float8, a
/// string as text, true/false as bool, an object or array as jsonb, null as a text null (cast
/// it, `$1::int`, where the column isn't text).
fn bind<'q>(
    mut q: sqlx::query::QueryScalar<'q, sqlx::Postgres, Value, sqlx::postgres::PgArguments>,
    params: &[Value],
) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, Value, sqlx::postgres::PgArguments> {
    for p in params {
        q = match p {
            Value::Null => q.bind(None::<String>),
            Value::Bool(b) => q.bind(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => q.bind(i),
                None => q.bind(n.as_f64().unwrap_or_default()),
            },
            Value::String(s) => q.bind(s.clone()),
            other => q.bind(sqlx::types::Json(other.clone())),
        };
    }
    q
}

fn params(args: &Value) -> Vec<Value> {
    args["params"].as_array().cloned().unwrap_or_default()
}

/// Rows as JSON objects, which Postgres builds (`json_agg`): a query, or a statement with
/// `RETURNING`.
async fn db_query(cx: &Cx, args: &Value) -> crate::Result<Value> {
    let sql = args["sql"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .trim_end_matches(';');
    let first = sql
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let wrapped = if matches!(first.as_str(), "select" | "with" | "values" | "table") {
        format!("select coalesce(json_agg(t), '[]'::json) from ({sql}) t")
    } else {
        format!("with t as ({sql}) select coalesce(json_agg(t), '[]'::json) from t")
    };
    let q = sqlx::query_scalar::<_, Value>(sqlx::AssertSqlSafe(wrapped));
    Ok(bind(q, &params(args)).fetch_one(cx.db()).await?)
}

/// How many rows a statement changed.
async fn db_execute(cx: &Cx, args: &Value) -> crate::Result<Value> {
    let sql = args["sql"].as_str().unwrap_or_default().to_owned();
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for p in params(args) {
        q = match p {
            Value::Null => q.bind(None::<String>),
            Value::Bool(b) => q.bind(b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => q.bind(i),
                None => q.bind(n.as_f64().unwrap_or_default()),
            },
            Value::String(s) => q.bind(s),
            other => q.bind(sqlx::types::Json(other)),
        };
    }
    Ok(json!(q.execute(cx.db()).await?.rows_affected()))
}
