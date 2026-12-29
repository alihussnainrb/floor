//! `floor backups`: the Postgres server's pgBackRest backups, and restore-drill results.

use clap::Subcommand;
use floor::api::{BackupRun, BackupStatus, ReportDrill, RestoreDrill, StartBackup};
use reqwest::Method;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum BackupsCmd {
    /// Backups, WAL archiving, the restore window and recent drills.
    Status,
    /// Take a backup now (in the background).
    Now {
        /// A full backup instead of a differential one.
        #[arg(long)]
        full: bool,
    },
    /// Record a restore drill's result (deploy/backup/restore-drill.sh calls this).
    DrillReport {
        /// `true` or `false`.
        #[arg(long, action = clap::ArgAction::Set)]
        ok: bool,
        #[arg(long)]
        duration: i64,
        #[arg(long)]
        backup: Option<String>,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        notes: Option<String>,
    },
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

fn mb(b: i64) -> String {
    format!("{:.1} MB", b as f64 / 1e6)
}

pub async fn backups(client: &Client, cmd: BackupsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        BackupsCmd::Status => {
            let s: BackupStatus = client.get("/v1/admin/backups").await?;
            if json {
                return print_json(&s);
            }
            if !s.configured {
                println!("Backups are off: floord has no data.backups settings");
                return Ok(());
            }
            println!("Repository   {}", s.repository);
            if s.off_server == Some(false) {
                println!(
                    "             ON THE SERVER'S OWN DISK: losing it loses the backups too \
                     (sudo floor-backups s3, on the server)"
                );
            }
            println!(
                "Status       {}",
                match (&s.ok, &s.error) {
                    (true, None) => "ok".to_owned(),
                    (_, Some(e)) => e.clone(),
                    (false, None) => "not ok".to_owned(),
                }
            );
            if let Some(a) = &s.archiving {
                println!(
                    "WAL          {}{}",
                    a.last_archived_at
                        .map_or("nothing shipped yet".to_owned(), |t| format!(
                            "last shipped {}",
                            when(t)
                        )),
                    if a.failed_count > 0 {
                        format!(
                            " · {} failures, last {}",
                            a.failed_count,
                            a.last_failed_at.map(when).unwrap_or_default()
                        )
                    } else {
                        String::new()
                    }
                );
            }
            if let Some(from) = s.restore_from {
                println!("Restore to   any point since {}", when(from));
            }
            println!(
                "Files        {}",
                match &s.files {
                    None => "not copied off the server".to_owned(),
                    Some(f) => [
                        f.complete_at.map(|t| format!(
                            "{} copied as of {}",
                            f.files.unwrap_or(0),
                            when(t)
                        )),
                        f.copied.map(|n| format!("being copied now, {n} so far")),
                        f.error.clone(),
                    ]
                    .into_iter()
                    .flatten()
                    .reduce(|a, b| format!("{a} · {b}"))
                    .unwrap_or_else(|| "the first copy starts soon".to_owned()),
                }
            );
            if let Some(r) = &s.running {
                println!(
                    "Running      {} backup since {}",
                    r.kind,
                    when(r.started_at)
                );
            }
            if let Some(next) = s.next_run_at {
                println!("Next backup  {}", when(next));
            }
            println!();
            let rows: Vec<[String; 5]> = s
                .backups
                .iter()
                .map(|b| {
                    [
                        b.label.clone(),
                        b.kind.clone(),
                        when(b.finished_at),
                        mb(b.database_bytes),
                        mb(b.stored_bytes),
                    ]
                })
                .collect();
            print_table(["BACKUP", "KIND", "FINISHED", "DATA", "STORED"], &rows);
            if !s.drills.is_empty() {
                println!();
                let rows: Vec<[String; 4]> = s
                    .drills
                    .iter()
                    .map(|d| {
                        [
                            when(d.at),
                            if d.ok {
                                "passed".into()
                            } else {
                                "FAILED".into()
                            },
                            format!("{} s · {}", d.duration_secs, d.target),
                            d.notes.clone().unwrap_or_default(),
                        ]
                    })
                    .collect();
                print_table(["DRILL", "RESULT", "TOOK", "NOTES"], &rows);
            }
        }
        BackupsCmd::Now { full } => {
            let run: BackupRun = client
                .call(
                    Method::POST,
                    "/v1/admin/backups",
                    &StartBackup {
                        kind: full.then(|| "full".to_owned()),
                    },
                )
                .await?;
            if json {
                return print_json(&run);
            }
            println!(
                "Started a {} backup; follow it with `floor backups status`",
                run.kind
            );
        }
        BackupsCmd::DrillReport {
            ok,
            duration,
            backup,
            target,
            notes,
        } => {
            let d: RestoreDrill = client
                .call(
                    Method::POST,
                    "/v1/admin/backups/drills",
                    &ReportDrill {
                        ok,
                        duration_secs: duration,
                        backup_label: backup,
                        target,
                        notes,
                    },
                )
                .await?;
            if json {
                return print_json(&d);
            }
            println!("Recorded the drill in Floor");
        }
    }
    Ok(())
}
