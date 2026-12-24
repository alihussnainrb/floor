//! What each project uses, counted where it happens and kept for billing. Counting is a map
//! update in memory (no database call on the hot path); floord writes the counts to
//! `billing.usage` every minute with [`flush`], one row per project, day and meter.
//!
//! Meters are named in `billing/prices.toml` (floord): a meter nobody prices is still counted,
//! so a price can be added later for usage already seen.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Instant;

use sqlx::PgPool;
use time::OffsetDateTime;

/// Functions run for the project: each trigger delivered to its backend.
pub const FUNCTION_CALLS: &str = "function_calls";
/// Milliseconds its functions took, wall clock: from a trigger reaching the backend to its ack.
/// Kept for insight, not billed.
pub const FUNCTION_WALL_MS: &str = "function_wall_ms";
/// Milliseconds of processor time its functions' instances used, their start and their sandbox
/// included. Only of functions: a linked backend runs on its own.
pub const FUNCTION_CPU_MS: &str = "function_cpu_ms";
/// The memory those instances used, times how long: MB-seconds. Kept for insight, not billed.
pub const FUNCTION_MEMORY_MB_S: &str = "function_memory_mb_s";
/// How often an instance was started for it. Kept for insight, not billed.
pub const FUNCTION_STARTS: &str = "function_starts";
/// Messages its devices sent over MQTT.
pub const DEVICE_MESSAGES: &str = "device_messages";
/// Messages sent to its apps' realtime subscribers.
pub const REALTIME_MESSAGES: &str = "realtime_messages";

fn counts() -> &'static Mutex<HashMap<(String, &'static str), i64>> {
    static COUNTS: OnceLock<Mutex<HashMap<(String, &'static str), i64>>> = OnceLock::new();
    COUNTS.get_or_init(Default::default)
}

/// Counts `n` of `meter` for `project` (its slug).
pub fn add(project: &str, meter: &'static str, n: i64) {
    if n <= 0 || project.is_empty() {
        return;
    }
    let mut map = counts().lock().expect("meter lock");
    match map.get_mut(&(project.to_owned(), meter)) {
        Some(v) => *v += n,
        None => {
            map.insert((project.to_owned(), meter), n);
        }
    }
}

/// Takes what was counted since the last call.
pub fn take() -> Vec<(String, &'static str, i64)> {
    let mut map = counts().lock().expect("meter lock");
    map.drain().map(|((p, m), n)| (p, m, n)).collect()
}

/// Writes what was counted to `billing.usage`, added to today's row (UTC) of the project's team.
/// On failure the counts go back, to be written next time.
pub async fn flush(db: &PgPool) -> crate::Result<usize> {
    let rows = take();
    if rows.is_empty() {
        return Ok(0);
    }
    let day = OffsetDateTime::now_utc().date();
    let (projects, meters, counts): (Vec<String>, Vec<String>, Vec<i64>) = rows.iter().fold(
        (Vec::new(), Vec::new(), Vec::new()),
        |(mut p, mut m, mut c), (project, meter, n)| {
            p.push(project.clone());
            m.push((*meter).to_owned());
            c.push(*n);
            (p, m, c)
        },
    );
    let written = sqlx::query(
        "INSERT INTO billing.usage (org_id, project, day, meter, quantity)
         SELECT p.org_id, u.project, $1, u.meter, u.n
           FROM unnest($2::text[], $3::text[], $4::bigint[]) AS u(project, meter, n)
           LEFT JOIN core.projects p ON p.slug = u.project
         ON CONFLICT (org_id, project, day, meter) DO UPDATE SET quantity = billing.usage.quantity + EXCLUDED.quantity",
    )
    .bind(day)
    .bind(&projects)
    .bind(&meters)
    .bind(&counts)
    .execute(db)
    .await;
    match written {
        Ok(_) => Ok(rows.len()),
        Err(e) => {
            for (p, m, n) in rows {
                add(&p, m, n);
            }
            Err(e.into())
        }
    }
}

/// Records a level for today (devices, database and file bytes): the day keeps its highest, for
/// the bill, and its latest, for Free's caps.
pub async fn level(db: &PgPool, project: &str, meter: &str, value: i64) -> crate::Result<()> {
    sqlx::query(
        "INSERT INTO billing.usage (org_id, project, day, meter, quantity, latest)
         SELECT p.org_id, u.project, $2, $3, $4, $4
           FROM (SELECT $1::text AS project) u LEFT JOIN core.projects p ON p.slug = u.project
         ON CONFLICT (org_id, project, day, meter) DO UPDATE SET
            quantity = greatest(billing.usage.quantity, EXCLUDED.quantity), latest = EXCLUDED.latest",
    )
    .bind(project)
    .bind(OffsetDateTime::now_utc().date())
    .bind(meter)
    .bind(value)
    .execute(db)
    .await?;
    Ok(())
}

// --- Gates: what billing holds back -------------------------------------------------------

/// What billing holds back for one project, set by floord's billing every few minutes: a Paid
/// team past its spend limit's grace is `slowed`; a Free team (or one whose payment failed for
/// too long) is `stopped` on each meter at its cap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gate {
    pub slowed: bool,
    pub stopped: HashSet<String>,
}

/// What a slowed project may still do, per meter, each second.
pub const SLOWED_PER_SECOND: u32 = 10;

fn gates() -> &'static RwLock<HashMap<String, Gate>> {
    static GATES: OnceLock<RwLock<HashMap<String, Gate>>> = OnceLock::new();
    GATES.get_or_init(Default::default)
}

/// Per project and meter: when the current second began, and how many it has let in.
type Buckets = HashMap<(String, &'static str), (Instant, u32)>;

fn buckets() -> &'static Mutex<Buckets> {
    static B: OnceLock<Mutex<Buckets>> = OnceLock::new();
    B.get_or_init(Default::default)
}

/// Replaces every project's gate (projects not named are open).
pub fn set_gates(next: HashMap<String, Gate>) {
    let next: HashMap<String, Gate> = next
        .into_iter()
        .filter(|(_, g)| g.slowed || !g.stopped.is_empty())
        .collect();
    *gates().write().expect("gates lock") = next;
}

/// The project's gate, if billing holds anything back.
pub fn gate(project: &str) -> Option<Gate> {
    gates().read().expect("gates lock").get(project).cloned()
}

/// Whether `meter` is stopped for `project` (a Free cap reached).
pub fn stopped(project: &str, meter: &str) -> bool {
    gates()
        .read()
        .expect("gates lock")
        .get(project)
        .is_some_and(|g| g.stopped.contains(meter))
}

/// Whether `project` is slowed: past its spend limit's grace, it does [`SLOWED_PER_SECOND`] of
/// each meter a second.
pub fn slowed(project: &str) -> bool {
    gates()
        .read()
        .expect("gates lock")
        .get(project)
        .is_some_and(|g| g.slowed)
}

/// Whether one more of `meter` may happen now: no when it's stopped; for a slowed project, at
/// most [`SLOWED_PER_SECOND`] a second; otherwise yes. Call it where the thing happens, before
/// [`add`].
pub fn admit(project: &str, meter: &'static str) -> bool {
    admit_many(project, meter, 1)
}

/// [`admit`] for `n` at once that go together or not at all (a batch of readings). A slowed
/// project may go over with them, and then waits until it has made up for it.
pub fn admit_many(project: &str, meter: &'static str, n: u32) -> bool {
    let slowed = {
        let g = gates().read().expect("gates lock");
        match g.get(project) {
            None => return true,
            Some(g) if g.stopped.contains(meter) => return false,
            Some(g) => g.slowed,
        }
    };
    if !slowed {
        return true;
    }
    let now = Instant::now();
    let mut b = buckets().lock().expect("buckets lock");
    let (start, used) = b.entry((project.to_owned(), meter)).or_insert((now, 0));
    let secs = now.duration_since(*start).as_secs();
    if secs >= 1 {
        *start = now;
        *used = used.saturating_sub(
            SLOWED_PER_SECOND.saturating_mul(u32::try_from(secs).unwrap_or(u32::MAX)),
        );
    }
    if *used < SLOWED_PER_SECOND {
        *used = used.saturating_add(n);
        true
    } else {
        false
    }
}

fn project_caps() -> &'static RwLock<HashMap<uuid::Uuid, i64>> {
    static CAPS: OnceLock<RwLock<HashMap<uuid::Uuid, i64>>> = OnceLock::new();
    CAPS.get_or_init(Default::default)
}

/// Replaces the teams with a cap on their projects (Free teams on Floor's hosted service).
pub fn set_project_caps(caps: HashMap<uuid::Uuid, i64>) {
    *project_caps().write().expect("caps lock") = caps;
}

/// How many projects team `org` may have, if it is capped.
pub fn project_cap(org: uuid::Uuid) -> Option<i64> {
    project_caps().read().expect("caps lock").get(&org).copied()
}

/// The error a stopped meter answers with.
pub fn stopped_error(what: &str) -> crate::Error {
    crate::Error::forbidden(format!(
        "this team is at Free's cap for {what}: use less, or move the team to Paid in Billing"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_add_up_and_take_empties() {
        add("t-meter", FUNCTION_CALLS, 2);
        add("t-meter", FUNCTION_CALLS, 3);
        add("t-meter", DEVICE_MESSAGES, 0);
        let got: Vec<_> = take()
            .into_iter()
            .filter(|(p, _, _)| p == "t-meter")
            .collect();
        assert_eq!(got, vec![("t-meter".to_owned(), FUNCTION_CALLS, 5)]);
        assert!(take().into_iter().all(|(p, _, _)| p != "t-meter"));
    }

    #[test]
    fn gates_stop_and_slow() {
        let mut g = HashMap::new();
        g.insert(
            "t-gate-free".to_owned(),
            Gate {
                slowed: false,
                stopped: [FUNCTION_CALLS.to_owned()].into(),
            },
        );
        g.insert(
            "t-gate-slow".to_owned(),
            Gate {
                slowed: true,
                stopped: HashSet::new(),
            },
        );
        set_gates(g);
        assert!(!admit("t-gate-free", FUNCTION_CALLS));
        assert!(admit("t-gate-free", DEVICE_MESSAGES));
        assert!(admit("t-gate-open", FUNCTION_CALLS));
        let let_in = (0..50)
            .filter(|_| admit("t-gate-slow", DEVICE_MESSAGES))
            .count();
        assert_eq!(let_in, SLOWED_PER_SECOND as usize);
        // A batch goes whole, and the seconds it used up are gone.
        assert!(admit_many("t-gate-slow", REALTIME_MESSAGES, 500));
        std::thread::sleep(std::time::Duration::from_millis(1_100));
        assert!(!admit("t-gate-slow", REALTIME_MESSAGES));
        set_gates(HashMap::new());
        assert!(admit("t-gate-free", FUNCTION_CALLS));
    }
}
