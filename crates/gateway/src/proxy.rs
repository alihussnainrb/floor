//! The HTTP side of the gateway: answers ACME challenges, redirects to HTTPS, applies rate
//! limits, and passes requests to the route's upstream, floord or MediaMTX (with websocket
//! upgrades). Every request ends up in the access log when its response body is done.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use std::time::Instant;

use bytes::Bytes;
use floor::api::{GatewayRequest, RouteKind};
use floor_core::patience::{DEVICE_TIMEOUT, waits_for_a_device};
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::{Request, Response, StatusCode, Uri, Version};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper_util::rt::TokioIo;
use time::OffsetDateTime;

use crate::GatewayState;
use crate::functions::{self, Asked, HeldBody, Open, Refused};
use crate::table::{Route, Upstream, request_host};
use crate::traffic::Traffic;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
/// The body type of responses the gateway sends.
pub type ProxyBody = UnsyncBoxBody<Bytes, BoxError>;

pub(crate) const CHALLENGE_PREFIX: &str = "/.well-known/acme-challenge/";
const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// The connection a request came in on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Conn {
    pub peer: SocketAddr,
    pub tls: bool,
}

/// A request's access-log entry, written when the response body is finished or dropped.
struct Pending {
    traffic: Arc<Traffic>,
    entry: GatewayRequest,
    limited: bool,
}

/// The response body, counting bytes for the access log.
pub(crate) struct CountingBody {
    inner: ProxyBody,
    bytes: u64,
    log: Option<Pending>,
}

impl Body for CountingBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        let poll = Pin::new(&mut this.inner).poll_frame(cx);
        if let Poll::Ready(Some(Ok(frame))) = &poll
            && let Some(data) = frame.data_ref()
        {
            this.bytes += data.len() as u64;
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

impl Drop for CountingBody {
    fn drop(&mut self) {
        if let Some(mut p) = self.log.take() {
            p.entry.bytes_out = self.bytes;
            p.traffic.record(p.entry, p.limited);
        }
    }
}

pub(crate) async fn handle(
    state: GatewayState,
    conn: Conn,
    req: Request<Incoming>,
) -> Result<Response<CountingBody>, Infallible> {
    let started = Instant::now();
    let client = client_ip(&state, conn.peer.ip(), req.headers());
    let request_id = request_id(req.headers());
    let host = request_host(
        req.uri(),
        req.headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok()),
    )
    .unwrap_or_default();
    let mut log = Pending {
        traffic: state.traffic.clone(),
        limited: false,
        entry: GatewayRequest {
            at: OffsetDateTime::now_utc(),
            hostname: host.clone(),
            method: req.method().to_string(),
            path: loggable_path(req.uri().path()),
            status: 0,
            duration_ms: 0,
            bytes_out: 0,
            client: client.to_string(),
            project: None,
            route_id: None,
            upstream: None,
            request_id: request_id.clone(),
        },
    };
    let resp = route(&state, conn, &mut log, client, &host, &request_id, req).await;
    log.entry.status = resp.status().as_u16();
    log.entry.duration_ms = started.elapsed().as_millis() as u64;
    let (mut parts, body) = resp.into_parts();
    if let Ok(v) = HeaderValue::from_str(&request_id) {
        parts.headers.insert(REQUEST_ID, v);
    }
    Ok(Response::from_parts(
        parts,
        CountingBody {
            inner: body,
            bytes: 0,
            log: Some(log),
        },
    ))
}

async fn route(
    state: &GatewayState,
    conn: Conn,
    log: &mut Pending,
    client: IpAddr,
    host: &str,
    request_id: &str,
    req: Request<Incoming>,
) -> Response<ProxyBody> {
    // Routing uses the URI's authority when it has one; refuse a Host header that names another
    // host, or floord (which dispatches on Host) would serve a different site than was routed.
    if let (Some(_), Some(h)) = (
        req.uri().host(),
        req.headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok()),
    ) && request_host(&Uri::default(), Some(h)).as_deref() != Some(host)
    {
        return text(
            StatusCode::BAD_REQUEST,
            "The Host header doesn't match the request's host.",
        );
    }
    let path = req.uri().path();
    if !conn.tls
        && let Some(token) = path.strip_prefix(CHALLENGE_PREFIX)
    {
        let answer = state
            .challenges
            .lock()
            .expect("challenges lock")
            .get(token)
            .cloned();
        log.entry.upstream = Some("acme-challenge".into());
        return match answer {
            Some(key_auth) => text(StatusCode::OK, key_auth),
            None => text(StatusCode::NOT_FOUND, "Unknown challenge token."),
        };
    }
    // `.` and `..` segments (also percent-encoded) would let a path match one route here and
    // mean another upstream (a rate-limited `/api/login` reached as `/x/../api/login`).
    if has_dot_segment(path) {
        return text(
            StatusCode::BAD_REQUEST,
            "Paths with . or .. segments aren't accepted.",
        );
    }
    let floors = floor_core::addresses::floors(req.method(), path, req.headers());
    let Some(route) = state.table().route_for(host, path, floors) else {
        return text(
            StatusCode::NOT_FOUND,
            format!("Floor has no route for {host}{path}."),
        );
    };
    log.entry.route_id = (!route.id.is_nil()).then_some(route.id);
    log.entry.project = route.project.clone();
    if route.kind == RouteKind::Mqtt {
        return text(
            StatusCode::NOT_FOUND,
            format!("{host} serves MQTT over TLS on the MQTTS port, not HTTP."),
        );
    }
    if !conn.tls && state.config.redirect_http {
        if !state.certs.has(host) {
            let mut r = text(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The TLS certificate for {host} is being issued. Try again in a minute."),
            );
            r.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
            return r;
        }
        return redirect(&https_url(state, host, req.uri()));
    }
    if let Some(limit) = route.rate_limit {
        let now = OffsetDateTime::now_utc().unix_timestamp().max(0) as u64;
        if let Err(wait) = state.limiter.check(route.id, client, limit, now) {
            log.limited = true;
            let body = serde_json::json!({"error": {
                "code": "rate_limited",
                "message": format!("More than {limit} requests a minute from {client}; try again in {wait} s."),
            }});
            let mut r = Response::new(full(body.to_string()));
            *r.status_mut() = StatusCode::TOO_MANY_REQUESTS;
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            r.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(wait));
            return r;
        }
    }
    let upstream = match route.kind {
        RouteKind::Redirect => {
            let base = route
                .redirect_to
                .as_deref()
                .unwrap_or("/")
                .trim_end_matches('/');
            let rest = route.forwarded_path(path);
            let target = match req.uri().query() {
                Some(q) => format!("{base}{rest}?{q}"),
                None => format!("{base}{rest}"),
            };
            log.entry.upstream = Some("redirect".into());
            return redirect(&target);
        }
        RouteKind::Media => {
            if let Some(p) = &route.project
                && !path.starts_with(&format!("/{p}/"))
            {
                return text(
                    StatusCode::NOT_FOUND,
                    format!("This hostname only serves the {p} project's media paths (/{p}/…)."),
                );
            }
            match &state.media {
                Some(u) => u.clone(),
                None => {
                    return text(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "MediaMTX isn't configured on this Floor.",
                    );
                }
            }
        }
        RouteKind::Floor => match &state.media {
            Some(m) if is_webrtc_path(path) => m.clone(),
            _ => state.floor.clone(),
        },
        RouteKind::Upstream => {
            // Floor's own side of an app (a function's events): only floord calls it, not
            // through here. Before anything wakes the app.
            if is_reserved_path(path) || is_reserved_path(&route.forwarded_path(path)) {
                return text(StatusCode::NOT_FOUND, "Not found.");
            }
            // An app stopped for being idle starts again before its request goes on.
            if let Some(hook) = state.activity() {
                for u in &route.upstreams {
                    if let Some(waking) = hook(&u.url) {
                        waking.await;
                    }
                }
            }
            match route.pick(|u| state.is_healthy(u)) {
                Some(u) => u.clone(),
                None => return text(StatusCode::BAD_GATEWAY, "The route has no upstream."),
            }
        }
        RouteKind::Functions => {
            if is_reserved_path(path) || is_reserved_path(&route.forwarded_path(path)) {
                return text(StatusCode::NOT_FOUND, "Not found.");
            }
            log.entry.upstream = Some("functions".into());
            let Some(f) = state.functions() else {
                return Refused::unavailable().answer();
            };
            let opened = f.open(route.id, Asked::of(&req)).await;
            return match opened {
                Ok(open) => call(state, conn, &route, open, client, request_id, req).await,
                Err(refused) => refused.answer(),
            };
        }
        RouteKind::Mqtt => unreachable!("answered above"),
    };
    forward(state, conn, log, &route, &upstream, client, request_id, req).await
}

/// As long as floord allows a deploy upload.
const DEPLOY_UPLOAD_TIMEOUT: Duration = Duration::from_secs(900);

/// MediaMTX's WebRTC endpoints on Floor's own hostname, so `media.whep_base` can be floord's
/// public URL: `/<path…>/whep` and `/<path…>/whip`, and the session a WHEP or WHIP answer's
/// `Location` names (`/<path…>/whep/<id>`). Browsers on a product's site call them; MediaMTX
/// answers their CORS preflight itself. floord's API (`/v1/…`) is never one.
fn is_webrtc_path(path: &str) -> bool {
    if path.starts_with("/v1/") {
        return false;
    }
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let n = segments.len();
    segments
        .iter()
        .enumerate()
        .any(|(i, s)| i > 0 && i + 2 >= n && matches!(*s, "whep" | "whip"))
}

/// How long an upstream has to start answering. Deploy uploads to floord (a .floor release, a
/// site) send their whole body before the answer, and some requests wait for a device: those get
/// as long as floord gives them.
fn time_to_answer(usual: Duration, floord: bool, method: &http::Method, path: &str) -> Duration {
    if floord && is_deploy_upload(method, path) {
        usual.max(DEPLOY_UPLOAD_TIMEOUT)
    } else if floord && waits_for_a_device(path) {
        usual.max(DEVICE_TIMEOUT)
    } else {
        usual
    }
}

fn is_deploy_upload(method: &http::Method, path: &str) -> bool {
    (method == http::Method::PUT && path.contains("/deployments/") && path.ends_with("/site"))
        || (method == http::Method::POST && path.ends_with("/bundles"))
}

#[allow(clippy::too_many_arguments)]
async fn forward(
    state: &GatewayState,
    conn: Conn,
    log: &mut Pending,
    route: &Route,
    up: &Upstream,
    client: IpAddr,
    request_id: &str,
    mut req: Request<Incoming>,
) -> Response<ProxyBody> {
    log.entry.upstream = Some(match route.kind {
        RouteKind::Floor if up.url != state.floor.url => "mediamtx".into(),
        RouteKind::Floor => "floord".into(),
        RouteKind::Media => "mediamtx".into(),
        _ => up.url.clone(),
    });
    let path = route.forwarded_path(req.uri().path());
    let target = match req.uri().query() {
        Some(q) => format!("{}://{}{}{path}?{q}", up.scheme, up.authority, up.base_path),
        None => format!("{}://{}{}{path}", up.scheme, up.authority, up.base_path),
    };
    let Ok(uri) = target.parse::<Uri>() else {
        return text(StatusCode::BAD_REQUEST, "Malformed request path.");
    };
    let host_header = req.headers().get(header::HOST).cloned().or_else(|| {
        req.uri()
            .authority()
            .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    });
    let upgrade = wants_upgrade(req.headers()) && req.version() == Version::HTTP_11;
    let client_upgrade = upgrade.then(|| hyper::upgrade::on(&mut req));

    let (parts, body) = req.into_parts();
    let mut headers = parts.headers;
    strip_hop_by_hop(&mut headers, upgrade);
    forwarded_headers(state, conn, client, request_id, &mut headers);
    if let Some(h) = host_header {
        headers.insert(header::HOST, h);
    }
    if route.kind == RouteKind::Upstream {
        strip_floor_headers(&mut headers);
    }
    let mut out = Request::new(body.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
    *out.method_mut() = parts.method;
    *out.uri_mut() = uri;
    *out.version_mut() = Version::HTTP_11;
    *out.headers_mut() = headers;

    let limit = time_to_answer(
        state.config.upstream_timeout,
        route.kind == RouteKind::Floor,
        out.method(),
        out.uri().path(),
    );
    let mut resp = match tokio::time::timeout(limit, state.client.request(out)).await {
        Err(_) => {
            return text(
                StatusCode::GATEWAY_TIMEOUT,
                "The upstream didn't answer in time.",
            );
        }
        Ok(Err(e)) => {
            if e.is_connect() {
                state.mark_down(&up.url);
            }
            tracing::warn!(upstream = %up.url, error = ?e, "upstream request failed");
            return text(StatusCode::BAD_GATEWAY, "The upstream couldn't be reached.");
        }
        Ok(Ok(r)) => r,
    };

    if resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        let Some(client_upgrade) = client_upgrade else {
            return text(
                StatusCode::BAD_GATEWAY,
                "The upstream switched protocols unasked.",
            );
        };
        let upstream_upgrade = hyper::upgrade::on(&mut resp);
        tokio::spawn(async move {
            match tokio::try_join!(client_upgrade, upstream_upgrade) {
                Ok((a, b)) => {
                    let (a, b) = (TokioIo::new(a), TokioIo::new(b));
                    // A tunnel silent for 10 minutes is closed: dead clients don't keep one open.
                    copy_with_idle_timeout(a, b, Duration::from_secs(600)).await;
                }
                Err(e) => tracing::debug!(error = %e, "upgrade failed"),
            }
        });
        let (parts, _) = resp.into_parts();
        return Response::from_parts(parts, empty());
    }
    let (mut parts, body) = resp.into_parts();
    strip_hop_by_hop(&mut parts.headers, false);
    Response::from_parts(
        parts,
        body.map_err(|e| Box::new(e) as BoxError).boxed_unsync(),
    )
}

/// A request to a function's running instance. Its answer may stream, but not turn into another
/// protocol: an instance can stop at any time, so long-lived connections are Floor's (realtime).
async fn call(
    state: &GatewayState,
    conn: Conn,
    route: &Route,
    mut open: Open,
    client: IpAddr,
    request_id: &str,
    req: Request<Incoming>,
) -> Response<ProxyBody> {
    let until = tokio::time::Instant::now() + functions::LONGEST;
    let rest = req
        .uri()
        .query()
        .map_or_else(String::new, |q| format!("?{q}"));
    let target = format!(
        "http://{}{}{rest}",
        functions::authority(&open.socket),
        route.forwarded_path(req.uri().path())
    );
    let Ok(uri) = target.parse::<Uri>() else {
        return text(StatusCode::BAD_REQUEST, "Malformed request path.");
    };
    let host = req.headers().get(header::HOST).cloned().or_else(|| {
        req.uri()
            .authority()
            .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    });
    let (parts, body) = req.into_parts();
    let mut headers = parts.headers;
    strip_hop_by_hop(&mut headers, false);
    headers.remove(header::UPGRADE);
    forwarded_headers(state, conn, client, request_id, &mut headers);
    strip_floor_headers(&mut headers);
    if let Some((name, value)) = open.header.take() {
        headers.insert(name, value);
    }
    if let Some(h) = host {
        headers.insert(header::HOST, h);
    }
    let mut out = Request::new(body.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
    *out.method_mut() = parts.method;
    *out.uri_mut() = uri;
    *out.version_mut() = Version::HTTP_11;
    *out.headers_mut() = headers;

    let within = open.within.min(functions::LONGEST);
    let resp = match tokio::time::timeout(within, state.instances.request(out)).await {
        Err(_) => {
            let why = format!("no answer within {} s", within.as_secs());
            open.hold.failed(StatusCode::GATEWAY_TIMEOUT, &why);
            return Refused {
                status: StatusCode::GATEWAY_TIMEOUT,
                code: "timeout",
                message: "The service didn't answer in time.",
                retry_after: None,
            }
            .answer();
        }
        // The instance ended, before it got the request or while it was at it.
        Ok(Err(e)) => {
            tracing::debug!(route = %route.id, error = ?e, "a function's instance didn't answer");
            return if e.is_connect() {
                open.hold.failed(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "its instance ended before it got the request",
                );
                Refused::unavailable().answer()
            } else {
                open.hold
                    .failed(StatusCode::BAD_GATEWAY, "it stopped before it answered");
                Refused {
                    status: StatusCode::BAD_GATEWAY,
                    code: "no_answer",
                    message: "The service stopped before it answered.",
                    retry_after: None,
                }
                .answer()
            };
        }
        Ok(Ok(r)) => r,
    };
    if resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        open.hold.failed(
            StatusCode::BAD_GATEWAY,
            "it switched protocols, which a function can't",
        );
        return text(
            StatusCode::BAD_GATEWAY,
            "The upstream switched protocols unasked.",
        );
    }
    let (mut parts, body) = resp.into_parts();
    strip_hop_by_hop(&mut parts.headers, false);
    open.hold.answered(parts.status);
    let body = body.map_err(|e| Box::new(e) as BoxError).boxed_unsync();
    let body = HeldBody::new(body, parts.status, open.hold, until);
    Response::from_parts(parts, body.boxed_unsync())
}

/// Whether a path has a `.` or `..` segment, plainly or percent-encoded.
fn has_dot_segment(path: &str) -> bool {
    path.split('/').any(|seg| {
        let lower = seg.to_ascii_lowercase();
        let decoded = lower.replace("%2e", ".");
        decoded == "." || decoded == ".."
    })
}

/// Whether an app would read `path` as one under `/_floor/`, however it's written: percent-encoded
/// or with extra slashes. `/_floor/health` stays open, for monitors outside.
fn is_reserved_path(path: &str) -> bool {
    if path == "/_floor/health" {
        return false;
    }
    percent_decoded(path)
        .split(|b| matches!(b, b'/' | b'\\'))
        .find(|seg| !seg.is_empty())
        == Some(b"_floor")
}

fn percent_decoded(path: &str) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16));
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(hi), Some(lo)) = (hex(bytes.get(i + 1)), hex(bytes.get(i + 2)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    out
}

/// `x-floor-…` is for what Floor tells an app; a caller's own don't reach it.
fn strip_floor_headers(headers: &mut HeaderMap) {
    let theirs: Vec<HeaderName> = headers
        .keys()
        .filter(|n| n.as_str().starts_with("x-floor-"))
        .cloned()
        .collect();
    for n in theirs {
        headers.remove(n);
    }
}

/// The client's address: the peer, or what a trusted proxy (Cloudflare) says it is.
fn client_ip(state: &GatewayState, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    if !state.trusts(peer) {
        return peer;
    }
    let header_ip = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
    };
    // The last X-Forwarded-For entry is the one the trusted proxy added; earlier ones are
    // whatever the client wrote.
    let last_forwarded = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse::<IpAddr>().ok());
    // `CF-Connecting-IP` means something only when Cloudflare itself sent the request; from
    // another trusted proxy a client could have written it.
    let cf = if crate::is_cloudflare(peer) {
        header_ip("cf-connecting-ip")
    } else {
        None
    };
    cf.or(last_forwarded).unwrap_or(peer)
}

/// The path as logged: one-time links' tokens (older `/welcome/<token>` links) left out.
fn loggable_path(path: &str) -> String {
    if path.starts_with("/welcome/") {
        return "/welcome/…".into();
    }
    path.to_owned()
}

fn request_id(headers: &HeaderMap) -> String {
    headers
        .get(REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 64
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::now_v7().to_string())
}

fn wants_upgrade(headers: &HeaderMap) -> bool {
    headers.contains_key(header::UPGRADE)
        && headers
            .get_all(header::CONNECTION)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
}

/// Remove headers that belong to one connection, keeping `Connection: upgrade` and `Upgrade` when
/// passing an upgrade on.
fn strip_hop_by_hop(headers: &mut HeaderMap, keep_upgrade: bool) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|t| HeaderName::from_bytes(t.trim().as_bytes()).ok())
        .filter(|n| !(keep_upgrade && n == header::UPGRADE))
        .collect();
    for n in named {
        headers.remove(n);
    }
    for n in [
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        HeaderName::from_static("keep-alive"),
        HeaderName::from_static("proxy-connection"),
    ] {
        headers.remove(n);
    }
    if keep_upgrade {
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    } else {
        headers.remove(header::CONNECTION);
        headers.remove(header::UPGRADE);
    }
}

fn forwarded_headers(
    state: &GatewayState,
    conn: Conn,
    client: IpAddr,
    request_id: &str,
    headers: &mut HeaderMap,
) {
    let trusted = state.trusts(conn.peer.ip());
    if !trusted {
        // Forwarding headers from an untrusted client are made up: drop them all, and set ours.
        for h in [
            "forwarded",
            "cf-connecting-ip",
            "true-client-ip",
            "x-forwarded-port",
            "x-forwarded-prefix",
            "x-forwarded-host",
        ] {
            headers.remove(h);
        }
    }
    let xff = HeaderName::from_static("x-forwarded-for");
    let chain = match headers.get(&xff).and_then(|v| v.to_str().ok()) {
        Some(prev) if trusted => format!("{prev}, {}", conn.peer.ip()),
        _ => client.to_string(),
    };
    if let Ok(v) = HeaderValue::from_str(&chain) {
        headers.insert(xff, v);
    }
    let proto = HeaderName::from_static("x-forwarded-proto");
    if !(trusted && headers.contains_key(&proto)) {
        headers.insert(
            proto,
            HeaderValue::from_static(if conn.tls { "https" } else { "http" }),
        );
    }
    if let Some(h) = headers.get(header::HOST).cloned() {
        headers.insert(HeaderName::from_static("x-forwarded-host"), h);
    }
    if let Ok(v) = HeaderValue::from_str(&client.to_string()) {
        headers.insert(HeaderName::from_static("x-real-ip"), v);
    }
    if let Ok(v) = HeaderValue::from_str(request_id) {
        headers.insert(REQUEST_ID, v);
    }
}

fn https_url(state: &GatewayState, host: &str, uri: &Uri) -> String {
    let port = match state.config.https.map(|a| a.port()) {
        Some(443) | None => String::new(),
        Some(p) => format!(":{p}"),
    };
    let pq = uri.path_and_query().map_or("/", |p| p.as_str());
    format!("https://{host}{port}{pq}")
}

pub(crate) fn full(s: impl Into<Bytes>) -> ProxyBody {
    Full::new(s.into()).map_err(|e| match e {}).boxed_unsync()
}

fn empty() -> ProxyBody {
    Empty::new().map_err(|e| match e {}).boxed_unsync()
}

fn text(status: StatusCode, msg: impl Into<String>) -> Response<ProxyBody> {
    let mut msg = msg.into();
    msg.push('\n');
    let mut r = Response::new(full(msg));
    *r.status_mut() = status;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    r
}

fn redirect(location: &str) -> Response<ProxyBody> {
    let mut r = Response::new(empty());
    *r.status_mut() = StatusCode::PERMANENT_REDIRECT;
    if let Ok(v) = HeaderValue::from_str(location) {
        r.headers_mut().insert(header::LOCATION, v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_floord_is_waited_for_longer() {
        let usual = Duration::from_secs(60);
        let (post, get) = (http::Method::POST, http::Method::GET);
        let run = "/v1/projects/sl/devices/GW-1/connect/run";
        assert_eq!(time_to_answer(usual, true, &post, run), DEVICE_TIMEOUT);
        assert_eq!(time_to_answer(usual, true, &post, "/mcp"), DEVICE_TIMEOUT);
        assert_eq!(time_to_answer(usual, false, &post, run), usual);
        assert_eq!(time_to_answer(usual, true, &get, "/v1/projects"), usual);
        let long = Duration::from_secs(1000);
        assert_eq!(time_to_answer(long, true, &post, run), long);
    }

    #[test]
    fn hop_by_hop_headers_are_dropped() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONNECTION,
            HeaderValue::from_static("keep-alive, x-secret"),
        );
        h.insert("x-secret", HeaderValue::from_static("1"));
        h.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        h.insert(
            header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );
        h.insert("x-kept", HeaderValue::from_static("1"));
        strip_hop_by_hop(&mut h, false);
        assert_eq!(h.len(), 1);
        assert!(h.contains_key("x-kept"));
    }

    #[test]
    fn upgrades_are_kept() {
        let mut h = HeaderMap::new();
        h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
        h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        assert!(wants_upgrade(&h));
        strip_hop_by_hop(&mut h, true);
        assert_eq!(h[header::UPGRADE], "websocket");
        assert_eq!(h[header::CONNECTION], "upgrade");
    }

    #[test]
    fn request_ids_are_sanitised() {
        let mut h = HeaderMap::new();
        h.insert(REQUEST_ID, HeaderValue::from_static("abc-123"));
        assert_eq!(request_id(&h), "abc-123");
        h.insert(REQUEST_ID, HeaderValue::from_static("bad id;"));
        assert_ne!(request_id(&h), "bad id;");
    }
}

/// Copy both ways at once until both sides are done (one closing its sending half lets the
/// other finish), or nothing moves for `idle`. A peer that stops reading can't stall the other
/// direction.
async fn copy_with_idle_timeout<A, B>(a: A, b: B, idle: Duration)
where
    A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    B: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut a = crate::conns::IdleIo::new(a, idle);
    let mut b = crate::conns::IdleIo::new(b, idle);
    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
}

#[cfg(test)]
mod webrtc_tests {
    #[test]
    fn webrtc_paths() {
        for media in [
            "/sac/908eaa2f34ed80cf/gate1_cam1/whep",
            "/sac/gate1/whip",
            "/sac/gate1/whep/3f2a9c",
            "/sac/gate1/whep/",
        ] {
            assert!(super::is_webrtc_path(media), "{media}");
        }
        for floord in [
            "/",
            "/whep",
            "/v1/projects/sac/whep",
            "/admin/people",
            "/sac/whep/a/b",
            "/sac/gate1/whepx",
        ] {
            assert!(!super::is_webrtc_path(floord), "{floord}");
        }
    }
}

#[cfg(test)]
mod dot_tests {
    #[test]
    fn dot_segments() {
        for bad in ["/x/../api", "/./a", "/a/%2e%2E/b", "/a/%2e", "/.."] {
            assert!(super::has_dot_segment(bad), "{bad}");
        }
        for ok in ["/", "/a.b/c", "/.well-known/acme", "/v1/x..y"] {
            assert!(!super::has_dot_segment(ok), "{ok}");
        }
    }

    #[test]
    fn floors_own_paths_however_written() {
        for theirs in [
            "/_floor/events/mqtt.events",
            "/_floor",
            "//_floor/events/x",
            "/%5Ffloor/events/x",
            "/_%66loor%2fevents/x",
            "/%2F_floor/events/x",
            "/\\_floor/events/x",
            "/_floor/health/x",
            "/_floor//health",
        ] {
            assert!(super::is_reserved_path(theirs), "{theirs}");
        }
        for ok in [
            "/",
            "/_floor/health",
            "/_floors",
            "/api/_floor/x",
            "/%255Ffloor/x",
            "/%zz",
            "/%",
        ] {
            assert!(!super::is_reserved_path(ok), "{ok}");
        }
    }
}

#[cfg(test)]
mod tunnel_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A client that finishes sending still gets the answer that follows (half-close).
    #[tokio::test]
    async fn tunnels_keep_the_other_direction_after_one_closes() {
        let (mut client, a) = tokio::io::duplex(1024);
        let (b, mut upstream) = tokio::io::duplex(1024);
        let tunnel = tokio::spawn(copy_with_idle_timeout(a, b, Duration::from_secs(5)));
        client.write_all(b"hello").await.unwrap();
        client.shutdown().await.unwrap();
        let mut got = Vec::new();
        upstream.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, b"hello");
        upstream.write_all(b"bye").await.unwrap();
        upstream.shutdown().await.unwrap();
        let mut back = Vec::new();
        client.read_to_end(&mut back).await.unwrap();
        assert_eq!(back, b"bye");
        tunnel.await.unwrap();
    }
}
