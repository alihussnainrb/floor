//! Signed-in WebSockets: a file in `api/` with `#[ws(signed_in)]` (or `can`, `role`, `device`,
//! `public`) serves its path as a WebSocket. The caller is checked as a route's is, before the
//! upgrade; the token comes as `Authorization: Bearer …` or, from a browser (which can't set
//! headers on a WebSocket), as `?access_token=…`.
//!
//! ```ignore
//! #[ws(can = "visits:read")]
//! pub async fn live(cx: Cx, mut socket: Socket) -> Result<()> {
//!     socket.send_json(&json!({ "hello": cx.user()?.sub })).await?;
//!     while let Some(m) = socket.recv().await {
//!         if let Message::Text(t) = m { socket.send_text(t).await?; }
//!     }
//!     Ok(())
//! }
//! ```
//!
//! A handler that takes an [`Upgrade`] instead decides before the upgrade: it reads the query and
//! the caller, then accepts, or returns an error that is the HTTP answer (a 403, a 400):
//!
//! ```ignore
//! #[ws(signed_in)]
//! pub async fn ws(cx: Cx, up: Upgrade) -> Result<()> {
//!     let o: Options = up.query()?;
//!     if !o.lanes.iter().all(|l| cx.can(&format!("lanes:{l}"))) {
//!         return Err(Error::forbidden("not your lanes"));
//!     }
//!     let mut socket = up.accept().await?;
//!     …
//! }
//! ```

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::protocol::Role;

use crate::handler::BoxFuture;
use crate::{Cx, Error, IntoResponse, Result};
use tokio::sync::oneshot;

/// What the socket runs over: the upgraded HTTP connection, or a pipe in tests.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Io for T {}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
}

/// A caller's WebSocket.
pub struct Socket {
    inner: WebSocketStream<Box<dyn Io>>,
    params: Vec<(String, String)>,
    query: String,
}

/// The query without `access_token`, so a handler never sees the caller's token.
pub(crate) fn without_token(query: &str) -> String {
    query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("access_token=") && *p != "access_token")
        .collect::<Vec<_>>()
        .join("&")
}

impl Socket {
    pub(crate) async fn new(
        io: impl Io,
        role: Role,
        params: Vec<(String, String)>,
        query: &str,
    ) -> Self {
        let io: Box<dyn Io> = Box::new(io);
        Self {
            inner: WebSocketStream::from_raw_socket(io, role, None).await,
            params,
            query: without_token(query),
        }
    }

    /// The request's query string (`lanes=1&lanes=2`), without `access_token`.
    pub fn query_string(&self) -> &str {
        &self.query
    }

    /// The query, parsed the way a route's `Query<T>` is (repeated keys fill a `Vec`).
    pub fn query<T: DeserializeOwned>(&self) -> Result<T> {
        crate::handler::parse_query(&self.query)
    }

    /// A path parameter: `id` for `api/rooms/[id]/live.rs`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The next message; None when the caller closed or went away. Pings are answered for you.
    pub async fn recv(&mut self) -> Option<Message> {
        loop {
            match self.inner.next().await? {
                Ok(Frame::Text(t)) => return Some(Message::Text(t.to_string())),
                Ok(Frame::Binary(b)) => return Some(Message::Binary(b.to_vec())),
                Ok(Frame::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    }

    /// The next message as JSON; a message that isn't the type is a 400-kind error.
    pub async fn recv_json<T: DeserializeOwned>(&mut self) -> Option<Result<T>> {
        let m = self.recv().await?;
        let bytes = match &m {
            Message::Text(t) => t.as_bytes(),
            Message::Binary(b) => b.as_slice(),
        };
        Some(
            serde_json::from_slice(bytes)
                .map_err(|e| Error::bad_request(format!("not the message expected: {e}"))),
        )
    }

    pub async fn send(&mut self, m: Message) -> Result<()> {
        let frame = match m {
            Message::Text(t) => Frame::text(t),
            Message::Binary(b) => Frame::binary(b),
        };
        self.inner.send(frame).await.map_err(gone)
    }

    pub async fn send_text(&mut self, t: impl Into<String>) -> Result<()> {
        self.send(Message::Text(t.into())).await
    }

    pub async fn send_json(&mut self, v: &impl Serialize) -> Result<()> {
        self.send(Message::Text(serde_json::to_string(v)?)).await
    }

    /// Closes it (the caller sees a normal close).
    pub async fn close(mut self) {
        let _ = self.inner.close(None).await;
    }
}

fn gone(e: tokio_tungstenite::tungstenite::Error) -> Error {
    Error::Internal(anyhow::anyhow!("the socket is gone: {e}"))
}

/// A WebSocket request not yet upgraded: read its query and the caller, then
/// [`accept`](Self::accept) it, or return an error, which is the HTTP answer instead.
pub struct Upgrade {
    params: Vec<(String, String)>,
    query: String,
    role: Role,
    accept: Option<oneshot::Sender<oneshot::Sender<Box<dyn Io>>>>,
    accepted: Arc<AtomicBool>,
}

impl Upgrade {
    /// A path parameter: `id` for `api/rooms/[id]/live.rs`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The request's query string, without `access_token`.
    pub fn query_string(&self) -> &str {
        &self.query
    }

    /// The query, parsed the way a route's `Query<T>` is (repeated keys fill a `Vec`).
    pub fn query<T: DeserializeOwned>(&self) -> Result<T> {
        crate::handler::parse_query(&self.query)
    }

    /// Answers 101 and gives the socket.
    pub async fn accept(mut self) -> Result<Socket> {
        let ask = self
            .accept
            .take()
            .ok_or_else(|| Error::Internal(anyhow::anyhow!("accepted twice")))?;
        let (io_tx, io_rx) = oneshot::channel();
        self.accepted.store(true, Ordering::Relaxed);
        ask.send(io_tx)
            .map_err(|_| Error::Internal(anyhow::anyhow!("the request went away")))?;
        let io = io_rx
            .await
            .map_err(|_| Error::Internal(anyhow::anyhow!("the upgrade didn't complete")))?;
        Ok(Socket::new(io, self.role, self.params, &self.query).await)
    }
}

/// How a WebSocket request went: accepted (send the upgraded connection here), or refused with
/// this response.
pub(crate) enum Opened {
    Accepted(oneshot::Sender<Box<dyn Io>>),
    Refused(crate::Response),
}

/// Runs `handler` up to its accept or its refusal. After an accept it carries on by itself.
pub(crate) async fn open(
    handler: WsFn,
    cx: Cx,
    params: Vec<(String, String)>,
    query: &str,
    path: String,
) -> Opened {
    let (ask_tx, ask_rx) = oneshot::channel();
    let accepted = Arc::new(AtomicBool::new(false));
    let up = Upgrade {
        params,
        query: without_token(query),
        role: Role::Server,
        accept: Some(ask_tx),
        accepted: accepted.clone(),
    };
    let (done_tx, done_rx) = oneshot::channel();
    tokio::spawn(async move {
        let r = handler(cx, up).await;
        if accepted.load(Ordering::Relaxed) {
            if let Err(e) = &r {
                tracing::warn!(path, error = %e, "a WebSocket handler failed");
            }
            tracing::info!(target: "floor::request", "WS {path} closed");
        }
        let _ = done_tx.send(r);
    });
    tokio::select! {
        Ok(io_tx) = ask_rx => Opened::Accepted(io_tx),
        r = done_rx => Opened::Refused(match r {
            Ok(Err(e)) => e.into_response(),
            // Returned without accepting: nothing to upgrade to.
            Ok(Ok(())) => crate::Response::new(204, ""),
            Err(_) => Error::Internal(anyhow::anyhow!("the WebSocket handler panicked")).into_response(),
        }),
    }
}

pub(crate) type WsFn = Arc<dyn Fn(Cx, Upgrade) -> BoxFuture<Result<()>> + Send + Sync>;

/// What `App::ws` takes: `async fn(Cx, Socket) -> Result<()>` (accepted at once) or
/// `async fn(Cx, Upgrade) -> Result<()>` (it decides).
pub trait WsHandler<A>: Clone + Send + Sync + 'static {
    fn call(self, cx: Cx, up: Upgrade) -> BoxFuture<Result<()>>;
}

impl<F, Fut> WsHandler<Socket> for F
where
    F: Fn(Cx, Socket) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx, up: Upgrade) -> BoxFuture<Result<()>> {
        Box::pin(async move {
            let socket = up.accept().await?;
            self(cx, socket).await
        })
    }
}

impl<F, Fut> WsHandler<Upgrade> for F
where
    F: Fn(Cx, Upgrade) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    fn call(self, cx: Cx, up: Upgrade) -> BoxFuture<Result<()>> {
        Box::pin(self(cx, up))
    }
}

/// `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key`.
pub(crate) fn accept_key(key: &[u8]) -> String {
    tokio_tungstenite::tungstenite::handshake::derive_accept_key(key)
}

/// Whether a request asks to become a WebSocket.
pub(crate) fn is_upgrade(headers: &http::HeaderMap) -> bool {
    let has = |name: http::header::HeaderName, want: &str| {
        headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|v| v.trim().eq_ignore_ascii_case(want))
    };
    has(http::header::CONNECTION, "upgrade") && has(http::header::UPGRADE, "websocket")
}
