//! F0 spike harness: a stand-in for floord, and the benchmark.
//!
//! It plays floord's part for a backend: the gateway (checks the token, forwards HTTP over the
//! backend's Unix socket with the caller's org), the Floor link (sends MQTT triggers, takes acks,
//! answers device commands and realtime publishes) and the swap (starts the next version,
//! switches to it, stops the old one). For a wasm backend it runs the component in-process, the
//! way floord's runtime would.
//!
//! ```text
//! f0-sim reset                       # schema and seed
//! f0-sim bench native -- <cmd...>    # a process backend (native or Bun)
//! f0-sim bench wasm <component.wasm> [--pooling]
//! ```

mod wasm;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::Request;
use hyper::client::conn::http1::SendRequest;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Semaphore, mpsc, oneshot};

const TOKEN: &str = "Bearer f0-token";
const DIR: &str = "/tmp/f0";

// ---------------------------------------------------------------- Floor's side of calls

/// floord's answers to a backend's calls, and the clock for event → open_gate.
#[derive(Default)]
pub struct Recorder {
    starts: std::sync::Mutex<HashMap<String, Instant>>,
    opens: std::sync::Mutex<Vec<Duration>>,
    publishes: AtomicU64,
}

impl Recorder {
    fn start(&self, event: &str) {
        self.starts.lock().unwrap().insert(event.to_owned(), Instant::now());
    }

    pub fn call(&self, svc: &str, method: &str, args: &Value) -> Result<Value, String> {
        match (svc, method) {
            ("devices", "command") => {
                if let Some(ev) = args["event_id"].as_str() {
                    if let Some(t) = self.starts.lock().unwrap().get(ev) {
                        self.opens.lock().unwrap().push(t.elapsed());
                    }
                }
                Ok(json!({ "status": "sent" }))
            }
            ("realtime", "publish") => {
                self.publishes.fetch_add(1, Ordering::Relaxed);
                Ok(json!(1))
            }
            _ => Err(format!("unknown call {svc}.{method}")),
        }
    }
}

// ---------------------------------------------------------------- a process backend

pub struct Proc {
    generation: u64,
    pid: u32,
    child: tokio::sync::Mutex<tokio::process::Child>,
    http_sock: PathBuf,
    out: mpsc::Sender<Vec<u8>>,
    pending: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Result<(), String>>>>>,
    next: AtomicU64,
}

fn frame(msg: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(msg).unwrap();
    let mut f = (body.len() as u32).to_be_bytes().to_vec();
    f.extend_from_slice(&body);
    f
}

impl Proc {
    /// Starts the backend, waits for its link and its health check. Returns it and how long
    /// it took to be ready.
    async fn start(cmd: &[String], generation: u64, rec: Arc<Recorder>, db_url: &str) -> anyhow::Result<(Arc<Self>, Duration)> {
        std::fs::create_dir_all(DIR)?;
        let http_sock = PathBuf::from(format!("{DIR}/{generation}.http.sock"));
        let link_sock = PathBuf::from(format!("{DIR}/{generation}.link.sock"));
        let _ = std::fs::remove_file(&http_sock);
        let _ = std::fs::remove_file(&link_sock);
        let listener = UnixListener::bind(&link_sock)?;

        let t0 = Instant::now();
        let child = tokio::process::Command::new(&cmd[0])
            .args(&cmd[1..])
            .env("F0_HTTP_SOCK", &http_sock)
            .env("F0_LINK_SOCK", &link_sock)
            .env("DATABASE_URL", db_url)
            .env("F0_POOL", "4")
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {cmd:?}"))?;
        let pid = child.id().context("no pid")?;
        let (stream, _) = tokio::time::timeout(Duration::from_secs(20), listener.accept()).await.context("link timeout")??;
        let (mut rd, mut wr) = stream.into_split();
        let (out, mut out_rx) = mpsc::channel::<Vec<u8>>(4096);
        tokio::spawn(async move {
            while let Some(f) = out_rx.recv().await {
                if wr.write_all(&f).await.is_err() {
                    break;
                }
            }
        });
        let pending: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Result<(), String>>>>> = Arc::default();
        let (p, o) = (pending.clone(), out.clone());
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
                    Some("ack") => {
                        if let Some(w) = p.lock().unwrap().remove(&id) {
                            let r = if msg["ok"].as_bool() == Some(true) {
                                Ok(())
                            } else {
                                Err(msg["error"].as_str().unwrap_or("error").to_owned())
                            };
                            let _ = w.send(r);
                        }
                    }
                    Some("call") => {
                        let r = rec.call(msg["svc"].as_str().unwrap_or(""), msg["method"].as_str().unwrap_or(""), &msg["args"]);
                        let reply = match r {
                            Ok(v) => json!({ "op": "reply", "id": id, "ok": true, "value": v }),
                            Err(e) => json!({ "op": "reply", "id": id, "ok": false, "error": e }),
                        };
                        let _ = o.send(frame(&reply)).await;
                    }
                    _ => {}
                }
            }
        });

        let me = Arc::new(Self {
            generation,
            pid,
            child: tokio::sync::Mutex::new(child),
            http_sock,
            out,
            pending,
            next: AtomicU64::new(1),
        });
        loop {
            if let Ok(mut c) = connect(&me.http_sock).await {
                if let Ok((200, _)) = get(&mut c, "/health").await {
                    break;
                }
            }
            if t0.elapsed() > Duration::from_secs(20) {
                bail!("not healthy after 20 s");
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        Ok((me, t0.elapsed()))
    }

    async fn trigger(&self, topic: &str, body: Value) -> Result<(), String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({ "op": "trigger", "id": id, "kind": "mqtt", "topic": topic, "body": body });
        if self.out.send(frame(&msg)).await.is_err() {
            return Err("link closed".into());
        }
        match tokio::time::timeout(Duration::from_secs(10), rx).await {
            Ok(Ok(r)) => r,
            _ => Err("no ack".into()),
        }
    }

    /// SIGTERM, then wait for it to finish what it has and exit.
    async fn stop(&self) -> anyhow::Result<Duration> {
        let t = Instant::now();
        std::process::Command::new("kill").arg("-TERM").arg(self.pid.to_string()).status()?;
        let mut child = self.child.lock().await;
        tokio::time::timeout(Duration::from_secs(15), child.wait()).await.context("did not stop")??;
        Ok(t.elapsed())
    }
}

async fn connect(path: &PathBuf) -> anyhow::Result<SendRequest<Empty<Bytes>>> {
    let stream = UnixStream::connect(path).await?;
    let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(sender)
}

async fn get(s: &mut SendRequest<Empty<Bytes>>, pq: &str) -> anyhow::Result<(u16, Bytes)> {
    // The gateway's part: the caller is checked, the backend gets who it is.
    let req = Request::get(pq)
        .header("host", "backend")
        .header("x-floor-org", "1")
        .header("x-floor-sub", "u-1")
        .body(Empty::<Bytes>::new())?;
    s.ready().await?;
    let resp = s.send_request(req).await?;
    let status = resp.status().as_u16();
    let body = resp.into_body().collect().await?.to_bytes();
    Ok((status, body))
}

// ---------------------------------------------------------------- routing to the live version

#[derive(Clone)]
enum Target {
    Proc(Arc<Proc>),
    Wasm(Arc<wasm::Wasm>),
}

struct Router {
    current: RwLock<Target>,
}

impl Router {
    fn current(&self) -> Target {
        self.current.read().unwrap().clone()
    }
    fn switch(&self, t: Target) {
        *self.current.write().unwrap() = t;
    }
}

fn mqtt_topic(device: &str) -> String {
    format!("sac/{device}/events")
}

/// One gateway connection's worth of load on GET /api/visits.
async fn http_worker(router: Arc<Router>, until: Instant, max_id: i64, seed: u64) -> (Vec<Duration>, u64, u64) {
    let mut lat = Vec::new();
    let (mut errors, mut retries) = (0u64, 0u64);
    let mut rng = seed | 1;
    let mut conn: Option<(u64, SendRequest<Empty<Bytes>>)> = None;
    while Instant::now() < until {
        rng = xorshift(rng);
        let pq = if rng % 2 == 0 {
            "/api/visits?limit=50".to_owned()
        } else {
            format!("/api/visits?limit=50&before={}", 1000 + (rng / 2) as i64 % (max_id - 1000).max(1))
        };
        let auth = TOKEN;
        let t = Instant::now();
        let r: anyhow::Result<(u16, Bytes)> = match router.current() {
            Target::Wasm(w) => {
                if auth != TOKEN {
                    Ok((401, Bytes::new()))
                } else {
                    let (path, query) = pq.split_once('?').unwrap_or((&pq, ""));
                    w.http("GET", path, query, 1).await.map(|(s, b)| (s, Bytes::from(b)))
                }
            }
            Target::Proc(p) => {
                let mut attempt = 0;
                loop {
                    let p = if attempt == 0 { p.clone() } else { match router.current() { Target::Proc(p) => p, _ => unreachable!() } };
                    if conn.as_ref().map(|c| c.0) != Some(p.generation) {
                        conn = match connect(&p.http_sock).await {
                            Ok(c) => Some((p.generation, c)),
                            Err(e) => {
                                conn = None;
                                if attempt == 0 {
                                    attempt += 1;
                                    retries += 1;
                                    continue;
                                }
                                break Err(e);
                            }
                        };
                    }
                    match get(&mut conn.as_mut().unwrap().1, &pq).await {
                        Ok(r) => break Ok(r),
                        // The gateway retries a GET once when the connection closed under it.
                        Err(_) if attempt == 0 => {
                            conn = None;
                            attempt += 1;
                            retries += 1;
                        }
                        Err(e) => break Err(e),
                    }
                }
            }
        };
        match r {
            Ok((200, b)) if !b.is_empty() => lat.push(t.elapsed()),
            _ => errors += 1,
        }
    }
    (lat, errors, retries)
}

struct EventStats {
    acks: Vec<Duration>,
    errors: u64,
    sent: u64,
    first_error: Option<String>,
}

/// Plate events, `inflight` at a time: mostly known plates, some misreads, some strangers.
async fn event_load(router: Arc<Router>, rec: Arc<Recorder>, plates: Arc<Vec<String>>, total: u64, inflight: usize, until: Option<Instant>, run: String) -> EventStats {
    let sem = Arc::new(Semaphore::new(inflight));
    let mut set = tokio::task::JoinSet::new();
    let mut rng: u64 = 0x9E3779B97F4A7C15 ^ total;
    let mut sent = 0;
    for i in 0..total {
        if until.is_some_and(|u| Instant::now() >= u) {
            break;
        }
        rng = xorshift(rng);
        let permit = sem.clone().acquire_owned().await.unwrap();
        let lane = 1 + (rng % 8) as i64;
        let device = format!("dev-{}", (lane + 1) / 2);
        let pick = (rng >> 8) % 100;
        let base = &plates[((rng >> 16) as usize) % plates.len()];
        let plate = if pick < 85 {
            base.clone()
        } else if pick < 95 {
            let mut c: Vec<char> = base.chars().collect();
            let k = c.len() - 1;
            c[k] = if c[k] == '8' { '3' } else { '8' };
            c.into_iter().collect()
        } else {
            format!("ZQX-{:04}", rng % 10000)
        };
        let event_id = format!("{run}-{i}");
        let body = json!({ "event_id": event_id, "lane_id": lane, "device": device, "plate": plate, "conf": 0.91 });
        let (router, rec) = (router.clone(), rec.clone());
        sent += 1;
        set.spawn(async move {
            rec.start(&event_id);
            let t = Instant::now();
            let topic = mqtt_topic(&device);
            let r = match router.current() {
                Target::Proc(p) => p.trigger(&topic, body).await,
                Target::Wasm(w) => w.trigger(&topic, &body.to_string()).await,
            };
            drop(permit);
            (t.elapsed(), r)
        });
    }
    let mut s = EventStats { acks: Vec::new(), errors: 0, sent, first_error: None };
    while let Some(r) = set.join_next().await {
        match r {
            Ok((d, Ok(()))) => s.acks.push(d),
            Ok((_, Err(e))) => {
                s.errors += 1;
                s.first_error.get_or_insert(e);
            }
            Err(e) => {
                s.errors += 1;
                s.first_error.get_or_insert(e.to_string());
            }
        }
    }
    s
}

fn xorshift(mut x: u64) -> u64 {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e6).round() / 1e3
}

fn pct(v: &mut [Duration], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_unstable();
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    ms(v[i])
}

// ---------------------------------------------------------------- memory

/// RSS, its peak, and PSS (shared pages split between the processes using them) in MB.
fn mem(pid: u32) -> Value {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |s: &str, k: &str| -> f64 {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<f64>().ok())
            .map(|kb| (kb / 1024.0 * 10.0).round() / 10.0)
            .unwrap_or(-1.0)
    };
    let smaps = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
    json!({ "rss_mb": field(&status, "VmRSS:"), "peak_rss_mb": field(&status, "VmHWM:"), "pss_mb": field(&smaps, "Pss:") })
}

/// User + system CPU the process has used, in ms (from /proc/<pid>/stat, 100 ticks a second).
fn cpu_ms(pid: u32) -> f64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // Fields after the command name, which is in parentheses and may contain spaces.
    let rest = stat.rsplit_once(')').map(|(_, r)| r).unwrap_or("");
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    // utime and stime are fields 14 and 15 of the whole line: 12 and 13 after the name.
    (ticks(11) + ticks(12)) * 10.0
}

// ---------------------------------------------------------------- the benchmark

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let db_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "postgres://f0_app:f0_app@127.0.0.1:5432/f0_spike".into());
    match args.first().map(String::as_str) {
        Some("reset") => {
            let db = PgPoolOptions::new().max_connections(1).connect(&db_url).await?;
            let schema = include_str!("../../sql/schema.sql");
            sqlx::raw_sql(schema).execute(&db).await?;
            println!("reset: schema and seed applied");
            Ok(())
        }
        Some("bench") => bench(&args[1..], &db_url).await,
        Some("precompile") => {
            let (input, output, pooling) = (args.get(1).context("input")?, args.get(2).context("output")?, args.iter().any(|a| a == "--pooling"));
            let engine = wasm::engine(pooling)?;
            let bytes = engine.precompile_component(&std::fs::read(input)?).map_err(|e| anyhow!("{e:#}"))?;
            std::fs::write(output, bytes)?;
            println!("precompiled {input} -> {output}");
            Ok(())
        }
        Some("probe") => {
            // One wasm request of each shape, printed: for debugging the component.
            let db = PgPoolOptions::new().max_connections(4).connect(&db_url).await?;
            let engine = wasm::engine(false)?;
            let w = wasm::Wasm::load(&engine, args.get(1).context("component")?, db, Arc::default())?;
            for q in ["limit=50", "limit=50&before=5000"] {
                let (status, body) = w.http("GET", "/api/visits", q, 1).await?;
                println!("{q}: {status} {}", &body[..body.len().min(300)]);
            }
            Ok(())
        }
        _ => {
            eprintln!("usage: f0-sim reset | f0-sim bench <name> -- <cmd...> | f0-sim bench wasm <component.wasm> [--pooling]");
            std::process::exit(2);
        }
    }
}

async fn bench(args: &[String], db_url: &str) -> anyhow::Result<()> {
    let name = args.first().context("name")?.clone();
    let rec = Arc::new(Recorder::default());
    let db = PgPoolOptions::new().max_connections(4).connect(db_url).await?;
    let plates: Arc<Vec<String>> = Arc::new(sqlx::query_scalar("select plate from vehicles order by id").fetch_all(&db).await?);
    let max_id: i64 = sqlx::query_scalar("select max(id) from visits").fetch_one(&db).await?;
    let run = format!("{name}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis());
    let mut report = serde_json::Map::new();
    report.insert("backend".into(), json!(name));

    let is_wasm = name.starts_with("wasm");
    let cmd: Vec<String> = args.iter().skip_while(|a| *a != "--").skip(1).cloned().collect();
    let wasm_path = if is_wasm { Some(args.get(1).context("component path")?.clone()) } else { None };
    let pooling = args.iter().any(|a| a == "--pooling");

    // Start it.
    let (router, pid) = if let Some(path) = &wasm_path {
        let self_pid = std::process::id();
        tokio::time::sleep(Duration::from_millis(500)).await;
        report.insert("host_before_load".into(), mem(self_pid));
        let t = Instant::now();
        let engine = wasm::engine(pooling)?;
        let w = wasm::Wasm::load(&engine, path, db.clone(), rec.clone())?;
        report.insert("compile_ms".into(), json!(ms(t.elapsed())));
        report.insert("pooling".into(), json!(pooling));
        (Arc::new(Router { current: RwLock::new(Target::Wasm(Arc::new(w))) }), self_pid)
    } else {
        if cmd.is_empty() {
            bail!("give the backend's command after --");
        }
        let (p, ready) = Proc::start(&cmd, 1, rec.clone(), db_url).await?;
        report.insert("cold_start_ms".into(), json!(ms(ready)));
        let pid = p.pid;
        (Arc::new(Router { current: RwLock::new(Target::Proc(p)) }), pid)
    };

    // The first request (a new connection, nothing warm), then idle.
    report.insert("first_request_ms".into(), json!(ms(first_request(&router).await?)));
    tokio::time::sleep(Duration::from_secs(2)).await;
    report.insert("idle".into(), mem(pid));

    // Warm up, then the list route: 16 gateway connections for 10 s.
    let _ = run_http(router.clone(), 16, Duration::from_secs(2), max_id).await;
    let me = std::process::id();
    let cpu0 = (cpu_ms(me), if pid == me { 0.0 } else { cpu_ms(pid) });
    let (mut lat, errors, _, secs) = run_http(router.clone(), 16, Duration::from_secs(10), max_id).await;
    let cpu1 = (cpu_ms(me), if pid == me { 0.0 } else { cpu_ms(pid) });
    let n = lat.len().max(1) as f64;
    report.insert(
        "list".into(),
        json!({
            "requests": lat.len(), "rps": (lat.len() as f64 / secs).round(), "p50_ms": pct(&mut lat, 0.5), "p99_ms": pct(&mut lat, 0.99), "errors": errors,
            // CPU per request: the backend's own, and everything (harness + backend), in µs.
            "backend_cpu_us": if pid == me { Value::Null } else { json!(((cpu1.1 - cpu0.1) * 1000.0 / n).round()) },
            "total_cpu_us": (((cpu1.0 - cpu0.0) + (cpu1.1 - cpu0.1)) * 1000.0 / n).round(),
        }),
    );
    report.insert("after_list".into(), mem(pid));

    // The event path: 4000 plate events, 8 in flight.
    let t = Instant::now();
    let cpu0 = (cpu_ms(me), if pid == me { 0.0 } else { cpu_ms(pid) });
    let mut ev = event_load(router.clone(), rec.clone(), plates.clone(), 4000, 8, None, run.clone()).await;
    let cpu1 = (cpu_ms(me), if pid == me { 0.0 } else { cpu_ms(pid) });
    let secs = t.elapsed().as_secs_f64();
    let n = ev.acks.len().max(1) as f64;
    let mut opens = std::mem::take(&mut *rec.opens.lock().unwrap());
    report.insert(
        "events".into(),
        json!({
            "events": ev.acks.len(), "per_s": (ev.acks.len() as f64 / secs).round(),
            "ack_p50_ms": pct(&mut ev.acks, 0.5), "ack_p99_ms": pct(&mut ev.acks, 0.99),
            "open_gate_p50_ms": pct(&mut opens, 0.5), "open_gate_p99_ms": pct(&mut opens, 0.99), "opens": opens.len(),
            "errors": ev.errors, "first_error": ev.first_error,
            "backend_cpu_us": if pid == me { Value::Null } else { json!(((cpu1.1 - cpu0.1) * 1000.0 / n).round()) },
            "total_cpu_us": (((cpu1.0 - cpu0.0) + (cpu1.1 - cpu0.1)) * 1000.0 / n).round(),
        }),
    );
    report.insert("after_events".into(), mem(pid));

    // A deploy under load: list traffic and events keep going while the next version takes over.
    let until = Instant::now() + Duration::from_secs(6);
    let http = tokio::spawn(run_http_until(router.clone(), 8, until, max_id));
    let evs = tokio::spawn(event_load(router.clone(), rec.clone(), plates.clone(), 1_000_000, 4, Some(until), format!("{run}-swap")));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let swap = match router.current() {
        Target::Proc(old) => {
            let t = Instant::now();
            let (new, ready) = Proc::start(&cmd, 2, rec.clone(), db_url).await?;
            router.switch(Target::Proc(new.clone()));
            let stopped = old.stop().await?;
            json!({ "new_ready_ms": ms(ready), "old_stopped_ms": ms(stopped), "total_ms": ms(t.elapsed()), "new_pid": new.pid })
        }
        Target::Wasm(_) => {
            let t = Instant::now();
            let engine = wasm::engine(pooling)?;
            let w = wasm::Wasm::load(&engine, wasm_path.as_ref().unwrap(), db.clone(), rec.clone())?;
            router.switch(Target::Wasm(Arc::new(w)));
            json!({ "new_ready_ms": ms(t.elapsed()) })
        }
    };
    let (lat, h_errors, retries, _) = http.await?;
    let ev = evs.await?;
    let mut swap = swap;
    swap["requests"] = json!(lat.len());
    swap["request_errors"] = json!(h_errors);
    swap["request_retries"] = json!(retries);
    swap["events_sent"] = json!(ev.sent);
    swap["events_lost"] = json!(ev.errors);
    swap["first_error"] = json!(ev.first_error);
    report.insert("swap".into(), swap);
    if let Target::Proc(p) = router.current() {
        report.insert("after_swap_new".into(), mem(p.pid));
        let _ = p.stop().await;
    }

    let report = Value::Object(report);
    println!("{}", serde_json::to_string_pretty(&report)?);
    std::fs::create_dir_all("results")?;
    std::fs::write(format!("results/{name}.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(())
}

async fn run_http(router: Arc<Router>, workers: usize, d: Duration, max_id: i64) -> (Vec<Duration>, u64, u64, f64) {
    let t = Instant::now();
    let r = run_http_until(router, workers, Instant::now() + d, max_id).await;
    (r.0, r.1, r.2, t.elapsed().as_secs_f64())
}

async fn run_http_until(router: Arc<Router>, workers: usize, until: Instant, max_id: i64) -> (Vec<Duration>, u64, u64, f64) {
    let mut set = tokio::task::JoinSet::new();
    for w in 0..workers {
        set.spawn(http_worker(router.clone(), until, max_id, 0x2545F4914F6CDD1D ^ (w as u64 * 7919)));
    }
    let (mut lat, mut errors, mut retries) = (Vec::new(), 0, 0);
    while let Some(r) = set.join_next().await {
        if let Ok((l, e, rt)) = r {
            lat.extend(l);
            errors += e;
            retries += rt;
        }
    }
    (lat, errors, retries, 0.0)
}

async fn first_request(router: &Router) -> anyhow::Result<Duration> {
    let t = Instant::now();
    let (status, _) = match router.current() {
        Target::Proc(p) => get(&mut connect(&p.http_sock).await?, "/api/visits?limit=50").await?,
        Target::Wasm(w) => w.http("GET", "/api/visits", "limit=50", 1).await.map(|(s, b)| (s, Bytes::from(b)))?,
    };
    if status != 200 {
        return Err(anyhow!("first request: {status}"));
    }
    Ok(t.elapsed())
}
