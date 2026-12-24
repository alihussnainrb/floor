//! The app: what the build step registered from the backend's files.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use crate::link::TriggerSpec;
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

/// `resource:action` → the roles allowed, and those allowed only inside a limit (`user(own)`).
#[derive(Clone, Default)]
pub struct Permissions {
    map: BTreeMap<String, Grants>,
    limits: BTreeMap<String, crate::limit::LimitFn>,
}

/// Who has one permission.
#[derive(Debug, Clone, Default)]
struct Grants {
    /// On every record.
    roles: Vec<String>,
    /// Only on records inside one of these limits.
    limited: BTreeMap<String, Vec<String>>,
    /// Organization roles that have it (`"org:technician"`). Floor gives it to them when this
    /// goes live, and says so in the user's `org_permissions`.
    org_roles: Vec<String>,
}

/// How `permissions.rs` marks an organization role: `"org:technician"`.
const ORG: &str = "org:";

impl std::fmt::Debug for Permissions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Permissions")
            .field("map", &self.map)
            .field("limits", &self.limits.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Permissions {
    pub fn new(entries: &[(&str, &[&str])]) -> Self {
        let mut p = Self::default();
        for (perm, roles) in entries {
            p.define(perm);
            for r in *roles {
                p.allow(perm, r, &[]);
            }
        }
        p
    }

    /// A permission, which nobody has yet.
    pub fn define(&mut self, perm: &str) {
        self.map.entry(perm.to_owned()).or_default();
    }

    /// Gives `role` a permission: on every record, or only inside `limits` when there are any.
    /// `org:technician` is an organization role.
    pub fn allow(&mut self, perm: &str, role: &str, limits: &[&str]) {
        let g = self.map.entry(perm.to_owned()).or_default();
        if let Some(org) = role.strip_prefix(ORG)
            && limits.is_empty()
        {
            g.org_roles.push(org.to_owned());
        } else if limits.is_empty() {
            g.roles.push(role.to_owned());
        } else {
            g.limited
                .entry(role.to_owned())
                .or_default()
                .extend(limits.iter().map(|l| (*l).to_owned()));
        }
    }

    /// What a limit is: the keys the caller has in it (`group = groups_of` in `permissions.rs`).
    pub fn limit<F, Fut>(&mut self, name: &str, f: F)
    where
        F: Fn(crate::Cx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = crate::Result<Vec<String>>> + Send + 'static,
    {
        self.limits
            .insert(name.to_owned(), Arc::new(move |cx| Box::pin(f(cx))));
    }

    pub fn has(&self, perm: &str) -> bool {
        self.map.contains_key(perm)
    }

    /// Whether `roles` have it on every record. A role with a limit doesn't.
    pub fn allows(&self, roles: &[String], perm: &str) -> bool {
        self.map
            .get(perm)
            .is_some_and(|g| roles.iter().any(|r| g.roles.contains(r)))
    }

    /// The limits `roles` have it inside of: none when they don't have it, or have it on
    /// every record.
    pub fn limits(&self, roles: &[String], perm: &str) -> BTreeSet<&str> {
        if self.allows(roles, perm) {
            return BTreeSet::new();
        }
        self.map
            .get(perm)
            .into_iter()
            .flat_map(|g| roles.iter().filter_map(|r| g.limited.get(r)))
            .flatten()
            .map(String::as_str)
            .collect()
    }

    pub(crate) fn limit_fn(&self, name: &str) -> Option<&crate::limit::LimitFn> {
        self.limits.get(name)
    }

    /// Whether some role has it only inside a limit.
    pub fn is_limited(&self, perm: &str) -> bool {
        self.map.get(perm).is_some_and(|g| !g.limited.is_empty())
    }

    /// Each role that has it only inside limits, and which.
    pub fn limited(&self, perm: &str) -> impl Iterator<Item = (&str, &[String])> {
        self.map
            .get(perm)
            .into_iter()
            .flat_map(|g| g.limited.iter())
            .map(|(r, l)| (r.as_str(), l.as_slice()))
    }

    /// The organization roles that have it.
    pub fn org_roles(&self, perm: &str) -> &[String] {
        self.map.get(perm).map_or(&[], |g| &g.org_roles)
    }

    /// An organization role with a limit. Floor gives those their permissions, and it knows
    /// nothing of the app's records.
    fn limited_org_role(&self) -> Option<(&str, &str)> {
        self.map.iter().find_map(|(p, g)| {
            let role = g.limited.keys().find(|r| r.starts_with(ORG))?;
            Some((p.as_str(), role.as_str()))
        })
    }

    /// The permissions any of `roles` has on every record, in order.
    pub fn for_roles(&self, roles: &[String]) -> Vec<&str> {
        self.map
            .iter()
            .filter(|(_, g)| roles.iter().any(|r| g.roles.contains(r)))
            .map(|(p, _)| p.as_str())
            .collect()
    }

    /// The permissions `role` has on every record, in order.
    pub fn of_role(&self, role: &str) -> Vec<&str> {
        self.for_roles(&[role.to_owned()])
    }

    /// Each permission and the roles that have it on every record.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.map
            .iter()
            .map(|(p, g)| (p.as_str(), g.roles.as_slice()))
    }

    /// A limit nobody defined.
    fn undefined_limit(&self) -> Option<(&str, &str)> {
        self.map.iter().find_map(|(p, g)| {
            g.limited
                .values()
                .flatten()
                .find(|l| *l != "own" && !self.limits.contains_key(*l))
                .map(|l| (p.as_str(), l.as_str()))
        })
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

/// A route's extra rules (`#[post(signed_in, org, audit)]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RouteFlags {
    /// The caller needs an active organization (a device, to be in one); 403 otherwise.
    pub org: bool,
    /// Each call that reaches the handler is written to the project's audit log: who, their
    /// organization, the route, the status and the request's id.
    pub audit: bool,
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
    pub flags: RouteFlags,
    pub handler: HttpFn,
    pub inputs: Vec<Input>,
    pub output: Output,
    /// The handler takes a [`crate::Limit`].
    pub takes_limit: bool,
}

/// A realtime channel: `app:<name>` and its messages.
pub(crate) struct ChannelDef {
    pub name: &'static str,
    pub message: Shape,
    pub can: Option<&'static str>,
    pub org: bool,
}

/// A batched MQTT handler (`#[mqtt("+/telemetry", batch = 500, window = "1s")]`).
pub(crate) struct MqttBatchDef {
    pub filter: &'static str,
    pub max: u32,
    pub window_ms: u64,
    pub handler: TriggerFn,
}

pub struct App {
    pub(crate) name: &'static str,
    pub(crate) version: &'static str,
    pub(crate) routes: Vec<Route>,
    pub(crate) sockets: Vec<WsRoute>,
    pub(crate) mqtt: Vec<(&'static str, TriggerFn)>,
    pub(crate) mqtt_batches: Vec<MqttBatchDef>,
    pub(crate) every: Vec<(String, u64, TickFn)>,
    /// (name, schedule, time zone, handler).
    pub(crate) cron: Vec<(String, String, Option<String>, TickFn)>,
    pub(crate) device: Vec<(Vec<String>, TriggerFn)>,
    pub(crate) events: Vec<(Vec<String>, TriggerFn)>,
    pub(crate) jobs: Vec<(&'static str, u16, TriggerFn)>,
    pub(crate) background: Vec<(String, BackgroundFn)>,
    pub(crate) permissions: Permissions,
    pub(crate) migrations: Option<Arc<crate::migrate::Migrations>>,
    pub(crate) channels: Vec<ChannelDef>,
    pub(crate) before: Vec<crate::hooks::Hook<crate::hooks::BeforeFn>>,
    pub(crate) after: Vec<crate::hooks::Hook<crate::hooks::AfterFn>>,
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
            mqtt: Vec::new(),
            mqtt_batches: Vec::new(),
            every: Vec::new(),
            cron: Vec::new(),
            device: Vec::new(),
            events: Vec::new(),
            jobs: Vec::new(),
            background: Vec::new(),
            permissions: Permissions::default(),
            migrations: None,
            channels: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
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
    pub fn ws<H: crate::ws::WsHandler<A>, A>(&mut self, path: &'static str, auth: Auth, h: H) {
        let handler: crate::ws::WsFn = Arc::new(move |cx, up| h.clone().call(cx, up));
        self.sockets.push(WsRoute {
            path,
            auth,
            handler,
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
        self.route_full(method, path, auth, limits, RouteFlags::default(), h);
    }

    /// A route with its limits and flags (`org`, `audit`).
    pub fn route_full<H, T>(
        &mut self,
        method: Method,
        path: &'static str,
        auth: Auth,
        limits: Limits,
        flags: RouteFlags,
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
            flags,
            handler,
            inputs,
            output,
            takes_limit: <H as Handler<T>>::takes_limit(),
        });
    }

    /// A hook before every route under `prefix` (all when `None`), from `hooks.rs`'s
    /// `#[before]`; see [`crate::hooks`].
    pub fn before<H: crate::hooks::BeforeHook>(&mut self, prefix: Option<&'static str>, h: H) {
        self.before.push(crate::hooks::Hook {
            prefix,
            run: Arc::new(move |cx, req| h.clone().call(cx, req)),
        });
    }

    /// A hook after every response under `prefix`, from `hooks.rs`'s `#[after]`.
    pub fn after<H: crate::hooks::AfterHook>(&mut self, prefix: Option<&'static str>, h: H) {
        self.after.push(crate::hooks::Hook {
            prefix,
            run: Arc::new(move |cx, req, res| h.clone().call(cx, req, res)),
        });
    }

    /// A realtime channel declared in `channels.rs` (the build step registers each).
    pub fn channel<C: Channel>(&mut self, _ident: &'static str) {
        let message = <C::Message as Type>::shape(&mut self.types);
        self.channels.push(ChannelDef {
            name: C::NAME,
            message,
            can: C::CAN,
            org: C::ORG,
        });
    }

    /// MQTT messages on `filter` in batches of up to `max`, or what arrived within `window_ms`
    /// of a batch's first message (`#[mqtt("+/telemetry", batch = 500, window = "1s")]`).
    pub fn mqtt_batch<H, A>(&mut self, filter: &'static str, max: u32, window_ms: u64, h: H)
    where
        H: TriggerHandler<A>,
    {
        self.mqtt_batches.push(MqttBatchDef {
            filter,
            max,
            window_ms,
            handler: Arc::new(move |cx, project, t| h.clone().call(cx, project, t)),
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

    /// A cron schedule (`#[cron("0 2 * * *")]`), read in `timezone` (the project's when `None`).
    /// Its runs come as jobs, so one that falls during a deploy runs on the new version.
    pub fn cron<H: TickHandler>(
        &mut self,
        name: &str,
        schedule: &str,
        timezone: Option<&str>,
        h: H,
    ) {
        self.cron.push((
            name.to_owned(),
            schedule.to_owned(),
            timezone.map(str::to_owned),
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

    /// The project's events (`message.received`, `alert.*`, …); none means all.
    pub fn event<H, A>(&mut self, patterns: &[&str], h: H)
    where
        H: TriggerHandler<A>,
    {
        self.events.push((
            patterns.iter().map(|e| (*e).to_owned()).collect(),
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
        if let Some((p, role)) = self.permissions.limited_org_role() {
            return Err(format!(
                "permissions.rs limits {role:?} in {p:?}, but an organization role can't have a \
                 limit: give it the permission in full, or leave it out"
            ));
        }
        if let Some((p, l)) = self.permissions.undefined_limit() {
            return Err(format!(
                "permissions.rs limits {p:?} to {l:?} but doesn't say what that is: add `; {l} = \
                 <an async fn giving the caller's keys>` at its end"
            ));
        }
        for r in &self.routes {
            let Auth::Can(p) = r.auth else {
                if r.takes_limit {
                    return Err(format!(
                        "{} {} takes a Limit, which needs `can = \"…\"` on the route",
                        r.method, r.path
                    ));
                }
                continue;
            };
            if !self.permissions.has(p) {
                return Err(format!(
                    "{} {} needs {p:?}, which permissions.rs doesn't define",
                    r.method, r.path
                ));
            }
            if self.permissions.is_limited(p) && !r.takes_limit {
                return Err(format!(
                    "{} {} needs {p:?}, which some roles have only on certain records: take \
                     `limit: Limit` in the handler and check each record with it",
                    r.method, r.path
                ));
            }
        }
        for w in &self.sockets {
            if let Auth::Can(p) = w.auth
                && self.permissions.is_limited(p)
            {
                return Err(format!(
                    "websocket {} needs {p:?}, which some roles have only on certain records: \
                     make it `signed_in` and ask `cx.limit({p:?})` in the handler",
                    w.path
                ));
            }
        }
        for c in &self.channels {
            if let Some(p) = c.can
                && !self.permissions.has(p)
            {
                return Err(format!(
                    "channel {:?} needs {p:?}, which permissions.rs doesn't define",
                    c.name
                ));
            }
            // Everyone who may listen hears every message.
            if let Some(p) = c.can
                && self.permissions.is_limited(p)
            {
                return Err(format!(
                    "channel {:?} needs {p:?}, which some roles have only on certain records: a \
                     channel can't be limited, so give it a permission of its own",
                    c.name
                ));
            }
        }
        let mut names = HashSet::new();
        for c in &self.channels {
            if !names.insert(c.name) {
                return Err(format!("two channels are named {:?}", c.name));
            }
        }
        let mut filters = HashSet::new();
        for b in &self.mqtt_batches {
            if !(1..=5000).contains(&b.max) {
                return Err(format!(
                    "mqtt {:?}: a batch is 1 to 5000 messages",
                    b.filter
                ));
            }
            if !(10..=60_000).contains(&b.window_ms) {
                return Err(format!(
                    "mqtt {:?}: a batch window is 10 ms to 60 s",
                    b.filter
                ));
            }
            if !filters.insert(b.filter) {
                return Err(format!("mqtt {:?} has two batched handlers", b.filter));
            }
        }
        let mut queues = HashSet::new();
        for (q, _, _) in &self.jobs {
            if q.starts_with("floor.") {
                return Err(format!(
                    "queue {q:?}: names starting with floor. are Floor's own"
                ));
            }
            if !queues.insert(*q) {
                return Err(format!("jobs on {q:?} have two handlers"));
            }
        }
        let mut crons = HashSet::new();
        for (n, _, _, _) in &self.cron {
            if !crons.insert(n.as_str()) {
                return Err(format!("two cron handlers are named {n:?}"));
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
        out.extend(self.cron.iter().map(|(n, s, tz, _)| TriggerSpec::Cron {
            name: n.clone(),
            schedule: s.clone(),
            timezone: tz.clone(),
        }));
        out.extend(self.events.iter().map(|(p, _)| TriggerSpec::Event {
            patterns: p.clone(),
        }));
        out.extend(self.mqtt_batches.iter().map(|b| TriggerSpec::MqttBatch {
            filter: b.filter.to_owned(),
            max: b.max,
            window_ms: b.window_ms,
        }));
        // Every declared channel, so a project that only allows declared channels knows them;
        // `can` becomes the roles permissions.rs gives it, plus the permission itself for
        // organization roles.
        out.extend(self.channels.iter().map(|c| {
            TriggerSpec::Channel {
                name: c.name.to_owned(),
                roles: c
                    .can
                    .map(|p| {
                        self.permissions
                            .entries()
                            .find(|(name, _)| *name == p)
                            .map(|(_, r)| r.to_vec())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default(),
                permission: c.can.map(str::to_owned),
                org: c.org,
            }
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
                "org": r.flags.org, "audit": r.flags.audit,
            })).collect::<Vec<_>>(),
            "channels": self.channels.iter().map(|c| json!({ "name": c.name, "message": c.message, "can": c.can, "org": c.org })).collect::<Vec<_>>(),
            "types": self.types.types,
            "mqtt": self.mqtt.iter().map(|(f, _)| f).collect::<Vec<_>>(),
            "mqtt_batches": self.mqtt_batches.iter().map(|b| json!({ "filter": b.filter, "max": b.max, "window_ms": b.window_ms })).collect::<Vec<_>>(),
            "every": self.every.iter().map(|(n, ms, _)| json!({ "name": n, "millis": ms })).collect::<Vec<_>>(),
            "device": self.device.iter().map(|(e, _)| e).collect::<Vec<_>>(),
            "events": self.events.iter().map(|(e, _)| e).collect::<Vec<_>>(),
            "jobs": self.jobs.iter().map(|(q, c, _)| json!({ "queue": q, "concurrency": c })).collect::<Vec<_>>(),
            "cron": self.cron.iter().map(|(n, s, tz, _)| json!({ "name": n, "schedule": s, "timezone": tz })).collect::<Vec<_>>(),
            "background": self.background.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            "hooks": {
                "before": self.before.iter().map(|h| h.prefix.unwrap_or("/")).collect::<Vec<_>>(),
                "after": self.after.iter().map(|h| h.prefix.unwrap_or("/")).collect::<Vec<_>>(),
            },
            "permissions": self.permissions.entries().map(|(p, r)| {
                let mut v = json!({ "permission": p, "roles": r });
                if self.permissions.is_limited(p) {
                    v["limited"] = self.permissions.limited(p).map(|(r, l)| (r.to_owned(), json!(l))).collect::<serde_json::Map<_, _>>().into();
                }
                let org_roles = self.permissions.org_roles(p);
                if !org_roles.is_empty() {
                    v["org_roles"] = json!(org_roles);
                }
                v
            }).collect::<Vec<_>>(),
            "migrations": self.migrations.as_ref().map(|m| m.names()),
        })
    }
}
