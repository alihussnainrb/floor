//! `floor providers whatsapp`: a WhatsApp number's phone link (QR image or pairing code),
//! warm-up, limits, pausing, reconnecting and relinking. The number itself is a provider: add it
//! with `floor providers add <project> openwa --name "Gate desk"`.

use std::path::PathBuf;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::Subcommand;
use floor::api::{
    NumberLink, NumberStatus, PairingCode, PauseNumber, RequestPairingCode, StartWarmup,
    UpdateWhatsappNumber, WhatsappNumber,
};
use reqwest::Method;

use crate::client::Client;
use crate::print_json;

#[derive(Subcommand)]
pub enum WhatsappCmd {
    /// The number's link, warm-up and today's sends.
    Show {
        project: String,
        id: String,
    },
    /// Link the phone: saves the QR code as a PNG, or with --phone prints a pairing code.
    Link {
        project: String,
        id: String,
        /// Where to save the QR code.
        #[arg(long, default_value = "whatsapp-qr.png")]
        qr_file: PathBuf,
        /// Link by pairing code instead: the number on the SIM.
        #[arg(long)]
        phone: Option<String>,
    },
    /// Start the 14-day warm-up.
    Warmup {
        project: String,
        id: String,
        /// `midnight` (tonight, Pakistan time) or `now`.
        #[arg(long, default_value = "midnight")]
        start: String,
        /// Send around the clock instead of 08:00 to 22:00.
        #[arg(long)]
        any_hour: bool,
    },
    /// Send at the full cap straight away (more likely to get the number flagged).
    SkipWarmup {
        project: String,
        id: String,
    },
    /// The daily cap once warmed up, quiet hours, and pausing after failures.
    Limits {
        project: String,
        id: String,
        #[arg(long)]
        cap: Option<i32>,
        /// `on` (08:00 to 22:00 Pakistan time) or `off`.
        #[arg(long)]
        quiet_hours: Option<String>,
        /// `on` or `off`: pause when more than 2% of a day's sends fail.
        #[arg(long)]
        pause_on_failures: Option<String>,
    },
    Pause {
        project: String,
        id: String,
    },
    Resume {
        project: String,
        id: String,
    },
    /// Try again after reconnecting gave up.
    Reconnect {
        project: String,
        id: String,
    },
    /// Link the phone again after WhatsApp unlinked it.
    Relink {
        project: String,
        id: String,
    },
}

fn on_off(v: Option<String>, what: &str) -> anyhow::Result<Option<bool>> {
    v.map(|v| match v.as_str() {
        "on" | "true" | "yes" => Ok(true),
        "off" | "false" | "no" => Ok(false),
        _ => anyhow::bail!("{what} is on or off"),
    })
    .transpose()
}

fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
        .replace('_', " ")
}

fn show(n: &WhatsappNumber) {
    println!(
        "{} · {}",
        n.phone.as_deref().unwrap_or("not linked"),
        word(&n.status)
    );
    if let Some(day) = n.warmup_day {
        println!("  warm-up day {day} of {}", n.warmup_days);
    }
    println!(
        "  today {} of {} (full cap {}), quiet hours {}",
        n.sent_today,
        n.cap_today,
        n.full_cap,
        if n.quiet_hours { "on" } else { "off" }
    );
    println!(
        "  7 days: {} sent, {} delivered, {} replies, {} failed",
        n.sent_7d, n.delivered_7d, n.replies_7d, n.failed_7d
    );
    if let Some(r) = &n.paused_reason
        && n.status == NumberStatus::Paused
    {
        println!("  {r}");
    }
    if let Some(e) = &n.last_error {
        println!("  last error: {e}");
    }
}

pub async fn whatsapp(client: &Client, cmd: WhatsappCmd, json: bool) -> anyhow::Result<()> {
    let path = |p: &str, id: &str| format!("/v1/projects/{p}/messaging/providers/{id}/whatsapp");
    let n: WhatsappNumber = match cmd {
        WhatsappCmd::Show { project, id } => client.get(&path(&project, &id)).await?,
        WhatsappCmd::Link {
            project,
            id,
            qr_file,
            phone,
        } => {
            if let Some(phone) = phone {
                let c: PairingCode = client
                    .call(
                        Method::POST,
                        &format!("{}/pairing-code", path(&project, &id)),
                        &RequestPairingCode { phone },
                    )
                    .await?;
                if json {
                    return print_json(&c);
                }
                println!("On the phone: WhatsApp → Settings → Linked devices → Link a device →");
                println!(
                    "\"Link with phone number instead\", then type {}-{}",
                    &c.code[..4.min(c.code.len())],
                    &c.code[4.min(c.code.len())..]
                );
                return Ok(());
            }
            let l: NumberLink = client.get(&format!("{}/link", path(&project, &id))).await?;
            if json {
                return print_json(&l);
            }
            match &l.qr {
                Some(url) => {
                    let data = url
                        .split_once("base64,")
                        .map(|(_, d)| d)
                        .context("unexpected QR format")?;
                    std::fs::write(&qr_file, STANDARD.decode(data)?)
                        .with_context(|| format!("writing {}", qr_file.display()))?;
                    println!(
                        "Saved the QR code to {}. Scan it from WhatsApp → Settings → Linked devices.",
                        qr_file.display()
                    );
                    println!(
                        "It changes every minute or so: run this again for a fresh one. Then: floor providers whatsapp warmup {project} {id}"
                    );
                }
                None => println!(
                    "{} ({}){}",
                    word(&l.status),
                    l.link_status,
                    l.phone
                        .as_deref()
                        .map(|p| format!(", linked as {p}"))
                        .unwrap_or_default()
                ),
            }
            return Ok(());
        }
        WhatsappCmd::Warmup {
            project,
            id,
            start,
            any_hour,
        } => {
            client
                .call(
                    Method::POST,
                    &format!("{}/warmup", path(&project, &id)),
                    &StartWarmup {
                        start: Some(start),
                        quiet_hours: any_hour.then_some(false),
                        pause_on_failures: None,
                    },
                )
                .await?
        }
        WhatsappCmd::SkipWarmup { project, id } => {
            client
                .post_empty(&format!("{}/skip-warmup", path(&project, &id)))
                .await?
        }
        WhatsappCmd::Limits {
            project,
            id,
            cap,
            quiet_hours,
            pause_on_failures,
        } => {
            client
                .call(
                    Method::PATCH,
                    &path(&project, &id),
                    &UpdateWhatsappNumber {
                        full_cap: cap,
                        quiet_hours: on_off(quiet_hours, "--quiet-hours")?,
                        pause_on_failures: on_off(pause_on_failures, "--pause-on-failures")?,
                    },
                )
                .await?
        }
        WhatsappCmd::Pause { project, id } => {
            client
                .call(
                    Method::POST,
                    &format!("{}/pause", path(&project, &id)),
                    &PauseNumber { paused: true },
                )
                .await?
        }
        WhatsappCmd::Resume { project, id } => {
            client
                .call(
                    Method::POST,
                    &format!("{}/pause", path(&project, &id)),
                    &PauseNumber { paused: false },
                )
                .await?
        }
        WhatsappCmd::Reconnect { project, id } => {
            client
                .post_empty(&format!("{}/reconnect", path(&project, &id)))
                .await?
        }
        WhatsappCmd::Relink { project, id } => {
            client
                .post_empty(&format!("{}/relink", path(&project, &id)))
                .await?
        }
    };
    if json {
        return print_json(&n);
    }
    show(&n);
    Ok(())
}
