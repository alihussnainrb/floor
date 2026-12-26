//! What a project's instances print, and what Floor did with them: the last lines, in memory, for
//! the console and for saying why a start failed.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_engine::functions::calls::{Calls, Printed};
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

/// Lines kept per project, and their bytes.
const KEEP: usize = 1_000;
const KEEP_BYTES: usize = 256 * 1024;
/// Lines taken in one go; the rest of that time's are counted and let go.
const BURST: u32 = 10_000;
const PER: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// `function` for what it printed, `floor` for what Floor says about it.
    pub from: &'static str,
    /// `debug`, `info`, `warn` or `error`, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    /// The call it was printed for, when that's known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Uuid>,
    pub text: String,
}

struct Kept {
    lines: VecDeque<Line>,
    bytes: usize,
    since: Instant,
    taken: u32,
}

pub(crate) struct Log {
    project: String,
    kept: Mutex<Kept>,
    /// Where the project's calls are kept, with what each printed.
    calls: Option<Calls>,
}

impl Log {
    pub fn new(project: &str, calls: Option<Calls>) -> Self {
        Self {
            project: project.to_owned(),
            calls,
            kept: Mutex::new(Kept {
                lines: VecDeque::new(),
                bytes: 0,
                since: Instant::now(),
                taken: 0,
            }),
        }
    }

    fn keep(k: &mut Kept, from: &'static str, text: String) {
        Self::keep_line(
            k,
            Line {
                at: OffsetDateTime::now_utc(),
                from,
                level: None,
                call: None,
                text,
            },
        );
    }

    fn keep_line(k: &mut Kept, line: Line) {
        k.bytes += line.text.len();
        while (k.lines.len() >= KEEP || k.bytes > KEEP_BYTES)
            && let Some(l) = k.lines.pop_front()
        {
            k.bytes -= l.text.len();
        }
        k.lines.push_back(line);
    }

    /// A line instance `number` printed.
    pub fn printed(&self, number: u32, line: &str) {
        let mut k = self.kept.lock().expect("log lock");
        if k.since.elapsed() >= PER {
            if k.taken > BURST {
                let lost = k.taken - BURST;
                Self::keep(
                    &mut k,
                    "floor",
                    format!("{lost} lines left out: too many at once"),
                );
            }
            k.since = Instant::now();
            k.taken = 0;
        }
        k.taken += 1;
        if k.taken > BURST {
            return;
        }
        // Not in floord's own log, unless it's asked for: the journal takes so many lines from a
        // service, and one project's functions would silence everyone else's, and floord.
        let line = Printed::read(line);
        let text = line.text;
        tracing::debug!(target: "function", project = %self.project, "{text}");
        let call = self
            .calls
            .as_ref()
            .and_then(|c| c.printed(&self.project, number, &line));
        Self::keep_line(
            &mut k,
            Line {
                at: OffsetDateTime::now_utc(),
                from: "function",
                level: line.level,
                call,
                text: text.to_owned(),
            },
        );
    }

    /// Something Floor did with the project's instances.
    pub fn floor(&self, text: &str) {
        tracing::debug!(project = %self.project, "{text}");
        let mut k = self.kept.lock().expect("log lock");
        Self::keep(&mut k, "floor", text.to_owned());
    }

    pub fn lines(&self) -> Vec<Line> {
        self.kept
            .lock()
            .expect("log lock")
            .lines
            .iter()
            .cloned()
            .collect()
    }

    /// The last few lines instances printed since `t`, for saying what went wrong.
    pub fn printed_since(&self, t: OffsetDateTime) -> Option<String> {
        let k = self.kept.lock().expect("log lock");
        let last: Vec<&str> = k
            .lines
            .iter()
            .filter(|l| l.from == "function" && l.at >= t)
            .map(|l| l.text.as_str())
            .collect();
        let last = last[last.len().saturating_sub(10)..].join("\n");
        (!last.trim().is_empty()).then_some(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_lines_and_leaves_a_flood_out() {
        let l = Log::new("gate", None);
        let start = OffsetDateTime::now_utc();
        assert_eq!(l.printed_since(start), None);
        for n in 0..BURST + 500 {
            l.printed(1, &format!("line {n}"));
        }
        let lines = l.lines();
        assert_eq!(lines.len(), KEEP);
        assert_eq!(lines[KEEP - 1].text, format!("line {}", BURST - 1));
        l.floor("Stopped");
        assert_eq!(l.lines()[KEEP - 1].from, "floor");
        let last = l.printed_since(start).unwrap();
        assert_eq!(last.lines().count(), 10);
        assert!(last.ends_with(&format!("line {}", BURST - 1)));
    }

    #[test]
    fn long_lines_dont_fill_the_memory() {
        let l = Log::new("gate", None);
        for _ in 0..100 {
            l.printed(1, &"x".repeat(8 * 1024));
        }
        let lines = l.lines();
        assert_eq!(lines.len(), KEEP_BYTES / (8 * 1024));
    }
}
