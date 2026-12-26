//! One event over HTTP to a function's instance, signed, and what its answer means
//! (docs/functions.md, "Events").

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::http::{Request, Uri, header};
use bytes::{Bytes, BytesMut};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::{BodyExt, Full};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use sha2::Sha256;
use time::OffsetDateTime;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use uuid::Uuid;

/// How much of an answer is read: enough for its reason.
const MAX_ANSWER: usize = 1024;
/// A connection unused this long is closed: sooner than servers close theirs (Node after 5 s), so
/// an event isn't sent on one that's just closing.
const POOL_IDLE: Duration = Duration::from_secs(4);

/// Where an instance serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upstream {
    Unix(PathBuf),
    Tcp(SocketAddr),
}

trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// A connection to an instance, whichever way it goes.
pub struct Io(Box<dyn Duplex>);

impl AsyncRead for Io {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Connection for Io {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

/// Connects to its instance whatever the URI says.
#[derive(Clone)]
struct Connector(Upstream);

impl tower_service::Service<Uri> for Connector {
    type Response = TokioIo<Io>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let to = self.0.clone();
        Box::pin(async move {
            Ok(TokioIo::new(Io(match to {
                #[cfg(unix)]
                Upstream::Unix(path) => Box::new(floor_core::uds::connect(&path).await?),
                #[cfg(not(unix))]
                Upstream::Unix(_) => return Err(io::ErrorKind::Unsupported.into()),
                Upstream::Tcp(addr) => {
                    let s = tokio::net::TcpStream::connect(addr).await?;
                    let _ = s.set_nodelay(true);
                    Box::new(s)
                }
            })))
        })
    }
}

/// Connections to one instance, kept between events.
#[derive(Clone)]
pub(super) struct Http {
    to: Upstream,
    client: Client<Connector, Full<Bytes>>,
}

/// An event as it goes out.
pub(super) struct Post<'a> {
    pub handler: &'a str,
    pub id: &'a str,
    pub kind: &'a str,
    pub attempt: u32,
    /// Which call this is, for what it prints ([`super::calls::HEADER`]).
    pub call: Option<Uuid>,
    pub body: Bytes,
}

/// What came of a delivery.
#[derive(Debug)]
pub(super) enum Answer {
    Done,
    /// 429, 5xx, no answer in time, or the connection dropped: worth another try.
    Failed(Option<u16>, String),
    /// Any other answer: the function doesn't want this event, now or later.
    Rejected(u16, String),
    /// Nothing listens there: the event never reached the function.
    Unreachable(String),
}

/// `t=<unix>,v1=<hex>`: HMAC-SHA256 over the time, everything that says which event this is, and
/// the body, one per line. With the body alone, a captured event could be sent again under a new
/// id, or to another handler. One `v1` per secret while one replaces another.
pub(super) fn sign(secrets: &[String], t: i64, p: &Post<'_>) -> String {
    let head = format!("{t}\n{}\n{}\n{}\n{}\n", p.id, p.handler, p.kind, p.attempt);
    let mut out = format!("t={t}");
    for secret in secrets {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
            .expect("HMAC takes any key length");
        mac.update(head.as_bytes());
        mac.update(&p.body);
        out.push_str(",v1=");
        out.push_str(&hex::encode(mac.finalize().into_bytes()));
    }
    out
}

impl Http {
    pub fn new(to: Upstream) -> Self {
        Self {
            client: Client::builder(TokioExecutor::new())
                .pool_timer(TokioTimer::new())
                .pool_idle_timeout(POOL_IDLE)
                .build(Connector(to.clone())),
            to,
        }
    }

    pub fn to(&self) -> &Upstream {
        &self.to
    }

    pub async fn post(&self, p: Post<'_>, secrets: &[String], within: Duration) -> Answer {
        let signature = sign(secrets, OffsetDateTime::now_utc().unix_timestamp(), &p);
        let mut req = Request::post(format!("http://function/_floor/events/{}", p.handler))
            .header(header::CONTENT_TYPE, "application/json")
            .header("floor-event-id", p.id)
            .header("floor-event-type", p.kind)
            .header("floor-attempt", p.attempt)
            .header("floor-signature", signature);
        if let Some(call) = p.call {
            req = req.header(super::calls::HEADER, call.to_string());
        }
        let req = match req.body(Full::new(p.body)) {
            Ok(r) => r,
            Err(e) => return Answer::Rejected(0, format!("the event can't be sent: {e}")),
        };
        let answered = tokio::time::timeout(within, async {
            let res = self.client.request(req).await?;
            let status = res.status();
            Ok::<_, hyper_util::client::legacy::Error>((status, start_of(res.into_body()).await))
        })
        .await;
        match answered {
            Err(_) => Answer::Failed(None, format!("no answer within {within:.0?}")),
            Ok(Err(e)) if e.is_connect() => Answer::Unreachable(format!(
                "nothing answers there: {}",
                std::error::Error::source(&e).map_or_else(|| e.to_string(), ToString::to_string)
            )),
            Ok(Err(_)) => Answer::Failed(None, "the connection dropped before an answer".into()),
            Ok(Ok((status, body))) => answer(status.as_u16(), body),
        }
    }
}

/// What a function's answer means for the event.
pub(super) fn answer(status: u16, body: String) -> Answer {
    let body = reason(body);
    match status {
        200..300 => Answer::Done,
        429 | 500.. => Answer::Failed(Some(status), body),
        _ => Answer::Rejected(status, body),
    }
}

/// What a failure's answer says: the message of the framework's `{ "error": { code, message } }`,
/// or the answer as it is.
fn reason(body: String) -> String {
    let said: Option<String> = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned));
    said.unwrap_or(body)
}

/// The answer's first [`MAX_ANSWER`] bytes as text; the rest is left unread.
async fn start_of(mut body: hyper::body::Incoming) -> String {
    let mut got = BytesMut::new();
    while got.len() < MAX_ANSWER
        && let Some(Ok(frame)) = body.frame().await
    {
        if let Ok(data) = frame.into_data() {
            got.extend_from_slice(&data[..data.len().min(MAX_ANSWER - got.len())]);
        }
    }
    String::from_utf8_lossy(&got).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &'static str) -> Post<'static> {
        Post {
            handler: "mqtt.events",
            id,
            kind: "mqtt.message",
            attempt: 1,
            call: None,
            body: Bytes::from_static(br#"{"topic":"gate/dev-1/events"}"#),
        }
    }

    #[test]
    fn signs_as_the_framework_checks() {
        // The same vector as sdk-functions/test/signature.test.ts.
        assert_eq!(
            sign(&["whsec_test".into()], 1_700_000_000, &event("evt_1")),
            "t=1700000000,v1=c5609865e695abb940b1e010f2cc5a19e97ba4cc98a4b79acb83c7bfcb616816"
        );
    }

    #[test]
    fn a_failure_is_told_by_its_message() {
        let of = |s: &str| reason(s.to_owned());
        let body = r#"{"error":{"code":"bad_event","message":"lane 9 doesn't exist"}}"#;
        assert_eq!(of(body), "lane 9 doesn't exist");
        assert_eq!(of("gone wrong"), "gone wrong");
        assert_eq!(of(r#"{"ok":false}"#), r#"{"ok":false}"#);
    }

    #[test]
    fn one_signature_per_secret() {
        let one = sign(&["one".into()], 1_734_600_000, &event("evt_1"));
        let both = sign(
            &["one".into(), "two".into()],
            1_734_600_000,
            &event("evt_1"),
        );
        assert!(both.starts_with(&one));
        assert_eq!(both.matches(",v1=").count(), 2);
        assert_ne!(one, sign(&["one".into()], 1_734_600_000, &event("evt_2")));
    }
}
