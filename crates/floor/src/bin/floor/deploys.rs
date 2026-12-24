//! `floor build` and `floor deploy`: what `floor.toml` describes (sites, apps, a framework
//! backend) built into one `.floor` release file and shipped to the environment's
//! project. In GitHub Actions it signs in on its own with the run's OIDC token. Builds get the
//! environment's variables from Floor (secrets masked in the log), so a repo keeps none in
//! GitHub, and nothing needs a registry or a container. `floor deployments` lists, promotes and
//! rolls back.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use floor::api::{
    BuildVariable, DeployEnvironment, DeployKind, DeployStatus, DeployTargetSpec, DeployToken,
    DeployVariable, Deployment, DeploymentDetail, GithubTokenExchange, LinkRepo, LinkedRepo,
    PutDeployVariable,
};
use reqwest::Method;
use serde::Deserialize;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Args, Clone)]
pub struct BuildArgs {
    /// Only these targets (default: everything in floor.toml).
    pub targets: Vec<String>,
    #[arg(long, short, default_value = "floor.toml")]
    pub config: PathBuf,
    /// Pack what's already built.
    #[arg(long)]
    pub skip_build: bool,
    #[arg(long, short, default_value = "")]
    pub message: String,
    /// The environment, e.g. `staging` (default: production). In GitHub Actions the branch
    /// decides: each environment is linked to its own.
    #[arg(long = "env", value_name = "NAME")]
    pub environment: Option<String>,
    /// Where the `.floor` file goes (`floor build`: here; `floor deploy`: a temporary folder).
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// The audience to ask GitHub's OIDC token for (default: the endpoint).
    #[arg(long, env = "FLOOR_AUDIENCE")]
    pub audience: Option<String>,
}

#[derive(Args)]
pub struct DeployArgs {
    /// A `.floor` file to ship as it is (`floor deploy gates-1.5.0+3f2c1ab.floor`); else the
    /// targets to build from floor.toml (default: all of them).
    #[command(flatten)]
    pub build: BuildArgs,
}

#[derive(Args)]
pub struct BuildEnvArgs {
    #[arg(long, short, default_value = "floor.toml")]
    pub config: PathBuf,
    /// The environment, e.g. `staging` (default: production). In GitHub Actions the branch
    /// decides.
    #[arg(long = "env", value_name = "NAME")]
    pub environment: Option<String>,
    /// The audience to ask GitHub's OIDC token for (default: the endpoint).
    #[arg(long, env = "FLOOR_AUDIENCE")]
    pub audience: Option<String>,
}

/// `floor.toml` at the top of a repo.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    project: String,
    /// The release's version (`gates-<version>+<commit>.floor`); else the backend crate's.
    version: Option<String>,
    #[serde(default)]
    sites: Vec<SiteSpec>,
    #[serde(default)]
    apps: Vec<AppSpec>,
    /// A backend written with the `floor` framework.
    backend: Option<BackendSpec>,
    /// Functions: what Floor starts when there's something to do.
    functions: Option<FunctionsSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteSpec {
    name: String,
    build: Option<String>,
    /// The built files, relative to floor.toml.
    dir: PathBuf,
    hostname: Option<String>,
    #[serde(default)]
    spa: bool,
    /// Path prefixes never answered with index.html (`["/api"]`).
    #[serde(default)]
    spa_exclude: Option<Vec<String>>,
}

/// An app that isn't a framework backend: its built folder and how to start it. It listens on
/// `$PORT`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppSpec {
    name: String,
    build: Option<String>,
    /// The built app (a binary, or a bundle with its runtime), relative to floor.toml.
    dir: PathBuf,
    /// Run in that folder with `sh -c`, e.g. `./gates-api`.
    run: String,
    /// `gates.example.com`, or `gates.example.com/api` to mount it under a path. `/api` alone, or
    /// nothing, is the project's own address.
    hostname: Option<String>,
    health: Option<String>,
    memory_mb: Option<i32>,
    /// Cores, e.g. 0.5 (default 1).
    cpu: Option<f64>,
    /// Stop after this long with no request (`15m`); start again on the next one.
    #[serde(default, with = "humantime_serde")]
    idle: Option<Duration>,
    /// The only hosts it may reach (`["api.github.com"]`); unset: anywhere.
    outbound: Option<Vec<String>>,
}

/// `[backend]`: the crate next to floor.toml, built with `cargo build --release`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackendSpec {
    #[serde(default = "api")]
    name: String,
    /// Where it answers: the path, on the project's own address (`/api`, the default, leaves the
    /// rest to a dashboard), or on one of its hostnames (`access-control.example.com/api`).
    #[serde(default = "api_path")]
    mount: String,
    /// Default `cargo build --release --locked`.
    build: Option<String>,
    health: Option<String>,
    memory_mb: Option<i32>,
    /// Cores, e.g. 0.5 (default 1).
    cpu: Option<f64>,
    /// Stop after this long with no request or trigger (`15m`); start again on the next one.
    #[serde(default, with = "humantime_serde")]
    idle: Option<Duration>,
    /// The only hosts it may reach (`["api.github.com"]`); unset: anywhere.
    outbound: Option<Vec<String>>,
}

/// `[functions]`: the functions next to floor.toml (`api/`, `on/`, `jobs/`): a crate on this
/// framework, or anything whose build writes `.floor/manifest.json`, as `@usefloor/functions`
/// does.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionsSpec {
    #[serde(default = "api")]
    name: String,
    /// Where its routes answer: the path, on the project's own address (`/api`, the default), or
    /// on one of its hostnames (`access-control.example.com/api`). With no routes, nowhere.
    mount: Option<String>,
    /// Default `cargo build --release --locked` next to a Cargo.toml, else
    /// `bun install --frozen-lockfile && bun run build`.
    build: Option<String>,
    /// Files and folders it reads as it runs, besides what's built.
    #[serde(default)]
    include: Vec<PathBuf>,
    /// An instance's memory (default 256); over the code's own `limits`, like `idle`.
    memory_mb: Option<i32>,
    /// Cores, e.g. 0.5 (default 1).
    cpu: Option<f64>,
    /// Stop an instance after this long with nothing to do (default `60s`).
    #[serde(default, with = "humantime_serde")]
    idle: Option<Duration>,
    /// The only hosts it may reach (`["api.github.com"]`); unset: anywhere on the internet.
    outbound: Option<Vec<String>>,
}

/// How long a backend may take to describe itself.
const DESCRIBE_WITHIN: Duration = Duration::from_secs(20);

/// Who may do what in the backend that was just built, for its release's `.floor/permissions.json`:
/// asked of the backend itself (`--describe`, which starts nothing).
fn backend_permissions(exe: &Path) -> anyhow::Result<serde_json::Value> {
    use std::io::Read as _;

    let mut child = std::process::Command::new(std::fs::canonicalize(exe)?)
        .arg("--describe")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let mut out = child.stdout.take().context("its output")?;
    let text = std::thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > DESCRIBE_WITHIN {
            child.kill()?;
            child.wait()?;
            bail!("--describe took over {} s", DESCRIBE_WITHIN.as_secs());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        bail!("--describe ended with {status}");
    }
    let text = text.join().map_err(|_| anyhow::anyhow!("reading it"))??;
    permissions_of(&serde_json::from_str(&text).context("what --describe printed")?)
}

/// The part of a backend's description that a deploy compares.
fn permissions_of(described: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
    let list = |key: &str| described[key].as_array().into_iter().flatten();
    if !described["permissions"].is_array() {
        bail!("it says nothing of permissions");
    }
    let mut permissions = serde_json::Map::new();
    for p in list("permissions") {
        let mut grants = p.as_object().context("a permission")?.clone();
        let Some(serde_json::Value::String(name)) = grants.remove("permission") else {
            bail!("a permission without a name");
        };
        permissions.insert(name, grants.into());
    }
    let mut checks = Vec::new();
    let mut check = |what: String, access: &serde_json::Value| {
        if access["can"].is_string() || access["roles"].is_array() {
            let mut c = serde_json::json!({ "what": what });
            for k in ["can", "roles"] {
                if !access[k].is_null() {
                    c[k] = access[k].clone();
                }
            }
            checks.push(c);
        }
    };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    for r in list("routes") {
        check(
            format!("{} {}", text(&r["method"]), text(&r["path"])),
            &r["auth"],
        );
    }
    for w in list("websockets") {
        check(format!("websocket {}", text(&w["path"])), &w["auth"]);
    }
    for c in list("channels") {
        check(format!("channel {}", text(&c["name"])), c);
    }
    Ok(serde_json::json!({ "permissions": permissions, "checks": checks }))
}

/// What of the functions in `dir` a release needs: the manifest, the folder its entry is in, the
/// migrations and whatever floor.toml names, put together in `stage`.
///
/// Returns where they answer, if they do.
fn stage_functions(dir: &Path, f: &FunctionsSpec, stage: &Path) -> anyhow::Result<Option<String>> {
    const MANIFEST: &str = ".floor/manifest.json";
    #[derive(Deserialize)]
    struct Built {
        entry: PathBuf,
        #[serde(default)]
        routes: Vec<serde::de::IgnoredAny>,
    }
    let json = std::fs::read(dir.join(MANIFEST))
        .with_context(|| format!("reading {MANIFEST} (built with `floor-functions build`?)"))?;
    let Built { entry, routes } = serde_json::from_slice(&json).context(MANIFEST)?;
    // `dist/server.js` may load what's next to it.
    let built = match entry.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => entry,
    };
    let mut parts = vec![PathBuf::from(MANIFEST), built];
    let migrations = PathBuf::from("db/migrations");
    if dir.join(&migrations).is_dir() {
        parts.push(migrations);
    }
    parts.extend(f.include.iter().cloned());
    for p in parts {
        let plain = |c| matches!(c, std::path::Component::Normal(_));
        if !p.components().all(plain) {
            bail!("{}: only files under floor.toml's folder", p.display());
        }
        copy(&dir.join(&p), &stage.join(&p))?;
    }
    let usual = || (!routes.is_empty()).then(api_path);
    Ok(f.mount.clone().or_else(usual))
}

/// Copies a file, or a folder and everything in it.
fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::copy(from, to).with_context(|| format!("copying {}", from.display()))?;
    Ok(())
}

fn api() -> String {
    "api".into()
}

fn api_path() -> String {
    "/api".into()
}

/// What's being deployed, from GitHub Actions' environment or git.
struct Source {
    commit: String,
    branch: String,
    message: String,
    author: String,
    ci_url: Option<String>,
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
    }
}

fn run_build(
    dir: &Path,
    name: &str,
    cmd: &str,
    vars: &[BuildVariable],
    extra: &[(&str, &str)],
) -> anyhow::Result<()> {
    eprintln!("Building {name} ({cmd})");
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", cmd]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", cmd]);
        c
    };
    let status = c
        .current_dir(dir)
        .envs(vars.iter().map(|v| (&v.name, &v.value)))
        .envs(extra.iter().copied())
        .status()
        .with_context(|| format!("running {cmd}"))?;
    if !status.success() {
        bail!("building {name} failed");
    }
    Ok(())
}

/// The environment's build variables, from Floor. In GitHub Actions secret ones are masked, so
/// they never show in the run's log.
async fn build_env(client: &Client, project: &str) -> anyhow::Result<Vec<BuildVariable>> {
    let vars: Vec<BuildVariable> = client
        .get(&format!("/v1/projects/{project}/build-env"))
        .await?;
    if env("GITHUB_ACTIONS").is_some() {
        for v in vars.iter().filter(|v| v.secret) {
            for line in v.value.lines().filter(|l| !l.trim().is_empty()) {
                println!("::add-mask::{line}");
            }
        }
    }
    Ok(vars)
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
) -> anyhow::Result<Option<(String, String)>> {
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
    let to = if t.project.is_empty() {
        project.to_owned()
    } else {
        t.project
    };
    eprintln!("Signed in as {}, deploying to {to}", t.repository);
    Ok(Some((t.token, to)))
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

/// Sign in for `project` (from floor.toml or a `.floor` file): an operator's saved token, or in
/// GitHub Actions the run's OIDC token, which Floor trades for a deploy token of the environment
/// its branch is linked to. Returns the client and the project it deploys to.
async fn sign_in(
    client: Client,
    endpoint: &str,
    signed_in: bool,
    project: &str,
    environment: Option<&str>,
    audience: Option<&str>,
) -> anyhow::Result<(Client, String)> {
    // Each environment is a project of its own: `sac-staging` for staging.
    let mut target = match environment {
        None | Some("production") => project.to_owned(),
        Some(e) => format!("{project}-{e}"),
    };
    if signed_in {
        return Ok((client, target));
    }
    let audience = audience
        .map(str::to_owned)
        .unwrap_or_else(|| endpoint.trim_end_matches('/').to_owned());
    let client = match github_token(endpoint, project, &audience).await? {
        Some((t, to)) => {
            target = to;
            Client::new(endpoint, Some(t))?
        }
        None => client,
    };
    Ok((client, target))
}

/// The binary `cargo build --release` makes for the crate next to floor.toml.
fn crate_binary(dir: &Path, table: &str) -> anyhow::Result<(String, String)> {
    let text = std::fs::read_to_string(dir.join("Cargo.toml"))
        .with_context(|| format!("{table} needs a Cargo.toml next to floor.toml"))?;
    let cargo: toml::Value = toml::from_str(&text).context("reading Cargo.toml")?;
    let name = cargo["package"]["name"]
        .as_str()
        .context("Cargo.toml has no [package] name")?
        .to_owned();
    let version = cargo["package"]["version"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    Ok((name, version))
}

/// Builds the crate in `dir` as Floor runs it, unless told to skip that. Returns its binary.
fn cargo_build(
    dir: &Path,
    name: &str,
    bin: &str,
    build: Option<&str>,
    vars: &[BuildVariable],
    skip: bool,
) -> anyhow::Result<PathBuf> {
    if !skip {
        // Checked queries (`query!`) build from the data `floor prepare` wrote, not a database.
        let offline: &[(&str, &str)] = if dir.join(".sqlx").is_dir() {
            &[("SQLX_OFFLINE", "true")]
        } else {
            &[]
        };
        let usual = "cargo build --release --locked";
        run_build(dir, name, build.unwrap_or(usual), vars, offline)?;
        if !cfg!(target_os = "linux") {
            eprintln!(
                "  (built on {}: Floor runs Linux binaries, so deploy from CI or Linux)",
                std::env::consts::OS
            );
        }
    }
    let exe = format!("{bin}{}", std::env::consts::EXE_SUFFIX);
    Ok(release_dir(dir)?.join(exe))
}

/// Whether `[functions]` are a crate on the Rust framework, and not a JavaScript package.
fn in_rust(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && !dir.join("package.json").is_file()
}

/// Puts what a Rust binary's release needs where a JavaScript build puts its own: the binary in
/// `.floor/bin`, and the manifest it writes of itself.
async fn write_rust_manifest(
    dir: &Path,
    bin: &str,
    built: &Path,
    wait: Duration,
) -> anyhow::Result<()> {
    let old =
        || format!("{bin} printed no functions manifest: its `usefloor` must be 0.7 or later");
    let run = tokio::process::Command::new(built)
        .args(["--functions-manifest", &format!(".floor/bin/{bin}")])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    // An older framework doesn't know the flag: it starts as a backend, and stays.
    let out = tokio::time::timeout(wait, run)
        .await
        .map_err(|_| anyhow::anyhow!(old()))?
        .with_context(|| format!("running {} (built?)", built.display()))?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let manifest: serde_json::Value = serde_json::from_slice(&out.stdout).with_context(old)?;
    let bins = dir.join(".floor/bin");
    if bins.is_dir() {
        std::fs::remove_dir_all(&bins)?;
    }
    std::fs::create_dir_all(&bins)?;
    std::fs::copy(built, bins.join(bin)).with_context(|| format!("copying {}", built.display()))?;
    let text = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(dir.join(".floor/manifest.json"), text)?;
    Ok(())
}

/// Where cargo, run in `dir`, puts release binaries: `CARGO_TARGET_DIR`, else the workspace's
/// `target/`. Absolute, as `dir` is usually `.`, which has no parents to look in.
fn release_dir(dir: &Path) -> anyhow::Result<PathBuf> {
    let dir = std::path::absolute(dir).with_context(|| format!("finding {}", dir.display()))?;
    if let Some(t) = env("CARGO_TARGET_DIR") {
        return Ok(dir.join(t).join("release"));
    }
    Ok(dir
        .ancestors()
        .map(|here| here.join("target/release"))
        .find(|built| built.is_dir())
        .unwrap_or_else(|| dir.join("target/release")))
}

/// Build what floor.toml describes and pack it as one `.floor` file in `out`.
async fn build_release(
    client: &Client,
    project: &str,
    m: &Manifest,
    dir: &Path,
    args: &BuildArgs,
    out: &Path,
) -> anyhow::Result<(PathBuf, floor::bundle::Manifest)> {
    let wanted = |name: &str| args.targets.is_empty() || args.targets.iter().any(|t| t == name);
    let vars = if args.skip_build {
        Vec::new()
    } else {
        match build_env(client, project).await {
            Ok(v) => {
                eprintln!("{} build variables from Floor", v.len());
                v
            }
            Err(e) => {
                eprintln!("No build variables from Floor ({e}); building without them");
                Vec::new()
            }
        }
    };
    let work = std::env::temp_dir().join(format!("floor-build-{}", uuid::Uuid::now_v7().simple()));
    std::fs::create_dir_all(&work)?;
    let mut b = floor::bundle::Builder::new();

    for s in m.sites.iter().filter(|s| wanted(&s.name)) {
        if let (Some(cmd), false) = (&s.build, args.skip_build) {
            run_build(dir, &s.name, cmd, &vars, &[])?;
        }
        let file = work.join(format!("site-{}.tar.gz", s.name));
        std::fs::write(&file, pack(&dir.join(&s.dir))?)?;
        b.add(
            DeployTargetSpec {
                name: s.name.clone(),
                kind: Some(DeployKind::Site),
                hostname: s.hostname.clone(),
                spa: s.spa,
                spa_exclude: s.spa_exclude.clone(),
                ..Default::default()
            },
            file,
        )?;
    }

    for a in m.apps.iter().filter(|a| wanted(&a.name)) {
        if let (Some(cmd), false) = (&a.build, args.skip_build) {
            run_build(dir, &a.name, cmd, &vars, &[])?;
        }
        let file = work.join(format!("app-{}.tar.gz", a.name));
        std::fs::write(&file, pack(&dir.join(&a.dir))?)?;
        b.add(
            DeployTargetSpec {
                name: a.name.clone(),
                kind: Some(DeployKind::App),
                hostname: a.hostname.clone(),
                run: Some(a.run.clone()),
                health_path: a.health.clone(),
                memory_mb: a.memory_mb,
                cpu: a.cpu,
                idle_secs: a.idle.map(|d| d.as_secs()),
                outbound: a.outbound.clone(),
                ..Default::default()
            },
            file,
        )?;
    }

    let mut version = m.version.clone();
    if let Some(be) = m.backend.as_ref().filter(|be| wanted(&be.name)) {
        let (bin, crate_version) = crate_binary(dir, "[backend]")?;
        if version.is_none() && !crate_version.is_empty() {
            version = Some(crate_version);
        }
        let built = cargo_build(
            dir,
            &be.name,
            &bin,
            be.build.as_deref(),
            &vars,
            args.skip_build,
        )?;
        let stage = work.join(format!("backend-{}", be.name));
        std::fs::create_dir_all(&stage)?;
        std::fs::copy(&built, stage.join(&bin))
            .with_context(|| format!("copying {} (built?)", built.display()))?;
        match backend_permissions(&built) {
            Ok(p) => {
                std::fs::create_dir_all(stage.join(".floor"))?;
                std::fs::write(stage.join(".floor/permissions.json"), p.to_string())?;
            }
            // Built for another machine, say. Only what the deploy shows of it is missing, unless
            // it names organization roles.
            Err(e) => eprintln!(
                "  {}: can't read its permissions ({e:#}), so the deploy won't show or change \
                 who may do what",
                be.name
            ),
        }
        let file = work.join(format!("app-{}.tar.gz", be.name));
        std::fs::write(&file, pack(&stage)?)?;
        b.add(
            DeployTargetSpec {
                name: be.name.clone(),
                kind: Some(DeployKind::App),
                hostname: Some(be.mount.clone()),
                run: Some(format!("./{bin}")),
                // Its db/migrations, as a step of the deploy before the new version starts.
                migrate: Some(format!("./{bin} --migrate")),
                health_path: be.health.clone(),
                memory_mb: be.memory_mb,
                cpu: be.cpu,
                idle_secs: be.idle.map(|d| d.as_secs()),
                outbound: be.outbound.clone(),
                ..Default::default()
            },
            file,
        )?;
    }

    if let Some(f) = m.functions.as_ref().filter(|f| wanted(&f.name)) {
        if in_rust(dir) {
            let (bin, crate_version) = crate_binary(dir, "[functions]")?;
            if version.is_none() && !crate_version.is_empty() {
                version = Some(crate_version);
            }
            let built = cargo_build(
                dir,
                &f.name,
                &bin,
                f.build.as_deref(),
                &vars,
                args.skip_build,
            )?;
            write_rust_manifest(dir, &bin, &built, Duration::from_secs(30))
                .await
                .with_context(|| format!("functions {}", f.name))?;
        } else if !args.skip_build {
            let usual = "bun install --frozen-lockfile && bun run build";
            run_build(
                dir,
                &f.name,
                f.build.as_deref().unwrap_or(usual),
                &vars,
                &[],
            )?;
        }
        let stage = work.join(format!("functions-{}", f.name));
        let mount =
            stage_functions(dir, f, &stage).with_context(|| format!("functions {}", f.name))?;
        let file = work.join(format!("app-{}.tar.gz", f.name));
        std::fs::write(&file, pack(&stage)?)?;
        b.add(
            DeployTargetSpec {
                name: f.name.clone(),
                kind: Some(DeployKind::App),
                functions: true,
                hostname: mount,
                memory_mb: f.memory_mb,
                cpu: f.cpu,
                idle_secs: f.idle.map(|d| d.as_secs()),
                outbound: f.outbound.clone(),
                ..Default::default()
            },
            file,
        )?;
    }

    let src = source(&args.message);
    let short: String = src.commit.chars().take(7).collect();
    let version = match version {
        Some(v) if !short.is_empty() => format!("{v}+{short}"),
        Some(v) => v,
        None if !short.is_empty() => short.clone(),
        None => "0.0.0".into(),
    };
    let release = floor::bundle::release_name(&m.project, &version);
    std::fs::create_dir_all(out)?;
    let file = out.join(format!("{release}.floor"));
    let manifest = b.write(
        floor::bundle::Manifest {
            format: floor::bundle::FORMAT,
            project: m.project.clone(),
            release,
            version,
            commit: src.commit,
            branch: src.branch,
            message: src.message,
            author: src.author,
            ci_url: src.ci_url,
            built_at: time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            targets: Vec::new(),
        },
        &file,
    )?;
    let _ = std::fs::remove_dir_all(&work);
    if manifest.targets.is_empty() {
        bail!("nothing to build in {}", args.config.display());
    }
    let size = std::fs::metadata(&file)?.len();
    eprintln!(
        "{} ({} target{}, {} KB)",
        file.display(),
        manifest.targets.len(),
        if manifest.targets.len() == 1 { "" } else { "s" },
        size.div_ceil(1024)
    );
    Ok((file, manifest))
}

fn read_manifest(config: &Path) -> anyhow::Result<(Manifest, PathBuf)> {
    let text =
        std::fs::read_to_string(config).with_context(|| format!("reading {}", config.display()))?;
    let m: Manifest =
        toml::from_str(&text).with_context(|| format!("parsing {}", config.display()))?;
    let dir = config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    Ok((m, dir))
}

/// `floor build`: the `.floor` file, without deploying it.
pub async fn build(
    client: Client,
    endpoint: &str,
    signed_in: bool,
    args: BuildArgs,
) -> anyhow::Result<()> {
    let (m, dir) = read_manifest(&args.config)?;
    let (client, project) = sign_in(
        client,
        endpoint,
        signed_in,
        &m.project,
        args.environment.as_deref(),
        args.audience.as_deref(),
    )
    .await?;
    let out = args.out.clone().unwrap_or_else(|| PathBuf::from("."));
    let (file, _) = build_release(&client, &project, &m, &dir, &args, &out).await?;
    println!("{}", file.display());
    Ok(())
}

/// `floor deploy`: build the `.floor` file (or take one) and ship it.
pub async fn deploy(
    client: Client,
    endpoint: &str,
    signed_in: bool,
    args: DeployArgs,
    json: bool,
) -> anyhow::Result<()> {
    let given = match args.build.targets.as_slice() {
        [one] if one.ends_with(".floor") => Some(PathBuf::from(one)),
        _ => None,
    };
    let (file, manifest, toml_manifest) = match given {
        Some(file) => {
            let manifest = floor::bundle::read_manifest(&file)?;
            (file, manifest, None)
        }
        None => {
            let (m, dir) = read_manifest(&args.build.config)?;
            (
                PathBuf::new(),
                floor::bundle::Manifest {
                    format: 0,
                    project: m.project.clone(),
                    release: String::new(),
                    version: String::new(),
                    commit: String::new(),
                    branch: String::new(),
                    message: String::new(),
                    author: String::new(),
                    ci_url: None,
                    built_at: String::new(),
                    targets: Vec::new(),
                },
                Some((m, dir)),
            )
        }
    };
    let (client, project) = sign_in(
        client,
        endpoint,
        signed_in,
        &manifest.project,
        args.build.environment.as_deref(),
        args.build.audience.as_deref(),
    )
    .await?;
    let (file, manifest) = match &toml_manifest {
        Some((m, dir)) => {
            let out = args
                .build
                .out
                .clone()
                .unwrap_or_else(|| std::env::temp_dir().join("floor-releases"));
            build_release(&client, &project, m, dir, &args.build, &out).await?
        }
        None => (file, manifest),
    };

    eprintln!("Shipping {} to {project}", manifest.release);
    let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    let (body, _) = client
        .bytes(
            Method::POST,
            &format!("/v1/projects/{project}/bundles"),
            Some((bytes, "application/x-tar")),
        )
        .await?;
    let started: Vec<Deployment> = serde_json::from_slice(&body)?;
    let mut done = Vec::new();
    for d in started {
        done.push(match d.status {
            DeployStatus::Ready | DeployStatus::Failed | DeployStatus::Removed => d,
            _ => {
                eprintln!("{} ({})", d.target, d.id);
                follow(&client, &project, d.id).await?
            }
        });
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
    Show { project: String, id: uuid::Uuid },
    /// Copy a ready preview to production.
    Promote { project: String, id: uuid::Uuid },
    /// Serve an earlier ready deployment again.
    Rollback { project: String, id: uuid::Uuid },
    /// Remove a pull request's previews (CI does this when the PR closes).
    RemovePreview { project: String, pr: i32 },
    /// Stop serving a target everywhere (its history stays).
    Retire { project: String, target: String },
    /// GitHub repositories that deploy to a project.
    Repos { project: Option<String> },
    /// Let a repository's GitHub Actions deploy to a project.
    Link {
        project: String,
        repository: String,
        #[arg(long, default_value = "main")]
        branch: String,
    },
    /// Stop a repository from deploying this project. What it deployed keeps running.
    Unlink { project: String, repository: String },
    /// Variables apps get, per environment.
    Vars { project: String },
    /// Set a variable; apps get it on their next deploy. Without a value it's asked for (or read
    /// from stdin), which keeps a secret out of shell history.
    SetVar {
        project: String,
        name: String,
        value: Option<String>,
        /// production, preview or all.
        #[arg(long, default_value = "all")]
        env: String,
        /// Never shown again.
        #[arg(long)]
        secret: bool,
    },
    /// Remove a variable; apps lose it on their next deploy.
    RmVar {
        project: String,
        name: String,
        #[arg(long, default_value = "all")]
        env: String,
    },
}

/// `floor build-env`: the environment's build variables, for a build step of its own. In GitHub
/// Actions they're added to `$GITHUB_ENV` (secrets masked) for the steps that follow; elsewhere
/// they're printed as `export` lines for `eval`.
pub async fn print_build_env(
    client: Client,
    endpoint: &str,
    signed_in: bool,
    args: BuildEnvArgs,
) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let m: Manifest =
        toml::from_str(&text).with_context(|| format!("parsing {}", args.config.display()))?;
    let mut project = match args.environment.as_deref() {
        None | Some("production") => m.project.clone(),
        Some(e) => format!("{}-{e}", m.project),
    };
    let client = if signed_in {
        client
    } else {
        let audience = args
            .audience
            .clone()
            .unwrap_or_else(|| endpoint.trim_end_matches('/').to_owned());
        match github_token(endpoint, &m.project, &audience).await? {
            Some((t, to)) => {
                project = to;
                Client::new(endpoint, Some(t))?
            }
            None => client,
        }
    };
    let vars = build_env(&client, &project).await?;
    match env("GITHUB_ENV") {
        Some(path) => {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .with_context(|| format!("opening {path}"))?;
            for v in &vars {
                // GitHub's heredoc form, so values with newlines survive.
                let mark = format!("FLOOR_{}", uuid::Uuid::now_v7().simple());
                writeln!(f, "{}<<{mark}\n{}\n{mark}", v.name, v.value)?;
            }
            eprintln!(
                "{} build variables from Floor for the next steps",
                vars.len()
            );
        }
        None => {
            for v in &vars {
                println!("export {}='{}'", v.name, v.value.replace('\'', "'\\''"));
            }
        }
    }
    Ok(())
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
            let mut of = "deployments?limit=50".to_owned();
            if let Some(t) = &target {
                of.push_str(&format!("&target={t}"));
            }
            let mut list: Vec<Deployment> = client
                .rows(project.as_deref(), &format!("/v1/admin/{of}"), &of)
                .await?;
            list.sort_by_key(|d| std::cmp::Reverse(d.created_at));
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
            let list: Vec<LinkedRepo> = client
                .rows(project.as_deref(), "/v1/admin/repos", "repos")
                .await?;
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
            let value = match value {
                Some(value) => value,
                None => {
                    let typed = crate::read_secret(&format!("Value of {name}: "))?;
                    if typed.is_empty() {
                        bail!("no value given for {name}");
                    }
                    typed
                }
            };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_toml_refuses_unknown_keys() {
        let ok = r#"
            project = "sac"
            [[apps]]
            name = "api"
            dir = "dist/api"
            run = "./sac-api"
            hostname = "sac.example.com/api"
        "#;
        let m: Manifest = toml::from_str(ok).unwrap();
        assert_eq!(m.apps[0].hostname.as_deref(), Some("sac.example.com/api"));
        // `mount` belongs to [backend]; on an app it's a mistake, not something to drop quietly.
        let typo = ok.replace("hostname =", "mount =");
        let e = toml::from_str::<Manifest>(&typo).unwrap_err().to_string();
        assert!(e.contains("mount"), "{e}");
    }

    #[test]
    fn a_backend_says_who_may_do_what() {
        let said = permissions_of(&serde_json::json!({
            "routes": [
                { "method": "POST", "path": "/api/gates/{lane}/open", "auth": { "can": "gates:open" } },
                { "method": "GET", "path": "/api/reports", "auth": { "roles": ["admin"] } },
                { "method": "GET", "path": "/api/health", "auth": "public" },
            ],
            "websockets": [{ "path": "/api/live", "auth": "signed_in" }],
            "channels": [{ "name": "lanes", "can": "gates:open" }, { "name": "news", "can": null }],
            "permissions": [{ "permission": "gates:open", "roles": ["admin"], "org_roles": ["guard"] }],
        }))
        .unwrap();
        assert_eq!(
            said,
            serde_json::json!({
                "permissions": { "gates:open": { "roles": ["admin"], "org_roles": ["guard"] } },
                "checks": [
                    { "what": "POST /api/gates/{lane}/open", "can": "gates:open" },
                    { "what": "GET /api/reports", "roles": ["admin"] },
                    { "what": "channel lanes", "can": "gates:open" },
                ],
            })
        );
        assert!(permissions_of(&serde_json::json!({ "routes": [] })).is_err());
        assert!(backend_permissions(Path::new("/bin/false")).is_err());
    }

    #[test]
    fn functions_ship_what_they_need_and_no_more() {
        let dir = std::env::temp_dir().join(format!("floor-ship-{}", uuid::Uuid::now_v7()));
        let write = |path: &str, text: &str| {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write(".floor/manifest.json", r#"{ "entry": "dist/server.js" }"#);
        write(".floor/entry.ts", "");
        write("dist/server.js", "");
        write("dist/chunks/a.js", "");
        write("db/migrations/0001_a.sql", "");
        write("templates/hello.html", "");
        write(".env", "SECRET=1");
        write("node_modules/hono/index.js", "");
        let spec = |text: &str| toml::from_str::<FunctionsSpec>(text).unwrap();
        let stage = dir.join("stage");
        let at = stage_functions(&dir, &spec(r#"include = ["templates"]"#), &stage).unwrap();
        assert_eq!(at, None);
        let mut files = Vec::new();
        let mut folders = vec![stage.clone()];
        while let Some(f) = folders.pop() {
            for e in std::fs::read_dir(f).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    folders.push(p);
                } else {
                    let rel = p.strip_prefix(&stage).unwrap();
                    files.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        files.sort();
        assert_eq!(
            files,
            [
                ".floor/manifest.json",
                "db/migrations/0001_a.sql",
                "dist/chunks/a.js",
                "dist/server.js",
                "templates/hello.html"
            ]
        );
        let out = stage_functions(&dir, &spec(r#"include = ["../other"]"#), &stage);
        assert!(out.unwrap_err().to_string().contains("../other"));

        // With routes they answer somewhere: under /api, as a backend does, or where it says.
        write(
            ".floor/manifest.json",
            r#"{ "entry": "dist/server.js", "routes": [{ "method": "GET", "path": "/api/a" }] }"#,
        );
        let at = |text: &str| stage_functions(&dir, &spec(text), &stage).unwrap();
        assert_eq!(at("").as_deref(), Some("/api"));
        let own = r#"mount = "gate.example.com/v2""#;
        assert_eq!(at(own).as_deref(), Some("gate.example.com/v2"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_workspaces_binaries_are_found_from_its_crate() {
        let at = release_dir(Path::new(".")).unwrap();
        assert!(
            at.is_absolute() && at.ends_with("release"),
            "{}",
            at.display()
        );
        let top = std::env::temp_dir().join(format!("floor-ws-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(top.join("target/release")).unwrap();
        std::fs::create_dir_all(top.join("apps/gate")).unwrap();
        if env("CARGO_TARGET_DIR").is_none() {
            let found = release_dir(&top.join("apps/gate")).unwrap();
            assert_eq!(found, top.join("target/release"));
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_crate_says_itself_what_its_functions_are() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("floor-rust-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(dir.join("db/migrations")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        std::fs::write(dir.join("db/migrations/0001_a.sql"), "").unwrap();
        assert!(in_rust(&dir));
        // Stands in for what cargo built.
        let program = |text: &str| {
            let p = dir.join("built");
            std::fs::write(&p, format!("#!/bin/sh\n{text}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let says =
            r#"[ "$1" = --functions-manifest ] && echo "{ \"entry\": \"$2\", \"routes\": [1] }""#;
        let ask = async |text: &str| {
            write_rust_manifest(&dir, "gate", &program(text), Duration::from_secs(2)).await
        };
        ask(says).await.unwrap();
        let spec: FunctionsSpec = toml::from_str("").unwrap();
        let stage = dir.join("stage");
        let at = stage_functions(&dir, &spec, &stage).unwrap();
        assert_eq!(at.as_deref(), Some("/api"));
        for f in [
            ".floor/manifest.json",
            ".floor/bin/gate",
            "db/migrations/0001_a.sql",
        ] {
            assert!(stage.join(f).is_file(), "{f}");
        }
        assert!(!stage.join("Cargo.toml").exists());

        // Its own reason for not being functions, and a framework that doesn't know the question.
        let e = ask("echo 'no #[ws]' >&2; exit 1").await.unwrap_err();
        assert!(e.to_string().contains("no #[ws]"));
        for serves in ["echo serving", "exec sleep 60"] {
            let e = ask(serves).await.unwrap_err();
            assert!(e.to_string().contains("0.7"), "{e}");
        }
        // A JavaScript package may have a crate next to it (a native part).
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        assert!(!in_rust(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
