//! Apps: a project's backend, shipped in a `.floor` release as plain files (a binary, or a bundle
//! with its runtime) and run by floord with no container engine.
//!
//! On a Floor server each deployment runs as an instance of one fixed systemd template,
//! `floor-app@<deployment>.service` (installed by install.sh). The template holds the sandbox:
//! - a throwaway user of its own (`DynamicUser`, `User=app-<deployment>`), so apps can't read each
//!   other's variables and files or stop each other;
//! - the system read-only, a private `/tmp`, no devices and no new privileges;
//! - memory and CPU caps.
//!
//! The app's files are mounted read-only at `/app`; floord writes its variables, `PORT` among
//! them, to a file only systemd reads. floord may start and stop those instances and nothing
//! else (a polkit rule). On a laptop without systemd, apps run as plain child processes instead.
//!
//! A new deployment starts next to the old one, waits until it answers its health path,
//! switches the route to it, then stops the old one, so a deploy never drops requests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use floor_core::{Error, Result};
use futures_util::StreamExt as _;
use serde_json::Value;
use tokio::process::Command;
use uuid::Uuid;

use crate::deployments::event;
use crate::ports::{self, Wrong};
use crate::{DeploysState, variables};

/// How long an app has to answer its health check.
const READY_WITHIN: Duration = Duration::from_secs(90);

/// Releases kept per app on disk, newest first: what a rollback can go back to.
const KEEP: i64 = 3;

/// The template of apps' units, and the line that gives each a user of its own.
const TEMPLATE: &str = "/etc/systemd/system/floor-app@.service";
const OWN_USER: &str = "User=app-%i";

/// How apps run here.
pub enum Runner {
    /// `floor-app@<id>.service` instances (a Floor server).
    Systemd,
    /// Child processes of floord, unsandboxed (development without systemd).
    Process(Arc<tokio::sync::Mutex<HashMap<String, tokio::process::Child>>>),
}

impl Runner {
    /// Systemd where there is one; on Linux it must have the template, or apps stay off
    /// (they never run unsandboxed on a server). `unsandboxed` (development and CI only, by
    /// `[deploys] unsandboxed_apps`) runs them as child processes anyway.
    pub fn detect(unsandboxed: bool) -> std::result::Result<Self, String> {
        if unsandboxed {
            return Ok(Runner::Process(Arc::default()));
        }
        if Path::new("/run/systemd/system").exists() {
            let template = std::fs::read_to_string(TEMPLATE)
                .map_err(|_| "systemd has no floor-app@.service (install.sh installs it)")?;
            if !template.lines().any(|l| l.trim() == OWN_USER) {
                tracing::error!(
                    "apps run as one system user and can read each other's secrets: \
                     {TEMPLATE} is from an older Floor; run install.sh again"
                );
            }
            Ok(Runner::Systemd)
        } else if cfg!(target_os = "linux") {
            Err("apps need systemd on Linux".into())
        } else {
            Ok(Runner::Process(Arc::default()))
        }
    }
}

pub struct Started {
    /// `floor-app@<deployment>.service`, or the process's key in development.
    pub unit: String,
    pub port: u16,
    /// Where the gateway reaches it.
    pub upstream: String,
}

impl DeploysState {
    pub fn has_apps(&self) -> bool {
        self.runner.is_some()
    }

    fn runner(&self) -> Result<&Runner> {
        self.runner
            .as_deref()
            .ok_or_else(|| Error::conflict("apps are off on this Floor (see floord's log)"))
    }
}

pub fn unit_name(id: Uuid) -> String {
    format!("floor-app@{}.service", floor_core::unit_instance(id))
}

/// What an app's unit was called when all of them ran as one user, before December 2026.
fn old_unit_name(id: Uuid) -> String {
    format!("floor-app@{}.service", id.simple())
}

pub(crate) fn dir(s: &DeploysState, id: Uuid) -> PathBuf {
    s.config.apps_dir.join(floor_core::unit_instance(id))
}

fn env_file(s: &DeploysState, id: Uuid) -> PathBuf {
    let name = format!("{}.env", floor_core::unit_instance(id));
    s.config.apps_dir.join(name)
}

fn log_file(s: &DeploysState, id: Uuid) -> PathBuf {
    let name = format!("{}.log", floor_core::unit_instance(id));
    s.config.apps_dir.join(name)
}

/// Where the gateway reaches the app on `port`.
pub(crate) fn upstream(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

async fn systemctl(args: &[&str]) -> Result<String> {
    let out = Command::new("systemctl")
        .arg("--no-ask-password")
        .args(args)
        .output()
        .await
        .map_err(|e| Error::Internal(anyhow::anyhow!("running systemctl: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(Error::invalid(format!(
            "systemctl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// An app's folder, unpacked, at most: a small archive mustn't fill the server's disk.
const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 200_000;

/// Unpack an app's part (a `.tar.gz` of its folder) for deployment `id`, readable and runnable
/// by the app's own user.
pub async fn install(s: &DeploysState, id: Uuid, part: &Path) -> Result<()> {
    let to = dir(s, id);
    let part = part.to_path_buf();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        if to.exists() {
            std::fs::remove_dir_all(&to)?;
        }
        std::fs::create_dir_all(&to)?;
        let r = unpack(std::fs::File::open(&part)?, &to).and_then(|()| Ok(readable(&to)?));
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&to);
        }
        r
    })
    .await
    .map_err(|e| Error::Internal(e.into()))?
    .map_err(|e| Error::invalid(format!("unpacking the app failed: {e:#}")))
}

/// `path` in a release's folder, if it's there and there's no link on the way. A link is fine
/// in the sandbox, where it leads nowhere else; floord would follow it to a file of its own.
pub(crate) fn inside(dir: &Path, path: &str) -> std::io::Result<PathBuf> {
    let mut at = dir.to_path_buf();
    for part in path.split('/') {
        at.push(part);
        if std::fs::symlink_metadata(&at)?.is_symlink() {
            return Err(std::io::Error::other("it's a link"));
        }
    }
    Ok(at)
}

/// A file of a release, of at most `most` bytes.
pub(crate) fn read(dir: &Path, path: &str, most: u64) -> std::io::Result<Vec<u8>> {
    let file = inside(dir, path)?;
    if std::fs::metadata(&file)?.len() > most {
        return Err(std::io::Error::other(format!("it's over {most} bytes")));
    }
    std::fs::read(file)
}

/// Unpack a `.tar.gz` into the folder `to`. Links in it are kept, wherever they point: the app
/// follows them inside its sandbox, and floord never writes through one.
fn unpack(gz: impl std::io::Read, to: &Path) -> anyhow::Result<()> {
    let (mut files, mut bytes) = (0usize, 0u64);
    floor::bundle::entries(flate2::read::GzDecoder::new(gz), |entry| {
        files += 1;
        bytes = bytes.saturating_add(entry.size());
        if files > MAX_FILES || bytes > MAX_UNPACKED {
            anyhow::bail!("an app is at most {MAX_FILES} files and 4 GB unpacked");
        }
        if entry.header().entry_type().is_dir() {
            return folder(to, &entry.path()?);
        }
        // Refuses paths that leave the folder (`..`, absolute ones, through a link).
        entry.unpack_in(to)?;
        Ok(())
    })
}

/// Make the folder `path` inside `to`, one level at a time, through no link. Not with the
/// permissions the archive gives it: one without `w` would keep its own files out.
fn folder(to: &Path, path: &Path) -> anyhow::Result<()> {
    let mut at = to.to_path_buf();
    for part in path.components() {
        match part {
            std::path::Component::Normal(name) => at.push(name),
            std::path::Component::CurDir => continue,
            _ => anyhow::bail!("it has a path outside the app"),
        }
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => anyhow::bail!("{} is a folder and something else", path.display()),
            Err(_) => std::fs::create_dir(&at)?,
        }
    }
    Ok(())
}

/// Write a start script into an app's folder, in place of whatever the release put there: a
/// link of that name would have floord write to where it points, which can be another
/// project's app.
fn write_script(dir: &Path, name: &str, command: &str) -> std::io::Result<()> {
    let script = dir.join(name);
    match std::fs::symlink_metadata(&script) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(&script)?,
        Ok(_) => std::fs::remove_file(&script)?,
        Err(_) => {}
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&script)?;
    std::io::Write::write_all(&mut file, format!("#!/bin/sh\nexec {command}\n").as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(unix)]
fn readable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    // Everything 0755: a release packed on Windows carries no executable bits, and the folder
    // is mounted read-only anyway.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    if meta.is_dir() {
        for e in std::fs::read_dir(path)? {
            readable(&e?.path())?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn readable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// One line of a systemd `EnvironmentFile`, the value quoted.
fn env_line(name: &str, value: &str) -> String {
    let mut v = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            v.push('\\');
        }
        v.push(c);
    }
    format!("{name}=\"{v}\"\n")
}

/// The variables in an environment file of [`env_line`]s; a value may have lines of its own.
fn env_pairs(file: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = file;
    while let Some((name, quoted)) = rest.split_once("=\"") {
        let mut value = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => value.extend(chars.next()),
                c => value.push(c),
            }
        }
        out.push((name.trim_start().to_owned(), value));
        rest = chars.as_str();
    }
    out
}

/// What an app run as a child process keeps of floord's environment: enough to find programs and
/// a temporary folder. The rest is Floor's own (its master key, its database), and an app that
/// got its settings from there would work here and fail on a server.
const INHERITED: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "TMPDIR",
    "SystemRoot",
    "SystemDrive",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
];

/// Deployment `id`'s own command, as a child process in its folder with its variables (in
/// development): `script` there, or on Windows `line`, which has no `sh`.
fn child(s: &DeploysState, id: Uuid, line: &str, script: &str) -> Command {
    let mut cmd;
    if cfg!(windows) {
        cmd = Command::new("cmd");
        cmd.args(["/C", line]);
    } else {
        cmd = Command::new("sh");
        cmd.arg(script);
    }
    let env = std::fs::read_to_string(env_file(s, id)).unwrap_or_default();
    cmd.env_clear()
        .envs(
            INHERITED
                .iter()
                .filter_map(|k| Some((k, std::env::var_os(k)?))),
        )
        .envs(env_pairs(&env))
        .current_dir(dir(s, id))
        .kill_on_drop(true);
    cmd
}

fn check_health(health: &str) -> Result<()> {
    // A path, nothing else: `@169.254.169.254/…` would turn the health check into a request
    // to any address.
    if !health.starts_with('/')
        || health.len() > 200
        || health
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '@' | '\\' | '#'))
    {
        return Err(Error::invalid(
            "health_path is a path on the app, such as /healthz",
        ));
    }
    Ok(())
}

/// Start deployment `id`'s app and wait until it answers.
pub async fn start(
    s: &DeploysState,
    id: Uuid,
    project: &str,
    project_id: Uuid,
    environment: &str,
    settings: &Value,
) -> Result<Started> {
    s.runner()?;
    let unit = unit_name(id);
    let port = s.ports.reserve(&unit)?;
    let started = start_on(s, id, port, project, project_id, environment, settings).await;
    if started.is_err() {
        stop(s, &unit).await;
    }
    started
}

async fn start_on(
    s: &DeploysState,
    id: Uuid,
    port: u16,
    project: &str,
    project_id: Uuid,
    environment: &str,
    settings: &Value,
) -> Result<Started> {
    let run = settings["run"]
        .as_str()
        .filter(|r| !r.trim().is_empty())
        .ok_or_else(|| Error::invalid("the app has no run command (floor.toml's `run`)"))?
        .to_owned();
    let health = settings["health_path"].as_str().unwrap_or("/").to_owned();
    check_health(&health)?;
    if !dir(s, id).is_dir() {
        return Err(Error::conflict(
            "this release's app files aren't kept any more: deploy it again",
        ));
    }

    let mut env = variables::resolve(s, project_id, environment).await?;
    // `production`, or an environment's name (`staging`): that environment is a project of
    // its own, whose deploys are all its "production".
    let named: Option<String> =
        sqlx::query_scalar("SELECT environment FROM core.projects WHERE id = $1")
            .bind(project_id)
            .fetch_optional(&s.db)
            .await?;
    let env_name = named.unwrap_or_else(|| environment.to_owned());
    env.push(("PORT".into(), port.to_string()));
    env.push(("FLOOR_URL".into(), s.identity.issuer.clone()));
    env.push(("FLOOR_PROJECT".into(), project.to_owned()));
    env.push(("FLOOR_ENVIRONMENT".into(), env_name));
    env.push(("FLOOR_DEPLOYMENT".into(), id.to_string()));
    // A Floor backend (the `floor` crate) connects to the engine for its triggers and calls,
    // reaches its project's database, and applies its migrations before it serves: one that
    // fails exits, the health check never passes, and the old version keeps serving.
    if let Some(link) = &s.link {
        let token = (link.issue)(project, project_id, &id.to_string()).map_err(Error::Internal)?;
        env.push(("FLOOR_LINK".into(), link.address.clone()));
        env.push(("FLOOR_LINK_TOKEN".into(), token));
    }
    if !env.iter().any(|(k, _)| k == "DATABASE_URL") {
        match floor_data::databases::reveal(&s.data, project).await {
            Ok(c) => env.push(("DATABASE_URL".into(), c.url)),
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    // The project's Valkey user, when it has one: counters, locks and pub/sub straight from the
    // app (the firewall already lets apps reach Valkey). `REDIS_URL` too, which most clients
    // read, unless the project set its own.
    if !env.iter().any(|(k, _)| k == "FLOOR_CACHE_URL") {
        match floor_data::caches::reveal(&s.data, project).await {
            Ok(c) => {
                if !env.iter().any(|(k, _)| k == "REDIS_URL") {
                    env.push(("REDIS_URL".into(), c.url.clone()));
                }
                env.push(("FLOOR_CACHE_URL".into(), c.url));
                env.push(("FLOOR_CACHE_PREFIX".into(), c.namespace));
            }
            Err(Error::NotFound(_)) => {}
            // Caches turned off on this server, or Valkey unreachable: the app starts without.
            Err(e) => tracing::debug!(project, error = %e, "no cache URL for the app"),
        }
    }
    let mut migrate = settings["migrate"]
        .as_str()
        .filter(|m| !m.trim().is_empty());
    if migrate.is_some()
        && matches!(s.runner()?, Runner::Systemd)
        && !Path::new("/etc/systemd/system/floor-migrate@.service").exists()
    {
        // A server install.sh hasn't updated yet: migrate as the app starts, as before.
        event(
            s,
            id,
            "info",
            "No floor-migrate@.service here: the backend migrates as it starts",
        )
        .await;
        migrate = None;
    }
    if migrate.is_none() {
        // A release from before the migration step: the backend migrates as it starts.
        env.push(("FLOOR_MIGRATE".into(), "1".into()));
    }
    write_env(s, id, &env, &run).await?;
    if let Some(m) = migrate {
        migrate_step(s, project, id, m).await?;
    }

    let unit = launch(s, id, port, settings).await?;
    event(s, id, "info", format!("Started {unit} on port {port}")).await;
    ready(s, id, &unit, port, &health).await?;
    Ok(Started {
        unit,
        port,
        upstream: upstream(port),
    })
}

/// The variables file (0600, read by systemd as root, never by the app's user) and the start
/// script in the app's folder.
async fn write_env(s: &DeploysState, id: Uuid, env: &[(String, String)], run: &str) -> Result<()> {
    let text: String = env.iter().map(|(k, v)| env_line(k, v)).collect();
    let file = env_file(s, id);
    let folder = dir(s, id);
    let run = run.to_owned();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::write(&file, text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
        }
        write_script(&folder, ".floor-run", &run)
    })
    .await
    .map_err(|e| Error::Internal(e.into()))?
    .map_err(|e| Error::Internal(e.into()))
}

/// How long a release's migration step may take.
const MIGRATE_WITHIN: Duration = Duration::from_secs(600);

pub fn migrate_unit_name(id: Uuid) -> String {
    format!("floor-migrate@{}.service", floor_core::unit_instance(id))
}

/// The release's migration step: `migrate` run once in its sandbox with its variables
/// (`floor-migrate@<deployment>.service`, a oneshot), before the release starts. Its output goes to
/// the deployment's log; if it fails, so does the deploy.
async fn migrate_step(s: &DeploysState, project: &str, id: Uuid, migrate: &str) -> Result<()> {
    write_script(&dir(s, id), ".floor-migrate", migrate).map_err(|e| Error::Internal(e.into()))?;
    event(s, id, "info", format!("Migrating: {migrate}")).await;
    let started = tokio::time::Instant::now();
    let (ok, output) = match s.runner()? {
        Runner::Systemd => {
            let unit = migrate_unit_name(id);
            let r = tokio::time::timeout(MIGRATE_WITHIN, systemctl(&["start", &unit])).await;
            let output = Command::new("journalctl")
                .args([
                    "--unit",
                    &unit,
                    "--lines=50",
                    "--output=cat",
                    "--no-pager",
                    "--quiet",
                ])
                .output()
                .await
                .map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_owned())
                .unwrap_or_default();
            let ok = matches!(r, Ok(Ok(_)));
            if !ok {
                let _ = systemctl(&["stop", &unit]).await;
                let _ = systemctl(&["reset-failed", &unit]).await;
            }
            (ok, output)
        }
        Runner::Process(_) => {
            let mut cmd = child(s, id, migrate, ".floor-migrate");
            match tokio::time::timeout(MIGRATE_WITHIN, cmd.output()).await {
                Ok(Ok(o)) => {
                    let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                    text.push_str(&String::from_utf8_lossy(&o.stderr));
                    (o.status.success(), text.trim_end().to_owned())
                }
                Ok(Err(e)) => (false, format!("starting it failed: {e}")),
                Err(_) => (false, String::new()),
            }
        }
    };
    if !output.is_empty() {
        event(s, id, if ok { "info" } else { "error" }, output).await;
    }
    if ok {
        event(
            s,
            id,
            "info",
            format!("Migrated in {:.1} s", started.elapsed().as_secs_f64()),
        )
        .await;
        Ok(())
    } else if started.elapsed() >= MIGRATE_WITHIN {
        Err(Error::invalid(format!(
            "migrating took longer than {} s",
            MIGRATE_WITHIN.as_secs()
        )))
    } else {
        // A backend without migrations passes with no database; one with them can't.
        let env = std::fs::read_to_string(env_file(s, id)).unwrap_or_default();
        Err(Error::invalid(
            if env_pairs(&env).iter().any(|(k, _)| k == "DATABASE_URL") {
                "migrating failed: this version isn't serving".to_owned()
            } else {
                format!(
                    "{project} has no database for its migrations: `floor db create {project}`, \
                     then deploy again"
                )
            },
        ))
    }
}

/// floor.toml's `outbound`: the hosts (or addresses, or CIDRs) the app may reach; None when
/// it doesn't say (anywhere).
pub(crate) fn outbound_hosts(settings: &Value) -> Option<Vec<String>> {
    settings["outbound"].as_array().map(|a| {
        a.iter()
            .filter_map(|h| h.as_str().map(str::to_owned))
            .collect()
    })
}

/// What `IPAddressAllow` gets: loopback (its database, the engine, the local resolver), the
/// machine's name servers, and each listed host's addresses as they resolve now. systemd keeps
/// addresses, not names: a host that moves to new addresses is reached again after a restart.
async fn outbound_allow(hosts: &[String]) -> Vec<String> {
    // Loopback as prefixes: `set-property` takes addresses only (not unit files' `localhost`).
    let mut allow = vec!["127.0.0.0/8".to_owned(), "::1/128".to_owned()];
    let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    allow.extend(
        resolv
            .lines()
            .filter_map(|l| l.trim().strip_prefix("nameserver"))
            .map(|a| a.trim().to_owned())
            .filter(|a| a.parse::<std::net::IpAddr>().is_ok()),
    );
    for h in hosts {
        let host = h.trim();
        // An address or a CIDR as it is.
        if host.parse::<std::net::IpAddr>().is_ok()
            || host.split_once('/').is_some_and(|(a, n)| {
                a.parse::<std::net::IpAddr>().is_ok() && n.parse::<u8>().is_ok()
            })
        {
            allow.push(host.to_owned());
            continue;
        }
        let name = if host.contains(':') {
            host.to_owned()
        } else {
            format!("{host}:443")
        };
        match tokio::net::lookup_host(name).await {
            Ok(addrs) => allow.extend(addrs.map(|a| a.ip().to_string())),
            Err(e) => tracing::warn!(%host, error = %e, "an app's outbound host doesn't resolve"),
        }
    }
    allow.sort();
    allow.dedup();
    allow
}

/// systemd's caps for an app: `MemoryMax` from `memory_mb` (default 256), `CPUQuota` from
/// `cpu` in cores (default 1).
fn caps(settings: &Value) -> [String; 2] {
    let memory = settings["memory_mb"].as_i64().unwrap_or(256);
    let cpu = settings["cpu"].as_f64().unwrap_or(1.0);
    [
        format!("MemoryMax={memory}M"),
        format!("CPUQuota={}%", (cpu * 100.0).round() as i64),
    ]
}

/// Start what [`write_env`] prepared, which listens on `port`; the unit's (or process's) name.
pub(crate) async fn launch(
    s: &DeploysState,
    id: Uuid,
    port: u16,
    settings: &Value,
) -> Result<String> {
    let unit = unit_name(id);
    s.ports.forget_user(&unit);
    match s.runner()? {
        Runner::Systemd => {
            let [memory, cpu] = caps(settings);
            // The template denies the ports of other apps. Lists grow with each `set-property`,
            // so an empty one goes first.
            systemctl(&[
                "set-property",
                "--runtime",
                &unit,
                &memory,
                &cpu,
                "SocketBindAllow=",
                &format!("SocketBindAllow=tcp:{port}"),
            ])
            .await?;
            if let Some(hosts) = outbound_hosts(settings) {
                let allow = outbound_allow(&hosts).await;
                event(
                    s,
                    id,
                    "info",
                    format!("Outbound only to {}", hosts.join(", ")),
                )
                .await;
                systemctl(&[
                    "set-property",
                    "--runtime",
                    &unit,
                    "IPAddressDeny=any",
                    "IPAddressAllow=",
                    &format!("IPAddressAllow={}", allow.join(" ")),
                ])
                .await?;
            }
            // Whoever took the port while the app slept gives it back first.
            let _ = confirm_port(s, port).await;
            systemctl(&["start", &unit]).await?;
        }
        Runner::Process(children) => {
            if outbound_hosts(settings).is_some() {
                event(
                    s,
                    id,
                    "info",
                    "Outbound isn't limited here: only systemd keeps it (apps run unsandboxed)",
                )
                .await;
            }
            let run = std::fs::read_to_string(dir(s, id).join(".floor-run")).unwrap_or_default();
            let run = run.lines().find_map(|l| l.strip_prefix("exec "));
            let mut cmd = child(s, id, run.unwrap_or_default(), ".floor-run");
            let log =
                std::fs::File::create(log_file(s, id)).map_err(|e| Error::Internal(e.into()))?;
            let err = log.try_clone().map_err(|e| Error::Internal(e.into()))?;
            let child = cmd
                .stdout(log)
                .stderr(err)
                .spawn()
                .map_err(|e| Error::invalid(format!("starting the app failed: {e}")))?;
            children.lock().await.insert(unit.clone(), child);
        }
    }
    Ok(unit)
}

async fn running(s: &DeploysState, unit: &str) -> bool {
    match s.runner() {
        Ok(Runner::Systemd) => systemctl(&["is-active", "--quiet", unit]).await.is_ok(),
        Ok(Runner::Process(children)) => children
            .lock()
            .await
            .get_mut(unit)
            .is_some_and(|c| matches!(c.try_wait(), Ok(None))),
        Err(_) => false,
    }
}

/// The user a unit runs as, while it runs.
async fn unit_user(unit: String) -> Option<u32> {
    let user = systemctl(&["show", "--property=UID", "--value", &unit]).await;
    user.ok()?.trim().parse().ok()
}

/// Whether the app that `port` belongs to is what listens there (see [`crate::ports`]). In
/// development every app runs as the same person, so there's nothing to tell apart.
async fn confirm_port(s: &DeploysState, port: u16) -> std::result::Result<(), Wrong> {
    if !matches!(s.runner(), Ok(Runner::Systemd)) {
        return Ok(());
    }
    let listener = ports::listener(port);
    let r = s.ports.check(port, listener, unit_user).await;
    if let Err(Wrong::Another {
        unit,
        listener,
        asked: true,
        ..
    }) = &r
        && ports::APP_PORTS.contains(&port)
    {
        evict(s, port, unit, *listener).await;
    }
    r
}

/// Stop the app that listens as `user` on `port`, which is `owner`'s: `owner` can't start until
/// the port is free. Where systemd can keep apps to their own port it already has.
async fn evict(s: &DeploysState, port: u16, owner: &str, user: u32) {
    let properties = ["--property=Id", "--property=UID"];
    let units = ["floor-app@*", "floor-migrate@*"];
    let shown = systemctl(&[&["show"][..], &properties, &units].concat())
        .await
        .unwrap_or_default();
    let units = units_of(&shown, user);
    // Each instance has a user of its own, or this server's template is an old one.
    let Some(instance) = units.first().and_then(|u| instance_of(u)) else {
        return;
    };
    if units.iter().any(|u| instance_of(u) != Some(instance))
        || instance_of(owner) == Some(instance)
    {
        return;
    }
    for unit in &units {
        tracing::warn!(%unit, port, %owner, "stopping an app that listens on another's port");
        halt(s, unit).await;
    }
    let intruder: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM deploys.deployments WHERE replace(id::text, '-', '') LIKE $1 || '%'",
    )
    .bind(instance)
    .fetch_optional(&s.db)
    .await
    .unwrap_or_default();
    if let Some(id) = intruder {
        let why = format!(
            "Stopped: it listened on port {port}, which is another app's. Of ports {} to {} an \
             app may listen only on its own, $PORT",
            ports::APP_PORTS.start(),
            ports::APP_PORTS.end()
        );
        event(s, id, "error", why).await;
    }
}

/// The units that run as `user`, from `systemctl show` of their `Id` and `UID`.
fn units_of(shown: &str, user: u32) -> Vec<&str> {
    let user = format!("UID={user}");
    shown
        .split("\n\n")
        .filter(|unit| unit.lines().any(|l| l == user))
        .filter_map(|unit| unit.lines().find_map(|l| l.strip_prefix("Id=")))
        .collect()
}

/// `01a1d…` of `floor-app@01a1d….service`.
fn instance_of(unit: &str) -> Option<&str> {
    Some(unit.split_once('@')?.1.trim_end_matches(".service"))
}

/// For the gateway: before a connection to an app's port is used, who listens there.
pub fn port_check(s: &DeploysState) -> floor_gateway::PortCheck {
    let s = s.clone();
    Arc::new(move |port| {
        if !s.ports.is_apps(port) {
            return None;
        }
        let s = s.clone();
        Some(Box::pin(async move {
            confirm_port(&s, port).await.map_err(|e| e.to_string())
        }))
    })
}

/// Wait until the app answers its health path (any status below 500), or give up.
pub(crate) async fn ready(
    s: &DeploysState,
    id: Uuid,
    unit: &str,
    port: u16,
    health: &str,
) -> Result<()> {
    let url = format!("{}{health}", upstream(port));
    let started = tokio::time::Instant::now();
    loop {
        let listens = confirm_port(s, port).await;
        if listens.is_ok()
            && let Ok(r) = s
                .http
                .get(&url)
                .timeout(Duration::from_secs(3))
                .send()
                .await
            && r.status().as_u16() < 500
        {
            event(
                s,
                id,
                "info",
                format!("Answers {health} with {}", r.status().as_u16()),
            )
            .await;
            return Ok(());
        }
        let up = running(s, unit).await;
        if !up || started.elapsed() > READY_WITHIN {
            let tail = last_lines(s, id, unit).await;
            if !tail.is_empty() {
                event(s, id, "error", format!("Last lines:\n{tail}")).await;
            }
            let why = listens.err().map(|e| format!(" ({e})")).unwrap_or_default();
            return Err(Error::invalid(if up {
                format!(
                    "the app didn't answer {health} within {} s{why}",
                    READY_WITHIN.as_secs()
                )
            } else {
                format!("the app stopped before it answered{why}")
            }));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// An app's output for a person: a JSON line (a framework backend's, many loggers') as its level,
/// message and fields.
fn as_text(output: &str) -> String {
    let line = |l: &str| -> Option<String> {
        let Value::Object(mut o) = serde_json::from_str(l.trim()).ok()? else {
            return None;
        };
        let message = o.remove("message").or_else(|| o.remove("msg"))?;
        let mut out = String::new();
        if let Some(Value::String(level)) = o.remove("level") {
            out = format!("{level} ");
        }
        out.push_str(message.as_str()?);
        for (k, v) in o {
            if matches!(
                k.as_str(),
                "timestamp" | "time" | "target" | "span" | "spans"
            ) {
                continue;
            }
            match v {
                Value::String(v) => out.push_str(&format!(" {k}={v:?}")),
                v => out.push_str(&format!(" {k}={v}")),
            }
        }
        Some(out)
    };
    output
        .lines()
        .map(|l| line(l).unwrap_or_else(|| l.to_owned()))
        .collect::<Vec<_>>()
        .join("\n")
}

async fn last_lines(s: &DeploysState, id: Uuid, unit: &str) -> String {
    as_text(&last_output(s, id, unit).await)
}

async fn last_output(s: &DeploysState, id: Uuid, unit: &str) -> String {
    match s.runner() {
        Ok(Runner::Systemd) => Command::new("journalctl")
            .args([
                "--unit",
                unit,
                "--lines=20",
                "--output=cat",
                "--no-pager",
                "--quiet",
            ])
            .output()
            .await
            .map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_owned())
            .unwrap_or_default(),
        Ok(Runner::Process(_)) => {
            let text = std::fs::read_to_string(log_file(s, id)).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            lines[lines.len().saturating_sub(20)..].join("\n")
        }
        Err(_) => String::new(),
    }
}

/// Stop an app for good: its port may go to another. A missing one is fine.
pub async fn stop(s: &DeploysState, unit: &str) {
    halt(s, unit).await;
    s.ports.release(unit);
}

/// Stop an app that starts again later, on the port it has.
pub(crate) async fn halt(s: &DeploysState, unit: &str) {
    s.ports.forget_user(unit);
    match s.runner() {
        Ok(Runner::Systemd) => {
            if let Err(e) = systemctl(&["stop", unit]).await {
                tracing::debug!(%unit, error = %e, "stopping an app failed");
            }
        }
        Ok(Runner::Process(children)) => {
            if let Some(mut c) = children.lock().await.remove(unit) {
                let _ = c.kill().await;
            }
        }
        Err(_) => {}
    }
}

/// At start: run every app that serves again (after a reboot nothing runs them), on the port
/// its route already points at, and stop app instances nothing serves.
pub(crate) async fn restore(s: &DeploysState) -> Result<()> {
    link_old_files(&s.config.apps_dir);
    let serving: Vec<Serving> = sqlx::query_as(
        "SELECT d.id, a.target_id, a.environment, a.pr, d.artifact, t.settings
           FROM deploys.active a
           JOIN deploys.deployments d ON d.id = a.deployment_id
           JOIN deploys.targets t ON t.id = a.target_id
          WHERE t.kind = 'app'
            AND NOT coalesce(d.settings, t.settings) @> '{\"functions\": true}'",
    )
    .fetch_all(&s.db)
    .await?;
    for a in &serving {
        if let Some(port) = a.port() {
            s.ports.hold(port, &unit_name(a.id));
        }
    }
    if let Ok(Runner::Systemd) = s.runner() {
        let keep: Vec<String> = serving
            .iter()
            .flat_map(|a| [unit_name(a.id), old_unit_name(a.id)])
            .collect();
        for unit in app_units().await.unwrap_or_default() {
            if !keep.contains(&unit) {
                tracing::info!(%unit, "stopping an app nothing serves");
                stop(s, &unit).await;
            }
        }
    }
    // A few at a time, while floord goes on: one may take half a minute to stop.
    let s = s.clone();
    tokio::spawn(async move {
        futures_util::stream::iter(serving)
            .for_each_concurrent(8, |a| restore_one(&s, a))
            .await;
    });
    Ok(())
}

/// The app units systemd knows, running or not.
async fn app_units() -> Result<Vec<String>> {
    let listed = systemctl(&[
        "list-units",
        "floor-app@*",
        "--all",
        "--plain",
        "--no-legend",
    ])
    .await?;
    let names = listed.lines().filter_map(|l| l.split_whitespace().next());
    Ok(names.map(str::to_owned).collect())
}

/// An app that serves, as floord finds it when it starts.
#[derive(sqlx::FromRow)]
struct Serving {
    id: Uuid,
    target_id: Uuid,
    environment: String,
    pr: i32,
    artifact: Value,
    settings: Value,
}

impl Serving {
    fn port(&self) -> Option<u16> {
        self.artifact["port"].as_u64()?.try_into().ok()
    }
}

async fn restore_one(s: &DeploysState, a: Serving) {
    let unit = unit_name(a.id);
    if running(s, &unit).await {
        return;
    }
    // Not while a deploy replaces it.
    let live = s.live_lock(a.target_id, &a.environment, a.pr);
    let _held = live.lock().await;
    let serves = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM deploys.active WHERE deployment_id = $1)",
    )
    .bind(a.id)
    .fetch_one(&s.db)
    .await;
    if !matches!(serves, Ok(true)) {
        return;
    }
    let Some(port) = a
        .port()
        .filter(|_| env_file(s, a.id).exists() && dir(s, a.id).is_dir())
    else {
        tracing::warn!(%unit, "an app that serves has no files here any more; deploy it again");
        return;
    };
    // Still running as the user all apps shared: it has the port, so it stops first.
    halt(s, &old_unit_name(a.id)).await;
    let launched = async {
        launch(s, a.id, port, &a.settings).await?;
        // What a later deploy stops, once it takes over.
        sqlx::query("UPDATE deploys.deployments SET artifact = artifact || $2 WHERE id = $1")
            .bind(a.id)
            .bind(serde_json::json!({ "unit": unit }))
            .execute(&s.db)
            .await?;
        Ok::<_, Error>(())
    };
    match launched.await {
        Ok(()) => tracing::info!(%unit, "started an app that serves"),
        Err(e) => tracing::warn!(%unit, error = %e, "starting an app that serves failed"),
    }
}

/// Files of releases from before apps had a user of their own are named by the whole id: a link
/// gives each its new name, and the old one stays for the previous floord, which an upgrade that
/// fails puts back.
fn link_old_files(apps: &Path) {
    let Ok(entries) = std::fs::read_dir(apps) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let (id, extension) = match name.split_once('.') {
            Some((id, e)) => (id, format!(".{e}")),
            None => (name, String::new()),
        };
        if id.len() != 32 {
            continue;
        }
        let Ok(id) = Uuid::try_parse(id) else {
            continue;
        };
        let new = apps.join(format!("{}{extension}", floor_core::unit_instance(id)));
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(name, &new);
        #[cfg(not(unix))]
        let linked = std::fs::rename(entry.path(), &new);
        if let Err(e) = linked
            && !new.exists()
        {
            tracing::warn!(file = name, error = %e, "linking an app's files failed");
        }
    }
}

/// Remove the files of an app's older releases, keeping the newest few that worked (and whatever
/// serves), so a rollback can still go back to them. One that failed never serves: its files go,
/// and it doesn't take the place of one that does.
pub(crate) async fn prune(s: &DeploysState, target_id: Uuid) {
    let old: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM (
             SELECT d.id, d.status,
                    row_number() OVER (PARTITION BY d.status ORDER BY d.created_at DESC) AS nth
               FROM deploys.deployments d
              WHERE d.target_id = $1 AND d.status IN ('ready', 'failed', 'removed')
                AND NOT EXISTS (SELECT 1 FROM deploys.active a WHERE a.deployment_id = d.id)
         ) d WHERE status <> 'ready' OR nth > $2",
    )
    .bind(target_id)
    .bind(KEEP)
    .fetch_all(&s.db)
    .await
    .unwrap_or_default();
    for id in old {
        if let Err(e) = remove_files(s, id).await {
            tracing::warn!(deployment = %id, error = %e, "removing an old release's files failed");
        }
    }
}

/// A deleted project's deployments: stop the apps that run, and remove their folders and the
/// files that hold their variables. Returns how many ran.
pub(crate) async fn forget(s: &DeploysState, ids: &[Uuid]) -> Result<usize> {
    s.idle.forget(ids);
    let running: Vec<String> = match s.runner() {
        Ok(Runner::Systemd) => app_units().await?,
        Ok(Runner::Process(children)) => children.lock().await.keys().cloned().collect(),
        Err(_) => vec![],
    };
    let mut stopped = 0;
    for id in ids {
        for unit in [unit_name(*id), old_unit_name(*id)] {
            if running.contains(&unit) {
                stop(s, &unit).await;
                stopped += 1;
            } else {
                s.ports.release(&unit);
            }
        }
        remove_files(s, *id).await.map_err(|e| {
            Error::Internal(anyhow::Error::from(e).context("removing an app's files"))
        })?;
    }
    Ok(stopped)
}

/// Remove deployment `id`'s files, by their old names too (see [`link_old_files`]).
async fn remove_files(s: &DeploysState, id: Uuid) -> std::io::Result<()> {
    for name in [floor_core::unit_instance(id), id.simple().to_string()] {
        for extension in ["", ".env", ".log"] {
            let path = s.config.apps_dir.join(format!("{name}{extension}"));
            let gone = match tokio::fs::symlink_metadata(&path).await {
                Ok(m) if m.is_dir() => tokio::fs::remove_dir_all(&path).await,
                Ok(_) => tokio::fs::remove_file(&path).await,
                Err(e) => Err(e),
            };
            match gone {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    enum In<'a> {
        File(&'a str, &'a str),
        Folder(&'a str, u32),
        Link(&'a str, &'a Path),
        /// A name this many bytes long.
        LongName(u64),
        /// A header that says so many bytes follow.
        Huge(&'a str, u64),
    }

    fn archive(items: &[In<'_>]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let header = |kind: tar::EntryType, size: u64, mode: u32| {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(kind);
            h.set_size(size);
            h.set_mode(mode);
            h
        };
        for i in items {
            match i {
                In::File(path, body) => {
                    let mut h = header(tar::EntryType::Regular, body.len() as u64, 0o644);
                    tar.append_data(&mut h, path, body.as_bytes()).unwrap();
                }
                In::Folder(path, mode) => {
                    let mut h = header(tar::EntryType::Directory, 0, *mode);
                    tar.append_data(&mut h, path, std::io::empty()).unwrap();
                }
                In::Link(path, to) => {
                    let mut h = header(tar::EntryType::Symlink, 0, 0o777);
                    tar.append_link(&mut h, path, to).unwrap();
                }
                In::LongName(size) => {
                    let mut h = header(tar::EntryType::GNULongName, *size, 0o644);
                    h.set_path("././@LongLink").unwrap();
                    h.set_cksum();
                    let name = std::io::Read::take(std::io::repeat(b'a'), *size);
                    tar.append(&h, name).unwrap();
                }
                In::Huge(path, size) => {
                    let mut h = header(tar::EntryType::Regular, *size, 0o644);
                    h.set_path(path).unwrap();
                    h.set_cksum();
                    tar.append(&h, std::io::empty()).unwrap();
                }
            }
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn an_app_unpacks_into_its_folder() {
        let tmp = std::env::temp_dir().join(format!("floor-app-{}", Uuid::now_v7()));
        let app = tmp.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let gz = archive(&[
            In::Folder("./", 0o755),
            // Without `w`, and still it takes its own files.
            In::Folder("bin", 0o555),
            In::File("bin/api", "binary"),
            In::Folder("data/empty", 0o755),
            In::Link("api", Path::new("bin/api")),
            In::File(&format!("{}/x.js", "deep/".repeat(60)), "long name"),
        ]);
        unpack(gz.as_slice(), &app).unwrap();
        readable(&app).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("api")).unwrap(), "binary");
        assert!(app.join("data/empty").is_dir());
        assert!(app.join("deep/".repeat(60)).join("x.js").is_file());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// floord writes the start scripts into the folder: a link there by their name must not
    /// have it write over another project's files.
    #[cfg(unix)]
    #[test]
    fn a_release_cannot_write_outside_its_folder() {
        let tmp = std::env::temp_dir().join(format!("floor-app-{}", Uuid::now_v7()));
        let app = tmp.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let theirs = tmp.join("theirs");
        std::fs::write(&theirs, "theirs").unwrap();

        let gz = archive(&[
            In::Link(".floor-run", &theirs),
            In::Folder(".floor-migrate", 0o755),
        ]);
        unpack(gz.as_slice(), &app).unwrap();
        write_script(&app, ".floor-run", "./api").unwrap();
        write_script(&app, ".floor-migrate", "./migrate").unwrap();
        // Again, as a rollback does.
        write_script(&app, ".floor-run", "./api").unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "theirs");
        assert_eq!(
            std::fs::read_to_string(app.join(".floor-run")).unwrap(),
            "#!/bin/sh\nexec ./api\n"
        );
        assert_eq!(
            std::fs::read_to_string(app.join(".floor-migrate")).unwrap(),
            "#!/bin/sh\nexec ./migrate\n"
        );

        for bad in [
            archive(&[In::Link("up", &tmp), In::File("up/evil", "x")]),
            archive(&[In::Link("up", &tmp), In::Folder("up/evil", 0o755)]),
        ] {
            assert!(unpack(bad.as_slice(), &app).is_err());
            assert!(!tmp.join("evil").exists());
        }
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// Small to send, huge once unpacked: refused before it's in memory or on the disk.
    #[test]
    fn archives_that_claim_too_much_are_refused() {
        let tmp = std::env::temp_dir().join(format!("floor-app-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&tmp).unwrap();
        let long = archive(&[In::LongName(64 * 1024 * 1024), In::File("x", "x")]);
        assert!(long.len() < 1024 * 1024, "{}", long.len());
        let e = unpack(long.as_slice(), &tmp).unwrap_err();
        assert!(format!("{e:#}").contains("too long"), "{e:#}");
        assert!(crate::sites::unpack(&long, &tmp).is_err());

        let huge = archive(&[In::Huge("x", MAX_UNPACKED + 1)]);
        let e = unpack(huge.as_slice(), &tmp).unwrap_err();
        assert!(format!("{e:#}").contains("4 GB"), "{e:#}");
        assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn json_output_reads_as_text() {
        let out = as_text(
            "{\"timestamp\":\"t\",\"level\":\"ERROR\",\"message\":\"the backend stopped\",\"error\":\"no db\",\"target\":\"floor::server\"}\n\
             plain: {not json}\n{\"a\":1}",
        );
        assert_eq!(
            out,
            "ERROR the backend stopped error=\"no db\"\nplain: {not json}\n{\"a\":1}"
        );
    }

    #[test]
    fn env_values_are_quoted() {
        assert_eq!(env_line("A", "x"), "A=\"x\"\n");
        assert_eq!(
            env_line("B", "a \"b\" $c `d` \\e"),
            "B=\"a \\\"b\\\" \\$c \\`d\\` \\\\e\"\n"
        );
        // Read back as written, whatever is in them.
        let vars = [
            ("PLAIN", "x"),
            ("EMPTY", ""),
            ("QUOTES", "a \"b\" $c `d` \\e\""),
            ("LINES", "-----BEGIN KEY-----\nA=\"B\"\n-----END KEY-----\n"),
        ];
        let file: String = vars.iter().map(|(k, v)| env_line(k, v)).collect();
        assert_eq!(
            env_pairs(&file),
            vars.map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
        assert_eq!(env_pairs(""), []);
    }

    #[tokio::test]
    async fn outbound_takes_addresses_and_cidrs_as_they_are() {
        let allow = outbound_allow(&["10.1.2.3".into(), "192.168.0.0/16".into()]).await;
        assert!(allow.contains(&"127.0.0.0/8".to_owned()) && allow.contains(&"::1/128".to_owned()));
        assert!(allow.contains(&"10.1.2.3".to_owned()));
        assert!(allow.contains(&"192.168.0.0/16".to_owned()));
        assert_eq!(outbound_hosts(&serde_json::json!({})), None);
        assert_eq!(
            outbound_hosts(&serde_json::json!({ "outbound": ["api.github.com"] })),
            Some(vec!["api.github.com".to_owned()])
        );
    }

    #[test]
    fn caps_from_settings() {
        assert_eq!(
            caps(&serde_json::json!({})),
            ["MemoryMax=256M", "CPUQuota=100%"]
        );
        assert_eq!(
            caps(&serde_json::json!({ "memory_mb": 128, "cpu": 0.5 })),
            ["MemoryMax=128M", "CPUQuota=50%"]
        );
    }

    #[test]
    fn health_paths() {
        assert!(check_health("/healthz").is_ok());
        assert!(check_health("@169.254.169.254/x").is_err());
        assert!(check_health("/a b").is_err());
    }

    #[test]
    fn units_name_the_deployment() {
        let id = Uuid::parse_str("01a1d3a6-5e63-731a-80ee-52a07efaef84").unwrap();
        assert_eq!(
            unit_name(id),
            "floor-app@01a1d3a65e63731a80ee52a07ef.service"
        );
        // systemd takes no longer name for a user it makes (`User=app-%i`).
        assert_eq!(format!("app-{}", floor_core::unit_instance(id)).len(), 31);
        assert_eq!(
            old_unit_name(id),
            "floor-app@01a1d3a65e63731a80ee52a07efaef84.service"
        );
    }

    #[test]
    fn a_ports_taker_is_found_by_its_user() {
        let shown = "Id=floor-app@a.service\nUID=61200\n\nUID=61300\nId=floor-app@b.service\n\n\
                     Id=floor-migrate@b.service\nUID=61300\n\nId=floor-app@c.service\nUID=[not set]\n";
        assert_eq!(
            units_of(shown, 61_300),
            ["floor-app@b.service", "floor-migrate@b.service"]
        );
        assert!(units_of(shown, 6130).is_empty());
        assert_eq!(instance_of("floor-migrate@b.service"), Some("b"));
        assert_eq!(instance_of("floord.service"), None);
    }

    #[cfg(unix)]
    #[test]
    fn files_from_before_get_their_new_names() {
        let tmp = std::env::temp_dir().join(format!("floor-app-{}", Uuid::now_v7()));
        let old = "01a1d3a65e63731a80ee52a07efaef84";
        std::fs::create_dir_all(tmp.join(old)).unwrap();
        std::fs::write(tmp.join(old).join("api"), "binary").unwrap();
        std::fs::write(tmp.join(format!("{old}.env")), "A=1").unwrap();
        std::fs::write(tmp.join("01a1d3a65e63731a80ee52a07eg.env"), "B=1").unwrap();
        link_old_files(&tmp);
        link_old_files(&tmp);
        let new = "01a1d3a65e63731a80ee52a07ef";
        let read = |f: String| std::fs::read_to_string(tmp.join(f)).unwrap();
        assert_eq!(read(format!("{new}/api")), "binary");
        assert_eq!(read(format!("{new}.env")), "A=1");
        assert_eq!(read("01a1d3a65e63731a80ee52a07eg.env".into()), "B=1");
        // The previous floord still finds them.
        assert_eq!(read(format!("{old}/api")), "binary");
        assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 5);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// Without it systemd names every instance's user `floor-app`, and one app reads another's
    /// variables in /proc.
    #[test]
    fn the_units_give_each_app_its_own_user_and_port() {
        for unit in ["floor-app@.service", "floor-migrate@.service"] {
            let file = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../deploy/server/systemd")
                .join(unit);
            let text = std::fs::read_to_string(&file).unwrap();
            let has = |line: &str| text.lines().any(|l| l == line);
            assert!(has("DynamicUser=yes") && has(OWN_USER), "{unit}");
            assert!(has("ProtectProc=invisible"), "{unit}");
            let ports = ports::APP_PORTS;
            let deny = format!("SocketBindDeny=tcp:{}-{}", ports.start(), ports.end());
            assert!(has(&deny), "{unit}");
        }
    }
}
