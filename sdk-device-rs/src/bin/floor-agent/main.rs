//! `floor-agent`: puts a Linux device (Raspberry Pi, Jetson, PC) on Floor without writing any
//! code. It claims the device, keeps it connected, reports its health, and answers Floor
//! Connect if its config says so.
//!
//! ```sh
//! sudo ./floor-agent install --url https://sl.floor.example --project sl --device SL-GW-0142 \
//!   --claim-code K4M7-77Q2-X9AB --connect-as pi
//! ```
//!
//! A device with a program of its own that uses this SDK doesn't need it, and can't run both:
//! one device has one connection. Give that program a `ConnectPolicy` instead.

mod screen;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use floor_device::{
    Config, ConnectPolicy, Connection, Device, DeviceKey, Error, Event, OtaState, valid_hardware_id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::signal::unix::{Signal, SignalKind, signal};

const CONFIG: &str = "/etc/floor/agent.toml";
const PROGRAM: &str = "/usr/local/bin/floor-agent";
const UNIT: &str = "/etc/systemd/system/floor-agent.service";
const HEALTH_EVERY: Duration = Duration::from_secs(60);
/// Between tries when Floor can't be reached or refuses the device.
const RETRY: (Duration, Duration) = (Duration::from_secs(5), Duration::from_secs(60));

/// As systemd runs it. It restarts whatever happens, and what someone opened through Floor
/// Connect ends with it.
const SERVICE: &str = "\
[Unit]
Description=Floor agent: keeps this device on Floor
Documentation=https://usefloor.dev/docs/services/floor-connect
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/floor-agent run
Restart=always
RestartSec=5
# It says it's alive every 30 seconds; if it ever hangs, systemd starts it again.
WatchdogSec=180

[Install]
WantedBy=multi-user.target
";

/// Puts this device on Floor: https://usefloor.dev/docs/services/floor-connect
#[derive(Parser)]
#[command(name = "floor-agent", version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Connect this device and keep it connected (what the service runs).
    Run {
        #[arg(long, default_value = CONFIG)]
        config: PathBuf,
    },
    /// Set this device up as root: writes the config, and starts floor-agent as a systemd
    /// service. Run again without options, from a newer download, to update the program.
    Install(Install),
    /// Write a picture of this user's screen, as a JPEG.
    Screenshot {
        /// The most pixels its longer side gets. As it is without.
        #[arg(long, default_value_t = 0)]
        max_side: usize,
        /// Write it here rather than to the output.
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Show this user's screen live, as a VNC server on the input and output (what Floor
    /// Connect runs).
    Screen,
}

#[derive(Args)]
struct Install {
    /// Your project's address, e.g. https://sl.floor.example (the console shows it).
    #[arg(long, requires_all = ["project", "device"])]
    url: Option<String>,
    #[arg(long, requires = "url")]
    project: Option<String>,
    /// The device's hardware ID: its name on Floor, for good.
    #[arg(long, requires = "url")]
    device: Option<String>,
    /// A claim code from the console lets it in at once; without one it waits for approval.
    #[arg(long, requires = "url")]
    claim_code: Option<String>,
    /// The device's type, e.g. sl-gateway.
    #[arg(long, requires = "url")]
    kind: Option<String>,
    /// Allow Floor Connect, as this user of the device.
    #[arg(long, requires = "url", value_name = "USER")]
    connect_as: Option<String>,
}

/// `/etc/floor/agent.toml`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    url: String,
    project: String,
    device: String,
    claim_code: Option<String>,
    kind: Option<String>,
    /// A CA to trust beside the public web's (a PEM file), for a Floor of your own.
    root_certificate: Option<PathBuf>,
    /// Where the device's key is kept.
    #[serde(default = "state_dir")]
    state_dir: PathBuf,
    connect: Option<Connect>,
}

/// Floor Connect on this device. Without it, or with `enabled = false`, nobody gets in.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    enabled: bool,
    /// Who shells and commands run as. Needed when floor-agent runs as root.
    user: Option<String>,
    /// Whether people see the screen, and use the mouse and the keyboard. `false` turns that
    /// off and leaves the rest.
    #[serde(default = "yes")]
    screen: bool,
}

fn yes() -> bool {
    true
}

fn state_dir() -> PathBuf {
    "/var/lib/floor".into()
}

type Failed = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let done = match Cli::parse().command {
        Cmd::Run { config } => run(&config).await,
        Cmd::Install(args) => install(args),
        Cmd::Screenshot { max_side, out } => screenshot(max_side, out.as_deref()),
        Cmd::Screen => show().await,
    };
    if let Err(e) = done {
        eprintln!("floor-agent: {}", whole(e.as_ref()));
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

fn screenshot(max_side: usize, out: Option<&Path>) -> Result<(), Failed> {
    use std::io::{IsTerminal, Write};

    let mut stdout = std::io::stdout();
    if out.is_none() && stdout.is_terminal() {
        return Err("that's a picture: say where it goes with --out FILE".into());
    }
    let jpeg = screen::screenshot(max_side)?;
    match out {
        Some(p) => std::fs::write(p, jpeg).map_err(|e| format!("{}: {e}", p.display()))?,
        None => stdout.write_all(&jpeg).and_then(|()| stdout.flush())?,
    }
    Ok(())
}

async fn show() -> Result<(), Failed> {
    let hands = screen::Hands::default();
    let mut stop = signal(SignalKind::terminate())?;
    let showing = {
        let hands = hands.clone();
        tokio::task::spawn_blocking(move || {
            screen::serve(std::io::stdin(), std::io::stdout(), screen::open()?, &hands)
        })
    };
    let done = tokio::select! {
        done = showing => done?,
        () = asked_to_stop(&mut stop) => Ok(()),
    };
    // Reading the input can't be stopped, and leaving waits for it.
    hands.let_go();
    if let Err(e) = done {
        eprintln!("floor-agent: {e}");
        std::process::exit(1);
    }
    std::process::exit(0)
}

async fn run(path: &Path) -> Result<(), Failed> {
    use tracing_subscriber::{EnvFilter, fmt};

    let filter = EnvFilter::try_from_env("FLOOR_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let log = fmt().with_env_filter(filter).with_ansi(false);
    if std::env::var_os("JOURNAL_STREAM").is_some() {
        // The journal has the time already.
        log.without_time().init();
    } else {
        log.init();
    }

    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let settings: Settings =
        toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let device = device(&settings)?;
    tokio::spawn(say_alive());
    let mut stop = signal(SignalKind::terminate())?;
    let mut wait = RETRY.0;
    loop {
        let why = tokio::select! {
            up = connect(&device) => match up {
                Ok(conn) => {
                    wait = RETRY.0;
                    match stay(conn, &mut stop).await {
                        Some(why) => why,
                        None => return Ok(()),
                    }
                }
                Err(e) => whole(&e),
            },
            () = asked_to_stop(&mut stop) => return Ok(()),
        };
        tracing::warn!("{why}; trying again in {} s", wait.as_secs());
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = asked_to_stop(&mut stop) => return Ok(()),
        }
        wait = (wait * 2).min(RETRY.1);
    }
}

/// Tell systemd this program still runs, for the service's `WatchdogSec`.
async fn say_alive() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let to = match path.as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name),
        None => SocketAddr::from_pathname(&path),
    };
    let (Ok(to), Ok(socket)) = (to, UnixDatagram::unbound()) else {
        return;
    };
    let _ = socket.set_nonblocking(true);
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tick.tick().await;
        if let Err(e) = socket.send_to_addr(b"WATCHDOG=1", &to) {
            tracing::debug!("telling systemd: {e}");
        }
    }
}

/// An error and what caused it: "error sending request" alone helps nobody.
fn whole(e: &dyn std::error::Error) -> String {
    let mut said = e.to_string();
    let mut cause = e.source();
    while let Some(e) = cause {
        let why = e.to_string();
        if !said.contains(&why) {
            said = format!("{said}: {why}");
        }
        cause = e.source();
    }
    said
}

async fn asked_to_stop(stop: &mut Signal) {
    tokio::select! {
        _ = stop.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}

fn device(s: &Settings) -> Result<Device, Failed> {
    let (key, new) = DeviceKey::load_or_create(s.state_dir.join("device.key"))?;
    if new {
        tracing::info!("made this device's key in {}", s.state_dir.display());
    }
    let mut config =
        Config::new(&s.url, &s.project, &s.device).firmware_version(env!("CARGO_PKG_VERSION"));
    if let Some(code) = &s.claim_code {
        config = config.claim_code(code);
    }
    if let Some(kind) = &s.kind {
        config = config.kind(kind);
    }
    if let Some(ca) = &s.root_certificate {
        let pem = std::fs::read_to_string(ca).map_err(|e| format!("{}: {e}", ca.display()))?;
        config = config.root_certificate(pem);
    }
    match &s.connect {
        Some(c) if c.enabled => {
            let root = rustix::process::geteuid().is_root();
            let mut policy = policy(c.user.as_deref(), root)?;
            if c.screen {
                policy = policy.screen(shows_screen()?);
            }
            config = config.connect(policy);
            let user = c.user.as_deref().unwrap_or("this program's user");
            let screen = if c.screen { "on" } else { "off" };
            tracing::info!(
                "Floor Connect is on: shells and commands run as {user}; the screen is {screen}"
            );
        }
        _ => tracing::info!("Floor Connect is off"),
    }
    Ok(Device::new(config, key)?)
}

/// The command that shows the screen: this program again.
fn shows_screen() -> Result<String, Failed> {
    let own = std::env::current_exe()?;
    let own = own.to_str().ok_or("this program's path isn't text")?;
    // An update leaves the old one running, from a file that's gone.
    let own = own.strip_suffix(" (deleted)").unwrap_or(own);
    Ok(format!("exec '{}' screen", own.replace('\'', r"'\''")))
}

/// What a session runs: `user`'s login shell.
fn policy(user: Option<&str>, root: bool) -> Result<ConnectPolicy, Failed> {
    let Some(user) = user else {
        if root {
            return Err("[connect] needs a user: floor-agent runs as root, and says so rather than give out root's shell".into());
        }
        return Ok(ConnectPolicy::default_shell());
    };
    let known = |flag| {
        let out = Command::new("id").args([flag, "--", user]).output();
        out.ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let Some(uid) = known("-u") else {
        return Err(format!("[connect] user: this device has no user {user:?}").into());
    };
    if !root {
        let own = rustix::process::geteuid().as_raw().to_string();
        if uid != own {
            return Err(format!("[connect] user: only root can run sessions as {user}").into());
        }
        return Ok(ConnectPolicy::default_shell());
    }
    // `su` asks nothing of root either, where there's no `runuser` (busybox).
    let program = ["/usr/sbin/runuser", "/sbin/runuser", "/usr/bin/runuser"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap_or("su");
    Ok(ConnectPolicy::shell(program).args(["-l", user]))
}

async fn connect(device: &Device) -> Result<Connection, Error> {
    let claim = device.claim().await?;
    tracing::info!("claimed: {:?}, key {}", claim.status, claim.key_fingerprint);
    device.connect_when_approved().await
}

/// Until the connection ends for good (why), or the program is asked to stop.
async fn stay(mut conn: Connection, stop: &mut Signal) -> Option<String> {
    let mut health_due = tokio::time::interval(HEALTH_EVERY);
    health_due.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = conn.next() => match event {
                Some(Event::Connected) => {
                    tracing::info!("connected");
                    health_due.reset_immediately();
                }
                Some(Event::Disconnected { reason }) => tracing::warn!("disconnected: {reason}"),
                Some(Event::Revoked) => return Some("Floor revoked this device".into()),
                // An answer that says so beats a command that times out.
                Some(Event::Command(cmd)) => {
                    let why = format!("floor-agent has no command {:?}", cmd.name);
                    let _ = cmd.fail(why).await;
                }
                Some(Event::Ota(Some(offer))) => {
                    let why = "floor-agent doesn't install releases";
                    let _ = offer.report(OtaState::Failed(why.into())).await;
                }
                Some(_) => {}
                None => return Some("the connection ended".into()),
            },
            _ = health_due.tick() => {
                if conn.is_connected() && let Err(e) = conn.health(&health()).await {
                    tracing::warn!("health: {e}");
                }
            }
            () = asked_to_stop(stop) => {
                conn.close().await;
                return None;
            }
        }
    }
}

/// What the device's page in the console shows; each only where the device can say.
fn health() -> Map<String, Value> {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let first = |path: &str| -> Option<f64> { read(path)?.split_whitespace().next()?.parse().ok() };
    let mut all = Map::new();
    let mut put = |name: &str, value: Option<f64>| {
        if let Some(v) = value {
            let v = if v.fract() == 0.0 {
                Value::from(v as i64)
            } else {
                ((v * 100.0).round() / 100.0).into()
            };
            all.insert(name.into(), v);
        }
    };
    put("uptime_s", first("/proc/uptime").map(f64::round));
    put("load", first("/proc/loadavg"));
    put(
        "memory_used_pct",
        read("/proc/meminfo").as_deref().and_then(memory_used),
    );
    // As `df` counts: what's kept for root is neither used nor free.
    let disk = rustix::fs::statvfs("/").ok().map(|d| {
        let used = d.f_blocks.saturating_sub(d.f_bfree) as f64;
        (100.0 * used / (used + d.f_bavail as f64)).round()
    });
    put("disk_used_pct", disk.filter(|d| d.is_finite()));
    put(
        "temp_c",
        first("/sys/class/thermal/thermal_zone0/temp").map(|t| t / 1000.0),
    );
    all
}

/// Percent, from `/proc/meminfo`.
fn memory_used(meminfo: &str) -> Option<f64> {
    let kb = |name: &str| -> Option<f64> {
        let line = meminfo.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    Some((100.0 * (1.0 - kb("MemAvailable:")? / kb("MemTotal:")?)).round())
}

// --- setting it up -----------------------------------------------------------------------------

fn install(args: Install) -> Result<(), Failed> {
    if !rustix::process::geteuid().is_root() {
        return Err("run install as root: sudo ./floor-agent install …".into());
    }
    if !Path::new("/run/systemd/system").exists() {
        return Err(format!(
            "this device doesn't run systemd: write {CONFIG} yourself, and have your init system run `floor-agent run` ({})",
            "https://usefloor.dev/docs/services/floor-connect"
        )
        .into());
    }
    let there = Path::new(CONFIG).exists();
    match settings(args)? {
        Some(_) if there => {
            return Err(format!(
                "{CONFIG} is there already: edit it and `systemctl restart floor-agent`, or run install without options to update the program"
            )
            .into());
        }
        Some(s) => {
            let text = format!(
                "# floor-agent. After a change: systemctl restart floor-agent\n\n{}",
                toml::to_string(&s)?
            );
            std::fs::create_dir_all("/etc/floor")?;
            // It holds the claim code.
            replace(CONFIG, text.as_bytes(), 0o600)?;
            println!("Wrote {CONFIG}");
        }
        None if there => {}
        None => return Err("say where this device belongs: --url, --project and --device".into()),
    }
    let own = std::env::current_exe()?;
    if own != Path::new(PROGRAM) {
        replace(PROGRAM, &std::fs::read(own)?, 0o755)?;
        println!("Wrote {PROGRAM}");
    }
    replace(UNIT, SERVICE.as_bytes(), 0o644)?;
    for args in [
        &["daemon-reload"][..],
        &["enable", "--quiet", "floor-agent"],
        &["restart", "floor-agent"],
    ] {
        if !Command::new("systemctl").args(args).status()?.success() {
            return Err(format!("systemctl {} failed", args.join(" ")).into());
        }
    }
    println!("floor-agent is running. What it says: journalctl -u floor-agent -f");
    Ok(())
}

/// What the options say, checked while there's someone to read it.
fn settings(args: Install) -> Result<Option<Settings>, Failed> {
    let (Some(url), Some(project), Some(device)) = (args.url, args.project, args.device) else {
        return Ok(None);
    };
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("--url is your project's whole address, e.g. https://sl.floor.example".into());
    }
    if !valid_hardware_id(&device) {
        return Err(
            format!("{device:?} can't be a hardware ID: letters, digits, . _ and -").into(),
        );
    }
    if let Some(user) = &args.connect_as {
        policy(Some(user), true)?;
    }
    Ok(Some(Settings {
        url,
        project,
        device,
        claim_code: args.claim_code,
        kind: args.kind,
        root_certificate: None,
        state_dir: state_dir(),
        connect: args.connect_as.map(|user| Connect {
            enabled: true,
            user: Some(user),
            screen: true,
        }),
    }))
}

/// Put a file in place whole: a program that runs can't be written over.
fn replace(path: &str, content: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let new = format!("{path}.new");
    let _ = std::fs::remove_file(&new);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The config in the docs.
    const DOCS: &str = r#"
url = "https://sl.floor.example"
project = "sl"
device = "SL-GW-0142"
claim_code = "K4M7-77Q2-X9AB"

[connect]
enabled = true
user = "pi"
"#;

    #[test]
    fn the_config_reads_as_documented() {
        let s: Settings = toml::from_str(DOCS).unwrap();
        assert_eq!(s.state_dir, Path::new("/var/lib/floor"));
        let connect = s.connect.unwrap();
        assert_eq!(connect.user.as_deref(), Some("pi"));
        assert!(connect.screen, "on unless it says otherwise");
        let off: Settings = toml::from_str(&format!("{DOCS}screen = false")).unwrap();
        assert!(!off.connect.unwrap().screen);
        // A key it doesn't know is a mistake somebody should hear of.
        assert!(toml::from_str::<Settings>(&DOCS.replace("enabled", "enable")).is_err());
    }

    #[test]
    fn install_writes_what_run_reads() {
        let Cmd::Install(args) = Cli::parse_from([
            "floor-agent",
            "install",
            "--url=https://sl.floor.example",
            "--project=sl",
            "--device=SL-GW-0142",
            "--claim-code=K4M7-77Q2-X9AB",
            "--connect-as=root",
        ])
        .command
        else {
            unreachable!()
        };
        let text = toml::to_string(&settings(args).unwrap().unwrap()).unwrap();
        let s: Settings = toml::from_str(&text).unwrap();
        assert_eq!(s.device, "SL-GW-0142");
        assert!(s.connect.unwrap().enabled);
        assert!(
            Cli::try_parse_from(["floor-agent", "install", "--url=https://x.example"]).is_err()
        );
    }

    #[test]
    fn sessions_get_a_user_on_purpose() {
        assert!(policy(None, true).is_err(), "root is never the default");
        assert!(policy(Some("nobody-by-this-name"), true).is_err());
        assert!(policy(Some("--help"), true).is_err());
        assert!(policy(Some("root"), true).is_ok());
        assert!(policy(None, false).is_ok());
    }

    #[test]
    fn health_is_what_the_device_can_say() {
        let info = "MemTotal:   8000000 kB\nMemFree:  100 kB\nMemAvailable:   6000000 kB\n";
        assert_eq!(memory_used(info), Some(25.0));
        assert_eq!(memory_used(""), None);
        assert!(health().contains_key("uptime_s"));
    }
}
