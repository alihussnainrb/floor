//! Running an app: routing requests (with their callers checked), and dispatching triggers.
//! The server and the test harness both go through here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::link::{Call, Reply, Trigger, User};
use bytes::Bytes;
use http::{HeaderMap, Method};
use sha2::{Digest, Sha256};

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
        })
    }

    pub fn cx(&self, user: Option<Arc<User>>) -> Cx {
        Cx {
            shared: self.shared.clone(),
            user,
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
        let r = self.route_http(method, path, query, headers, body).await;
        tracing::info!(
            target: "floor::request",
            "{m} {path} {} {:.1} ms",
            r.status,
            started.elapsed().as_secs_f64() * 1000.0
        );
        r
    }

    async fn route_http(
        self: &Arc<Self>,
        method: Method,
        path: &str,
        query: &str,
        headers: HeaderMap,
        body: Bytes,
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

        let user = match self.caller(&headers).await {
            Ok(u) => u,
            Err(e) if route.auth != Auth::Public => return e.into_response(),
            Err(_) => None,
        };
        if let Err(e) = self.authorize(route.auth, &user) {
            return e.into_response();
        }

        let req = Request {
            method,
            path: path.to_owned(),
            query: query.to_owned(),
            headers,
            params,
            body,
        };
        let fut = (route.handler)(self.cx(user), req);
        // On its own task, so a panic is a 500, not the backend gone; past its time, a 504.
        let limit = route.limits.timeout();
        let task = tokio::spawn(fut);
        let abort = task.abort_handle();
        match tokio::time::timeout(limit, task).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                tracing::error!(path, error = %e, "a handler panicked");
                Error::Internal(anyhow::anyhow!("handler panicked")).into_response()
            }
            Err(_) => {
                abort.abort();
                tracing::warn!(path, "a handler took longer than {} ms", limit.as_millis());
                Response::json(
                    504,
                    &serde_json::json!({ "error": format!("this took longer than {} s", limit.as_secs()) }),
                )
            }
        }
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
            (Auth::Can(p), Some(u)) if self.shared.permissions.allows(&u.roles, p) => Ok(()),
            (Auth::Can(p), Some(_)) => Err(Error::forbidden(format!("you may not {p}"))),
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
        tracing::info!(target: "floor::request", "WS {path} open");
        Ok((route.handler.clone(), self.cx(user), params))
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
        let started = Instant::now();
        let what = match &t {
            Trigger::Mqtt { topic, .. } => format!("mqtt {topic}"),
            Trigger::Tick { name } => format!("tick {name}"),
            Trigger::Job { queue, .. } if queue.starts_with("floor.cron.") => {
                format!("cron {}", &queue["floor.cron.".len()..])
            }
            Trigger::Job { queue, attempt, .. } => format!("job {queue} (attempt {attempt})"),
            Trigger::Device { event, .. } => format!("device {event}"),
            Trigger::Event { kind, .. } => format!("event {kind}"),
        };
        let r = self.run_trigger(t).await;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        match &r {
            Ok(()) => tracing::info!(target: "floor::trigger", "{what} ok {ms:.1} ms"),
            Err(e) => tracing::warn!(target: "floor::trigger", "{what} failed {ms:.1} ms: {e}"),
        }
        r
    }

    async fn run_trigger(self: &Arc<Self>, t: Trigger) -> Result<(), String> {
        let project = self.shared.project.clone();
        let cx = self.cx(None);
        let fut: BoxFuture<Result<(), String>> = match &t {
            Trigger::Mqtt { topic, .. } => {
                let rel = topic.strip_prefix(&format!("{project}/")).unwrap_or(topic);
                let (_, h) = self
                    .app
                    .mqtt
                    .iter()
                    .find(|(f, _)| topic_matches(f, rel))
                    .ok_or_else(|| format!("no handler for {topic}"))?;
                h(cx, &project, &t)
            }
            Trigger::Tick { name } => {
                let (_, _, h) = self
                    .app
                    .every
                    .iter()
                    .find(|(n, _, _)| n == name)
                    .ok_or_else(|| format!("no tick {name:?}"))?;
                h(cx)
            }
            Trigger::Job { queue, .. } if queue.starts_with("floor.cron.") => {
                let (_, _, _, h) = self
                    .app
                    .cron
                    .iter()
                    .find(|(n, _, _, _)| crate::link::cron_queue(n) == *queue)
                    .ok_or_else(|| format!("no cron handler for {queue:?}"))?;
                h(cx)
            }
            Trigger::Job { queue, .. } => {
                let (_, _, h) = self
                    .app
                    .jobs
                    .iter()
                    .find(|(q, _, _)| q == queue)
                    .ok_or_else(|| format!("no handler for jobs on {queue:?}"))?;
                h(cx, &project, &t)
            }
            Trigger::Device { event, .. } => {
                let handlers: Vec<_> = self
                    .app
                    .device
                    .iter()
                    .filter(|(evs, _)| evs.is_empty() || evs.iter().any(|e| e == event))
                    .map(|(_, h)| h(cx.clone(), &project, &t))
                    .collect();
                Box::pin(async move {
                    for h in handlers {
                        h.await?;
                    }
                    Ok(())
                })
            }
            Trigger::Event { kind, .. } => {
                let handlers: Vec<_> = self
                    .app
                    .events
                    .iter()
                    .filter(|(ps, _)| crate::link::event_matches(ps, kind))
                    .map(|(_, h)| h(cx.clone(), &project, &t))
                    .collect();
                Box::pin(async move {
                    for h in handlers {
                        h.await?;
                    }
                    Ok(())
                })
            }
        };
        match tokio::spawn(fut).await {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(error = %e, "a trigger handler panicked");
                Err("the handler panicked".into())
            }
        }
    }
}

fn time_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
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
