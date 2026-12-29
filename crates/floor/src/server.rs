//! `floor::run`: a backend's life, from start to drained.
//!
//! | Variable | |
//! |---|---|
//! | `FLOOR_LINK`, `FLOOR_LINK_TOKEN` | floord's engine and this backend's token (without them: HTTP only, no triggers, signed-in routes refused) |
//! | `PORT` / `FLOOR_HTTP` | where HTTP is served: `127.0.0.1:$PORT` (default 3000), or `FLOOR_HTTP` as an address |
//! | `DATABASE_URL`, `FLOOR_DB_POOL` | the project's database (pool of 4 by default) |
//! | `FLOOR_MIGRATE=1` | apply `db/migrations` at start (`floor dev`) |
//! | `FLOOR_LOG` | log filter, default `info,sqlx=warn` |
//! | `FLOOR_LOG_FORMAT` | `text` or `json`; by default text in a terminal, else JSON |
//!
//! | `FLOOR_LISTEN` | set by Floor where the app runs as functions (docs/functions.md): `floor::run` then serves requests and events there, and needs none of the above but `DATABASE_URL` and the log's |
//!
//! `--functions-manifest <entry>` prints `.floor/manifest.json` for functions whose binary is
//! `<entry>` in the release, and exits (`floor deploy` asks for it).
//!
//! `--describe` prints the backend's manifest and exits. `--migrate` applies `db/migrations` to
//! `DATABASE_URL`, prints each one it applied, and exits: a deploy's migration step.

use std::convert::Infallible;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::link::{Call, Client, Hello, Incoming, RealtimeMessage, Reply, VERSION};
use anyhow::Context;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::sync::watch;

use crate::App;
use crate::cx::FloorApi;
use crate::handler::{BoxFuture, Stop};
use crate::runtime::Runtime;

/// How long a stopping backend waits for what's in flight.
const DRAIN_WITHIN: Duration = Duration::from_secs(30);

/// Runs the backend until floord drains it or it's told to stop.
pub fn run(app: App) -> ExitCode {
    let function = crate::functions::Config::from_env();
    crate::logs::init(function.is_some());
    if std::env::args().any(|a| a == "--describe") {
        println!(
            "{}",
            serde_json::to_string_pretty(&app.describe()).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    if std::env::args().any(|a| a == "--migrate") {
        return migrate_only(&app);
    }
    if let Some(entry) = std::env::args()
        .skip_while(|a| a != "--functions-manifest")
        .nth(1)
    {
        return match crate::functions::manifest(&app, &entry) {
            Ok(m) => {
                println!("{}", serde_json::to_string_pretty(&m).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("floor: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // The dashboard's side: `--ts web/src/floor.gen.ts`, `--openapi openapi.json`, `--zod …`.
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let (ts, openapi, zod) = (flag("--ts"), flag("--openapi"), flag("--zod"));
    if ts.is_some() || openapi.is_some() || zod.is_some() {
        return generate(&app, ts, openapi, zod, flag("--zod-client"));
    }
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("floor: {e}");
            return ExitCode::FAILURE;
        }
    };
    let served = match function {
        Some(config) => rt.block_on(crate::functions::serve(app, config)),
        None => rt.block_on(serve(app)),
    };
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "the backend stopped");
            ExitCode::FAILURE
        }
    }
}

/// Writes the TypeScript client, OpenAPI and zod files asked for.
/// `--migrate`: apply `db/migrations` to `DATABASE_URL` and say what was applied.
fn migrate_only(app: &App) -> ExitCode {
    let Some(m) = app.migrations.clone().filter(|m| !m.is_empty()) else {
        println!("no migrations");
        return ExitCode::SUCCESS;
    };
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("--migrate needs DATABASE_URL");
        return ExitCode::FAILURE;
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let result = rt.block_on(async {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .map_err(|e| anyhow::anyhow!("connecting to DATABASE_URL: {e}"))?;
        let applied = m.run(&db).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        db.close().await;
        anyhow::Ok(applied)
    });
    match result {
        Ok(applied) if applied.is_empty() => {
            println!("up to date ({} migrations)", m.names().len());
            ExitCode::SUCCESS
        }
        Ok(applied) => {
            for a in &applied {
                println!("applied {a}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("migrating failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn generate(
    app: &App,
    ts: Option<String>,
    openapi: Option<String>,
    zod: Option<String>,
    zod_client: Option<String>,
) -> ExitCode {
    if let Err(e) = app.check() {
        eprintln!("floor: {e}");
        return ExitCode::FAILURE;
    }
    let mut files = Vec::new();
    if let Some(p) = ts {
        files.push((p, crate::codegen::typescript(app)));
    }
    if let Some(p) = openapi {
        let doc = serde_json::to_string_pretty(&crate::codegen::openapi(app)).unwrap_or_default();
        files.push((p, doc + "\n"));
    }
    if let Some(p) = zod {
        let client = zod_client.unwrap_or_else(|| "./floor.gen".into());
        files.push((p, crate::codegen::zod_schemas(app, &client)));
    }
    for (path, body) in files {
        if let Some(dir) = std::path::Path::new(&path)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
        {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, body) {
            eprintln!("floor: writing {path}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {path}");
    }
    ExitCode::SUCCESS
}

/// floord over the link; the client is swapped when the link is made again.
struct Linked {
    client: Arc<std::sync::Mutex<Option<Arc<Client>>>>,
}

impl FloorApi for Linked {
    fn call(&self, call: Call) -> BoxFuture<Result<Reply, String>> {
        let client = current(self);
        Box::pin(async move {
            let client = client.ok_or("not connected to floord")?;
            client.call(call).await.map_err(|e| e.to_string())
        })
    }

    fn subscribe(
        &self,
        channels: Vec<String>,
        org: Option<String>,
    ) -> BoxFuture<Result<tokio::sync::mpsc::Receiver<RealtimeMessage>, String>> {
        let slot = self.client.clone();
        Box::pin(async move {
            let client = slot
                .lock()
                .expect("link client")
                .clone()
                .ok_or("not connected to floord")?;
            let (sub, inner) = client
                .subscribe(channels.clone(), org.clone())
                .await
                .map_err(|e| e.to_string())?;
            let (tx, rx) = tokio::sync::mpsc::channel(crate::link::SUB_BUFFER);
            tokio::spawn(follow(slot, client, sub, inner, tx, channels, org));
            Ok(rx)
        })
    }
}

/// Passes a subscription's messages on to its reader, and subscribes again on each new link
/// (telling the reader `_resubscribed`), until the reader goes away.
async fn follow(
    slot: Arc<std::sync::Mutex<Option<Arc<Client>>>>,
    mut client: Arc<Client>,
    mut sub: u64,
    mut inner: tokio::sync::mpsc::Receiver<RealtimeMessage>,
    tx: tokio::sync::mpsc::Sender<RealtimeMessage>,
    channels: Vec<String>,
    org: Option<String>,
) {
    loop {
        loop {
            tokio::select! {
                m = inner.recv() => match m {
                    Some(m) => {
                        if tx.send(m).await.is_err() {
                            let _ = client.unsubscribe(sub).await;
                            return;
                        }
                    }
                    // The link closed.
                    None => break,
                },
                () = tx.closed() => {
                    let _ = client.unsubscribe(sub).await;
                    return;
                }
            }
        }
        let mut wait = Duration::from_millis(250);
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = tx.closed() => return,
            }
            wait = (wait * 2).min(Duration::from_secs(5));
            let next = slot.lock().expect("link client").clone();
            let Some(c) = next.filter(|c| !Arc::ptr_eq(c, &client)) else {
                continue;
            };
            match c.subscribe(channels.clone(), org.clone()).await {
                Ok((s, i)) => {
                    (client, sub, inner) = (c, s, i);
                    let at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as i64);
                    let _ = tx
                        .send(RealtimeMessage {
                            channel: "_resubscribed".into(),
                            json: "{}".into(),
                            at,
                        })
                        .await;
                    break;
                }
                Err(crate::link::Error::Call(e)) => {
                    tracing::warn!(error = %e, "floord refused a realtime subscription again; it ends");
                    return;
                }
                Err(e) => tracing::debug!(error = %e, "subscribing again failed; retrying"),
            }
        }
    }
}

/// No floord: every call says so.
struct Offline;

impl FloorApi for Offline {
    fn call(&self, _call: Call) -> BoxFuture<Result<Reply, String>> {
        Box::pin(async {
            Err(
                "this backend isn't connected to Floor (set FLOOR_LINK and FLOOR_LINK_TOKEN)"
                    .to_owned(),
            )
        })
    }
}

async fn serve(app: App) -> anyhow::Result<()> {
    let name = format!("{} {}", app.name, app.version);
    let db = match std::env::var("DATABASE_URL") {
        Ok(url) => {
            let pool: u32 = std::env::var("FLOOR_DB_POOL")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(4);
            let db = sqlx::postgres::PgPoolOptions::new()
                .max_connections(pool)
                .connect(&url)
                .await
                .context("connecting to DATABASE_URL")?;
            if std::env::var("FLOOR_MIGRATE").is_ok_and(|v| v == "1")
                && let Some(m) = &app.migrations
            {
                for a in m
                    .run(&db)
                    .await
                    .map_err(|e| anyhow::anyhow!("applying migrations: {e}"))?
                {
                    tracing::info!(migration = %a, "applied");
                }
            }
            Some(db)
        }
        Err(_) => None,
    };

    let link = match (
        std::env::var("FLOOR_LINK"),
        std::env::var("FLOOR_LINK_TOKEN"),
    ) {
        (Ok(addr), Ok(token)) => Some((addr, token)),
        _ => {
            tracing::warn!(
                "no FLOOR_LINK/FLOOR_LINK_TOKEN: HTTP only, no triggers, signed-in routes refused"
            );
            None
        }
    };
    let triggers = app.triggers();
    let hello = |token: &str| Hello {
        version: VERSION,
        token: token.to_owned(),
        triggers: triggers.clone(),
        name: name.clone(),
        pid: std::process::id(),
    };
    let (linked, floor, mut incoming, project): (
        Option<Arc<Linked>>,
        Arc<dyn FloorApi>,
        _,
        String,
    ) = match &link {
        Some((addr, token)) => {
            let (client, rx) = Client::connect(addr, hello(token))
                .await
                .with_context(|| format!("connecting to floord at {addr}"))?;
            let project = client.welcome.project.clone();
            let linked = Arc::new(Linked {
                client: Arc::new(std::sync::Mutex::new(Some(Arc::new(client)))),
            });
            (Some(linked.clone()), linked, Some(rx), project)
        }
        None => (
            None,
            Arc::new(Offline),
            None,
            std::env::var("FLOOR_PROJECT").unwrap_or_else(|_| "local".into()),
        ),
    };

    // One listener for SIGTERM and Ctrl-C for the whole run, so a signal that comes between
    // two waits isn't missed.
    let mut signal = stop_signal();

    let backgrounds = app
        .background
        .iter()
        .map(|(n, h)| (n.clone(), h.clone()))
        .collect::<Vec<_>>();
    let rt = Arc::new(
        Runtime::new(app, project.clone(), db.clone(), floor.clone())
            .map_err(anyhow::Error::msg)?,
    );

    // HTTP.
    let addr = match std::env::var("FLOOR_HTTP") {
        Ok(a) => a,
        Err(_) => format!(
            "127.0.0.1:{}",
            std::env::var("PORT").unwrap_or_else(|_| "3000".into())
        ),
    };
    let listener = Listener::bind(&addr)
        .await
        .with_context(|| format!("listening on {addr}"))?;
    tracing::info!(%addr, project, backend = %name, "serving");
    let (stop_tx, stop_rx) = watch::channel(false);
    let http = tokio::spawn(serve_http(
        rt.clone(),
        listener,
        stop_rx.clone(),
        DRAIN_WITHIN,
    ));

    // Background tasks run in the live version only: after ready, until drained.
    let in_flight = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    if let (Some((addr, token)), Some(linked)) = (&link, &linked) {
        if let Some(c) = current(linked) {
            c.ready().await?;
        }
        for (n, h) in &backgrounds {
            let (cx, stop, n, h) = (rt.cx(None), Stop(stop_rx.clone()), n.clone(), h.clone());
            tasks.push(tokio::spawn(async move {
                if let Err(e) = h(cx, stop).await {
                    tracing::error!(task = %n, error = %e, "a background task failed");
                }
            }));
        }

        // Triggers until drained, stopped, or the link can't be made again.
        let mut rx = incoming.take().expect("link");
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Incoming::Trigger { id, trigger }) => {
                        let (rt, linked, in_flight) = (rt.clone(), linked.clone(), in_flight.clone());
                        in_flight.fetch_add(1, Ordering::SeqCst);
                        tokio::spawn(async move {
                            let r = rt.trigger(trigger).await;
                            if let Some(c) = current(&linked) {
                                let _ = c.ack(id, r).await;
                            }
                            in_flight.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Some(Incoming::Drain) => {
                        tracing::info!("a newer version took over: draining");
                        break;
                    }
                    None => {
                        // floord restarted or the link broke: connect again; what was in
                        // flight comes again (at least once).
                        tracing::warn!("the link to floord closed; connecting again");
                        match reconnect(addr, &hello(token), linked, &mut signal).await {
                            Some(new_rx) => rx = new_rx,
                            None => break,
                        }
                    }
                },
                () = stopped(&mut signal) => {
                    tracing::info!("stopping");
                    break;
                }
            }
        }
    } else {
        stopped(&mut signal).await;
        tracing::info!("stopping");
    }

    // Stop: background tasks, new HTTP connections; then what's in flight finishes.
    let _ = stop_tx.send(true);
    let deadline = tokio::time::Instant::now() + DRAIN_WITHIN;
    for t in tasks {
        let _ = tokio::time::timeout_at(deadline, t).await;
    }
    let _ = tokio::time::timeout_at(deadline, http).await;
    while in_flight.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if let Some(db) = db {
        db.close().await;
    }
    Ok(())
}

/// The current link client, when there's one.
fn current(linked: &Linked) -> Option<Arc<Client>> {
    linked.client.lock().expect("link client").clone()
}

async fn reconnect(
    addr: &str,
    hello: &Hello,
    linked: &Linked,
    signal: &mut watch::Receiver<bool>,
) -> Option<tokio::sync::mpsc::Receiver<Incoming>> {
    *linked.client.lock().expect("link client") = None;
    let mut wait = Duration::from_millis(250);
    loop {
        tokio::select! {
            r = Client::connect(addr, hello.clone()) => match r {
                Ok((client, rx)) => {
                    if client.ready().await.is_err() {
                        continue;
                    }
                    *linked.client.lock().expect("link client") = Some(Arc::new(client));
                    tracing::info!("linked to floord again");
                    return Some(rx);
                }
                Err(crate::link::Error::Refused(reason)) => {
                    tracing::error!(%reason, "floord refused this backend");
                    return None;
                }
                Err(e) => tracing::warn!(error = %e, "floord isn't answering yet"),
            },
            () = stopped(signal) => return None,
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(10));
    }
}

/// Becomes true once SIGTERM or Ctrl-C arrives.
pub(crate) fn stop_signal() -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    tokio::spawn(async move {
        terminated().await;
        let _ = tx.send(true);
    });
    rx
}

/// Returns once it's time to stop (at once if it already is).
pub(crate) async fn stopped(signal: &mut watch::Receiver<bool>) {
    let _ = signal.wait_for(|s| *s).await;
}

async fn terminated() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Where HTTP is served.
pub(crate) enum Listener {
    Tcp(tokio::net::TcpListener),
    #[cfg(unix)]
    Unix(tokio::net::UnixListener),
}

impl Listener {
    /// `<host>:<port>`, or `unix:<path>`.
    pub async fn bind(at: &str) -> std::io::Result<Self> {
        #[cfg(unix)]
        if let Some(path) = at.strip_prefix("unix:") {
            return Ok(Self::Unix(tokio::net::UnixListener::bind(path)?));
        }
        Ok(Self::Tcp(tokio::net::TcpListener::bind(at).await?))
    }

    async fn accept(&self) -> std::io::Result<Box<dyn crate::ws::Io>> {
        Ok(match self {
            Self::Tcp(l) => {
                let (s, _) = l.accept().await?;
                let _ = s.set_nodelay(true);
                Box::new(s)
            }
            #[cfg(unix)]
            Self::Unix(l) => Box::new(l.accept().await?.0),
        })
    }
}

/// Serves until told to stop; then what's being answered has `drain` to finish.
pub(crate) async fn serve_http(
    rt: Arc<Runtime>,
    listener: Listener,
    mut stop: watch::Receiver<bool>,
    drain: Duration,
) {
    // Each connection finishes what it's doing when told to stop (WebSockets need upgrades,
    // which hyper-util's graceful helper doesn't take, so this is the same by hand).
    let mut conns = tokio::task::JoinSet::new();
    loop {
        while conns.try_join_next().is_some() {}
        tokio::select! {
            r = listener.accept() => {
                let Ok(stream) = r else {
                    // Out of file descriptors, say: again at once would be a busy loop.
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                };
                let rt = rt.clone();
                let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                    let rt = rt.clone();
                    // (Only a function has events; Floor says which call this is.)
                    let of = rt.events.as_ref().and(crate::logs::call_of(req.headers()));
                    async move { Ok::<_, Infallible>(crate::logs::during(of, handle(&rt, req)).await) }
                });
                let mut signal = stop.clone();
                conns.spawn(async move {
                    let conn = http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), svc)
                        .with_upgrades();
                    tokio::pin!(conn);
                    tokio::select! {
                        _ = conn.as_mut() => {}
                        _ = stopped(&mut signal) => {
                            conn.as_mut().graceful_shutdown();
                            let _ = conn.await;
                        }
                    }
                });
            }
            _ = stop.changed() => break,
        }
    }
    drop(listener);
    let _ = tokio::time::timeout(drain, async { while conns.join_next().await.is_some() {} }).await;
}

async fn handle(
    rt: &Arc<Runtime>,
    req: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<Full<Bytes>> {
    if crate::ws::is_upgrade(req.headers()) && rt.is_socket(req.uri().path()) {
        return upgrade(rt, req).await;
    }
    let (parts, body) = req.into_parts();
    if let Some(events) = &rt.events
        && let Some(name) = parts.uri.path().strip_prefix(crate::functions::PATH)
        && parts.method == http::Method::POST
    {
        let limited = Limited::new(body, crate::functions::MAX_BODY);
        return to_hyper(match limited.collect().await {
            Ok(b) => events.deliver(rt, name, &parts.headers, b.to_bytes()).await,
            Err(_) => crate::Response::new(413, "the event is too large, or was cut off"),
        });
    }
    // The route's own limit, before the body is read.
    let max = rt.body_limit(&parts.method, parts.uri.path());
    let body = match Limited::new(body, max).collect().await {
        Ok(b) => b.to_bytes(),
        Err(_) => {
            return to_hyper(crate::Response::json(
                413,
                &serde_json::json!({ "error": format!("the request body is over {} KiB", max >> 10) }),
            ));
        }
    };
    let path = parts.uri.path().to_owned();
    let query = parts.uri.query().unwrap_or("").to_owned();
    let r = rt
        .http(parts.method, &path, &query, parts.headers, body)
        .await;
    to_hyper(r)
}

/// A `#[ws]` path: check the caller, answer 101, and run the handler on the upgraded connection.
async fn upgrade(
    rt: &Arc<Runtime>,
    mut req: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<Full<Bytes>> {
    let Some(key) = req
        .headers()
        .get("sec-websocket-key")
        .map(|k| k.as_bytes().to_vec())
    else {
        return to_hyper(crate::Response::new(400, "no Sec-WebSocket-Key"));
    };
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let (handler, cx, params) = match rt.ws_open(&path, &query, req.headers()).await {
        Ok(open) => open,
        Err(refused) => return to_hyper(refused),
    };
    let upgraded = hyper::upgrade::on(&mut req);
    // The handler runs up to its accept; refusing before it is an ordinary HTTP answer.
    let io_tx = match crate::ws::open(handler, cx, params, &query, path).await {
        crate::ws::Opened::Accepted(io_tx) => io_tx,
        crate::ws::Opened::Refused(r) => return to_hyper(r),
    };
    tokio::spawn(async move {
        match upgraded.await {
            Ok(u) => {
                let io: Box<dyn crate::ws::Io> = Box::new(TokioIo::new(u));
                let _ = io_tx.send(io);
            }
            Err(e) => tracing::debug!(error = %e, "a WebSocket upgrade failed"),
        }
    });
    hyper::Response::builder()
        .status(101)
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-accept", crate::ws::accept_key(&key))
        .body(Full::new(Bytes::new()))
        .unwrap_or_else(|_| hyper::Response::new(Full::new(Bytes::new())))
}

fn to_hyper(r: crate::Response) -> hyper::Response<Full<Bytes>> {
    let mut b = hyper::Response::builder().status(r.status);
    for (k, v) in &r.headers {
        b = b.header(k, v);
    }
    b.body(Full::new(r.body))
        .unwrap_or_else(|_| hyper::Response::new(Full::new(Bytes::from_static(b"bad response"))))
}
