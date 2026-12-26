//! Requests to a project's functions (docs/functions.md, "Requests from callers"): the instance
//! that serves them may have to start first, and mustn't stop while it's answering.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderName, HeaderValue, Response, StatusCode, Uri, header};
use hyper::body::{Body, Frame, SizeHint};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use tokio::time::Sleep;
use uuid::Uuid;

use crate::proxy::{BoxError, ProxyBody};

/// How long one request may take, streaming its answer included, whatever its function asks for.
pub const LONGEST: Duration = Duration::from_secs(300);
/// A connection unused this long is closed: sooner than servers close theirs (Node after 5 s), so
/// a request isn't sent on one that's just closing.
const POOL_IDLE: Duration = Duration::from_secs(4);

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who runs functions for the gateway's routes (floor-functions).
pub trait Functions: Send + Sync + 'static {
    /// The instance that serves this route, started first when none runs.
    fn open<'a>(&'a self, route: Uuid, asked: Asked<'a>) -> BoxFut<'a, Result<Open, Refused>>;
}

/// What a request is, for the project's calls.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked<'a> {
    pub method: &'a str,
    /// Without its query, which may have secrets in it.
    pub path: &'a str,
    /// Its bearer token.
    pub token: Option<&'a str>,
    /// Its `User-Agent`.
    pub agent: Option<&'a str>,
}

impl<'a> Asked<'a> {
    pub(crate) fn of<B>(req: &'a http::Request<B>) -> Self {
        let header = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
        Self {
            method: req.method().as_str(),
            path: req.uri().path(),
            token: header(header::AUTHORIZATION).and_then(|v| {
                let (scheme, token) = v.split_once(' ')?;
                scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
            }),
            agent: header(header::USER_AGENT),
        }
    }
}

/// A running instance, for one request.
pub struct Open {
    pub socket: PathBuf,
    /// How long it may take to start answering.
    pub within: Duration,
    /// What tells the instance which call this is, for what it prints.
    pub header: Option<(HeaderName, HeaderValue)>,
    /// Kept until the answer is all sent.
    pub hold: Box<dyn Hold>,
}

/// A request at its instance. Dropped before it's told of an answer, the caller left.
pub trait Hold: Send {
    /// The function answers with this. The rest of the answer may still come.
    fn answered(&mut self, status: StatusCode);

    /// It didn't answer, or not to the end; the caller gets this status, if it's not too late.
    fn failed(&mut self, status: StatusCode, why: &str);
}

/// Why a request doesn't get to its function. The caller sees this, so it says nothing of the
/// project's own business (its limits, why its code doesn't start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
    pub retry_after: Option<u32>,
}

impl Refused {
    pub(crate) fn answer(&self) -> Response<ProxyBody> {
        let body = serde_json::json!({ "error": { "code": self.code, "message": self.message } });
        let mut r = Response::new(crate::proxy::full(body.to_string()));
        *r.status_mut() = self.status;
        let headers = r.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(secs) = self.retry_after {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        r
    }

    pub(crate) fn unavailable() -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "unavailable",
            message: "This service isn't available right now. Try again in a moment.",
            retry_after: Some(2),
        }
    }
}

pub(crate) type SharedFunctions = Arc<dyn Functions>;
pub(crate) type InstanceClient = Client<Sockets, ProxyBody>;

/// A client for instances' sockets, which keeps connections between requests. Whose is in the
/// URI ([`authority`]).
pub(crate) fn client() -> InstanceClient {
    Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(POOL_IDLE)
        .pool_max_idle_per_host(32)
        .build(Sockets)
}

/// A socket's path as a URI's authority.
pub(crate) fn authority(socket: &std::path::Path) -> String {
    let mut s = String::new();
    for b in socket.as_os_str().as_encoded_bytes() {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[cfg(unix)]
fn socket_of(uri: &Uri) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;

    let hex = uri.host()?.as_bytes();
    let digit = |b: u8| char::from(b).to_digit(16);
    let bytes: Option<Vec<u8>> = hex
        .chunks(2)
        .map(|p| Some((digit(*p.first()?)? * 16 + digit(*p.get(1)?)?) as u8))
        .collect();
    Some(std::ffi::OsString::from_vec(bytes?).into())
}

#[derive(Clone)]
pub(crate) struct Sockets;

impl tower::Service<Uri> for Sockets {
    #[cfg(unix)]
    type Response = hyper_util::rt::TokioIo<tokio::net::UnixStream>;
    #[cfg(not(unix))]
    type Response = hyper_util::rt::TokioIo<tokio::net::TcpStream>;
    type Error = std::io::Error;
    type Future = BoxFut<'static, std::io::Result<Self::Response>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    #[cfg(unix)]
    fn call(&mut self, to: Uri) -> Self::Future {
        Box::pin(async move {
            let path = socket_of(&to).ok_or(std::io::ErrorKind::InvalidInput)?;
            let s = floor_core::uds::connect(&path).await?;
            Ok(hyper_util::rt::TokioIo::new(s))
        })
    }

    #[cfg(not(unix))]
    fn call(&mut self, _: Uri) -> Self::Future {
        Box::pin(async { Err(std::io::ErrorKind::Unsupported.into()) })
    }
}

/// An answer from an instance: it's in use until this is all sent, or dropped, or took too long.
pub(crate) struct HeldBody {
    inner: ProxyBody,
    hold: Option<Box<dyn Hold>>,
    status: StatusCode,
    until: Pin<Box<Sleep>>,
}

impl HeldBody {
    pub fn new(
        inner: ProxyBody,
        status: StatusCode,
        hold: Box<dyn Hold>,
        until: tokio::time::Instant,
    ) -> Self {
        Self {
            inner,
            status,
            hold: Some(hold),
            until: Box::pin(tokio::time::sleep_until(until)),
        }
    }

    /// The answer ends before it was all there.
    fn cut(&mut self, why: &str) {
        if let Some(mut h) = self.hold.take() {
            h.failed(self.status, why);
        }
    }
}

impl Body for HeldBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        if this.until.as_mut().poll(cx).is_ready() {
            this.cut("its answer took too long");
            return Poll::Ready(Some(Err("the function took too long".into())));
        }
        let poll = Pin::new(&mut this.inner).poll_frame(cx);
        match poll {
            Poll::Ready(None) => this.hold = None,
            Poll::Ready(Some(Err(_))) => this.cut("it stopped before its answer was all sent"),
            _ => {}
        }
        poll
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_sockets_path_goes_through_a_uri() {
        let path = PathBuf::from("/run/floorfn/12/sock/fn.sock");
        let uri: Uri = format!("http://{}/api/x?y=1", authority(&path))
            .parse()
            .unwrap();
        assert_eq!(socket_of(&uri), Some(path));
        assert_eq!(uri.path_and_query().unwrap(), "/api/x?y=1");
        assert_eq!(socket_of(&Uri::from_static("http://xyz/")), None);
        assert_eq!(socket_of(&Uri::from_static("http://2f1/")), None);
    }
}
