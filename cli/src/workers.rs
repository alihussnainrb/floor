//! `floor workers`: a project's workers, their versions, invocations and logs; and
//! `floor deploy`, which builds and deploys the workers described in `floor.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use floor_api::{PutWorker, Worker, WorkerDetail, WorkerInvocation, WorkerLog, WorkerVersion};
use reqwest::Method;
use serde::Deserialize;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum WorkersCmd {
    /// Workers of one project (or every project).
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// One worker: settings and versions.
    Show {
        project: String,
        name: String,
    },
    /// Create a worker or change its settings.
    Set {
        project: String,
        name: String,
        #[arg(long)]
        memory_mb: Option<i32>,
        #[arg(long)]
        timeout_secs: Option<i32>,
        #[arg(long)]
        concurrency: Option<i32>,
        /// NAME=value; repeat for several. Replaces all variables.
        #[arg(long = "var")]
        vars: Option<Vec<String>>,
        /// Take jobs from this queue; "" stops.
        #[arg(long)]
        queue: Option<String>,
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: Option<bool>,
    },
    /// Upload a built component (.wasm) as a new version.
    Deploy {
        project: String,
        name: String,
        wasm: PathBuf,
        #[arg(long, short, default_value = "")]
        message: String,
        /// Store it without switching to it.
        #[arg(long)]
        no_activate: bool,
    },
    /// Switch to another version (roll back).
    Activate {
        project: String,
        name: String,
        version: i32,
    },
    Remove {
        project: String,
        name: String,
    },
    /// Recent invocations, newest first.
    Invocations {
        project: String,
        name: String,
        /// Only failures (error, timeout, memory, busy).
        #[arg(long)]
        failed: bool,
        #[arg(long, default_value_t = 30)]
        limit: i64,
    },
    /// Log lines, oldest of the batch first.
    Logs {
        project: String,
        name: String,
        #[arg(long)]
        invocation: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: i64,
        /// Keep printing new lines.
        #[arg(long, short)]
        follow: bool,
    },
    /// Send an HTTP request to the worker (through the API, not a hostname).
    Call {
        project: String,
        name: String,
        /// Path and query, e.g. /kv?key=x.
        #[arg(default_value = "/")]
        path: String,
        #[arg(long, short = 'X', default_value = "GET")]
        method: String,
        /// Request body.
        #[arg(long, short)]
        data: Option<String>,
    },
}

#[derive(Args)]
pub struct DeployArgs {
    /// Only these workers (default: every worker in floor.toml).
    pub workers: Vec<String>,
    #[arg(long, short, default_value = "floor.toml")]
    pub config: PathBuf,
    /// Upload what's already built.
    #[arg(long)]
    pub skip_build: bool,
    #[arg(long, short, default_value = "")]
    pub message: String,
}

/// `floor.toml` next to a worker's Cargo.toml.
#[derive(Debug, Deserialize)]
struct Manifest {
    project: String,
    #[serde(default)]
    workers: Vec<WorkerSpec>,
}

#[derive(Debug, Deserialize)]
struct WorkerSpec {
    name: String,
    /// Run before uploading, in the manifest's folder.
    build: Option<String>,
    /// The component, relative to the manifest.
    wasm: PathBuf,
    memory_mb: Option<i32>,
    #[serde(default, with = "humantime_serde")]
    timeout: Option<Duration>,
    concurrency: Option<i32>,
    queue: Option<String>,
    #[serde(default)]
    vars: BTreeMap<String, String>,
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

fn parse_vars(list: &[String]) -> anyhow::Result<BTreeMap<String, String>> {
    list.iter()
        .map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .with_context(|| format!("{kv:?} is not NAME=value"))
        })
        .collect()
}

async fn upload(
    client: &Client,
    project: &str,
    name: &str,
    wasm: &Path,
    message: &str,
    activate: bool,
) -> anyhow::Result<WorkerVersion> {
    let bytes = std::fs::read(wasm).with_context(|| format!("reading {}", wasm.display()))?;
    let path = format!(
        "/v1/projects/{project}/workers/{name}/versions?activate={activate}&message={}",
        urlencode(message)
    );
    let (body, _) = client
        .bytes(Method::POST, &path, Some((bytes, "application/wasm")))
        .await?;
    Ok(serde_json::from_slice(&body)?)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn print_version(project: &str, name: &str, v: &WorkerVersion) {
    println!(
        "{project}/{name} version {} ({} KB, exports {}){}",
        v.number,
        v.size_bytes / 1024,
        v.exports.join(" + "),
        if v.active {
            " is live"
        } else {
            " stored, not active"
        }
    );
}

fn state(w: &Worker) -> String {
    if !w.enabled {
        "off".into()
    } else if let Some(p) = &w.problem {
        format!("not running: {p}")
    } else if w.active_version.is_none() {
        "not deployed".into()
    } else {
        format!("{} runs, {} failed (24 h)", w.invocations_24h, w.errors_24h)
    }
}

pub async fn workers(client: &Client, cmd: WorkersCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        WorkersCmd::List { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/workers"),
                None => "/v1/workers".into(),
            };
            let list: Vec<Worker> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|w| {
                    [
                        w.project.clone(),
                        w.name.clone(),
                        w.active_version
                            .map(|v| format!("v{v}"))
                            .unwrap_or_else(|| "-".into()),
                        if w.exports.is_empty() {
                            "-".into()
                        } else {
                            w.exports.join(" + ")
                        },
                        format!(
                            "{} MB · {} s · ×{}{}",
                            w.memory_mb,
                            w.timeout_secs,
                            w.concurrency,
                            w.queue
                                .as_ref()
                                .map(|q| format!(" · queue {q}"))
                                .unwrap_or_default()
                        ),
                        state(w),
                    ]
                })
                .collect();
            print_table(
                ["PROJECT", "WORKER", "LIVE", "EXPORTS", "LIMITS", "STATE"],
                &rows,
            );
        }
        WorkersCmd::Show { project, name } => {
            let d: WorkerDetail = client
                .get(&format!("/v1/projects/{project}/workers/{name}"))
                .await?;
            if json {
                return print_json(&d);
            }
            let w = &d.worker;
            println!("{}/{} — {}", w.project, w.name, state(w));
            println!(
                "Limits   {} MB, {} s, {} at once",
                w.memory_mb, w.timeout_secs, w.concurrency
            );
            if let Some(q) = &w.queue {
                println!("Queue    {q}");
            }
            for (k, v) in &w.vars {
                println!("Var      {k}={v}");
            }
            let rows: Vec<[String; 6]> = d
                .versions
                .iter()
                .map(|v| {
                    [
                        format!("{}{}", v.number, if v.active { " (live)" } else { "" }),
                        when(v.created_at),
                        v.deployed_by.clone(),
                        format!("{} KB", v.size_bytes / 1024),
                        v.exports.join(" + "),
                        v.message.clone(),
                    ]
                })
                .collect();
            print_table(
                ["VERSION", "DEPLOYED", "BY", "SIZE", "EXPORTS", "MESSAGE"],
                &rows,
            );
        }
        WorkersCmd::Set {
            project,
            name,
            memory_mb,
            timeout_secs,
            concurrency,
            vars,
            queue,
            enabled,
        } => {
            let w: Worker = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/workers/{name}"),
                    &PutWorker {
                        memory_mb,
                        timeout_secs,
                        concurrency,
                        vars: vars.as_deref().map(parse_vars).transpose()?,
                        queue,
                        enabled,
                    },
                )
                .await?;
            if json {
                return print_json(&w);
            }
            println!("{}/{} — {}", w.project, w.name, state(&w));
        }
        WorkersCmd::Deploy {
            project,
            name,
            wasm,
            message,
            no_activate,
        } => {
            let v = upload(client, &project, &name, &wasm, &message, !no_activate).await?;
            if json {
                return print_json(&v);
            }
            print_version(&project, &name, &v);
        }
        WorkersCmd::Activate {
            project,
            name,
            version,
        } => {
            let w: Worker = client
                .post_empty(&format!(
                    "/v1/projects/{project}/workers/{name}/versions/{version}/activate"
                ))
                .await?;
            if json {
                return print_json(&w);
            }
            println!("{}/{} now runs version {version}", w.project, w.name);
        }
        WorkersCmd::Remove { project, name } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/workers/{name}"),
                    None,
                )
                .await?;
            println!("Removed {project}/{name} with its versions, invocations and logs");
        }
        WorkersCmd::Invocations {
            project,
            name,
            failed,
            limit,
        } => {
            let mut path =
                format!("/v1/projects/{project}/workers/{name}/invocations?limit={limit}");
            if failed {
                path.push_str("&outcome=failed");
            }
            let list: Vec<WorkerInvocation> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 7]> = list
                .iter()
                .map(|i| {
                    [
                        when(i.started_at),
                        i.trigger.clone(),
                        i.detail.clone(),
                        i.outcome.clone(),
                        i.status
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| "-".into()),
                        format!("{} ms", i.duration_ms),
                        format!("v{} {}", i.version, i.error.as_deref().unwrap_or("")),
                    ]
                })
                .collect();
            print_table(
                [
                    "STARTED",
                    "TRIGGER",
                    "WHAT",
                    "OUTCOME",
                    "STATUS",
                    "TOOK",
                    "VERSION / ERROR",
                ],
                &rows,
            );
        }
        WorkersCmd::Logs {
            project,
            name,
            invocation,
            limit,
            follow,
        } => {
            let mut path = format!("/v1/projects/{project}/workers/{name}/logs?limit={limit}");
            if let Some(i) = &invocation {
                path.push_str(&format!("&invocation={i}"));
            }
            let list: Vec<WorkerLog> = client.get(&path).await?;
            if json && !follow {
                return print_json(&list);
            }
            let line = |l: &WorkerLog| {
                println!("{} {:5} {}", when(l.at), l.level, l.message);
            };
            for l in list.iter().rev() {
                line(l);
            }
            if !follow {
                return Ok(());
            }
            let mut last = list.first().map(|l| (l.at, l.message.clone()));
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let list: Vec<WorkerLog> = client.get(&path).await?;
                let new: Vec<&WorkerLog> = list
                    .iter()
                    .take_while(|l| last.as_ref() != Some(&(l.at, l.message.clone())))
                    .collect();
                for l in new.iter().rev() {
                    line(l);
                }
                if let Some(l) = list.first() {
                    last = Some((l.at, l.message.clone()));
                }
            }
        }
        WorkersCmd::Call {
            project,
            name,
            path,
            method,
            data,
        } => {
            let path = if path.starts_with('/') {
                path
            } else {
                format!("/{path}")
            };
            let method: Method = method.to_ascii_uppercase().parse()?;
            let body = data.map(|d| (d.into_bytes(), "application/octet-stream"));
            let (out, _) = client
                .bytes(
                    method,
                    &format!("/v1/projects/{project}/workers/{name}/invoke{path}"),
                    body,
                )
                .await?;
            print!("{}", String::from_utf8_lossy(&out));
        }
    }
    Ok(())
}

/// `floor deploy`: build and deploy each worker in floor.toml, applying its settings first.
pub async fn deploy(client: &Client, args: DeployArgs, json: bool) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let manifest: Manifest =
        toml::from_str(&text).with_context(|| format!("parsing {}", args.config.display()))?;
    let dir = args
        .config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let chosen: Vec<&WorkerSpec> = manifest
        .workers
        .iter()
        .filter(|w| args.workers.is_empty() || args.workers.contains(&w.name))
        .collect();
    if chosen.is_empty() {
        bail!("no workers to deploy in {}", args.config.display());
    }
    let mut done = Vec::new();
    for w in chosen {
        if let (Some(cmd), false) = (&w.build, args.skip_build) {
            eprintln!("Building {} ({cmd})", w.name);
            let status = if cfg!(windows) {
                std::process::Command::new("cmd")
                    .args(["/C", cmd])
                    .current_dir(&dir)
                    .status()
            } else {
                std::process::Command::new("sh")
                    .args(["-c", cmd])
                    .current_dir(&dir)
                    .status()
            }
            .with_context(|| format!("running {cmd}"))?;
            if !status.success() {
                bail!("building {} failed", w.name);
            }
        }
        let _: Worker = client
            .call(
                Method::PUT,
                &format!("/v1/projects/{}/workers/{}", manifest.project, w.name),
                &PutWorker {
                    memory_mb: w.memory_mb,
                    timeout_secs: w.timeout.map(|t| t.as_secs().max(1) as i32),
                    concurrency: w.concurrency,
                    vars: Some(w.vars.clone()),
                    queue: Some(w.queue.clone().unwrap_or_default()),
                    enabled: None,
                },
            )
            .await?;
        let v = upload(
            client,
            &manifest.project,
            &w.name,
            &dir.join(&w.wasm),
            &args.message,
            true,
        )
        .await?;
        if !json {
            print_version(&manifest.project, &w.name, &v);
        }
        done.push(v);
    }
    if json {
        print_json(&done)?;
    }
    Ok(())
}
