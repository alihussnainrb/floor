//! `floor whatsapp`: WhatsApp numbers linked through OpenWA: adding and linking phones (QR
//! image or pairing code), warm-up, pausing, reconnecting and removing.

use std::path::PathBuf;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::Subcommand;
use floor::api::{
    CreateWhatsappNumber, NumberLink, NumberStatus, PairingCode, PauseNumber, RequestPairingCode,
    StartWarmup, UpdateWhatsappNumber, WhatsappNumber,
};
use reqwest::Method;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum WhatsappCmd {
    /// Every number with its status and today's sends.
    Numbers {
        #[arg(long)]
        project: Option<String>,
    },
    /// Add a number; then link the phone with `floor whatsapp link`.
    Add {
        #[arg(long)]
        label: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long, default_value = "")]
        purpose: String,
        /// `primary` or `backup`.
        #[arg(long)]
        role: Option<String>,
    },
    /// Link the phone: saves the QR code as a PNG, or with --phone prints a pairing code.
    Link {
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
        id: String,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    /// Try again after reconnecting gave up.
    Reconnect {
        id: String,
    },
    /// Link the phone again after WhatsApp unlinked it.
    Relink {
        id: String,
    },
    /// Change the label, project, role or caps.
    Update {
        id: String,
        #[arg(long)]
        label: Option<String>,
        /// A project, or "" to unassign.
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        full_cap: Option<i32>,
    },
    Remove {
        id: String,
    },
}

fn describe(n: &WhatsappNumber) -> String {
    match n.status {
        NumberStatus::PendingLink => "waiting to be linked".into(),
        NumberStatus::Connected => "connected · warm-up not started".into(),
        NumberStatus::Warming => format!(
            "warming up · day {} of {}",
            n.warmup_day.unwrap_or(1),
            n.warmup_days
        ),
        NumberStatus::Active => "active".into(),
        NumberStatus::Paused => format!("paused · {}", n.paused_reason.as_deref().unwrap_or("")),
        NumberStatus::Reconnecting => format!("reconnecting · {} of 5", n.reconnect_attempts),
        NumberStatus::Disconnected => "disconnected · reconnect by hand".into(),
        NumberStatus::LoggedOut => "logged out by WhatsApp · relink".into(),
        NumberStatus::Banned => "banned".into(),
    }
}

fn show(n: &WhatsappNumber) {
    println!(
        "{} {} ({}) · {} · {} of {} today",
        n.id,
        n.phone.as_deref().unwrap_or("not linked"),
        n.label,
        describe(n),
        n.sent_today,
        n.cap_today
    );
}

pub async fn whatsapp(client: &Client, cmd: WhatsappCmd, json: bool) -> anyhow::Result<()> {
    let path = |id: &str| format!("/v1/whatsapp/numbers/{id}");
    match cmd {
        WhatsappCmd::Numbers { project } => {
            let list: Vec<WhatsappNumber> = match &project {
                Some(p) => {
                    client
                        .get(&format!("/v1/projects/{p}/whatsapp/numbers"))
                        .await?
                }
                None => client.get("/v1/whatsapp/numbers").await?,
            };
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|n| {
                    [
                        n.id.to_string(),
                        n.phone.clone().unwrap_or_else(|| "—".into()),
                        n.label.clone(),
                        format!(
                            "{}{}",
                            n.project.as_deref().unwrap_or("not assigned"),
                            if n.role == "backup" { " · backup" } else { "" }
                        ),
                        describe(n),
                        format!("{} of {}", n.sent_today, n.cap_today),
                    ]
                })
                .collect();
            print_table(
                ["ID", "NUMBER", "LABEL", "PROJECT", "STATUS", "TODAY"],
                &rows,
            );
        }
        WhatsappCmd::Add {
            label,
            project,
            purpose,
            role,
        } => {
            let n: WhatsappNumber = client
                .call(
                    Method::POST,
                    "/v1/whatsapp/numbers",
                    &CreateWhatsappNumber {
                        label,
                        project,
                        purpose,
                        role,
                    },
                )
                .await?;
            if json {
                return print_json(&n);
            }
            show(&n);
            println!("Next: floor whatsapp link {}", n.id);
        }
        WhatsappCmd::Link { id, qr_file, phone } => {
            if let Some(phone) = phone {
                let c: PairingCode = client
                    .call(
                        Method::POST,
                        &format!("{}/pairing-code", path(&id)),
                        &RequestPairingCode { phone },
                    )
                    .await?;
                println!("On the phone: WhatsApp → Settings → Linked devices → Link a device →");
                println!(
                    "\"Link with phone number instead\", then type {}-{}",
                    &c.code[..4.min(c.code.len())],
                    &c.code[4.min(c.code.len())..]
                );
                return Ok(());
            }
            let l: NumberLink = client.get(&format!("{}/link", path(&id))).await?;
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
                        "It changes every ~20 s; run this again for a fresh one. The console shows it live."
                    );
                }
                None => println!(
                    "No code to scan: {:?} ({}){}",
                    l.status,
                    l.link_status,
                    l.phone
                        .map(|p| format!(", linked as {p}"))
                        .unwrap_or_default()
                ),
            }
        }
        WhatsappCmd::Warmup {
            id,
            start,
            any_hour,
        } => {
            let n: WhatsappNumber = client
                .call(
                    Method::POST,
                    &format!("{}/warmup", path(&id)),
                    &StartWarmup {
                        start: Some(start),
                        quiet_hours: Some(!any_hour),
                        pause_on_failures: None,
                        role: None,
                    },
                )
                .await?;
            show(&n);
        }
        WhatsappCmd::SkipWarmup { id } => show(
            &client
                .post_empty(&format!("{}/skip-warmup", path(&id)))
                .await?,
        ),
        WhatsappCmd::Pause { id } => show(
            &client
                .call(
                    Method::POST,
                    &format!("{}/pause", path(&id)),
                    &PauseNumber { paused: true },
                )
                .await?,
        ),
        WhatsappCmd::Resume { id } => show(
            &client
                .call(
                    Method::POST,
                    &format!("{}/pause", path(&id)),
                    &PauseNumber { paused: false },
                )
                .await?,
        ),
        WhatsappCmd::Reconnect { id } => show(
            &client
                .post_empty(&format!("{}/reconnect", path(&id)))
                .await?,
        ),
        WhatsappCmd::Relink { id } => {
            show(&client.post_empty(&format!("{}/relink", path(&id))).await?)
        }
        WhatsappCmd::Update {
            id,
            label,
            project,
            role,
            full_cap,
        } => {
            let n: WhatsappNumber = client
                .call(
                    Method::PATCH,
                    &path(&id),
                    &UpdateWhatsappNumber {
                        label,
                        project,
                        role,
                        full_cap,
                        ..Default::default()
                    },
                )
                .await?;
            show(&n);
        }
        WhatsappCmd::Remove { id } => {
            client
                .no_content::<()>(Method::DELETE, &path(&id), None)
                .await?;
            println!("Removed {id} (logged out of WhatsApp)");
        }
    }
    Ok(())
}
