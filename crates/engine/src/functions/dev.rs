//! `floor dev` for functions: they run on somebody's machine and get the project's events and
//! make its calls as if they were deployed (docs/functions.md, "While you write them").
//!
//! - One WebSocket (`/v1/functions/dev`) per `floor dev`, opened with a link token. Events go out
//!   on it and their answers come back; the machine signs them with a key of its own.
//! - The function's calls are the bindings', at `/v1/functions/dev/<session>/v1/…` with the same
//!   token: the same rules and rates as on the socket of a deployed one.
//! - The project's deployed functions keep its events unless `floor dev` asks for them. Of several
//!   `floor dev`s, the latest gets them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket};
use axum::http::{Request, header};
use axum::response::{IntoResponse, Response};
use floor::api::{FromDev, ToDev};
use floor_core::Error;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use uuid::Uuid;

use super::deliver::{Answer, Post, answer};
use super::manifest::Manifest;
use super::{Functions, Project, Version, bindings};
use crate::{EngineState, Who};

/// How long a new connection has to say hello.
const HELLO_WITHIN: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(20);
/// Quiet this long, pings included: the machine sleeps or its network went.
const GONE_AFTER: Duration = Duration::from_secs(50);
/// The largest message from the machine: a manifest.
pub(crate) const MAX_MESSAGE: usize = 2 * 1024 * 1024;
/// `floor dev`s one project may have at once.
const MAX_DEVS: usize = 20;

/// One running `floor dev`.
pub(super) struct Dev {
    who: Who,
    /// The machine, for people.
    pub name: String,
    pub takes_events: bool,
    out: mpsc::UnboundedSender<ToDev>,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
    next: AtomicU64,
    bindings: Mutex<Router>,
}

/// A `floor dev` in its project's state.
pub(super) struct Running {
    pub dev: Arc<Dev>,
    /// What it runs; a new one each time it's built again.
    pub version: Arc<Version>,
    /// Whether it was last told that the events come to it.
    pub told: Option<bool>,
}

impl Dev {
    pub fn tell(&self, m: ToDev) {
        // Gone: its connection's end clears up.
        let _ = self.out.send(m);
    }

    pub async fn post(&self, p: Post<'_>, within: Duration) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().expect("dev lock").insert(id, tx);
        let sent = self.out.send(ToDev::Event {
            id,
            handler: p.handler.to_owned(),
            event: p.id.to_owned(),
            kind: p.kind.to_owned(),
            attempt: p.attempt,
            body: String::from_utf8_lossy(&p.body).into_owned(),
        });
        if sent.is_err() {
            self.waiting.lock().expect("dev lock").remove(&id);
            return Answer::Unreachable("floor dev isn't connected any more".into());
        }
        let answered = tokio::time::timeout(within, rx).await;
        self.waiting.lock().expect("dev lock").remove(&id);
        match answered {
            Ok(Ok(a)) => a,
            Ok(Err(_)) => Answer::Failed(None, "floor dev stopped before an answer".into()),
            Err(_) => Answer::Failed(None, format!("no answer within {within:.0?}")),
        }
    }

    fn answered(&self, id: u64, a: Answer) {
        if let Some(tx) = self.waiting.lock().expect("dev lock").remove(&id) {
            let _ = tx.send(a);
        }
    }
}

fn version(who: &Who, manifest: &Value) -> Result<Arc<Version>, String> {
    let manifest = Manifest::parse(&who.project, manifest.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(Version {
        project: who.project.clone(),
        project_id: who.project_id,
        deployment: "dev".into(),
        manifest,
        // The machine signs its events itself.
        secrets: Vec::new(),
    }))
}

impl Functions {
    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Dev>>> {
        self.inner.devs.lock().expect("dev sessions")
    }

    /// `dev` runs `version` from now on.
    fn dev_runs(&self, p: &Arc<Project>, dev: &Arc<Dev>, version: Arc<Version>) {
        self.change(p, |st| {
            match st.devs.iter_mut().find(|r| Arc::ptr_eq(&r.dev, dev)) {
                Some(r) => r.version = version,
                None => st.devs.push(Running {
                    dev: dev.clone(),
                    version,
                    told: None,
                }),
            }
        });
    }

    /// A deleted project's: they're told, and end.
    pub(crate) fn end_devs(&self, project: &str) {
        for d in self
            .sessions()
            .values()
            .filter(|d| d.who.project == project)
        {
            let why = format!("the project {project} was deleted");
            d.tell(ToDev::Refused { why });
        }
    }

    fn dev_over(&self, p: &Arc<Project>, dev: &Arc<Dev>) {
        self.change(p, |st| st.devs.retain(|r| !Arc::ptr_eq(&r.dev, dev)));
    }
}

impl EngineState {
    /// Serves one `floor dev` until its connection ends.
    pub(crate) async fn serve_dev(self, mut socket: WebSocket) {
        let refuse = async |mut socket: WebSocket, why: String| {
            let _ = socket.send(text(&ToDev::Refused { why })).await;
            let _ = socket.send(Message::Close(None)).await;
        };
        let hello = match tokio::time::timeout(HELLO_WITHIN, socket.recv()).await {
            Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<FromDev>(&t),
            _ => return,
        };
        let Ok(FromDev::Hello {
            token,
            name,
            manifest,
            take_events,
        }) = hello
        else {
            refuse(socket, "the first message must be a hello".into()).await;
            return;
        };
        let name: String = name.chars().take(100).collect();
        let begun = async {
            let mut who = self.verify_token(&token)?;
            if !self
                .services()
                .is_project(&who.project, who.project_id)
                .await?
            {
                return Err(format!("the project {} was deleted", who.project));
            }
            let v = version(&who, &manifest)?;
            let session = Uuid::now_v7().simple().to_string();
            who.deployment = Some("dev".into());
            // Like a link's: after a restart of floord its locks are let go too.
            who.link = format!("engine:{}:dev-{session}", self.inner.boot);
            let jwks = self.services().jwks().await?;
            Ok((who, v, session, jwks))
        };
        let (who, first, session, jwks) = match begun.await {
            Ok(b) => b,
            Err(why) => return refuse(socket, why).await,
        };

        let functions = self.functions().clone();
        let p = functions.project_or_new(&who.project);
        let (out, mut outbox) = mpsc::unbounded_channel();
        let dev = Arc::new(Dev {
            bindings: Mutex::new(bindings::router_for(&self, who.clone(), &first)),
            who: who.clone(),
            name,
            takes_events: take_events,
            out,
            waiting: Mutex::default(),
            next: AtomicU64::new(1),
        });
        let full = {
            let mut all = functions.sessions();
            let its = all.values().filter(|d| d.who.project == who.project);
            let full = its.count() >= MAX_DEVS;
            if !full {
                all.insert(session.clone(), dev.clone());
            }
            full
        };
        if full {
            let why = format!("{MAX_DEVS} floor devs already run for {}", who.project);
            return refuse(socket, why).await;
        }
        dev.tell(ToDev::Welcome {
            session: session.clone(),
            jwks,
            issuer: self.services().issuer(),
            deployed: functions.live(&who.project).is_some(),
        });
        functions.dev_runs(&p, &dev, first);
        self.sync_declared(&who.project);
        tracing::info!(project = %who.project, dev = %dev.name, take_events, "floor dev runs a project's functions");

        let (mut sink, mut stream) = socket.split();
        let writes = async {
            let mut ping = tokio::time::interval(PING_EVERY);
            loop {
                let (m, last) = tokio::select! {
                    m = outbox.recv() => match m {
                        // In the middle of things: the project was deleted.
                        Some(m) => (text(&m), matches!(m, ToDev::Refused { .. })),
                        None => break,
                    },
                    _ = ping.tick() => (Message::Ping(bytes::Bytes::new()), false),
                };
                if sink.send(m).await.is_err() || last {
                    break;
                }
            }
        };
        let reads = async {
            let mut heard = Instant::now();
            loop {
                let m = match tokio::time::timeout_at(heard + GONE_AFTER, stream.next()).await {
                    Ok(Some(Ok(m))) => m,
                    _ => break,
                };
                heard = Instant::now();
                let t = match m {
                    Message::Text(t) => t,
                    Message::Close(_) => break,
                    _ => continue,
                };
                match serde_json::from_str::<FromDev>(&t) {
                    Ok(FromDev::Answer { id, status, body }) => {
                        dev.answered(id, answer(status, body));
                    }
                    Ok(FromDev::NotRunning { id, why }) => {
                        dev.answered(id, Answer::Unreachable(why));
                    }
                    Ok(FromDev::Manifest { manifest }) => match version(&who, &manifest) {
                        Ok(v) => {
                            *dev.bindings.lock().expect("dev lock") =
                                bindings::router_for(&self, who.clone(), &v);
                            functions.dev_runs(&p, &dev, v);
                            self.sync_declared(&who.project);
                        }
                        Err(why) => dev.tell(ToDev::BadManifest { why }),
                    },
                    // A newer CLI may say more than this floord knows.
                    Ok(FromDev::Hello { .. }) | Err(_) => {}
                }
            }
        };
        tokio::select! {
            () = writes => {}
            () = reads => {}
        }

        functions.sessions().remove(&session);
        functions.dev_over(&p, &dev);
        // What it hadn't answered is tried again, by whoever gets the events now.
        dev.waiting.lock().expect("dev lock").clear();
        self.sync_declared(&who.project);
        self.services().link_closed(&who).await;
        tracing::info!(project = %who.project, dev = %dev.name, "floor dev stopped");
    }

    /// A call to Floor by functions that run in `floor dev`.
    pub(crate) async fn dev_call(&self, session: &str, mut req: Request<Body>) -> Response {
        let token = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        let who = match token.map(|t| self.verify_token(t)) {
            Some(Ok(w)) => w,
            _ => return Error::Unauthorized.into_response(),
        };
        let dev = self.functions().sessions().get(session).cloned();
        let Some(dev) = dev.filter(|d| d.who.project_id == who.project_id) else {
            return Error::conflict("this floor dev isn't connected any more").into_response();
        };
        // The path as it was sent: a key in it may have a `%2F`.
        let mine = format!("/functions/dev/{session}");
        let rest = req.uri().path_and_query().map(|p| p.as_str());
        let rest = rest.and_then(|p| p.split_once(&mine)).map(|(_, r)| r);
        let Some(uri) = rest.and_then(|r| r.parse().ok()) else {
            return Error::invalid("the call's path").into_response();
        };
        *req.uri_mut() = uri;
        // What this route found in the path isn't the inner one's.
        req.extensions_mut().clear();
        let mut router = dev.bindings.lock().expect("dev lock").clone();
        match tower_service::Service::call(&mut router, req).await {
            Ok(r) => r,
            Err(e) => match e {},
        }
    }
}

fn text(m: &ToDev) -> Message {
    Message::Text(serde_json::to_string(m).expect("it's plain data").into())
}
