//! What the device has to tell Floor, kept until Floor has it.
//!
//! Everything goes through here, online too: a connection that just died still looks alive for
//! up to a minute, and whatever was sent into it without waiting for an answer is gone.
//!
//! There are two queues. *Readings* leave oldest first, as many at a time as fit in a batch,
//! one batch in flight. *Messages* (events, answers to commands, settings the device runs, how
//! an update goes) leave on their own, ahead of any backlog of readings, a few in flight.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::clock::{At, Clock};
use crate::spool::{Append, Spool};
use crate::{Error, Result};

/// Floor takes up to 500 readings in one `telemetry/batch` message.
pub const MAX_BATCH: usize = 500;
/// A batch message stays well under the broker's 256 KiB packet limit.
pub(crate) const MAX_BATCH_BYTES: usize = 128 * 1024;
/// One reading or message may be at most this big.
pub(crate) const MAX_ITEM_BYTES: usize = 64 * 1024;
/// Messages waiting for their acknowledgment at once.
const MESSAGES_IN_FLIGHT: usize = 16;

/// How the device keeps what it has to say while Floor can't be reached.
///
/// [`Publisher::telemetry`](crate::Publisher::telemetry) stamps every reading with `ts` (unix
/// milliseconds) when it's taken and puts it here. It leaves at once when the device is online,
/// and stays until floord says it's stored: a connection can be dead for a minute before anyone
/// notices, and those readings go out again after the next connect. Floor files each reading at
/// its own `ts` and keeps one point per field and time, so a backlog lands where it belongs on
/// the charts and a reading sent twice is still one.
///
/// - When it's full (`capacity` or `max_bytes`), the oldest reading is dropped and counted in
///   [`OutboxStats::dropped_full`]. The default holds a reading every 10 seconds for 5 days.
/// - Readings older than `max_age` are dropped when their turn comes
///   ([`OutboxStats::dropped_old`]): Floor files a reading more than 7 days old at the time it
///   arrives, which would put it in the wrong place.
/// - Batches start small and grow while the link keeps up, so a slow modem isn't handed more
///   than it can send.
/// - With a [`spool`](Outbox::spool) file it survives a restart or a power cut. What waits is
///   appended every few seconds (and on [`Connection::close`](crate::Connection::close));
///   while the device is online and keeping up, nothing is written, so an SD card lasts.
/// - Readings taken before the clock was set (a board without a battery-backed clock, after a
///   power cut) are moved to the right time once it is.
/// - [Events](crate::Publisher::event), answers to commands, reported settings and update
///   progress wait here too, and go ahead of the readings.
#[derive(Debug, Clone)]
pub struct Outbox {
    pub(crate) capacity: usize,
    pub(crate) max_bytes: usize,
    pub(crate) max_age: Duration,
    pub(crate) batch: usize,
    pub(crate) spool: Option<PathBuf>,
    pub(crate) save_every: Duration,
}

impl Default for Outbox {
    /// 50,000 readings or 8 MiB, kept up to 6 days, up to 500 to a batch, in memory only.
    fn default() -> Self {
        Self {
            capacity: 50_000,
            max_bytes: 8 * 1024 * 1024,
            max_age: Duration::from_secs(6 * 24 * 3600),
            batch: MAX_BATCH,
            spool: None,
            save_every: Duration::from_secs(5),
        }
    }
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// The most readings and messages kept (at least 1).
    pub fn capacity(mut self, readings: usize) -> Self {
        self.capacity = readings.max(1);
        self
    }

    /// The most bytes kept, all readings and messages together (at least 64 KiB).
    pub fn max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes.max(MAX_ITEM_BYTES);
        self
    }

    /// Drop readings older than this (at most 6 days 23 hours: Floor's window is 7 days).
    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = age.min(Duration::from_secs(7 * 24 * 3600 - 3600));
        self
    }

    /// The most readings in one batch message, 1 to 500.
    pub fn batch_size(mut self, readings: usize) -> Self {
        self.batch = readings.clamp(1, MAX_BATCH);
        self
    }

    /// Keep the outbox in this file too, so it survives a restart. Each device needs its own.
    pub fn spool(mut self, path: impl Into<PathBuf>) -> Self {
        self.spool = Some(path.into());
        self
    }

    /// How often what waits is added to the spool file (5 seconds by default): the most a power
    /// cut can lose. Longer means fewer writes to an SD card while offline.
    pub fn save_every(mut self, every: Duration) -> Self {
        self.save_every = every.max(Duration::from_millis(100));
        self
    }
}

/// What the outbox holds and has done since the device started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct OutboxStats {
    /// Readings and messages waiting, those in flight included.
    pub queued: usize,
    pub queued_bytes: usize,
    /// Sent and acknowledged.
    pub sent: u64,
    /// Dropped because the outbox was full (oldest reading first).
    pub dropped_full: u64,
    /// Dropped because they were older than `max_age`.
    pub dropped_old: u64,
}

/// Where a message goes, and which waiting ones it replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) subtopic: String,
    pub(crate) retain: bool,
    /// A newer message of the same kind makes this one pointless (the settings the device
    /// runs, how far a download is).
    pub(crate) latest_only: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub(crate) seq: u64,
    pub(crate) at: At,
    /// JSON. An object stamped here (`At::Stamped`) has no `ts` in it: it goes in as it leaves,
    /// when the clock is most likely right.
    pub(crate) body: Box<[u8]>,
    /// Messages only.
    pub(crate) route: Option<Route>,
    /// In the spool file.
    saved: bool,
    /// Messages only: when it went out, until it's acknowledged.
    sent: Option<Instant>,
}

impl Item {
    pub(crate) fn loaded(seq: u64, at: At, body: Box<[u8]>, route: Option<Route>) -> Self {
        Self {
            seq,
            at,
            body,
            route,
            saved: true,
            sent: None,
        }
    }

    /// Make the stamp final: written into the body, and never moved again.
    pub(crate) fn settle(&mut self) {
        if let At::Stamped { ms, offset_ms } = self.at {
            let mut body = Vec::with_capacity(self.body.len() + 24);
            self.write(offset_ms, &mut body);
            self.body = body.into_boxed_slice();
            self.at = At::Given(ms);
        }
    }

    /// The JSON that leaves, `ts` in it.
    fn write(&self, offset_ms: i64, out: &mut Vec<u8>) {
        if let At::Stamped { .. } = self.at
            && self.body.first() == Some(&b'{')
        {
            out.extend_from_slice(b"{\"ts\":");
            out.extend_from_slice(self.at.ms(offset_ms).to_string().as_bytes());
            if self.body.get(1) != Some(&b'}') {
                out.push(b',');
            }
            out.extend_from_slice(&self.body[1..]);
        } else {
            out.extend_from_slice(&self.body);
        }
    }
}

/// Something to publish at QoS 1.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Leased {
    pub(crate) subtopic: String,
    pub(crate) retain: bool,
    pub(crate) payload: Vec<u8>,
    /// Readings in it, or 1.
    pub(crate) n: usize,
    /// It could have been bigger, had more bytes been allowed.
    pub(crate) cut: bool,
    /// Which batch or message this is, for its acknowledgment.
    pub(crate) id: u64,
}

/// What became of a batch of readings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Batch {
    InFlight,
    Stored,
    /// The connection went before the acknowledgment came.
    Lost,
}

#[derive(Debug)]
pub(crate) struct Queue {
    cfg: Outbox,
    clock: Clock,
    readings: VecDeque<Item>,
    messages: VecDeque<Item>,
    bytes: usize,
    /// The first this many readings are in the batch in flight, which is number `batch`.
    leased: usize,
    batch: u64,
    /// The last batch acknowledged.
    stored: u64,
    next_seq: u64,
    stats: OutboxStats,
    spool: Option<Spool>,
    /// What came before this and is still here at the next save goes into the file.
    save_before: u64,
}

impl Queue {
    pub(crate) fn new(cfg: Outbox) -> Self {
        Self {
            cfg,
            clock: Clock::new(),
            readings: VecDeque::new(),
            messages: VecDeque::new(),
            bytes: 0,
            leased: 0,
            batch: 0,
            stored: 0,
            next_seq: 1,
            stats: OutboxStats::default(),
            spool: None,
            save_before: 0,
        }
    }

    /// The queue with what its spool file holds. `None` while another device or process has the
    /// file. Reads the disk.
    pub(crate) fn open(cfg: Outbox) -> std::io::Result<Option<Self>> {
        let mut q = Self::new(cfg);
        let Some(path) = q.cfg.spool.clone() else {
            return Ok(Some(q));
        };
        let Some((spool, items)) = Spool::open(&path)? else {
            return Ok(None);
        };
        for item in items {
            q.next_seq = q.next_seq.max(item.seq + 1);
            q.bytes += item.body.len();
            match item.route {
                Some(_) => q.messages.push_back(item),
                None => q.readings.push_back(item),
            }
        }
        q.save_before = q.next_seq;
        q.spool = Some(spool);
        // The limits may be tighter than when it was written.
        q.make_room(0);
        if q.queued() > 0 {
            tracing::info!(waiting = q.queued(), "outbox loaded from its spool file");
        }
        Ok(Some(q))
    }

    fn queued(&self) -> usize {
        self.readings.len() + self.messages.len()
    }

    pub(crate) fn stats(&self) -> OutboxStats {
        OutboxStats {
            queued: self.queued(),
            queued_bytes: self.bytes,
            ..self.stats
        }
    }

    pub(crate) fn readings(&self) -> usize {
        self.readings.len()
    }

    pub(crate) fn batch(&self, id: u64) -> Batch {
        if self.stored == id {
            Batch::Stored
        } else if self.leased > 0 && self.batch == id {
            Batch::InFlight
        } else {
            Batch::Lost
        }
    }

    /// Drop the oldest until `more` bytes and one more item fit (or, with 0, until what's here
    /// does). Readings go first, then messages; what's in flight stays. False when all that's
    /// left is in flight.
    fn make_room(&mut self, more: usize) -> bool {
        let extra = usize::from(more > 0);
        while self.queued() + extra > self.cfg.capacity || self.bytes + more > self.cfg.max_bytes {
            let (dropped, front) = if self.readings.len() > self.leased {
                (self.readings.remove(self.leased), self.leased == 0)
            } else {
                let waiting = self.messages.iter().position(|m| m.sent.is_none());
                (
                    waiting.and_then(|i| self.messages.remove(i)),
                    waiting == Some(0),
                )
            };
            let Some(old) = dropped else {
                return false;
            };
            self.gone(&old, front);
            self.stats.dropped_full += 1;
        }
        true
    }

    /// An item left the queue, from its front or from between others.
    fn gone(&mut self, item: &Item, front: bool) {
        self.bytes -= item.body.len();
        if item.saved
            && let Some(s) = &mut self.spool
        {
            s.removed(item, front);
        }
    }

    fn push(&mut self, at: At, body: Vec<u8>, route: Option<Route>) -> Result<()> {
        if body.len() > MAX_ITEM_BYTES {
            return Err(Error::Reading(format!(
                "{} KiB is too big: a reading or message may have 64 KiB",
                body.len() / 1024
            )));
        }
        if let Some(r) = &route {
            self.replace(&r.subtopic);
        }
        if !self.make_room(body.len()) {
            // All of it is in flight: the new one is the one that doesn't fit.
            self.stats.dropped_full += 1;
            return Ok(());
        }
        self.bytes += body.len();
        let item = Item {
            seq: self.next_seq,
            at,
            body: body.into_boxed_slice(),
            route,
            saved: false,
            sent: None,
        };
        self.next_seq += 1;
        if item.route.is_some() {
            self.messages.push_back(item);
        } else {
            self.readings.push_back(item);
        }
        Ok(())
    }

    /// Something newer for this subtopic: waiting ones that only mattered as the latest go.
    fn replace(&mut self, subtopic: &str) {
        let mut i = 0;
        while let Some(m) = self.messages.get(i) {
            let old = m.sent.is_none()
                && m.route
                    .as_ref()
                    .is_some_and(|r| r.latest_only && r.subtopic == subtopic);
            if old {
                if let Some(m) = self.messages.remove(i) {
                    self.gone(&m, i == 0);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Keep a reading (a JSON object). `ts_ms` is its own time; without one it's stamped now.
    pub(crate) fn push_reading(&mut self, body: Vec<u8>, ts_ms: Option<i64>) -> Result<()> {
        let at = ts_ms.map_or_else(|| self.clock.stamp(), At::Given);
        self.push(at, body, None)
    }

    /// Keep a message. With `stamp` a JSON object gets a `ts` of now.
    pub(crate) fn push_message(&mut self, route: Route, body: Vec<u8>, stamp: bool) -> Result<()> {
        let now = self.clock.stamp();
        let at = match now {
            At::Stamped { ms, .. } if !stamp => At::Given(ms),
            now => now,
        };
        self.push(at, body, Some(route))
    }

    /// The next readings to send, up to `max_bytes` of them (one at least), or `None` when
    /// nothing waits or a batch is in flight. They stay until [`Queue::ack_batch`], or go back
    /// with [`Queue::release`].
    pub(crate) fn lease_readings(&mut self, max_bytes: usize) -> Option<Leased> {
        if self.leased > 0 || self.readings.is_empty() {
            return None;
        }
        let offset = self.clock.offset_ms();
        let oldest = crate::clock::unix_now_ms() - self.cfg.max_age.as_millis() as i64;
        while self
            .readings
            .front()
            .is_some_and(|i| i.at.ms(offset) < oldest)
        {
            if let Some(old) = self.readings.pop_front() {
                self.gone(&old, true);
                self.stats.dropped_old += 1;
            }
        }
        self.readings.front()?;
        let mut payload = Vec::with_capacity(4096.min(self.bytes + 64));
        payload.push(b'[');
        let (mut n, mut cut) = (0, false);
        for item in self.readings.iter().take(self.cfg.batch) {
            // 32: the stamp.
            if n > 0 && payload.len() + item.body.len() + 32 > max_bytes.min(MAX_BATCH_BYTES) {
                cut = true;
                break;
            }
            if n > 0 {
                payload.push(b',');
            }
            item.write(offset, &mut payload);
            n += 1;
        }
        payload.push(b']');
        self.leased = n;
        self.batch += 1;
        let subtopic = if n == 1 {
            // One on its own goes as itself: any floord takes it, and so does a handler of
            // `telemetry`.
            payload.pop();
            payload.remove(0);
            "telemetry"
        } else {
            "telemetry/batch"
        };
        Some(Leased {
            subtopic: subtopic.into(),
            retain: false,
            payload,
            n,
            cut,
            id: self.batch,
        })
    }

    /// Floor has the batch. (An answer to an earlier one says nothing about this one.)
    pub(crate) fn ack_batch(&mut self, id: u64) {
        if self.batch(id) != Batch::InFlight {
            return;
        }
        for _ in 0..std::mem::take(&mut self.leased) {
            if let Some(i) = self.readings.pop_front() {
                self.gone(&i, true);
                self.stats.sent += 1;
            }
        }
        self.stored = id;
    }

    /// The next message to send, or `None` when none waits or enough are in flight.
    pub(crate) fn lease_message(&mut self) -> Option<Leased> {
        let flying = self.messages.iter().filter(|m| m.sent.is_some()).count();
        if flying >= MESSAGES_IN_FLIGHT {
            return None;
        }
        let offset = self.clock.offset_ms();
        let m = self.messages.iter_mut().find(|m| m.sent.is_none())?;
        m.sent = Some(Instant::now());
        let mut payload = Vec::with_capacity(m.body.len() + 32);
        m.write(offset, &mut payload);
        let route = m.route.as_ref()?;
        Some(Leased {
            subtopic: route.subtopic.clone(),
            retain: route.retain,
            payload,
            n: 1,
            cut: false,
            id: m.seq,
        })
    }

    /// Floor has the message.
    pub(crate) fn ack_message(&mut self, seq: u64) {
        if let Some(i) = self.messages.iter().position(|m| m.seq == seq)
            && let Some(m) = self.messages.remove(i)
        {
            self.gone(&m, i == 0);
            self.stats.sent += 1;
        }
    }

    /// How long the oldest message in flight has waited for its acknowledgment.
    pub(crate) fn message_waited(&self) -> Option<Duration> {
        self.messages
            .iter()
            .filter_map(|m| m.sent)
            .min()
            .map(|t| t.elapsed())
    }

    /// The batch couldn't be sent after all.
    pub(crate) fn release_batch(&mut self, id: u64) {
        if self.batch(id) == Batch::InFlight {
            self.leased = 0;
        }
    }

    pub(crate) fn release_message(&mut self, id: u64) {
        if let Some(m) = self.messages.iter_mut().find(|m| m.seq == id) {
            m.sent = None;
        }
    }

    pub(crate) fn save_every(&self) -> Duration {
        self.cfg.save_every
    }

    /// The connection is gone: what was in flight goes out again on the next one.
    pub(crate) fn release(&mut self) {
        self.leased = 0;
        for m in &mut self.messages {
            m.sent = None;
        }
    }

    /// What to write to the spool file, called every half [`Outbox::save_every`]. Something
    /// that came in and left between two calls never reaches the file; `all` (the device is
    /// stopping) leaves nothing out. Items count as saved from here on: if the write fails, the
    /// next one is a whole new file.
    pub(crate) fn take_unsaved(&mut self, all: bool) -> Option<Append> {
        let spool = self.spool.as_mut()?;
        if spool.resting() && !all {
            return None;
        }
        let before = std::mem::replace(&mut self.save_before, self.next_seq);
        let due = self
            .messages
            .iter()
            .chain(&self.readings)
            .any(|i| !i.saved && (all || i.seq < before));
        if !due && !spool.behind() {
            return None;
        }
        // 48: a record's other fields.
        let live = self.bytes + 48 * (self.messages.len() + self.readings.len());
        let every = self.messages.iter().chain(&self.readings);
        let (write, saves) = if spool.wants_new_file(live) {
            (spool.rewrite(every), true)
        } else if due {
            (spool.append(every.filter(|i| !i.saved)), true)
        } else {
            (spool.append(std::iter::empty()), false)
        };
        if saves {
            for i in self.messages.iter_mut().chain(&mut self.readings) {
                i.saved = true;
            }
        }
        Some(write)
    }

    pub(crate) fn save_failed(&mut self) {
        if let Some(s) = &mut self.spool {
            s.failed();
        }
    }

    /// Let go of the spool file, so another connection of this device can have it.
    pub(crate) fn close(&mut self) {
        self.spool = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::unix_now_ms;
    use serde_json::Value;

    fn reading(n: i64) -> Vec<u8> {
        format!(r#"{{"v":{n}}}"#).into_bytes()
    }

    fn push(q: &mut Queue, n: i64) {
        q.push_reading(reading(n), Some(unix_now_ms())).unwrap();
    }

    fn message(subtopic: &str, latest_only: bool) -> Route {
        Route {
            subtopic: subtopic.into(),
            retain: false,
            latest_only,
        }
    }

    fn values(l: &Leased) -> Vec<i64> {
        let v: Value = serde_json::from_slice(&l.payload).unwrap();
        match v {
            Value::Array(a) => a.iter().map(|r| r["v"].as_i64().unwrap()).collect(),
            v => vec![v["v"].as_i64().unwrap()],
        }
    }

    fn spooled(name: &str) -> (PathBuf, Outbox) {
        let dir = std::env::temp_dir().join(format!("floor-outbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Outbox::new().spool(dir.join("outbox"));
        (dir, cfg)
    }

    /// Save as the connection does; the bytes written.
    fn save(q: &mut Queue, all: bool) -> u64 {
        let size =
            |q: &Queue| std::fs::metadata(q.cfg.spool.as_ref().unwrap()).map_or(0, |m| m.len());
        let before = size(q);
        match q.take_unsaved(all) {
            None => 0,
            Some(w) => {
                w.write().unwrap();
                size(q).abs_diff(before).max(1)
            }
        }
    }

    #[test]
    fn full_drops_the_oldest_and_batches_in_order() {
        let mut q = Queue::new(Outbox::new().capacity(3).batch_size(2));
        for n in 1..=4 {
            push(&mut q, n);
        }
        assert_eq!((q.stats().queued, q.stats().dropped_full), (3, 1));
        let first = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        assert_eq!((first.subtopic.as_str(), first.n), ("telemetry/batch", 2));
        assert_eq!(values(&first), [2, 3]);
        // One batch at a time.
        assert!(q.lease_readings(MAX_BATCH_BYTES).is_none());
        // Lost with the connection: the same readings again.
        q.release();
        assert_eq!(q.batch(first.id), Batch::Lost);
        let again = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        assert_eq!(again.payload, first.payload);
        // An answer to the first says nothing about the second.
        q.ack_batch(first.id);
        assert_eq!((q.stats().sent, q.batch(again.id)), (0, Batch::InFlight));
        q.ack_batch(again.id);
        assert_eq!((q.stats().sent, q.batch(again.id)), (2, Batch::Stored));
        // One on its own goes as a reading, not a batch of one.
        let last = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        assert_eq!((last.subtopic.as_str(), last.n), ("telemetry", 1));
        assert_eq!(last.payload, br#"{"v":4}"#);
        q.ack_batch(last.id);
        assert_eq!((q.stats().queued, q.stats().queued_bytes), (0, 0));
        assert!(q.lease_readings(MAX_BATCH_BYTES).is_none());
    }

    #[test]
    fn in_flight_readings_are_never_dropped_for_room() {
        let mut q = Queue::new(Outbox::new().capacity(2));
        push(&mut q, 1);
        push(&mut q, 2);
        let both = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        // Both are in flight: the new reading is the one dropped.
        push(&mut q, 3);
        assert_eq!((q.stats().queued, q.stats().dropped_full), (2, 1));
        q.ack_batch(both.id);
        push(&mut q, 3);
        assert_eq!(q.stats().queued, 1);
        // Readings make room for a message before another message does.
        q.push_message(message("events", false), b"{}".to_vec(), true)
            .unwrap();
        q.push_message(message("events", false), b"{}".to_vec(), true)
            .unwrap();
        assert_eq!((q.readings(), q.stats().queued), (0, 2));
    }

    #[test]
    fn old_readings_are_dropped_when_their_turn_comes() {
        let mut q = Queue::new(Outbox::new().max_age(Duration::from_secs(24 * 3600)));
        q.push_reading(reading(1), Some(unix_now_ms() - 2 * 86_400_000))
            .unwrap();
        push(&mut q, 2);
        assert_eq!(values(&q.lease_readings(MAX_BATCH_BYTES).unwrap()), [2]);
        assert_eq!(q.stats().dropped_old, 1);
    }

    #[test]
    fn batches_are_cut_by_bytes() {
        let mut q = Queue::new(Outbox::new());
        for _ in 0..5 {
            let big = format!(r#"{{"blob":"{}"}}"#, "x".repeat(40_000)).into_bytes();
            q.push_reading(big, None).unwrap();
        }
        let b = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        assert!((2..5).contains(&b.n) && b.cut, "{}", b.n);
        assert!(b.payload.len() <= MAX_BATCH_BYTES);
        q.release();
        // One goes even when it alone is more than asked for.
        let b = q.lease_readings(1024).unwrap();
        assert_eq!((b.n, b.cut), (1, true));
        assert!(
            q.push_reading(vec![b'x'; MAX_ITEM_BYTES + 1], None)
                .is_err()
        );
    }

    #[test]
    fn readings_are_stamped_as_they_leave() {
        let mut q = Queue::new(Outbox::new());
        q.push_reading(reading(1), None).unwrap();
        q.push_reading(b"{}".to_vec(), None).unwrap();
        // The clock was 30 days behind when the first was taken, and has been set since.
        let month = 30 * 86_400_000;
        if let At::Stamped { ms, offset_ms } = &mut q.readings[0].at {
            *ms -= month;
            *offset_ms -= month;
        }
        let v: Value =
            serde_json::from_slice(&q.lease_readings(MAX_BATCH_BYTES).unwrap().payload).unwrap();
        for r in v.as_array().unwrap() {
            assert!(
                (r["ts"].as_i64().unwrap() - unix_now_ms()).abs() < 10_000,
                "{v}"
            );
        }
        assert_eq!(v[0]["v"], 1);
    }

    #[test]
    fn messages_go_on_their_own_and_only_the_latest_state() {
        let mut q = Queue::new(Outbox::new());
        let put = |q: &mut Queue, sub: &str, latest: bool, body: &str| {
            q.push_message(message(sub, latest), body.as_bytes().to_vec(), false)
                .unwrap();
        };
        put(&mut q, "state", true, r#"{"version":1}"#);
        let first = q.lease_message().unwrap();
        assert_eq!(first.payload, br#"{"version":1}"#);
        // 1 is in flight and stays; 2 is replaced while it waits.
        put(&mut q, "state", true, r#"{"version":2}"#);
        put(&mut q, "events", false, r#"{"door":"forced"}"#);
        put(&mut q, "state", true, r#"{"version":3}"#);
        assert_eq!(q.stats().queued, 3);
        assert_eq!(q.lease_message().unwrap().subtopic, "events");
        assert_eq!(q.lease_message().unwrap().payload, br#"{"version":3}"#);
        assert!(q.lease_message().is_none());
        assert!(q.message_waited().is_some());
        q.ack_message(first.id);
        assert_eq!(q.stats().queued, 2);
        // The connection dropped: both go again, in order.
        q.release();
        assert_eq!(q.lease_message().unwrap().subtopic, "events");
        assert_eq!(q.lease_message().unwrap().subtopic, "state");
    }

    #[test]
    fn the_spool_survives_a_restart_and_a_reading_sent_twice_is_fine() {
        let (dir, cfg) = spooled("restart");
        {
            let mut q = Queue::open(cfg.clone()).unwrap().unwrap();
            for n in 1..=3 {
                q.push_reading(reading(n), None).unwrap();
            }
            q.push_message(message("events", false), br#"{"door":1}"#.to_vec(), true)
                .unwrap();
            q.lease_readings(MAX_BATCH_BYTES).unwrap();
            // Saved with the batch in flight, since it wasn't acknowledged.
            save(&mut q, true);
        }
        let mut q = Queue::open(cfg.clone()).unwrap().unwrap();
        assert_eq!((q.stats().queued, q.readings()), (4, 3));
        assert_eq!(q.lease_message().unwrap().subtopic, "events");
        let batch = q.lease_readings(MAX_BATCH_BYTES).unwrap();
        assert_eq!(values(&batch), [1, 2, 3]);
        q.ack_batch(batch.id);
        push(&mut q, 4);
        save(&mut q, true);
        drop(q);
        let mut q = Queue::open(cfg).unwrap().unwrap();
        assert_eq!(values(&q.lease_readings(MAX_BATCH_BYTES).unwrap()), [4]);
        assert_eq!(q.stats().queued, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_device_that_keeps_up_writes_nothing() {
        let (dir, cfg) = spooled("quiet");
        let mut q = Queue::open(cfg).unwrap().unwrap();
        for n in 0..100 {
            push(&mut q, n);
            // A save falls while the reading is in flight.
            let one = q.lease_readings(MAX_BATCH_BYTES).unwrap();
            assert_eq!(save(&mut q, false), 0);
            q.ack_batch(one.id);
        }
        assert!(!dir.join("outbox").exists());
        // One that waits is written at the second save.
        push(&mut q, 1);
        assert_eq!(save(&mut q, false), 0);
        assert!(save(&mut q, false) > 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_long_outage_appends_and_the_file_stays_in_proportion() {
        let (dir, cfg) = spooled("long");
        // Room for 1,000 readings of about 150 bytes; 10,000 taken, saved every 100.
        let mut q = Queue::open(cfg.capacity(1_000)).unwrap().unwrap();
        let mut written = 0;
        for n in 0..10_000 {
            let r = format!(r#"{{"v":{n},"pad":"{}"}}"#, "x".repeat(130)).into_bytes();
            q.push_reading(r, None).unwrap();
            if n % 100 == 99 {
                let size = std::fs::metadata(dir.join("outbox")).map_or(0, |m| m.len());
                let w = q.take_unsaved(true).unwrap();
                w.write().unwrap();
                let now = std::fs::metadata(dir.join("outbox")).unwrap().len();
                written += if now > size { now - size } else { now };
            }
        }
        let live = q.stats().queued_bytes as u64;
        let size = std::fs::metadata(dir.join("outbox")).unwrap().len();
        assert!(size < 3 * live, "{size} for {live} live");
        // Rewriting it all each time would have been 100 × 190 KB.
        assert!(written < 5_000_000, "{written}");
        drop(q);
        let mut q = Queue::open(Outbox::new().spool(dir.join("outbox")))
            .unwrap()
            .unwrap();
        assert_eq!(q.readings(), 1_000);
        assert_eq!(values(&q.lease_readings(1).unwrap()), [9_000]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_write_is_made_good_later() {
        let (dir, cfg) = spooled("failed");
        let mut q = Queue::open(cfg.clone()).unwrap().unwrap();
        push(&mut q, 1);
        // The disk was full: nothing reached the file.
        assert!(q.take_unsaved(true).is_some());
        q.save_failed();
        // Not again at once...
        push(&mut q, 2);
        assert!(q.take_unsaved(false).is_none());
        // ...but the last save before stopping tries, and has everything.
        save(&mut q, true);
        drop(q);
        assert_eq!(Queue::open(cfg).unwrap().unwrap().readings(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
