//! F0 spike: SAC's two paths as a native backend, the way the framework would run one.
//!
//! floord (here: `f0-sim`) starts it with two Unix sockets: `F0_HTTP_SOCK`, where it serves
//! HTTP that the gateway forwards (with the caller's org in `x-floor-org`), and `F0_LINK_SOCK`,
//! the Floor link: floord sends triggers (MQTT events), the backend acks them and calls Floor
//! (device commands, realtime). It talks to Postgres directly as the project's role.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, bail};
use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Mutex, mpsc, oneshot};

// The same SQL text in the native, Bun and wasm backends.
const LIST: &str = "select v.id, v.status, v.plate,
  (extract(epoch from v.entry_at) * 1000)::int8 as entry_ms,
  (extract(epoch from v.exit_at) * 1000)::int8 as exit_ms,
  (extract(epoch from v.seen_at) * 1000)::int8 as seen_ms,
  ve.plate as vehicle, p.name as name, p.phone as phone, p.kind as kind,
  li.name as lane_in, g.name as gate
from visits v
left join vehicles ve on ve.id = v.vehicle_id
left join persons p on p.id = v.person_id
left join lanes li on li.id = v.lane_in
left join gates g on g.id = li.gate_id
where v.organization_id = $1 and ($2::int8 is null or v.id < $2::int8)
order by v.id desc
limit $3";
const COUNT: &str = "select count(*)::int8 as total from visits where organization_id = $1";
const SEEN: &str = "select action, visit_id from edge_events where event_id = $1";
const LANE: &str = "select l.id::int8 as id, l.direction, l.device, g.organization_id::int8 as organization_id
from lanes l join gates g on g.id = l.gate_id where l.id = $1";
const LOCK: &str = "select pg_advisory_xact_lock($1)";
const EXACT: &str = "select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose = $2 limit 1";
const FUZZY: &str = "select id::int8 as id, person_id::int8 as person_id, allowed from vehicles
where organization_id = $1 and plate_loose % $2 order by similarity(plate_loose, $2) desc limit 1";
const ENTER: &str = "insert into visits (organization_id, vehicle_id, person_id, plate, lane_in, entry_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'inside') returning id";
const LEAVE: &str = "update visits set exit_at = now(), lane_out = $2, seen_at = now(), status = 'done'
where id = (select id from visits where vehicle_id = $1 and exit_at is null order by id desc limit 1) returning id";
const EXIT_ONLY: &str = "insert into visits (organization_id, vehicle_id, person_id, plate, lane_out, exit_at, seen_at, status)
values ($1, $2, $3, $4, $5, now(), now(), 'exit_only') returning id";
const LOG: &str = "insert into edge_events (event_id, lane_id, plate, conf, action, visit_id) values ($1, $2, $3, $4, $5, $6)";

#[derive(sqlx::FromRow, Serialize)]
struct Item {
    id: i64,
    status: String,
    plate: Option<String>,
    entry_ms: Option<i64>,
    exit_ms: Option<i64>,
    seen_ms: i64,
    vehicle: Option<String>,
    name: Option<String>,
    phone: Option<String>,
    kind: Option<String>,
    lane_in: Option<String>,
    gate: Option<String>,
}

#[derive(Deserialize)]
struct EdgeEvent {
    event_id: String,
    lane_id: i64,
    device: String,
    plate: String,
    conf: f64,
}

#[derive(sqlx::FromRow)]
struct Lane {
    id: i64,
    direction: String,
    device: String,
    organization_id: i64,
}

#[derive(sqlx::FromRow)]
struct Vehicle {
    id: i64,
    person_id: Option<i64>,
    allowed: bool,
}

struct State {
    db: PgPool,
    link: Link,
    busy: AtomicUsize,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let http_sock = std::env::var("F0_HTTP_SOCK").context("F0_HTTP_SOCK")?;
    let link_sock = std::env::var("F0_LINK_SOCK").context("F0_LINK_SOCK")?;
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL")?;
    let pool: u32 = std::env::var("F0_POOL").ok().and_then(|p| p.parse().ok()).unwrap_or(4);

    let db = PgPoolOptions::new().max_connections(pool).connect(&url).await?;
    let (link, mut triggers) = Link::connect(&link_sock).await?;
    let st = Arc::new(State { db, link, busy: AtomicUsize::new(0) });

    // Triggers from floord: each runs on its own task and is acked when it's done.
    let t = st.clone();
    tokio::spawn(async move {
        while let Some((id, body)) = triggers.recv().await {
            let st = t.clone();
            st.busy.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let r = on_event(&st, body).await;
                st.link.ack(id, r.err().map(|e| format!("{e:#}"))).await;
                st.busy.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });

    let _ = std::fs::remove_file(&http_sock);
    let listener = UnixListener::bind(&http_sock)?;
    let graceful = hyper_util::server::graceful::GracefulShutdown::new();
    let mut term = signal(SignalKind::terminate())?;
    loop {
        tokio::select! {
            r = listener.accept() => {
                let (stream, _) = r?;
                let st = st.clone();
                let svc = service_fn(move |req| {
                    let st = st.clone();
                    async move { Ok::<_, Infallible>(route(&st, req).await) }
                });
                let conn = http1::Builder::new().serve_connection(TokioIo::new(stream), svc);
                let fut = graceful.watch(conn);
                tokio::spawn(async move { let _ = fut.await; });
            }
            _ = term.recv() => break,
        }
    }
    // Stop taking connections, finish the requests and triggers in flight, then go.
    drop(listener);
    let _ = tokio::time::timeout(Duration::from_secs(10), graceful.shutdown()).await;
    for _ in 0..1000 {
        if st.busy.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    st.db.close().await;
    Ok(())
}

async fn route(st: &State, req: Request<Incoming>) -> Response<Full<Bytes>> {
    let path = req.uri().path().to_owned();
    match path.as_str() {
        "/health" => text(StatusCode::OK, "ok"),
        "/api/visits" => {
            let org: i64 = req
                .headers()
                .get("x-floor-org")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let q = query(req.uri().query().unwrap_or(""));
            let limit: i64 = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50).clamp(1, 200);
            let before: Option<i64> = q.get("before").and_then(|v| v.parse().ok());
            match list(st, org, before, limit).await {
                Ok(v) => json_response(StatusCode::OK, &v),
                Err(e) => text(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}")),
            }
        }
        _ => text(StatusCode::NOT_FOUND, "not found"),
    }
}

async fn list(st: &State, org: i64, before: Option<i64>, limit: i64) -> anyhow::Result<Value> {
    let items: Vec<Item> = sqlx::query_as(LIST).bind(org).bind(before).bind(limit).fetch_all(&st.db).await?;
    let (total,): (i64,) = sqlx::query_as(COUNT).bind(org).fetch_one(&st.db).await?;
    let next = items.last().map(|i| i.id);
    Ok(json!({ "items": items, "total": total, "next": next }))
}

/// SAC's event path, cut down: dedup, the lane, one event at a time per lane, the vehicle by
/// plate (exact, then trigram), entry/exit pairing, the decision, the log row; then open the
/// gate and tell the dashboards.
async fn on_event(st: &State, body: Value) -> anyhow::Result<()> {
    let e: EdgeEvent = serde_json::from_value(body)?;
    let seen: Option<(String, Option<i64>)> = sqlx::query_as(SEEN).bind(&e.event_id).fetch_optional(&st.db).await?;
    if seen.is_some() {
        return Ok(());
    }
    let Some(lane) = sqlx::query_as::<_, Lane>(LANE).bind(e.lane_id).fetch_optional(&st.db).await? else {
        bail!("unknown lane");
    };
    if lane.device != e.device {
        bail!("lane is not configured for this device");
    }
    let loose = loose(&e.plate);

    let mut tx = st.db.begin().await?;
    sqlx::query(LOCK).bind(lane.id).execute(&mut *tx).await?;
    if sqlx::query(SEEN).bind(&e.event_id).fetch_optional(&mut *tx).await?.is_some() {
        return Ok(());
    }
    let mut vehicle: Option<Vehicle> =
        sqlx::query_as(EXACT).bind(lane.organization_id).bind(&loose).fetch_optional(&mut *tx).await?;
    if vehicle.is_none() {
        vehicle = sqlx::query_as(FUZZY).bind(lane.organization_id).bind(&loose).fetch_optional(&mut *tx).await?;
    }
    let vehicle_id = vehicle.as_ref().map(|v| v.id);
    let person_id = vehicle.as_ref().and_then(|v| v.person_id);
    let visit_id: i64 = if lane.direction == "in" {
        sqlx::query_scalar(ENTER)
            .bind(lane.organization_id)
            .bind(vehicle_id)
            .bind(person_id)
            .bind(&e.plate)
            .bind(lane.id)
            .fetch_one(&mut *tx)
            .await?
    } else {
        let closed: Option<i64> = match vehicle_id {
            Some(v) => sqlx::query_scalar(LEAVE).bind(v).bind(lane.id).fetch_optional(&mut *tx).await?,
            None => None,
        };
        match closed {
            Some(id) => id,
            None => {
                sqlx::query_scalar(EXIT_ONLY)
                    .bind(lane.organization_id)
                    .bind(vehicle_id)
                    .bind(person_id)
                    .bind(&e.plate)
                    .bind(lane.id)
                    .fetch_one(&mut *tx)
                    .await?
            }
        }
    };
    let action = match &vehicle {
        Some(v) if v.allowed => "open",
        Some(_) => "denied",
        None => "stranger",
    };
    sqlx::query(LOG)
        .bind(&e.event_id)
        .bind(lane.id)
        .bind(&e.plate)
        .bind(e.conf)
        .bind(action)
        .bind(visit_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    if action == "open" {
        st.link
            .call("devices", "command", json!({ "device": lane.device, "command": "open_gate", "lane": lane.id, "event_id": e.event_id }))
            .await?;
    }
    st.link
        .call("realtime", "publish", json!({ "channel": "app:lanes", "data": { "lane": lane.id, "visit": visit_id, "plate": e.plate, "action": action } }))
        .await?;
    Ok(())
}

fn loose(plate: &str) -> String {
    plate.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

fn query(q: &str) -> HashMap<&str, &str> {
    q.split('&').filter_map(|kv| kv.split_once('=')).collect()
}

fn text(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    Response::builder().status(status).body(Full::new(Bytes::from(body.to_owned()))).unwrap()
}

fn json_response(status: StatusCode, v: &Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(serde_json::to_vec(v).unwrap())))
        .unwrap()
}

/// The Floor link: frames of a big-endian u32 length and a JSON message.
struct Link {
    out: mpsc::Sender<Vec<u8>>,
    next: AtomicU64,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
}

impl Link {
    async fn connect(path: &str) -> anyhow::Result<(Self, mpsc::Receiver<(u64, Value)>)> {
        let stream = UnixStream::connect(path).await.with_context(|| format!("link {path}"))?;
        let (mut rd, mut wr) = stream.into_split();
        let (out, mut out_rx) = mpsc::channel::<Vec<u8>>(1024);
        tokio::spawn(async move {
            while let Some(frame) = out_rx.recv().await {
                if wr.write_all(&frame).await.is_err() {
                    break;
                }
            }
        });
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> = Arc::default();
        let (tx, triggers) = mpsc::channel(1024);
        let p = pending.clone();
        tokio::spawn(async move {
            loop {
                let mut len = [0u8; 4];
                if rd.read_exact(&mut len).await.is_err() {
                    break;
                }
                let mut buf = vec![0u8; u32::from_be_bytes(len) as usize];
                if rd.read_exact(&mut buf).await.is_err() {
                    break;
                }
                let Ok(msg) = serde_json::from_slice::<Value>(&buf) else { continue };
                let id = msg["id"].as_u64().unwrap_or(0);
                match msg["op"].as_str() {
                    Some("trigger") => {
                        if tx.send((id, msg["body"].clone())).await.is_err() {
                            break;
                        }
                    }
                    Some("reply") => {
                        if let Some(waiter) = p.lock().await.remove(&id) {
                            let r = if msg["ok"].as_bool() == Some(true) {
                                Ok(msg["value"].clone())
                            } else {
                                Err(msg["error"].as_str().unwrap_or("error").to_owned())
                            };
                            let _ = waiter.send(r);
                        }
                    }
                    _ => {}
                }
            }
        });
        Ok((Self { out, next: AtomicU64::new(1), pending }, triggers))
    }

    async fn send(&self, msg: &Value) {
        let body = serde_json::to_vec(msg).unwrap();
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&body);
        let _ = self.out.send(frame).await;
    }

    async fn ack(&self, id: u64, error: Option<String>) {
        self.send(&json!({ "op": "ack", "id": id, "ok": error.is_none(), "error": error })).await;
    }

    async fn call(&self, svc: &str, method: &str, args: Value) -> anyhow::Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        self.send(&json!({ "op": "call", "id": id, "svc": svc, "method": method, "args": args })).await;
        match tokio::time::timeout(Duration::from_secs(5), rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => bail!("{svc}.{method}: {e}"),
            _ => bail!("{svc}.{method}: no reply"),
        }
    }
}
