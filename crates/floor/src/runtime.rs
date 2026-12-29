//! Running an app: routing requests (with their callers checked), and dispatching triggers.
//! The server and the test harness both go through here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::link::{Call, Reply, Trigger, User};
use bytes::Bytes;
use http::{HeaderMap, Method};
use sha2::{Digest, Sha256};
use tracing::Instrument;

use crate::Error;
use crate::app::{App, Auth};
use crate::cx::{Cx, FloorApi, Shared};
use crate::handler::{BoxFuture, Request};
use crate::response::{IntoResponse, Response};

/// How long a checked token is believed before floord is asked again (sooner if it runs out).
const USER_CACHE: Duration = Duration::from_secs(60);
/// Tokens remembered at most.
const USER_CACHE_MAX: usize = 10_000;

pub(crate) struct Runtime {
    pub app: App,
    shared: Arc<Shared>,
    router: matchit::Router<usize>,
    /// Per path, the route index for each method.
    endpoints: Vec<HashMap<Method, usize>>,
    /// WebSocket paths: the index in `app.sockets`.
    sockets: matchit::Router<usize>,
    users: UserCache,
    /// `#[after]` hooks running now, at most [`crate::hooks::AFTER_IN_FLIGHT`].
    after_permits: Arc<tokio::sync::Semaphore>,
    /// Floor's events over HTTP, in functions mode.
    pub(crate) events: Option<crate::functions::Events>,
}

/// Checked tokens by their hash: who, and until when to believe it.
type UserCache = Mutex<HashMap<[u8; 32], (Arc<User>, Instant)>>;

impl Runtime {
    pub fn new(
        app: App,
        project: String,
        db: Option<sqlx::PgPool>,
        floor: Arc<dyn FloorApi>,
    ) -> Result<Self, String> {
        app.check()?;
        let mut router = matchit::Router::new();
        let mut endpoints: Vec<HashMap<Method, usize>> = Vec::new();
        let mut by_path: HashMap<&'static str, usize> = HashMap::new();
        for (i, r) in app.routes.iter().enumerate() {
            let at = match by_path.get(r.path) {
                Some(at) => *at,
                None => {
                    let at = endpoints.len();
                    endpoints.push(HashMap::new());
                    router
                        .insert(r.path, at)
                        .map_err(|e| format!("route {}: {e}", r.path))?;
                    by_path.insert(r.path, at);
                    at
                }
            };
            endpoints[at].insert(r.method.clone(), i);
        }
        let shared = Arc::new(Shared {
            project,
            db,
            floor,
            permissions: app.permissions.clone(),
        });
        let mut sockets = matchit::Router::new();
        for (i, w) in app.sockets.iter().enumerate() {
            sockets
                .insert(w.path, i)
                .map_err(|e| format!("websocket {}: {e}", w.path))?;
        }
        Ok(Self {
            app,
            shared,
            router,
            endpoints,
            sockets,
            users: Mutex::default(),
            after_permits: Arc::new(tokio::sync::Semaphore::new(crate::hooks::AFTER_IN_FLIGHT)),
            events: None,
        })
    }

    /// Takes Floor's events at `/_floor/events/`, too.
    pub(crate) fn with_events(mut self, events: crate::functions::Events) -> Self {
        self.events = Some(events);
        self
    }

    pub fn cx(&self, user: Option<Arc<User>>) -> Cx {
        self.cx_in(user, String::new())
    }

    /// A Cx for one request, with its id.
    pub fn cx_in(&self, user: Option<Arc<User>>, request_id: String) -> Cx {
        Cx {
            shared: self.shared.clone(),
            user,
            scope: Arc::new(crate::cx::Scope {
                request_id,
                ..Default::default()
            }),
        }
    }

    /// The caller behind a bearer token, asking floord when it's not remembered.
    async fn caller(&self, headers: &HeaderMap) -> Result<Option<Arc<User>>, Error> {
        let Some(token) = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            })
        else {
            return Ok(None);
        };
        let key: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let now = Instant::now();
        if let Some((u, until)) = self.users.lock().expect("users").get(&key)
            && *until > now
        {
            return Ok(Some(u.clone()));
        }
        let user = match self
            .shared
            .floor
            .call(Call::VerifyUser {
                token: token.to_owned(),
            })
            .await
        {
            Ok(Reply::User(u)) => Arc::new(*u),
            // Not the token's fault: a function couldn't read what goes with it.
            Err(e) if e.starts_with(crate::functions::UNREAD) => return Err(Error::Floor(e)),
            Ok(_) | Err(_) => return Err(Error::Unauthorized("the token isn't valid".into())),
        };
        let left = user.expires_at - time_now();
        let until = now + USER_CACHE.min(Duration::from_secs(left.max(0) as u64));
        let mut users = self.users.lock().expect("users");
        if users.len() >= USER_CACHE_MAX {
            users.retain(|_, (_, t)| *t > now);
            if users.len() >= USER_CACHE_MAX {
                users.clear();
            }
        }
        users.insert(key, (user.clone(), until));
        Ok(Some(user))
    }

    /// A request, logged with its status and time (`floor dev` shows these).
    pub async fn http(
        self: &Arc<Self>,
        method: Method,
        path: &str,
        query: &str,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        // Floor's own: health checks (deploys, `floor dev`).
        if path == "/_floor/health" {
            return Response::new(200, "ok");
        }
        let started = Instant::now();
        let m = method.clone();
        let request_id = crate::hooks::request_id(&headers);
        let r = self
            .route_http(method, path, query, headers, body, &request_id)
            .await;
        crate::logs::request(
            &request_id,
            &m,
            path,
            self.route_of(&m, path),
            r.status,
            started.elapsed().as_secs_f64() * 1000.0,
        );
        if r.headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("x-request-id"))
        {
            r
        } else {
            r.header("x-request-id", &request_id)
        }
    }

    /// The route that serves a path, as it was declared (`/api/gates/{id}`).
    fn route_of(&self, method: &Method, path: &str) -> Option<&'static str> {
        let m = self.router.at(path).ok()?;
        let i = self.endpoints[*m.value].get(method)?;
        Some(self.app.routes[*i].path)
    }

    async fn route_http(
        self: &Arc<Self>,
        method: Method,
        path: &str,
        query: &str,
        headers: HeaderMap,
        body: Bytes,
        request_id: &str,
    ) -> Response {
        let Ok(m) = self.router.at(path) else {
            return Error::not_found("no such route").into_response();
        };
        let Some(&i) = self.endpoints[*m.value].get(&method) else {
            let allowed: Vec<&str> = self.endpoints[*m.value]
                .keys()
                .map(Method::as_str)
                .collect();
            return Response::json(
                405,
                &serde_json::json!({ "error": format!("{method} isn't served here") }),
            )
            .header("allow", &allowed.join(", "));
        };
        let params: Vec<(String, String)> = m
            .params
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let route = &self.app.routes[i];
        if body.len() > route.limits.body() {
            return body_too_large(route.limits.body());
        }

        let started = Instant::now();
        // A refusal (who's calling, or whether they may) still goes through audit and the
        // after-hooks: they're what a security log wants most.
        let (user, refused) = match self.caller(&headers).await {
            Ok(u) => (u, None),
            Err(e) if route.auth != Auth::Public => (None, Some(e)),
            Err(_) => (None, None),
        };
        let refused = refused.or_else(|| {
            self.authorize(route.auth, &user)
                .and_then(|()| org_rule(route.flags.org, &user))
                .err()
        });

        let span = crate::logs::request_span(request_id, &method, route.path);
        let cx = self.cx_in(user, request_id.to_owned());
        let before: Vec<crate::hooks::BeforeFn> = self
            .app
            .before
            .iter()
            .filter(|h| h.covers(path))
            .map(|h| h.run.clone())
            .collect();
        let after: Vec<crate::hooks::AfterFn> = self
            .app
            .after
            .iter()
            .filter(|h| h.covers(path))
            .map(|h| h.run.clone())
            .collect();
        let info = (!before.is_empty() || !after.is_empty()).then(|| crate::hooks::RequestInfo {
            method: method.clone(),
            path: path.to_owned(),
            route: route.path,
            query: query.to_owned(),
            headers: headers.clone(),
            auth: route.auth,
            websocket: false,
        });
        let audit = route
            .flags
            .audit
            .then(|| format!("{} {}", method, route.path));
        let req = Request {
            method,
            path: path.to_owned(),
            query: query.to_owned(),
            headers,
            params,
            body,
        };
        let handler = route.handler.clone();
        let (hcx, hinfo) = (cx.clone(), info.clone());
        let limited = match route.auth {
            Auth::Can(p) if route.takes_limit => Some(p),
            _ => None,
        };
        let fut = async move {
            if let Some(e) = refused {
                return e.into_response();
            }
            if let Some(info) = hinfo {
                for b in before {
                    if let Err(e) = b(hcx.clone(), info.clone()).await {
                        return e.into_response();
                    }
                }
            }
            if let Some(p) = limited {
                match hcx.limit(p).await {
                    Ok(l) => hcx.set(crate::limit::RouteLimit(l)),
                    Err(e) => return e.into_response(),
                };
            }
            handler(hcx, req).await
        };
        // On its own task, so a panic is a 500, not the backend gone; past its time, a 504.
        let limit = route.limits.timeout();
        let fut = crate::logs::during(crate::logs::call(), fut);
        let task = tokio::spawn(fut.instrument(span.clone()));
        let abort = task.abort_handle();
        let r = match tokio::time::timeout(limit, task).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                span.in_scope(|| tracing::error!(path, error = %e, "a handler panicked"));
                Error::Internal(anyhow::anyhow!("handler panicked")).into_response()
            }
            Err(_) => {
                abort.abort();
                span.in_scope(|| {
                    tracing::warn!(path, "a handler took longer than {} ms", limit.as_millis());
                });
                Response::json(
                    504,
                    &serde_json::json!({ "error": format!("this took longer than {} s", limit.as_secs()) }),
                )
            }
        };
        if let Some(action) = audit {
            // Awaited (briefly), so an audited action's entry isn't lost to a busy backend.
            let entry = crate::link::AuditEntry {
                action,
                target: Some(path.to_owned()),
                status: Some(r.status),
                ..Default::default()
            };
            match tokio::time::timeout(Duration::from_secs(2), cx.write_audit(entry)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(path, error = %e, "writing the audit entry failed"),
                Err(_) => tracing::warn!(path, "writing the audit entry took over 2 s; skipped"),
            }
        }
        if let Some(info) = info
            && !after.is_empty()
        {
            self.run_after(cx, info, r.status, started.elapsed(), after);
        }
        r
    }

    /// `#[after]` hooks, off the request's path; skipped when too many are running.
    fn run_after(
        &self,
        cx: Cx,
        info: crate::hooks::RequestInfo,
        status: u16,
        duration: Duration,
        hooks: Vec<crate::hooks::AfterFn>,
    ) {
        let Ok(permit) = self.after_permits.clone().try_acquire_owned() else {
            tracing::warn!(
                path = info.path,
                "after-hooks skipped: {} are running already",
                crate::hooks::AFTER_IN_FLIGHT
            );
            return;
        };
        let res = crate::hooks::ResponseInfo { status, duration };
        let call = crate::logs::call();
        tokio::spawn(async move {
            let _permit = permit;
            for h in hooks {
                let run = h(cx.clone(), info.clone(), res.clone());
                let r = tokio::spawn(crate::logs::during(call.clone(), run)).await;
                match r {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        tracing::warn!(path = info.path, error = %e, "an after-hook failed")
                    }
                    Err(_) => tracing::error!(path = info.path, "an after-hook panicked"),
                }
            }
        });
    }

    /// Whether `user` may call what `auth` guards.
    fn authorize(&self, auth: Auth, user: &Option<Arc<User>>) -> Result<(), Error> {
        match (auth, user) {
            (Auth::Public, _) => Ok(()),
            (_, None) => Err(Error::Unauthorized("sign in first".into())),
            (Auth::Device, Some(u)) if u.kind == "device" => Ok(()),
            (Auth::Device, Some(_)) => Err(Error::forbidden("only a device may call this")),
            // A device signs in only where a route says `device`.
            (_, Some(u)) if u.kind == "device" => {
                Err(Error::forbidden("a device may not call this"))
            }
            (Auth::SignedIn, Some(_)) => Ok(()),
            (Auth::Roles(roles), Some(u))
                if u.roles.iter().any(|r| roles.contains(&r.as_str())) =>
            {
                Ok(())
            }
            (Auth::Roles(_), Some(_)) => Err(Error::forbidden("your role doesn't allow this")),
            // Like cx.can: the project roles' permissions, or the active organization's role's.
            (Auth::Can(p), Some(u))
                if self.shared.permissions.allows(&u.roles, p)
                    || u.org_permissions.iter().any(|q| q == p) =>
            {
                Ok(())
            }
            // Only on some records: the handler takes the limit (App::check sees to it).
            (Auth::Can(p), Some(u)) if !self.shared.permissions.limits(&u.roles, p).is_empty() => {
                Ok(())
            }
            (Auth::Can(p), Some(_)) => {
                Err(Error::forbidden(format!("you need the {p} permission")))
            }
        }
    }

    /// A WebSocket request on `path`: who it is (from the headers or `?access_token=`) and
    /// whether they may. Its handler, the caller's Cx and the path's parameters; a refusal is
    /// the response to send instead of upgrading.
    pub(crate) async fn ws_open(
        self: &Arc<Self>,
        path: &str,
        query: &str,
        headers: &HeaderMap,
    ) -> Result<(crate::ws::WsFn, Cx, Vec<(String, String)>), Response> {
        let Ok(m) = self.sockets.at(path) else {
            return Err(Error::not_found("no WebSocket here").into_response());
        };
        let route = &self.app.sockets[*m.value];
        let params: Vec<(String, String)> = m
            .params
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let mut headers = headers.clone();
        if !headers.contains_key(http::header::AUTHORIZATION)
            && let Some(t) = serde_urlencoded::from_str::<Vec<(String, String)>>(query)
                .unwrap_or_default()
                .into_iter()
                .find(|(k, _)| k == "access_token")
                .map(|(_, v)| v)
            && let Ok(v) = http::HeaderValue::from_str(&format!("Bearer {t}"))
        {
            headers.insert(http::header::AUTHORIZATION, v);
        }
        let user = match self.caller(&headers).await {
            Ok(u) => u,
            Err(e) if route.auth != Auth::Public => return Err(e.into_response()),
            Err(_) => None,
        };
        self.authorize(route.auth, &user)
            .map_err(IntoResponse::into_response)?;
        let cx = self.cx_in(user, crate::hooks::request_id(&headers));
        let info = crate::hooks::RequestInfo {
            method: Method::GET,
            path: path.to_owned(),
            route: route.path,
            query: query.to_owned(),
            headers: headers.clone(),
            auth: route.auth,
            websocket: true,
        };
        for h in self.app.before.iter().filter(|h| h.covers(path)) {
            (h.run)(cx.clone(), info.clone())
                .await
                .map_err(IntoResponse::into_response)?;
        }
        tracing::info!(target: "floor::request", "WS {path} open");
        Ok((route.handler.clone(), cx, params))
    }

    /// Whether `path` is one of the backend's WebSockets.
    pub(crate) fn is_socket(&self, path: &str) -> bool {
        self.sockets.at(path).is_ok()
    }

    /// The largest body the route for `method path` takes, before it's read.
    pub fn body_limit(&self, method: &Method, path: &str) -> usize {
        self.router
            .at(path)
            .ok()
            .and_then(|m| self.endpoints[*m.value].get(method).copied())
            .map_or(crate::Limits::BODY as usize, |i| {
                self.app.routes[i].limits.body()
            })
    }

    /// Runs the trigger's handler; `Err` is what the ack reports.
    pub async fn trigger(self: &Arc<Self>, t: Trigger) -> Result<(), String> {
        let what = match &t {
            Trigger::Mqtt { topic, .. } => format!("mqtt {topic}"),
            Trigger::Tick { name } => format!("tick {name}"),
            Trigger::Job { queue, .. } if queue.starts_with("floor.cron.") => {
                format!("cron {}", &queue["floor.cron.".len()..])
            }
            Trigger::Job { queue, attempt, .. } => format!("job {queue} (attempt {attempt})"),
            Trigger::Device { event, .. } => format!("device {event}"),
            Trigger::Event { kind, .. } => format!("event {kind}"),
            Trigger::MqttBatch { filter, messages } => {
                format!("mqtt batch {filter} ({} messages)", messages.len())
            }
        };
        self.handle(&what, self.cx(None), |cx| self.handlers_of(cx, &t))
            .await
            .map_err(|e| e.to_string())
    }

    /// Runs what `start` gives on its own task, so that a panic is an error and not the backend
    /// gone, and writes the trigger's line.
    pub(crate) async fn handle(
        &self,
        what: &str,
        cx: Cx,
        start: impl FnOnce(Cx) -> Result<BoxFuture<Result<(), Error>>, Error>,
    ) -> Result<(), Error> {
        let started = Instant::now();
        let span = crate::logs::trigger_span(what);
        let r = match start(cx) {
            Ok(fut) => {
                let fut = crate::logs::during(crate::logs::call(), fut);
                match tokio::spawn(fut.instrument(span.clone())).await {
                    Ok(r) => r,
                    Err(e) => {
                        span.in_scope(|| tracing::error!(error = %e, "a trigger handler panicked"));
                        Err(Error::Internal(anyhow::anyhow!("the handler panicked")))
                    }
                }
            }
            Err(e) => Err(e),
        };
        let said = r.as_ref().copied().map_err(ToString::to_string);
        crate::logs::trigger(what, &said, started.elapsed().as_secs_f64() * 1000.0);
        r
    }

    /// The project, as handlers' topics are relative to it.
    pub(crate) fn project(&self) -> &str {
        &self.shared.project
    }

    /// The handlers for a trigger that came over the link, which says what happened and not
    /// whose it is.
    fn handlers_of(&self, cx: Cx, t: &Trigger) -> Result<BoxFuture<Result<(), Error>>, Error> {
        let project = self.shared.project.as_str();
        let none = |what: String| Error::Internal(anyhow::anyhow!(what));
        Ok(match t {
            Trigger::Mqtt { topic, .. } => {
                let rel = topic.strip_prefix(&format!("{project}/")).unwrap_or(topic);
                let (_, h) = self
                    .app
                    .mqtt
                    .iter()
                    .find(|(f, _)| topic_matches(f, rel))
                    .ok_or_else(|| none(format!("no handler for {topic}")))?;
                h(cx, project, t)
            }
            Trigger::MqttBatch { filter, .. } => {
                let rel = filter
                    .strip_prefix(&format!("{project}/"))
                    .unwrap_or(filter);
                let b = self
                    .app
                    .mqtt_batches
                    .iter()
                    .find(|b| b.filter == rel || b.filter == filter.as_str())
                    .ok_or_else(|| none(format!("no batched handler for {filter}")))?;
                (b.handler)(cx, project, t)
            }
            Trigger::Tick { name } => {
                let (_, _, h) = self
                    .app
                    .every
                    .iter()
                    .find(|(n, _, _)| n == name)
                    .ok_or_else(|| none(format!("no tick {name:?}")))?;
                h(cx)
            }
            Trigger::Job { queue, .. } if queue.starts_with("floor.cron.") => {
                let (_, _, _, h) = self
                    .app
                    .cron
                    .iter()
                    .find(|(n, _, _, _)| crate::link::cron_queue(n) == *queue)
                    .ok_or_else(|| none(format!("no cron handler for {queue:?}")))?;
                h(cx)
            }
            Trigger::Job { queue, .. } => {
                let (_, _, h) = self
                    .app
                    .jobs
                    .iter()
                    .find(|(q, _, _)| q == queue)
                    .ok_or_else(|| none(format!("no handler for jobs on {queue:?}")))?;
                h(cx, project, t)
            }
            Trigger::Device { event, .. } => in_turn(
                self.app
                    .device
                    .iter()
                    .filter(|(evs, _)| evs.is_empty() || evs.iter().any(|e| e == event))
                    .map(|(_, h)| h(cx.clone(), project, t))
                    .collect(),
            ),
            Trigger::Event { kind, .. } => in_turn(
                self.app
                    .events
                    .iter()
                    .filter(|(ps, _)| crate::link::event_matches(ps, kind))
                    .map(|(_, h)| h(cx.clone(), project, t))
                    .collect(),
            ),
        })
    }
}

/// One after the other, until one fails.
fn in_turn(handlers: Vec<BoxFuture<Result<(), Error>>>) -> BoxFuture<Result<(), Error>> {
    Box::pin(async move {
        for h in handlers {
            h.await?;
        }
        Ok(())
    })
}

fn time_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A route's `org` flag: the caller needs an active organization (a device, to be in one).
fn org_rule(needed: bool, user: &Option<Arc<User>>) -> Result<(), Error> {
    if !needed {
        return Ok(());
    }
    match user.as_deref() {
        Some(u) if u.org_id.is_some() => Ok(()),
        Some(u) if u.kind == "device" => {
            Err(Error::forbidden("this device isn't in an organization yet"))
        }
        Some(_) => Err(Error::forbidden("choose an organization first")),
        None => Err(Error::Unauthorized("sign in first".into())),
    }
}

/// MQTT topic matching: `+` is one level, `#` the rest.
pub(crate) fn topic_matches(filter: &str, topic: &str) -> bool {
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn body_too_large(limit: usize) -> Response {
    let size = if limit >= 1 << 20 {
        format!("{} MiB", limit >> 20)
    } else {
        format!("{} KiB", limit >> 10)
    };
    Response::json(
        413,
        &serde_json::json!({ "error": format!("the request body is over {size}") }),
    )
}

#[cfg(test)]
mod tests {
    use super::topic_matches;

    #[test]
    fn topics() {
        assert!(topic_matches("+/events", "dev-1/events"));
        assert!(!topic_matches("+/events", "dev-1/events/x"));
        assert!(topic_matches("#", "a/b/c"));
        assert!(topic_matches("dev-1/#", "dev-1/health/cpu"));
        assert!(!topic_matches("dev-2/#", "dev-1/health"));
    }
}
