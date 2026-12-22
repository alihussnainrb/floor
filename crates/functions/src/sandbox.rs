//! A gVisor sandbox for one instance: what's in it, and how `runsc` is asked for it.
//!
//! Inside there's the release (read-only), the system's libraries (read-only), a `/tmp` in memory
//! and one folder of Unix sockets, `/run/floor`. There's no shell and none of the server's files.
//! The network is the sandbox's own: it can reach the internet, nothing can reach it, and the
//! server's loopback isn't there. Whatever Floor offers comes through the sockets.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The folder of sockets, as an instance sees it.
pub(crate) const SOCKETS: &str = "/run/floor";
const APP: &str = "/app";
/// The folder Bun is in.
const BUN: &str = "/floor";

/// Where runsc finds an instance's parts on the server.
pub(crate) struct Parts<'a> {
    /// The empty root ([`make_root`]).
    pub root: &'a Path,
    /// The release's files.
    pub app: &'a Path,
    /// The folder of its sockets.
    pub sockets: &'a Path,
    /// The Bun binary, for a JavaScript entry. Its whole folder is there: a file of its own can't
    /// be, as runsc makes that with a system call (`openat2`) that systemd keeps from dynamic users.
    pub bun: Option<&'a Path>,
}

/// Read-only parts of the system an instance needs: the C library (and what else a native binary
/// links to), time zones and certificate authorities.
const SYSTEM: [&str; 5] = [
    "/usr/lib",
    "/usr/lib64",
    "/usr/share/zoneinfo",
    "/usr/share/ca-certificates",
    "/etc/ssl/certs",
];

fn system() -> impl Iterator<Item = &'static str> {
    SYSTEM.into_iter().filter(|p| Path::new(p).is_dir())
}

/// Makes the root a sandbox starts from, at `root`: empty folders to mount on, and the few files
/// in `/etc` that programs look for. Names are looked up at `dns`, after `names`; with neither
/// there are none.
pub(crate) fn make_root(
    root: &Path,
    dns: &[IpAddr],
    names: &[(String, Ipv4Addr)],
) -> std::io::Result<()> {
    let folder = |p: &str| std::fs::create_dir_all(root.join(p.trim_start_matches('/')));
    for p in ["proc", "dev", "tmp", "etc", BUN, APP, SOCKETS] {
        folder(p)?;
    }
    for p in system() {
        folder(p)?;
    }
    for link in ["lib", "lib64"] {
        let to = root.join(link);
        if Path::new("/usr").join(link).is_dir() && std::fs::symlink_metadata(&to).is_err() {
            std::os::unix::fs::symlink(format!("usr/{link}"), to)?;
        }
    }
    let file = |p: &str, text: &str| std::fs::write(root.join(p), text);
    file("etc/passwd", "root:x:0:0:function:/tmp:/bin/false\n")?;
    file("etc/group", "root:x:0:\n")?;
    let names: String = names.iter().map(|(n, a)| format!("{a} {n}\n")).collect();
    file(
        "etc/hosts",
        &format!("127.0.0.1 localhost\n::1 localhost\n{names}"),
    )?;
    file("etc/nsswitch.conf", "hosts: files dns\n")?;
    let servers: String = dns.iter().map(|a| format!("nameserver {a}\n")).collect();
    file(
        "etc/resolv.conf",
        &format!("{servers}options timeout:2 attempts:3\n"),
    )?;
    Ok(())
}

/// The name servers a sandbox can use, from a `resolv.conf`: not the server's own resolver on its
/// loopback, which a sandbox can't reach, nor a link-local one, which it mustn't.
pub(crate) fn name_servers(resolv_conf: &str) -> Vec<IpAddr> {
    resolv_conf
        .lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .filter_map(|a| a.trim().parse::<IpAddr>().ok())
        .filter(|a| match a {
            IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local(),
            // The sandbox's network has no IPv6.
            IpAddr::V6(_) => false,
        })
        .collect()
}

/// The server's name servers, or public ones when it only has its own resolver.
pub(crate) fn servers_name_servers() -> Vec<IpAddr> {
    // systemd-resolved keeps the real ones here; /etc/resolv.conf then names itself.
    ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"]
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|t| name_servers(&t))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| vec![IpAddr::from([1, 1, 1, 1]), IpAddr::from([8, 8, 8, 8])])
}

/// The bundle's `config.json`: one process, no privileges, nothing mounted but what it needs.
pub(crate) fn config(
    parts: &Parts<'_>,
    args: &[String],
    env: &[(String, String)],
    memory_mb: u32,
) -> Value {
    let bind = |to: &str, from: &Path| {
        json!({
            "destination": to, "type": "bind", "source": from,
            "options": ["rbind", "ro", "nosuid", "nodev"],
        })
    };
    let mut mounts = vec![
        json!({ "destination": "/proc", "type": "proc", "source": "proc" }),
        json!({
            "destination": "/dev", "type": "tmpfs", "source": "tmpfs",
            "options": ["nosuid", "noexec", "mode=755", "size=1m"],
        }),
        // In the sandbox's memory, so an instance can't fill the server's disk.
        json!({
            "destination": "/tmp", "type": "tmpfs", "source": "tmpfs",
            "options": ["nosuid", "nodev", "mode=1777", format!("size={}m", memory_mb / 2)],
        }),
        bind(APP, parts.app),
        json!({
            "destination": SOCKETS, "type": "bind", "source": parts.sockets,
            "options": ["rbind", "rw", "nosuid", "nodev", "noexec"],
        }),
    ];
    mounts.extend(system().map(|p| bind(p, Path::new(p))));
    if let Some(folder) = parts.bun.and_then(Path::parent) {
        mounts.push(bind(BUN, folder));
    }
    let env: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    json!({
        "ociVersion": "1.0.2",
        "process": {
            "terminal": false,
            // Root of nothing: the sandbox's user namespace maps it to the user that runs runsc.
            // Its sockets are for floord, another user, to connect to: no umask.
            "user": { "uid": 0, "gid": 0, "umask": 0 },
            "cwd": APP,
            "args": args,
            "env": env,
            "noNewPrivileges": true,
            "capabilities": {
                "bounding": [], "effective": [], "permitted": [], "inheritable": [], "ambient": [],
            },
            "rlimits": [
                { "type": "RLIMIT_NOFILE", "hard": 4096, "soft": 4096 },
                { "type": "RLIMIT_NPROC", "hard": 256, "soft": 256 },
            ],
        },
        "root": { "path": parts.root, "readonly": true },
        "hostname": "function",
        "mounts": mounts,
        "linux": {
            "namespaces": [
                { "type": "pid" }, { "type": "ipc" }, { "type": "uts" }, { "type": "mount" },
                { "type": "network" },
            ],
            // What the instance is told it has. The unit's MemoryMax is what holds it to that.
            "resources": { "memory": { "limit": i64::from(memory_mb) * 1024 * 1024 } },
        },
    })
}

/// How an entry is run, by what's in the sandbox.
pub(crate) fn command(bun: Option<&Path>, entry: &str) -> Vec<String> {
    let entry = format!("{APP}/{entry}");
    match bun.and_then(Path::file_name) {
        Some(bun) => vec![format!("{BUN}/{}", bun.to_string_lossy()), entry],
        None => vec![entry],
    }
}

/// What every `runsc` call for the instance has.
pub(crate) fn base_flags(state: &Path) -> Vec<String> {
    vec![format!("--root={}", state.display()), "--rootless".into()]
}

/// `runsc run`'s flags: its own network, sockets by the shared folder, nothing kept on disk.
pub(crate) fn run_flags(passt: Option<&PathBuf>) -> Vec<String> {
    let mut f: Vec<String> = [
        "--network=sandbox",
        "--host-uds=all",
        "--overlay2=none",
        // systemd's unit has the caps; without root runsc can't set them.
        "--ignore-cgroups",
    ]
    .map(Into::into)
    .to_vec();
    if let Some(p) = passt {
        f.push(format!("--passt-binary={}", p.display()));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_servers_a_sandbox_can_reach() {
        let v =
            |t: &str| -> Vec<String> { name_servers(t).iter().map(ToString::to_string).collect() };
        assert_eq!(
            v("# a comment\nnameserver 127.0.0.53\nnameserver 172.26.0.2\nsearch lan\n"),
            ["172.26.0.2"]
        );
        assert!(v("nameserver 127.0.0.53\noptions edns0\n").is_empty());
        assert!(v("nameserver 169.254.169.253\nnameserver ::1\nnameserver nope\n").is_empty());
        assert!(!servers_name_servers().is_empty());
    }

    #[test]
    fn nothing_of_the_servers_is_writable_and_nothing_else_is_there() {
        let c = config(
            &Parts {
                root: Path::new("/r"),
                app: Path::new("/a"),
                sockets: Path::new("/s"),
                bun: Some(Path::new("/usr/local/bin/bun")),
            },
            &command(Some(Path::new("/usr/local/bin/bun")), "dist/server.js"),
            &[("A".into(), "b c".into())],
            256,
        );
        assert_eq!(
            c["process"]["args"],
            json!(["/floor/bun", "/app/dist/server.js"])
        );
        assert_eq!(c["process"]["env"], json!(["A=b c"]));
        assert_eq!(c["root"]["readonly"], true);
        for m in c["mounts"].as_array().unwrap() {
            if m["type"] != "bind" {
                continue;
            }
            let to = m["destination"].as_str().unwrap();
            let writable = m["options"].as_array().unwrap().contains(&json!("rw"));
            assert_eq!(writable, to == SOCKETS, "{to}");
            assert!(
                ["/app", "/run/floor", "/floor"].contains(&to) || SYSTEM.contains(&to),
                "{to}"
            );
        }
    }

    /// The unit's file has them written out.
    #[test]
    fn the_unit_starts_it_the_same_way() {
        let unit = include_str!("../../../deploy/server/systemd/floor-fn@.service");
        let line = unit
            .lines()
            .find_map(|l| l.strip_prefix("ExecStart="))
            .unwrap();
        let lib = Path::new("/usr/local/lib/floor");
        let mut want = vec![format!("{}/gvisor/runsc", lib.display())];
        want.extend(base_flags(Path::new("/tmp/state")));
        want.extend(run_flags(Some(&lib.join("passt"))));
        want.extend(["run", "--bundle=%d", "%i"].map(Into::into));
        assert_eq!(line, want.join(" "));
        // Else systemd gives all instances one user: the template's.
        assert!(unit.lines().any(|l| l == "User=fn-%i"));
    }
}
