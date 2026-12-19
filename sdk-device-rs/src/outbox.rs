//! Readings kept while the device is offline, sent in batches once it's back.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

/// Floor takes up to 500 readings in one `telemetry/batch` message.
pub const MAX_BATCH: usize = 500;
/// A batch message stays well under the broker's 256 KiB packet limit.
const MAX_BATCH_BYTES: usize = 128 * 1024;
/// One reading may be at most this big; bigger ones aren't kept.
const MAX_READING_BYTES: usize = 64 * 1024;

/// How the outbox keeps telemetry while the device is offline.
///
/// [`Publisher::telemetry`](crate::Publisher::telemetry) stamps every reading with `ts` (unix
/// milliseconds) when it's taken. Online, it goes out at once; offline (or while the connection
/// is coming back), it waits here and goes out in `telemetry/batch` messages after the next
/// connect, oldest first, one batch in flight at a time, each removed only once the broker
/// acknowledged it. Floor files each reading at its own `ts`, so a backlog lands where it
/// belongs on the charts.
///
/// - When it's full (`capacity` readings or `max_bytes`), the oldest reading is dropped and
///   counted in [`OutboxStats::dropped_full`].
/// - Readings older than `max_age` are dropped when their turn comes
///   ([`OutboxStats::dropped_old`]): Floor files a reading more than 7 days old at the time it
///   arrives, which would put it in the wrong place.
/// - With a [`spool`](Outbox::spool) file the outbox survives a restart or a power cut (saved
///   every few seconds while it changes, and on [`Connection::close`](crate::Connection::close)).
/// - A batch whose acknowledgment was lost with the connection is sent again: readings are
///   delivered at least once.
#[derive(Debug, Clone)]
pub struct Outbox {
    pub(crate) capacity: usize,
    pub(crate) max_bytes: usize,
    pub(crate) max_age: Duration,
    pub(crate) batch: usize,
    pub(crate) spool: Option<PathBuf>,
}

impl Default for Outbox {
    /// 5,000 readings or 4 MiB, kept up to 6 days, sent 100 at a time, in memory only.
    fn default() -> Self {
        Self {
            capacity: 5_000,
            max_bytes: 4 * 1024 * 1024,
            max_age: Duration::from_secs(6 * 24 * 3600),
            batch: 100,
            spool: None,
        }
    }
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// The most readings kept (at least 1).
    pub fn capacity(mut self, readings: usize) -> Self {
        self.capacity = readings.max(1);
        self
    }

    /// The most bytes kept, all readings together.
    pub fn max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes.max(MAX_READING_BYTES);
        self
    }

    /// Drop readings older than this (at most 6 days 23 hours: Floor's window is 7 days).
    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = age.min(Duration::from_secs(7 * 24 * 3600 - 3600));
        self
    }

    /// Readings per batch message, 1 to 500. Smaller batches suit slow links.
    pub fn batch_size(mut self, readings: usize) -> Self {
        self.batch = readings.clamp(1, MAX_BATCH);
        self
    }

    /// Keep the outbox in this file too (one reading per line), so it survives a restart.
    pub fn spool(mut self, path: impl Into<PathBuf>) -> Self {
        self.spool = Some(path.into());
        self
    }
}

/// What the outbox holds and has done since the device started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct OutboxStats {
    /// Readings waiting.
    pub queued: usize,
    pub queued_bytes: usize,
    /// Readings sent from the outbox and acknowledged.
    pub sent: u64,
    /// Dropped because the outbox was full (oldest first).
    pub dropped_full: u64,
    /// Dropped because they were older than `max_age`.
    pub dropped_old: u64,
}

#[derive(Debug, Clone)]
struct Item {
    at_ms: i64,
    body: Vec<u8>,
}

/// The queue itself. The first `leased` items are in a batch waiting for its acknowledgment.
#[derive(Debug)]
pub(crate) struct Queue {
    cfg: Outbox,
    items: VecDeque<Item>,
    bytes: usize,
    leased: usize,
    stats: OutboxStats,
    dirty: bool,
}

impl Queue {
    pub(crate) fn new(cfg: Outbox) -> Self {
        let mut q = Self {
            cfg,
            items: VecDeque::new(),
            bytes: 0,
            leased: 0,
            stats: OutboxStats::default(),
            dirty: false,
        };
        if let Some(path) = q.cfg.spool.clone() {
            q.load(&path);
        }
        q
    }

    pub(crate) fn stats(&self) -> OutboxStats {
        OutboxStats {
            queued: self.items.len(),
            queued_bytes: self.bytes,
            ..self.stats
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.len() == self.leased
    }

    /// Keep a reading (a JSON object, `ts` already in it). False when it's too big to keep.
    pub(crate) fn push(&mut self, body: Vec<u8>, at_ms: i64) -> bool {
        if body.len() > MAX_READING_BYTES {
            self.stats.dropped_full += 1;
            return false;
        }
        while self.items.len() >= self.cfg.capacity || self.bytes + body.len() > self.cfg.max_bytes
        {
            // Drop the oldest that isn't in flight; if all are, the new one.
            if self.items.len() > self.leased {
                if let Some(old) = self.items.remove(self.leased) {
                    self.bytes -= old.body.len();
                }
                self.stats.dropped_full += 1;
            } else {
                self.stats.dropped_full += 1;
                return false;
            }
        }
        self.bytes += body.len();
        self.items.push_back(Item { at_ms, body });
        self.dirty = true;
        true
    }

    /// The next batch to send (a JSON array) and how many readings are in it, or None. Its
    /// readings stay until [`Queue::ack`] (or go back with [`Queue::release`]).
    pub(crate) fn lease(&mut self, now_ms: i64) -> Option<(Vec<u8>, usize)> {
        if self.leased > 0 {
            return None;
        }
        let oldest = now_ms - self.cfg.max_age.as_millis() as i64;
        while self.items.front().is_some_and(|i| i.at_ms < oldest) {
            if let Some(old) = self.items.pop_front() {
                self.bytes -= old.body.len();
                self.stats.dropped_old += 1;
                self.dirty = true;
            }
        }
        if self.items.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(4096);
        out.push(b'[');
        let mut n = 0;
        for item in &self.items {
            if n == self.cfg.batch || (n > 0 && out.len() + item.body.len() + 2 > MAX_BATCH_BYTES) {
                break;
            }
            if n > 0 {
                out.push(b',');
            }
            out.extend_from_slice(&item.body);
            n += 1;
        }
        out.push(b']');
        self.leased = n;
        Some((out, n))
    }

    /// The broker took the leased batch.
    pub(crate) fn ack(&mut self) {
        for _ in 0..self.leased {
            if let Some(i) = self.items.pop_front() {
                self.bytes -= i.body.len();
            }
        }
        self.stats.sent += self.leased as u64;
        self.leased = 0;
        self.dirty = true;
    }

    /// The batch wasn't acknowledged: its readings go out again later.
    pub(crate) fn release(&mut self) {
        self.leased = 0;
    }

    pub(crate) fn leased(&self) -> usize {
        self.leased
    }

    /// Write the spool file if anything changed. Leased readings are kept in it.
    pub(crate) fn save(&mut self) {
        let Some(path) = self.cfg.spool.clone() else {
            return;
        };
        if !self.dirty {
            return;
        }
        let mut text = Vec::with_capacity(self.bytes + self.items.len() * 16);
        for i in &self.items {
            text.extend_from_slice(i.at_ms.to_string().as_bytes());
            text.push(b'\t');
            text.extend_from_slice(&i.body);
            text.push(b'\n');
        }
        match write_atomically(&path, &text) {
            Ok(()) => self.dirty = false,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "saving the outbox failed")
            }
        }
    }

    fn load(&mut self, path: &Path) {
        let Ok(text) = std::fs::read(path) else {
            return;
        };
        for line in text.split(|b| *b == b'\n') {
            let Some(tab) = line.iter().position(|b| *b == b'\t') else {
                continue;
            };
            let Some(at_ms) = std::str::from_utf8(&line[..tab])
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
            else {
                continue;
            };
            let body = &line[tab + 1..];
            if serde_json::from_slice::<serde_json::Value>(body).is_ok_and(|v| v.is_object()) {
                self.push(body.to_vec(), at_ms);
            }
        }
        self.dirty = false;
        if !self.items.is_empty() {
            tracing::info!(
                readings = self.items.len(),
                "outbox loaded from its spool file"
            );
        }
    }
}

fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(n: i64) -> Vec<u8> {
        format!(r#"{{"ts":{n},"v":{n}}}"#).into_bytes()
    }

    #[test]
    fn full_drops_the_oldest_and_batches_in_order() {
        let mut q = Queue::new(Outbox::new().capacity(3).batch_size(2));
        for n in 1..=4 {
            assert!(q.push(reading(n), n));
        }
        assert_eq!(q.stats().queued, 3);
        assert_eq!(q.stats().dropped_full, 1);
        let (batch, n) = q.lease(4).unwrap();
        assert_eq!(n, 2);
        let v: serde_json::Value = serde_json::from_slice(&batch).unwrap();
        assert_eq!(v[0]["v"], 2);
        assert_eq!(v[1]["v"], 3);
        // One batch at a time.
        assert!(q.lease(4).is_none());
        // Lost with the connection: the same readings again.
        q.release();
        let (again, _) = q.lease(4).unwrap();
        assert_eq!(again, batch);
        q.ack();
        assert_eq!(q.stats().sent, 2);
        let (last, n) = q.lease(4).unwrap();
        assert_eq!(n, 1);
        assert!(String::from_utf8(last).unwrap().contains(r#""v":4"#));
        q.ack();
        assert!(q.is_empty());
        assert!(q.lease(4).is_none());
    }

    #[test]
    fn in_flight_readings_are_never_dropped_for_room() {
        let mut q = Queue::new(Outbox::new().capacity(2).batch_size(2));
        q.push(reading(1), 1);
        q.push(reading(2), 2);
        q.lease(2).unwrap();
        // Both are in flight: the new reading is the one dropped.
        assert!(!q.push(reading(3), 3));
        q.ack();
        assert!(q.push(reading(3), 3));
        assert_eq!(q.stats().dropped_full, 1);
    }

    #[test]
    fn old_readings_are_dropped_when_their_turn_comes() {
        let day = 24 * 3600 * 1000;
        let mut q = Queue::new(Outbox::new().max_age(Duration::from_secs(24 * 3600)));
        q.push(reading(1), 0);
        q.push(reading(2), 2 * day);
        let (_, n) = q.lease(2 * day + 1).unwrap();
        assert_eq!(n, 1);
        assert_eq!(q.stats().dropped_old, 1);
    }

    #[test]
    fn big_batches_are_cut_by_bytes() {
        let mut q = Queue::new(Outbox::new().batch_size(500));
        let big = format!(r#"{{"blob":"{}"}}"#, "x".repeat(40_000)).into_bytes();
        for n in 0..5 {
            q.push(big.clone(), n);
        }
        let (batch, n) = q.lease(10).unwrap();
        assert!((1..5).contains(&n), "{n}");
        assert!(batch.len() <= MAX_BATCH_BYTES);
    }

    #[test]
    fn the_spool_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("floor-outbox-{}", std::process::id()));
        let path = dir.join("outbox.spool");
        let _ = std::fs::remove_file(&path);
        {
            let mut q = Queue::new(Outbox::new().spool(&path));
            q.push(reading(1), 1);
            q.push(reading(2), 2);
            q.lease(2).unwrap();
            // Saved with the in-flight batch, since it wasn't acknowledged.
            q.save();
        }
        let mut q = Queue::new(Outbox::new().spool(&path));
        assert_eq!(q.stats().queued, 2);
        q.lease(2).unwrap();
        q.ack();
        q.save();
        let q = Queue::new(Outbox::new().spool(&path));
        assert_eq!(q.stats().queued, 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
