//! `floor media`: cameras, viewer leases, snapshots and recordings.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Subcommand;
use floor::api::{
    Camera, CameraStatus, CreateCamera, CreateLease, MediaOverview, Recording, UpdateCamera,
    ViewerLease,
};
use reqwest::Method;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum MediaCmd {
    /// MediaMTX, cameras live, viewers, recordings.
    Status,
    /// Cameras, of one project or all.
    Cameras {
        #[arg(long)]
        project: Option<String>,
    },
    /// Add a camera: a stream a device pushes to <project>/<device>/<stream>.
    Add {
        project: String,
        name: String,
        #[arg(long)]
        device: String,
        #[arg(long)]
        stream: String,
        #[arg(long, default_value = "")]
        label: String,
        /// Push all the time, not only while watched.
        #[arg(long)]
        always_on: bool,
        /// Keep recordings (implies pushing all the time).
        #[arg(long)]
        record: bool,
        #[arg(long)]
        record_days: Option<i32>,
    },
    /// Change a camera.
    Set {
        project: String,
        name: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long, action = clap::ArgAction::Set)]
        on_demand: Option<bool>,
        #[arg(long, action = clap::ArgAction::Set)]
        record: Option<bool>,
        #[arg(long)]
        record_days: Option<i32>,
    },
    Remove {
        project: String,
        name: String,
    },
    /// Open a viewer lease and keep renewing it: prints the WHEP URLs and viewer token.
    Watch {
        project: String,
        cameras: Vec<String>,
        #[arg(long, default_value = "floor CLI")]
        viewer: String,
        /// Stop after this many seconds (default: until Ctrl-C).
        #[arg(long = "for")]
        for_secs: Option<u64>,
    },
    /// Open viewer leases.
    Leases {
        #[arg(long)]
        project: Option<String>,
    },
    /// End a lease (pinned ones too).
    End {
        project: String,
        lease: String,
    },
    /// Save a JPEG of the camera now.
    Snapshot {
        project: String,
        name: String,
        #[arg(long, short, default_value = "snapshot.jpg")]
        output: PathBuf,
    },
    /// Recorded segments, newest first, with download links.
    Recordings {
        project: String,
        name: String,
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
}

fn status(c: &Camera) -> String {
    match c.status {
        CameraStatus::Live => format!(
            "live{}",
            c.bitrate_kbps
                .map(|k| format!(" · {k} kbps"))
                .unwrap_or_default()
        ),
        CameraStatus::Weak => format!("weak · {} kbps", c.bitrate_kbps.unwrap_or(0)),
        CameraStatus::Starting => "starting".into(),
        CameraStatus::Offline => "offline (asked to push, nothing arrives)".into(),
        CameraStatus::Idle => "idle".into(),
    }
}

fn print_lease(l: &ViewerLease) {
    println!(
        "Lease {} for {} ({}){}",
        l.id,
        l.viewer,
        l.held_by,
        if l.pinned { ", pinned" } else { "" }
    );
    for c in &l.cameras {
        println!("  {:<16} {}", c.name, c.whep_url);
    }
}

pub async fn media(client: &Client, cmd: MediaCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        MediaCmd::Status => {
            let o: MediaOverview = client.get("/v1/admin/media").await?;
            if json {
                return print_json(&o);
            }
            println!(
                "MediaMTX  {}",
                if o.mediamtx {
                    "answering"
                } else {
                    "not answering"
                }
            );
            println!(
                "Cameras   {} · {} live, {} weak, {} idle, {} offline",
                o.cameras, o.live, o.weak, o.idle, o.offline
            );
            println!(
                "Viewers   {} watching, {} leases · in {} kbps",
                o.readers, o.leases, o.in_kbps
            );
            println!(
                "Recording {} cameras · {} MB kept",
                o.recording,
                o.recordings_bytes / (1024 * 1024)
            );
        }
        MediaCmd::Cameras { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/media/cameras"),
                None => "/v1/admin/media/cameras".into(),
            };
            let list: Vec<Camera> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|c| {
                    [
                        c.project.clone(),
                        c.name.clone(),
                        c.path.clone(),
                        match (c.record, c.on_demand) {
                            (true, _) => format!("records {} d", c.record_days),
                            (false, true) => "on demand".into(),
                            (false, false) => "always on".into(),
                        },
                        status(c),
                        format!("{} watching · {} leases", c.readers, c.leases),
                    ]
                })
                .collect();
            print_table(
                ["PROJECT", "CAMERA", "PATH", "MODE", "STATUS", "VIEWERS"],
                &rows,
            );
        }
        MediaCmd::Add {
            project,
            name,
            device,
            stream,
            label,
            always_on,
            record,
            record_days,
        } => {
            let c: Camera = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/media/cameras"),
                    &CreateCamera {
                        name,
                        label,
                        device,
                        stream,
                        on_demand: !always_on,
                        record,
                        record_days,
                    },
                )
                .await?;
            if json {
                return print_json(&c);
            }
            println!("{}/{} at {} — {}", c.project, c.name, c.path, status(&c));
        }
        MediaCmd::Set {
            project,
            name,
            label,
            on_demand,
            record,
            record_days,
        } => {
            let c: Camera = client
                .call(
                    Method::PATCH,
                    &format!("/v1/projects/{project}/media/cameras/{name}"),
                    &UpdateCamera {
                        label,
                        on_demand,
                        record,
                        record_days,
                    },
                )
                .await?;
            if json {
                return print_json(&c);
            }
            println!("{}/{} — {}", c.project, c.name, status(&c));
        }
        MediaCmd::Remove { project, name } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/media/cameras/{name}"),
                    None,
                )
                .await?;
            println!("Removed {project}/{name}");
        }
        MediaCmd::Watch {
            project,
            cameras,
            viewer,
            for_secs,
        } => {
            let lease: ViewerLease = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/media/leases"),
                    &CreateLease {
                        cameras,
                        viewer,
                        pinned: false,
                    },
                )
                .await?;
            if json {
                print_json(&lease)?;
            } else {
                print_lease(&lease);
                println!(
                    "Viewer token (WHEP: Authorization: Bearer …):\n{}",
                    lease.token
                );
                println!(
                    "Renewing every {} s; Ctrl-C ends the lease.",
                    lease.renew_every_secs
                );
            }
            let renew = format!("/v1/projects/{project}/media/leases/{}/renew", lease.id);
            let stop = async {
                match for_secs {
                    Some(s) => tokio::time::sleep(Duration::from_secs(s)).await,
                    None => {
                        let _ = tokio::signal::ctrl_c().await;
                    }
                }
            };
            tokio::pin!(stop);
            let mut tick =
                tokio::time::interval(Duration::from_secs(lease.renew_every_secs.max(5)));
            tick.tick().await;
            loop {
                tokio::select! {
                    () = &mut stop => break,
                    _ = tick.tick() => {
                        let _: ViewerLease = client.post_empty(&renew).await?;
                    }
                }
            }
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/media/leases/{}", lease.id),
                    None,
                )
                .await?;
            if !json {
                println!(
                    "Lease ended; the cameras stop pushing in 30 s unless someone else watches."
                );
            }
        }
        MediaCmd::Leases { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/media/leases"),
                None => "/v1/admin/media/leases".into(),
            };
            let list: Vec<ViewerLease> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|l| {
                    [
                        l.id.to_string(),
                        format!("{} · {}", l.project, l.viewer),
                        l.held_by.clone(),
                        l.cameras
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                        match l.expires_at {
                            Some(t) => format!("until {}", t.format(&Rfc3339).unwrap_or_default()),
                            None => "pinned".into(),
                        },
                    ]
                })
                .collect();
            print_table(["LEASE", "VIEWER", "HELD BY", "CAMERAS", "EXPIRES"], &rows);
        }
        MediaCmd::End { project, lease } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/media/leases/{lease}"),
                    None,
                )
                .await?;
            println!("Ended {lease}");
        }
        MediaCmd::Snapshot {
            project,
            name,
            output,
        } => {
            let (jpeg, _) = client
                .bytes(
                    Method::GET,
                    &format!("/v1/projects/{project}/media/cameras/{name}/snapshot"),
                    None,
                )
                .await?;
            std::fs::write(&output, &jpeg)
                .with_context(|| format!("writing {}", output.display()))?;
            println!("Saved {} ({} KB)", output.display(), jpeg.len() / 1024);
        }
        MediaCmd::Recordings {
            project,
            name,
            limit,
        } => {
            let list: Vec<Recording> = client
                .get(&format!(
                    "/v1/projects/{project}/media/cameras/{name}/recordings?limit={limit}"
                ))
                .await?;
            if json {
                return print_json(&list);
            }
            for r in &list {
                println!(
                    "{}  {:>6} KB  {}",
                    r.started_at.format(&Rfc3339).unwrap_or_default(),
                    r.size_bytes / 1024,
                    r.url.as_deref().unwrap_or(&r.key)
                );
            }
        }
    }
    Ok(())
}
