mod ai;
mod backups;
mod client;
mod clients;
mod connect;
mod data;
mod deploys;
mod dev;
mod dev_functions;
mod devices;
mod domains;
mod gateway;
mod identity;
mod ingest;
mod jobs;
mod logs;
mod media;
mod messaging;
mod new_ts;
mod providers;
mod push;
mod realtime;
mod releases;
mod server;
mod settings;
mod storage;
mod tokens;
mod webhooks;
mod whatsapp;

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
use crate::media::MediaCmd;
use crate::messaging::{EmailCmd, MessagesCmd, TemplatesCmd};
use crate::providers::ProvidersCmd;
use crate::push::PushCmd;
use crate::realtime::RealtimeCmd;
use crate::releases::ReleasesCmd;
use crate::settings::{Credentials, DEFAULT_ENDPOINT};
use crate::storage::{BlobCmd, KvCmd};
use crate::webhooks::WebhooksCmd;

#[derive(Parser)]
#[command(name = "floor", version, about = "Manage the Floor platform")]
struct Cli {
    /// floord URL (default: saved by `floor login`, else https://app.usefloor.dev).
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
    /// Sign in and save the endpoint and token for later commands. By default it opens the
    /// console, where you approve the sign-in with the code it shows. With --email, signs in
    /// with a password; with --with-token (or a token piped in), reads a token from stdin.
    Login {
        #[arg(long, conflicts_with = "with_token")]
        email: Option<String>,
        /// Read an access token from stdin instead of opening the browser.
        #[arg(long)]
        with_token: bool,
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
    /// Manage Floor accounts.
    #[command(subcommand, alias = "user")]
    Users(UsersCmd),
    /// Manage organizations (customers, and the team that runs Floor).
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
    /// Open a shell on a Linux device through Floor (Floor Connect), e.g. `floor connect gates/GW-0141`,
    /// or run one command there: `floor connect gates/GW-0141 -- uptime`. Ctrl-] leaves a shell.
    /// A command ends with its own exit code. With --screenshot or --screen, see its screen.
    Connect {
        /// The device as project/hardware-id.
        target: String,
        /// A command to run instead of a shell, as ssh takes one: the device's shell reads it.
        #[arg(last = true)]
        command: Vec<String>,
        /// Stop the command after this many seconds (at most 300).
        #[arg(long, default_value_t = 30, requires = "command")]
        timeout: u64,
        /// Save a picture of its screen, a JPEG: --screenshot=desk.jpg, or `-` for the output.
        /// Named after the device and the time without.
        #[arg(
            long,
            value_name = "FILE",
            num_args = 0..=1,
            require_equals = true,
            default_missing_value = "",
            conflicts_with_all = ["command", "screen"]
        )]
        screenshot: Option<String>,
        /// Open its screen in the browser: live, with the mouse and the keyboard.
        #[arg(long, conflicts_with = "command")]
        screen: bool,
    },
    /// Manage claim codes printed on device labels.
    #[command(subcommand, name = "claim-codes", alias = "claim-code")]
    ClaimCodes(CodesCmd),
    /// Invite someone: creates their account and prints a link to set a password.
    Invite(InviteArgs),
    /// Manage projects (one per product) and their environments.
    #[command(subcommand, alias = "project")]
    Projects(ProjectsCmd),
    /// Manage the values a project's apps read while they run: secrets (write-only) or plain.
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
    /// Queue jobs for a project, inspect and retry them, or act as a worker that takes them.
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
    /// Send email, SMS and push, and read the message log.
    #[command(subcommand, alias = "message")]
    Messages(MessagesCmd),
    /// Message templates in English and Urdu.
    #[command(subcommand, alias = "template")]
    Templates(TemplatesCmd),
    /// Sending domains (SPF, DKIM, DMARC), sender addresses and the suppression list.
    #[command(subcommand)]
    Email(EmailCmd),
    /// The services a project sends email, SMS and push through: SMTP, Resend, SES, Postmark,
    /// Twilio, Vonage, its own endpoint, Expo, Firebase, Apple.
    #[command(subcommand, alias = "provider")]
    Providers(ProvidersCmd),
    /// Expo push tokens registered by a project's app.
    #[command(subcommand)]
    Push(PushCmd),
    /// A project's own domains: add one, see its DNS records, check them.
    #[command(subcommand, alias = "domain")]
    Domains(domains::DomainsCmd),
    /// The gateway: routes by hostname, TLS certificates, recent requests.
    #[command(subcommand, alias = "gw")]
    Gateway(GatewayCmd),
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
    /// What a project's apps print and what Floor says about it: search it, or --follow it.
    Logs(logs::LogsArgs),
    /// Cameras, viewer leases, snapshots and recordings.
    #[command(subcommand, alias = "camera")]
    Media(MediaCmd),
    /// Signed firmware and edge models: upload, verify, roll out in rings.
    #[command(subcommand, alias = "release")]
    Releases(ReleasesCmd),
    /// Ask hosted models, and see AI use and limits.
    #[command(subcommand)]
    Ai(AiCmd),
    /// Floor on your own server: `floor server install` sets it up (asking for what it needs),
    /// `upgrade` moves it to a newer release, `status` shows what runs.
    #[command(subcommand)]
    Server(server::ServerCmd),
    /// Make a backend on the Floor framework, or add a route, job or MQTT handler to one.
    New(dev::NewArgs),
    /// Run the backend or functions in this folder against Floor: rebuild, restart and regenerate
    /// a dashboard's client on every save.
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
    /// Your projects and their addresses.
    List,
    /// One project: its name, addresses, time zone and environments.
    Show { slug: String },
    /// Create a project (one per product).
    Create {
        /// Its short name in addresses and commands, e.g. street-lights. No other project on
        /// this Floor may have it.
        slug: String,
        /// Its name in the console (default: the slug as words, "Street Lights").
        #[arg(long)]
        name: Option<String>,
        /// Hostname routed to this project; repeat for several.
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// IANA zone its schedules and days are read in (default: this computer's).
        #[arg(long)]
        timezone: Option<String>,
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
    /// Change a project's name, addresses, color or time zone.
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
        /// IANA zone its schedules and days are read in, e.g. Europe/Berlin.
        #[arg(long)]
        timezone: Option<String>,
    },
    /// Delete a project.
    Delete {
        slug: String,
        /// Required: its files, releases, devices and secrets are deleted too, for good.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum SecretsCmd {
    /// The project's secrets and plain values. Secrets show their names only.
    List { project: String },
    /// Set a value: a secret unless --plain. Without --value the value is read from stdin,
    /// keeping it out of shell history.
    Set(SetSecret),
    /// Delete a secret or value.
    Delete { project: String, name: String },
}

#[derive(Args)]
struct SetSecret {
    project: String,
    name: String,
    #[arg(long)]
    value: Option<String>,
    /// A plain value, not a secret: `floor secrets list` and the console show it.
    #[arg(long)]
    plain: bool,
}

/// `floor devices list | head`: when the reader closes the pipe, stop quietly as other tools
/// do. Rust's `println!` panics there instead.
fn quiet_when_the_pipe_closes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let said = p.payload().downcast_ref::<String>().map_or("", |s| s);
        // Unix, then Windows' two ways of saying it.
        let closed = ["(os error 32)", "(os error 109)", "(os error 232)"];
        if said.starts_with("failed printing to stdout") && closed.iter().any(|c| said.contains(c))
        {
            std::process::exit(0);
        }
        usual(p);
    }));
}

#[tokio::main]
async fn main() {
    quiet_when_the_pipe_closes();
    if let Err(err) = run(Cli::parse()).await {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    // The server's own commands use no saved sign-in (they often run as root).
    if let Command::Server(cmd) = cli.command {
        return server::server(cmd).await;
    }
    let saved = Credentials::load()?;
    let endpoint = cli
        .endpoint
        .clone()
        .or(saved.endpoint.clone())
        .unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned());

    if let Command::Login { email, with_token } = &cli.command {
        // A new sign-in goes to --endpoint, else the default: not to whatever an older login
        // saved (a server that's gone, a test one).
        let target = cli
            .endpoint
            .clone()
            .unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned());
        return login(target, email.clone(), *with_token).await;
    }
    if let Command::Mcp(cmd) = cli.command {
        return tokens::mcp(&endpoint, cmd);
    }
    if let Command::New(args) = cli.command {
        return dev::new(args);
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
        Command::Mcp(_)
        | Command::Server(_)
        | Command::New(_)
        | Command::Prepare(_)
        | Command::Test(_) => {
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
        Command::Connect {
            target,
            screenshot: Some(file),
            ..
        } => connect::screenshot(&client, &target, &file, cli.json).await,
        Command::Connect {
            target,
            screen: true,
            ..
        } => connect::screen(&client, &endpoint, &target).await,
        Command::Connect {
            target, command, ..
        } if command.is_empty() => connect::open(&client, &endpoint, &target).await,
        Command::Connect {
            target,
            command,
            timeout,
            ..
        } => connect::run(&client, &target, &command.join(" "), timeout, cli.json).await,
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
        Command::Providers(cmd) => providers::providers(&client, cmd, cli.json).await,
        Command::Push(cmd) => push::push(&client, cmd, cli.json).await,
        Command::Domains(cmd) => domains::domains(&client, cmd, cli.json).await,
        Command::Gateway(cmd) => gateway::gateway(&client, cmd, cli.json).await,
        Command::Logs(args) => logs::logs(&client, args, cli.json).await,
        Command::Deploy(args) => {
            deploys::deploy(client, &endpoint, signed_in, args, cli.json).await
        }
        Command::Build(args) => deploys::build(client, &endpoint, signed_in, args).await,
        Command::BuildEnv(args) => {
            deploys::print_build_env(client, &endpoint, signed_in, args).await
        }
        Command::Deployments(cmd) => deploys::deployments(&client, cmd, cli.json).await,
        Command::Media(cmd) => media::media(&client, cmd, cli.json).await,
        Command::Releases(cmd) => releases::releases(&client, cmd, cli.json).await,
        Command::Ai(cmd) => ai::ai(&client, cmd, cli.json).await,
        Command::Invite(args) => identity::invite(&client, &endpoint, args, cli.json).await,
    }
}

async fn login(endpoint: String, email: Option<String>, with_token: bool) -> anyhow::Result<()> {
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
            // --with-token, or a token piped in (CI), signs in with it. Otherwise the console's
            // flow: a code here, approved there - even on a machine with no browser to open.
            let mut pasted = String::new();
            if with_token || !std::io::stdin().is_terminal() {
                if std::io::stdin().is_terminal() {
                    eprintln!("Paste an access token for {endpoint}, then press Enter:");
                }
                pasted = read_stdin_line()?;
            }
            if pasted.trim().is_empty() {
                browser_login(&endpoint).await?
            } else {
                pasted.trim().to_owned()
            }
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

/// `floor login` from a browser: Floor shows a code here, the console asks for it, and once
/// someone signed in there approves, this machine gets an access token of theirs.
async fn browser_login(endpoint: &str) -> anyhow::Result<String> {
    #[derive(serde::Deserialize)]
    struct Started {
        device_code: String,
        user_code: String,
        verification_uri: String,
        /// The page with the code filled in; absent from an older floord.
        #[serde(default)]
        verification_uri_complete: Option<String>,
        expires_in: u64,
        interval: u64,
    }
    #[derive(serde::Deserialize)]
    #[serde(tag = "status", rename_all = "snake_case")]
    enum Polled {
        Waiting { interval: u64 },
        Approved { token: String, email: String },
    }
    let anon = Client::new(endpoint, None)?;
    let started: Started = anon
        .call(
            Method::POST,
            "/v1/auth/cli/start",
            &serde_json::json!({ "host": machine_name() }),
        )
        .await
        .context("couldn't start the sign-in")?;
    eprintln!("Your code: {}\n", started.user_code);
    let link = started
        .verification_uri_complete
        .as_deref()
        .unwrap_or(&started.verification_uri);
    if open_browser(link) {
        eprintln!(
            "Opened {} in your browser; check the code there matches, then approve.",
            started.verification_uri
        );
        eprintln!("If it didn't open, go to {link}");
    } else if started.verification_uri_complete.is_some() {
        eprintln!("Open {link} to sign in.");
    } else {
        eprintln!(
            "Open {} and enter the code to sign in.",
            started.verification_uri
        );
    }
    eprintln!("Waiting…");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(started.expires_in);
    let mut every = started.interval.max(1);
    let poll = serde_json::json!({ "device_code": started.device_code });
    loop {
        if std::time::Instant::now() > until {
            bail!("the sign-in ran out; run `floor login` again");
        }
        tokio::time::sleep(std::time::Duration::from_secs(every)).await;
        match anon.call(Method::POST, "/v1/auth/cli/poll", &poll).await? {
            Polled::Waiting { interval } => every = interval.max(1),
            Polled::Approved { token, email } => {
                eprintln!("Signed in as {email}.");
                return Ok(token);
            }
        }
    }
}

/// This machine's name, shown in the console when approving.
fn machine_name() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_default()
}

/// Opens `url` in the default browser; false when there's none to open (SSH, a container).
fn open_browser(url: &str) -> bool {
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        let set = |v: &str| std::env::var_os(v).is_some_and(|x| !x.is_empty());
        if !set("DISPLAY") && !set("WAYLAND_DISPLAY") {
            return false;
        }
        std::process::Command::new("xdg-open")
    };
    cmd.arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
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
                println!("No projects yet. Create one with `floor projects create <slug>`.");
                return Ok(());
            }
            let rows: Vec<[String; 3]> = list
                .iter()
                .map(|p| [p.slug.clone(), p.name.clone(), p.hostnames.join(", ")])
                .collect();
            print_table(["SLUG", "NAME", "HOSTNAMES"], &rows);
        }
        ProjectsCmd::Show { slug } => show_project(&client.get_project(&slug).await?, json)?,
        ProjectsCmd::Create {
            slug,
            name,
            hosts,
            timezone,
        } => {
            let mut p = client
                .create_project(&CreateProject {
                    name: name.unwrap_or_else(|| as_words(&slug)),
                    slug,
                    hostnames: hosts,
                })
                .await?;
            let ours = timezone.or_else(|| iana_time_zone::get_timezone().ok());
            if let Some(zone) = ours.filter(|z| *z != p.timezone) {
                let set = UpdateProject {
                    timezone: Some(zone),
                    ..UpdateProject::default()
                };
                // The project is there either way.
                match client.update_project(&p.slug, &set).await {
                    Ok(updated) => p = updated,
                    Err(e) => eprintln!("It stays on {}: {e}", p.timezone),
                }
            }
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
            timezone,
        } => {
            let p = client
                .update_project(
                    &slug,
                    &UpdateProject {
                        name,
                        hostnames: hosts,
                        color,
                        timezone,
                    },
                )
                .await?;
            show_project(&p, json)?;
        }
        ProjectsCmd::Delete { slug, yes } => {
            if !yes {
                bail!(
                    "deleting {slug:?} also deletes its files, releases, devices and secrets, for good; \
                     re-run with --yes"
                );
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
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|s| {
                    [
                        s.name.clone(),
                        if s.secret { "secret" } else { "variable" }.to_owned(),
                        s.value.clone().unwrap_or_else(|| "-".to_owned()),
                        s.version.to_string(),
                        fmt_time(s.updated_at),
                    ]
                })
                .collect();
            print_table(["NAME", "KIND", "VALUE", "VERSION", "UPDATED"], &rows);
        }
        SecretsCmd::Set(SetSecret {
            project,
            name,
            value,
            plain,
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
            let info = client.put_secret(&project, &name, value, !plain).await?;
            let kind = if info.secret { "secret" } else { "plain value" };
            println!(
                "Set {project}/{}, a {kind} (version {})",
                info.name, info.version
            );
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
    println!("  time zone: {}", p.timezone);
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

/// A slug as a title: `street-lights` is "Street Lights".
fn as_words(slug: &str) -> String {
    slug.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut letters = w.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(letters).collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_named_after_its_slug() {
        assert_eq!(as_words("street-lights"), "Street Lights");
        assert_eq!(as_words("gate"), "Gate");
        assert_eq!(as_words("mill-2"), "Mill 2");
    }

    /// What the CLI can do and its page in the docs change together.
    #[test]
    fn the_docs_have_every_command() {
        use clap::CommandFactory;
        let at = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../site/docs/reference/cli.md"
        );
        // Not there when the crate is built from crates.io.
        let Ok(page) = std::fs::read_to_string(at) else {
            return;
        };
        let mut missing = Vec::new();
        for cmd in Cli::command()
            .get_subcommands()
            .filter(|c| !c.is_hide_set())
        {
            let name = cmd.get_name();
            if !page.contains(&format!("`floor {name}")) {
                missing.push(format!("floor {name}"));
            }
            // The commands people write code with, flag by flag.
            if !["new", "dev", "deploy", "build"].contains(&name) {
                continue;
            }
            for flag in cmd
                .get_arguments()
                .filter(|a| !a.is_hide_set() && !a.is_global_set())
            {
                let Some(long) = flag.get_long().filter(|l| *l != "help") else {
                    continue;
                };
                if !page.contains(&format!("--{long}")) {
                    missing.push(format!("floor {name} --{long}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "add to site/docs/reference/cli.md: {missing:#?}"
        );
    }
}
