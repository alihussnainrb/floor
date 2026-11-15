//! The machine floord runs on, read from `/proc` and the cgroup tree, in place of the node
//! exporter. The series keep the node exporter's names (`node_cpu_seconds_total`,
//! `node_memory_MemAvailable_bytes`, …) so queries and alert rules read the same; each systemd
//! service's memory and CPU come as `floor_service_memory_bytes` and
//! `floor_service_cpu_seconds_total`. On anything but Linux there is nothing to read.

use crate::promql::Labels;
use crate::tsdb::Point;

fn point(name: &str, labels: &[(&str, &str)], value: f64) -> Point {
    let mut l: Labels = labels
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    l.insert("__name__".into(), name.to_owned());
    (l, value)
}

/// `/proc/stat`'s per-CPU lines, in seconds (the kernel counts in 1/100 s).
pub fn cpu(stat: &str) -> Vec<Point> {
    const MODES: [&str; 8] = [
        "user", "nice", "system", "idle", "iowait", "irq", "softirq", "steal",
    ];
    let mut out = Vec::new();
    for line in stat.lines() {
        let mut f = line.split_whitespace();
        let Some(cpu) = f.next().and_then(|c| c.strip_prefix("cpu")) else {
            continue;
        };
        if cpu.is_empty() {
            continue;
        }
        for (mode, v) in MODES.iter().zip(f) {
            if let Ok(ticks) = v.parse::<f64>() {
                out.push(point(
                    "node_cpu_seconds_total",
                    &[("cpu", cpu), ("mode", mode)],
                    ticks / 100.0,
                ));
            }
        }
    }
    out
}

/// `/proc/meminfo`, in bytes.
pub fn memory(meminfo: &str) -> Vec<Point> {
    let mut out = Vec::new();
    for line in meminfo.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        if !["MemTotal", "MemAvailable", "SwapTotal", "SwapFree"].contains(&k) {
            continue;
        }
        if let Some(kb) = rest
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<f64>().ok())
        {
            out.push(point(&format!("node_memory_{k}_bytes"), &[], kb * 1024.0));
        }
    }
    out
}

/// `/proc/net/dev`: bytes in and out per interface, but loopback and containers' veths.
pub fn network(dev: &str) -> Vec<Point> {
    let mut out = Vec::new();
    for line in dev.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name == "lo" || name.starts_with("veth") {
            continue;
        }
        let f: Vec<f64> = rest
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if f.len() >= 9 {
            out.push(point(
                "node_network_receive_bytes_total",
                &[("device", name)],
                f[0],
            ));
            out.push(point(
                "node_network_transmit_bytes_total",
                &[("device", name)],
                f[8],
            ));
        }
    }
    out
}

/// `/proc/loadavg`.
pub fn load(loadavg: &str) -> Vec<Point> {
    loadavg
        .split_whitespace()
        .take(3)
        .zip(["node_load1", "node_load5", "node_load15"])
        .filter_map(|(v, name)| v.parse().ok().map(|v| point(name, &[], v)))
        .collect()
}

/// The real filesystems in `/proc/mounts`, each device once.
pub fn filesystems(mounts: &str) -> Vec<(String, String, String)> {
    let mut seen = std::collections::BTreeSet::new();
    mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (device, mountpoint, fstype) = (f.next()?, f.next()?, f.next()?);
            (["ext4", "xfs", "btrfs", "vfat"].contains(&fstype) && seen.insert(device.to_owned()))
                .then(|| {
                    (
                        device.to_owned(),
                        mountpoint.replace("\\040", " "),
                        fstype.to_owned(),
                    )
                })
        })
        .collect()
}

/// `cpu.stat`'s `usage_usec`, in seconds.
pub fn cgroup_cpu(stat: &str) -> Option<f64> {
    stat.lines()
        .find_map(|l| l.strip_prefix("usage_usec "))
        .and_then(|n| n.trim().parse::<f64>().ok())
        .map(|us| us / 1e6)
}

/// Everything readable now.
#[cfg(target_os = "linux")]
pub fn collect() -> Vec<Point> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut out = cpu(&read("/proc/stat"));
    out.extend(memory(&read("/proc/meminfo")));
    out.extend(network(&read("/proc/net/dev")));
    out.extend(load(&read("/proc/loadavg")));
    for (device, mountpoint, fstype) in filesystems(&read("/proc/mounts")) {
        let Ok(st) = rustix::fs::statvfs(mountpoint.as_str()) else {
            continue;
        };
        let labels = [
            ("device", device.as_str()),
            ("mountpoint", mountpoint.as_str()),
            ("fstype", fstype.as_str()),
        ];
        let block = st.f_frsize as f64;
        out.push(point(
            "node_filesystem_size_bytes",
            &labels,
            st.f_blocks as f64 * block,
        ));
        out.push(point(
            "node_filesystem_avail_bytes",
            &labels,
            st.f_bavail as f64 * block,
        ));
    }
    // Each systemd service's share: what `systemctl status` shows as Memory and CPU. Template
    // instances sit one level down, in their own slice
    // (`system-postgresql.slice/postgresql@17-main.service`).
    let mut units = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/sys/fs/cgroup/system.slice") {
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".slice") {
                if let Ok(inner) = std::fs::read_dir(entry.path()) {
                    units.extend(inner.flatten().map(|e| e.path()));
                }
            } else {
                units.push(entry.path());
            }
        }
    }
    for path in units {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(service) = name.strip_suffix(".service") else {
            continue;
        };
        let mem = std::fs::read_to_string(path.join("memory.current"))
            .ok()
            .and_then(|m| m.trim().parse::<f64>().ok());
        // A service that isn't running keeps an empty cgroup only briefly; skip it.
        let Some(mem) = mem.filter(|m| *m > 0.0) else {
            continue;
        };
        out.push(point(
            "floor_service_memory_bytes",
            &[("service", service)],
            mem,
        ));
        if let Some(cpu) = std::fs::read_to_string(path.join("cpu.stat"))
            .ok()
            .as_deref()
            .and_then(cgroup_cpu)
        {
            out.push(point(
                "floor_service_cpu_seconds_total",
                &[("service", service)],
                cpu,
            ));
        }
    }
    out
}

#[cfg(not(target_os = "linux"))]
pub fn collect() -> Vec<Point> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(p: &'a [Point], name: &str, label: Option<(&str, &str)>) -> Option<&'a Point> {
        p.iter().find(|(l, _)| {
            l["__name__"] == name
                && label.is_none_or(|(k, v)| l.get(k).map(String::as_str) == Some(v))
        })
    }

    #[test]
    fn proc_files() {
        let stat = "cpu  10 0 5 100 0 0 0 0 0 0\ncpu0 250 1 120 9000 3 0 4 0 0 0\ncpu1 7 0 2 50 0 0 0 0 0 0\nintr 1 2\n";
        let p = cpu(stat);
        assert_eq!(p.len(), 16);
        assert_eq!(
            find(&p, "node_cpu_seconds_total", Some(("mode", "idle")))
                .unwrap()
                .1,
            90.0
        );

        let m = memory("MemTotal:        4015000 kB\nMemFree: 1 kB\nMemAvailable:    3000000 kB\n");
        assert_eq!(m.len(), 2);
        assert_eq!(
            find(&m, "node_memory_MemAvailable_bytes", None).unwrap().1,
            3_072_000_000.0
        );

        let dev = "Inter-|   Receive\n face |bytes packets\n    lo: 9 1 0 0 0 0 0 0 9 1 0 0 0 0 0 0\n  ens5: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\nveth1: 1 1 0 0 0 0 0 0 1 1 0 0 0 0 0 0\n";
        let n = network(dev);
        assert_eq!(n.len(), 2);
        assert_eq!(
            find(
                &n,
                "node_network_transmit_bytes_total",
                Some(("device", "ens5"))
            )
            .unwrap()
            .1,
            2000.0
        );

        assert_eq!(load("0.52 0.40 0.30 1/200 999").len(), 3);
        let fs = filesystems(
            "/dev/root / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/root /snap ext4 rw 0 0\n/dev/nvme0n1p15 /boot/efi vfat rw 0 0\n",
        );
        assert_eq!(fs.len(), 2);
        assert_eq!(cgroup_cpu("usage_usec 2500000\nuser_usec 1\n"), Some(2.5));
    }
}
