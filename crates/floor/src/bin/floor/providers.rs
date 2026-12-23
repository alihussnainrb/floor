//! `floor providers`: the services a project sends email, SMS, push and WhatsApp through (SMTP,
//! Resend, SES, Postmark; Twilio, Vonage, its own endpoint; Expo, Firebase, Apple; WhatsApp
//! numbers on Meta's Cloud API, looked at further with `floor providers whatsapp`).
//!
//! Secrets are never arguments: `--secret api_key` asks for the value (or reads stdin), and
//! `--secret-file private_key=AuthKey.p8` reads a file, so they stay out of shell history.

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Subcommand;
use floor::api::{
    Message, MessageProvider, MessagingOverview, ProviderKind, ProviderRole, PutProvider,
    TestProvider,
};
use reqwest::Method;
use serde_json::{Map, Value};

use crate::client::Client;
use crate::whatsapp::WhatsappCmd;
use crate::{print_json, print_table, read_secret};

#[derive(Subcommand)]
pub enum ProvidersCmd {
    /// A project's providers by channel, and Floor's built-in email allowance.
    List { project: String },
    /// Add a provider. Kinds: smtp, resend, ses, postmark (email); twilio, vonage, webhook
    /// (SMS); expo, fcm, apns (push); whatsapp_cloud (a WhatsApp number on Meta's Cloud API:
    /// `--set phone_number_id=… --set waba_id=… --secret access_token --secret app_secret`).
    /// Without --role it becomes the channel's main provider if
    /// it has none, else its backup if it has none, else it's added off.
    Add {
        project: String,
        kind: String,
        #[arg(long)]
        name: Option<String>,
        /// main, backup or off.
        #[arg(long)]
        role: Option<String>,
        /// A setting, `name=value`, e.g. `from_email=hi@acme.com`; repeat for several.
        #[arg(long = "set", value_parser = parse_pair)]
        settings: Vec<(String, String)>,
        /// A secret setting's name, e.g. `api_key`; its value is asked for (or read from stdin).
        #[arg(long = "secret")]
        secrets: Vec<String>,
        /// A secret setting read from a file, `name=path`, e.g. `service_account=key.json`.
        #[arg(long = "secret-file", value_parser = parse_path)]
        secret_files: Vec<(String, PathBuf)>,
    },
    /// Change a provider: its name, role, settings (all of them, replaced) or secrets (only
    /// those named).
    Update {
        project: String,
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long = "set", value_parser = parse_pair)]
        settings: Vec<(String, String)>,
        #[arg(long = "secret")]
        secrets: Vec<String>,
        #[arg(long = "secret-file", value_parser = parse_path)]
        secret_files: Vec<(String, PathBuf)>,
    },
    /// Send one message through the provider now: an address, a phone number (`+…`), or for
    /// push `user:<id>` or a device token.
    Test {
        project: String,
        id: String,
        #[arg(long)]
        to: String,
    },
    /// Remove a provider: messages stop going through it.
    Remove { project: String, id: String },
    /// A WhatsApp number's state at Meta and its webhook.
    #[command(subcommand)]
    Whatsapp(WhatsappCmd),
}

fn parse_pair(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "use name=value".to_owned())
}

fn parse_path(s: &str) -> Result<(String, PathBuf), String> {
    parse_pair(s).map(|(k, v)| (k, PathBuf::from(v)))
}

fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn parse_word<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> anyhow::Result<T> {
    serde_json::from_value(Value::String(s.to_owned()))
        .with_context(|| format!("{s:?} isn't a {what}"))
}

fn settings(pairs: Vec<(String, String)>) -> Map<String, Value> {
    pairs
        .into_iter()
        .map(|(k, v)| {
            // Ports and other numbers go as numbers; everything else as text.
            let v = v
                .parse::<i64>()
                .map(Value::from)
                .unwrap_or(Value::String(v));
            (k, v)
        })
        .collect()
}

fn secrets(
    names: Vec<String>,
    files: Vec<(String, PathBuf)>,
) -> anyhow::Result<Map<String, Value>> {
    let mut out = Map::new();
    for name in names {
        let v = read_secret(&format!("{name}: "))?;
        if v.is_empty() {
            bail!("{name} is empty");
        }
        out.insert(name, Value::String(v));
    }
    for (name, path) in files {
        let v = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        out.insert(name, Value::String(v));
    }
    Ok(out)
}

fn show(p: &MessageProvider) {
    println!(
        "{} {} · {} · {}",
        p.id,
        p.name,
        word(&p.kind),
        word(&p.role)
    );
    for (k, v) in &p.settings {
        let v = v
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string());
        println!("  {k:<18}{v}");
    }
    for s in &p.secrets {
        println!("  {s:<18}(set)");
    }
    if let Some(n) = &p.whatsapp {
        println!(
            "  {:<18}{} · {}",
            "number",
            n.display_phone_number.as_deref().unwrap_or("not read yet"),
            word(&n.status).replace('_', " ")
        );
        println!("  {:<18}{}", "webhook URL", n.webhook_url);
        println!("  {:<18}{}", "verify token", n.verify_token);
    }
    if let Some(e) = &p.check_error {
        println!("  last check failed: {e}");
    }
}

pub async fn providers(client: &Client, cmd: ProvidersCmd, json: bool) -> anyhow::Result<()> {
    let base = |p: &str| format!("/v1/projects/{p}/messaging/providers");
    match cmd {
        ProvidersCmd::List { project } => {
            let o: MessagingOverview = client
                .get(&format!("/v1/projects/{project}/messaging"))
                .await?;
            if json {
                return print_json(&o);
            }
            let rows: Vec<[String; 6]> = o
                .providers
                .iter()
                .map(|p| {
                    [
                        p.id.to_string(),
                        word(&p.channel),
                        word(&p.kind),
                        p.name.clone(),
                        word(&p.role),
                        match (&p.check_error, p.checked_at) {
                            (Some(_), _) => "failing".into(),
                            (None, Some(_)) => "ok".into(),
                            (None, None) => "not tested".into(),
                        },
                    ]
                })
                .collect();
            print_table(["ID", "CHANNEL", "KIND", "NAME", "ROLE", "CHECK"], &rows);
            let b = &o.builtin_email;
            if b.available && !o.providers.iter().any(|p| word(&p.channel) == "email") {
                println!(
                    "\nEmail goes through Floor's built-in sender ({}): {} of {} this month.",
                    b.from.as_deref().unwrap_or("-"),
                    b.used_this_month,
                    b.monthly_limit
                );
            }
        }
        ProvidersCmd::Add {
            project,
            kind,
            name,
            role,
            settings: set,
            secrets: names,
            secret_files,
        } => {
            let kind: ProviderKind = parse_word(&kind, "provider kind")?;
            let body = PutProvider {
                kind: Some(kind),
                name,
                role: role
                    .map(|r| parse_word::<ProviderRole>(&r, "role (main, backup or off)"))
                    .transpose()?,
                settings: Some(settings(set)),
                secrets: secrets(names, secret_files)?,
            };
            let p: MessageProvider = client.call(Method::POST, &base(&project), &body).await?;
            if json {
                return print_json(&p);
            }
            show(&p);
            if p.kind == ProviderKind::WhatsappCloud {
                println!(
                    "Next: in the Meta app, WhatsApp → Configuration: paste the webhook URL and \
                     verify token above, and subscribe to `messages`."
                );
            } else {
                println!("Next: floor providers test {project} {} --to …", p.id);
            }
        }
        ProvidersCmd::Update {
            project,
            id,
            name,
            role,
            settings: set,
            secrets: names,
            secret_files,
        } => {
            let body = PutProvider {
                kind: None,
                name,
                role: role
                    .map(|r| parse_word::<ProviderRole>(&r, "role (main, backup or off)"))
                    .transpose()?,
                settings: (!set.is_empty()).then(|| settings(set)),
                secrets: secrets(names, secret_files)?,
            };
            let p: MessageProvider = client
                .call(Method::PATCH, &format!("{}/{id}", base(&project)), &body)
                .await?;
            if json {
                return print_json(&p);
            }
            show(&p);
        }
        ProvidersCmd::Test { project, id, to } => {
            let m: Message = client
                .call(
                    Method::POST,
                    &format!("{}/{id}/test", base(&project)),
                    &TestProvider { to },
                )
                .await?;
            if json {
                return print_json(&m);
            }
            println!("{} {} → {}", word(&m.status), m.id, m.to);
            if let Some(e) = &m.error {
                println!("  {e}");
            }
        }
        ProvidersCmd::Remove { project, id } => {
            client
                .no_content::<()>(Method::DELETE, &format!("{}/{id}", base(&project)), None)
                .await?;
            println!("Removed {id}");
        }
        ProvidersCmd::Whatsapp(cmd) => return crate::whatsapp::whatsapp(client, cmd, json).await,
    }
    Ok(())
}
