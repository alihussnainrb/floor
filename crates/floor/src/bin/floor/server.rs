//! `floor server`: Floor on your own machine, from the same `floor` you develop with.
//!
//! ```text
//! curl -fsSL https://usefloor.dev/install.sh | sh     # the floor CLI
//! floor server install                                    # asks, then sets up this server (sudo)
//! floor server upgrade                                    # the newest floord and console
//! floor server status
//! ```
//!
//! `install` asks for what Floor needs so every part works: the hostname, the first super user,
//! and the optional parts with what they need (email through an SMTP relay, passkeys, GitHub
//! sign-in, an AI provider). What's skipped stays off; sign-in is then email and password. The
//! same answers can come from a file (`--config floor-server.toml`, see [`Setup`]) for an
//! install that asks nothing.
//!
//! It downloads floord's release (floord, the console and the server's install files) from
//! GitHub, checks it against the release's SHA256SUMS, unpacks it in /var/lib/floor-releases and
//! runs its `deploy/server/install.sh`. Then it writes the answers into /etc/floor (secrets in
//! floord.env, the rest in floord.toml), restarts floord and adds Floor's email sender.

use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use floor::api::{CreateEmailDomain, CreateEmailSender, EmailDomain, EmailSender};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::client::Client;

const TARGET: &str = "x86_64-unknown-linux-gnu";
const ETC: &str = "/etc/floor";
const RELEASES: &str = "/var/lib/floor-releases";
const LOCAL: &str = "http://127.0.0.1:8080";

#[derive(Subcommand)]
pub enum ServerCmd {
    /// Set up Floor on this machine (Debian 13 or Ubuntu 24.04, amd64): asks for what it needs,
    /// then installs floord, the console, Postgres, Valkey and the rest as systemd services.
    /// Safe to run again: secrets and data are kept, and given settings are applied.
    Install(InstallArgs),
    /// Replace floord and the console with a newer release, restart floord and check it (the
    /// previous one goes back if it doesn't come up).
    Upgrade(UpgradeArgs),
    /// What runs on this server: Floor's services, its address and floord's version.
    Status,
}

#[derive(Args)]
pub struct InstallArgs {
    /// Answers in a file instead of questions (floor-server.toml; `floor server install --help`
    /// shows the keys in the docs: site/docs/ship/self-host.md).
    #[arg(long, short)]
    config: Option<PathBuf>,
    /// floord's public hostname, e.g. floor.example.com.
    #[arg(long)]
    host: Option<String>,
    /// The first super user's email (their password: asked, or FLOOR_ADMIN_PASSWORD).
    #[arg(long)]
    admin_email: Option<String>,
    /// Their name (default: the email's part before @).
    #[arg(long)]
    admin_name: Option<String>,
    /// Ask nothing: what isn't given stays off (the hostname is still needed).
    #[arg(long, short)]
    yes: bool,
    #[command(flatten)]
    release: ReleaseArgs,
    /// The answers, as JSON on standard input (how `install` hands them to itself under sudo).
    #[arg(long, hide = true)]
    answers_on_stdin: bool,
}

#[derive(Args)]
pub struct UpgradeArgs {
    #[command(flatten)]
    release: ReleaseArgs,
}

#[derive(Args, Clone, Default)]
struct ReleaseArgs {
    /// floord's version, e.g. 0.2.0 (default: the newest that isn't a prerelease).
    #[arg(long)]
    version: Option<String>,
    /// Install from a folder holding a release's tarball and SHA256SUMS instead of GitHub.
    #[arg(long)]
    from: Option<PathBuf>,
    /// Download, check and unpack into a temporary folder, show what would run, and stop.
    #[arg(long)]
    dry_run: bool,
}

/// What `install` asks for, and the shape of `--config floor-server.toml`:
///
/// ```toml
/// host = "floor.example.com"
///
/// [admin]                  # the first super user
/// email = "you@example.com"
/// name = "You"
/// password = "…"           # or FLOOR_ADMIN_PASSWORD
///
/// [email]                  # sign-in links, invites and alerts; skipped: email is off
/// smtp_url = "smtps://user:pass@email-smtp.eu-west-1.amazonaws.com:465"   # or FLOOR_SMTP_URL
/// from = "floor@example.com"
/// from_name = "Floor"
///
/// [sign_in]
/// passkeys = true
///
/// [sign_in.github]         # "Continue with GitHub"
/// client_id = "Ov23…"
/// client_secret = "…"      # or FLOOR_GITHUB_CLIENT_SECRET
///
/// [ai]                     # the console's assistant and projects' AI
/// provider = "anthropic"   # or "openai" (any OpenAI-compatible API)
/// api_key = "…"            # or FLOOR_AI_API_KEY
/// base_url = "https://api.anthropic.com"
/// model = "claude-opus-5-5"
/// ```
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Setup {
    host: Option<String>,
    admin: Option<Admin>,
    email: Option<Email>,
    sign_in: SignIn,
    ai: Option<Ai>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Admin {
    email: String,
    name: Option<String>,
    password: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Email {
    smtp_url: Option<String>,
    from: String,
    from_name: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SignIn {
    passkeys: Option<bool>,
    github: Option<Github>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Github {
    client_id: String,
    client_secret: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Ai {
    provider: String,
    api_key: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
}

pub async fn server(cmd: ServerCmd) -> anyhow::Result<()> {
    match cmd {
        ServerCmd::Install(args) => install(args).await,
        ServerCmd::Upgrade(args) => upgrade(args).await,
        ServerCmd::Status => status().await,
    }
}

// --- install ---------------------------------------------------------------------------------

async fn install(args: InstallArgs) -> anyhow::Result<()> {
    let installed = Path::new(ETC).join("floord.toml").exists();
    let setup = if args.answers_on_stdin {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        serde_json::from_str(&buf).context("reading the answers")?
    } else {
        check_machine(args.release.dry_run)?;
        let mut setup = match &args.config {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?;
                toml::from_str(&text).with_context(|| format!("reading {}", path.display()))?
            }
            None => Setup::default(),
        };
        apply_flags(&mut setup, &args);
        let can_ask = !args.yes && std::io::stdin().is_terminal();
        // A fresh install asks for everything it wasn't given; a server already set up only
        // takes what's given.
        if can_ask && !installed {
            ask(&mut setup)?;
        }
        check(&mut setup, installed)?;
        setup
    };

    if !args.release.dry_run && !is_root() {
        return again_as_root(&["server", "install"], &args.release, Some(&setup));
    }

    let rel = fetch_release(&args.release).await?;
    let mut env: Vec<(&str, String)> = vec![];
    if let Some(host) = &setup.host {
        env.push(("FLOOR_HOST", host.clone()));
    }
    if let Some(a) = &setup.admin {
        env.push(("FLOOR_ADMIN_EMAIL", a.email.clone()));
        env.push((
            "FLOOR_ADMIN_NAME",
            a.name.clone().unwrap_or_else(|| name_of(&a.email)),
        ));
        env.push((
            "FLOOR_ADMIN_PASSWORD",
            a.password.clone().unwrap_or_default(),
        ));
    }
    if args.release.dry_run {
        dry_run(&rel, &env, false);
        println!("then: the answers go to {ETC}/floord.env and floord.toml, and floord restarts");
        return Ok(());
    }
    run_install(&rel, &env, false)?;
    configure(&setup).await?;
    summary(&setup).await;
    Ok(())
}

fn apply_flags(setup: &mut Setup, args: &InstallArgs) {
    if let Some(h) = &args.host {
        setup.host = Some(h.clone());
    }
    if let Some(e) = &args.admin_email {
        let a = setup.admin.get_or_insert_with(Admin::default);
        a.email = e.clone();
    }
    if let (Some(n), Some(a)) = (&args.admin_name, setup.admin.as_mut()) {
        a.name = Some(n.clone());
    }
    // Secrets from the environment, so they're on no command line and in no file.
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let (Some(p), Some(a)) = (var("FLOOR_ADMIN_PASSWORD"), setup.admin.as_mut()) {
        a.password = Some(p);
    }
    if let Some(u) = var("FLOOR_SMTP_URL") {
        setup.email.get_or_insert_with(Email::default).smtp_url = Some(u);
    }
    if let (Some(s), Some(g)) = (
        var("FLOOR_GITHUB_CLIENT_SECRET"),
        setup.sign_in.github.as_mut(),
    ) {
        g.client_secret = Some(s);
    }
    if let (Some(k), Some(ai)) = (var("FLOOR_AI_API_KEY"), setup.ai.as_mut()) {
        ai.api_key = Some(k);
    }
}

/// The questions, on the terminal. Enter skips an optional part: it stays off.
fn ask(s: &mut Setup) -> anyhow::Result<()> {
    println!("Setting up Floor on this server. Enter skips a part you don't want yet.\n");
    if s.host.is_none() {
        println!("Floor's address: a hostname pointing at this server, with *.<hostname> for the");
        println!("projects and files.<hostname> for uploads.");
        loop {
            let h = clean_host(&line("Hostname, e.g. floor.example.com: ", "")?);
            if good_host(&h) {
                s.host = Some(h);
                break;
            }
            println!("That isn't a hostname.");
        }
    }
    let host = s.host.clone().unwrap_or_default();

    if s.admin.is_none() {
        println!(
            "\nThe first super user. This email and password sign in to the admin panel (with an authenticator app, set up the first time) and to the console, for the projects."
        );
        loop {
            let email = line("Email: ", "")?;
            if good_email(&email) {
                s.admin = Some(Admin {
                    email,
                    ..Admin::default()
                });
                break;
            }
            println!("That isn't an email address.");
        }
    }
    if let Some(a) = s.admin.as_mut() {
        if a.name.is_none() {
            let default = name_of(&a.email);
            a.name = Some(line(&format!("Name [{default}]: "), &default)?);
        }
        if a.password.is_none() {
            a.password = Some(new_password()?);
        }
    }

    if s.email.is_none() {
        println!("\nEmail: sign-in links, invites and alerts go out through an SMTP relay (Amazon");
        println!(
            "SES, Postmark, Resend, your own). Skipped: email is off, and people sign in with"
        );
        println!("their password only.");
        let url =
            secret("SMTP URL, e.g. smtps://user:pass@smtp.example.com:465 (Enter to skip): ")?;
        if !url.is_empty() {
            let default = format!("floor@{host}");
            let from = loop {
                let from = line(&format!("From address [{default}]: "), &default)?;
                if good_email(&from) {
                    break from;
                }
                println!("That isn't an email address.");
            };
            s.email = Some(Email {
                smtp_url: Some(url),
                from,
                from_name: Some(line("From name [Floor]: ", "Floor")?),
            });
        }
    }

    if s.sign_in.passkeys.is_none() {
        println!("\nPasskeys: sign in with a device's PIN, fingerprint or face, once added.");
        s.sign_in.passkeys = Some(yes_no("Turn passkeys on? [Y/n] ", true)?);
    }

    if s.sign_in.github.is_none() {
        println!(
            "\n\"Continue with GitHub\": needs a GitHub OAuth app (github.com/settings/developers)"
        );
        println!("whose callback URL is https://{host}/v1/auth/github/callback.");
        let id = line("Client ID (Enter to skip): ", "")?;
        if !id.is_empty() {
            s.sign_in.github = Some(Github {
                client_id: id,
                client_secret: Some(secret("Client secret: ")?),
            });
        }
    }

    if s.ai.is_none() {
        println!("\nAI, for the console's assistant and projects' models: Anthropic, or any");
        println!("OpenAI-compatible API (OpenAI, OpenRouter, a local model server).");
        let provider = loop {
            let p = line("Provider: anthropic, openai, or Enter to skip: ", "")?.to_lowercase();
            if matches!(p.as_str(), "" | "anthropic" | "openai") {
                break p;
            }
            println!("anthropic or openai, please.");
        };
        if !provider.is_empty() {
            let (url, model) = ai_defaults(&provider);
            s.ai = Some(Ai {
                api_key: Some(secret("API key: ")?),
                base_url: Some(line(&format!("Base URL [{url}]: "), url)?),
                model: Some(line(&format!("Model [{model}]: "), model)?),
                provider,
            });
        }
    }
    println!();
    Ok(())
}

/// The answers make sense, whichever way they came.
fn check(s: &mut Setup, installed: bool) -> anyhow::Result<()> {
    match s.host.as_mut() {
        Some(h) => {
            *h = clean_host(h);
            if !good_host(h) {
                bail!("'{h}' isn't a hostname (floor.example.com, with no https://)");
            }
        }
        None if !installed => bail!("Floor needs its hostname: --host floor.example.com"),
        None => {}
    }
    if let Some(a) = &s.admin {
        if !good_email(&a.email) {
            bail!("'{}' isn't an email address", a.email);
        }
        let n = a.password.as_deref().map_or(0, |p| p.chars().count());
        if n == 0 {
            bail!("the super user needs a password: FLOOR_ADMIN_PASSWORD, or run on a terminal");
        }
        if !(10..=200).contains(&n) {
            bail!("the super user's password needs 10 to 200 characters");
        }
    }
    if let Some(e) = &s.email {
        if e.smtp_url.as_deref().is_none_or(str::is_empty) {
            bail!("[email] needs smtp_url (or FLOOR_SMTP_URL)");
        }
        if !e.smtp_url.as_deref().unwrap_or("").starts_with("smtp") {
            bail!("smtp_url starts with smtps:// or smtp://");
        }
        if !good_email(&e.from) {
            bail!("[email] from: '{}' isn't an email address", e.from);
        }
    }
    if let Some(g) = &s.sign_in.github
        && (g.client_id.is_empty() || g.client_secret.as_deref().is_none_or(str::is_empty))
    {
        bail!("[sign_in.github] needs client_id and client_secret (or FLOOR_GITHUB_CLIENT_SECRET)");
    }
    if let Some(ai) = s.ai.as_mut() {
        if !matches!(ai.provider.as_str(), "anthropic" | "openai") {
            bail!("[ai] provider is anthropic or openai");
        }
        if ai.api_key.as_deref().is_none_or(str::is_empty) {
            bail!("[ai] needs api_key (or FLOOR_AI_API_KEY)");
        }
    }
    Ok(())
}

/// The answers into floord's files, then floord restarted with them and Floor's email sender
/// added. Only what was given changes: a part left out keeps what the server has.
async fn configure(s: &Setup) -> anyhow::Result<()> {
    let env_path = Path::new(ETC).join("floord.env");
    let toml_path = Path::new(ETC).join("floord.toml");
    let mut env = std::fs::read_to_string(&env_path)
        .with_context(|| format!("reading {}", env_path.display()))?;
    let mut conf = std::fs::read_to_string(&toml_path)
        .with_context(|| format!("reading {}", toml_path.display()))?;
    let (env0, conf0) = (env.clone(), conf.clone());

    if let Some(a) = &s.admin {
        // Let's Encrypt's notices about the certificates go to the super user.
        conf = set_key(
            &conf,
            "gateway.acme",
            "contact",
            &format!("[{}]", quoted(&format!("mailto:{}", a.email))),
        );
    }
    if let Some(e) = &s.email {
        let url = e.smtp_url.clone().unwrap_or_default();
        env = set_env(&env, "FLOORD_NOTIFY__SMTP_URL", &url);
        conf = set_key(&conf, "notify", "relay", &quoted(&smtp_host(&url)));
    }
    if let Some(on) = s.sign_in.passkeys {
        conf = set_key(
            &conf,
            "sign_in",
            "passkeys",
            if on { "true" } else { "false" },
        );
    }
    if let Some(g) = &s.sign_in.github {
        conf = set_key(&conf, "sign_in.github", "client_id", &quoted(&g.client_id));
        env = set_env(
            &env,
            "FLOORD_SIGN_IN__GITHUB__CLIENT_SECRET",
            g.client_secret.as_deref().unwrap_or_default(),
        );
    }
    if let Some(ai) = &s.ai {
        let key = ai.api_key.as_deref().unwrap_or_default();
        let (url_key, env_key) = if ai.provider == "openai" {
            ("openai_base_url", "FLOORD_AI__OPENAI_API_KEY")
        } else {
            ("anthropic_base_url", "FLOORD_AI__ANTHROPIC_API_KEY")
        };
        env = set_env(&env, env_key, key);
        if let Some(url) = ai.base_url.as_deref().filter(|u| !u.is_empty()) {
            conf = set_key(&conf, "ai", url_key, &quoted(url));
        }
        if let Some(model) = ai.model.as_deref().filter(|m| !m.is_empty()) {
            let model = ai_model(&ai.provider, model);
            conf = set_key(&conf, "ai", "default_model", &quoted(&model));
        }
    }

    if env == env0 && conf == conf0 {
        return Ok(());
    }
    toml::from_str::<toml::Table>(&conf)
        .context("the new floord.toml doesn't parse; nothing was written")?;
    std::fs::write(&env_path, env)?;
    std::fs::write(&toml_path, conf)?;
    println!("\n== Settings\nwrote {ETC}/floord.env and floord.toml; restarting floord");
    run("systemctl", &["restart", "floord"])?;
    wait_ready().await?;

    if let Some(e) = &s.email {
        email_sender(e).await;
    }
    Ok(())
}

/// Floor's own From address (for sign-in links, invites, alerts): its domain and the sender.
async fn email_sender(e: &Email) {
    let Some(token) = admin_token() else { return };
    let Ok(client) = Client::new(LOCAL, Some(token)) else {
        return;
    };
    let domain = e.from.rsplit('@').next().unwrap_or_default().to_owned();
    let made: anyhow::Result<EmailDomain> = client
        .call(
            Method::POST,
            "/v1/email/domains",
            &CreateEmailDomain {
                domain: domain.clone(),
                project: None,
            },
        )
        .await;
    let d = match made {
        Ok(d) => Some(d),
        Err(_) => match crate::messaging::domain_id(&client, &domain).await {
            Ok(id) => client
                .post_empty(&format!("/v1/email/domains/{id}/check"))
                .await
                .ok(),
            Err(err) => {
                println!("couldn't add {domain} as Floor's sending domain: {err:#}");
                None
            }
        },
    };
    let sent: anyhow::Result<EmailSender> = client
        .call(
            Method::POST,
            "/v1/email/senders",
            &CreateEmailSender {
                address: e.from.clone(),
                name: e.from_name.clone().unwrap_or_else(|| "Floor".into()),
                project: None,
            },
        )
        .await;
    match sent {
        Ok(s) => println!("Floor sends email as {} <{}>", s.name, s.address),
        Err(err) if format!("{err:#}").contains("already") => {}
        Err(err) => println!("couldn't add {} as Floor's sender: {err:#}", e.from),
    }
    if let Some(d) = d {
        crate::messaging::print_domain(&d);
        if !d.can_send {
            println!("Email waits for these DNS records; then: floor email check-domain {domain}");
        }
    }
}

async fn summary(s: &Setup) {
    let conf = std::fs::read_to_string(Path::new(ETC).join("floord.toml")).unwrap_or_default();
    let url = public_url(&conf).unwrap_or_else(|| "this server".into());
    let host = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .to_owned();
    let methods = sign_in_methods().await;
    let on = |k: &str| {
        methods
            .as_ref()
            .and_then(|m| m.get(k))
            .copied()
            .unwrap_or(false)
    };
    println!("\n== Floor is set up\n");
    println!("Console    {url}");
    if let Some(a) = &s.admin {
        println!("Sign in    {} with the password you chose", a.email);
    }
    println!(
        "Sign-in    email and password{}{}{}",
        if on("passkey") { ", passkeys" } else { "" },
        if on("email_link") {
            ", a link by email"
        } else {
            ""
        },
        if on("github") { ", GitHub" } else { "" },
    );
    if let Some(a) = assistant().await {
        let on = a["enabled"].as_bool().unwrap_or(false);
        let model = a["model"].as_str().unwrap_or("?");
        let why = a["reason"].as_str().unwrap_or("no AI provider set");
        if on {
            println!("Assistant  on, with {model}");
        } else {
            println!("Assistant  off: {why}");
        }
    }
    println!("DNS        {host}, *.{host} and files.{host} → this server");
    println!(
        "Later      sudo floor server install --config floor-server.toml adds what you skipped"
    );
}

// --- upgrade and status ----------------------------------------------------------------------

async fn upgrade(args: UpgradeArgs) -> anyhow::Result<()> {
    check_machine(args.release.dry_run)?;
    if !args.release.dry_run && !Path::new(ETC).join("floord.toml").exists() {
        bail!("Floor isn't installed here yet: floor server install");
    }
    if !args.release.dry_run && !is_root() {
        return again_as_root(&["server", "upgrade"], &args.release, None);
    }
    let rel = fetch_release(&args.release).await?;
    // When the server's install files changed, the whole install runs again (as floor-deploy
    // does): an upgrade alone wouldn't apply them.
    let last = std::fs::read_to_string(Path::new(RELEASES).join("server-files.sha256"))
        .unwrap_or_default();
    let whole = files_sum(&rel)? != last.trim();
    if whole {
        println!(
            "the server's install files changed since the last install: installing the whole server"
        );
    }
    if args.release.dry_run {
        dry_run(&rel, &[], !whole);
        return Ok(());
    }
    run_install(&rel, &[], !whole)
}

async fn status() -> anyhow::Result<()> {
    let conf = std::fs::read_to_string(Path::new(ETC).join("floord.toml"));
    let Ok(conf) = conf else {
        println!("Floor isn't installed on this machine: floor server install");
        return Ok(());
    };
    println!(
        "Address    {}",
        public_url(&conf).unwrap_or_else(|| "?".into())
    );
    let version = Command::new("/usr/local/bin/floord")
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|v| !v.is_empty());
    println!(
        "floord     {}",
        version.as_deref().unwrap_or("not installed")
    );
    let ready = reqwest::Client::new()
        .get(format!("{LOCAL}/readyz"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success());
    println!(
        "Ready      {}",
        if ready {
            "yes"
        } else {
            "no (journalctl -u floord)"
        }
    );
    for unit in [
        "floord",
        "postgresql@17-main",
        "valkey-server",
        "redis-server",
        "garage",
        "mediamtx",
    ] {
        let out = Command::new("systemctl").args(["is-active", unit]).output();
        let state = out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        if state == "inactive" && unit.ends_with("-server") {
            continue; // Valkey or Redis: one of the two.
        }
        println!(
            "{unit:<18} {}",
            match state.as_str() {
                "" => "unknown",
                // floord runs it only while a project has a camera.
                "inactive" if unit == "mediamtx" => "off (starts with the first camera)",
                state => state,
            }
        );
    }
    Ok(())
}

// --- the release -----------------------------------------------------------------------------

/// A release unpacked: floord, the console and deploy/server.
struct Release {
    dir: PathBuf,
    version: String,
    /// Removed when done (a dry run's).
    _temp: Option<TempDir>,
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn fetch_release(args: &ReleaseArgs) -> anyhow::Result<Release> {
    let want = args.version.as_deref().map(|v| {
        v.trim_start_matches("floord-")
            .trim_start_matches('v')
            .to_owned()
    });
    let (version, archive, sums) = match &args.from {
        Some(dir) => {
            let version = match want {
                Some(v) => v,
                None => newest_in(dir)?,
            };
            let name = format!("floord-{version}-{TARGET}.tar.gz");
            let archive = std::fs::read(dir.join(&name))
                .with_context(|| format!("{} has no {name}", dir.display()))?;
            let sums = std::fs::read_to_string(dir.join("SHA256SUMS"))
                .with_context(|| format!("{} has no SHA256SUMS", dir.display()))?;
            println!("installing floord {version} from {}", dir.display());
            (version, archive, sums)
        }
        None => {
            let repo = std::env::var("FLOOR_REPO").unwrap_or_else(|_| "alihussnainrb/floor".into());
            let http = reqwest::Client::builder()
                .user_agent(concat!("floor-cli/", env!("CARGO_PKG_VERSION")))
                .https_only(true)
                .build()?;
            let version = match want {
                Some(v) => v,
                None => newest_on_github(&http, &repo).await?,
            };
            let base = format!("https://github.com/{repo}/releases/download/floord-v{version}");
            println!("downloading floord {version} from github.com/{repo}");
            let get = |url: String| {
                let http = http.clone();
                async move {
                    let res = http.get(&url).send().await?.error_for_status()?;
                    anyhow::Ok(res.bytes().await?.to_vec())
                }
            };
            let sums =
                String::from_utf8(get(format!("{base}/SHA256SUMS")).await.with_context(|| {
                    format!("floord {version} has no release on github.com/{repo}")
                })?)?;
            let archive = get(format!("{base}/floord-{version}-{TARGET}.tar.gz")).await?;
            (version, archive, sums)
        }
    };
    let name = format!("floord-{version}-{TARGET}.tar.gz");
    let want = sums
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, f)| f.trim().trim_start_matches('*') == name)
        .map(|(h, _)| h.to_lowercase())
        .with_context(|| format!("SHA256SUMS doesn't list {name}"))?;
    let got = hex::encode(Sha256::digest(&archive));
    if want != got {
        bail!("{name} doesn't match SHA256SUMS (got {got}, want {want})");
    }
    println!("{name} matches SHA256SUMS");

    let (dir, temp) = if args.dry_run {
        let dir = std::env::temp_dir().join(format!("floord-{version}-{}", std::process::id()));
        (dir.clone(), Some(TempDir(dir)))
    } else {
        std::fs::create_dir_all(RELEASES)?;
        let stamp = time::OffsetDateTime::now_utc().format(time::macros::format_description!(
            "[year][month][day]T[hour][minute][second]Z"
        ))?;
        (
            Path::new(RELEASES).join(format!("{stamp}-floord-{version}")),
            None,
        )
    };
    std::fs::create_dir_all(&dir)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive.as_slice()));
    tar.set_preserve_ownerships(false);
    tar.unpack(&dir)
        .with_context(|| format!("unpacking {name}"))?;
    for f in [
        "floord",
        "console",
        "deploy/server/install.sh",
        "deploy/server/floor-deploy",
    ] {
        if !dir.join(f).exists() {
            bail!("{name} has no {f}");
        }
    }
    Ok(Release {
        dir,
        version,
        _temp: temp,
    })
}

/// floord's newest release on GitHub: tags floord-v<version>, without a dash (a prerelease).
/// Read from git's list of refs, which has no rate limit like GitHub's API.
async fn newest_on_github(http: &reqwest::Client, repo: &str) -> anyhow::Result<String> {
    let refs = http
        .get(format!(
            "https://github.com/{repo}.git/info/refs?service=git-upload-pack"
        ))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await
        .with_context(|| format!("can't list {repo}'s tags on GitHub"))?;
    let text = String::from_utf8_lossy(&refs);
    newest(
        text.split(|c: char| !c.is_ascii_graphic())
            .filter_map(|w| w.split("refs/tags/floord-v").nth(1)),
    )
    .with_context(|| format!("{repo} has no floord release yet"))
}

fn newest_in(dir: &Path) -> anyhow::Result<String> {
    let names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    let suffix = format!("-{TARGET}.tar.gz");
    newest(
        names
            .iter()
            .filter_map(|n| n.strip_prefix("floord-")?.strip_suffix(suffix.as_str())),
    )
    .with_context(|| format!("{} has no floord release for {TARGET}", dir.display()))
}

/// The highest plain version (`0.12.1` over `0.9.3`); one with a dash is a prerelease.
fn newest<'a>(versions: impl Iterator<Item = &'a str>) -> Option<String> {
    versions
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .filter_map(|v| {
            let key: Option<Vec<u64>> = v.split('.').map(|p| p.parse().ok()).collect();
            Some((key?, v))
        })
        .max()
        .map(|(_, v)| v.to_owned())
}

/// What the server is set up from, summed as floor-deploy sums it.
fn files_sum(rel: &Release) -> anyhow::Result<String> {
    let out = Command::new("sh")
        .arg("-c")
        .arg("find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-64")
        .current_dir(rel.dir.join("deploy/server"))
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn dry_run(rel: &Release, env: &[(&str, String)], upgrade: bool) {
    println!(
        "dry run: floord {} unpacked in {} (removed now); as root this runs:",
        rel.version,
        rel.dir.display()
    );
    let shown: Vec<String> = env
        .iter()
        .map(|(k, v)| {
            if k.ends_with("PASSWORD") {
                format!("{k}=({} characters)", v.chars().count())
            } else {
                format!("{k}={v}")
            }
        })
        .collect();
    println!(
        "{}{}FLOORD_BIN=… CONSOLE_DIR=… bash deploy/server/install.sh",
        shown.iter().map(|s| format!("{s} ")).collect::<String>(),
        if upgrade { "FLOOR_UPGRADE=1 " } else { "" }
    );
}

/// The release's install.sh, with the answers in its environment (never on a command line,
/// where ps would show a password); then the releases folder tidied.
fn run_install(rel: &Release, env: &[(&str, String)], upgrade: bool) -> anyhow::Result<()> {
    println!(
        "installing floord {}{}",
        rel.version,
        if upgrade { " (upgrade)" } else { "" }
    );
    let mut cmd = Command::new("bash");
    cmd.arg(rel.dir.join("deploy/server/install.sh"))
        .env_remove("FLOOR_UPGRADE")
        .env("FLOORD_BIN", rel.dir.join("floord"))
        .env("CONSOLE_DIR", rel.dir.join("console"))
        .stdin(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    if upgrade {
        cmd.env("FLOOR_UPGRADE", "1");
    }
    let status = cmd.status().context("running install.sh")?;
    if !status.success() {
        bail!("install.sh stopped ({status}); fix what it says and run this again");
    }
    std::fs::write(
        Path::new(RELEASES).join("server-files.sha256"),
        files_sum(rel)? + "\n",
    )?;
    if let Ok(rev) = std::fs::read(rel.dir.join("REVISION")) {
        std::fs::write(Path::new(RELEASES).join("current"), rev)?;
    }
    // The last 5 releases stay (with floor-deploy's), by name: each starts with when.
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(RELEASES)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.reverse();
    for old in dirs.into_iter().skip(5) {
        let _ = std::fs::remove_dir_all(old);
    }
    println!("installed floord {}", rel.version);
    Ok(())
}

// --- root ------------------------------------------------------------------------------------

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

/// The same command under sudo (this binary by its path: ~/.local/bin isn't on root's PATH),
/// with the answers on its standard input.
fn again_as_root(cmd: &[&str], release: &ReleaseArgs, setup: Option<&Setup>) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("finding this floor binary")?;
    println!("Floor installs system services: continuing with sudo.");
    let mut c = Command::new("sudo");
    c.arg("--").arg(&exe).args(cmd);
    if let Some(v) = &release.version {
        c.args(["--version", v]);
    }
    if let Some(f) = &release.from {
        c.arg("--from").arg(std::fs::canonicalize(f)?);
    }
    if setup.is_some() {
        c.arg("--answers-on-stdin").stdin(Stdio::piped());
    }
    let mut child = c.spawn().context("running sudo (is it installed?)")?;
    if let Some(s) = setup {
        let mut stdin = child.stdin.take().context("sudo's standard input")?;
        stdin.write_all(serde_json::to_string(s)?.as_bytes())?;
    }
    let status = child.wait()?;
    std::process::exit(status.code().unwrap_or(1));
}

fn check_machine(dry_run: bool) -> anyhow::Result<()> {
    if !cfg!(target_os = "linux") {
        bail!(
            "Floor's server runs on Linux (Debian 13 or Ubuntu 24.04); this floor is for another system"
        );
    }
    if std::env::consts::ARCH != "x86_64" {
        bail!(
            "there's no floord release for {} yet; build it from source (site/docs/ship/self-host.md)",
            std::env::consts::ARCH
        );
    }
    if dry_run {
        return Ok(());
    }
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let field = |k: &str| {
        os.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .map(|v| v.trim_matches('"').to_owned())
            .unwrap_or_default()
    };
    match (field("ID").as_str(), field("VERSION_CODENAME").as_str()) {
        ("debian", "trixie") | ("ubuntu", "noble") => Ok(()),
        _ => bail!(
            "Floor's server needs Debian 13 (trixie) or Ubuntu 24.04 (noble); this is {}",
            field("PRETTY_NAME")
        ),
    }
}

// --- floord, running -------------------------------------------------------------------------

fn admin_token() -> Option<String> {
    let env = std::fs::read_to_string(Path::new(ETC).join("floord.env")).ok()?;
    env.lines()
        .find_map(|l| l.strip_prefix("FLOORD_SECURITY__ADMIN_TOKEN="))
        .map(str::to_owned)
        .filter(|t| !t.is_empty())
}

async fn wait_ready() -> anyhow::Result<()> {
    let http = reqwest::Client::new();
    for _ in 0..60 {
        let ok = http
            .get(format!("{LOCAL}/readyz"))
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success());
        if ok {
            println!("floord is up");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    bail!("floord didn't come up in 60 s with the new settings: journalctl -u floord -n 50")
}

/// The console assistant's state (`GET /v1/assistant`): on, its model, or why it's off.
async fn assistant() -> Option<serde_json::Value> {
    let client = Client::new(LOCAL, Some(admin_token()?)).ok()?;
    client.get("/v1/assistant").await.ok()
}

async fn sign_in_methods() -> Option<BTreeMap<String, bool>> {
    reqwest::Client::new()
        .get(format!("{LOCAL}/v1/auth/methods"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()
}

fn run(cmd: &str, args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new(cmd).args(args).status()?;
    if !status.success() {
        bail!("{cmd} {} failed ({status})", args.join(" "));
    }
    Ok(())
}

// --- floord's files ---------------------------------------------------------------------------

/// floord.env with `key=value` in place of any line for the key (set or commented out).
fn set_env(text: &str, key: &str, value: &str) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| {
            let l = l.trim_start_matches('#').trim_start();
            !l.starts_with(&format!("{key}="))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&format!("{key}={value}\n"));
    out
}

/// floord.toml with `key = value` in `[section]`: the key's line replaced, or added under the
/// section's header, or the section added at the end. Comments and the rest are kept.
fn set_key(text: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let line = format!("{key} = {value}");
    let Some(start) = lines.iter().position(|l| l.trim() == header) else {
        let mut out = text.trim_end().to_owned();
        out.push_str(&format!("\n\n{header}\n{line}\n"));
        return out;
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| start + 1 + i);
    let is_key = |l: &str| {
        l.split_once('=')
            .is_some_and(|(k, _)| k.trim() == key && !l.trim_start().starts_with('#'))
    };
    match (start + 1..end).find(|&i| is_key(&lines[i])) {
        Some(i) => lines[i] = line,
        None => lines.insert(start + 1, line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn quoted(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

fn public_url(conf: &str) -> Option<String> {
    let t: toml::Table = toml::from_str(conf).ok()?;
    Some(t.get("server")?.get("public_url")?.as_str()?.to_owned())
}

/// `smtps://user:pass@email-smtp.eu-west-1.amazonaws.com:465` → `email-smtp.eu-west-1.amazonaws.com`.
fn smtp_host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    rest.split([':', '/', '?'])
        .next()
        .unwrap_or(rest)
        .to_owned()
}

// --- answers ---------------------------------------------------------------------------------

/// The model as floord names it, which picks the provider: `openai/<model>` for an
/// OpenAI-compatible API, a `claude-…` id or `anthropic/<model>` for an Anthropic-compatible one.
fn ai_model(provider: &str, model: &str) -> String {
    match provider {
        "openai" if !model.starts_with("openai/") => format!("openai/{model}"),
        "anthropic" if !model.starts_with("claude") && !model.starts_with("anthropic/") => {
            format!("anthropic/{model}")
        }
        _ => model.to_owned(),
    }
}

fn ai_defaults(provider: &str) -> (&'static str, &'static str) {
    if provider == "openai" {
        ("https://api.openai.com/v1", "gpt-5")
    } else {
        ("https://api.anthropic.com", "claude-opus-5-5")
    }
}

fn line(prompt: &str, default: &str) -> anyhow::Result<String> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut buf = String::new();
    if std::io::stdin().read_line(&mut buf)? == 0 {
        bail!("no answer (the terminal closed)");
    }
    let answer = buf.trim();
    Ok(if answer.is_empty() { default } else { answer }.to_owned())
}

fn secret(prompt: &str) -> anyhow::Result<String> {
    Ok(rpassword::prompt_password(prompt)?.trim().to_owned())
}

fn yes_no(prompt: &str, default: bool) -> anyhow::Result<bool> {
    loop {
        match line(prompt, "")?.to_lowercase().as_str() {
            "" => return Ok(default),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => println!("y or n, please."),
        }
    }
}

fn new_password() -> anyhow::Result<String> {
    loop {
        let p = rpassword::prompt_password("Password (10 characters or more): ")?;
        if p.chars().count() < 10 {
            println!("At least 10 characters, please.");
        } else if p.chars().count() > 200 {
            println!("200 characters at most, please.");
        } else if rpassword::prompt_password("The same again: ")? != p {
            println!("They differ; once more.");
        } else {
            return Ok(p);
        }
    }
}

fn name_of(email: &str) -> String {
    email.split('@').next().unwrap_or(email).to_owned()
}

/// `floor.example.com` from `https://Floor.example.com/` and the like.
fn clean_host(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
    s.split(['/', ':']).next().unwrap_or(s).to_owned()
}

fn good_host(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    labels.len() >= 2
        && h.len() <= 253
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

fn good_email(e: &str) -> bool {
    match e.split_once('@') {
        Some((user, domain)) => {
            !user.is_empty()
                && !e.contains(char::is_whitespace)
                && !domain.contains('@')
                && domain.contains('.')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_into_their_section() {
        let conf = "[server]\npublic_url = \"https://floor.example.com\"\n\n[gateway.acme]\ncontact = [\"mailto:ops@example.org\"]\n# a comment\n\n[ai]\n";
        let c = set_key(
            conf,
            "gateway.acme",
            "contact",
            "[\"mailto:me@example.com\"]",
        );
        assert!(c.contains("contact = [\"mailto:me@example.com\"]\n# a comment"));
        assert!(!c.contains("ops@example.org"));
        let c = set_key(&c, "sign_in", "passkeys", "true");
        assert!(c.ends_with("[sign_in]\npasskeys = true\n"));
        let c = set_key(&c, "sign_in", "passkeys", "false");
        assert_eq!(c.matches("passkeys").count(), 1);
        let c = set_key(&c, "ai", "default_model", &quoted("openai/gpt-5"));
        assert!(c.contains("[ai]\ndefault_model = \"openai/gpt-5\""));
        let t: toml::Table = toml::from_str(&c).unwrap();
        assert_eq!(t["sign_in"]["passkeys"].as_bool(), Some(false));
        assert_eq!(public_url(&c).as_deref(), Some("https://floor.example.com"));
    }

    #[test]
    fn env_lines_are_replaced_not_repeated() {
        let env = "FLOORD_SECURITY__ADMIN_TOKEN=x\n# FLOORD_NOTIFY__SMTP_URL=smtps://USER:PASS@host:465\n";
        let e = set_env(
            env,
            "FLOORD_NOTIFY__SMTP_URL",
            "smtps://a:b@smtp.example.com:465",
        );
        let e = set_env(
            &e,
            "FLOORD_NOTIFY__SMTP_URL",
            "smtps://a:c@smtp.example.com:465",
        );
        assert_eq!(
            e,
            "FLOORD_SECURITY__ADMIN_TOKEN=x\nFLOORD_NOTIFY__SMTP_URL=smtps://a:c@smtp.example.com:465\n"
        );
    }

    #[test]
    fn versions_hosts_and_addresses() {
        assert_eq!(
            newest(["0.9.3", "0.12.1", "0.12.1-rc.1", "1.0"].into_iter()).as_deref(),
            Some("1.0")
        );
        assert_eq!(
            newest(["0.9.3", "0.12.1"].into_iter()).as_deref(),
            Some("0.12.1")
        );
        assert_eq!(
            clean_host("https://Floor.Example.com/login"),
            "floor.example.com"
        );
        assert!(good_host("floor.example.com") && !good_host("localhost") && !good_host("-a.com"));
        assert!(
            good_email("you@example.com") && !good_email("you@example") && !good_email("a b@c.d")
        );
        assert_eq!(ai_model("openai", "gpt-5"), "openai/gpt-5");
        assert_eq!(ai_model("openai", "openai/gpt-5"), "openai/gpt-5");
        assert_eq!(ai_model("anthropic", "claude-opus-5-5"), "claude-opus-5-5");
        assert_eq!(ai_model("anthropic", "glm-4.6"), "anthropic/glm-4.6");
        assert_eq!(
            smtp_host("smtps://u:p@w@email-smtp.eu-west-1.amazonaws.com:465"),
            "email-smtp.eu-west-1.amazonaws.com"
        );
    }

    #[test]
    fn a_config_file_reads_and_checks() {
        let mut s: Setup = toml::from_str(
            r#"
host = "https://floor.example.com/"
[admin]
email = "you@example.com"
password = "a long password"
[email]
smtp_url = "smtps://u:p@smtp.example.com:465"
from = "floor@example.com"
[sign_in]
passkeys = true
[ai]
provider = "openai"
api_key = "k"
"#,
        )
        .unwrap();
        check(&mut s, false).unwrap();
        assert_eq!(s.host.as_deref(), Some("floor.example.com"));
        assert!(
            toml::from_str::<Setup>("hots = \"x\"").is_err(),
            "a misspelt key is an error"
        );
        let mut bad = s.clone();
        bad.admin.as_mut().unwrap().password = Some("short".into());
        assert!(check(&mut bad, false).is_err());
        assert!(
            check(&mut Setup::default(), false).is_err(),
            "a fresh install needs its hostname"
        );
        assert!(check(&mut Setup::default(), true).is_ok());
    }
}
