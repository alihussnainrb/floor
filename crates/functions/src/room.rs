//! The memory instances have together: who gets some, and who makes room for them.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor_engine::functions::Version;

use crate::instance::{Running, Why};
use crate::{Not, Pool, State};

/// The part of the memory that a team's instances may have together, so that one team's busy
/// projects leave some for everybody else's.
#[derive(Debug, Clone)]
pub struct Share {
    /// The team.
    pub of: String,
    pub memory_mb: u32,
}

/// What an instance has.
pub(crate) struct Held {
    memory_mb: u32,
    pub project: String,
    /// The team it counts for.
    team: Option<String>,
}

/// The numbers in use.
#[derive(Default)]
pub(crate) struct Numbers(Mutex<BTreeSet<u32>>);

/// An instance's number: its folder's and its unit's name. It's given back when nothing has it any
/// more, which is later than the instance's end: a request that got the instance but hasn't
/// connected to it yet mustn't find another project's under its number.
pub(crate) struct Number {
    pub n: u32,
    all: Arc<Numbers>,
}

impl Numbers {
    /// The lowest that's `free`, and that nothing here has.
    fn take(self: &Arc<Self>, free: impl Fn(u32) -> bool) -> Number {
        let mut used = self.0.lock().expect("numbers lock");
        let n = (0..)
            .find(|n| !used.contains(n) && free(*n))
            .unwrap_or_default();
        used.insert(n);
        Number {
            n,
            all: self.clone(),
        }
    }
}

impl Drop for Number {
    fn drop(&mut self) {
        // (Not the pool's lock: whoever has that may be dropping an instance.)
        self.all.0.lock().expect("numbers lock").remove(&self.n);
    }
}

/// A place among the instances, with its memory: given back when it's dropped.
pub(crate) struct Place {
    pool: Pool,
    pub number: Arc<Number>,
}

impl Drop for Place {
    fn drop(&mut self) {
        {
            let mut st = self.pool.state();
            st.places.remove(&self.number.n);
            st.up.remove(&self.number.n);
            gauges(&st);
        }
        self.pool.inner.gone.notify_waiters();
    }
}

fn gauges(st: &State) {
    #[allow(clippy::cast_precision_loss)] // a handful of instances
    metrics::gauge!("floor_functions_instances").set(st.places.len() as f64);
    metrics::gauge!("floor_functions_memory_mb").set(f64::from(st.held(|_| true)));
}

impl State {
    /// The memory of the instances that `which` picks.
    fn held(&self, which: impl Fn(&Held) -> bool) -> u32 {
        let of = |h: &Held| if which(h) { h.memory_mb } else { 0 };
        self.places.values().map(of).sum()
    }
}

/// How much is missing for an instance, of all the memory and of its team's.
struct Missing {
    all: i64,
    team: i64,
}

impl Missing {
    fn nothing(&self) -> bool {
        self.all <= 0 && self.team <= 0
    }

    fn less(&mut self, r: &Running, team: bool) {
        self.all -= i64::from(r.memory_mb);
        if team {
            self.team -= i64::from(r.memory_mb);
        }
    }
}

impl Pool {
    /// A place for an instance of `v`. Instances with nothing to do are stopped for it, the
    /// longest idle first.
    pub(crate) async fn make_room(&self, v: &Version, share: Option<Share>) -> Result<Place, Not> {
        let mb = v.manifest.limits.memory_mb;
        let budget = self.inner.config.memory_mb;
        if mb > budget {
            return Err(Not::Started(format!(
                "it asks for {mb} MB, and functions have {budget} MB on this server"
            )));
        }
        if let Some(s) = &share
            && mb > s.memory_mb
        {
            return Err(Not::Started(format!(
                "it asks for {mb} MB, and the functions of {}'s team may have {} MB",
                v.project, s.memory_mb
            )));
        }
        // The project's own don't count against it: what it has is about to be replaced.
        let counts = |h: &Held| {
            let team = share.as_ref().map(|s| &s.of);
            h.team.is_some() && h.team.as_ref() == team && h.project != v.project
        };
        let times = &self.inner.config.times;
        let until = Instant::now() + times.stop_within + Duration::from_secs(3);
        loop {
            let gone = self.inner.gone.notified();
            tokio::pin!(gone);
            gone.as_mut().enable();
            {
                let mut st = self.state();
                let mut missing = Missing {
                    all: i64::from(st.held(|_| true) + mb) - i64::from(budget),
                    team: share.as_ref().map_or(0, |s| {
                        i64::from(st.held(counts) + mb) - i64::from(s.memory_mb)
                    }),
                };
                if missing.nothing() {
                    return Ok(self.place(&mut st, v, share));
                }
                let ours = |r: &Running| st.places.get(&r.number.n).is_some_and(counts);
                let mut idle: Vec<(Instant, &Arc<Running>)> = Vec::new();
                for r in st.up.values() {
                    if r.status().state == "stopping" {
                        missing.less(r, ours(r));
                    } else if let Some(t) = r.idle_since()
                        && t.elapsed() >= times.make_room_after
                    {
                        idle.push((t, r));
                    }
                }
                // Its team's first, where that's what's missing; then the longest idle.
                idle.sort_by_key(|(t, r)| (missing.team > 0 && !ours(r), *t));
                let mut close = Vec::new();
                for (_, r) in idle {
                    if missing.nothing() || (missing.all <= 0 && !ours(r)) {
                        break;
                    }
                    missing.less(r, ours(r));
                    close.push(r);
                }
                if let Some(s) = &share
                    && missing.team > 0
                {
                    return Err(Not::Room(format!(
                        "no room: the team's functions in use have {} of the {} MB it may have",
                        st.held(counts),
                        s.memory_mb
                    )));
                }
                if missing.all > 0 {
                    return Err(Not::Room(format!(
                        "no room: functions in use have {} of the {budget} MB",
                        st.held(|_| true)
                    )));
                }
                for r in close {
                    r.close(Why::MadeRoom);
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if tokio::time::timeout(left, gone).await.is_err() {
                return Err(Not::Room(
                    "no room: functions that should make some take long to stop".into(),
                ));
            }
        }
    }

    fn place(&self, st: &mut State, v: &Version, share: Option<Share>) -> Place {
        // Not one whose folder couldn't be removed.
        let run = &self.inner.config.run_dir;
        let number = self
            .inner
            .numbers
            .take(|n| !run.join(n.to_string()).exists());
        st.places.insert(
            number.n,
            Held {
                memory_mb: v.manifest.limits.memory_mb,
                project: v.project.clone(),
                team: share.map(|s| s.of),
            },
        );
        gauges(st);
        Place {
            pool: self.clone(),
            number: Arc::new(number),
        }
    }
}
