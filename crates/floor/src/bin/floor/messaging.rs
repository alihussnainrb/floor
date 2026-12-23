//! `floor messages`, `floor templates` and `floor email`: sending, the message log, templates,
//! sending domains, senders and the suppression list.

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Subcommand;
use floor::api::{
    AddSuppression, Channel, CreateEmailDomain, CreateEmailSender, EmailDomain, EmailOverview,
    EmailSender, Message, MessageDetail, MessageStats, PutTemplate, SendMessage, Suppression,
    Template, TestTemplate,
};
use reqwest::Method;
use serde_json::Value;
use time::format_description::well_known::Rfc3339;

use crate::client::{Client, OfProject};
use crate::{print_json, print_table};

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)] // parsed once from the command line
pub enum MessagesCmd {
    /// Send an email, SMS or push notification: a template with variables, or (a subject and)
    /// text. Goes through the project's providers (`floor providers`).
    Send {
        project: String,
        /// An email address, or a phone number (`+…`) with --sms.
        #[arg(long)]
        to: String,
        /// Send an SMS instead of an email.
        #[arg(long, conflicts_with_all = ["push", "whatsapp"])]
        sms: bool,
        /// Send a push notification: --to user:<id> or a device's push token; --subject is the
        /// title.
        #[arg(long, conflicts_with = "whatsapp")]
        push: bool,
        /// Send a WhatsApp message, from the project's main number (its backup when it can't).
        #[arg(long)]
        whatsapp: bool,
        /// Push only: JSON data for the app.
        #[arg(long)]
        data: Option<String>,
        #[arg(long)]
        template: Option<String>,
        /// `en` or `ur`.
        #[arg(long)]
        lang: Option<String>,
        /// A template variable, `name=value`; repeat for several.
        #[arg(long = "var", value_parser = parse_var)]
        vars: Vec<(String, String)>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        text: Option<String>,
        /// A file with the HTML body.
        #[arg(long)]
        html_file: Option<PathBuf>,
        /// Email only: a sender address; defaults to the provider's (or the project's first).
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    /// The message log, newest first.
    List {
        #[command(flatten)]
        project: OfProject,
        /// queued, sent, delivered or failed.
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// One message with its timeline and bodies.
    Show { id: String },
    /// Send a failed message again.
    Retry { id: String },
    /// Counts by status over 30 days.
    Stats {
        #[command(flatten)]
        project: OfProject,
    },
}

#[derive(Subcommand)]
pub enum TemplatesCmd {
    /// The project's message templates.
    List {
        #[command(flatten)]
        project: OfProject,
    },
    /// One template, in every language it has.
    Show { project: String, name: String },
    /// Create a template or save its next version from a JSON file:
    /// {"channel": "email", "content": {"en": {"subject", "text", "html"}, "ur": {…}},
    ///  "variables": [{"name", "required", "sample"}]}
    Put {
        project: String,
        name: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Send the template with its sample values.
    Test {
        project: String,
        name: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        lang: Option<String>,
    },
    /// Delete a template.
    Delete { project: String, name: String },
}

#[derive(Subcommand)]
pub enum EmailCmd {
    /// The relay, today's numbers, domains (with their DNS checks) and senders.
    Status,
    /// Add a sending domain (Floor makes its DKIM key) and print the DNS records it needs.
    AddDomain {
        domain: String,
        /// Leave out for the platform's own domain.
        #[arg(long)]
        project: Option<String>,
    },
    /// Check a domain's SPF, DKIM and DMARC records now.
    CheckDomain { domain: String },
    /// Remove a sending domain.
    RemoveDomain { domain: String },
    /// Add a From address on one of the sending domains.
    AddSender {
        address: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        project: Option<String>,
    },
    /// Remove a sender address.
    RemoveSender { address: String },
    /// Addresses Floor won't send to.
    Suppressions,
    /// Stop sending to an address.
    Suppress {
        address: String,
        #[arg(long, default_value = "")]
        detail: String,
    },
    /// Send to an address again.
    Unsuppress { address: String },
}

fn parse_var(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "use name=value".to_owned())
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

fn status_word<T: serde::Serialize>(s: &T) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn message_rows(list: &[Message]) {
    let rows: Vec<[String; 6]> = list
        .iter()
        .map(|m| {
            [
                m.id.to_string(),
                when(m.created_at),
                m.project.clone().unwrap_or_else(|| "platform".into()),
                m.to.clone(),
                m.template
                    .clone()
                    .or_else(|| m.subject.clone())
                    .unwrap_or_default(),
                match &m.error {
                    Some(e) => format!("{} · {e}", status_word(&m.status)),
                    None => status_word(&m.status),
                },
            ]
        })
        .collect();
    print_table(
        [
            "ID",
            "CREATED",
            "PROJECT",
            "TO",
            "TEMPLATE / SUBJECT",
            "STATUS",
        ],
        &rows,
    );
}

pub async fn messages(client: &Client, cmd: MessagesCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        MessagesCmd::Send {
            project,
            to,
            sms,
            whatsapp,
            push,
            data,
            template,
            lang,
            vars,
            subject,
            text,
            html_file,
            from,
            idempotency_key,
        } => {
            let html = match html_file {
                Some(p) => Some(
                    std::fs::read_to_string(&p)
                        .with_context(|| format!("reading {}", p.display()))?,
                ),
                None => None,
            };
            let m: Message = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/messages"),
                    &SendMessage {
                        channel: Some(if sms {
                            Channel::Sms
                        } else if push {
                            Channel::Push
                        } else if whatsapp {
                            Channel::Whatsapp
                        } else {
                            Channel::Email
                        }),
                        to,
                        from,
                        template,
                        lang,
                        vars: vars
                            .into_iter()
                            .map(|(k, v)| (k, Value::String(v)))
                            .collect(),
                        subject,
                        text,
                        html,
                        idempotency_key,
                        data: data
                            .as_deref()
                            .map(serde_json::from_str)
                            .transpose()
                            .context("--data must be JSON")?,
                    },
                )
                .await?;
            if json {
                return print_json(&m);
            }
            println!("{} {} → {}", status_word(&m.status), m.id, m.to);
            if let Some(e) = &m.error {
                println!("  {e}");
            }
        }
        MessagesCmd::List {
            project,
            status,
            limit,
        } => {
            let mut of = format!("messages?limit={limit}");
            if let Some(s) = &status {
                of.push_str(&format!("&status={s}"));
            }
            let mut list: Vec<Message> = client
                .rows(project.slug(), &format!("/v1/admin/{of}"), &of)
                .await?;
            // Several projects' messages come one project after another.
            list.sort_by_key(|m| std::cmp::Reverse(m.created_at));
            list.truncate(limit as usize);
            if json {
                return print_json(&list);
            }
            message_rows(&list);
        }
        MessagesCmd::Show { id } => {
            let (_, d): (_, MessageDetail) = client.find(&format!("messages/{id}")).await?;
            if json {
                return print_json(&d);
            }
            let m = &d.message;
            println!("Message   {}", m.id);
            println!("Status    {}", status_word(&m.status));
            println!("From      {} <{}>", m.from_name, m.from);
            println!("To        {}", m.to);
            if let Some(t) = &m.template {
                println!(
                    "Template  {t} v{} · {}",
                    m.template_version.unwrap_or_default(),
                    m.lang.as_deref().unwrap_or("en")
                );
            }
            if let Some(s) = &m.subject {
                println!("Subject   {s}");
            }
            println!("Sent by   {}", m.sent_by);
            if let Some(r) = &d.provider_ref {
                println!("{:<10}{r}", m.provider.as_deref().unwrap_or("Relay"));
            }
            println!();
            for e in &m.events {
                println!(
                    "  {}  {}{}",
                    when(e.at),
                    status_word(&e.status),
                    e.note
                        .as_ref()
                        .map(|n| format!(" · {n}"))
                        .unwrap_or_default()
                );
            }
            println!("\n{}", d.text);
        }
        MessagesCmd::Retry { id } => {
            let (path, _): (_, MessageDetail) = client.find(&format!("messages/{id}")).await?;
            let m: Message = client.post_empty(&format!("{path}/retry")).await?;
            println!("{} queued again", m.id);
        }
        MessagesCmd::Stats { project } => {
            let all: Option<MessageStats> = match project.slug() {
                Some(p) => Some(
                    client
                        .get(&format!("/v1/projects/{p}/messages/stats"))
                        .await?,
                ),
                None => client.wide("/v1/admin/messages/stats").await?,
            };
            let Some(s) = all else {
                bail!("say which project: floor messages stats --project <project>");
            };
            if json {
                return print_json(&s);
            }
            println!(
                "{} messages in 30 days: {} queued, {} sent, {} delivered, {} read, {} failed, {} received",
                s.total, s.queued, s.sent, s.delivered, s.read, s.failed, s.received
            );
        }
    }
    Ok(())
}

pub async fn templates(client: &Client, cmd: TemplatesCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        TemplatesCmd::List { project } => {
            let list: Vec<Template> = client
                .rows(project.slug(), "/v1/admin/templates", "templates")
                .await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|t| {
                    [
                        t.project.clone(),
                        t.name.clone(),
                        status_word(&t.channel),
                        t.content.keys().cloned().collect::<Vec<_>>().join(", "),
                        format!("v{} · {} today", t.version, t.sent_today),
                    ]
                })
                .collect();
            print_table(
                ["PROJECT", "TEMPLATE", "CHANNEL", "LANGUAGES", "VERSION"],
                &rows,
            );
        }
        TemplatesCmd::Show { project, name } => {
            let t: Template = client
                .get(&format!("/v1/projects/{project}/templates/{name}"))
                .await?;
            print_json(&t)?;
        }
        TemplatesCmd::Put {
            project,
            name,
            file,
        } => {
            let raw = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let body: PutTemplate = serde_json::from_str(&raw)
                .context("the file isn't a template (see floor templates put --help)")?;
            let t: Template = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/templates/{name}"),
                    &body,
                )
                .await?;
            if json {
                return print_json(&t);
            }
            println!("Saved {}/{} v{}", t.project, t.name, t.version);
        }
        TemplatesCmd::Test {
            project,
            name,
            to,
            lang,
        } => {
            let m: Message = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/templates/{name}/test"),
                    &TestTemplate { to, lang },
                )
                .await?;
            println!("Queued test {} → {}", m.id, m.to);
        }
        TemplatesCmd::Delete { project, name } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/templates/{name}"),
                    None,
                )
                .await?;
            println!("Deleted {project}/{name}");
        }
    }
    Ok(())
}

pub(crate) fn print_domain(d: &EmailDomain) {
    println!(
        "{} ({}) · SPF {} · DKIM {} · DMARC {}{}",
        d.domain,
        d.project.as_deref().unwrap_or("platform"),
        d.spf,
        d.dkim,
        d.dmarc
            .as_deref()
            .map(|p| format!("p={p}"))
            .unwrap_or_else(|| "missing".into()),
        if d.can_send { "" } else { " · sending paused" }
    );
    for r in d.records.iter().filter(|r| !r.ok) {
        println!(
            "  add {} {} {}\n      {}",
            r.purpose, r.kind, r.name, r.value
        );
    }
}

pub(crate) async fn domain_id(client: &Client, domain: &str) -> anyhow::Result<uuid::Uuid> {
    let o: EmailOverview = client.get("/v1/email").await?;
    o.domains
        .iter()
        .find(|d| d.domain == domain.to_ascii_lowercase())
        .map(|d| d.id)
        .with_context(|| format!("{domain} isn't a sending domain"))
}

pub async fn email(client: &Client, cmd: EmailCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        EmailCmd::Status => {
            let o: EmailOverview = client.get("/v1/email").await?;
            if json {
                return print_json(&o);
            }
            if !o.configured {
                println!("Email is off: floord has no notify.smtp_url");
            }
            println!(
                "Relay {} · {} sent today · {:.1}% failed over 30 days · {} suppressed{}",
                o.relay,
                o.sent_today,
                o.bounce_rate_30d,
                o.suppressed,
                if o.enforce_dns {
                    ""
                } else {
                    " · DNS not enforced"
                }
            );
            println!();
            for d in &o.domains {
                print_domain(d);
            }
            if !o.senders.is_empty() {
                println!();
                let rows: Vec<[String; 3]> = o
                    .senders
                    .iter()
                    .map(|s| {
                        [
                            s.address.clone(),
                            s.name.clone(),
                            s.project.clone().unwrap_or_else(|| "platform".into()),
                        ]
                    })
                    .collect();
                print_table(["SENDER", "NAME", "PROJECT"], &rows);
            }
        }
        EmailCmd::AddDomain { domain, project } => {
            let d: EmailDomain = client
                .call(
                    Method::POST,
                    "/v1/email/domains",
                    &CreateEmailDomain { domain, project },
                )
                .await?;
            if json {
                return print_json(&d);
            }
            print_domain(&d);
        }
        EmailCmd::CheckDomain { domain } => {
            let id = domain_id(client, &domain).await?;
            let d: EmailDomain = client
                .post_empty(&format!("/v1/email/domains/{id}/check"))
                .await?;
            if json {
                return print_json(&d);
            }
            print_domain(&d);
        }
        EmailCmd::RemoveDomain { domain } => {
            let id = domain_id(client, &domain).await?;
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/email/domains/{id}"), None)
                .await?;
            println!("Removed {domain} and its senders");
        }
        EmailCmd::AddSender {
            address,
            name,
            project,
        } => {
            let s: EmailSender = client
                .call(
                    Method::POST,
                    "/v1/email/senders",
                    &CreateEmailSender {
                        address,
                        name,
                        project,
                    },
                )
                .await?;
            println!(
                "Added {} <{}>{}",
                s.name,
                s.address,
                if s.can_send {
                    ""
                } else {
                    " (paused until its domain's DNS passes)"
                }
            );
        }
        EmailCmd::RemoveSender { address } => {
            let o: EmailOverview = client.get("/v1/email").await?;
            let Some(s) = o
                .senders
                .iter()
                .find(|s| s.address == address.to_ascii_lowercase())
            else {
                bail!("{address} isn't a sender");
            };
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/email/senders/{}", s.id), None)
                .await?;
            println!("Removed {address}");
        }
        EmailCmd::Suppressions => {
            let list: Vec<Suppression> = client.get("/v1/email/suppressions").await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 4]> = list
                .iter()
                .map(|s| {
                    [
                        s.address.clone(),
                        s.reason.clone(),
                        when(s.created_at),
                        s.detail.clone(),
                    ]
                })
                .collect();
            print_table(["ADDRESS", "REASON", "SINCE", "DETAIL"], &rows);
        }
        EmailCmd::Suppress { address, detail } => {
            client
                .no_content(
                    Method::POST,
                    "/v1/email/suppressions",
                    Some(&AddSuppression {
                        address: address.clone(),
                        detail,
                    }),
                )
                .await?;
            println!("Floor won't send to {address}");
        }
        EmailCmd::Unsuppress { address } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/email/suppressions/{address}"),
                    None,
                )
                .await?;
            println!("Removed {address} from the suppression list");
        }
    }
    Ok(())
}
