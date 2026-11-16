mod ai;
mod backups;
mod client;
mod clients;
mod data;
mod deploys;
mod dev;
mod devices;
mod gateway;
mod identity;
mod ingest;
mod jobs;
mod maps;
mod media;
mod messaging;
mod push;
mod realtime;
mod releases;
mod settings;
mod storage;
mod tokens;
mod webhooks;
mod whatsapp;
mod workers;

use std::io::{IsTerminal, Read};

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use floor::api::{
    CreateEnvironment, CreateProject, HealthStatus, LoginRequest, LoginResponse, Project,
    UpdateProject,
};
use reqwest::Method;

use crate::ai::AiCmd;
use crate::backups::BackupsCmd;
use crate::client::Client;
use crate::clients::ClientsCmd;
use crate::data::{CacheCmd, DbCmd};
use crate::deploys::{DeployArgs, DeploymentsCmd};
use crate::devices::{CodesCmd, DevicesCmd};
use crate::gateway::GatewayCmd;
use crate::identity::{InviteArgs, OrgsCmd, RolesCmd, UsersCmd};
use crate::ingest::IngestCmd;
use crate::jobs::{CronCmd, JobsCmd};
use crate::maps::MapsCmd;
use crate::media::MediaCmd;
use crate::messaging::{EmailCmd, MessagesCmd, TemplatesCmd};
use crate::push::PushCmd;
use crate::realtime::RealtimeCmd;
use crate::releases::ReleasesCmd;
use crate::settings::{Credentials, DEFAULT_ENDPOINT};
use crate::storage::{BlobCmd, KvCmd};
use crate::webhooks::WebhooksCmd;
use crate::whatsapp::WhatsappCmd;
use crate::workers::WorkersCmd;

#[derive(Parser)]
#[command(name = "floor", version, about = "Manage the Floor platform")]
struct Cli {
    /// floord URL (default: saved by `floor login`, else http://127.0.0.1:8080).
    #[arg(long, env = "FLOOR_ENDPOINT", global = true)]
    endpoint: Option<String>,
    /// Admin token or session token (default: saved by `floor login`).
    #[arg(long, env = "FLOOR_TOKEN", global = true, hide_env_values = true)]
    token: Option<String>,
    /// Print JSON instead of tables.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in and save the endpoint and token for later commands. With --email, signs in with
    /// your operator account (password prompt); without, reads the admin token from stdin.
    Login {
        #[arg(long)]
        email: Option<String>,
    },
    /// Show who the saved token belongs to.
    Whoami,
    /// Personal access tokens for scripts, CI and AI tools.
    #[command(subcommand, alias = "token")]
    Tokens(tokens::TokensCmd),
    /// Connect Claude Code, Codex or another AI tool to Floor's MCP server.
    #[command(subcommand)]
    Mcp(tokens::McpCmd),
    /// Show floord health.
    Status,
    /// Manage InLights accounts.
    #[command(subcommand, alias = "user")]
    Users(UsersCmd),
    /// Manage organizations (customers, and InLights itself).
    #[command(subcommand, alias = "org")]
    Orgs(OrgsCmd),
    /// Manage the roles each project defines.
    #[command(subcommand, alias = "role")]
    Roles(RolesCmd),
    /// Manage a project's sign-in clients (OIDC apps and service accounts).
    #[command(subcommand, alias = "client")]
    Clients(ClientsCmd),
    /// Manage devices (gateways, controllers, edge boxes) and simulate one.
    #[command(subcommand, alias = "device")]
    Devices(DevicesCmd),
    /// Manage claim codes printed on device labels.
    #[command(subcommand, name = "claim-codes", alias = "claim-code")]
    ClaimCodes(CodesCmd),
    /// Invite someone: creates their account and prints a link to set a password.
    Invite(InviteArgs),
    /// Manage projects (one per product: sac, stc, sl, ...).
    #[command(subcommand, alias = "project")]
    Projects(ProjectsCmd),
    /// Manage a project's encrypted secrets. Values are write-only.
    #[command(subcommand, alias = "secret")]
    Secrets(SecretsCmd),
    /// Manage each project's Postgres database.
    #[command(subcommand, alias = "database")]
    Db(DbCmd),
    /// Manage each project's Valkey cache user.
    #[command(subcommand)]
    Cache(CacheCmd),
    /// Read and write each project's durable KV namespace.
    #[command(subcommand)]
    Kv(KvCmd),
    /// Upload, download and manage each project's files in blob storage.
    #[command(subcommand, alias = "blobs")]
    Blob(BlobCmd),
    /// Queue jobs for a project's workers, inspect and retry them, or act as a worker.
    #[command(subcommand, alias = "job")]
    Jobs(JobsCmd),
    /// Schedules that enqueue jobs, and Floor's own background tasks.
    #[command(subcommand)]
    Cron(CronCmd),
    /// Backups of the Postgres server, and restore drills.
    #[command(subcommand, alias = "backup")]
    Backups(BackupsCmd),
    /// Watch a project's realtime channels, publish to them, and check the MQTT bridge.
    #[command(subcommand)]
    Realtime(RealtimeCmd),
    /// Rules that turn device messages into rows in a project's database.
    #[command(subcommand)]
    Ingest(IngestCmd),
    /// Signed callbacks to each project's backend: endpoints, the delivery log, redelivery.
    #[command(subcommand, alias = "webhook")]
    Webhooks(WebhooksCmd),
    /// Send email, and read the message log.
    #[command(subcommand, alias = "message")]
    Messages(MessagesCmd),
    /// Message templates in English and Urdu.
    #[command(subcommand, alias = "template")]
    Templates(TemplatesCmd),
    /// Sending domains (SPF, DKIM, DMARC), sender addresses and the suppression list.
    #[command(subcommand)]
    Email(EmailCmd),
    /// WhatsApp numbers linked through OpenWA: link phones, warm-up, pause, reconnect.
    #[command(subcommand, alias = "wa")]
    Whatsapp(WhatsappCmd),
    /// Expo push tokens registered by a project's app.
    #[command(subcommand)]
    Push(PushCmd),
    /// The gateway: routes by hostname, TLS certificates, recent requests.
    #[command(subcommand, alias = "gw")]
    Gateway(GatewayCmd),
    /// Workers: WebAssembly components floord runs for HTTP routes and queue jobs.
    #[command(subcommand, alias = "worker")]
    Workers(WorkersCmd),
    /// Build what floor.toml describes into one `.floor` release file, without deploying it.
    Build(deploys::BuildArgs),
    /// Build the `.floor` release and ship it (or ship a `.floor` file given as the argument).
    Deploy(DeployArgs),
    /// The environment's build variables from Floor, for a build step of your own: added to
    /// $GITHUB_ENV in GitHub Actions (secrets masked), else printed as `export` lines.
    BuildEnv(deploys::BuildEnvArgs),
    /// Deployments: list, promote, roll back, previews, linked repos and variables.
    #[command(subcommand, alias = "deployment")]
    Deployments(DeploymentsCmd),
    /// Cameras, viewer leases, snapshots and recordings.
    #[command(subcommand, alias = "camera")]
    Media(MediaCmd),
    /// Inlights Maps: map data versions, owners, keys, the signals.
    #[command(subcommand, alias = "map")]
    Maps(MapsCmd),
    /// Signed firmware and edge models: upload, verify, roll out in rings.
    #[command(subcommand, alias = "release")]
    Releases(ReleasesCmd),
    /// Ask hosted models, read text in images, and see AI use and limits.
    #[command(subcommand)]
    Ai(AiCmd),
    /// Make a backend on the Floor framework, or add a route, job or MQTT handler to one.
    New(dev::NewArgs),
    /// Run the backend in this folder against Floor: rebuild, restart and regenerate its
    /// dashboard's client on every save.
    Dev(dev::DevArgs),
    /// Check the backend's `query!` SQL against its migrated dev database and keep what the
    /// builds need in .sqlx/ (commit it): deploys and CI then check it offline.
    Prepare(dev::PrepareArgs),
    /// Run the backend's tests (`cargo test`) against the local Postgres: each `TestApp` makes
    /// a database of its own there, and checked queries build against `<name>_dev`.
    Test(dev::TestArgs),
}

#[derive(Subcommand)]
enum ProjectsCmd {
    List,
    Show {
        slug: String,
    },
    Create {
        slug: String,
        #[arg(long)]
        name: String,
        /// Hostname routed to this project; repeat for several.
        #[arg(long = "host")]
        hosts: Vec<String>,
    },
    /// Add an environment (e.g. staging): a project of its own, `<slug>-<name>`, with its own
    /// data. Link the branch that deploys it with `floor deployments link`.
    AddEnv {
        slug: String,
        name: String,
        /// Its addresses (default: each of the project's as `<name>.<address>`); repeat for several.
        #[arg(long = "host")]
        hosts: Option<Vec<String>>,
    },
    Update {
        slug: String,
        #[arg(long)]
        name: Option<String>,
        /// Replaces all hostnames; repeat for several.
        #[arg(long = "host")]
        hosts: Option<Vec<String>>,
        /// The console's colour for it, `#rrggbb`; `""` goes back to the one picked for it.
        #[arg(long)]
        color: Option<String>,
    },
    Delete {
        slug: String,
        /// Required: deleting a project deletes its secrets too.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum SecretsCmd {
    List {
        project: String,
    },
    /// Set a secret. Without --value the value is read from stdin, keeping it out of shell
    /// history.
    Set(SetSecret),
    Delete {
        project: String,
        name: String,
    },
}

#[derive(Args)]
struct SetSecret {
    project: String,
    name: String,
    #[arg(long)]
    value: Option<String>,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run(Cli::parse()).await {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    let saved = Credentials::load()?;
    let endpoint = cli
        .endpoint
        .clone()
        .or(saved.endpoint.clone())
        .unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned());

    if let Command::Login { email } = &cli.command {
        return login(endpoint, email.clone()).await;
    }
    if let Command::Mcp(cmd) = cli.command {
        return tokens::mcp(&endpoint, cmd);
    }
    if let Command::New(args) = cli.command {
        return dev::new(args, &endpoint);
    }
    if let Command::Prepare(args) = cli.command {
        return dev::prepare(args).await;
    }
    if let Command::Test(args) = cli.command {
        return dev::test(args).await;
    }

    // The saved token goes only to the floord it came from: `--endpoint` pointing elsewhere
    // (a typo, a test server) doesn't get it.
    let same_place = |a: &str, b: &str| a.trim_end_matches('/') == b.trim_end_matches('/');
    let saved_token = saved.token.filter(|_| {
        same_place(
            saved.endpoint.as_deref().unwrap_or(DEFAULT_ENDPOINT),
            &endpoint,
        )
    });
    let signed_in = cli.token.is_some() || saved_token.is_some();
    let client = Client::new(&endpoint, cli.token.clone().or(saved_token))?;
    match cli.command {
        Command::Login { .. } => unreachable!(),
        Command::Whoami => identity::whoami(&client, cli.json).await,
        Command::Tokens(cmd) => tokens::tokens(&client, cmd, cli.json).await,
        Command::Mcp(_) | Command::New(_) | Command::Prepare(_) | Command::Test(_) => {
            unreachable!()
        }
        Command::Dev(args) => dev::dev(&client, &endpoint, args).await,
        Command::Status => status(&client, &endpoint, cli.json).await,
        Command::Projects(cmd) => projects(&client, cmd, cli.json).await,
        Command::Secrets(cmd) => secrets(&client, cmd, cli.json).await,
        Command::Users(cmd) => identity::users(&client, &endpoint, cmd, cli.json).await,
        Command::Orgs(cmd) => identity::orgs(&client, cmd, cli.json).await,
        Command::Roles(cmd) => identity::roles(&client, cmd, cli.json).await,
        Command::Clients(cmd) => clients::clients(&client, &endpoint, cmd, cli.json).await,
        Command::Devices(cmd) => devices::devices(&client, &endpoint, cmd, cli.json).await,
        Command::ClaimCodes(cmd) => devices::codes(&client, cmd, cli.json).await,
        Command::Db(cmd) => data::db(&client, cmd, cli.json).await,
        Command::Cache(cmd) => data::cache(&client, cmd, cli.json).await,
        Command::Kv(cmd) => storage::kv(&client, cmd, cli.json).await,
        Command::Blob(cmd) => storage::blob(&client, cmd, cli.json).await,
        Command::Jobs(cmd) => jobs::jobs(&client, cmd, cli.json).await,
        Command::Cron(cmd) => jobs::cron(&client, cmd, cli.json).await,
        Command::Backups(cmd) => backups::backups(&client, cmd, cli.json).await,
        Command::Realtime(cmd) => realtime::realtime(&client, cmd, cli.json).await,
        Command::Ingest(cmd) => ingest::ingest(&client, cmd, cli.json).await,
        Command::Webhooks(cmd) => webhooks::webhooks(&client, cmd, cli.json).await,
        Command::Messages(cmd) => messaging::messages(&client, cmd, cli.json).await,
        Command::Templates(cmd) => messaging::templates(&client, cmd, cli.json).await,
        Command::Email(cmd) => messaging::email(&client, cmd, cli.json).await,
        Command::Whatsapp(cmd) => whatsapp::whatsapp(&client, cmd, cli.json).await,
        Command::Push(cmd) => push::push(&client, cmd, cli.json).await,
        Command::Gateway(cmd) => gateway::gateway(&client, cmd, cli.json).await,
        Command::Workers(cmd) => workers::workers(&client, cmd, cli.json).await,
        Command::Deploy(args) => {
            deploys::deploy(client, &endpoint, signed_in, args, cli.json).await
        }
        Command::Build(args) => deploys::build(client, &endpoint, signed_in, args).await,
        Command::BuildEnv(args) => {
            deploys::print_build_env(client, &endpoint, signed_in, args).await
        }
        Command::Deployments(cmd) => deploys::deployments(&client, cmd, cli.json).await,
        Command::Media(cmd) => media::media(&client, cmd, cli.json).await,
        Command::Maps(cmd) => maps::maps(&client, cmd, cli.json).await,
        Command::Releases(cmd) => releases::releases(&client, cmd, cli.json).await,
        Command::Ai(cmd) => ai::ai(&client, cmd, cli.json).await,
        Command::Invite(args) => identity::invite(&client, &endpoint, args, cli.json).await,
    }
}

async fn login(endpoint: String, email: Option<String>) -> anyhow::Result<()> {
    let token = match email {
        Some(email) => {
            let password = read_secret(&format!("Password for {email}: "))?;
            let anon = Client::new(&endpoint, None)?;
            let res: LoginResponse = anon
                .call(
                    Method::POST,
                    "/v1/auth/login",
                    &LoginRequest {
                        email,
                        password,
                        remember: true,
                    },
                )
                .await
                .context("sign-in failed")?;
            res.token
        }
        None => {
            if std::io::stdin().is_terminal() {
                eprintln!("Paste the admin token for {endpoint}, then press Enter:");
            }
            read_stdin_line()?
        }
    };
    if token.is_empty() {
        bail!("no token given");
    }
    let client = Client::new(&endpoint, Some(token.clone()))?;
    client.list_projects().await.context("token check failed")?;
    let path = Credentials {
        endpoint: Some(endpoint.clone()),
        token: Some(token),
    }
    .save()?;
    println!("Logged in to {endpoint} (saved to {})", path.display());
    Ok(())
}

async fn status(client: &Client, endpoint: &str, json: bool) -> anyhow::Result<()> {
    let (live, ready) = client.health().await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&ready)?);
        return Ok(());
    }
    println!("floord {} at {endpoint}", live.version);
    for check in &ready.checks {
        let mark = if check.ok { "ok  " } else { "FAIL" };
        match &check.detail {
            Some(d) => println!("  {mark} {} ({d})", check.name),
            None => println!("  {mark} {}", check.name),
        }
    }
    if ready.status != HealthStatus::Ok {
        bail!("floord is degraded");
    }
    Ok(())
}

async fn projects(client: &Client, cmd: ProjectsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        ProjectsCmd::List => {
            let list = client.list_projects().await?;
            if json {
                return print_json(&list);
            }
            if list.is_empty() {
                println!(
                    "No projects yet. Create one with `floor projects create <slug> --name <name>`."
                );
                return Ok(());
            }
            let rows: Vec<[String; 3]> = list
                .iter()
                .map(|p| [p.slug.clone(), p.name.clone(), p.hostnames.join(", ")])
                .collect();
            print_table(["SLUG", "NAME", "HOSTNAMES"], &rows);
        }
        ProjectsCmd::Show { slug } => show_project(&client.get_project(&slug).await?, json)?,
        ProjectsCmd::Create { slug, name, hosts } => {
            let p = client
                .create_project(&CreateProject {
                    slug,
                    name,
                    hostnames: hosts,
                })
                .await?;
            show_project(&p, json)?;
        }
        ProjectsCmd::AddEnv { slug, name, hosts } => {
            let p: Project = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{slug}/environments"),
                    &CreateEnvironment {
                        name,
                        hostnames: hosts,
                    },
                )
                .await?;
            show_project(&p, json)?;
        }
        ProjectsCmd::Update {
            slug,
            name,
            hosts,
            color,
        } => {
            let p = client
                .update_project(
                    &slug,
                    &UpdateProject {
                        name,
                        hostnames: hosts,
                        color,
                    },
                )
                .await?;
            show_project(&p, json)?;
        }
        ProjectsCmd::Delete { slug, yes } => {
            if !yes {
                bail!("deleting {slug:?} also deletes its secrets; re-run with --yes");
            }
            client.delete_project(&slug).await?;
            println!("Deleted project {slug}");
        }
    }
    Ok(())
}

async fn secrets(client: &Client, cmd: SecretsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        SecretsCmd::List { project } => {
            let list = client.list_secrets(&project).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 3]> = list
                .iter()
                .map(|s| {
                    [
                        s.name.clone(),
                        s.version.to_string(),
                        fmt_time(s.updated_at),
                    ]
                })
                .collect();
            print_table(["NAME", "VERSION", "UPDATED"], &rows);
        }
        SecretsCmd::Set(SetSecret {
            project,
            name,
            value,
        }) => {
            let value = match value {
                Some(v) => v,
                None => {
                    if std::io::stdin().is_terminal() {
                        eprintln!("Enter the value for {name}, then press Enter:");
                    }
                    read_stdin_line()?
                }
            };
            let info = client.put_secret(&project, &name, value).await?;
            println!("Set {project}/{} (version {})", info.name, info.version);
        }
        SecretsCmd::Delete { project, name } => {
            client.delete_secret(&project, &name).await?;
            println!("Deleted {project}/{name}");
        }
    }
    Ok(())
}

fn show_project(p: &Project, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(p);
    }
    println!("{} ({})", p.name, p.slug);
    if let Some(parent) = &p.parent {
        println!("  environment: {} of {parent}", p.environment);
    }
    println!("  id:        {}", p.id);
    let hosts = if p.hostnames.is_empty() {
        "-".to_owned()
    } else {
        p.hostnames.join(", ")
    };
    println!("  hostnames: {hosts}");
    println!(
        "  prefixes:  mqtt {0}/  media {0}/  blob {0}/  kv {0}",
        p.slug
    );
    println!("  created:   {}", fmt_time(p.created_at));
    Ok(())
}

/// `2026-11-03 16:32 UTC`
fn fmt_time(t: time::OffsetDateTime) -> String {
    const FORMAT: &[time::format_description::BorrowedFormatItem<'_>] =
        time::macros::format_description!("[year]-[month]-[day] [hour]:[minute] UTC");
    t.to_offset(time::UtcOffset::UTC)
        .format(FORMAT)
        .unwrap_or_else(|_| t.to_string())
}

fn print_json<T: serde::Serialize>(value: &T) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn print_table<const N: usize>(header: [&str; N], rows: &[[String; N]]) {
    let mut widths = header.map(str::len);
    for row in rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let line = |cells: Vec<&str>| {
        let parts: Vec<String> = cells
            .iter()
            .zip(widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect();
        println!("{}", parts.join("  ").trim_end());
    };
    line(header.to_vec());
    for row in rows {
        line(row.iter().map(String::as_str).collect());
    }
}

/// Hidden prompt on a terminal; otherwise read stdin (for scripts and CI).
fn read_secret(prompt: &str) -> anyhow::Result<String> {
    if std::io::stdin().is_terminal() {
        Ok(rpassword::prompt_password(prompt)?)
    } else {
        read_stdin_line()
    }
}

fn read_stdin_line() -> anyhow::Result<String> {
    let mut buf = String::new();
    if std::io::stdin().is_terminal() {
        std::io::stdin().read_line(&mut buf)?;
    } else {
        std::io::stdin().read_to_string(&mut buf)?;
    }
    Ok(buf.trim_end_matches(['\r', '\n']).to_owned())
}
