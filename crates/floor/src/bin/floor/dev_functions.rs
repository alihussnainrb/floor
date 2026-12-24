//! `floor dev` for functions (docs/functions.md): they run here as Floor runs them, and Floor's
//! side of it comes through a tunnel. Events arrive on a WebSocket and are posted to the local
//! server, signed with a key made for this run; what the functions ask of Floor goes to a local
//! address and on to floord with the link token, which the functions never see.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use floor::api::{FromDev, ToDev};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

/// How long an event waits here while the functions are started again.
const START_WAIT: Duration = Duration::from_secs(20);
/// How long a call waits here while the connection to Floor is made again.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// floord pings every 20 seconds: quiet for longer, the connection is gone.
const QUIET: Duration = Duration::from_secs(50);
const MAX_RETRY: Duration = Duration::from_secs(15);
/// How much of an answer goes back: enough for its reason.
const MAX_ANSWER: usize = 1024;
/// The bindings' own limit is 4 MiB.
const MAX_CALL: usize = 5 * 1024 * 1024;

struct Inner {
    /// floord's API, e.g. `https://app.usefloor.dev`.
    endpoint: String,
    token: String,
    name: String,
    take_events: bool,
    /// Where the functions serve.
    port: u16,
    event_secret: String,
    /// In the local address of the calls: without it, any page open in a browser here could
    /// make them.
    path_secret: String,
    /// What's built now.
    manifest: watch::Sender<Value>,
    /// The functions answer.
    up: watch::Sender<bool>,
    /// The session, while connected.
    session: watch::Sender<Option<String>>,
    floor: reqwest::Client,
    local: reqwest::Client,
}

/// The connection to Floor, for as long as `floor dev` runs.
pub struct Tunnel {
    inner: Arc<Inner>,
    calls: std::net::SocketAddr,
    jwks: Value,
    issuer: String,
}

pub struct Start<'a> {
    pub endpoint: &'a str,
    /// A link token of the project's.
    pub token: String,
    /// This machine, for the others on the project.
    pub name: String,
    pub take_events: bool,
    pub port: u16,
    pub manifest: Value,
}

fn random() -> anyhow::Result<String> {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    Ok(hex::encode(b))
}

impl Tunnel {
    /// Connects, or says why Floor won't have it.
    pub async fn start(s: Start<'_>) -> anyhow::Result<Self> {
        let inner = Arc::new(Inner {
            endpoint: s.endpoint.trim_end_matches('/').to_owned(),
            token: s.token,
            name: s.name,
            take_events: s.take_events,
            port: s.port,
            event_secret: random()?,
            path_secret: random()?,
            manifest: watch::Sender::new(s.manifest),
            up: watch::Sender::new(false),
            session: watch::Sender::new(None),
            floor: reqwest::Client::builder()
                .timeout(Duration::from_secs(35))
                .build()?,
            // Never through a proxy: it's this machine.
            local: reqwest::Client::builder().no_proxy().build()?,
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let calls = listener.local_addr()?;
        let app = axum::Router::new()
            .fallback(call)
            .layer(DefaultBodyLimit::max(MAX_CALL))
            .with_state(inner.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let first = connect(&inner).await?;
        let (jwks, issuer, deployed) = (first.jwks.clone(), first.issuer.clone(), first.deployed);
        tokio::spawn(run(inner.clone(), first));
        if deployed && !inner.take_events {
            println!(
                "The project's deployed functions keep its events: `floor dev --events` brings them here while it runs.\n"
            );
        }
        Ok(Self {
            inner,
            calls,
            jwks,
            issuer,
        })
    }

    /// The functions were built again.
    pub fn built(&self, manifest: Value) {
        self.inner.manifest.send_if_modified(|m| {
            let new = *m != manifest;
            *m = manifest;
            new
        });
    }

    /// Whether the functions answer; events wait while they don't.
    pub fn up(&self, up: bool) {
        self.inner.up.send_replace(up);
    }

    /// What Floor would start the functions with.
    pub fn env(&self, project: &str) -> Vec<(&'static str, String)> {
        let (i, at) = (&self.inner, self.calls);
        vec![
            ("FLOOR_LISTEN", format!("127.0.0.1:{}", i.port)),
            ("FLOOR_PROJECT", project.to_owned()),
            ("FLOOR_ENV", "development".into()),
            ("FLOOR_DEPLOYMENT", "dev".into()),
            ("FLOOR_ISSUER", self.issuer.clone()),
            ("FLOOR_JWKS", self.jwks.to_string()),
            ("FLOOR_EVENT_SECRET", i.event_secret.clone()),
            ("FLOOR_BINDINGS", format!("http://{at}/{}", i.path_secret)),
        ]
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A connection that was welcomed.
struct Connected {
    ws: Socket,
    /// Its hello had the manifest that's current as of this.
    manifest: watch::Receiver<Value>,
    session: String,
    jwks: Value,
    issuer: String,
    deployed: bool,
}

fn frame(m: &FromDev) -> Message {
    Message::Text(serde_json::to_string(m).expect("it's plain data").into())
}

async fn connect(i: &Inner) -> anyhow::Result<Connected> {
    let url = i
        .endpoint
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1)
        + "/v1/functions/dev";
    let open = async {
        let (mut ws, _) = tokio_tungstenite::connect_async(&url)
            .await
            .map_err(|e| match e {
                WsError::Http(r) if r.status() == 404 => {
                    anyhow::anyhow!("this Floor is too old for `floor dev` with functions")
                }
                e => anyhow::anyhow!("connecting to {url}: {e}"),
            })?;
        let mut manifest = i.manifest.subscribe();
        let hello = FromDev::Hello {
            token: i.token.clone(),
            name: i.name.clone(),
            manifest: manifest.borrow_and_update().clone(),
            take_events: i.take_events,
        };
        ws.send(frame(&hello)).await?;
        loop {
            let m = ws.next().await.context("Floor closed the connection")??;
            let Message::Text(t) = m else { continue };
            match serde_json::from_str(&t).context("Floor's answer")? {
                ToDev::Welcome {
                    session,
                    jwks,
                    issuer,
                    deployed,
                } => {
                    return Ok(Connected {
                        ws,
                        manifest,
                        session,
                        jwks,
                        issuer,
                        deployed,
                    });
                }
                ToDev::Refused { why } => bail!("Floor refused: {why}"),
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(15), open)
        .await
        .context("Floor didn't answer in time")?
}

/// Keeps the connection, and makes it again when it's lost.
async fn run(i: Arc<Inner>, mut c: Connected) {
    loop {
        i.session.send_replace(Some(c.session.clone()));
        let why = serve(&i, c).await;
        i.session.send_replace(None);
        println!("✗ lost the connection to Floor ({why}): trying again");
        let mut wait = Duration::from_secs(1);
        let mut last = String::new();
        c = loop {
            tokio::time::sleep(wait).await;
            match connect(&i).await {
                Ok(c) => break c,
                Err(e) => {
                    let e = format!("{e:#}");
                    if e != last {
                        println!("✗ {e}");
                        last = e;
                    }
                }
            }
            wait = (wait * 2).min(MAX_RETRY);
        };
        println!("✓ connected to Floor again");
    }
}

/// Until the connection ends: why it did.
async fn serve(i: &Arc<Inner>, mut c: Connected) -> String {
    let (answers, mut answered) = mpsc::unbounded_channel::<FromDev>();
    let mut heard = tokio::time::Instant::now();
    let mut here = None;
    loop {
        let m = tokio::select! {
            m = tokio::time::timeout_at(heard + QUIET, c.ws.next()) => m,
            Some(a) = answered.recv() => {
                if let Err(e) = c.ws.send(frame(&a)).await {
                    return e.to_string();
                }
                continue;
            }
            Ok(()) = c.manifest.changed() => {
                let manifest = c.manifest.borrow_and_update().clone();
                if let Err(e) = c.ws.send(frame(&FromDev::Manifest { manifest })).await {
                    return e.to_string();
                }
                continue;
            }
        };
        let t = match m {
            Err(_) => return "nothing came from it for a while".into(),
            Ok(None) => return "it closed".into(),
            Ok(Some(Err(e))) => return e.to_string(),
            Ok(Some(Ok(Message::Text(t)))) => t,
            // A ping is answered when the socket is next read.
            Ok(Some(Ok(_))) => {
                heard = tokio::time::Instant::now();
                continue;
            }
        };
        heard = tokio::time::Instant::now();
        // A newer floord may say more than this CLI knows.
        let Ok(m) = serde_json::from_str::<ToDev>(&t) else {
            continue;
        };
        match m {
            ToDev::Event {
                id,
                handler,
                event,
                kind,
                attempt,
                body,
            } => {
                let (i, answers) = (i.clone(), answers.clone());
                let e = Event {
                    handler,
                    id: event,
                    kind,
                    attempt: attempt.to_string(),
                    body,
                };
                tokio::spawn(async move {
                    let _ = answers.send(match i.deliver(&e).await {
                        Ok((status, body)) => {
                            if !(200..300).contains(&status) {
                                println!("✗ {} answered {status}: {}", e.handler, reason(&body));
                            }
                            FromDev::Answer { id, status, body }
                        }
                        Err(why) => FromDev::NotRunning { id, why },
                    });
                });
            }
            ToDev::Events { here: now } => {
                match (here, now) {
                    (_, true) => println!("Floor sends the project's events here."),
                    (Some(true), false) => println!(
                        "The project's events go to its deployed functions now, or to a newer `floor dev`."
                    ),
                    _ => {}
                }
                here = Some(now);
            }
            ToDev::BadManifest { why } => {
                println!("✗ Floor didn't take the new build: {why}");
            }
            ToDev::Refused { why } => return why,
            ToDev::Welcome { .. } => {}
        }
    }
}

struct Event {
    handler: String,
    id: String,
    kind: String,
    attempt: String,
    body: String,
}

/// As floord signs a deployed function's events: over the time, everything that says which event
/// it is, and the body.
fn sign(secret: &str, t: i64, e: &Event) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .expect("HMAC takes any key length");
    let (id, handler, kind, attempt) = (&e.id, &e.handler, &e.kind, &e.attempt);
    mac.update(format!("{t}\n{id}\n{handler}\n{kind}\n{attempt}\n").as_bytes());
    mac.update(e.body.as_bytes());
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

impl Inner {
    /// Posts one event to the functions: their status and the start of what they said, or why it
    /// didn't reach them.
    async fn deliver(&self, e: &Event) -> Result<(u16, String), String> {
        let mut up = self.up.subscribe();
        let waited = tokio::time::timeout(START_WAIT, up.wait_for(|up| *up)).await;
        let runs = waited.is_ok_and(|w| w.is_ok());
        if !runs {
            return Err("the functions aren't running in floor dev".into());
        }
        let t = time::OffsetDateTime::now_utc().unix_timestamp();
        let url = format!("http://127.0.0.1:{}/_floor/events/{}", self.port, e.handler);
        let sent = self
            .local
            .post(url)
            .header(header::CONTENT_TYPE, "application/json")
            .header("floor-event-id", &e.id)
            .header("floor-event-type", &e.kind)
            .header("floor-attempt", &e.attempt)
            .header("floor-signature", sign(&self.event_secret, t, e))
            .body(e.body.clone())
            .send()
            .await;
        let mut res = match sent {
            Ok(r) => r,
            Err(e) if e.is_connect() => return Err("nothing answers in floor dev".into()),
            Err(_) => return Ok((502, "the connection dropped before an answer".into())),
        };
        let status = res.status().as_u16();
        let mut said = Vec::new();
        while said.len() < MAX_ANSWER
            && let Ok(Some(b)) = res.chunk().await
        {
            said.extend_from_slice(&b[..b.len().min(MAX_ANSWER - said.len())]);
        }
        Ok((status, String::from_utf8_lossy(&said).into_owned()))
    }
}

/// What a failure's answer says: the message of `{ "error": { code, message } }`, or the answer
/// as it is.
fn reason(body: &str) -> String {
    let said: Option<String> = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned));
    said.unwrap_or_else(|| body.trim().to_owned())
}

/// `{ "error": … }`, as the bindings say it.
fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    let retryable = status.is_server_error();
    let e = json!({ "code": code, "message": message, "retryable": retryable });
    (status, axum::Json(json!({ "error": e }))).into_response()
}

/// A call of the functions' to Floor, passed on.
async fn call(
    State(i): State<Arc<Inner>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path_and_query().map_or("", |p| p.as_str());
    let its = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(i.path_secret.as_str()))
        .filter(|p| p.starts_with("/v1/"));
    let Some(path) = its else {
        return refusal(StatusCode::NOT_FOUND, "no_such_call", "not FLOOR_BINDINGS");
    };
    let mut session = i.session.subscribe();
    let waited = tokio::time::timeout(CONNECT_WAIT, session.wait_for(Option::is_some)).await;
    let Some(session) = waited.ok().and_then(Result::ok).and_then(|s| s.clone()) else {
        let why = "floor dev isn't connected to Floor";
        return refusal(StatusCode::SERVICE_UNAVAILABLE, "unavailable", why);
    };
    let url = format!("{}/v1/functions/dev/{session}{path}", i.endpoint);
    let mut req = i.floor.request(method, url).bearer_auth(&i.token);
    if let Some(t) = headers.get(header::CONTENT_TYPE) {
        req = req.header(header::CONTENT_TYPE, t);
    }
    let answer = async {
        let r = req.body(body).send().await?;
        let (status, kind) = (r.status(), r.headers().get(header::CONTENT_TYPE).cloned());
        reqwest::Result::Ok((status, kind, r.bytes().await?))
    };
    match answer.await {
        Ok((status, kind, body)) => {
            let mut res = (status, body).into_response();
            res.headers_mut().remove(header::CONTENT_TYPE);
            if let Some(k) = kind {
                res.headers_mut().insert(header::CONTENT_TYPE, k);
            }
            res
        }
        Err(e) => refusal(
            StatusCode::BAD_GATEWAY,
            "bindings_unreachable",
            &format!("can't reach Floor: {}", e.without_url()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpStream;
    use tokio_tungstenite::WebSocketStream;

    #[test]
    fn signs_as_the_framework_checks() {
        // The same vector as sdk-functions/test/signature.test.ts.
        let e = Event {
            handler: "mqtt.events".into(),
            id: "evt_1".into(),
            kind: "mqtt.message".into(),
            attempt: "1".into(),
            body: r#"{"topic":"gate/dev-1/events"}"#.into(),
        };
        assert_eq!(
            sign("whsec_test", 1_700_000_000, &e),
            "t=1700000000,v1=c5609865e695abb940b1e010f2cc5a19e97ba4cc98a4b79acb83c7bfcb616816"
        );
    }

    /// The local address passes on only what has this run's secret in it.
    #[tokio::test]
    async fn only_the_functions_can_call_floor() {
        let i = Arc::new(Inner {
            endpoint: "http://127.0.0.1:9".into(),
            token: "fl1_x".into(),
            name: "laptop".into(),
            take_events: false,
            port: 1,
            event_secret: "s".into(),
            path_secret: "secret".into(),
            manifest: watch::Sender::new(Value::Null),
            up: watch::Sender::new(false),
            session: watch::Sender::new(Some("one".into())),
            floor: reqwest::Client::builder().no_proxy().build().unwrap(),
            local: reqwest::Client::new(),
        });
        let get = async |path: &'static str| {
            let uri = Uri::from_static(path);
            let r = call(
                State(i.clone()),
                Method::GET,
                uri,
                HeaderMap::new(),
                Bytes::new(),
            );
            r.await.status().as_u16()
        };
        for path in [
            "/v1/jwks",
            "/other/v1/jwks",
            "/secret/healthz",
            "/secretv1/",
        ] {
            assert_eq!(get(path).await, 404, "{path}");
        }
        // Passed on, to a Floor that isn't there.
        assert_eq!(get("/secret/v1/jwks").await, 502);
    }

    /// floord's side, as far as a test needs it: takes one `floor dev` and welcomes it.
    async fn welcomed(at: &tokio::net::TcpListener) -> (WebSocketStream<TcpStream>, Value, bool) {
        let (s, _) = at.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
        let FromDev::Hello {
            token,
            manifest,
            take_events,
            ..
        } = heard(&mut ws).await
        else {
            panic!("no hello");
        };
        assert_eq!(token, "fl1_x");
        let welcome = ToDev::Welcome {
            session: "one".into(),
            jwks: json!({ "keys": [] }),
            issuer: "https://floor.test".into(),
            deployed: false,
        };
        say(&mut ws, &welcome).await;
        (ws, manifest, take_events)
    }

    async fn say(ws: &mut WebSocketStream<TcpStream>, m: &ToDev) {
        let m = serde_json::to_string(m).unwrap();
        ws.send(Message::Text(m.into())).await.unwrap();
    }

    async fn heard(ws: &mut WebSocketStream<TcpStream>) -> FromDev {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await;
        let Message::Text(t) = m.expect("nothing was said").unwrap().unwrap() else {
            panic!("not text");
        };
        serde_json::from_str(&t).unwrap()
    }

    #[tokio::test]
    async fn events_wait_for_the_functions_and_a_lost_connection_is_made_again() {
        // The functions: they say what they got.
        let app = axum::Router::new().route(
            "/_floor/events/{name}",
            axum::routing::post(async |h: HeaderMap, body: String| {
                let sent = h["floor-signature"].to_str().unwrap().starts_with("t=");
                let id = h["floor-event-id"].to_str().unwrap();
                (StatusCode::ACCEPTED, format!("{id} {body} {sent}"))
            }),
        );
        let local = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = local.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(local, app).await });

        let floord = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", floord.local_addr().unwrap());
        let start = Tunnel::start(Start {
            endpoint: &endpoint,
            token: "fl1_x".into(),
            name: "laptop".into(),
            take_events: true,
            port,
            manifest: json!({ "build": 1 }),
        });
        let (tunnel, (mut ws, manifest, takes)) = tokio::join!(start, welcomed(&floord));
        let tunnel = tunnel.unwrap();
        assert_eq!((manifest, takes), (json!({ "build": 1 }), true));
        let env = tunnel.env("shop");
        assert!(env.contains(&("FLOOR_ISSUER", "https://floor.test".into())));

        // Sent before they run: answered once they do.
        let event = ToDev::Event {
            id: 7,
            handler: "mqtt.events".into(),
            event: "evt_1".into(),
            kind: "mqtt.message".into(),
            attempt: 1,
            body: "{}".into(),
        };
        say(&mut ws, &event).await;
        // Built again meanwhile: Floor hears of it, but not of the same build twice.
        tunnel.built(json!({ "build": 1 }));
        tunnel.built(json!({ "build": 2 }));
        let FromDev::Manifest { manifest } = heard(&mut ws).await else {
            panic!("no manifest");
        };
        assert_eq!(manifest, json!({ "build": 2 }));
        tunnel.up(true);
        let FromDev::Answer { id, status, body } = heard(&mut ws).await else {
            panic!("no answer");
        };
        assert_eq!((id, status, body.as_str()), (7, 202, "evt_1 {} true"));

        drop(ws);
        let (_ws, manifest, _) = welcomed(&floord).await;
        assert_eq!(manifest, json!({ "build": 2 }));
    }
}
