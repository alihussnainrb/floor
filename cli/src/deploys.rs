//! `floor deploy`: ship what `floor.toml` describes (sites, apps, workers) as deployments, to
//! production or as a pull request's preview. In GitHub Actions it signs in on its own with the
//! run's OIDC token. `floor deployments` lists, promotes, rolls back and removes previews.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use floor_api::{
    CreateDeployment, DeployEnvironment, DeployImage, DeployKind, DeployStatus, DeployTargetSpec,
    DeployToken, DeployVariable, Deployment, DeploymentDetail, GithubTokenExchange, LinkRepo,
    LinkedRepo, PutDeployVariable, PutWorker, Worker,
};
use reqwest::Method;
use serde::Deserialize;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Args)]
pub struct DeployArgs {
    /// Only these targets (default: everything in floor.toml).
    pub targets: Vec<String>,
    #[arg(long, short, default_value = "floor.toml")]
    pub config: PathBuf,
    /// Upload what's already built.
    #[arg(long)]
    pub skip_build: bool,
    #[arg(long, short, default_value = "")]
    pub message: String,
    /// Deploy a preview for this pull request (in GitHub Actions: found on its own).
    #[arg(long)]
    pub preview: Option<i32>,
    /// An app's image, e.g. `api=ghcr.io/inlights/sl-api:3f2c1ab` (overrides floor.toml).
    #[arg(long = "image", value_name = "NAME=IMAGE")]
    pub images: Vec<String>,
    /// The audience to ask GitHub's OIDC token for (default: the endpoint).
    #[arg(long, env = "FLOOR_AUDIENCE")]
    pub audience: Option<String>,
    /// The pull request closed: remove its previews instead of deploying.
    #[arg(long)]
    pub close: bool,
}

/// `floor.toml` at the top of a repo.
#[derive(Debug, Deserialize)]
struct Manifest {
    project: String,
    #[serde(default)]
    sites: Vec<SiteSpec>,
    #[serde(default)]
    apps: Vec<AppSpec>,
    #[serde(default)]
    workers: Vec<WorkerSpec>,
}

#[derive(Debug, Deserialize)]
struct SiteSpec {
    name: String,
    build: Option<String>,
    /// The built files, relative to floor.toml.
    dir: PathBuf,
    hostname: Option<String>,
    #[serde(default)]
    spa: bool,
}

#[derive(Debug, Deserialize)]
struct AppSpec {
    name: String,
    build: Option<String>,
    /// `ghcr.io/inlights/sl-api:${COMMIT}`; `${COMMIT}` is the commit being deployed.
    image: Option<String>,
    port: u16,
    hostname: Option<String>,
    health: Option<String>,
    memory_mb: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct WorkerSpec {
    name: String,
    build: Option<String>,
    wasm: PathBuf,
    hostname: Option<String>,
    memory_mb: Option<i32>,
    #[serde(default, with = "humantime_serde")]
    timeout: Option<Duration>,
    concurrency: Option<i32>,
    queue: Option<String>,
    #[serde(default)]
    vars: BTreeMap<String, String>,
}

/// What's being deployed, from GitHub Actions' environment or git.
struct Source {
    commit: String,
    branch: String,
    message: String,
    author: String,
    ci_url: Option<String>,
    /// A pull request's run.
    pr: Option<i32>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn git(args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn source(message: &str) -> Source {
    let pr = match env("GITHUB_EVENT_NAME").as_deref() {
        Some("pull_request" | "pull_request_target") => env("GITHUB_REF")
            .and_then(|r| r.strip_prefix("refs/pull/").map(str::to_owned))
            .and_then(|r| r.split('/').next().and_then(|n| n.parse().ok())),
        _ => None,
    };
    let ci_url = match (
        env("GITHUB_SERVER_URL"),
        env("GITHUB_REPOSITORY"),
        env("GITHUB_RUN_ID"),
    ) {
        (Some(s), Some(r), Some(id)) => Some(format!("{s}/{r}/actions/runs/{id}")),
        _ => None,
    };
    Source {
        commit: env("GITHUB_SHA").unwrap_or_else(|| git(&["rev-parse", "HEAD"])),
        branch: env("GITHUB_HEAD_REF")
            .or_else(|| env("GITHUB_REF_NAME"))
            .unwrap_or_else(|| git(&["rev-parse", "--abbrev-ref", "HEAD"])),
        message: if message.is_empty() {
            git(&["log", "-1", "--pretty=%s"])
        } else {
            message.to_owned()
        },
        author: env("GITHUB_ACTOR").unwrap_or_else(|| git(&["log", "-1", "--pretty=%an"])),
        ci_url,
        pr,
    }
}

fn run_build(dir: &Path, name: &str, cmd: &str) -> anyhow::Result<()> {
    eprintln!("Building {name} ({cmd})");
    let status = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", cmd])
            .current_dir(dir)
            .status()
    } else {
        std::process::Command::new("sh")
            .args(["-c", cmd])
            .current_dir(dir)
            .status()
    }
    .with_context(|| format!("running {cmd}"))?;
    if !status.success() {
        bail!("building {name} failed");
    }
    Ok(())
}

/// The folder as a `.tar.gz`, paths relative to it.
fn pack(dir: &Path) -> anyhow::Result<Vec<u8>> {
    fn walk(
        root: &Path,
        dir: &Path,
        tar: &mut tar::Builder<flate2::write::GzEncoder<Vec<u8>>>,
    ) -> anyhow::Result<usize> {
        let mut n = 0;
        for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
            let path = entry?.path();
            if path.is_dir() {
                n += walk(root, &path, tar)?;
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                tar.append_path_with_name(&path, rel)?;
                n += 1;
            }
        }
        Ok(n)
    }
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let n = walk(dir, dir, &mut tar)?;
    if n == 0 {
        bail!("{} has no files; build the site first", dir.display());
    }
    Ok(tar.into_inner()?.finish()?)
}

/// In GitHub Actions with `id-token: write`, trade the run's OIDC token for a deploy token.
async fn github_token(
    endpoint: &str,
    project: &str,
    audience: &str,
) -> anyhow::Result<Option<String>> {
    let (Some(url), Some(bearer)) = (
        env("ACTIONS_ID_TOKEN_REQUEST_URL"),
        env("ACTIONS_ID_TOKEN_REQUEST_TOKEN"),
    ) else {
        return Ok(None);
    };
    let http = reqwest::Client::new();
    let res: serde_json::Value = http
        .get(format!("{url}&audience={audience}"))
        .bearer_auth(bearer)
        .send()
        .await?
        .error_for_status()
        .context(
            "asking GitHub for an OIDC token (does the job have `permissions: id-token: write`?)",
        )?
        .json()
        .await?;
    let token = res["value"]
        .as_str()
        .context("GitHub gave no OIDC token")?
        .to_owned();
    let anon = Client::new(endpoint, None)?;
    let t: DeployToken = anon
        .call(
            Method::POST,
            "/v1/deploy-tokens/github",
            &GithubTokenExchange {
                project: project.to_owned(),
                token,
            },
        )
        .await?;
    eprintln!(
        "Signed in as {} ({})",
        t.repository,
        match t.environment {
            DeployEnvironment::Production => "production",
            DeployEnvironment::Preview => "previews only",
        }
    );
    Ok(Some(t.token))
}

/// Follow a deployment until it's ready or failed, printing its log.
async fn follow(client: &Client, project: &str, id: uuid::Uuid) -> anyhow::Result<Deployment> {
    let mut shown = 0;
    let started = std::time::Instant::now();
    loop {
        let d: DeploymentDetail = client
            .get(&format!("/v1/projects/{project}/deployments/{id}"))
            .await?;
        for e in d.events.iter().skip(shown) {
            eprintln!(
                "  {} {}",
                if e.level == "error" { "!" } else { "·" },
                e.message
            );
        }
        shown = d.events.len();
        match d.deployment.status {
            DeployStatus::Ready | DeployStatus::Failed | DeployStatus::Removed => {
                return Ok(d.deployment);
            }
            _ if started.elapsed() > Duration::from_secs(600) => {
                bail!("still deploying after 10 minutes")
            }
            _ => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
}

pub async fn deploy(
    client: Client,
    endpoint: &str,
    signed_in: bool,
    args: DeployArgs,
    json: bool,
) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let m: Manifest =
        toml::from_str(&text).with_context(|| format!("parsing {}", args.config.display()))?;
    let dir = args
        .config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let src = source(&args.message);
    let pr = args.preview.or(src.pr);
    let environment = if pr.is_some() {
        DeployEnvironment::Preview
    } else {
        DeployEnvironment::Production
    };
    let images: BTreeMap<String, String> = args
        .images
        .iter()
        .map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .with_context(|| format!("{kv:?} is not NAME=IMAGE"))
        })
        .collect::<anyhow::Result<_>>()?;
    let wanted = |name: &str| args.targets.is_empty() || args.targets.iter().any(|t| t == name);

    let client = if signed_in {
        client
    } else {
        let audience = args
            .audience
            .clone()
            .unwrap_or_else(|| endpoint.trim_end_matches('/').to_owned());
        match github_token(endpoint, &m.project, &audience).await? {
            Some(t) => Client::new(endpoint, Some(t))?,
            None => client,
        }
    };

    if args.close {
        let pr =
            pr.context("--close needs a pull request: --preview <n>, or run on pull_request")?;
        let r: serde_json::Value = client
            .call(
                Method::DELETE,
                &format!("/v1/projects/{}/previews/{pr}", m.project),
                &serde_json::json!({}),
            )
            .await?;
        println!("Removed {} preview(s) of #{pr}", r["removed"]);
        return Ok(());
    }

    let mut done = Vec::new();
    let announce = |spec: DeployTargetSpec| CreateDeployment {
        target: spec,
        environment,
        pr,
        branch: src.branch.clone(),
        commit: src.commit.clone(),
        message: src.message.clone(),
        author: src.author.clone(),
        ci_url: src.ci_url.clone(),
    };
    let base = format!("/v1/projects/{}/deployments", m.project);

    for s in m.sites.iter().filter(|s| wanted(&s.name)) {
        if let (Some(cmd), false) = (&s.build, args.skip_build) {
            run_build(&dir, &s.name, cmd)?;
        }
        let gz = pack(&dir.join(&s.dir))?;
        eprintln!("Site {} ({} KB)", s.name, gz.len().div_ceil(1024));
        let d: Deployment = client
            .call(
                Method::POST,
                &base,
                &announce(DeployTargetSpec {
                    name: s.name.clone(),
                    kind: Some(DeployKind::Site),
                    hostname: s.hostname.clone(),
                    spa: s.spa,
                    ..Default::default()
                }),
            )
            .await?;
        let (body, _) = client
            .bytes(
                Method::PUT,
                &format!("{base}/{}/site", d.id),
                Some((gz, "application/gzip")),
            )
            .await?;
        done.push(serde_json::from_slice::<Deployment>(&body)?);
    }

    for w in m.workers.iter().filter(|w| wanted(&w.name)) {
        if let (Some(cmd), false) = (&w.build, args.skip_build) {
            run_build(&dir, &w.name, cmd)?;
        }
        let wasm = std::fs::read(dir.join(&w.wasm))
            .with_context(|| format!("reading {}", w.wasm.display()))?;
        if environment == DeployEnvironment::Production {
            // Settings need an operator or service token; CI's deploy token keeps what's set.
            let put: anyhow::Result<Worker> = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{}/workers/{}", m.project, w.name),
                    &PutWorker {
                        memory_mb: w.memory_mb,
                        timeout_secs: w.timeout.map(|t| t.as_secs().max(1) as i32),
                        concurrency: w.concurrency,
                        vars: Some(w.vars.clone()),
                        queue: Some(w.queue.clone().unwrap_or_default()),
                        enabled: None,
                    },
                )
                .await;
            if let Err(e) = put {
                eprintln!("  (worker settings unchanged: {e})");
            }
        }
        eprintln!("Worker {} ({} KB)", w.name, wasm.len().div_ceil(1024));
        let d: Deployment = client
            .call(
                Method::POST,
                &base,
                &announce(DeployTargetSpec {
                    name: w.name.clone(),
                    kind: Some(DeployKind::Worker),
                    hostname: w.hostname.clone(),
                    ..Default::default()
                }),
            )
            .await?;
        let (body, _) = client
            .bytes(
                Method::PUT,
                &format!("{base}/{}/worker", d.id),
                Some((wasm, "application/wasm")),
            )
            .await?;
        done.push(serde_json::from_slice::<Deployment>(&body)?);
    }

    for a in m.apps.iter().filter(|a| wanted(&a.name)) {
        if let (Some(cmd), false) = (&a.build, args.skip_build) {
            run_build(&dir, &a.name, cmd)?;
        }
        let image = images
            .get(&a.name)
            .cloned()
            .or_else(|| a.image.clone())
            .with_context(|| {
                format!(
                    "app {}: give its image in floor.toml or --image {}=…",
                    a.name, a.name
                )
            })?
            .replace("${COMMIT}", &src.commit)
            .replace("${GITHUB_SHA}", &src.commit);
        eprintln!("App {} ({image})", a.name);
        let d: Deployment = client
            .call(
                Method::POST,
                &base,
                &announce(DeployTargetSpec {
                    name: a.name.clone(),
                    kind: Some(DeployKind::App),
                    hostname: a.hostname.clone(),
                    port: Some(a.port),
                    health_path: a.health.clone(),
                    memory_mb: a.memory_mb,
                    ..Default::default()
                }),
            )
            .await?;
        let _: Deployment = client
            .call(
                Method::POST,
                &format!("{base}/{}/image", d.id),
                &DeployImage { image },
            )
            .await?;
        done.push(follow(&client, &m.project, d.id).await?);
    }

    if done.is_empty() {
        bail!("nothing to deploy in {}", args.config.display());
    }
    if json {
        return print_json(&done);
    }
    let mut failed = false;
    for d in &done {
        match d.status {
            DeployStatus::Ready => println!(
                "{} {}: {}",
                d.target,
                d.id,
                d.url.as_deref().unwrap_or("deployed")
            ),
            _ => {
                failed = true;
                println!(
                    "{} {}: {}",
                    d.target,
                    d.id,
                    d.error.as_deref().unwrap_or("failed")
                );
            }
        }
    }
    std::io::stdout().flush()?;
    if failed {
        bail!("a deployment failed");
    }
    Ok(())
}

#[derive(Subcommand)]
pub enum DeploymentsCmd {
    /// Recent deployments, of one project or all.
    List {
        project: Option<String>,
        #[arg(long)]
        target: Option<String>,
    },
    /// One deployment and its log.
    Show {
        project: String,
        id: uuid::Uuid,
    },
    /// Copy a ready preview to production.
    Promote {
        project: String,
        id: uuid::Uuid,
    },
    /// Serve an earlier ready deployment again.
    Rollback {
        project: String,
        id: uuid::Uuid,
    },
    /// Remove a pull request's previews (CI does this when the PR closes).
    RemovePreview {
        project: String,
        pr: i32,
    },
    /// Stop serving a target everywhere (its history stays).
    Retire {
        project: String,
        target: String,
    },
    /// GitHub repositories that deploy to a project.
    Repos {
        project: Option<String>,
    },
    /// Let a repository's GitHub Actions deploy to a project.
    Link {
        project: String,
        repository: String,
        #[arg(long, default_value = "main")]
        branch: String,
    },
    Unlink {
        project: String,
        repository: String,
    },
    /// Variables apps get, per environment.
    Vars {
        project: String,
    },
    SetVar {
        project: String,
        name: String,
        value: String,
        /// production, preview or all.
        #[arg(long, default_value = "all")]
        env: String,
        /// Never shown again.
        #[arg(long)]
        secret: bool,
    },
    RmVar {
        project: String,
        name: String,
        #[arg(long, default_value = "all")]
        env: String,
    },
}

fn env_name(e: DeployEnvironment, pr: Option<i32>) -> String {
    match (e, pr) {
        (DeployEnvironment::Production, _) => "production".into(),
        (DeployEnvironment::Preview, Some(n)) => format!("preview #{n}"),
        (DeployEnvironment::Preview, None) => "preview".into(),
    }
}

pub async fn deployments(client: &Client, cmd: DeploymentsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        DeploymentsCmd::List { project, target } => {
            let mut path = match &project {
                Some(p) => format!("/v1/projects/{p}/deployments?limit=50"),
                None => "/v1/deployments?limit=50".into(),
            };
            if let Some(t) = &target {
                path.push_str(&format!("&target={t}"));
            }
            let list: Vec<Deployment> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 7]> = list
                .iter()
                .map(|d| {
                    let status = serde_json::to_value(d.status)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default();
                    [
                        d.id.to_string(),
                        d.project.clone(),
                        d.target.clone(),
                        env_name(d.environment, d.pr),
                        d.commit.chars().take(7).collect(),
                        format!("{status}{}", if d.active { " (live)" } else { "" }),
                        d.url.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            print_table(
                ["ID", "PROJECT", "TARGET", "ENV", "COMMIT", "STATUS", "URL"],
                &rows,
            );
        }
        DeploymentsCmd::Show { project, id } => {
            let d: DeploymentDetail = client
                .get(&format!("/v1/projects/{project}/deployments/{id}"))
                .await?;
            if json {
                return print_json(&d);
            }
            let x = &d.deployment;
            println!(
                "{} {} · {} · {:?}{}",
                x.target,
                x.id,
                env_name(x.environment, x.pr),
                x.status,
                if x.active { " · live" } else { "" }
            );
            if let Some(u) = &x.url {
                println!("{u}");
            }
            for e in &d.events {
                println!("  {} {:<5} {}", e.at.time(), e.level, e.message);
            }
        }
        DeploymentsCmd::Promote { project, id } => {
            let d: Deployment = client
                .post_empty(&format!("/v1/projects/{project}/deployments/{id}/promote"))
                .await?;
            let d = if d.kind == DeployKind::App {
                follow(client, &project, d.id).await?
            } else {
                d
            };
            if json {
                return print_json(&d);
            }
            println!(
                "{} production {}: {}",
                d.target,
                d.id,
                d.url.as_deref().unwrap_or("")
            );
        }
        DeploymentsCmd::Rollback { project, id } => {
            let d: Deployment = client
                .post_empty(&format!("/v1/projects/{project}/deployments/{id}/activate"))
                .await?;
            if json {
                return print_json(&d);
            }
            println!("{} serves {} again", d.target, d.id);
        }
        DeploymentsCmd::RemovePreview { project, pr } => {
            let r: serde_json::Value = client
                .call(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/previews/{pr}"),
                    &serde_json::json!({}),
                )
                .await?;
            println!("Removed {} preview(s) of #{pr}", r["removed"]);
        }
        DeploymentsCmd::Retire { project, target } => {
            let r: serde_json::Value = client
                .call(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/targets/{target}"),
                    &serde_json::json!({}),
                )
                .await?;
            println!("{target} stopped in {} environment(s)", r["stopped"]);
        }
        DeploymentsCmd::Repos { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/repos"),
                None => "/v1/repos".into(),
            };
            let list: Vec<LinkedRepo> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 3]> = list
                .iter()
                .map(|r| {
                    [
                        r.project.clone(),
                        r.repository.clone(),
                        r.production_branch.clone(),
                    ]
                })
                .collect();
            print_table(["PROJECT", "REPOSITORY", "PRODUCTION BRANCH"], &rows);
        }
        DeploymentsCmd::Link {
            project,
            repository,
            branch,
        } => {
            let r: LinkedRepo = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/repos"),
                    &LinkRepo {
                        repository,
                        production_branch: branch,
                    },
                )
                .await?;
            println!(
                "{} deploys to {} (production from {})",
                r.repository, r.project, r.production_branch
            );
        }
        DeploymentsCmd::Unlink {
            project,
            repository,
        } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/repos/{repository}"),
                    None,
                )
                .await?;
            println!("Unlinked {repository}");
        }
        DeploymentsCmd::Vars { project } => {
            let list: Vec<DeployVariable> = client
                .get(&format!("/v1/projects/{project}/deploy-variables"))
                .await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 3]> = list
                .iter()
                .map(|v| {
                    [
                        v.name.clone(),
                        v.environment.clone(),
                        v.value.clone().unwrap_or_else(|| "(secret)".into()),
                    ]
                })
                .collect();
            print_table(["NAME", "ENV", "VALUE"], &rows);
        }
        DeploymentsCmd::SetVar {
            project,
            name,
            value,
            env,
            secret,
        } => {
            let v: DeployVariable = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/deploy-variables/{env}/{name}"),
                    &PutDeployVariable { value, secret },
                )
                .await?;
            println!(
                "Set {} for {}; apps get it on their next deploy",
                v.name, v.environment
            );
        }
        DeploymentsCmd::RmVar { project, name, env } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/deploy-variables/{env}/{name}"),
                    None,
                )
                .await?;
            println!("Removed {name} ({env})");
        }
    }
    Ok(())
}
