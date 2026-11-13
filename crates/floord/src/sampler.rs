//! Platform state as metrics, for alerts and charts: device last-seen times, WhatsApp number
//! sessions, camera bitrates and the last good backup. Sampled every 30 s from the modules and
//! rendered as Prometheus text next to floord's own metrics, so a device or number that goes
//! away simply stops appearing.

use std::fmt::Write as _;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use floor_api::{CameraStatus, DeviceStatus, NumberStatus};

#[derive(Clone)]
pub struct Sampler {
    pub text: Arc<RwLock<String>>,
}

pub struct Sources {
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
            help(
                &mut out,
                "floor_device_last_seen_timestamp_seconds",
                "When an approved device last reported (unix seconds).",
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
                        t.unix_timestamp() as f64,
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

    match floor_notify::whatsapp::list(&src.notify, None).await {
        Ok(numbers) => {
            help(
                &mut out,
                "floor_whatsapp_number_connected",
                "1 while a linked WhatsApp number has its session, 0 when it dropped.",
            );
            for n in numbers
                .iter()
                .filter(|n| n.status != NumberStatus::PendingLink)
            {
                let connected = !matches!(
                    n.status,
                    NumberStatus::Reconnecting
                        | NumberStatus::Disconnected
                        | NumberStatus::LoggedOut
                );
                line(
                    &mut out,
                    "floor_whatsapp_number_connected",
                    &[
                        ("project", n.project.as_deref().unwrap_or("")),
                        ("number", n.phone.as_deref().unwrap_or("")),
                        ("label", &n.label),
                        ("status", &snake(&n.status).replace('_', " ")),
                    ],
                    if connected { 1.0 } else { 0.0 },
                );
            }
        }
        Err(e) => tracing::debug!(error = %e, "sampling WhatsApp numbers failed"),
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
        }
        Ok(_) => {}
        Err(e) => tracing::debug!(error = %e, "sampling backups failed"),
    }
    out
}

pub fn spawn(src: Sources) -> Sampler {
    let sampler = Sampler {
        text: Arc::new(RwLock::new(String::new())),
    };
    let text = sampler.text.clone();
    tokio::spawn(async move {
        loop {
            let s = sample(&src).await;
            if let Ok(mut t) = text.write() {
                *t = s;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
    sampler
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
