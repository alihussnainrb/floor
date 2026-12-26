//! Every call of a project's functions, kept for a day (docs/functions.md, "Every call"): what it
//! was, how it went, what it waited for, and what it printed.
//!
//! - **In memory while it runs**, so it shows as soon as it starts. It's written to
//!   `functions.calls` once, a moment after it's over: the last lines it printed may still be on
//!   their way.
//! - **Many in one write**, once a second at most, and none while nothing happens.
//! - **A share for each project.** Past it, calls that went well are left out first, and what's
//!   left out is counted. Memory is bounded too, for when Postgres is away.
//! - **Nothing a caller sent.** A request's body, query and address aren't kept; its token only
//!   until it's been checked for who it is.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use sqlx::{PgPool, Postgres, QueryBuilder};
use time::OffsetDateTime;
use tokio::sync::Notify;
use uuid::Uuid;

use super::Instance;

/// The header that tells an instance which call it's working on. What it prints for it can say so
/// ([`Printed::read`]).
pub const HEADER: &str = "x-floor-call";

/// How long a call is kept.
pub const KEEP: time::Duration = time::Duration::hours(24);
/// What all calls may take in Postgres; past it the oldest go early.
const MOST_BYTES: i64 = 2 * 1024 * 1024 * 1024;
/// How often partitions are made and dropped.
const TURN_EVERY: Duration = Duration::from_secs(3600);
/// How often calls are written.
const WRITE_EVERY: Duration = Duration::from_secs(1);
/// How long a call that's over waits for its last lines.
const LINGER: Duration = Duration::from_millis(500);
/// A line that doesn't say whose it is may be from a call that was over this long ago.
const LATE: Duration = Duration::from_millis(50);
/// Calls in one write.
const BATCH: usize = 500;

/// What a project's calls may take: this much at once, and as much again over some hours. At a
/// steady 5 small calls a second, all of them are kept.
const SHARE_BYTES: f64 = 24.0 * 1024.0 * 1024.0;
const SHARE_PER_SEC: f64 = 1536.0;
/// The last of a project's share is for calls that didn't go well.
const RESERVED_BYTES: f64 = 6.0 * 1024.0 * 1024.0;
/// What calls that are over may take in memory until they're written: all, and one project's.
const PENDING_BYTES: usize = 8 * 1024 * 1024;
const PROJECT_PENDING_BYTES: usize = 3 * 1024 * 1024;

/// The most of each part of a call.
const MAX_WHAT: usize = 300;
const MAX_ABOUT: usize = 120;
const MAX_WHY: usize = 1_000;
const MAX_AGENT: usize = 200;
const MAX_TOKEN: usize = 8 * 1024;
const MAX_LINES: usize = 100;
const MAX_LINES_BYTES: usize = 8 * 1024;
const MAX_LINE: usize = 2 * 1024;
/// An event's body: more of it when it failed, because then somebody will look at it.
const MAX_BODY: usize = 1024;
const MAX_BODY_FAILED: usize = 8 * 1024;
/// A row without its texts: its columns, its page and its indexes.
const ROW_BYTES: usize = 350;

/// What a call is, as it begins.
#[derive(Debug, Default)]
pub struct Began {
    /// `request`, `mqtt`, `device`, `event`, `job` or `cron`.
    pub kind: &'static str,
    /// A request's path, or the handler.
    pub what: String,
    /// What an event is about, for people.
    pub about: Option<String>,
    /// A request's method.
    pub method: Option<String>,
    pub deployment: String,
    /// The event's id, the same for all its tries; a job's own.
    pub event: Option<Uuid>,
    pub attempt: u32,
    pub tries: u32,
    /// How long it waited for its turn.
    pub queued: Duration,
    /// The event as the handler gets it.
    pub body: Option<Bytes>,
    /// A caller's bearer token, checked later for who called.
    pub token: Option<String>,
    /// A caller's `User-Agent`.
    pub agent: Option<String>,
}

/// How a call went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    Ok,
    /// The function didn't want it: 4xx.
    Rejected,
    /// A request that got a 5xx, or no answer.
    Failed,
    /// An event that failed and is tried again.
    Retried,
    /// An event that failed for the last time.
    Dropped,
    /// The caller went before the answer.
    Left,
}

impl Went {
    pub(super) fn name(self) -> &'static str {
        match self {
            Went::Ok => "ok",
            Went::Rejected => "rejected",
            Went::Failed => "failed",
            Went::Retried => "retried",
            Went::Dropped => "dropped",
            Went::Left => "left",
        }
    }

    /// How a request with this answer went.
    pub fn answered(status: u16) -> Self {
        match status {
            ..400 => Went::Ok,
            400..500 => Went::Rejected,
            _ => Went::Failed,
        }
    }
}

/// A line a call printed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLine {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// `debug`, `info`, `warn` or `error`, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub text: String,
}

/// A printed line, and what it says about itself: a framework puts `\x1e<call> <level>\x1e` before
/// what's printed while it works on a call.
#[derive(Debug, PartialEq, Eq)]
pub struct Printed<'a> {
    pub call: Option<Uuid>,
    pub level: Option<&'static str>,
    pub text: &'a str,
}

impl<'a> Printed<'a> {
    pub fn read(line: &'a str) -> Self {
        let plain = Self {
            call: None,
            level: None,
            text: line,
        };
        // (`console.group` puts spaces before everything.)
        let Some((tag, text)) = line
            .trim_start_matches(' ')
            .strip_prefix('\x1e')
            .and_then(|rest| rest.split_once('\x1e'))
        else {
            return plain;
        };
        let (call, level) = tag.split_once(' ').unwrap_or((tag, ""));
        let Ok(call) = Uuid::try_parse(call) else {
            return plain;
        };
        Self {
            call: Some(call),
            level: match level {
                "error" => Some("error"),
                "warn" => Some("warn"),
                "info" => Some("info"),
                "debug" => Some("debug"),
                _ => None,
            },
            text,
        }
    }
}

/// A row of `functions.calls`.
#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow)]
struct Row {
    project_id: Uuid,
    id: Uuid,
    kind: String,
    what: String,
    about: Option<String>,
    method: Option<String>,
    /// Empty while it runs.
    result: String,
    status: Option<i32>,
    why: Option<String>,
    event_id: Option<Uuid>,
    attempt: i32,
    tries: i32,
    queue_ms: i64,
    start_ms: Option<i64>,
    ran_ms: i64,
    waited_with: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option")]
    instance_since: Option<OffsetDateTime>,
    deployment: String,
    caller_kind: Option<String>,
    caller_id: Option<String>,
    agent: Option<String>,
    body: Option<String>,
    body_bytes: Option<i64>,
    lines: Json<Vec<CallLine>>,
    lines_lost: i32,
}

impl Row {
    /// About what it takes, in memory and in Postgres.
    fn bytes(&self) -> usize {
        let len = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        let lines: usize = self.lines.0.iter().map(|l| l.text.len() + 60).sum();
        ROW_BYTES
            + self.what.len()
            + len(&self.about)
            + len(&self.why)
            + len(&self.agent)
            + len(&self.body)
            + lines
    }
}

/// A call that runs, or that's over and not written yet.
struct Kept {
    row: Row,
    began: Instant,
    /// Since when an instance has it.
    ran: Option<Instant>,
    /// The instance's number, while it's there.
    instance: Option<u32>,
    /// The whole event, until it's over.
    body: Option<Bytes>,
    token: Option<String>,
    lines: VecDeque<CallLine>,
    lines_bytes: usize,
    over: Option<Instant>,
    /// What it counts for in the bytes that wait to be written.
    pending: usize,
    writing: bool,
}

/// What a project may still take.
struct Share {
    left: f64,
    at: Instant,
}

impl Share {
    fn now(&mut self) -> f64 {
        let since = self.at.elapsed().as_secs_f64();
        self.at = Instant::now();
        self.left = (self.left + since * SHARE_PER_SEC).min(SHARE_BYTES);
        self.left
    }
}

struct OfProject {
    id: Uuid,
    /// By id, so in the order they began.
    calls: BTreeMap<Uuid, Kept>,
    /// The calls on each instance.
    at_work: HashMap<u32, Vec<Uuid>>,
    /// The last to leave each instance, and when.
    just_left: HashMap<u32, (Uuid, Instant)>,
    share: Share,
    pending: usize,
    /// Not kept, since it was last written.
    left_out: u64,
}

#[derive(Default)]
struct State {
    projects: HashMap<String, OfProject>,
    /// Bytes of calls that are over and not written.
    pending: usize,
}

struct Inner {
    db: PgPool,
    /// Who signs tokens.
    issuer: String,
    state: Mutex<State>,
    /// Something is there to write.
    some: Notify,
    /// One writer at a time.
    writer: tokio::sync::Mutex<()>,
}

/// What came of a look at what there is to write.
enum Wrote {
    /// Some; there may be more.
    Some,
    /// Nothing yet: what's over waits for its last lines.
    Waits,
    All,
    /// Postgres doesn't answer.
    Away,
}

enum Failed {
    Away,
    /// Postgres doesn't take these, now or later.
    Refused,
}

/// The calls of every project's functions on this floord.
#[derive(Clone)]
pub struct Calls {
    inner: Arc<Inner>,
}

/// One call, from when Floor begins with it. Dropped without a word of how it went, its caller
/// left.
pub struct Call {
    calls: Calls,
    project: String,
    id: Uuid,
    open: bool,
}

impl Call {
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// An instance has it now.
    pub fn runs_on(&self, i: &Instance) {
        let mut st = self.calls.state();
        let Some(p) = st.projects.get_mut(&self.project) else {
            return;
        };
        let Some(k) = p.calls.get_mut(&self.id) else {
            return;
        };
        k.ran = Some(Instant::now());
        k.instance = Some(i.number);
        k.row.instance_since = Some(i.since);
        if let Some(others) = i.waited_with {
            k.row.start_ms = Some(ms(k.began.elapsed()));
            k.row.waited_with = Some(i32::try_from(others).unwrap_or(i32::MAX));
        }
        p.at_work.entry(i.number).or_default().push(self.id);
    }

    /// Somebody's `floor dev` has it now.
    pub(super) fn runs_in_dev(&self) {
        let mut st = self.calls.state();
        let p = st.projects.get_mut(&self.project);
        if let Some(k) = p.and_then(|p| p.calls.get_mut(&self.id)) {
            k.ran = Some(Instant::now());
        }
    }

    /// It's over. `why` says what went wrong.
    pub fn over(mut self, went: Went, status: Option<u16>, why: Option<&str>) {
        self.end(went, status, why);
    }

    fn end(&mut self, went: Went, status: Option<u16>, why: Option<&str>) {
        if std::mem::replace(&mut self.open, false) {
            self.calls.end(&self.project, self.id, went, status, why);
        }
    }

    /// It never got to the function, and it isn't a try: as if it hadn't been.
    pub fn never_was(mut self) {
        self.open = false;
        let mut st = self.calls.state();
        if let Some(p) = st.projects.get_mut(&self.project) {
            p.take(self.id);
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.end(Went::Left, None, None);
    }
}

impl OfProject {
    fn new(id: Uuid) -> Self {
        Self {
            id,
            calls: BTreeMap::new(),
            at_work: HashMap::new(),
            just_left: HashMap::new(),
            share: Share {
                left: SHARE_BYTES,
                at: Instant::now(),
            },
            pending: 0,
            left_out: 0,
        }
    }

    /// Takes a call that isn't over away.
    fn take(&mut self, id: Uuid) -> Option<Kept> {
        let k = self.calls.remove(&id)?;
        if let Some(n) = k.instance {
            self.left_instance(n, id);
        }
        Some(k)
    }

    fn left_instance(&mut self, number: u32, id: Uuid) {
        if let Some(all) = self.at_work.get_mut(&number) {
            all.retain(|c| *c != id);
            if all.is_empty() {
                self.at_work.remove(&number);
            }
        }
        self.just_left.insert(number, (id, Instant::now()));
    }

    /// Whose a line is that doesn't say: the only call its instance was working on.
    fn only_one(&self, instance: u32) -> Option<Uuid> {
        let left = self
            .just_left
            .get(&instance)
            .filter(|(_, at)| at.elapsed() < LATE)
            .map(|(id, _)| *id);
        match (
            self.at_work.get(&instance).map_or(&[][..], Vec::as_slice),
            left,
        ) {
            ([one], None) => Some(*one),
            ([], Some(one)) => Some(one),
            _ => None,
        }
    }

    fn is_idle(&mut self) -> bool {
        self.calls.is_empty() && self.left_out == 0 && self.share.now() >= SHARE_BYTES
    }
}

impl Calls {
    /// Keeps calls in this floord's Postgres, from now on.
    pub fn new(db: PgPool, issuer: &str) -> Self {
        let me = Self {
            inner: Arc::new(Inner {
                db,
                issuer: issuer.to_owned(),
                state: Mutex::default(),
                some: Notify::new(),
                writer: tokio::sync::Mutex::default(),
            }),
        };
        let weak = Arc::downgrade(&me.inner);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(TURN_EVERY);
            loop {
                every.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                Calls { inner }.turn().await;
            }
        });
        let weak = Arc::downgrade(&me.inner);
        tokio::spawn(async move {
            loop {
                let Some(inner) = weak.upgrade() else { break };
                let me = Calls { inner };
                match me.write(false).await {
                    Wrote::Some => continue,
                    Wrote::Waits | Wrote::Away => {}
                    Wrote::All => {
                        // Nothing to write until a call is over.
                        let _ = tokio::time::timeout(TURN_EVERY, me.inner.some.notified()).await;
                    }
                }
                drop(me);
                tokio::time::sleep(WRITE_EVERY).await;
            }
        });
        me
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().expect("calls lock")
    }

    /// A call begins.
    pub fn begin(&self, project: &str, project_id: Uuid, b: Began) -> Call {
        let id = Uuid::now_v7();
        let row = Row {
            project_id,
            id,
            kind: b.kind.to_owned(),
            what: clean(&b.what, MAX_WHAT),
            about: b.about.map(|a| clean(&a, MAX_ABOUT)),
            method: b.method.map(|m| clean(&m, 20)),
            event_id: b.event,
            attempt: i32::try_from(b.attempt).unwrap_or(i32::MAX),
            tries: i32::try_from(b.tries).unwrap_or(i32::MAX),
            queue_ms: ms(b.queued),
            deployment: b.deployment,
            agent: b.agent.map(|a| clean(&a, MAX_AGENT)),
            body_bytes: b.body.as_ref().map(|b| b.len() as i64),
            ..Row::default()
        };
        let kept = Kept {
            row,
            began: Instant::now(),
            ran: None,
            instance: None,
            body: b.body,
            token: b.token.filter(|t| t.len() <= MAX_TOKEN),
            lines: VecDeque::new(),
            lines_bytes: 0,
            over: None,
            pending: 0,
            writing: false,
        };
        let mut st = self.state();
        let p = st
            .projects
            .entry(project.to_owned())
            .or_insert_with(|| OfProject::new(project_id));
        p.id = project_id;
        p.calls.insert(id, kept);
        Call {
            calls: self.clone(),
            project: project.to_owned(),
            id,
            open: true,
        }
    }

    fn end(&self, project: &str, id: Uuid, went: Went, status: Option<u16>, why: Option<&str>) {
        let mut st = self.state();
        let all_pending = st.pending;
        let Some(p) = st.projects.get_mut(project) else {
            return;
        };
        let Some(mut k) = p.take(id) else { return };
        let row = &mut k.row;
        went.name().clone_into(&mut row.result);
        row.status = status.map(i32::from);
        row.why = why.map(|w| clean(w, MAX_WHY));
        row.ran_ms = k.ran.map_or(0, |at| ms(at.elapsed()).max(1));
        let bad = !matches!(went, Went::Ok | Went::Left);
        if let Some(b) = k.body.take() {
            let most = if bad { MAX_BODY_FAILED } else { MAX_BODY };
            row.body = Some(clean(&String::from_utf8_lossy(&b), most));
        }
        let bytes = row.bytes() + k.lines_bytes;
        let least = if bad { 0.0 } else { RESERVED_BYTES };
        if p.share.now() <= least
            || p.pending + bytes > PROJECT_PENDING_BYTES
            || all_pending + bytes > PENDING_BYTES
        {
            p.left_out += 1;
        } else {
            k.over = Some(Instant::now());
            k.pending = bytes;
            p.pending += bytes;
            p.calls.insert(id, k);
            st.pending += bytes;
        }
        drop(st);
        self.inner.some.notify_one();
    }

    /// Whose a line is that instance `number` of `project` printed, and keeps it with that call.
    pub fn printed(&self, project: &str, number: u32, line: &Printed<'_>) -> Option<Uuid> {
        let mut st = self.state();
        let p = st.projects.get_mut(project)?;
        // (Another project's call isn't among these, whatever a line says.)
        let id = line.call.or_else(|| p.only_one(number))?;
        let k = p.calls.get_mut(&id)?;
        if k.writing {
            return Some(id);
        }
        let text = clean(line.text, MAX_LINE);
        k.lines_bytes += text.len();
        k.lines.push_back(CallLine {
            at: OffsetDateTime::now_utc(),
            level: line.level.map(str::to_owned),
            text,
        });
        while (k.lines.len() > MAX_LINES || k.lines_bytes > MAX_LINES_BYTES)
            && let Some(l) = k.lines.pop_front()
        {
            k.lines_bytes -= l.text.len();
            k.row.lines_lost += 1;
        }
        Some(id)
    }

    /// A deleted project: what's in memory. (Its rows went with it.)
    pub fn forget(&self, project: &str) {
        let mut st = self.state();
        if let Some(p) = st.projects.remove(project) {
            st.pending = st.pending.saturating_sub(p.pending);
        }
    }

    /// Writes what's over, for floord's own end.
    pub async fn finish(&self) {
        // (When Postgres is away, it won't be back in time.)
        while matches!(self.write(true).await, Wrote::Some) {}
    }

    // --- writing -----------------------------------------------------------------------------

    /// Makes the next partitions and drops old ones.
    async fn turn(&self) {
        let turned = async {
            let mut tx = self.inner.db.begin().await?;
            // It waits for nobody's long query, and nobody waits long for it.
            sqlx::query("SET LOCAL lock_timeout = '3s'")
                .execute(&mut *tx)
                .await?;
            let early: i32 =
                sqlx::query_scalar("SELECT functions.turn_calls(make_interval(hours => $1), $2)")
                    .bind(i32::try_from(KEEP.whole_hours()).unwrap_or(24))
                    .bind(MOST_BYTES)
                    .fetch_one(&mut *tx)
                    .await?;
            tx.commit().await?;
            Ok::<_, sqlx::Error>(early)
        };
        match turned.await {
            Ok(0) => {}
            Ok(n) => tracing::warn!(
                partitions = n,
                "functions' calls took too much: the oldest went early"
            ),
            Err(e) => {
                tracing::warn!(error = %e, "making room for functions' calls failed; tried again")
            }
        }
    }

    /// Writes calls that are over: those that waited a moment, or `all`.
    async fn write(&self, all: bool) -> Wrote {
        let _one = self.inner.writer.lock().await;
        let (batch, left_out) = self.take_batch(all);
        if batch.is_empty() && left_out.is_empty() {
            let st = self.state();
            let over = |p: &OfProject| p.calls.values().any(|k| k.over.is_some());
            return if st.projects.values().any(over) {
                Wrote::Waits
            } else {
                Wrote::All
            };
        }
        let rows = self.ready(batch).await;
        let written = self.insert(&rows, &left_out).await;
        let mut st = self.state();
        if matches!(written, Err(Failed::Away)) {
            for (project, row) in &rows {
                let p = st.projects.get_mut(project);
                if let Some(k) = p.and_then(|p| p.calls.get_mut(&row.id)) {
                    k.writing = false;
                }
            }
            return Wrote::Away;
        }
        for (project, n) in &left_out {
            if let Some(p) = st.projects.get_mut(project) {
                p.left_out = p.left_out.saturating_sub(*n);
            }
        }
        let mut freed = 0;
        for (project, row) in &rows {
            let Some(p) = st.projects.get_mut(project) else {
                continue;
            };
            if let Some(k) = p.calls.remove(&row.id) {
                p.pending = p.pending.saturating_sub(k.pending);
                freed += k.pending;
            }
            p.share.left -= row.bytes() as f64;
            if written.is_err() {
                p.left_out += 1;
            }
        }
        st.pending = st.pending.saturating_sub(freed);
        st.projects.retain(|_, p| !p.is_idle());
        Wrote::Some
    }

    /// The next calls to write with their tokens, and what was left out.
    #[allow(clippy::type_complexity)]
    fn take_batch(&self, all: bool) -> (Vec<(String, Row, Option<String>)>, Vec<(String, u64)>) {
        let mut st = self.state();
        let mut batch = Vec::new();
        let mut left_out = Vec::new();
        for (project, p) in &mut st.projects {
            if p.left_out > 0 {
                left_out.push((project.clone(), p.left_out));
            }
            p.just_left.retain(|_, (_, at)| at.elapsed() < LATE);
            for k in p.calls.values_mut() {
                if batch.len() >= BATCH {
                    break;
                }
                if k.over.is_some_and(|at| all || at.elapsed() >= LINGER) {
                    k.writing = true;
                    batch.push((project.clone(), k.row(), k.token.clone()));
                }
            }
        }
        (batch, left_out)
    }

    /// Finds out who called.
    async fn ready(&self, batch: Vec<(String, Row, Option<String>)>) -> Vec<(String, Row)> {
        // (By project too: another's token isn't somebody here.)
        let mut known: HashMap<(String, String), Option<(String, String)>> = HashMap::new();
        let mut rows = Vec::with_capacity(batch.len());
        for (project, mut row, token) in batch {
            if let Some(token) = token {
                let key = (project.clone(), token);
                let who = match known.get(&key) {
                    Some(w) => w.clone(),
                    None => {
                        let w = self.caller(&project, &key.1).await;
                        known.insert(key, w.clone());
                        w
                    }
                };
                (row.caller_kind, row.caller_id) = who.unzip();
            }
            rows.push((project, row));
        }
        rows
    }

    /// Whose a token is: (`user`, `service` or `device`, its id). None for one that isn't good
    /// for the project.
    async fn caller(&self, project: &str, token: &str) -> Option<(String, String)> {
        let claims = floor_identity::keys::verify(&self.inner.db, token, &self.inner.issuer)
            .await
            .ok()?;
        if claims["project"] != project {
            return None;
        }
        let (kind, id) = match claims["token_use"].as_str()? {
            "device" => ("device", &claims["hardware_id"]),
            "service" => ("service", &claims["client_id"]),
            "access" => ("user", &claims["sub"]),
            _ => return None,
        };
        Some((kind.to_owned(), clean(id.as_str()?, 200)))
    }

    async fn insert(
        &self,
        rows: &[(String, Row)],
        left_out: &[(String, u64)],
    ) -> Result<(), Failed> {
        let mut result = self.try_insert(rows, left_out).await;
        // No partition for a row: this floord was away for long.
        let no_partition = |e: &sqlx::Error| {
            e.as_database_error()
                .is_some_and(|d| d.code().as_deref() == Some("23514"))
        };
        if result.as_ref().is_err_and(no_partition) {
            self.turn().await;
            result = self.try_insert(rows, left_out).await;
        }
        result.map_err(|e| {
            tracing::warn!(error = %e, calls = rows.len(), "writing functions' calls failed");
            match e {
                sqlx::Error::Database(_) => Failed::Refused,
                _ => Failed::Away,
            }
        })
    }

    async fn try_insert(
        &self,
        rows: &[(String, Row)],
        left_out: &[(String, u64)],
    ) -> Result<(), sqlx::Error> {
        if !rows.is_empty() {
            let rows: Vec<&Row> = rows.iter().map(|(_, r)| r).collect();
            sqlx::query(
                "INSERT INTO functions.calls
                 SELECT * FROM jsonb_populate_recordset(NULL::functions.calls, $1)
                 ON CONFLICT DO NOTHING",
            )
            .bind(Json(rows))
            .execute(&self.inner.db)
            .await?;
        }
        let (projects, calls): (Vec<Uuid>, Vec<i64>) = {
            let st = self.state();
            left_out
                .iter()
                .filter_map(|(p, n)| Some((st.projects.get(p)?.id, i64::try_from(*n).ok()?)))
                .unzip()
        };
        if !projects.is_empty() {
            sqlx::query(
                "INSERT INTO functions.calls_left_out AS l (project_id, hour, calls)
                 SELECT p, date_trunc('hour', now()), n
                   FROM unnest($1::uuid[], $2::bigint[]) AS u (p, n)
                 ON CONFLICT (project_id, hour) DO UPDATE SET calls = l.calls + excluded.calls",
            )
            .bind(projects)
            .bind(calls)
            .execute(&self.inner.db)
            .await?;
        }
        Ok(())
    }

    // --- reading -----------------------------------------------------------------------------

    /// A project's calls, newest first, running ones among them.
    pub async fn list(
        &self,
        project: &str,
        project_id: Uuid,
        f: &Filter,
    ) -> Result<Page, sqlx::Error> {
        let most = f.limit.clamp(1, MAX_PAGE);
        let look = Look::new(f);
        // Memory first: what's written meanwhile is in one or the other.
        let mut found: BTreeMap<Uuid, CallSummary> = {
            let st = self.state();
            let calls = st
                .projects
                .get(project)
                .filter(|p| p.id == project_id)
                .map(|p| &p.calls);
            calls
                .into_iter()
                .flat_map(|c| c.range(..f.before.unwrap_or(Uuid::max())).rev())
                .filter(|(_, k)| f.takes(&k.row, &look))
                .take(most + 1)
                .map(|(id, k)| (*id, k.summary()))
                .collect()
        };
        let mut q: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT project_id, id, kind, what, about, method, result, status, why, event_id,
                    attempt, tries, queue_ms, start_ms, ran_ms, waited_with, instance_since,
                    deployment, caller_kind, caller_id, agent, NULL::text AS body, body_bytes,
                    '[]'::jsonb AS lines, lines_lost
               FROM functions.calls WHERE project_id = ",
        );
        q.push_bind(project_id);
        q.push(" AND id >= ").push_bind(oldest());
        if let Some(b) = f.before {
            q.push(" AND id < ").push_bind(b);
        }
        if let Some(k) = &f.kind {
            q.push(" AND kind = ").push_bind(k);
        }
        match f.result.as_deref() {
            None => {}
            // What's running is only in memory.
            Some("running") => {
                q.push(" AND false");
            }
            // (For its index.)
            Some("failed") => {
                q.push(" AND result <> 'ok' AND result IN ('failed', 'retried', 'dropped')");
            }
            Some("ok") => {
                q.push(" AND result = 'ok'");
            }
            Some(r) => {
                q.push(" AND result <> 'ok' AND result = ").push_bind(r);
            }
        }
        if f.cold {
            q.push(" AND start_ms IS NOT NULL");
        }
        if let Some(t) = &look.text {
            let mut like = String::from("%");
            for c in t.chars() {
                if matches!(c, '\\' | '%' | '_') {
                    like.push('\\');
                }
                like.push(c);
            }
            like.push('%');
            q.push(" AND (what ILIKE ").push_bind(like.clone());
            q.push(" OR about ILIKE ").push_bind(like);
            if let Some(end) = &look.id {
                q.push(" OR right(id::text, 6) = ").push_bind(end.clone());
                q.push(" OR right(event_id::text, 6) = ")
                    .push_bind(end.clone());
            }
            q.push(")");
        }
        q.push(" ORDER BY id DESC LIMIT ")
            .push_bind(most as i64 + 1);
        for r in q.build_query_as::<Row>().fetch_all(&self.inner.db).await? {
            found.entry(r.id).or_insert_with(|| summary(&r, None));
        }
        let left_out: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(calls), 0)::bigint FROM functions.calls_left_out
              WHERE project_id = $1 AND hour > now() - interval '25 hours'",
        )
        .bind(project_id)
        .fetch_one(&self.inner.db)
        .await?;
        let more = found.len() > most;
        let calls: Vec<CallSummary> = found.into_values().rev().take(most).collect();
        Ok(Page {
            next: calls.last().filter(|_| more).map(|c| c.id),
            calls,
            left_out,
        })
    }

    /// One call with all there is to it, or none: it was never there, or that's over a day ago.
    pub async fn one(
        &self,
        project: &str,
        project_id: Uuid,
        id: Uuid,
    ) -> Result<Option<CallDetail>, sqlx::Error> {
        let kept = {
            let st = self.state();
            let of = st.projects.get(project).filter(|p| p.id == project_id);
            of.and_then(|p| p.calls.get(&id))
                .map(|k| (k.row(), k.summary(), k.token.clone()))
        };
        let (row, summary) = match kept {
            Some((mut row, summary, token)) => {
                if let Some(t) = token {
                    (row.caller_kind, row.caller_id) = self.caller(project, &t).await.unzip();
                }
                (row, summary)
            }
            None => {
                let row: Option<Row> = sqlx::query_as(
                    "SELECT * FROM functions.calls WHERE project_id = $1 AND id = $2 AND id >= $3",
                )
                .bind(project_id)
                .bind(id)
                .bind(oldest())
                .fetch_optional(&self.inner.db)
                .await?;
                let Some(row) = row else { return Ok(None) };
                let s = summary(&row, None);
                (row, s)
            }
        };
        let tries = match row.event_id {
            Some(e) => self.tries(project, project_id, e, &summary).await?,
            None => vec![summary.clone()],
        };
        let caller = match (row.caller_kind, row.caller_id) {
            (Some(kind), Some(id)) => {
                let name = self.name(project_id, &kind, &id).await?;
                Some(Caller { kind, id, name })
            }
            _ => None,
        };
        Ok(Some(CallDetail {
            summary,
            tries,
            instance_since: row.instance_since,
            waited_with: row.waited_with,
            deployment: row.deployment,
            caller,
            agent: row.agent,
            body: row.body,
            body_bytes: row.body_bytes,
            lines: row.lines.0,
            lines_lost: row.lines_lost,
        }))
    }

    /// Every try of an event, newest first.
    async fn tries(
        &self,
        project: &str,
        project_id: Uuid,
        event: Uuid,
        this: &CallSummary,
    ) -> Result<Vec<CallSummary>, sqlx::Error> {
        let mut found: BTreeMap<Uuid, CallSummary> = {
            let st = self.state();
            let calls = st.projects.get(project).into_iter().flat_map(|p| &p.calls);
            calls
                .filter(|(_, k)| k.row.event_id == Some(event))
                .map(|(id, k)| (*id, k.summary()))
                .collect()
        };
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT project_id, id, kind, what, about, method, result, status, why, event_id,
                    attempt, tries, queue_ms, start_ms, ran_ms, waited_with, instance_since,
                    deployment, caller_kind, caller_id, agent, NULL::text AS body, body_bytes,
                    '[]'::jsonb AS lines, lines_lost
               FROM functions.calls
              WHERE project_id = $1 AND event_id = $2 AND (attempt > 1 OR result <> 'ok')
                AND id >= $3
              ORDER BY id DESC LIMIT 100",
        )
        .bind(project_id)
        .bind(event)
        .bind(oldest())
        .fetch_all(&self.inner.db)
        .await?;
        for r in rows {
            found.entry(r.id).or_insert_with(|| summary(&r, None));
        }
        found.entry(this.id).or_insert_with(|| this.clone());
        Ok(found.into_values().rev().collect())
    }

    /// What people call a caller, as it's now.
    async fn name(
        &self,
        project_id: Uuid,
        kind: &str,
        id: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let (sql, id) = match kind {
            "user" => (
                "SELECT coalesce(nullif(name, ''), email, username, phone) FROM auth.users
                  WHERE project_id = $1 AND id::text = $2",
                id,
            ),
            "service" => (
                "SELECT name FROM identity.oidc_clients WHERE project_id = $1 AND client_id = $2",
                id,
            ),
            _ => return Ok(None),
        };
        sqlx::query_scalar(sql)
            .bind(project_id)
            .bind(id)
            .fetch_optional(&self.inner.db)
            .await
    }
}

impl Kept {
    /// Its row as it is now.
    fn row(&self) -> Row {
        let mut r = self.row.clone();
        r.lines = Json(self.lines.iter().cloned().collect());
        if let Some(b) = &self.body {
            r.body = Some(clean(&String::from_utf8_lossy(b), MAX_BODY_FAILED));
        }
        r
    }

    fn summary(&self) -> CallSummary {
        let took = self.over.is_none().then(|| self.began.elapsed());
        summary(&self.row, took)
    }
}

// --- as they're read -------------------------------------------------------------------------

/// The most calls in one page.
pub const MAX_PAGE: usize = 200;

/// Which calls to list.
#[derive(Debug, Default)]
pub struct Filter {
    pub limit: usize,
    /// Older than this one.
    pub before: Option<Uuid>,
    pub kind: Option<String>,
    /// `running`, `failed` (tried again and dropped too), or a result as it is.
    pub result: Option<String>,
    /// Those that waited for an instance to start.
    pub cold: bool,
    /// Part of a path, a handler or what it was about, or an id as people see it.
    pub q: Option<String>,
}

/// What a search looks for.
struct Look {
    text: Option<String>,
    /// The end of an id.
    id: Option<String>,
}

impl Look {
    fn new(f: &Filter) -> Self {
        let text =
            f.q.as_deref()
                .map(|q| clean(q.trim(), MAX_WHAT).to_lowercase())
                .filter(|q| !q.is_empty());
        let id = text.as_deref().and_then(|t| {
            let end = t
                .strip_prefix("req_")
                .or_else(|| t.strip_prefix("evt_"))
                .or_else(|| t.strip_prefix("job_"))
                .unwrap_or(t);
            let hex = end.len() >= SHORT && end.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
            hex.then(|| end[end.len() - SHORT..].to_owned())
        });
        Self { text, id }
    }
}

impl Filter {
    fn takes(&self, r: &Row, look: &Look) -> bool {
        if self.kind.as_ref().is_some_and(|k| *k != r.kind) {
            return false;
        }
        let result = match self.result.as_deref() {
            None => true,
            Some("running") => r.result.is_empty(),
            Some("failed") => matches!(r.result.as_str(), "failed" | "retried" | "dropped"),
            Some(x) => r.result == x,
        };
        if !result || (self.cold && r.start_ms.is_none()) {
            return false;
        }
        let Some(text) = &look.text else { return true };
        r.what.to_lowercase().contains(text)
            || r.about
                .as_ref()
                .is_some_and(|a| a.to_lowercase().contains(text))
            || look.id.as_ref().is_some_and(|end| {
                r.id.to_string().ends_with(end)
                    || r.event_id.is_some_and(|e| e.to_string().ends_with(end))
            })
    }
}

/// A page of calls.
#[derive(Debug, Serialize)]
pub struct Page {
    /// Newest first.
    pub calls: Vec<CallSummary>,
    /// Pass it as `before` for the next page; none on the last.
    pub next: Option<Uuid>,
    /// Calls of the last day that weren't kept: the project had more than its share.
    pub left_out: i64,
}

/// One call, as in a list.
#[derive(Debug, Clone, Serialize)]
pub struct CallSummary {
    pub id: Uuid,
    /// The same, short: `req_…`, `evt_…` or `job_…`. An event's tries have one name.
    pub name: String,
    /// When Floor began with it.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// `request`, `mqtt`, `device`, `event`, `job` or `cron`.
    pub kind: String,
    /// A request's path, or the handler.
    pub what: String,
    /// What an event was about.
    pub about: Option<String>,
    pub method: Option<String>,
    /// `running`; `ok`, `rejected` (4xx), `failed` (5xx or no answer) or `left` (the caller went
    /// first); for events also `retried` and `dropped`.
    pub result: String,
    /// What it answered with.
    pub status: Option<i32>,
    /// What went wrong.
    pub why: Option<String>,
    /// The event's id, the same for all its tries; a job's own.
    pub event: Option<Uuid>,
    pub attempt: i32,
    /// How many tries it gets.
    pub max_attempts: i32,
    /// Until it was over, or until now: waiting and running.
    pub took_ms: i64,
    pub queue_ms: i64,
    /// How long it waited for an instance to start; none when one ran already.
    pub start_ms: Option<i64>,
    /// How long the function had it.
    pub ran_ms: Option<i64>,
}

/// Who made a request, by the token they came with.
#[derive(Debug, Serialize)]
pub struct Caller {
    /// `user`, `service` or `device`.
    pub kind: String,
    pub id: String,
    pub name: Option<String>,
}

/// All there is about one call.
#[derive(Debug, Serialize)]
pub struct CallDetail {
    #[serde(flatten)]
    pub summary: CallSummary,
    /// Every try of the event, newest first, this one among them.
    pub tries: Vec<CallSummary>,
    /// Since when the instance ran that had it.
    #[serde(with = "time::serde::rfc3339::option")]
    pub instance_since: Option<OffsetDateTime>,
    /// Others that waited for the same start.
    pub waited_with: Option<i32>,
    pub deployment: String,
    pub caller: Option<Caller>,
    /// The start of the caller's `User-Agent`.
    pub agent: Option<String>,
    /// The start of an event, as the handler got it. A request's isn't kept.
    pub body: Option<String>,
    pub body_bytes: Option<i64>,
    /// What it printed: the last lines.
    pub lines: Vec<CallLine>,
    /// Lines before those.
    pub lines_lost: i32,
}

/// How much of an id is in a name.
const SHORT: usize = 6;

/// `running` is how long it has been at it, when it's not over.
fn summary(r: &Row, running: Option<Duration>) -> CallSummary {
    let prefix = match r.kind.as_str() {
        "request" => "req",
        "job" | "cron" => "job",
        _ => "evt",
    };
    let id = r.event_id.unwrap_or(r.id).simple().to_string();
    let over = r.start_ms.unwrap_or(0) + r.ran_ms;
    CallSummary {
        id: r.id,
        name: format!("{prefix}_{}", &id[id.len() - SHORT..]),
        at: began_at(r.id),
        kind: r.kind.clone(),
        what: r.what.clone(),
        about: r.about.clone(),
        method: r.method.clone(),
        result: if running.is_some() {
            "running".into()
        } else {
            r.result.clone()
        },
        status: r.status,
        why: r.why.clone(),
        event: r.event_id,
        attempt: r.attempt,
        max_attempts: r.tries,
        took_ms: r.queue_ms + running.map_or(over, ms),
        queue_ms: r.queue_ms,
        start_ms: r.start_ms,
        ran_ms: running.is_none().then_some(r.ran_ms),
    }
}

/// What a job's payload says, when it's little: `zone 6`.
pub(super) fn in_short(json: &str) -> Option<String> {
    use serde_json::Value;

    let one = |v: &Value| {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
        .filter(|s| !s.is_empty() && s.chars().count() <= 40)
    };
    match serde_json::from_str::<Value>(json).ok()? {
        Value::Object(o) => {
            let said: Vec<String> = o
                .iter()
                .filter_map(|(k, v)| Some(format!("{k} {}", one(v)?)))
                .take(2)
                .collect();
            (!said.is_empty()).then(|| said.join(", "))
        }
        v => one(&v),
    }
}

/// When a call with this id began.
fn began_at(id: Uuid) -> OffsetDateTime {
    let nanos = (id.as_u128() >> 80) as i128 * 1_000_000;
    OffsetDateTime::from_unix_timestamp_nanos(nanos).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// The lowest id of a call that's still kept.
fn oldest() -> Uuid {
    let at = (OffsetDateTime::now_utc() - KEEP).unix_timestamp_nanos() / 1_000_000;
    Uuid::from_u128((at.max(0) as u128) << 80)
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// At most `most` bytes of `s`, and nothing Postgres can't keep.
fn clean(s: &str, most: usize) -> String {
    let s = if s.contains('\0') {
        s.replace('\0', "\u{fffd}")
    } else {
        s.to_owned()
    };
    if s.len() <= most {
        return s;
    }
    let mut s = s;
    s.truncate(s.floor_char_boundary(most));
    s.push('…');
    s
}
