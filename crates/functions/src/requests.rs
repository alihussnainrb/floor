//! Requests from callers, for the gateway: which version a route goes to, whether the project may
//! have the call, and what it's billed for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use floor_core::meter;
use floor_engine::functions::{Instance, Instances as _, Upstream, Version};
use floor_engine::services::BoxFut;
use floor_gateway::functions::{Functions, Open, Refused};
use uuid::Uuid;

use crate::Pool;

/// Requests a project's functions work on at once. One instance serves them all, so more would
/// only wait inside it, in its memory.
const MOST_AT_ONCE: usize = 256;
/// What a function without routes in its manifest (a server of its own) has to start answering.
const USUAL: Duration = Duration::from_secs(60);
/// The framework itself answers when a route's time is up: it gets the chance to.
const GRACE: Duration = Duration::from_secs(5);

/// Which versions the gateway's routes go to.
#[derive(Clone)]
pub struct Requests {
    inner: Arc<Inner>,
}

struct Inner {
    pool: Pool,
    routes: RwLock<HashMap<Uuid, Arc<Version>>>,
    /// What's being worked on, by project.
    at_once: Arc<Mutex<HashMap<String, usize>>>,
}

impl Requests {
    /// Give it to `floor_gateway::GatewayState::set_functions`.
    pub fn new(pool: Pool) -> Self {
        Self {
            inner: Arc::new(Inner {
                pool,
                routes: RwLock::default(),
                at_once: Arc::default(),
            }),
        }
    }

    /// From now on this route's requests go to this version.
    pub fn serve(&self, route: Uuid, v: Arc<Version>) {
        let mut routes = self.inner.routes.write().expect("routes lock");
        routes.insert(route, v);
    }

    pub fn unserve(&self, route: Uuid) {
        self.inner
            .routes
            .write()
            .expect("routes lock")
            .remove(&route);
    }

    /// Every route at once, as the database has them.
    pub fn serve_only(&self, all: HashMap<Uuid, Arc<Version>>) {
        *self.inner.routes.write().expect("routes lock") = all;
    }

    /// The version a route goes to.
    pub fn version(&self, route: Uuid) -> Option<Arc<Version>> {
        let routes = self.inner.routes.read().expect("routes lock");
        routes.get(&route).cloned()
    }

    /// One of the project's places among [`MOST_AT_ONCE`].
    fn turn(&self, project: &str) -> Option<Turn> {
        let mut all = self.inner.at_once.lock().expect("requests lock");
        let n = all.entry(project.to_owned()).or_default();
        if *n >= MOST_AT_ONCE {
            return None;
        }
        *n += 1;
        Some(Turn {
            project: project.to_owned(),
            all: self.inner.at_once.clone(),
        })
    }
}

struct Turn {
    project: String,
    all: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut all = self.all.lock().expect("requests lock");
        if let Some(n) = all.get_mut(&self.project) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.project);
            }
        }
    }
}

/// A request at an instance. The project pays for it when it's over, whatever came of it.
struct Call {
    turn: Turn,
    since: Instant,
    _instance: Instance,
}

impl Drop for Call {
    fn drop(&mut self) {
        let took = self.since.elapsed();
        meter::add(&self.turn.project, meter::FUNCTION_CALLS, 1);
        // Wall time, at least 1 ms a call (not billed).
        let ms = took.as_millis().clamp(1, i64::MAX as u128) as i64;
        meter::add(&self.turn.project, meter::FUNCTION_WALL_MS, ms);
        metrics::histogram!("floor_functions_request_seconds",
            "project" => self.turn.project.clone())
        .record(took.as_secs_f64());
    }
}

/// How long the version's slowest route may take.
fn within(v: &Version) -> Duration {
    v.manifest
        .routes
        .iter()
        .map(|r| r.timeout + GRACE)
        .max()
        .unwrap_or(USUAL)
}

fn refused(status: StatusCode, code: &'static str, message: &'static str, after: u32) -> Refused {
    Refused {
        status,
        code,
        message,
        retry_after: (after > 0).then_some(after),
    }
}

impl Functions for Requests {
    fn open(&self, route: Uuid) -> BoxFut<'_, Result<Open, Refused>> {
        Box::pin(async move {
            let Some(v) = self.version(route) else {
                return Err(refused(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "Nothing serves this address yet.",
                    10,
                ));
            };
            if meter::stopped(&v.project, meter::FUNCTION_CALLS) {
                return Err(refused(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "paused",
                    "This service is paused.",
                    0,
                ));
            }
            if !meter::admit(&v.project, meter::FUNCTION_CALLS) {
                return Err(refused(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too_many",
                    "This service gets more requests than it can take. Try again in a moment.",
                    1,
                ));
            }
            let Some(turn) = self.turn(&v.project) else {
                metrics::counter!("floor_functions_requests_refused_total",
                    "project" => v.project.clone())
                .increment(1);
                return Err(refused(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "busy",
                    "This service is busy. Try again in a moment.",
                    1,
                ));
            };
            // (Why it doesn't start is in the project's log.)
            let unavailable = || {
                refused(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "This service isn't available right now. Try again in a moment.",
                    2,
                )
            };
            let instance = self.inner.pool.acquire(&v).await.map_err(|e| {
                tracing::debug!(project = %v.project, error = %e, "a request without an instance");
                unavailable()
            })?;
            let Upstream::Unix(socket) = instance.at.clone() else {
                return Err(unavailable());
            };
            Ok(Open {
                socket,
                within: within(&v),
                hold: Box::new(Call {
                    turn,
                    since: Instant::now(),
                    _instance: instance,
                }),
            })
        })
    }
}
