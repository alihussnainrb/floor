//! `floor new` and `floor dev`: making a backend on the Floor framework, and running it against
//! Floor while you edit it (docs/framework.md).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::client::Client;
use crate::dev_functions::{Start, Tunnel};

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct NewArgs {
    #[command(subcommand)]
    what: Option<NewCmd>,
    /// Its name: a folder of that name is made here.
    name: Option<String>,
    /// Functions in TypeScript, which Floor starts on demand, in place of a Rust backend.
    #[arg(long)]
    ts: bool,
    /// Rust functions, which Floor starts on demand, in place of a backend that stays up.
    #[arg(long, conflicts_with = "ts")]
    functions: bool,
    /// The project it serves (default: its name).
    #[arg(long)]
    project: Option<String>,
    /// The Floor framework from a checkout of Floor (its root) instead of git.
    #[arg(long)]
    floor_path: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum NewCmd {
    /// A route: `floor new route visits/[id] --can visits:read`.
    Route(NewRoute),
    /// A tick (`--every 30s`), a schedule (`--cron "0 2 * * *"`) or a queue's jobs
    /// (`--queue receipts`).
    Job(NewJob),
    /// An MQTT handler: `floor new mqtt events --filter +/events`.
    Mqtt(NewMqtt),
}

#[derive(Args)]
pub struct NewRoute {
    /// Its path under api/: `visits`, `visits/[id]`, `gates/[lane]/open`.
    pub(crate) path: String,
    /// get, post, put, patch or delete.
    #[arg(long, default_value = "get")]
    method: String,
    /// Anyone may call it.
    #[arg(long, conflicts_with_all = ["role", "can"])]
    pub(crate) public: bool,
    /// Callers with this role (or several: "admin, guard").
    #[arg(long, conflicts_with = "can")]
    pub(crate) role: Option<String>,
    /// Callers whose roles permissions.rs allows `resource:action`.
    #[arg(long)]
    pub(crate) can: Option<String>,
}

#[derive(Args)]
pub struct NewJob {
    pub(crate) name: String,
    /// A tick: 500ms, 30s, 5m, 1h.
    #[arg(long, conflicts_with_all = ["queue", "cron"], required_unless_present_any = ["queue", "cron"])]
    every: Option<String>,
    /// Jobs from this queue.
    #[arg(long, conflicts_with = "cron")]
    pub(crate) queue: Option<String>,
    /// A schedule in the project's time zone: "0 2 * * *", @hourly, @daily.
    #[arg(long)]
    pub(crate) cron: Option<String>,
    #[arg(long, default_value_t = 1)]
    pub(crate) concurrency: u16,
}

#[derive(Args)]
pub struct NewMqtt {
    pub(crate) name: String,
    /// Inside the project's prefix: `+/events` is `<project>/+/events`.
    #[arg(long, default_value = "+/events")]
    pub(crate) filter: String,
}

#[derive(Args)]
pub struct PrepareArgs {
    /// The database to check against (default: `<name>_dev` on the local Postgres, as `floor
    /// dev` uses; made if missing).
    #[arg(long, env = "DATABASE_URL")]
    database_url: Option<String>,
}

#[derive(Args)]
pub struct TestArgs {
    /// A Postgres the tests may create (and drop) databases on (default: `FLOOR_DEV_POSTGRES`,
    /// else the dev compose's).
    #[arg(long, env = "FLOOR_TEST_DATABASE_URL")]
    postgres: Option<String>,
    /// Passed to `cargo test`: a test's name, `-- --nocapture`, …
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    cargo_args: Vec<String>,
}

#[derive(Args)]
pub struct DevArgs {
    /// The project or environment to run against, e.g. `gates-dev` (default: floor.toml's).
    #[arg(long)]
    project: Option<String>,
    /// The HTTP port here.
    #[arg(long, default_value_t = 3000)]
    port: u16,
    /// Its database (default: `<name>_dev` on the local Postgres, made if missing).
    #[arg(long, env = "DATABASE_URL")]
    database_url: Option<String>,
    /// Where the link is (default: floord's socket when floord is on this machine, else its
    /// API's `/v1/link` over a WebSocket).
    #[arg(long)]
    link: Option<String>,
    /// Where the TypeScript client goes (default: web/src/floor.gen.ts when web/ exists).
    #[arg(long)]
    ts: Option<PathBuf>,
    /// Take the project's events from its deployed functions while this runs (functions only).
    #[arg(long)]
    events: bool,
    /// Run the dashboard's dev server too (`bun run dev` in web/).
    #[arg(long)]
    web: bool,
    /// Build, start, wait this many seconds, stop: for checks and CI.
    #[arg(long, hide = true)]
    once: Option<u64>,
}

// ---------------------------------------------------------------- floor new

pub(crate) fn write_new(path: &Path, body: &str) -> anyhow::Result<()> {
    if path.exists() {
        bail!("{} is there already", path.display());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, body)?;
    println!("  {}", path.display());
    Ok(())
}

/// The `usefloor` a new project asks for: `0.7` for a CLI 0.7.1, and a beta exactly, because a
/// plain `0.7` never takes one.
fn crate_version(cli: &str) -> String {
    match cli.rsplit_once('.') {
        Some((minor, _)) if !cli.contains('-') => minor.to_owned(),
        _ => format!("={cli}"),
    }
}

fn rust_ident(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

pub fn new(args: NewArgs) -> anyhow::Result<()> {
    match args.what {
        Some(NewCmd::Route(r)) => new_route(r),
        Some(NewCmd::Job(j)) => new_job(j),
        Some(NewCmd::Mqtt(m)) => new_mqtt(m),
        None => {
            let name = args.name.context(
                "floor new <name> makes a backend, or functions with --ts; floor new route|job|mqtt adds to one",
            )?;
            let project = args.project.as_deref().unwrap_or(&name);
            let floor_path = args.floor_path.as_deref();
            check_name(&name)?;
            if args.ts {
                return crate::new_ts::project(&name, project, floor_path);
            }
            new_backend(&name, project, floor_path, args.functions)
        }
    }
}

/// The root of a checkout of Floor, as a manifest's path.
pub(crate) fn checkout(p: &Path) -> String {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let p = p.display().to_string().replace('\\', "/");
    p.trim_start_matches("//?/").to_owned()
}

fn check_name(name: &str) -> anyhow::Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        bail!("its name is lowercase letters, digits and dashes");
    }
    if Path::new(name).exists() {
        bail!("{name} is there already");
    }
    Ok(())
}

fn new_backend(
    name: &str,
    project: &str,
    floor_path: Option<&Path>,
    functions: bool,
) -> anyhow::Result<()> {
    let root = PathBuf::from(name);
    let krate = rust_ident(name);
    // One crate, usefloor (its library is `floor`): the framework, and its build step for
    // build.rs. From crates.io, or a checkout of Floor.
    let source = match floor_path {
        Some(p) => {
            format!(
                "package = \"usefloor\", path = \"{}/crates/floor\"",
                checkout(p)
            )
        }
        // This CLI's own version, as `0.4`: the crate it was built with.
        None => {
            let version = crate_version(env!("CARGO_PKG_VERSION"));
            format!("package = \"usefloor\", version = \"{version}\"")
        }
    };
    println!("making {name}:");
    write_new(
        &root.join("Cargo.toml"),
        &format!(
            r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
floor = {{ {source} }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
sqlx = {{ version = "0.9", default-features = false, features = ["postgres", "runtime-tokio", "tls-rustls-ring-webpki", "uuid", "time", "json", "migrate", "macros"] }}

[dev-dependencies]
tokio = {{ version = "1", features = ["macros", "rt-multi-thread"] }}

[build-dependencies]
# The same crate: its build step finds the routes and triggers in api/, on/ and jobs/.
floor = {{ {source}, default-features = false, features = ["build"] }}

# A crate of its own, wherever it sits.
[workspace]
"#
        ),
    )?;
    let floor_toml = if functions {
        format!(
            "project = \"{project}\"\n\n# `floor deploy` ships this crate as the project's functions: Floor starts them when a request\n# or an event comes, and stops them when they're quiet (docs/functions.md).\n[functions]\nmemory_mb = 64\n"
        )
    } else {
        format!(
            "project = \"{project}\"\n\n# `floor deploy` ships this crate as the project's backend (docs/deploys.md).\n[backend]\n# The path it serves under, on the project's own address. With several hostnames, name one:\n# mount = \"{project}.example.com/api\"\nmount = \"/api\"\nhealth = \"/api/health\"\n# The most it may use: a backend rarely needs a whole core.\nmemory_mb = 128\ncpu = 0.5\n"
        )
    };
    write_new(&root.join("floor.toml"), &floor_toml)?;
    write_new(
        &root.join("build.rs"),
        "fn main() {\n    floor::build::generate();\n}\n",
    )?;
    write_new(
        &root.join("src/lib.rs"),
        &format!(
            "//! {name}: a backend on the Floor framework. Routes are files in api/, triggers in on/ and\n//! jobs/, migrations in db/migrations/.\n\nfloor::app!();\n"
        ),
    )?;
    write_new(
        &root.join("src/main.rs"),
        &format!("fn main() -> std::process::ExitCode {{\n    floor::run({krate}::app())\n}}\n"),
    )?;
    write_new(
        &root.join("api/health.rs"),
        "use floor::prelude::*;\n\n#[get(public)]\npub async fn get(_cx: Cx) -> Result<&'static str> {\n    Ok(\"ok\")\n}\n",
    )?;
    write_new(
        &root.join("permissions.rs"),
        "// Roles × resources × actions, for `#[get(can = \"things:read\")]` and `cx.can(…)`.\nfloor::permissions! {\n    things: { read: [admin], write: [admin] },\n}\n",
    )?;
    write_new(
        &root.join("channels.rs"),
        "// Realtime channels and their messages, e.g.\n// floor::channel!(pub Updates = \"updates\", crate::Update);\n",
    )?;
    write_new(
        &root.join("db/migrations/0001_init.sql"),
        "-- The backend's tables.\nselect 1;\n",
    )?;
    write_new(
        &root.join("tests/app.rs"),
        &format!(
            "use floor::testing::TestApp;\n\n// Needs FLOOR_TEST_DATABASE_URL, a Postgres the tests may create databases on.\n#[tokio::test]\nasync fn it_answers() {{\n    let t = TestApp::start({krate}::app()).await;\n    assert_eq!(t.get(\"/api/health\", None).await.text(), \"ok\");\n    t.close().await;\n}}\n"
        ),
    )?;
    write_new(&root.join(".gitignore"), "/target\nweb/node_modules/\n")?;
    write_new(
        &root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )?;
    println!("\nnext:\n  cd {name}\n  floor new route things --can things:read\n  floor dev");
    Ok(())
}

/// The folder this is run in, when it's functions in TypeScript.
fn in_ts() -> anyhow::Result<Option<PathBuf>> {
    let root = std::env::current_dir()?;
    Ok(crate::new_ts::is_ts(&root).then_some(root))
}

/// The backend this is run in: its folder and package name.
fn here() -> anyhow::Result<(PathBuf, String)> {
    let root = std::env::current_dir()?;
    let manifest = std::fs::read_to_string(root.join("Cargo.toml"))
        .context("no Cargo.toml here: run this in a backend's folder")?;
    let manifest: toml::Value = toml::from_str(&manifest).context("reading Cargo.toml")?;
    let name = manifest
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .context("Cargo.toml has no package name")?
        .to_owned();
    if !["api", "on", "jobs"].iter().any(|d| root.join(d).is_dir())
        && !root.join("build.rs").is_file()
    {
        bail!("{name} has no api/, on/ or jobs/: is it a Floor backend?");
    }
    Ok((root, name))
}

fn new_route(r: NewRoute) -> anyhow::Result<()> {
    let method = r.method.to_ascii_lowercase();
    if !["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
        bail!("--method is get, post, put, patch or delete");
    }
    if let Some(root) = in_ts()? {
        return crate::new_ts::route(&root, &r, &method);
    }
    let (root, _) = here()?;
    let rel = r
        .path
        .trim_start_matches('/')
        .trim_start_matches("api/")
        .trim_end_matches(".rs");
    let file = if rel.is_empty() || rel.ends_with('/') {
        root.join("api").join(rel).join("index.rs")
    } else {
        root.join("api").join(format!("{rel}.rs"))
    };
    let auth = if r.public {
        "public".to_owned()
    } else if let Some(role) = &r.role {
        format!("roles = \"{role}\"")
    } else if let Some(p) = &r.can {
        if !p.contains(':') {
            bail!("--can is resource:action");
        }
        format!("can = \"{p}\"")
    } else {
        "signed_in".to_owned()
    };
    let params: Vec<String> = rel
        .split('/')
        .filter_map(|s| s.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
        .map(|s| rust_ident(s.trim_start_matches("...")))
        .collect();
    let mut args = vec!["cx: Cx".to_owned()];
    match params.len() {
        0 => {}
        1 => args.push(format!("Path({}): Path<String>", params[0])),
        n => args.push(format!(
            "Path(({})): Path<({})>",
            params.join(", "),
            vec!["String"; n].join(", ")
        )),
    }
    let mut used: Vec<String> = std::iter::once("&cx".to_owned())
        .chain(params.iter().map(|p| format!("&{p}")))
        .collect();
    if ["post", "put", "patch"].contains(&method.as_str()) {
        args.push("Json(input): Json<serde_json::Value>".into());
        used.push("&input".into());
    }
    let url = route_url(rel);
    let handler = format!(
        "\n#[{method}({auth})]\npub async fn {method}({}) -> Result<Json<serde_json::Value>> {{\n    let _ = {};\n    Ok(Json(serde_json::json!({{ \"todo\": \"{} {url}\" }})))\n}}\n",
        args.join(", "),
        if used.len() == 1 {
            used[0].clone()
        } else {
            format!("({})", used.join(", "))
        },
        method.to_uppercase()
    );
    if file.exists() {
        let mut src = std::fs::read_to_string(&file)?;
        if src.contains(&format!("pub async fn {method}(")) {
            bail!("{} already has {method}", file.display());
        }
        src.push_str(&handler);
        std::fs::write(&file, src)?;
        println!("added {} to {}", method.to_uppercase(), file.display());
    } else {
        write_new(
            &file,
            &format!("//! {url}\n\nuse floor::prelude::*;\n{handler}"),
        )?;
    }
    if let Some((resource, action)) = r.can.as_deref().and_then(|c| c.split_once(':')) {
        let file = root.join("permissions.rs");
        let src = std::fs::read_to_string(&file).unwrap_or_default();
        match with_permission(&src, resource, action) {
            Permission::There => {}
            Permission::Added(new) => {
                std::fs::write(&file, new)?;
                println!("added {resource}:{action} for admin to permissions.rs");
            }
            Permission::ByHand => println!(
                "permissions.rs doesn't have {resource}:{action} yet: add `{resource}: {{ {action}: [admin] }},`, or the backend won't start"
            ),
        }
    }
    Ok(())
}

/// `visits/[id]` → `/api/visits/{id}`, as the build step reads the file's path.
pub(crate) fn route_url(rel: &str) -> String {
    let mut url = String::from("/api");
    for s in rel.split('/').filter(|s| !s.is_empty() && *s != "index") {
        let param = s.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
        url += &match param {
            Some(p) => match p.strip_prefix("...") {
                Some(rest) => format!("/{{*{rest}}}"),
                None => format!("/{{{p}}}"),
            },
            None => format!("/{s}"),
        };
    }
    url
}

#[derive(Debug, PartialEq)]
enum Permission {
    There,
    Added(String),
    /// permissions.rs isn't written the usual way: say what to add.
    ByHand,
}

/// `permissions.rs` with `resource: { action: [admin] }` in it. A `can` it doesn't define stops
/// the backend when it starts, so `floor new route --can` adds it.
fn with_permission(src: &str, resource: &str, action: &str) -> Permission {
    let ident = |s: &str| {
        !s.is_empty()
            && !s.starts_with(|c: char| c.is_ascii_digit())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let Some(open) = src
        .find("permissions!")
        .and_then(|i| src[i..].find('{').map(|j| i + j + 1))
    else {
        return Permission::ByHand;
    };
    if !ident(resource) || !ident(action) {
        return Permission::ByHand;
    }
    // `visits: { read: […] }` past `from`: where `key` starts, and where its value does.
    let entry = |from: usize, to: usize, key: &str| {
        let mut at = from;
        while let Some(i) = src[at..to].find(key).map(|i| at + i) {
            at = i + key.len();
            let alone = !src[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
            let rest = src[at..to].trim_start();
            if alone && let Some(value) = rest.strip_prefix(':') {
                return Some(to - value.len());
            }
        }
        None
    };
    let Some(value) = entry(open, src.len(), resource) else {
        // On a line of its own, right after the opening brace.
        let line = format!("\n    {resource}: {{ {action}: [admin] }},");
        return Permission::Added(format!("{}{line}{}", &src[..open], &src[open..]));
    };
    let Some(inner) = src[value..]
        .trim_start()
        .strip_prefix('{')
        .map(|r| src.len() - r.len())
    else {
        return Permission::ByHand;
    };
    let Some(close) = src[inner..].find('}').map(|i| inner + i) else {
        return Permission::ByHand;
    };
    if entry(inner, close, action).is_some() {
        return Permission::There;
    }
    let kept = src[..close].trim_end();
    let comma = if kept.ends_with([',', '{']) { "" } else { "," };
    Permission::Added(format!("{kept}{comma} {action}: [admin] {}", &src[close..]))
}

fn new_job(j: NewJob) -> anyhow::Result<()> {
    if let Some(root) = in_ts()? {
        return crate::new_ts::job(&root, &j);
    }
    let (root, _) = here()?;
    let f = rust_ident(&j.name);
    let body = match (&j.every, &j.queue) {
        _ if j.cron.is_some() => format!(
            "use floor::prelude::*;

// Runs as a job: one that falls during a deploy runs on the new version.
#[cron(\"{}\")]
pub async fn {f}(cx: Cx) -> Result<()> {{
    let _ = &cx;
    Ok(())
}}
",
            j.cron.as_deref().unwrap_or_default()
        ),
        (Some(every), _) => format!(
            "use floor::prelude::*;\n\n#[every(\"{every}\")]\npub async fn {f}(cx: Cx) -> Result<()> {{\n    let _ = &cx;\n    Ok(())\n}}\n"
        ),
        (None, Some(q)) => format!(
            "use floor::prelude::*;\n\n// An Err fails the job; its queue retries it with backoff.\n#[job(queue = \"{q}\", concurrency = {})]\npub async fn {f}(cx: Cx, job: Job<serde_json::Value>) -> Result<()> {{\n    let _ = (&cx, &job);\n    Ok(())\n}}\n",
            j.concurrency
        ),
        (None, None) => bail!("--every 30s, --cron \"0 2 * * *\", or --queue <name>"),
    };
    write_new(&root.join("jobs").join(format!("{}.rs", j.name)), &body)
}

fn new_mqtt(m: NewMqtt) -> anyhow::Result<()> {
    if let Some(root) = in_ts()? {
        return crate::new_ts::mqtt(&root, &m);
    }
    let (root, _) = here()?;
    let f = rust_ident(&m.name);
    write_new(
        &root.join("on/mqtt").join(format!("{}.rs", m.name)),
        &format!(
            "use floor::prelude::*;\n\n// Delivery is at least once: notice a message seen before.\n#[mqtt(\"{}\")]\npub async fn {f}(cx: Cx, msg: Mqtt<serde_json::Value>) -> Result<()> {{\n    let _ = (&cx, &msg);\n    Ok(())\n}}\n",
            m.filter
        ),
    )
}

// ---------------------------------------------------------------- floor dev

/// What's being written here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum App {
    /// A Rust backend that stays up, on the link.
    Backend,
    /// Functions, which Floor would start on demand: a crate or a JavaScript package.
    Rust,
    Ts,
}

/// The app this is run in: its folder, its name and what it is.
fn app_here(floor_toml: Option<&toml::Value>) -> anyhow::Result<(PathBuf, String, App)> {
    let root = std::env::current_dir()?;
    let functions = floor_toml.is_some_and(|t| t.get("functions").is_some());
    let package = std::fs::read_to_string(root.join("package.json")).ok();
    if let Some(package) = package
        && (crate::new_ts::is_ts(&root) || functions && !root.join("Cargo.toml").is_file())
    {
        let package: Value = serde_json::from_str(&package).context("reading package.json")?;
        let name = package["name"].as_str().unwrap_or("functions");
        let name = name.rsplit('/').next().unwrap_or(name).to_owned();
        return Ok((root, name, App::Ts));
    }
    let (root, name) = here()?;
    let backend = floor_toml.is_some_and(|t| t.get("backend").is_some());
    let app = if functions && !backend {
        App::Rust
    } else {
        App::Backend
    };
    Ok((root, name, app))
}

/// What the folder looks like now: any edit, new or removed file changes it.
fn snapshot(root: &Path, app: App) -> u64 {
    fn walk(p: &Path, h: &mut DefaultHasher) {
        let Ok(meta) = std::fs::metadata(p) else {
            return;
        };
        if meta.is_dir() {
            let Ok(entries) = std::fs::read_dir(p) else {
                return;
            };
            let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entries.sort();
            for e in entries {
                walk(&e, h);
            }
        } else {
            p.hash(h);
            meta.len().hash(h);
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH).hash(h);
        }
    }
    let mut h = DefaultHasher::new();
    if app == App::Ts {
        // It may import from any folder; not what's built or fetched, or what has its own server.
        let skip = ["node_modules", "dist", "test", "web"];
        let mut parts: Vec<_> = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.starts_with(".env") || !name.starts_with('.') && !skip.contains(&&*name)
            })
            .map(|e| e.path())
            .collect();
        parts.sort();
        for p in parts {
            walk(&p, &mut h);
        }
        return h.finish();
    }
    for part in [
        "api",
        "on",
        "jobs",
        "src",
        "db",
        "permissions.rs",
        "channels.rs",
        "Cargo.toml",
        "build.rs",
    ] {
        walk(&root.join(part), &mut h);
    }
    h.finish()
}

/// `cargo build`; the binary's path when it worked.
/// db/migrations' SQL files, applied to `db` (the Rust ones run when the backend starts): the
/// schema `query!` checks against. How many it applied.
async fn sql_migrations(root: &Path, db: &str) -> anyhow::Result<usize> {
    let dir = root.join("db/migrations");
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut m = sqlx::migrate::Migrator::new(dir).await?;
    // Rust migrations the backend ran are in the same table: not an error here.
    m.set_ignore_missing(true);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(db)
        .await
        .context("the dev database")?;
    let count = |pool: sqlx::PgPool| async move {
        sqlx::query_scalar::<_, i64>("select count(*) from _sqlx_migrations")
            .fetch_one(&pool)
            .await
            .unwrap_or(0)
    };
    let before = count(pool.clone()).await;
    m.run(&pool).await.context("applying db/migrations")?;
    let after = count(pool.clone()).await;
    pool.close().await;
    Ok((after - before).max(0) as usize)
}

/// `floor prepare`: `query!` checked against the migrated dev database, its data in .sqlx/.
/// `floor test`: `cargo test` with the local Postgres for `TestApp`, and the dev database for
/// `query!` (with its migrations applied) unless the crate builds from .sqlx.
pub async fn test(args: TestArgs) -> anyhow::Result<()> {
    let (root, name) = here()?;
    let postgres = args.postgres.unwrap_or_else(|| {
        std::env::var("FLOOR_DEV_POSTGRES")
            .unwrap_or_else(|_| "postgres://floor:floor@127.0.0.1:5432/postgres".into())
    });
    let mut cmd = Command::new("cargo");
    cmd.arg("test")
        .args(["-p", &name])
        .args(&args.cargo_args)
        .current_dir(&root)
        .env("FLOOR_TEST_DATABASE_URL", &postgres);
    if !root.join(".sqlx").is_dir() {
        let db = local_database(&name).await?;
        let n = sql_migrations(&root, &db).await?;
        if n > 0 {
            println!("applied {n} migrations to the dev database");
        }
        cmd.env("DATABASE_URL", db).env("SQLX_OFFLINE", "false");
    }
    let status = cmd.status().await.context("running cargo")?;
    if !status.success() {
        anyhow::bail!("the tests failed");
    }
    Ok(())
}

pub async fn prepare(args: PrepareArgs) -> anyhow::Result<()> {
    let (root, name) = here()?;
    let db = match args.database_url {
        Some(u) => u,
        None => local_database(&name).await?,
    };
    let n = sql_migrations(&root, &db).await?;
    if n > 0 {
        println!("applied {n} migrations to the dev database");
    }
    let out = root.join(".sqlx");
    if out.is_dir() {
        for e in std::fs::read_dir(&out)?.flatten() {
            if e.path().extension().is_some_and(|x| x == "json") {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    std::fs::create_dir_all(&out)?;
    // Its crates compiled again (not cleaned: that throws away far more), so every query! runs
    // against the database: the library, the binary and each test.
    let mut roots = vec![root.join("src/lib.rs"), root.join("src/main.rs")];
    if let Ok(tests) = std::fs::read_dir(root.join("tests")) {
        roots.extend(
            tests
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "rs")),
        );
    }
    for f in roots.iter().filter(|f| f.is_file()) {
        std::fs::File::options()
            .write(true)
            .open(f)?
            .set_modified(std::time::SystemTime::now())?;
    }
    let status = Command::new("cargo")
        .args(["check", "--all-targets", "-p", &name])
        .current_dir(&root)
        .env("DATABASE_URL", &db)
        .env("SQLX_OFFLINE", "false")
        .env("SQLX_OFFLINE_DIR", &out)
        .status()
        .await
        .context("running cargo")?;
    if !status.success() {
        bail!("a query doesn't check against the database (see above)");
    }
    let n = std::fs::read_dir(&out)?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .count();
    println!("{n} queries checked; .sqlx/ has what builds need without a database: commit it");
    Ok(())
}

async fn build(root: &Path, name: &str, db: Option<&str>) -> anyhow::Result<Option<PathBuf>> {
    let mut cmd = Command::new("cargo");
    // query! checks against the dev database while you edit.
    if let Some(db) = db {
        cmd.env("DATABASE_URL", db).env("SQLX_OFFLINE", "false");
    }
    let mut child = cmd
        .args([
            "build",
            "--message-format",
            "json-render-diagnostics",
            "-p",
            name,
        ])
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("running cargo")?;
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let mut exe = None;
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match msg["reason"].as_str() {
            // rustc's errors and warnings: cargo prints them itself (json-render-diagnostics).
            Some("compiler-artifact")
                if msg["target"]["name"] == name && msg["executable"].is_string() =>
            {
                exe = msg["executable"].as_str().map(PathBuf::from);
            }
            _ => {}
        }
    }
    let ok = child.wait().await?.success();
    Ok(if ok { exe } else { None })
}

/// `bun run build`, and what it built: how to run it, and its manifest.
async fn build_ts(root: &Path) -> anyhow::Result<Option<(PathBuf, Value)>> {
    let bun = async |args: &[&str]| {
        let run = Command::new("bun").args(args).current_dir(root).status();
        run.await
            .map(|s| s.success())
            .context("running bun (https://bun.sh)")
    };
    if !root.join("node_modules").is_dir() && !bun(&["install"]).await? {
        return Ok(None);
    }
    if !bun(&["run", "build"]).await? {
        return Ok(None);
    }
    let file = root.join(".floor/manifest.json");
    let json = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    let manifest: Value = serde_json::from_slice(&json).context(".floor/manifest.json")?;
    let entry = manifest["entry"].as_str().context("no entry in it")?;
    Ok(Some((root.join(entry), manifest)))
}

/// The manifest a Rust binary writes of itself.
async fn manifest_of(exe: &Path, root: &Path) -> anyhow::Result<Value> {
    let run = Command::new(exe)
        .args(["--functions-manifest", ".floor/bin/dev"])
        .current_dir(root)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let old = "it printed no functions manifest: its `usefloor` must be 0.7 or later";
    // An older framework doesn't know the flag: it starts as a backend, and stays.
    let out = tokio::time::timeout(Duration::from_secs(30), run)
        .await
        .map_err(|_| anyhow::anyhow!(old))??;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    serde_json::from_slice(&out.stdout).context(old)
}

async fn stop(child: &mut Option<Child>) {
    let Some(mut c) = child.take() else { return };
    #[cfg(unix)]
    if let Some(pid) = c.id() {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .await;
        if tokio::time::timeout(Duration::from_secs(5), c.wait())
            .await
            .is_ok()
        {
            return;
        }
    }
    let _ = c.kill().await;
}

fn local_name(name: &str) -> String {
    format!("{}_dev", rust_ident(name))
}

/// `<name>_dev` on the local Postgres (`FLOOR_DEV_POSTGRES`, default the dev compose's), made
/// if it isn't there.
async fn local_database(name: &str) -> anyhow::Result<String> {
    let admin = std::env::var("FLOOR_DEV_POSTGRES")
        .unwrap_or_else(|_| "postgres://floor:floor@127.0.0.1:5432/postgres".into());
    let db = local_name(name);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&admin)
        .await
        .with_context(|| format!("the local Postgres ({admin})"))?;
    let exists: Option<i32> = sqlx::query_scalar("select 1 from pg_database where datname = $1")
        .bind(&db)
        .fetch_optional(&pool)
        .await?;
    if exists.is_none() {
        sqlx::query(sqlx::AssertSqlSafe(format!("create database {db}")))
            .execute(&pool)
            .await?;
        println!("made the database {db}");
    }
    pool.close().await;
    let base = admin.rsplit_once('/').map_or(admin.as_str(), |(b, _)| b);
    Ok(format!("{base}/{db}"))
}

/// floord's socket when floord is on this machine, else the link over its API.
fn choose_link(endpoint: &str, floord_link: &str) -> String {
    let url = endpoint.trim_end_matches('/');
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', ':'])
        .next()
        .unwrap_or("");
    let local = matches!(host, "127.0.0.1" | "localhost" | "[" | "::1");
    let unix_ok = floord_link.starts_with("unix:") && cfg!(unix);
    if local && !floord_link.is_empty() && (unix_ok || !floord_link.starts_with("unix:")) {
        return floord_link.to_owned();
    }
    let ws = url
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    format!("{ws}/v1/link")
}

async fn healthy(port: u16, within: Duration) -> bool {
    let url = format!("http://127.0.0.1:{port}/_floor/health");
    let http = reqwest::Client::new();
    let until = Instant::now() + within;
    while Instant::now() < until {
        if http
            .get(&url)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn secs(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

pub async fn dev(client: &Client, endpoint: &str, args: DevArgs) -> anyhow::Result<()> {
    let floor_toml: Option<toml::Value> = std::fs::read_to_string("floor.toml")
        .ok()
        .and_then(|s| toml::from_str(&s).ok());
    let (root, name, app) = app_here(floor_toml.as_ref())?;
    if args.events && app == App::Backend {
        bail!("--events is for functions: a backend on the link gets its events as it is");
    }
    let project = args
        .project
        .clone()
        .or_else(|| {
            floor_toml
                .as_ref()
                .and_then(|t| t.get("project"))
                .and_then(|p| p.as_str())
                .map(str::to_owned)
        })
        .context("which project? --project <slug>, or project = \"…\" in floor.toml")?;

    // A token for this machine's backend, and where the link is.
    let host = match std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")) {
        Ok(h) => h,
        // Most shells have HOSTNAME, but don't pass it on.
        Err(_) => {
            let said = Command::new("hostname").output().await;
            said.ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| "laptop".into())
        }
    };
    let t: Value = client
        .call(
            Method::POST,
            &format!("/v1/projects/{project}/backends/tokens"),
            &json!({ "deployment": format!("dev:{host}") }),
        )
        .await?;
    let token = t["token"]
        .as_str()
        .context("no token in floord's answer")?
        .to_owned();
    let link = args
        .link
        .clone()
        .unwrap_or_else(|| choose_link(endpoint, t["link"].as_str().unwrap_or("")));

    let db = match &args.database_url {
        Some(u) => Some(u.clone()),
        None => match local_database(&name).await {
            Ok(u) => Some(u),
            Err(e) => {
                println!("no database: {e:#}");
                None
            }
        },
    };
    let migrate = async || {
        if let Some(db) = &db {
            match sql_migrations(&root, db).await {
                Ok(0) => {}
                Ok(n) => println!("applied {n} migrations to the dev database"),
                Err(e) => println!("migrations: {e:#}"),
            }
        }
    };
    // The schema the backend's query! checks against, before the first build.
    migrate().await;
    let ts = args.ts.clone().filter(|_| app != App::Ts).or_else(|| {
        (app != App::Ts && root.join("web").is_dir()).then(|| root.join("web/src/floor.gen.ts"))
    });

    println!("floor dev: {name} for {project}");
    if app == App::Backend {
        println!("  link      {link}");
    }
    println!("  http      http://127.0.0.1:{}", args.port);
    if let Some(db) = &db {
        println!(
            "  database  {}",
            db.rsplit_once('@').map_or(db.as_str(), |(_, d)| d)
        );
    }
    if let Some(ts) = &ts {
        println!("  client    {}", ts.display());
    }
    println!();

    let mut web = None;
    if args.web {
        let dir = root.join("web");
        if dir.join("package.json").is_file() {
            let runner = if Command::new("bun").arg("--version").output().await.is_ok() {
                "bun"
            } else {
                "npm"
            };
            web = Some(
                Command::new(runner)
                    .args(["run", "dev"])
                    .current_dir(&dir)
                    .env("FLOOR_BACKEND", format!("http://127.0.0.1:{}", args.port))
                    .kill_on_drop(true)
                    .spawn()
                    .with_context(|| format!("{runner} run dev in web/"))?,
            );
        } else {
            println!("--web: no web/package.json");
        }
    }

    // One Ctrl-C listener for the whole run: a signal while the files are being read isn't lost.
    let (stop_tx, mut stopping) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        let _ = stop_tx.send(true);
    });

    let mut backend: Option<Child> = None;
    let mut tunnel: Option<Tunnel> = None;
    let mut seen = snapshot(&root, app);
    let mut changed_at: Option<Instant> = None;
    loop {
        let started = changed_at.unwrap_or_else(Instant::now);
        let building = Instant::now();
        // What to run, and for functions the manifest Floor goes by.
        let built = match app {
            App::Ts => build_ts(&root).await,
            _ => match build(&root, &name, db.as_deref()).await? {
                Some(exe) if app == App::Rust => {
                    manifest_of(&exe, &root).await.map(|m| Some((exe, m)))
                }
                exe => Ok(exe.map(|exe| (exe, Value::Null))),
            },
        };
        let built = built.unwrap_or_else(|e| {
            println!("✗ {e:#}");
            None
        });
        match built {
            None => println!(
                "✗ the build failed: fix it and save (the last good version keeps running)"
            ),
            Some((exe, manifest)) => {
                let built = building.elapsed();
                if let Some(t) = &tunnel {
                    t.up(false);
                    t.built(manifest);
                } else if app != App::Backend {
                    let start = Start {
                        endpoint,
                        token: token.clone(),
                        name: host.clone(),
                        take_events: args.events,
                        port: args.port,
                        manifest,
                    };
                    tunnel = Some(Tunnel::start(start).await?);
                }
                if let Some(ts) = &ts {
                    let mut write = Command::new(&exe);
                    write
                        .arg("--ts")
                        .arg(ts)
                        .current_dir(&root)
                        .stdout(Stdio::null());
                    let zod = ts.with_file_name("floor.zod.ts");
                    if zod.is_file() {
                        write.arg("--zod").arg(&zod);
                    }
                    match write.status().await {
                        Ok(s) if s.success() => {}
                        _ => println!("✗ the client wasn't written: see above"),
                    }
                }
                stop(&mut backend).await;
                match (app, &db) {
                    (App::Ts, _) => migrate().await,
                    // Its Rust migrations too.
                    (App::Rust, Some(db)) => {
                        let mut run = Command::new(&exe);
                        run.arg("--migrate").current_dir(&root);
                        run.env("DATABASE_URL", db).stdout(Stdio::null());
                        if !run.status().await?.success() {
                            println!("✗ the migrations weren't applied: see above");
                        }
                    }
                    _ => {}
                }
                let mut cmd = if app == App::Ts {
                    let mut bun = Command::new("bun");
                    bun.arg(&exe);
                    bun
                } else {
                    Command::new(&exe)
                };
                match &tunnel {
                    Some(t) => cmd.envs(t.env(&project)),
                    None => cmd
                        .env("FLOOR_LINK", &link)
                        .env("FLOOR_LINK_TOKEN", &token)
                        .env("PORT", args.port.to_string())
                        .env("FLOOR_MIGRATE", "1"),
                };
                cmd.current_dir(&root)
                    .env(
                        "FLOOR_LOG",
                        std::env::var("FLOOR_LOG").unwrap_or_else(|_| "info".into()),
                    )
                    // For reading, even through a pipe.
                    .env(
                        "FLOOR_LOG_FORMAT",
                        std::env::var("FLOOR_LOG_FORMAT").unwrap_or_else(|_| "text".into()),
                    )
                    .kill_on_drop(true);
                if let Some(db) = &db {
                    cmd.env("DATABASE_URL", db);
                }
                backend = Some(cmd.spawn().context("starting the backend")?);
                if healthy(args.port, Duration::from_secs(20)).await {
                    if let Some(t) = &tunnel {
                        t.up(true);
                    }
                    println!(
                        "✓ ready in {} (build {})",
                        secs(started.elapsed()),
                        secs(built)
                    );
                } else {
                    println!(
                        "✗ the backend didn't answer on port {}: see its log above",
                        args.port
                    );
                }
            }
        }
        if let Some(wait) = args.once {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            break;
        }
        // Until something changes, or Ctrl-C.
        let mut quit = false;
        loop {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(300)) => {
                    let now = snapshot(&root, app);
                    if now != seen {
                        changed_at = Some(Instant::now());
                        // Editors write in bursts: wait for it to settle.
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        seen = snapshot(&root, app);
                        break;
                    }
                }
                _ = stopping.wait_for(|s| *s) => {
                    quit = true;
                    break;
                }
            }
        }
        if quit {
            break;
        }
        println!("\n↻ changed: rebuilding");
    }
    stop(&mut backend).await;
    if let Some(mut w) = web.take() {
        let _ = w.kill().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Permission, choose_link, crate_version, route_url, with_permission};

    #[test]
    fn a_new_project_asks_for_this_clis_crate() {
        assert_eq!(crate_version("0.7.1"), "0.7");
        assert_eq!(crate_version("0.7.1-beta.3"), "=0.7.1-beta.3");
    }

    #[test]
    fn a_new_route_adds_its_permission() {
        let src = "// `can = \"visits:read\"`\nfloor::permissions! {\n    gates: { open: [admin, guard] },\n}\n";
        let added = |src: &str, r, a| match with_permission(src, r, a) {
            Permission::Added(s) => s,
            other => panic!("{other:?}"),
        };
        let one = added(src, "visits", "read");
        assert!(
            one.contains(
                "{\n    visits: { read: [admin] },\n    gates: { open: [admin, guard] },\n}"
            ),
            "{one}"
        );
        assert_eq!(with_permission(&one, "visits", "read"), Permission::There);
        let two = added(&one, "gates", "close");
        assert!(
            two.contains("gates: { open: [admin, guard], close: [admin] },"),
            "{two}"
        );
        // `open` in `reopen` isn't `open`.
        let three = added(
            "floor::permissions! { gates: { reopen: [admin] } }",
            "gates",
            "open",
        );
        assert_eq!(
            three,
            "floor::permissions! { gates: { reopen: [admin], open: [admin] } }"
        );
        assert_eq!(with_permission("", "a", "b"), Permission::ByHand);
        assert_eq!(with_permission(src, "a-b", "c"), Permission::ByHand);
    }

    #[test]
    fn urls_read_like_the_build_step() {
        assert_eq!(route_url("visits/[id]"), "/api/visits/{id}");
        assert_eq!(route_url("visits/index"), "/api/visits");
        assert_eq!(route_url("files/[...path]"), "/api/files/{*path}");
        assert_eq!(route_url(""), "/api");
    }

    #[test]
    fn links() {
        assert_eq!(
            choose_link("http://127.0.0.1:8080", "127.0.0.1:7811"),
            "127.0.0.1:7811"
        );
        assert_eq!(
            choose_link("https://app.usefloor.dev", "unix:/run/floor/link.sock"),
            "wss://app.usefloor.dev/v1/link"
        );
        assert_eq!(
            choose_link("http://10.0.0.5:8080/", "127.0.0.1:7811"),
            "ws://10.0.0.5:8080/v1/link"
        );
    }
}
