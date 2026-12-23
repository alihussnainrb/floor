//! The outbox's file: a journal, so an SD card isn't rewritten every few seconds.
//!
//! One record per line, fields separated by tabs (JSON has neither raw tabs nor newlines):
//!
//! ```text
//! b  <boot id>                                      the records below are from this boot
//! r  <seq> <unix ms> <offset ms or -> <json>        a reading
//! m  <seq> <unix ms> <offset ms or -> <flags> <subtopic> <json>   a message
//! d  <r or m> <from seq> <to seq>                   those are gone (sent, or dropped)
//! ```
//!
//! Items that are sent before the next save never reach the file. When what's gone takes more
//! room than what's left, the file is written anew (to a second file, renamed over the first).
//! A power cut can tear the last line; what doesn't parse is skipped.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::clock::{At, boot_id};
use crate::outbox::{Item, Route};

/// Below this the file is never written anew: a small one costs nothing.
const SMALL: u64 = 64 * 1024;
/// After a failed write (a full disk), wait this long before the next.
const RETRY_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(crate) struct Spool {
    path: PathBuf,
    boot: String,
    /// Held as long as this device uses the file.
    _lock: Option<File>,
    size: u64,
    /// The file may not say what it should (never written, a torn end, a failed write): the
    /// next write makes a new one.
    stale: bool,
    retry_at: Option<Instant>,
    /// Saved items gone since the last write, as ranges by kind.
    removed: Vec<(char, u64, u64)>,
}

/// A write that's ready to go. It holds its own copy, so the queue isn't locked meanwhile.
#[derive(Debug)]
pub(crate) struct Append {
    path: PathBuf,
    data: Vec<u8>,
    whole: bool,
    /// New items are in it, which a power cut mustn't take.
    sync: bool,
}

fn kind(route: Option<&Route>) -> char {
    if route.is_some() { 'm' } else { 'r' }
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

impl Spool {
    /// Open the file and read what it holds. `None` while someone else has it.
    pub(crate) fn open(path: &Path) -> std::io::Result<Option<(Self, Vec<Item>)>> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let lock = private(OpenOptions::new().create(true).truncate(false).write(true))
            .open(beside(path, ".lock"))?;
        let lock = match lock.try_lock() {
            Ok(()) => Some(lock),
            Err(TryLockError::WouldBlock) => return Ok(None),
            // A file system without locks: go on without.
            Err(TryLockError::Error(_)) => None,
        };
        let text = match std::fs::read(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let boot = boot_id();
        let items = read(&text, &boot);
        Ok(Some((
            Self {
                path: path.to_owned(),
                boot,
                _lock: lock,
                size: text.len() as u64,
                stale: !text.ends_with(b"\n"),
                retry_at: None,
                removed: Vec::new(),
            },
            items,
        )))
    }

    /// A saved item is gone. `front`: so is everything of its kind before it.
    pub(crate) fn removed(&mut self, item: &Item, front: bool) {
        let k = kind(item.route.as_ref());
        let from = if front { 0 } else { item.seq };
        if let Some(last) = self.removed.iter_mut().rev().find(|r| r.0 == k) {
            if front && last.1 == 0 {
                last.2 = last.2.max(item.seq);
                return;
            }
            if !front && last.2 + 1 == item.seq {
                last.2 = item.seq;
                return;
            }
        }
        self.removed.push((k, from, item.seq));
    }

    /// Something to write even without new items: removals, or a file that isn't right.
    pub(crate) fn behind(&self) -> bool {
        !self.removed.is_empty() || (self.stale && self.size > 0)
    }

    /// The last write failed a moment ago.
    pub(crate) fn resting(&self) -> bool {
        self.retry_at.is_some_and(|t| t > Instant::now())
    }

    /// Whether to write the file anew, with `live` bytes still in the queue.
    pub(crate) fn wants_new_file(&self, live: usize) -> bool {
        self.stale || (self.size > SMALL && self.size > 2 * live as u64)
    }

    /// Write the whole file anew.
    pub(crate) fn rewrite<'a>(&mut self, items: impl Iterator<Item = &'a Item>) -> Append {
        let mut data = Vec::new();
        self.boot_line(&mut data);
        for i in items {
            record(i, &mut data);
        }
        self.removed.clear();
        self.stale = false;
        self.size = data.len() as u64;
        Append {
            path: self.path.clone(),
            data,
            whole: true,
            sync: true,
        }
    }

    /// Add what's new and what's gone.
    pub(crate) fn append<'a>(&mut self, items: impl Iterator<Item = &'a Item>) -> Append {
        let mut data = Vec::new();
        for (k, from, to) in self.removed.drain(..) {
            data.extend_from_slice(format!("d\t{k}\t{from}\t{to}\n").as_bytes());
        }
        let before = data.len();
        for i in items {
            record(i, &mut data);
        }
        let sync = data.len() > before;
        self.size += data.len() as u64;
        Append {
            path: self.path.clone(),
            data,
            whole: false,
            sync,
        }
    }

    fn boot_line(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"b\t");
        out.extend_from_slice(self.boot.as_bytes());
        out.push(b'\n');
    }

    pub(crate) fn failed(&mut self) {
        self.stale = true;
        self.size = self.size.max(1);
        self.retry_at = Some(Instant::now() + RETRY_AFTER);
    }
}

impl Append {
    /// Write it. Blocks on the disk.
    pub(crate) fn write(self) -> std::io::Result<()> {
        if !self.whole {
            let mut f = private(OpenOptions::new().append(true)).open(&self.path)?;
            f.write_all(&self.data)?;
            return if self.sync { f.sync_data() } else { Ok(()) };
        }
        let new = beside(&self.path, ".new");
        let made = (|| {
            let mut f =
                private(OpenOptions::new().create(true).truncate(true).write(true)).open(&new)?;
            f.write_all(&self.data)?;
            f.sync_all()?;
            std::fs::rename(&new, &self.path)
        })();
        if made.is_err() {
            let _ = std::fs::remove_file(&new);
            return made;
        }
        // The rename itself, so a power cut doesn't bring the old file back.
        if let Some(dir) = self.path.parent()
            && let Ok(d) = File::open(if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            })
        {
            let _ = d.sync_all();
        }
        Ok(())
    }
}

/// Readings can say a lot about a place: only their owner reads the file.
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn record(i: &Item, out: &mut Vec<u8>) {
    let (ms, offset) = match i.at {
        At::Given(ms) => (ms, "-".to_owned()),
        At::Stamped { ms, offset_ms } => (ms, offset_ms.to_string()),
    };
    let k = kind(i.route.as_ref());
    out.extend_from_slice(format!("{k}\t{}\t{ms}\t{offset}\t", i.seq).as_bytes());
    if let Some(r) = &i.route {
        let flags = match (r.retain, r.latest_only) {
            (false, false) => "-",
            (true, false) => "r",
            (false, true) => "l",
            (true, true) => "rl",
        };
        out.extend_from_slice(format!("{flags}\t{}\t", r.subtopic).as_bytes());
    }
    out.extend_from_slice(&i.body);
    out.push(b'\n');
}

/// What a file holds, oldest first.
fn read(text: &[u8], boot: &str) -> Vec<Item> {
    let mut same_boot = false;
    let (mut readings, mut messages) = (VecDeque::new(), VecDeque::new());
    for line in text.split(|b| *b == b'\n') {
        let mut f = line.splitn(2, |b| *b == b'\t');
        let (Some(tag), Some(rest)) = (f.next(), f.next()) else {
            continue;
        };
        match tag {
            b"b" => same_boot = !boot.is_empty() && rest == boot.as_bytes(),
            b"d" => {
                let Some((k, from, to)) = parse_removal(rest) else {
                    continue;
                };
                let queue: &mut VecDeque<Item> = if k == 'm' {
                    &mut messages
                } else {
                    &mut readings
                };
                queue.retain(|i| !(from..=to).contains(&i.seq));
            }
            b"r" => readings.extend(parse_item(rest, false, same_boot)),
            b"m" => messages.extend(parse_item(rest, true, same_boot)),
            _ => {}
        }
    }
    messages.into_iter().chain(readings).collect()
}

fn parse_removal(rest: &[u8]) -> Option<(char, u64, u64)> {
    let mut f = std::str::from_utf8(rest).ok()?.split('\t');
    let k = f.next()?.chars().next()?;
    let (from, to) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
    Some((k, from, to))
}

fn parse_item(rest: &[u8], message: bool, same_boot: bool) -> Option<Item> {
    let rest = std::str::from_utf8(rest).ok()?;
    let mut f = rest.splitn(if message { 6 } else { 4 }, '\t');
    let seq = f.next()?.parse().ok()?;
    let ms: i64 = f.next()?.parse().ok()?;
    let offset = f.next()?;
    let route = if message {
        let flags = f.next()?;
        Some(Route {
            subtopic: f.next()?.to_owned(),
            retain: flags.contains('r'),
            latest_only: flags.contains('l'),
        })
    } else {
        None
    };
    let body = f.next()?;
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if !message && !value.is_object() {
        return None;
    }
    let at = match offset {
        "-" => At::Given(ms),
        o => At::Stamped {
            ms,
            offset_ms: o.parse().ok()?,
        },
    };
    let mut item = Item::loaded(seq, at, body.as_bytes().into(), route);
    if !same_boot {
        item.settle();
    }
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(seq: u64) -> Item {
        Item::loaded(
            seq,
            At::Stamped {
                ms: 1_000 + seq as i64,
                offset_ms: 7,
            },
            format!(r#"{{"v":{seq}}}"#).into_bytes().into(),
            None,
        )
    }

    fn text(items: &[Item]) -> Vec<u8> {
        let mut out = b"b\tthis-boot\n".to_vec();
        for i in items {
            record(i, &mut out);
        }
        out
    }

    #[test]
    fn records_read_back_as_written() {
        let message = Item::loaded(
            9,
            At::Given(5),
            br#"{"version":3}"#.to_vec().into(),
            Some(Route {
                subtopic: "state".into(),
                retain: true,
                latest_only: true,
            }),
        );
        let file = text(&[reading(1), message.clone(), reading(2)]);
        let back = read(&file, "this-boot");
        assert_eq!(back.len(), 3);
        // Messages go first.
        assert_eq!((back[0].seq, back[0].at), (9, At::Given(5)));
        assert_eq!(back[0].route, message.route);
        assert_eq!(back[1].at, reading(1).at);
        assert_eq!(back[2].body, reading(2).body);
        // After a reboot the offset means nothing: the time stays as it was, in the reading.
        let back = read(&file, "the-next-boot");
        assert_eq!(back[1].at, At::Given(1_001));
        assert_eq!(&*back[1].body, br#"{"ts":1001,"v":1}"#);
    }

    #[test]
    fn removals_and_torn_lines() {
        let mut file = text(&(1..=5).map(reading).collect::<Vec<_>>());
        file.extend_from_slice(b"d\tr\t0\t2\nd\tr\t4\t4\nd\tm\t0\t99\n");
        let seqs = |f: &[u8]| read(f, "").iter().map(|i| i.seq).collect::<Vec<_>>();
        assert_eq!(seqs(&file), [3, 5]);
        // The power went while the next one was being written.
        file.extend_from_slice(b"r\t6\t1006\t7\t{\"v\":");
        assert_eq!(seqs(&file), [3, 5]);
        // Blocks the disk never wrote read as zeros.
        file.extend_from_slice(&[0; 512]);
        file.extend_from_slice(b"\nr\t7\t1007\t7\t{\"v\":7}\n");
        assert_eq!(seqs(&file), [3, 5, 7]);
        assert!(seqs(b"\xff\xfe\nwhat is this\n").is_empty());
    }

    #[test]
    fn removals_join_up_only_when_nothing_is_left_between() {
        let dir = std::env::temp_dir().join(format!("floor-spool-{}", std::process::id()));
        let (mut s, _) = Spool::open(&dir.join("a.spool")).unwrap().unwrap();
        // 4 and 5 dropped behind the batch in flight, then the batch (1 to 3) acknowledged.
        s.removed(&reading(4), false);
        s.removed(&reading(5), false);
        for n in 1..=3 {
            s.removed(&reading(n), true);
        }
        assert_eq!(s.removed, [('r', 4, 5), ('r', 0, 3)]);
        // 6 to 8 are in flight now; 9 is dropped, and they must stay.
        s.removed(&reading(9), false);
        assert_eq!(s.removed.last(), Some(&('r', 9, 9)));
        // Another user of the same file is refused until this one lets go.
        assert!(Spool::open(&dir.join("a.spool")).unwrap().is_none());
        drop(s);
        assert!(Spool::open(&dir.join("a.spool")).unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
