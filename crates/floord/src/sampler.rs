//! Every 30 s: floord's own metrics, the platform's state (device last-seen times, camera
//! bitrates, the last good backup) and the machine, written to floord's metrics store for alerts
//! and charts. A device that goes away simply stops appearing.

use std::fmt::Write as _;
use std::time::Duration;

use floor::api::{CameraStatus, DeviceStatus, NumberStatus};
use metrics_exporter_prometheus::PrometheusHandle;

pub struct Sources {
    pub ops: floor_ops::OpsState,
    pub metrics: PrometheusHandle,
    pub db: sqlx::PgPool,
    pub notify: floor_notify::NotifyState,
    pub media: Option<floor_media::MediaState>,
    pub data: floor_data::DataState,
}

fn esc(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn line(out: &mut String, name: &str, labels: &[(&str, &str)], value: f64) {
    let l: Vec<String> = labels
        .iter()
        .map(|(k, v)| format!("{k}=\"{}\"", esc(v)))
        .collect();
    let _ = writeln!(out, "{name}{{{}}} {value}", l.join(","));
}

fn help(out: &mut String, name: &str, text: &str) {
    let _ = writeln!(out, "# HELP {name} {text}\n# TYPE {name} gauge");
}

fn snake<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

async fn sample(src: &Sources) -> String {
    let mut out = String::new();

    match floor_devices::registry::list(&src.db, None, Some("active")).await {
        Ok(devices) => {
            // Coming back from an update or an outage, floord hasn't heard from anyone for as long
            // as it was away. Counting that as silence would report the whole fleet offline.
            let away = src
                .ops
                .tsdb
                .away(time::OffsetDateTime::now_utc())
                .await
                .unwrap_or_default();
            help(
                &mut out,
                "floor_device_last_seen_timestamp_seconds",
                "When an approved device last reported (unix seconds), later by any time floord was away since.",
            );
            for d in devices.iter().filter(|d| d.status == DeviceStatus::Active) {
                if let Some(t) = d.last_seen_at {
                    line(
                        &mut out,
                        "floor_device_last_seen_timestamp_seconds",
                        &[
                            ("project", &d.project),
                            ("device", &d.hardware_id),
                            ("kind", &d.kind),
                        ],
                        floor_ops::tsdb::heard_since(t, &away).unix_timestamp() as f64,
                    );
                }
            }
            help(
                &mut out,
                "floor_devices",
                "Approved devices by project and whether they're online.",
            );
            let mut counts = std::collections::BTreeMap::<(String, bool), u64>::new();
            for d in devices.iter().filter(|d| d.status == DeviceStatus::Active) {
                *counts.entry((d.project.clone(), d.online)).or_default() += 1;
            }
            for ((project, online), n) in counts {
                line(
                    &mut out,
                    "floor_devices",
                    &[
                        ("project", &project),
                        ("state", if online { "online" } else { "offline" }),
                    ],
                    n as f64,
                );
            }
        }
        Err(e) => tracing::debug!(error = %e, "sampling devices failed"),
    }

    match floor_gateway::own::troubled(&src.db).await {
        Ok((failing, away)) => {
            for (name, text, which) in [
                (
                    "floor_certificate_failing",
                    "1 while the certificate of a project's hostname can't be had or renewed.",
                    failing,
                ),
                (
                    "floor_domain_away",
                    "1 while a project's own domain, which pointed at Floor, doesn't.",
                    away,
                ),
            ] {
                help(&mut out, name, text);
                for (project, hostname) in &which {
                    line(
                        &mut out,
                        name,
                        &[("project", project), ("hostname", hostname)],
                        1.0,
                    );
                }
            }
        }
        Err(e) => tracing::debug!(error = %e, "sampling domains failed"),
    }

    if src.notify.whatsapp_on() {
        match floor_notify::whatsapp::all(&src.notify).await {
            Ok(numbers) => {
                help(
                    &mut out,
                    "floor_whatsapp_number_connected",
                    "1 while Meta says a WhatsApp number can send, 0 when it's restricted or Floor can't reach it.",
                );
                for (project, label, n) in numbers
                    .iter()
                    .filter(|(_, _, n)| n.status != NumberStatus::Pending)
                {
                    let connected =
                        matches!(n.status, NumberStatus::Connected | NumberStatus::Flagged);
                    line(
                        &mut out,
                        "floor_whatsapp_number_connected",
                        &[
                            ("project", project),
                            ("number", n.display_phone_number.as_deref().unwrap_or("")),
                            ("label", label),
                            ("status", &snake(&n.status).replace('_', " ")),
                        ],
                        if connected { 1.0 } else { 0.0 },
                    );
                }
            }
            Err(e) => tracing::debug!(error = %e, "sampling WhatsApp numbers failed"),
        }
    }

    if let Some(media) = &src.media {
        match floor_media::cameras::list(media, None).await {
            Ok(cameras) => {
                help(
                    &mut out,
                    "floor_camera_bitrate_kbps",
                    "What a publishing camera pushes.",
                );
                for c in &cameras {
                    if matches!(c.status, CameraStatus::Live | CameraStatus::Weak)
                        && let Some(k) = c.bitrate_kbps
                    {
                        line(
                            &mut out,
                            "floor_camera_bitrate_kbps",
                            &[("project", &c.project), ("camera", &c.name)],
                            k as f64,
                        );
                    }
                }
                help(&mut out, "floor_cameras", "Cameras by status.");
                let mut counts = std::collections::BTreeMap::<(String, String), u64>::new();
                for c in &cameras {
                    *counts
                        .entry((c.project.clone(), snake(&c.status)))
                        .or_default() += 1;
                }
                for ((project, status), n) in counts {
                    line(
                        &mut out,
                        "floor_cameras",
                        &[("project", &project), ("status", &status)],
                        n as f64,
                    );
                }
            }
            Err(e) => tracing::debug!(error = %e, "sampling cameras failed"),
        }
    }

    match floor_data::backups::status(&src.data).await {
        Ok(b) if b.configured => {
            if let Some(newest) = b.backups.iter().map(|x| x.finished_at).max() {
                help(
                    &mut out,
                    "floor_backup_last_success_timestamp_seconds",
                    "When the newest backup finished (unix seconds).",
                );
                line(
                    &mut out,
                    "floor_backup_last_success_timestamp_seconds",
                    &[],
                    newest.unix_timestamp() as f64,
                );
            }
            // Postgres keeps what it can't ship on its own disk, 16 MB a segment, until it can.
            if let Some(a) = b.archiving.filter(|a| a.enabled) {
                let failing = a.last_failed_at > a.last_archived_at;
                help(
                    &mut out,
                    "floor_backup_wal_failing",
                    "1 while Postgres can't ship its change log to the backups.",
                );
                line(
                    &mut out,
                    "floor_backup_wal_failing",
                    &[],
                    f64::from(u8::from(failing)),
                );
            }
            if let Some(f) = b.files {
                help(
                    &mut out,
                    "floor_files_backup_failing",
                    "1 while the projects' files aren't being copied off the server.",
                );
                line(
                    &mut out,
                    "floor_files_backup_failing",
                    &[],
                    f64::from(u8::from(!f.ok)),
                );
            }
        }
        Ok(_) => {}
        Err(e) => tracing::debug!(error = %e, "sampling backups failed"),
    }
    out
}

pub fn spawn(src: Sources) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut failing = false;
        loop {
            tick.tick().await;
            src.metrics.run_upkeep();
            let mut text = src.metrics.render();
            text.push_str(&sample(&src).await);
            match src.ops.record_metrics(&text).await {
                Ok(()) => failing = false,
                Err(e) if !failing => {
                    tracing::warn!(error = %e, "writing metrics failed");
                    failing = true;
                }
                Err(_) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_escape_labels() {
        let mut out = String::new();
        line(&mut out, "m", &[("a", "x\"y")], 1.0);
        assert_eq!(out, "m{a=\"x\\\"y\"} 1\n");
    }
}
