//! The app: what the build step registered from the backend's files.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use floor_link::TriggerSpec;
use http::Method;
use serde_json::json;

use crate::Channel;
use crate::handler::{
    BackgroundFn, BackgroundHandler, Handler, HttpFn, Input, Output, TickFn, TickHandler,
    TriggerFn, TriggerHandler,
};
use crate::types::{Registry, Shape, Type};

/// Who may call a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Public,
    SignedIn,
    Roles(&'static [&'static str]),
    /// `resource:action` from `permissions.rs`.
    Can(&'static str),
    /// One of the project's devices, by its Floor device token; nobody else.
    Device,
}

/// `resource:action` → the roles allowed.
#[derive(Debug, Clone, Default)]
pub struct Permissions {
    map: BTreeMap<String, Vec<String>>,
}

impl Permissions {
    pub fn new(entries: &[(&str, &[&str])]) -> Self {
        let map = entries
            .iter()
            .map(|(p, roles)| {
                (
                    (*p).to_owned(),
                    roles.iter().map(|r| (*r).to_owned()).collect(),
                )
            })
            .collect();
        Self { map }
    }

    pub fn has(&self, perm: &str) -> bool {
        self.map.contains_key(perm)
    }

    pub fn allows(&self, roles: &[String], perm: &str) -> bool {
        self.map
            .get(perm)
            .is_some_and(|allowed| roles.iter().any(|r| allowed.contains(r)))
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.map.iter().map(|(p, r)| (p.as_str(), r.as_slice()))
    }
}

/// A route's request limits (`#[post(…, body = "10mb", timeout = "2m")]`); unset ones are the
/// defaults, [`Limits::BODY`] and [`Limits::TIMEOUT_MS`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub body: Option<u64>,
    pub timeout_ms: Option<u64>,
}

impl Limits {
    /// The largest request body by default: 1 MiB.
    pub const BODY: u64 = 1 << 20;
    /// How long a handler may take by default: 60 s.
    pub const TIMEOUT_MS: u64 = 60_000;

    pub fn body(&self) -> usize {
        self.body.unwrap_or(Self::BODY) as usize
    }

    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.timeout_ms.unwrap_or(Self::TIMEOUT_MS))
    }
}

/// A WebSocket path (`#[ws]`).
pub(crate) struct WsRoute {
    pub path: &'static str,
    pub auth: Auth,
    pub handler: crate::ws::WsFn,
}

pub(crate) struct Route {
    pub method: Method,
    pub path: &'static str,
    pub auth: Auth,
    pub limits: Limits,
    pub handler: HttpFn,
    pub inputs: Vec<Input>,
    pub output: Output,
}

/// A realtime channel: `app:<name>` and its messages.
pub(crate) struct ChannelDef {
    pub name: &'static str,
    pub message: Shape,
}

pub struct App {
    pub(crate) name: &'static str,
    pub(crate) version: &'static str,
    pub(crate) routes: Vec<Route>,
    pub(crate) sockets: Vec<WsRoute>,
    /// The TypeScript handlers' JavaScript, and the isolate once the backend starts.
    #[cfg(feature = "js")]
    pub(crate) js: Option<crate::js::JsBundle>,
    #[cfg(feature = "js")]
    pub(crate) js_engine: Arc<std::sync::OnceLock<Arc<crate::js::JsEngine>>>,
    pub(crate) mqtt: Vec<(&'static str, TriggerFn)>,
    pub(crate) every: Vec<(String, u64, TickFn)>,
    pub(crate) device: Vec<(Vec<String>, TriggerFn)>,
    pub(crate) jobs: Vec<(&'static str, u16, TriggerFn)>,
    pub(crate) background: Vec<(String, BackgroundFn)>,
    pub(crate) permissions: Permissions,
    pub(crate) migrations: Option<Arc<crate::migrate::Migrations>>,
    pub(crate) channels: Vec<ChannelDef>,
    /// Every named type the routes and channels use.
    pub(crate) types: Registry,
}

impl App {
    pub fn new(name: &'static str, version: &'static str) -> Self {
        Self {
            name,
            version,
            routes: Vec::new(),
            sockets: Vec::new(),
            #[cfg(feature = "js")]
            js: None,
            #[cfg(feature = "js")]
            js_engine: Arc::default(),
            mqtt: Vec::new(),
            every: Vec::new(),
            device: Vec::new(),
            jobs: Vec::new(),
            background: Vec::new(),
            permissions: Permissions::default(),
            migrations: None,
            channels: Vec::new(),
            types: Registry::default(),
        }
    }

    pub fn route<H, T>(&mut self, method: Method, path: &'static str, auth: Auth, h: H)
    where
        H: Handler<T>,
    {
        self.route_with(method, path, auth, Limits::default(), h);
    }

    /// A WebSocket on `path` for whoever `auth` lets in (`#[ws(signed_in)]`).
    pub fn ws<H: crate::ws::WsHandler>(&mut self, path: &'static str, auth: Auth, h: H) {
        let handler: crate::ws::WsFn = Arc::new(move |cx, socket| h.clone().call(cx, socket));
        self.sockets.push(WsRoute {
            path,
            auth,
            handler,
        });
    }

    /// The TypeScript handlers' JavaScript (the build step embeds it).
    #[cfg(feature = "js")]
    pub fn js_bundle(&mut self, bundle: crate::js::JsBundle) {
        self.js = Some(bundle);
    }

    /// A TypeScript route: `key` ("GET /api/x") in the bundle.
    #[cfg(feature = "js")]
    pub fn js_route(
        &mut self,
        method: Method,
        path: &'static str,
        auth: Auth,
        limits: Limits,
        key: &'static str,
    ) {
        let engine = self.js_engine.clone();
        let handler: HttpFn = Arc::new(move |cx, req| {
            let engine = engine.clone();
            Box::pin(async move {
                match engine.get() {
                    Some(e) => e.handle(key, cx, req).await,
                    None => crate::response::IntoResponse::into_response(crate::Error::Internal(
                        anyhow::anyhow!("the TypeScript isolate isn't running"),
                    )),
                }
            })
        });
        self.routes.push(Route {
            method,
            path,
            auth,
            limits,
            handler,
            inputs: vec![],
            output: crate::handler::Output::Unknown,
        });
    }

    /// A route with its own body size or time limit.
    pub fn route_with<H, T>(
        &mut self,
        method: Method,
        path: &'static str,
        auth: Auth,
        limits: Limits,
        h: H,
    ) where
        H: Handler<T>,
    {
        let (inputs, output) = <H as Handler<T>>::describe(&mut self.types);
        let handler: HttpFn = Arc::new(move |cx, req| h.clone().call(cx, req));
        self.routes.push(Route {
            method,
            path,
            auth,
            limits,
            handler,
            inputs,
            output,
        });
    }

    /// A realtime channel declared in `channels.rs` (the build step registers each).
    pub fn channel<C: Channel>(&mut self, _ident: &'static str) {
        let message = <C::Message as Type>::shape(&mut self.types);
        self.channels.push(ChannelDef {
            name: C::NAME,
            message,
        });
    }

    pub fn mqtt<H, A>(&mut self, filter: &'static str, h: H)
    where
        H: TriggerHandler<A>,
    {
        self.mqtt.push((
            filter,
            Arc::new(move |cx, project, t| h.clone().call(cx, project, t)),
        ));
    }

    pub fn every<H: TickHandler>(&mut self, name: &str, millis: u64, h: H) {
        self.every.push((
            name.to_owned(),
            millis,
            Arc::new(move |cx| h.clone().call(cx)),
        ));
    }

    pub fn device<H, A>(&mut self, events: &[&str], h: H)
    where
        H: TriggerHandler<A>,
    {
        self.device.push((
            events.iter().map(|e| (*e).to_owned()).collect(),
            Arc::new(move |cx, project, t| h.clone().call(cx, project, t)),
        ));
    }

    pub fn job<H, A>(&mut self, queue: &'static str, concurrency: u16, h: H)
    where
        H: TriggerHandler<A>,
    {
        self.jobs.push((
            queue,
            concurrency,
            Arc::new(move |cx, project, t| h.clone().call(cx, project, t)),
        ));
    }

    pub fn background<H: BackgroundHandler>(&mut self, name: &str, h: H) {
        self.background.push((
            name.to_owned(),
            Arc::new(move |cx, stop| h.clone().call(cx, stop)),
        ));
    }

    pub fn permissions(&mut self, p: Permissions) {
        self.permissions = p;
    }

    /// The SQL files of `db/migrations` (`sqlx::migrate!`); see [`crate::migrate`].
    pub fn migrations(&mut self, m: sqlx::migrate::Migrator) {
        self.migrations_mut().sql = Some(m);
    }

    /// A Rust file of `db/migrations`: `<version>_<name>.rs` with `pub async fn up`.
    pub fn rust_migration(
        &mut self,
        version: i64,
        description: &'static str,
        source: &'static str,
        up: crate::migrate::Up,
    ) {
        self.migrations_mut()
            .rust
            .push(crate::migrate::RustMigration {
                version,
                description,
                source,
                up,
            });
    }

    /// What `db/migrations` holds, to run by hand (a test, a tool).
    pub fn migration_steps(&self) -> Option<&crate::migrate::Migrations> {
        self.migrations.as_deref()
    }

    fn migrations_mut(&mut self) -> &mut crate::migrate::Migrations {
        let m = self.migrations.get_or_insert_with(Default::default);
        Arc::get_mut(m).expect("migrations are added while the app is built")
    }

    /// Mistakes the build step can't see: a `can` naming a permission `permissions.rs` doesn't
    /// have, a queue handled twice.
    pub fn check(&self) -> Result<(), String> {
        if let Some(p) = self.types.problems.first() {
            return Err(p.clone());
        }
        for r in &self.routes {
            if let Auth::Can(p) = r.auth
                && !self.permissions.has(p)
            {
                return Err(format!(
                    "{} {} needs {p:?}, which permissions.rs doesn't define",
                    r.method, r.path
                ));
            }
        }
        let mut queues = HashSet::new();
        for (q, _, _) in &self.jobs {
            if !queues.insert(*q) {
                return Err(format!("jobs on {q:?} have two handlers"));
            }
        }
        Ok(())
    }

    /// What this backend wants to hear, for its hello.
    pub fn triggers(&self) -> Vec<TriggerSpec> {
        let mut out: Vec<TriggerSpec> = self
            .mqtt
            .iter()
            .map(|(f, _)| TriggerSpec::Mqtt {
                filter: (*f).to_owned(),
            })
            .collect();
        out.extend(self.every.iter().map(|(n, ms, _)| TriggerSpec::Every {
            name: n.clone(),
            millis: *ms,
        }));
        out.extend(
            self.device
                .iter()
                .map(|(e, _)| TriggerSpec::Device { events: e.clone() }),
        );
        out.extend(self.jobs.iter().map(|(q, c, _)| TriggerSpec::Job {
            queue: (*q).to_owned(),
            concurrency: *c,
        }));
        out
    }

    /// The manifest: routes with who may call them, triggers, permissions.
    pub fn describe(&self) -> serde_json::Value {
        let auth = |a: &Auth| match a {
            Auth::Public => json!("public"),
            Auth::SignedIn => json!("signed_in"),
            Auth::Roles(r) => json!({ "roles": r }),
            Auth::Can(p) => json!({ "can": p }),
            Auth::Device => json!("device"),
        };
        json!({
            "name": self.name,
            "version": self.version,
            "websockets": self.sockets.iter().map(|w| json!({ "path": w.path, "auth": auth(&w.auth) })).collect::<Vec<_>>(),
            "routes": self.routes.iter().map(|r| json!({
                "method": r.method.as_str(), "path": r.path, "auth": auth(&r.auth), "inputs": r.inputs, "output": r.output,
                "body_limit": r.limits.body(), "timeout_ms": r.limits.timeout().as_millis() as u64,
            })).collect::<Vec<_>>(),
            "channels": self.channels.iter().map(|c| json!({ "name": c.name, "message": c.message })).collect::<Vec<_>>(),
            "types": self.types.types,
            "mqtt": self.mqtt.iter().map(|(f, _)| f).collect::<Vec<_>>(),
            "every": self.every.iter().map(|(n, ms, _)| json!({ "name": n, "millis": ms })).collect::<Vec<_>>(),
            "device": self.device.iter().map(|(e, _)| e).collect::<Vec<_>>(),
            "jobs": self.jobs.iter().map(|(q, c, _)| json!({ "queue": q, "concurrency": c })).collect::<Vec<_>>(),
            "background": self.background.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            "permissions": self.permissions.entries().map(|(p, r)| json!({ "permission": p, "roles": r })).collect::<Vec<_>>(),
            "migrations": self.migrations.as_ref().map(|m| m.names()),
        })
    }
}
