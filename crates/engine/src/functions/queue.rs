//! What waits for one project's functions.
//!
//! Each handler has lanes, and a lane is one device's events for it: a lane hands out one piece
//! of work at a time, in order, and gives the next only when that one is over. A batched handler
//! has a single lane that hands out up to `max` messages. Handlers take turns, so a flood on one
//! can't starve another's jobs.
//!
//! What may wait is capped by count and bytes. Past the caps the oldest waiting event goes
//! first, and one device may hold only a tenth of the room, so a chatty device pushes out its
//! own events before anyone else's. Jobs aren't counted: their queue holds them to the handler's
//! concurrency, and they're never dropped here.
//!
//! No clock, task or lock in here: [`super`] owns those.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use time::OffsetDateTime;
use uuid::Uuid;

use super::manifest::BatchOf;
use crate::JobRef;

/// The most payload in one batch: what a request body can carry comfortably.
const MAX_BATCH_BYTES: usize = 2 * 1024 * 1024;

/// An MQTT message, shared by every handler that hears it.
#[derive(Debug)]
pub(super) struct Message {
    /// The full topic, `<project>/<device>/…`.
    pub topic: String,
    pub payload: Bytes,
    pub retain: bool,
    pub at: OffsetDateTime,
}

impl Message {
    /// The first level after the project's prefix: a device's hardware id, by Floor's layout.
    pub fn device(&self) -> &str {
        self.topic.split('/').nth(1).unwrap_or_default()
    }
}

/// A job claimed for a handler.
#[derive(Debug, Clone)]
pub(super) struct Claimed {
    pub job: JobRef,
    pub json: String,
    pub attempt: u32,
    /// Its queue won't retry it after this attempt.
    pub last: bool,
    /// How many attempts its queue makes.
    pub tries: u32,
    /// How long it had been due when it was claimed.
    pub waited: Duration,
    /// When its lease runs out: it must be finished before.
    pub until: Instant,
}

#[derive(Debug, Clone)]
pub(super) enum Item {
    Mqtt(Arc<Message>),
    Device {
        event: String,
        device: String,
        json: Arc<str>,
        at: OffsetDateTime,
    },
    Event(Arc<crate::ProjectEvent>),
    Job(Box<Claimed>),
}

impl Item {
    fn bytes(&self) -> usize {
        // Roughly what keeping it costs, so many tiny ones count too.
        128 + match self {
            Item::Mqtt(m) => m.topic.len() + m.payload.len(),
            Item::Device { json, .. } => json.len(),
            Item::Event(e) => e.json.len(),
            Item::Job(j) => j.json.len(),
        }
    }
}

/// Something to deliver: one event, or a batch of them.
#[derive(Debug)]
pub(super) struct Work {
    pub handler: Arc<str>,
    pub lane: Arc<str>,
    /// `floor-event-id`: the same on every attempt.
    pub id: String,
    pub items: Vec<Item>,
    pub batch: bool,
    /// The attempt this is, from 1.
    pub attempt: u32,
    /// Since when it has waited for its turn: a batch, since it was full or its window over; one
    /// that's tried again, since its time came.
    pub since: Instant,
    /// The lane it came from: a deploy may have replaced it since.
    from: u64,
    counted: (usize, usize),
}

impl Work {
    /// The job it is, when it's one.
    pub fn job(&self) -> Option<&Claimed> {
        match self.items.first() {
            Some(Item::Job(j)) => Some(j),
            _ => None,
        }
    }
}

struct Waiting {
    seq: u64,
    item: Item,
    bytes: usize,
    since: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneState {
    /// A batch is filling; it goes when it's full or its window ends.
    Gathering,
    /// In its handler's `ready` list.
    Ready,
    /// Its work is being delivered.
    Busy,
    /// Its work failed and waits to be tried again.
    Backoff,
}

struct Lane {
    id: u64,
    waiting: VecDeque<Waiting>,
    waiting_bytes: usize,
    held: Option<Work>,
    state: LaneState,
    /// Since when a batch may go.
    full_since: Instant,
}

/// What a handler is to the queue: the same kind before and after a deploy keeps its events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shape {
    pub name: Arc<str>,
    pub kind: String,
    pub batch: Option<BatchOf>,
}

struct Lanes {
    kind: String,
    batch: Option<BatchOf>,
    lanes: HashMap<Arc<str>, Lane>,
    ready: VecDeque<Arc<str>>,
    /// Events waiting, for their turn or to be tried again; not those being delivered.
    waiting: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Caps {
    pub items: usize,
    pub bytes: usize,
}

/// Look at this lane again after this long (a batch's window).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Timer {
    pub handler: Arc<str>,
    pub lane: Arc<str>,
    pub after: Duration,
}

#[derive(Debug, Default)]
pub(super) struct Pushed {
    pub timer: Option<Timer>,
    /// The handlers of events dropped to make room, one entry each.
    pub dropped: Vec<Arc<str>>,
}

pub(super) struct Queue {
    caps: Caps,
    handlers: HashMap<Arc<str>, Lanes>,
    /// The handlers in turn.
    turn: Vec<Arc<str>>,
    next_turn: usize,
    /// Every waiting event that may be dropped, oldest first, and its lane.
    order: BTreeMap<u64, (Arc<str>, Arc<str>)>,
    next_id: u64,
    /// Events here, waiting or being delivered, and their bytes; jobs not counted.
    items: usize,
    bytes: usize,
}

impl Queue {
    pub fn new(caps: Caps) -> Self {
        Self {
            caps,
            handlers: HashMap::new(),
            turn: Vec::new(),
            next_turn: 0,
            order: BTreeMap::new(),
            next_id: 0,
            items: 0,
            bytes: 0,
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Takes the live version's handlers. What waits for one that's still there stays, in
    /// order; what's left with nobody to hear it comes back.
    pub fn set_handlers(&mut self, shapes: &[Shape], now: Instant) -> (Vec<Item>, Vec<Timer>) {
        let mut gone = Vec::new();
        let mut again = Vec::new();
        let old = std::mem::take(&mut self.handlers);
        for (name, mut h) in old {
            let new = shapes.iter().find(|s| s.name == name && s.kind == h.kind);
            if let Some(s) = new
                && s.batch.is_some() == h.batch.is_some()
            {
                h.batch = s.batch;
                self.handlers.insert(name, h);
                continue;
            }
            // Its lanes no longer fit: a handler that began (or stopped) batching gets its
            // events back one by one, oldest first.
            let mut left = Vec::new();
            for lane in h.lanes.into_values() {
                if let Some(held) = lane.held {
                    self.uncount(held.counted);
                    // A held event is older than anything waiting behind it.
                    let seq = lane.waiting.front().map_or(u64::MAX, |w| w.seq);
                    left.extend(held.items.into_iter().map(|i| (seq.saturating_sub(1), i)));
                }
                for w in lane.waiting {
                    if self.order.remove(&w.seq).is_some() {
                        self.uncount((1, w.bytes));
                    }
                    left.push((w.seq, w.item));
                }
            }
            left.sort_by_key(|(seq, _)| *seq);
            let left = left.into_iter().map(|(_, i)| i);
            match new {
                Some(s) => again.extend(left.map(|i| (s.name.clone(), i))),
                None => gone.extend(left),
            }
        }
        for s in shapes {
            self.handlers
                .entry(s.name.clone())
                .or_insert_with(|| Lanes {
                    kind: s.kind.clone(),
                    batch: s.batch,
                    lanes: HashMap::new(),
                    ready: VecDeque::new(),
                    waiting: 0,
                });
        }
        self.turn = shapes.iter().map(|s| s.name.clone()).collect();
        self.next_turn = 0;
        let mut timers = Vec::new();
        for (name, item) in again {
            timers.extend(self.push(&name, item, now).timer);
        }
        (gone, timers)
    }

    /// Whether `n` more of `device`'s messages can wait for each of `handlers` without dropping
    /// any that wait. True for more than ever fits once nothing waits: waiting longer won't help.
    pub fn has_room(&self, handlers: &[&Arc<str>], device: &str, n: usize) -> bool {
        if handlers.is_empty() || self.order.is_empty() {
            return true;
        }
        let most = (self.caps.items / 10).max(1);
        let lanes_have = handlers.iter().all(|name| {
            self.handlers
                .get(*name)
                .filter(|h| h.batch.is_none())
                .and_then(|h| h.lanes.get(device))
                .is_none_or(|l| l.waiting.is_empty() || l.waiting.len() + n <= most)
        });
        lanes_have
            && self.items + n * handlers.len() <= self.caps.items
            && self.bytes < self.caps.bytes
    }

    /// Adds an event for `handler`, dropping the oldest waiting ones when there's no room.
    pub fn push(&mut self, handler: &Arc<str>, item: Item, now: Instant) -> Pushed {
        let mut out = Pushed::default();
        let Some(h) = self.handlers.get(handler) else {
            return out;
        };
        let bytes = item.bytes();
        let is_job = matches!(item, Item::Job(_));
        let batch = h.batch;
        let key: Arc<str> = match &item {
            _ if batch.is_some() => Arc::from(""),
            Item::Mqtt(m) => Arc::from(m.device()),
            Item::Device { device, .. } => Arc::from(device.as_str()),
            // About a device: in order with its others. Otherwise on its own.
            Item::Event(e) => match e.device() {
                Some(d) => Arc::from(format!("d:{d}")),
                None => Arc::from(format!("e:{}", e.id)),
            },
            Item::Job(j) => Arc::from(j.job.id.simple().to_string()),
        };
        if !is_job {
            if batch.is_none() {
                let most = (self.caps.items / 10).max(1);
                while self
                    .handlers
                    .get(handler)
                    .and_then(|h| h.lanes.get(&key))
                    .is_some_and(|l| l.waiting.len() >= most)
                    && let Some(seq) = self.handlers[handler].lanes[&key]
                        .waiting
                        .front()
                        .map(|w| w.seq)
                {
                    out.dropped.extend(self.drop_event(seq));
                }
            }
            while self.items >= self.caps.items || self.bytes + bytes > self.caps.bytes {
                let Some((&seq, _)) = self.order.first_key_value() else {
                    // All the room is work already being delivered: this one has to go.
                    out.dropped.push(handler.clone());
                    return out;
                };
                out.dropped.extend(self.drop_event(seq));
            }
        }
        let seq = self.id();
        let lane_id = self.id();
        let Some(h) = self.handlers.get_mut(handler) else {
            return out;
        };
        let new = !h.lanes.contains_key(&key);
        let lane = h.lanes.entry(key.clone()).or_insert_with(|| Lane {
            id: lane_id,
            waiting: VecDeque::new(),
            waiting_bytes: 0,
            held: None,
            state: LaneState::Gathering,
            full_since: now,
        });
        lane.waiting.push_back(Waiting {
            seq,
            item,
            bytes,
            since: now,
        });
        lane.waiting_bytes += bytes;
        h.waiting += 1;
        if !is_job {
            self.order.insert(seq, (handler.clone(), key.clone()));
            self.items += 1;
            self.bytes += bytes;
        }
        let full = batch.is_none_or(|b| lane.waiting.len() >= b.max)
            || lane.waiting_bytes >= MAX_BATCH_BYTES;
        if lane.state == LaneState::Gathering {
            if full {
                lane.state = LaneState::Ready;
                lane.full_since = now;
                h.ready.push_back(key);
            } else if new && let Some(b) = batch {
                // The window starts with the batch's first message.
                out.timer = Some(Timer {
                    handler: handler.clone(),
                    lane: key,
                    after: b.window,
                });
            }
        }
        out
    }

    /// Drops the waiting event `seq`; its handler.
    fn drop_event(&mut self, seq: u64) -> Option<Arc<str>> {
        let (handler, key) = self.order.remove(&seq)?;
        let h = self.handlers.get_mut(&handler)?;
        let lane = h.lanes.get_mut(&key)?;
        // The oldest of all is the oldest of its lane.
        let w = lane.waiting.pop_front()?;
        debug_assert_eq!(w.seq, seq);
        lane.waiting_bytes -= w.bytes;
        h.waiting -= 1;
        if lane.waiting.is_empty()
            && lane.held.is_none()
            && matches!(lane.state, LaneState::Ready | LaneState::Gathering)
        {
            h.lanes.remove(&key);
            // Its place in `ready` stays behind; clear those out before they pile up.
            if h.ready.len() > 2 * h.lanes.len() + 64 {
                let mut seen = HashSet::new();
                let lanes = &h.lanes;
                h.ready.retain(|k| {
                    lanes.get(k).is_some_and(|l| l.state == LaneState::Ready)
                        && seen.insert(k.clone())
                });
            }
        }
        self.uncount((1, w.bytes));
        Some(handler)
    }

    fn uncount(&mut self, (items, bytes): (usize, usize)) {
        self.items = self.items.saturating_sub(items);
        self.bytes = self.bytes.saturating_sub(bytes);
    }

    /// The next thing to deliver, from the handler whose turn it is.
    pub fn next(&mut self) -> Option<Work> {
        for i in 0..self.turn.len() {
            let at = (self.next_turn + i) % self.turn.len();
            let name = self.turn[at].clone();
            if let Some(w) = self.take(&name) {
                self.next_turn = at + 1;
                return Some(w);
            }
        }
        None
    }

    fn take(&mut self, handler: &Arc<str>) -> Option<Work> {
        let h = self.handlers.get_mut(handler)?;
        while let Some(key) = h.ready.pop_front() {
            let Some(lane) = h.lanes.get_mut(&key) else {
                continue;
            };
            if lane.state != LaneState::Ready {
                continue;
            }
            if let Some(mut held) = lane.held.take() {
                lane.state = LaneState::Busy;
                held.from = lane.id;
                h.waiting -= held.items.len();
                return Some(held);
            }
            let most = h.batch.map_or(1, |b| b.max);
            let mut items = Vec::new();
            let mut counted = (0, 0);
            let since = match (h.batch, lane.waiting.front()) {
                (None, Some(w)) => w.since,
                _ => lane.full_since,
            };
            while items.len() < most
                && let Some(w) = lane.waiting.front()
                && (items.is_empty() || counted.1 + w.bytes <= MAX_BATCH_BYTES)
                && let Some(w) = lane.waiting.pop_front()
            {
                lane.waiting_bytes -= w.bytes;
                h.waiting -= 1;
                if self.order.remove(&w.seq).is_some() {
                    counted.0 += 1;
                    counted.1 += w.bytes;
                }
                items.push(w.item);
            }
            let Some(first) = items.first() else {
                h.lanes.remove(&key);
                continue;
            };
            let id = match first {
                // The same for every attempt its queue makes.
                Item::Job(j) => j.job.id,
                _ => Uuid::now_v7(),
            };
            lane.state = LaneState::Busy;
            return Some(Work {
                handler: handler.clone(),
                lane: key,
                id: format!("evt_{}", id.simple()),
                items,
                batch: h.batch.is_some(),
                attempt: 1,
                since,
                from: lane.id,
                counted,
            });
        }
        None
    }

    fn lane_of(&mut self, w: &Work) -> Option<&mut Lane> {
        self.handlers
            .get_mut(&w.handler)?
            .lanes
            .get_mut(&w.lane)
            .filter(|l| l.id == w.from)
    }

    /// `w` is over, however it went: its lane's next may go.
    pub fn done(&mut self, w: &Work, now: Instant) -> Option<Timer> {
        self.uncount(w.counted);
        let lane = self.lane_of(w)?;
        lane.state = LaneState::Gathering;
        if lane.waiting.is_empty() {
            self.handlers.get_mut(&w.handler)?.lanes.remove(&w.lane);
            return None;
        }
        self.gathered(&w.handler, &w.lane, now)
    }

    /// `w` failed: its lane waits with it until [`Queue::release`]. Comes back when a deploy
    /// took its handler away.
    pub fn hold(&mut self, mut w: Work) -> Option<Work> {
        w.attempt += 1;
        self.keep(w, LaneState::Backoff)
    }

    /// Puts `w` first in its lane, which goes to `state`.
    fn keep(&mut self, w: Work, state: LaneState) -> Option<Work> {
        let (handler, items) = (w.handler.clone(), w.items.len());
        let Some(lane) = self.lane_of(&w) else {
            self.uncount(w.counted);
            return Some(w);
        };
        lane.state = state;
        lane.held = Some(w);
        if let Some(h) = self.handlers.get_mut(&handler) {
            h.waiting += items;
        }
        None
    }

    /// `w`'s next attempt may be made: it goes before what's waiting.
    pub fn release(&mut self, handler: &Arc<str>, lane: &Arc<str>, now: Instant) {
        if let Some(h) = self.handlers.get_mut(handler)
            && let Some(l) = h.lanes.get_mut(lane)
            && l.state == LaneState::Backoff
        {
            l.state = LaneState::Ready;
            if let Some(w) = &mut l.held {
                w.since = now;
            }
            h.ready.push_front(lane.clone());
        }
    }

    /// `w` was never delivered (nothing could run it): it's first in line again, and this
    /// wasn't an attempt. Comes back when a deploy took its handler away.
    pub fn put_back(&mut self, w: Work) -> Option<Work> {
        let (handler, key) = (w.handler.clone(), w.lane.clone());
        let gone = self.keep(w, LaneState::Ready);
        if gone.is_none()
            && let Some(h) = self.handlers.get_mut(&handler)
        {
            h.ready.push_front(key);
        }
        gone
    }

    /// A batch's window may have ended: it's ready if so, or there's a new time to look.
    pub fn gathered(&mut self, handler: &Arc<str>, key: &Arc<str>, now: Instant) -> Option<Timer> {
        let h = self.handlers.get_mut(handler)?;
        let lane = h.lanes.get_mut(key)?;
        if lane.state != LaneState::Gathering {
            return None;
        }
        let since = lane.waiting.front()?.since;
        let left = match h.batch {
            Some(b) if lane.waiting.len() < b.max && lane.waiting_bytes < MAX_BATCH_BYTES => b
                .window
                .saturating_sub(now.saturating_duration_since(since)),
            _ => Duration::ZERO,
        };
        if left.is_zero() {
            lane.state = LaneState::Ready;
            lane.full_since = now;
            h.ready.push_back(key.clone());
            return None;
        }
        Some(Timer {
            handler: handler.clone(),
            lane: key.clone(),
            after: left,
        })
    }

    /// Events and jobs waiting for `handler`.
    pub fn waiting(&self, handler: &str) -> usize {
        self.handlers.get(handler).map_or(0, |h| h.waiting)
    }

    /// Everything waiting.
    pub fn len(&self) -> usize {
        self.handlers.values().map(|h| h.waiting).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(name: &str, batch: Option<BatchOf>) -> Shape {
        Shape {
            name: Arc::from(name),
            kind: "mqtt".into(),
            batch,
        }
    }

    fn queue(items: usize, shapes: &[Shape]) -> Queue {
        let mut q = Queue::new(Caps {
            items,
            bytes: 1 << 20,
        });
        q.set_handlers(shapes, Instant::now());
        q
    }

    fn msg(device: &str, n: u32) -> Item {
        Item::Mqtt(Arc::new(Message {
            topic: format!("gate/{device}/events"),
            payload: Bytes::from(n.to_string()),
            retain: false,
            at: OffsetDateTime::UNIX_EPOCH,
        }))
    }

    fn text(w: &Work) -> Vec<String> {
        w.items
            .iter()
            .map(|i| match i {
                Item::Mqtt(m) => {
                    format!("{}:{}", m.device(), String::from_utf8_lossy(&m.payload))
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn batch(max: usize, ms: u64) -> Option<BatchOf> {
        Some(BatchOf {
            max,
            window: Duration::from_millis(ms),
        })
    }

    #[test]
    fn one_device_at_a_time_and_devices_side_by_side() {
        let h: Arc<str> = Arc::from("events");
        let mut q = queue(100, &[shape("events", None)]);
        let now = Instant::now();
        for (d, n) in [("a", 1), ("a", 2), ("b", 1), ("a", 3)] {
            q.push(&h, msg(d, n), now);
        }
        let a1 = q.next().unwrap();
        let b1 = q.next().unwrap();
        assert_eq!(
            (text(&a1), text(&b1)),
            (vec!["a:1".into()], vec!["b:1".into()])
        );
        assert!(q.next().is_none(), "a's second waits for its first");
        q.done(&a1, now);
        let a2 = q.next().unwrap();
        assert_eq!(text(&a2), ["a:2"]);
        assert_ne!(a1.id, a2.id);
        q.done(&a2, now);
        q.done(&b1, now);
        let a3 = q.next().unwrap();
        q.done(&a3, now);
        assert_eq!((q.len(), q.items, q.bytes), (0, 0, 0));
        assert!(q.handlers[&h].lanes.is_empty(), "finished lanes are gone");
    }

    #[test]
    fn a_retry_goes_before_what_waits_behind_it() {
        let h: Arc<str> = Arc::from("events");
        let mut q = queue(100, &[shape("events", None)]);
        let now = Instant::now();
        q.push(&h, msg("a", 1), now);
        q.push(&h, msg("a", 2), now);
        let a1 = q.next().unwrap();
        let id = a1.id.clone();
        assert!(q.hold(a1).is_none());
        assert!(q.next().is_none(), "the lane waits with it");
        q.release(&h, &Arc::from("a"), Instant::now());
        let again = q.next().unwrap();
        assert_eq!((text(&again), again.attempt), (vec!["a:1".into()], 2));
        assert_eq!(again.id, id, "the id stays the same");
        // Put back: not an attempt.
        assert!(q.put_back(again).is_none());
        assert_eq!(q.next().unwrap().attempt, 2);
    }

    #[test]
    fn handlers_take_turns() {
        let (a, b): (Arc<str>, Arc<str>) = (Arc::from("a"), Arc::from("b"));
        let mut q = queue(1000, &[shape("a", None), shape("b", None)]);
        let now = Instant::now();
        for n in 0..50 {
            q.push(&a, msg(&format!("d{n}"), n), now);
        }
        q.push(&b, msg("x", 1), now);
        q.push(&b, msg("y", 1), now);
        let got: Vec<String> = (0..4)
            .map(|_| q.next().unwrap().handler.to_string())
            .collect();
        assert_eq!(got, ["a", "b", "a", "b"]);
    }

    #[test]
    fn the_oldest_goes_first_and_a_chatty_device_drops_its_own() {
        let h: Arc<str> = Arc::from("events");
        let mut q = queue(20, &[shape("events", None)]);
        let now = Instant::now();
        q.push(&h, msg("quiet", 1), now);
        // A tenth of 20 is 2: the third of one device drops its first.
        let dropped: usize = (0..50)
            .map(|n| q.push(&h, msg("chatty", n), now).dropped.len())
            .sum();
        assert_eq!(dropped, 48);
        assert_eq!(text(&q.next().unwrap()), ["quiet:1"]);
        assert_eq!(text(&q.next().unwrap()), ["chatty:48"]);
        // Many devices: the oldest of all goes.
        let mut q = queue(20, &[shape("events", None)]);
        for n in 0..25 {
            q.push(&h, msg(&format!("d{n}"), n), now);
        }
        assert_eq!(q.len(), 20);
        assert_eq!(text(&q.next().unwrap()), ["d5:5"]);
    }

    #[test]
    fn room_is_what_fits_without_dropping_anything() {
        let (one, all): (Arc<str>, Arc<str>) = (Arc::from("events"), Arc::from("all"));
        let mut q = queue(100, &[shape("events", None), shape("all", batch(500, 200))]);
        // Nothing waits: even more than fits may come, since it won't get better.
        assert!(q.has_room(&[&one], "a", 500));
        for n in 0..4 {
            assert!(q.push(&one, msg("a", n), Instant::now()).dropped.is_empty());
        }
        // One device has a tenth of the room in a handler that takes one at a time.
        assert!(q.has_room(&[&one], "a", 6));
        assert!(!q.has_room(&[&one], "a", 7));
        assert!(q.has_room(&[&one], "b", 96), "another device's are its own");
        // A batching handler has one lane for all; each handler counts its own copy.
        assert!(q.has_room(&[&all], "a", 96));
        assert!(!q.has_room(&[&all], "a", 97));
        assert!(!q.has_room(&[&one, &all], "b", 49));
        assert!(q.has_room(&[], "a", 1000), "nobody hears it");
        // What it says fits, does.
        for n in 0..6 {
            assert!(q.push(&one, msg("a", n), Instant::now()).dropped.is_empty());
        }
        assert_eq!(q.push(&one, msg("a", 9), Instant::now()).dropped.len(), 1);
    }

    #[test]
    fn bytes_are_capped_too_and_nothing_leaks_while_nobody_takes() {
        let h: Arc<str> = Arc::from("events");
        let mut q = Queue::new(Caps {
            items: 1000,
            bytes: 10 * 200,
        });
        q.set_handlers(&[shape("events", None)], Instant::now());
        let now = Instant::now();
        for n in 0..10_000 {
            q.push(&h, msg(&format!("d{n}"), n), now);
        }
        assert!(q.bytes <= 2000 && q.len() >= 10, "{} {}", q.bytes, q.len());
        let l = &q.handlers[&h];
        assert_eq!(l.lanes.len(), q.len());
        assert!(l.ready.len() < 200, "{} stale places", l.ready.len());
        assert_eq!(q.order.len(), q.len());
    }

    #[test]
    fn with_everything_in_flight_a_new_event_is_the_one_dropped() {
        let h: Arc<str> = Arc::from("events");
        let mut q = queue(2, &[shape("events", None)]);
        let now = Instant::now();
        q.push(&h, msg("a", 1), now);
        q.push(&h, msg("b", 1), now);
        let (a, _b) = (q.next().unwrap(), q.next().unwrap());
        assert_eq!(q.push(&h, msg("c", 1), now).dropped.len(), 1);
        q.done(&a, now);
        assert!(q.push(&h, msg("c", 2), now).dropped.is_empty());
        assert_eq!(text(&q.next().unwrap()), ["c:2"]);
    }

    #[test]
    fn a_batch_goes_when_full_or_when_its_window_ends() {
        let h: Arc<str> = Arc::from("t");
        let mut q = queue(100, &[shape("t", batch(3, 200))]);
        let t0 = Instant::now();
        let timer = q.push(&h, msg("a", 1), t0).timer.unwrap();
        assert_eq!(timer.after, Duration::from_millis(200));
        assert!(q.push(&h, msg("b", 1), t0).timer.is_none());
        assert!(q.next().is_none());
        assert!(q.push(&h, msg("a", 2), t0).timer.is_none());
        let full = q.next().unwrap();
        assert_eq!(text(&full), ["a:1", "b:1", "a:2"]);
        // What arrives meanwhile is the next batch, and it waits for this one.
        for n in 3..8 {
            q.push(&h, msg("a", n), t0);
        }
        assert!(q.next().is_none());
        assert!(q.done(&full, t0).is_none());
        let second = q.next().unwrap();
        assert_eq!(text(&second), ["a:3", "a:4", "a:5"]);
        // Two left, 50 ms into their window.
        let left = q.done(&second, t0 + Duration::from_millis(50)).unwrap();
        assert_eq!(left.after, Duration::from_millis(150));
        assert!(q.next().is_none());
        assert!(
            q.gathered(&h, &left.lane, t0 + Duration::from_millis(200))
                .is_none()
        );
        assert_eq!(text(&q.next().unwrap()), ["a:6", "a:7"]);
    }

    #[test]
    fn a_deploy_keeps_what_waits_for_handlers_it_still_has() {
        let (keep, drop): (Arc<str>, Arc<str>) = (Arc::from("keep"), Arc::from("drop"));
        let mut q = queue(100, &[shape("keep", None), shape("drop", None)]);
        let now = Instant::now();
        for n in 1..=3 {
            q.push(&keep, msg("a", n), now);
            q.push(&drop, msg("a", n), now);
        }
        let flying = q.next().unwrap();
        assert_eq!(&*flying.handler, "keep");
        let lost = q.next().unwrap();
        let (gone, _) = q.set_handlers(&[shape("keep", None)], now);
        assert_eq!(gone.len(), 2);
        // The old version's answers still count.
        q.done(&lost, now);
        q.done(&flying, now);
        assert_eq!(text(&q.next().unwrap()), ["a:2"]);
        assert_eq!(q.items, 2);

        // It begins batching: the same events, now together and in order.
        let (gone, timers) = q.set_handlers(&[shape("keep", batch(10, 50))], now);
        assert!(gone.is_empty());
        assert_eq!(timers.len(), 1);
        q.gathered(&keep, &timers[0].lane, now + Duration::from_millis(50));
        assert_eq!(text(&q.next().unwrap()), ["a:3"]);
    }

    #[test]
    fn a_held_event_whose_handler_went_away_comes_back() {
        let h: Arc<str> = Arc::from("events");
        let mut q = queue(100, &[shape("events", None)]);
        let now = Instant::now();
        q.push(&h, msg("a", 1), now);
        let w = q.next().unwrap();
        q.set_handlers(&[], now);
        assert!(q.hold(w).is_some());
        assert_eq!((q.items, q.bytes), (0, 0));
    }
}
