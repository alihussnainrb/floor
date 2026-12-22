//! Idle apps: an app (or backend) whose floor.toml says `idle = "15m"` is stopped after that long
//! with no request through the gateway and no trigger from the engine, and started again by the
//! next one, on the same port, before that request or trigger goes on. Ticks don't count: a
//! sleeping backend's ticks are skipped. For staging environments and quiet tools.
//!
//! Which apps take part comes from the database (what serves, and its target's `idle_secs`),
//! re-read by the sweep every 30 s, so deploys, rollbacks and restarts need nothing else.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use uuid::Uuid;

use crate::DeploysState;
use crate::apps;
use crate::deployments::event;

/// How often the sweep runs.
const SWEEP: Duration = Duration::from_secs(30);

struct App {
    id: Uuid,
    project: String,
    port: u16,
    upstream: String,
    unit: String,
    idle: Duration,
    settings: Value,
    last: Mutex<Instant>,
    asleep: AtomicBool,
    /// Held while it starts: one start, everyone waits for it.
    waking: tokio::sync::Mutex<()>,
}

#[derive(Default)]
pub struct Idle {
    apps: RwLock<HashMap<Uuid, Arc<App>>>,
}

impl Idle {
    /// Apps of a deleted project: no request or trigger wakes them any more.
    pub(crate) fn forget(&self, ids: &[Uuid]) {
        let mut apps = self.apps.write().expect("idle lock");
        apps.retain(|id, _| !ids.contains(id));
    }
}

type Waking = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

impl Idle {
    fn find(&self, pick: impl Fn(&App) -> bool) -> Vec<Arc<App>> {
        self.apps
            .read()
            .expect("idle lock")
            .values()
            .filter(|a| pick(a))
            .cloned()
            .collect()
    }
}

fn touch(s: &DeploysState, apps: Vec<Arc<App>>) -> Option<Waking> {
    let mut asleep = vec![];
    for a in apps {
        *a.last.lock().expect("idle lock") = Instant::now();
        if a.asleep.load(Ordering::Acquire) {
            asleep.push(a);
        }
    }
    if asleep.is_empty() {
        return None;
    }
    let s = s.clone();
    Some(Box::pin(async move {
        for a in asleep {
            wake(&s, &a).await;
        }
    }))
}

/// For the gateway: a request is going to `upstream`.
pub fn upstream_activity(
    s: &DeploysState,
) -> impl Fn(&str) -> Option<Waking> + Send + Sync + 'static {
    let s = s.clone();
    move |upstream: &str| {
        let apps = s.idle.find(|a| a.upstream == upstream);
        if apps.is_empty() {
            None
        } else {
            touch(&s, apps)
        }
    }
}

/// For the engine: a trigger is going to `project`'s backend.
pub fn project_activity(
    s: &DeploysState,
) -> impl Fn(&str) -> Option<Waking> + Send + Sync + 'static {
    let s = s.clone();
    move |project: &str| {
        let apps = s.idle.find(|a| a.project == project);
        if apps.is_empty() {
            None
        } else {
            touch(&s, apps)
        }
    }
}

async fn wake(s: &DeploysState, a: &App) {
    let _held = a.waking.lock().await;
    if !a.asleep.load(Ordering::Acquire) {
        return;
    }
    let started = Instant::now();
    let result = async {
        apps::launch(s, a.id, a.port, &a.settings).await?;
        let health = a.settings["health_path"].as_str().unwrap_or("/");
        apps::ready(s, a.id, &a.unit, a.port, health).await
    }
    .await;
    match result {
        Ok(()) => {
            a.asleep.store(false, Ordering::Release);
            *a.last.lock().expect("idle lock") = Instant::now();
            event(
                s,
                a.id,
                "info",
                format!(
                    "Woke up for a request or trigger in {:.1} s",
                    started.elapsed().as_secs_f64()
                ),
            )
            .await;
        }
        Err(e) => {
            tracing::warn!(deployment = %a.id, error = %e, "waking an idle app failed");
            event(s, a.id, "error", format!("Waking up failed: {e}")).await;
        }
    }
}

/// Reads which serving apps are idle-stopped, and stops those idle long enough.
async fn sweep(s: &DeploysState) -> floor_core::Result<()> {
    let rows: Vec<(Uuid, String, Value, Value)> = sqlx::query_as(
        "SELECT d.id, p.slug, d.artifact, t.settings FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.targets t ON t.id = a.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE t.kind = 'app' AND (t.settings->>'idle_secs') IS NOT NULL",
    )
    .fetch_all(&s.db)
    .await?;
    {
        let mut apps = s.idle.apps.write().expect("idle lock");
        let mut next = HashMap::new();
        for (id, project, artifact, settings) in rows {
            let port = artifact["port"].as_u64().and_then(|p| p.try_into().ok());
            let (Some(port), Some(idle)) = (port, settings["idle_secs"].as_u64()) else {
                continue;
            };
            let app = match apps.remove(&id) {
                Some(a) => a,
                None => Arc::new(App {
                    id,
                    project,
                    port,
                    upstream: apps::upstream(port),
                    unit: apps::unit_name(id),
                    idle: Duration::from_secs(idle),
                    settings,
                    last: Mutex::new(Instant::now()),
                    asleep: AtomicBool::new(false),
                    waking: tokio::sync::Mutex::new(()),
                }),
            };
            next.insert(id, app);
        }
        *apps = next;
    }
    for a in s.idle.find(|_| true) {
        if a.asleep.load(Ordering::Acquire) {
            continue;
        }
        let quiet = a.last.lock().expect("idle lock").elapsed();
        if quiet < a.idle {
            continue;
        }
        // Not while it's being woken.
        let Ok(_held) = a.waking.try_lock() else {
            continue;
        };
        apps::halt(s, &a.unit).await;
        a.asleep.store(true, Ordering::Release);
        event(
            s,
            a.id,
            "info",
            format!(
                "Stopped after {} min with no request or trigger",
                quiet.as_secs() / 60
            ),
        )
        .await;
    }
    Ok(())
}

pub(crate) fn spawn(s: &DeploysState) {
    let s = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP);
        loop {
            tick.tick().await;
            if let Err(e) = sweep(&s).await {
                tracing::warn!(error = %e, "the idle-app sweep failed");
            }
        }
    });
}
