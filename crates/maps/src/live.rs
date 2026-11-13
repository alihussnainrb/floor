//! Changes to things as they happen: `GET /v1/live` (SSE) gets each one its caller may see, and
//! the owner's Floor project gets it on the realtime hub as `app:maps.<layer>`.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// upsert, status, delete or live.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub layer: String,
    pub id: String,
    pub fid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<Value>,
    /// On `live`: what the thing shows now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<Value>,
}

impl Change {
    pub fn new(kind: &'static str, layer: &str, id: &str, at: OffsetDateTime) -> Self {
        Self {
            kind,
            layer: layer.to_owned(),
            id: id.to_owned(),
            fid: format!("{layer}/{id}"),
            status: String::new(),
            at,
            feature: None,
            live: None,
        }
    }
}

pub struct Broker {
    tx: broadcast::Sender<Arc<Vec<Change>>>,
    listeners: Arc<AtomicUsize>,
}

impl Default for Broker {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(1024).0,
            listeners: Arc::default(),
        }
    }
}

struct Listening(Arc<AtomicUsize>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Broker {
    pub fn publish(&self, changes: Vec<Change>) {
        if !changes.is_empty() {
            let _ = self.tx.send(Arc::new(changes));
        }
    }

    pub fn listeners(&self) -> usize {
        self.listeners.load(Ordering::Relaxed)
    }

    /// Every change `filter` lets through (and as it rewrites it). A listener too slow to keep
    /// up is let go, as mapsd did; its map reconnects and reloads.
    /// `allowed` is asked every 30 seconds (and before each batch): the stream ends once it says
    /// no, so a revoked key stops hearing changes at once, not when the map reconnects.
    pub fn serve<F, A>(
        &self,
        filter: F,
        allowed: A,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>> + use<F, A>>
    where
        F: Fn(&Change) -> Option<Change> + Send + 'static,
        A: Fn() -> bool + Send + 'static,
    {
        self.listeners.fetch_add(1, Ordering::Relaxed);
        let guard = Listening(self.listeners.clone());
        let rx = self.tx.subscribe();
        let tick = tokio::time::interval(Duration::from_secs(30));
        let first = futures_util::stream::once(async { Ok(Event::default().comment("connected")) });
        let rest = futures_util::stream::unfold(
            (rx, filter, allowed, tick, guard, Vec::<Event>::new()),
            |(mut rx, filter, allowed, mut tick, guard, mut queue)| async move {
                loop {
                    if let Some(e) = queue.pop() {
                        return Some((Ok(e), (rx, filter, allowed, tick, guard, queue)));
                    }
                    tokio::select! {
                        got = rx.recv() => match got {
                            Ok(batch) => {
                                if !allowed() {
                                    return None;
                                }
                                queue = batch
                                    .iter()
                                    .filter_map(&filter)
                                    .map(|c| {
                                        Event::default()
                                            .event("change")
                                            .data(serde_json::to_string(&c).unwrap_or_default())
                                    })
                                    .rev()
                                    .collect();
                            }
                            Err(_) => return None,
                        },
                        _ = tick.tick() => {
                            if !allowed() {
                                return None;
                            }
                        }
                    }
                }
            },
        );
        Sse::new(futures_util::StreamExt::chain(first, rest)).keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
    }
}
