//! What an instance uses: processor time and memory, read from outside it and counted for its
//! project.
//!
//! On a server that's its unit's cgroup: everything of it, gVisor and its start included. Without
//! one it's the processes under the instance's, from `/proc`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_core::meter;

/// The slice of `deploy/server/systemd/floor-fn@.service`.
const SLICE: &str = "/sys/fs/cgroup/floorfn.slice";
const MB: u128 = 1024 * 1024;

/// Processor time since the instance began, and memory now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Used {
    pub cpu_us: u64,
    pub memory: u64,
}

/// A unit's, while it runs. Servers have cgroup v2; with v1 there's nothing here.
pub(crate) fn of_unit(unit: &str) -> Option<Used> {
    let dir = Path::new(SLICE).join(unit);
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
    of_cgroup(
        &read("cpu.stat")?,
        &read("memory.current")?,
        &read("memory.stat")?,
    )
}

fn of_cgroup(cpu: &str, memory: &str, stat: &str) -> Option<Used> {
    let of = |text: &str, key: &str| -> Option<u64> {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))?
            .trim()
            .parse()
            .ok()
    };
    // Files it read stay in memory for as long as nobody needs the room: that isn't its use.
    let cached = of(stat, "inactive_file").unwrap_or(0);
    Some(Used {
        cpu_us: of(cpu, "usage_usec")?,
        memory: memory.trim().parse::<u64>().ok()?.saturating_sub(cached),
    })
}

/// A process's and all those under it. Nothing where there's no `/proc`.
pub(crate) fn of_tree(root: u32) -> Option<Used> {
    let mut all = HashMap::new();
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        // One may end between the two.
        if let Some(p) = std::fs::read_to_string(e.path().join("stat"))
            .ok()
            .and_then(|s| Process::read(&s))
        {
            all.insert(pid, p);
        }
    }
    let mut under = vec![root];
    let mut seen = 0;
    let (mut ticks, mut pages) = (0, 0);
    while let Some(&pid) = under.get(seen) {
        seen += 1;
        if let Some(p) = all.get(&pid) {
            ticks += p.ticks;
            pages += p.pages;
            under.extend(
                all.iter()
                    .filter(|(_, c)| c.parent == pid)
                    .map(|(id, _)| id),
            );
        }
    }
    all.contains_key(&root).then(|| Used {
        cpu_us: ticks * 1_000_000 / rustix::param::clock_ticks_per_second().max(1),
        memory: pages * rustix::param::page_size() as u64,
    })
}

/// What `/proc/<pid>/stat` says of a process.
struct Process {
    parent: u32,
    /// Its own and those of its children that ended.
    ticks: u64,
    pages: u64,
}

impl Process {
    fn read(stat: &str) -> Option<Self> {
        // Its name, in brackets, may have anything in it.
        let rest: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        // Numbered from 1 in proc(5), and the first here is the third.
        let field = |n: usize| rest.get(n - 3)?.parse::<u64>().ok();
        Some(Self {
            parent: field(4)?.try_into().ok()?,
            ticks: field(14)? + field(15)? + field(16)? + field(17)?,
            pages: field(24)?,
        })
    }
}

/// Counts what one instance uses for its project, from one reading to the next.
pub(crate) struct Meter {
    project: String,
    seen: Mutex<Seen>,
}

struct Seen {
    at: Instant,
    last: Option<Used>,
    /// Counted for already: whole milliseconds and MB-seconds.
    cpu_ms: u64,
    /// Byte-milliseconds that don't make a whole MB-second yet.
    rest: u128,
}

impl Meter {
    /// From now on: its processor time counts from the instance's start, its memory from here.
    pub fn new(project: &str) -> Self {
        Self {
            project: project.to_owned(),
            seen: Mutex::new(Seen {
                at: Instant::now(),
                last: None,
                cpu_ms: 0,
                rest: 0,
            }),
        }
    }

    /// How long ago the last reading was.
    pub fn age(&self) -> Duration {
        self.seen.lock().expect("usage lock").at.elapsed()
    }

    /// The last reading, for the project's status.
    pub fn last(&self) -> Option<Used> {
        self.seen.lock().expect("usage lock").last
    }

    pub fn read(&self, used: Option<Used>) {
        let (cpu_ms, memory_mb_s) = {
            let mut s = self.seen.lock().expect("usage lock");
            let took = s.at.elapsed();
            s.at = Instant::now();
            used.map_or((0, 0), |u| s.count(u, took))
        };
        self.count(cpu_ms, memory_mb_s);
    }

    /// All the processor time it had, known once it's over.
    pub fn end(&self, cpu_us: u64) {
        let ms = self.seen.lock().expect("usage lock").count_cpu(cpu_us);
        self.count(ms, 0);
    }

    fn count(&self, cpu_ms: u64, memory_mb_s: u64) {
        let add =
            |meter, n: u64| meter::add(&self.project, meter, n.try_into().unwrap_or(i64::MAX));
        add(meter::FUNCTION_CPU_MS, cpu_ms);
        add(meter::FUNCTION_MEMORY_MB_S, memory_mb_s);
        metrics::counter!("floor_functions_cpu_ms_total", "project" => self.project.clone())
            .increment(cpu_ms);
    }
}

impl Seen {
    /// What's new since the last reading: milliseconds and MB-seconds.
    fn count(&mut self, u: Used, took: Duration) -> (u64, u64) {
        let unit = MB * 1000;
        self.rest += u128::from(u.memory) * took.as_millis();
        let mb_s = self.rest / unit;
        self.rest %= unit;
        self.last = Some(u);
        (
            self.count_cpu(u.cpu_us),
            u64::try_from(mb_s).unwrap_or(u64::MAX),
        )
    }

    fn count_cpu(&mut self, cpu_us: u64) -> u64 {
        // A process that ended without its parent waiting takes its time with it.
        let new = (cpu_us / 1000).saturating_sub(self.cpu_ms);
        self.cpu_ms += new;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cgroups_files() {
        let cpu = "usage_usec 2512345\nuser_usec 2000000\nsystem_usec 512345\n";
        let stat = "anon 41943040\nfile 20971520\ninactive_file 10485760\nactive_file 10485760\n";
        let used = Used {
            cpu_us: 2_512_345,
            memory: 52_428_800,
        };
        assert_eq!(of_cgroup(cpu, "62914560\n", stat), Some(used));
        assert_eq!(of_cgroup("", "62914560\n", stat), None);
    }

    #[test]
    fn a_process_with_an_odd_name() {
        let p = Process::read(
            "42 (a) b (c) S 7 42 42 0 -1 4194560 1 2 3 4 10 20 30 40 20 0 5 0 99 1000 256 1 1",
        )
        .unwrap();
        assert_eq!((p.parent, p.ticks, p.pages), (7, 100, 256));
    }

    #[test]
    fn what_is_left_over_counts_later() {
        let mut s = Seen {
            at: Instant::now(),
            last: None,
            cpu_ms: 0,
            rest: 0,
        };
        let mut at = |cpu_us, memory_mb: u64, ms| {
            let memory = memory_mb * 1024 * 1024;
            s.count(Used { cpu_us, memory }, Duration::from_millis(ms))
        };
        assert_eq!(at(1_500, 3, 500), (1, 1));
        assert_eq!(at(2_000, 1, 500), (1, 1));
        // Less than before isn't given back.
        assert_eq!(at(1_000, 0, 1_000), (0, 0));
        assert_eq!(at(3_000, 100, 10_000), (1, 1_000));
        assert_eq!(s.count_cpu(10_999), 7);
    }
}
