//! `floor releases`: signing keys, uploading signed firmware and edge models, and rolling them
//! out in rings.

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, bail};
use base64::Engine;
use clap::{Subcommand, ValueEnum};
use floor::api::{
    AddSigningKey, CreateRelease, CreatedRelease, PauseRollout, Release, ReleaseDetail,
    ReleaseKind, ReleaseStatus, Rollout, RolloutState, SigningKey, StartRollout,
};
use reqwest::Method;
use sha2::{Digest, Sha256};
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Clone, Copy, ValueEnum)]
pub enum Kind {
    Firmware,
    Model,
}

#[derive(Subcommand)]
pub enum KeysCmd {
    List {
        project: String,
    },
    /// Register a P-256 public key (PEM) that signs this project's releases.
    Add {
        project: String,
        name: String,
        public_key: PathBuf,
    },
    /// Stop accepting new releases signed with it.
    Revoke {
        project: String,
        name: String,
    },
}

#[derive(Subcommand)]
pub enum ReleasesCmd {
    /// Releases of one project, or all.
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// One release: rollout, devices and timeline. RELEASE is an id or target@version.
    Show {
        project: String,
        release: String,
    },
    /// Announce, upload and verify a signed file.
    Upload {
        project: String,
        /// The device type, e.g. sl-gateway.
        target: String,
        version: String,
        file: PathBuf,
        /// The signature: `openssl dgst -sha256 -sign key.pem -out file.sig file`.
        #[arg(long)]
        sig: PathBuf,
        #[arg(long, value_enum, default_value = "firmware")]
        kind: Kind,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long, default_value = "")]
        notes: String,
    },
    /// Start rolling a verified release out.
    Rollout {
        project: String,
        release: String,
        /// Cumulative percentages, e.g. 5,25,100.
        #[arg(long, value_delimiter = ',')]
        rings: Option<Vec<i32>>,
        /// Minutes to wait after a ring before the next.
        #[arg(long)]
        soak: Option<i32>,
        /// Pause at this failure percentage.
        #[arg(long)]
        fail: Option<i32>,
        /// Minutes a device has to report the new version.
        #[arg(long)]
        install: Option<i32>,
        /// Only these devices; repeat for several.
        #[arg(long = "device")]
        devices: Option<Vec<String>>,
    },
    Pause {
        project: String,
        release: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    Resume {
        project: String,
        release: String,
    },
    /// Stop the rollout for good.
    Abort {
        project: String,
        release: String,
    },
    /// Skip the soak and offer it to everyone left.
    Advance {
        project: String,
        release: String,
    },
    /// Delete a release that isn't rolling out.
    Remove {
        project: String,
        release: String,
    },
    /// Signing keys.
    #[command(subcommand)]
    Keys(KeysCmd),
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

/// An id, or `target@version`.
async fn resolve(client: &Client, project: &str, r: &str) -> anyhow::Result<String> {
    if uuid::Uuid::parse_str(r).is_ok() {
        return Ok(r.to_owned());
    }
    let Some((target, version)) = r.split_once('@') else {
        bail!("give a release id or target@version");
    };
    let list: Vec<Release> = client
        .get(&format!("/v1/projects/{project}/releases"))
        .await?;
    list.into_iter()
        .find(|x| x.target == target && x.version == version)
        .map(|x| x.id.to_string())
        .with_context(|| format!("{project} has no release {r}"))
}

fn rollout_line(r: &Rollout) -> String {
    let state = match r.state {
        RolloutState::Rolling => format!("ring {} of {}", r.ring, r.rings.len()),
        RolloutState::Paused => format!(
            "paused: {}",
            r.paused_reason.as_deref().unwrap_or("by hand")
        ),
        RolloutState::Complete => "complete".into(),
        RolloutState::Aborted => "aborted".into(),
    };
    format!(
        "{state} · {}/{} installed, {} failed ({:.1}%)",
        r.installed, r.total, r.failed, r.failure_rate
    )
}

fn print_release(r: &Release) {
    println!(
        "{} {} {} ({}, {}) — {}{}",
        r.id,
        r.target,
        r.version,
        match r.kind {
            ReleaseKind::Firmware => "firmware",
            ReleaseKind::Model => "model",
        },
        r.channel,
        match r.status {
            ReleaseStatus::Pending => "pending".to_owned(),
            ReleaseStatus::Verified => format!(
                "verified, signed by {}",
                r.signed_by.as_deref().unwrap_or("?")
            ),
            ReleaseStatus::Rejected => format!("rejected: {}", r.problem.as_deref().unwrap_or("?")),
        },
        r.rollout
            .as_ref()
            .map(|ro| format!(" · {}", rollout_line(ro)))
            .unwrap_or_default()
    );
}

pub async fn releases(client: &Client, cmd: ReleasesCmd, json: bool) -> anyhow::Result<()> {
    let base = |p: &str, id: &str| format!("/v1/projects/{p}/releases/{id}");
    match cmd {
        ReleasesCmd::List { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/releases"),
                None => "/v1/admin/releases".into(),
            };
            let list: Vec<Release> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|r| {
                    [
                        format!("{}@{}", r.target, r.version),
                        r.project.clone(),
                        format!(
                            "{} · {} · {} KB",
                            match r.kind {
                                ReleaseKind::Firmware => "firmware",
                                ReleaseKind::Model => "model",
                            },
                            r.channel,
                            r.size_bytes / 1024
                        ),
                        match r.status {
                            ReleaseStatus::Pending => "pending".into(),
                            ReleaseStatus::Verified => {
                                format!("verified ({})", r.signed_by.as_deref().unwrap_or("?"))
                            }
                            ReleaseStatus::Rejected => "rejected".into(),
                        },
                        r.rollout
                            .as_ref()
                            .map(rollout_line)
                            .unwrap_or_else(|| "-".into()),
                        r.id.to_string(),
                    ]
                })
                .collect();
            print_table(
                ["RELEASE", "PROJECT", "KIND", "SIGNATURE", "ROLLOUT", "ID"],
                &rows,
            );
        }
        ReleasesCmd::Show { project, release } => {
            let id = resolve(client, &project, &release).await?;
            let d: ReleaseDetail = client.get(&base(&project, &id)).await?;
            if json {
                return print_json(&d);
            }
            print_release(&d.release);
            if let Some(ro) = &d.release.rollout {
                for ring in &ro.rings {
                    println!(
                        "  ring {} ({}%): {} devices · {} installed · {} failed · {} in progress",
                        ring.ring,
                        ring.percent,
                        ring.devices,
                        ring.installed,
                        ring.failed,
                        ring.in_progress
                    );
                }
                if let Some(t) = ro.soak_until {
                    println!("  soaking until {}", when(t));
                }
            }
            let rows: Vec<[String; 5]> = d
                .devices
                .iter()
                .map(|x| {
                    [
                        x.device.clone(),
                        x.ring.to_string(),
                        x.from_version.clone().unwrap_or_else(|| "-".into()),
                        match (x.state.as_str(), x.progress) {
                            ("downloading", Some(p)) => format!("downloading {p}%"),
                            (s, _) => s.to_owned(),
                        },
                        x.error.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            if !rows.is_empty() {
                print_table(["DEVICE", "RING", "FROM", "STATE", "ERROR"], &rows);
            }
            for e in d.timeline.iter().take(15) {
                println!(
                    "  {}  {}{}",
                    when(e.at),
                    e.message,
                    e.actor
                        .as_ref()
                        .map(|a| format!(" ({a})"))
                        .unwrap_or_default()
                );
            }
        }
        ReleasesCmd::Upload {
            project,
            target,
            version,
            file,
            sig,
            kind,
            channel,
            notes,
        } => {
            // Hash while reading, so large bundles don't need to fit in memory twice.
            let mut f = std::fs::File::open(&file)
                .with_context(|| format!("opening {}", file.display()))?;
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            let mut size: i64 = 0;
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                size += n as i64;
                hasher.update(&buf[..n]);
            }
            let raw_sig =
                std::fs::read(&sig).with_context(|| format!("reading {}", sig.display()))?;
            // A base64 text signature is taken as is; binary DER is encoded.
            let text = String::from_utf8(raw_sig.clone())
                .ok()
                .map(|s| s.trim().to_owned());
            let signature = match text {
                Some(t) if base64::engine::general_purpose::STANDARD.decode(&t).is_ok() => t,
                _ => base64::engine::general_purpose::STANDARD.encode(&raw_sig),
            };
            let created: CreatedRelease = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/releases"),
                    &CreateRelease {
                        target,
                        kind: match kind {
                            Kind::Firmware => ReleaseKind::Firmware,
                            Kind::Model => ReleaseKind::Model,
                        },
                        version,
                        channel,
                        notes,
                        size_bytes: size,
                        sha256: hex::encode(hasher.finalize()),
                        signature,
                    },
                )
                .await?;
            eprintln!("Uploading {} ({} KB)…", file.display(), size / 1024);
            // Streamed: a model can be gigabytes.
            let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(
                tokio::fs::File::open(&file).await?,
            ));
            let mut req = reqwest::Client::new().request(
                created.upload.method.parse().unwrap_or(Method::PUT),
                &created.upload.url,
            );
            for (k, v) in &created.upload.headers {
                req = req.header(k, v);
            }
            let res = req
                .header(reqwest::header::CONTENT_LENGTH, size)
                .body(body)
                .send()
                .await
                .context("uploading to storage")?;
            if !res.status().is_success() {
                bail!("storage refused the upload: {}", res.status());
            }
            // A large file's check carries on after the call answers: ask until it's decided.
            let verify = format!("{}/verify", base(&project, &created.release.id.to_string()));
            let mut r: Release = client.post_empty(&verify).await?;
            while r.status == ReleaseStatus::Pending {
                eprintln!("Checking the upload…");
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                r = client.post_empty(&verify).await?;
            }
            if json {
                return print_json(&r);
            }
            print_release(&r);
            if r.status != ReleaseStatus::Verified {
                bail!("the release was rejected");
            }
        }
        ReleasesCmd::Rollout {
            project,
            release,
            rings,
            soak,
            fail,
            install,
            devices,
        } => {
            let id = resolve(client, &project, &release).await?;
            let r: Rollout = client
                .call(
                    Method::POST,
                    &format!("{}/rollout", base(&project, &id)),
                    &StartRollout {
                        rings,
                        soak_minutes: soak,
                        fail_percent: fail,
                        install_minutes: install,
                        devices,
                    },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            println!("Rolling out: {}", rollout_line(&r));
            for ring in &r.rings {
                println!(
                    "  ring {} ({}%): {} devices",
                    ring.ring, ring.percent, ring.devices
                );
            }
        }
        ReleasesCmd::Pause {
            project,
            release,
            reason,
        } => {
            let id = resolve(client, &project, &release).await?;
            let r: Rollout = client
                .call(
                    Method::POST,
                    &format!("{}/rollout/pause", base(&project, &id)),
                    &PauseRollout { reason },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            println!("{}", rollout_line(&r));
        }
        ReleasesCmd::Resume { project, release } => {
            let id = resolve(client, &project, &release).await?;
            let r: Rollout = client
                .post_empty(&format!("{}/rollout/resume", base(&project, &id)))
                .await?;
            if json {
                return print_json(&r);
            }
            println!("{}", rollout_line(&r));
        }
        ReleasesCmd::Abort { project, release } => {
            let id = resolve(client, &project, &release).await?;
            let r: Rollout = client
                .post_empty(&format!("{}/rollout/abort", base(&project, &id)))
                .await?;
            if json {
                return print_json(&r);
            }
            println!("{}", rollout_line(&r));
        }
        ReleasesCmd::Advance { project, release } => {
            let id = resolve(client, &project, &release).await?;
            let r: Rollout = client
                .post_empty(&format!("{}/rollout/advance", base(&project, &id)))
                .await?;
            if json {
                return print_json(&r);
            }
            println!("{}", rollout_line(&r));
        }
        ReleasesCmd::Remove { project, release } => {
            let id = resolve(client, &project, &release).await?;
            client
                .no_content::<()>(Method::DELETE, &base(&project, &id), None)
                .await?;
            println!("Removed {release}");
        }
        ReleasesCmd::Keys(cmd) => match cmd {
            KeysCmd::List { project } => {
                let list: Vec<SigningKey> = client
                    .get(&format!("/v1/projects/{project}/signing-keys"))
                    .await?;
                if json {
                    return print_json(&list);
                }
                let rows: Vec<[String; 3]> = list
                    .iter()
                    .map(|k| {
                        [
                            k.name.clone(),
                            k.fingerprint.clone(),
                            match k.revoked_at {
                                Some(t) => format!("revoked {}", when(t)),
                                None => format!("active since {}", when(k.created_at)),
                            },
                        ]
                    })
                    .collect();
                print_table(["KEY", "FINGERPRINT (SHA-256)", "STATE"], &rows);
            }
            KeysCmd::Add {
                project,
                name,
                public_key,
            } => {
                let pem = std::fs::read_to_string(&public_key)
                    .with_context(|| format!("reading {}", public_key.display()))?;
                let k: SigningKey = client
                    .call(
                        Method::POST,
                        &format!("/v1/projects/{project}/signing-keys"),
                        &AddSigningKey {
                            name,
                            public_key: pem,
                        },
                    )
                    .await?;
                if json {
                    return print_json(&k);
                }
                println!("Added {} ({})", k.name, k.fingerprint);
            }
            KeysCmd::Revoke { project, name } => {
                client
                    .no_content::<()>(
                        Method::DELETE,
                        &format!("/v1/projects/{project}/signing-keys/{name}"),
                        None,
                    )
                    .await?;
                println!("Revoked {name}");
            }
        },
    }
    Ok(())
}
