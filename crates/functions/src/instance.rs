//! One running instance: from its folder and sockets to the end of its process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor_engine::functions::bindings::OpenBindings;
use floor_engine::functions::{Upstream, Version};
use serde::Serialize;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::Notify;

use crate::logs::Log;
use crate::room::Number;
use crate::runner::{Child, Times};
use crate::sockets::Forward;
use crate::usage::Meter;

/// An instance's own socket, in its folder.
pub(crate) const LISTEN: &str = "fn.sock";
pub(crate) const BINDINGS: &str = "bindings.sock";
/// How long one health check may take. An instance that's only slow isn't stuck
/// ([`Times::stuck_after`]).
const CHECK_WITHIN: Duration = Duration::from_secs(5);
/// How often a starting instance's folder of sockets is looked into.
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How long a replaced instance may go on with what it has: the longest job, and a little.
const DRAIN_WITHIN: Duration = Duration::from_secs(300);
/// How often a stopping instance's use is read: what it does last counts too.
const READ_EVERY: Duration = Duration::from_millis(250);

/// Why an instance is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It had nothing to do.
    Idle,
    /// Another project's needed its memory, and it had nothing to do.
    MadeRoom,
    /// Its variables changed.
    Restarted,
    /// The addresses it may connect to are old.
    Refreshed,
    /// It stopped answering.
    Stuck,
    /// It ended by itself.
    Ended,
    /// floord is stopping.
    Shutdown,
    /// Its project was deleted.
    Deleted,
}

impl Why {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Why::Idle => "idle",
            Why::MadeRoom => "made_room",
            Why::Restarted => "restarted",
            Why::Refreshed => "refreshed",
            Why::Stuck => "stuck",
            Why::Ended => "ended",
            Why::Shutdown => "shutdown",
            Why::Deleted => "deleted",
        }
    }

    /// Whether it doesn't wait for what the instance is doing.
    fn at_once(self) -> bool {
        matches!(self, Why::Shutdown | Why::Deleted)
    }
}

struct Usage {
    in_use: usize,
    /// Since when nothing used it; what matters while `in_use` is 0.
    idle_since: Instant,
    /// Set once: from then on nobody new gets it.
    closing: Option<(Why, Instant)>,
}

pub(crate) struct Running {
    pub number: Arc<Number>,
    pub project: String,
    pub deployment: String,
    pub memory_mb: u32,
    pub since: OffsetDateTime,
    pub at: Upstream,
    pub meter: Meter,
    usage: Mutex<Usage>,
    /// Something changed that its supervisor should look at.
    wake: Notify,
}

/// A use of an instance: it isn't stopped for being idle while this exists.
pub(crate) struct Hold(Arc<Running>);

impl Drop for Hold {
    fn drop(&mut self) {
        let mut u = self.0.usage.lock().expect("instance lock");
        u.in_use -= 1;
        u.idle_since = Instant::now();
        if u.in_use == 0 {
            self.0.wake.notify_one();
        }
    }
}

/// What its supervisor does next.
enum Next {
    Stop(Why),
    /// Nothing before this has passed.
    Look(Duration),
}

impl Running {
    pub fn new(number: Arc<Number>, v: &Version, at: Upstream) -> Self {
        Self {
            number,
            project: v.project.clone(),
            deployment: v.deployment.clone(),
            memory_mb: v.manifest.limits.memory_mb,
            since: OffsetDateTime::now_utc(),
            at,
            meter: Meter::new(&v.project),
            usage: Mutex::new(Usage {
                in_use: 0,
                idle_since: Instant::now(),
                closing: None,
            }),
            wake: Notify::new(),
        }
    }

    /// A use of it, unless it's stopping.
    pub fn hold(self: &Arc<Self>) -> Option<Hold> {
        let mut u = self.usage.lock().expect("instance lock");
        if u.closing.is_some() {
            return None;
        }
        u.in_use += 1;
        Some(Hold(self.clone()))
    }

    /// Lets nobody new use it; it stops when those that do are done.
    pub fn close(&self, why: Why) {
        let mut u = self.usage.lock().expect("instance lock");
        match &mut u.closing {
            // These don't wait for what it's doing, so they go over the others.
            Some(c) if why.at_once() => c.0 = why,
            Some(_) => return,
            None => u.closing = Some((why, Instant::now())),
        }
        self.wake.notify_one();
    }

    /// Since when it has had nothing to do; none while it's in use or stopping.
    pub fn idle_since(&self) -> Option<Instant> {
        let u = self.usage.lock().expect("instance lock");
        (u.in_use == 0 && u.closing.is_none()).then_some(u.idle_since)
    }

    pub fn status(&self) -> InstanceStatus {
        let used = self.meter.last();
        let u = self.usage.lock().expect("instance lock");
        InstanceStatus {
            deployment: self.deployment.clone(),
            state: if u.closing.is_some() {
                "stopping"
            } else {
                "running"
            },
            since: self.since,
            in_use: u.in_use,
            memory_mb: self.memory_mb,
            memory_used_mb: used.map(|u| u.memory.div_ceil(1024 * 1024)),
            cpu_ms: used.map(|u| u.cpu_us / 1000),
        }
    }

    fn next(&self, idle: Duration) -> Next {
        let mut u = self.usage.lock().expect("instance lock");
        if let Some((why, since)) = u.closing {
            let left = DRAIN_WITHIN.saturating_sub(since.elapsed());
            if u.in_use == 0 || why.at_once() || left.is_zero() {
                return Next::Stop(why);
            }
            return Next::Look(left);
        }
        if u.in_use > 0 {
            // Woken when it's done.
            return Next::Look(Duration::MAX);
        }
        let left = idle.saturating_sub(u.idle_since.elapsed());
        if left.is_zero() {
            u.closing = Some((Why::Idle, Instant::now()));
            return Next::Stop(Why::Idle);
        }
        Next::Look(left)
    }
}

/// An instance of a project, for the console and the CLI.
#[derive(Debug, Clone, Serialize)]
pub struct InstanceStatus {
    pub deployment: String,
    /// `starting`, `running` or `stopping`.
    pub state: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Events and requests it's working on.
    pub in_use: usize,
    /// What it may have.
    pub memory_mb: u32,
    /// What it had at the last look, some seconds ago, its sandbox included; none before the
    /// first.
    pub memory_used_mb: Option<u64>,
    /// Processor time since it started, by then.
    pub cpu_ms: Option<u64>,
}

/// What an instance has while it runs. Dropping it takes its folder and sockets away.
pub(crate) struct Own {
    pub dir: Dir,
    /// The bindings and the database.
    pub _open: (OpenBindings, Option<Forward>),
}

/// An instance's folder.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    /// Its folder of sockets.
    pub fn sockets(&self) -> PathBuf {
        self.0.join("sock")
    }

    pub fn make(at: PathBuf) -> std::io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        // For floord alone: it has the instance's variables.
        std::fs::DirBuilder::new().mode(0o700).create(&at)?;
        let me = Self(at);
        let sockets = me.sockets();
        std::fs::create_dir(&sockets)?;
        // The instance, another user on a server, makes its socket here; it can't take away
        // Floor's (the sticky bit).
        std::fs::set_permissions(&sockets, std::fs::Permissions::from_mode(0o1777))?;
        Ok(me)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt as _;
        // The variables first: what an instance left in its folder may be in the way of the rest.
        let _ = std::fs::remove_file(self.0.join(crate::runner::CONFIG));
        let _ = std::fs::set_permissions(self.sockets(), std::fs::Permissions::from_mode(0o700));
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!(folder = %self.0.display(), error = %e, "removing an instance's folder failed");
        }
    }
}

/// Only the sockets Floor knows of may be in the folder: it's on the server's side, and a function
/// could fill its memory with files there.
fn only_sockets(folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::FileTypeExt as _;

    let known = [LISTEN, BINDINGS, crate::sockets::POSTGRES];
    let entries = std::fs::read_dir(folder).map_err(|e| format!("its folder of sockets: {e}"))?;
    for e in entries.flatten() {
        // (Not what a link points to.)
        let socket = e.file_type().is_ok_and(|t| t.is_socket());
        if !socket || !known.iter().any(|k| e.file_name() == *k) {
            return Err(format!(
                "it wrote {:?} in {}, which is for Floor's sockets: use /tmp",
                e.file_name().to_string_lossy(),
                crate::sandbox::SOCKETS
            ));
        }
    }
    Ok(())
}

/// `GET /_floor/health` on its socket: whether it answers 200.
async fn healthy(socket: &Path) -> Result<(), String> {
    let mut s = floor_core::uds::connect(socket)
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                "it doesn't listen on FLOOR_LISTEN".to_owned()
            }
            _ => format!("its socket: {e}"),
        })?;
    let ask = b"GET /_floor/health HTTP/1.1\r\nhost: floor\r\nconnection: close\r\n\r\n";
    s.write_all(ask).await.map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    let mut b = [0; 256];
    while !head.contains(&b'\n') && head.len() < 1024 {
        match s.read(&mut b).await {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&b[..n]),
            Err(e) => return Err(e.to_string()),
        }
    }
    let line = String::from_utf8_lossy(&head);
    let line = line.lines().next().unwrap_or_default().trim();
    if line.split(' ').nth(1) == Some("200") {
        Ok(())
    } else {
        Err(format!("GET /_floor/health answered {line:?}"))
    }
}

/// Waits until it serves.
pub(crate) async fn ready(child: &mut Child, dir: &Dir, times: &Times) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = dir.sockets();
    let socket = folder.join(LISTEN);
    let mut why = "it doesn't listen on FLOOR_LISTEN".to_owned();
    let serves = async {
        let mut wait = Duration::from_millis(4);
        while let Err(e) = healthy(&socket).await {
            why = e;
            tokio::time::sleep(wait).await;
            wait = (wait * 3 / 2).min(LOOK_EVERY);
        }
    };
    let watched = async {
        tokio::pin!(serves);
        loop {
            only_sockets(&folder)?;
            tokio::select! {
                ended = child.wait() => {
                    // What it printed last is still on its way.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    return Err(format!("it {} before it was ready", ended.why));
                }
                () = &mut serves => return Ok(()),
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    };
    let ready = tokio::time::timeout(times.ready_within, watched).await;
    match ready {
        Ok(r) => r?,
        Err(_) => {
            return Err(format!(
                "it wasn't ready within {:.0?}: {why}",
                times.ready_within
            ));
        }
    }
    // Its socket is there: nothing more is written here, by it or by us.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))
        .map_err(|e| format!("its folder of sockets: {e}"))?;
    only_sockets(&folder)
}

/// Comes back when the instance hasn't answered for too long.
async fn stuck(socket: &Path, times: &Times) {
    let mut answered = Instant::now();
    loop {
        tokio::time::sleep(times.check_every).await;
        let ok = tokio::time::timeout(CHECK_WITHIN.min(times.stuck_after), healthy(socket)).await;
        if matches!(ok, Ok(Ok(()))) {
            answered = Instant::now();
        } else if answered.elapsed() >= times.stuck_after {
            return;
        }
    }
}

/// Watches over a running instance until it's gone. `idle` is how long its version's instances
/// stay with nothing to do; none when it isn't live any more. `closed` runs when nobody can get
/// it any more, before it's stopped.
pub(crate) async fn supervise(
    r: &Running,
    mut child: Child,
    own: Own,
    times: &Times,
    log: &Log,
    idle: impl Fn() -> Option<Duration>,
    closed: impl FnOnce(Why),
) -> Why {
    let socket = own.dir.sockets().join(LISTEN);
    let mut stuck = std::pin::pin!(stuck(&socket, times));
    let since = Instant::now();
    r.meter.read(child.used());
    let why = loop {
        if r.meter.age() >= times.check_every {
            r.meter.read(child.used());
        }
        if child.knows_addresses() && since.elapsed() >= times.fresh_addresses {
            r.close(Why::Refreshed);
        }
        let look = match r.next(idle().unwrap_or(times.not_live_idle)) {
            Next::Stop(why) => break why,
            // Its version may stop being the live one meanwhile.
            Next::Look(d) => d.min(times.check_every),
        };
        tokio::select! {
            ended = child.wait() => {
                if let Some(us) = ended.cpu_us {
                    r.meter.end(us);
                }
                r.close(Why::Ended);
                log.floor(&format!("The instance {}", ended.why));
                tracing::warn!(project = %r.project, deployment = %r.deployment, why = %ended.why,
                    "a function's instance ended by itself");
                closed(Why::Ended);
                return Why::Ended;
            }
            () = &mut stuck => {
                r.close(Why::Stuck);
                break Why::Stuck;
            }
            () = r.wake.notified() => {}
            () = tokio::time::sleep(look) => {}
        }
    };
    closed(why);
    r.meter.read(child.used());
    if why == Why::Stuck {
        log.floor(&format!(
            "The instance didn't answer for {:.0?}: replaced",
            times.stuck_after
        ));
        tracing::warn!(project = %r.project, deployment = %r.deployment, "a function's instance is stuck: replaced");
        child.kill().await;
        return why;
    }
    // Its project is gone, and nobody waits for what it was doing.
    if why == Why::Deleted {
        child.kill().await;
        return why;
    }
    child.terminate().await;
    let gone = async {
        loop {
            tokio::select! {
                ended = child.wait() => return ended,
                () = tokio::time::sleep(READ_EVERY) => r.meter.read(child.used()),
            }
        }
    };
    if tokio::time::timeout(times.stop_within, gone).await.is_err() {
        log.floor(&format!(
            "The instance didn't stop within {:.0?}: ended",
            times.stop_within
        ));
        child.kill().await;
    }
    drop(own);
    why
}
