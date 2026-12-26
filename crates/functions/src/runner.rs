//! How an instance's process runs here.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::process::Command;

use crate::Config;
use crate::logs::Log;
use crate::outbound::{self, Outbound};
use crate::sandbox::{self, Parts};
use crate::usage::{self, Used};

/// The systemd unit an instance runs as on a Floor server (deploy/server/systemd).
const TEMPLATE: &str = "/etc/systemd/system/floor-fn@.service";
/// What gVisor itself needs, on top of the function's own memory.
const SANDBOX_MB: u32 = 96;
/// The bundle's config, by the name `runsc` looks for. It has the function's variables.
pub(crate) const CONFIG: &str = "config.json";
/// The longest line kept of what a function prints.
const MAX_LINE: usize = 8 * 1024;

#[derive(Debug, Clone)]
pub struct Gvisor {
    pub runsc: PathBuf,
    /// The network's helper, when it isn't the one on the `PATH`.
    pub passt: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum Runner {
    /// `floor-fn@<instance>.service`, on a Floor server: a gVisor sandbox run by a throwaway user
    /// of its own, with systemd's caps on memory, CPU and where it may connect.
    Systemd,
    /// A gVisor sandbox run by floord itself. For containers and CI, which have no systemd: there
    /// are no caps, and somebody who broke out of gVisor would be floord's user.
    Gvisor(Gvisor),
    /// A plain process, for development. It can do whatever floord can.
    Process,
}

impl Runner {
    /// The way for this machine. `asked` is `[functions] runner`: `gvisor` and `process` are
    /// only ever used when asked for.
    pub fn detect(asked: Option<&str>, gvisor: Gvisor) -> Result<Self, String> {
        match asked.unwrap_or("auto") {
            "auto" | "systemd" => {
                if Path::new("/run/systemd/system").exists() && Path::new(TEMPLATE).exists() {
                    Ok(Runner::Systemd)
                } else if cfg!(target_os = "linux") {
                    Err(
                        "functions need systemd and floor-fn@.service (install.sh sets both up), \
                         or [functions] runner = \"gvisor\" in a container"
                            .into(),
                    )
                } else {
                    Ok(Runner::Process)
                }
            }
            "gvisor" => Ok(Runner::Gvisor(gvisor)),
            "process" => Ok(Runner::Process),
            other => Err(format!(
                "[functions] runner = {other:?}: systemd, gvisor or process"
            )),
        }
    }

    /// Whether instances have only their folder of sockets, and not the server's network.
    pub(crate) fn is_sandbox(&self) -> bool {
        !matches!(self, Runner::Process)
    }
}

/// What to run.
pub(crate) struct Launch<'a> {
    /// Its number: its folder's, its unit's and its sandbox's.
    pub number: u32,
    /// The instance's folder; its sockets are in `sock`.
    pub dir: &'a Path,
    pub app: &'a Path,
    pub bun: bool,
    pub entry: &'a str,
    pub env: Vec<(String, String)>,
    pub memory_mb: u32,
    pub cpu: f64,
    /// The hosts it may reach; everything on the internet when it doesn't say.
    pub outbound: Option<Vec<String>>,
}

/// An instance's process.
pub(crate) struct Child {
    id: String,
    /// The process, `runsc`, or the `systemctl` that waits for the unit.
    process: tokio::process::Child,
    kind: Kind,
    /// It was told what addresses its outbound hosts have.
    knows_addresses: bool,
}

enum Kind {
    Process,
    Gvisor {
        runsc: PathBuf,
        state: PathBuf,
    },
    Unit {
        /// Takes the connections of what the unit prints.
        output: tokio::task::AbortHandle,
    },
}

impl Drop for Kind {
    fn drop(&mut self) {
        if let Kind::Unit { output } = self {
            output.abort();
        }
    }
}

/// How an instance ended by itself.
pub(crate) struct Ended {
    pub why: String,
    /// All the processor time it had, where that's known.
    pub cpu_us: Option<u64>,
}

fn clean(program: &Path) -> Command {
    let mut c = Command::new(program);
    // Nothing of floord's own environment, which has its secrets.
    c.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .stdin(Stdio::null())
        .kill_on_drop(true);
    c
}

/// Files with secrets in them: for floord alone.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(text.as_bytes())
}

fn unit(id: &str) -> String {
    format!("floor-fn@{id}.service")
}

async fn systemctl(args: &[&str]) -> io::Result<String> {
    let out = Command::new("systemctl")
        .arg("--no-ask-password")
        .args(args)
        .output()
        .await?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(io::Error::other(format!(
        "systemctl {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    )))
}

impl Child {
    pub async fn start(config: &Config, l: Launch<'_>, log: &Arc<Log>) -> io::Result<Self> {
        let (number, id) = (l.number, l.number.to_string());
        let bun = l.bun.then_some(config.bun.as_path());
        match &config.runner {
            Runner::Process => {
                let mut c = if l.bun {
                    let mut c = clean(&config.bun);
                    c.arg(l.app.join(l.entry));
                    c
                } else {
                    clean(&l.app.join(l.entry))
                };
                c.current_dir(l.app).envs(l.env);
                Ok(Self {
                    id,
                    process: logged(c, number, log)?,
                    kind: Kind::Process,
                    knows_addresses: false,
                })
            }
            Runner::Gvisor(g) => {
                let state = config.state();
                let parts = Parts {
                    root: &config.root(),
                    app: l.app,
                    sockets: &l.dir.join("sock"),
                    bun,
                };
                let spec =
                    sandbox::config(&parts, &sandbox::command(bun, l.entry), &l.env, l.memory_mb);
                write_private(&l.dir.join(CONFIG), &spec.to_string())?;
                let mut c = clean(&g.runsc);
                c.args(sandbox::base_flags(&state))
                    .args(sandbox::run_flags(g.passt.as_ref()))
                    .arg("run")
                    .arg("--bundle")
                    .arg(l.dir)
                    .arg(&id);
                if l.outbound.is_some() {
                    log.floor("Outbound isn't limited here: only systemd keeps it");
                }
                Ok(Self {
                    id,
                    process: logged(c, number, log)?,
                    kind: Kind::Gvisor {
                        runsc: g.runsc.clone(),
                        state,
                    },
                    knows_addresses: false,
                })
            }
            Runner::Systemd => {
                // The unit mounts the instance's parts at these places; it's also what gives
                // them to the instance's user, who can't read floord's folders.
                let at = Path::new("/run/fn");
                let parts = Parts {
                    root: &at.join("root"),
                    app: &at.join("app"),
                    sockets: &at.join("sock"),
                    bun,
                };
                let spec =
                    sandbox::config(&parts, &sandbox::command(bun, l.entry), &l.env, l.memory_mb);
                write_private(&l.dir.join(CONFIG), &spec.to_string())?;
                std::os::unix::fs::symlink(l.app, l.dir.join("app"))?;
                let root = l.dir.join("root");
                let outbound = match &l.outbound {
                    Some(hosts) => {
                        let o = Outbound::resolve(hosts).await;
                        o.tell(hosts, log);
                        // It knows its hosts by the addresses it may reach, and no others: a name
                        // server could say another one the next time, and be told secrets.
                        sandbox::make_root(&root, &[], &o.names)?;
                        Some(o)
                    }
                    None => {
                        std::os::unix::fs::symlink(config.root(), root)?;
                        None
                    }
                };
                // The unit's output goes here (StandardOutput=file:, which connects to a socket),
                // each of its commands' on its own connection.
                let output = tokio::net::UnixListener::bind(l.dir.join("output"))?;
                let to = log.clone();
                let output = tokio::spawn(async move {
                    while let Ok((s, _)) = output.accept().await {
                        tokio::spawn(read_lines(s, number, to.clone()));
                    }
                })
                .abort_handle();
                let kind = Kind::Unit { output };
                let unit = unit(&id);
                // Units are used again, by other projects' instances: everything is set each
                // time, and lists are emptied first.
                let mut set = vec![
                    format!("MemoryMax={}M", l.memory_mb + SANDBOX_MB),
                    format!("CPUQuota={}%", (l.cpu * 100.0).round().max(1.0)),
                    "IPAddressAllow=".into(),
                    "IPAddressDeny=".into(),
                ];
                let mut allow = Vec::new();
                match &outbound {
                    Some(o) => {
                        set.push("IPAddressDeny=any".into());
                        allow.extend_from_slice(&o.allow);
                    }
                    None => {
                        set.push(format!("IPAddressDeny={}", outbound::PRIVATE.join(" ")));
                        // The name servers may be on the server's own network.
                        let dns = sandbox::servers_name_servers();
                        allow.extend(dns.iter().map(ToString::to_string));
                    }
                }
                set.push(format!("IPAddressAllow={}", allow.join(" ")));
                let mut args = vec!["set-property", "--runtime", &unit];
                args.extend(set.iter().map(String::as_str));
                systemctl(&args).await?;
                let mut c = Command::new("systemctl");
                c.args(["--no-ask-password", "start", "--wait", &unit])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                Ok(Self {
                    id,
                    process: c.spawn()?,
                    kind,
                    knows_addresses: outbound.is_some_and(|o| !o.names.is_empty()),
                })
            }
        }
    }

    pub fn knows_addresses(&self) -> bool {
        self.knows_addresses
    }

    /// Waits for it to end; safe to give up on and call again.
    pub async fn wait(&mut self) -> Ended {
        let status = self.process.wait().await;
        let why = match (&self.kind, status) {
            (_, Err(e)) => format!("waiting for it failed: {e}"),
            (Kind::Unit { .. }, Ok(_)) => return unit_result(&unit(&self.id)).await,
            (_, Ok(s)) => match (s.code(), std::os::unix::process::ExitStatusExt::signal(&s)) {
                (Some(code), _) => format!("exited with code {code}"),
                (None, Some(n)) => format!("killed by signal {n}"),
                (None, None) => "ended".into(),
            },
        };
        Ended { why, cpu_us: None }
    }

    /// What it has used up to now; nothing once it ended.
    pub fn used(&self) -> Option<Used> {
        match &self.kind {
            Kind::Unit { .. } => usage::of_unit(&unit(&self.id)),
            Kind::Process | Kind::Gvisor { .. } => usage::of_tree(self.process.id()?),
        }
    }

    /// Asks it to finish what it's doing and exit.
    pub async fn terminate(&self) {
        let r = match &self.kind {
            Kind::Process => match self.process.id().and_then(|p| i32::try_from(p).ok()) {
                Some(pid) => rustix::process::Pid::from_raw(pid)
                    .map_or(Ok(()), |p| {
                        rustix::process::kill_process(p, rustix::process::Signal::TERM)
                    })
                    .map_err(io::Error::from),
                None => Ok(()),
            },
            Kind::Gvisor { runsc, state } => signal(runsc, state, &self.id, "TERM").await,
            // Its ExecStop asks, and waits; `systemctl` needn't.
            Kind::Unit { .. } => systemctl(&["stop", "--no-block", &unit(&self.id)])
                .await
                .map(drop),
        };
        if let Err(e) = r {
            tracing::debug!(instance = %self.id, error = %e, "asking an instance to stop");
        }
    }

    pub async fn kill(&mut self) {
        match &self.kind {
            Kind::Process => {}
            Kind::Gvisor { runsc, state } => {
                let _ = signal(runsc, state, &self.id, "KILL").await;
            }
            Kind::Unit { .. } => {
                let _ = systemctl(&["kill", "--signal=KILL", &unit(&self.id)]).await;
            }
        }
        let _ = self.process.kill().await;
        if let Kind::Gvisor { runsc, state } = &self.kind {
            forget(runsc, state, &self.id).await;
        }
    }
}

/// Takes away what runsc knows of a sandbox whose `runsc run` was killed, and what's left of it.
/// One that ends by itself does it; else the next sandbox with its number can't start.
async fn forget(runsc: &Path, state: &Path, id: &str) {
    let out = clean(runsc)
        .args(sandbox::base_flags(state))
        .args(["delete", "--force", id])
        .output()
        .await;
    match out {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            let error = String::from_utf8_lossy(&o.stderr);
            tracing::warn!(
                instance = id,
                error = error.trim(),
                "removing a killed sandbox"
            );
        }
        Err(e) => tracing::warn!(instance = id, error = %e, "removing a killed sandbox"),
    }
}

async fn signal(runsc: &Path, state: &Path, id: &str, name: &str) -> io::Result<()> {
    let out = clean(runsc)
        .args(sandbox::base_flags(state))
        .args(["kill", id, name])
        .output()
        .await?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ))
    }
}

/// Why a unit ended, in words, and what it used.
async fn unit_result(unit: &str) -> Ended {
    let properties = "--property=Result,ExecMainStatus,CPUUsageNSec";
    let shown = systemctl(&["show", unit, properties])
        .await
        .unwrap_or_default();
    let of = |k: &str| {
        shown
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .unwrap_or_default()
            .to_owned()
    };
    let result = of("Result");
    if result != "success" {
        // A failed unit stays until it's looked at, which was now.
        let _ = systemctl(&["reset-failed", unit]).await;
    }
    let why = match result.as_str() {
        "oom-kill" => "used more memory than it may".into(),
        "timeout" => "didn't stop when asked".into(),
        // The sandbox was killed (128 + SIGKILL) and systemd didn't see why: with cgroup v1.
        _ if of("ExecMainStatus") == "137" => {
            "was killed, most likely because it used more memory than it may".into()
        }
        _ => format!("exited with code {}", of("ExecMainStatus")),
    };
    // systemd forgets a unit that ended well at once, and then has no number for it: "[not set]",
    // or the highest there is.
    let cpu_ns: Option<u64> = of("CPUUsageNSec").parse().ok().filter(|n| *n != u64::MAX);
    Ended {
        why,
        cpu_us: cpu_ns.map(|n| n / 1000),
    }
}

/// Units an earlier floord left running, which nothing here knows.
pub(crate) async fn stop_left_units() {
    let args = [
        "list-units",
        "floor-fn@*",
        "--all",
        "--plain",
        "--no-legend",
    ];
    let listed = systemctl(&args).await.unwrap_or_default();
    let units: Vec<&str> = listed
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    if units.is_empty() {
        return;
    }
    let mut args = vec!["stop"];
    args.extend(&units);
    if let Err(e) = systemctl(&args).await {
        tracing::warn!(error = %e, "stopping functions left from before failed");
    }
}

/// Starts `c` with what it prints going to `log`.
fn logged(mut c: Command, number: u32, log: &Arc<Log>) -> io::Result<tokio::process::Child> {
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let Some(out) = child.stdout.take() {
        tokio::spawn(read_lines(out, number, log.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(read_lines(err, number, log.clone()));
    }
    Ok(child)
}

/// Reads what instance `number` prints.
async fn read_lines(from: impl AsyncRead + Unpin, number: u32, log: Arc<Log>) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        // A line without an end mustn't grow without one: what's past the limit is let go.
        let (used, ended) = match from.fill_buf().await {
            Ok([]) | Err(_) => break,
            Ok(b) => {
                let end = b.iter().position(|c| *c == b'\n');
                let part = &b[..end.unwrap_or(b.len())];
                let room = MAX_LINE.saturating_sub(line.len());
                line.extend_from_slice(&part[..part.len().min(room)]);
                (end.map_or(b.len(), |e| e + 1), end.is_some())
            }
        };
        from.consume(used);
        if ended {
            log.printed(number, &String::from_utf8_lossy(&line));
            line.clear();
        }
    }
    if !line.is_empty() {
        log.printed(number, &String::from_utf8_lossy(&line));
    }
}

/// Kept short in tests.
#[derive(Debug, Clone)]
pub struct Times {
    /// How long an instance has to answer its health path.
    pub ready_within: Duration,
    /// How long a stopping one has to finish what it's doing.
    pub stop_within: Duration,
    /// How often one that's in use is asked whether it still answers.
    pub check_every: Duration,
    /// One that hasn't answered for this long is replaced.
    pub stuck_after: Duration,
    /// How long one of a version that isn't live stays up with nothing to do.
    pub not_live_idle: Duration,
    /// How long one must have had nothing to do before it's stopped to make room for another
    /// project's: less, and two projects would keep stopping each other's.
    pub make_room_after: Duration,
    /// How long one with an `outbound` list stays: it keeps the addresses its hosts had when it
    /// started, and those change.
    pub fresh_addresses: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            ready_within: Duration::from_secs(10),
            stop_within: Duration::from_secs(12),
            check_every: Duration::from_secs(10),
            stuck_after: Duration::from_secs(60),
            not_live_idle: Duration::from_secs(5),
            make_room_after: Duration::from_secs(5),
            fresh_addresses: Duration::from_secs(3600),
        }
    }
}
