//! The message log and the sender: products queue messages, a worker hands them to the
//! channel's main provider (then its backup, or Floor's relay for built-in email), retrying
//! transient failures; every change is a `message.status` webhook.

use std::error::Error as _;
use std::time::Duration;

use floor::api::{
    Channel, Message, MessageDetail, MessageEvent, MessageStats, MessageStatus, SendMessage,
};
use floor_core::{Error, Result, projects};
use lettre::AsyncTransport;
use serde_json::{Value, json};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::drivers::{self, Failure};
use crate::email::{self, Outgoing};
use crate::providers::{self, Provider};
use crate::{NotifyState, push, templates, whatsapp};

/// Wait before attempt n+1 after a transient failure; 6 attempts over about 4 hours.
const BACKOFF: [u64; 5] = [60, 300, 900, 3600, 10_800];
pub const MAX_ATTEMPTS: i32 = 6;
const BATCH: i64 = 16;
/// While a domain's DNS doesn't pass, its mail waits this long between looks.
const PAUSED_RECHECK: u64 = 600;
const KEEP_DAYS: i32 = 30;

pub(crate) fn status(s: &str) -> MessageStatus {
    serde_json::from_value(Value::String(s.to_owned())).unwrap_or(MessageStatus::Queued)
}

pub(crate) fn status_str(s: MessageStatus) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn event(status: MessageStatus, note: Option<String>) -> Value {
    json!([{ "status": status, "at": OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339).unwrap_or_default(), "note": note }])
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: Option<String>,
    channel: String,
    direction: String,
    status: String,
    to_addr: String,
    from_addr: String,
    from_name: String,
    template: Option<String>,
    template_version: Option<i32>,
    lang: Option<String>,
    subject: Option<String>,
    body_text: String,
    body_html: Option<String>,
    idempotency_key: Option<String>,
    sent_by: String,
    attempts: i32,
    next_attempt_at: Option<OffsetDateTime>,
    error: Option<String>,
    provider_ref: Option<String>,
    project_id: Option<Uuid>,
    provider: Option<String>,
    builtin: bool,
    data: Option<Json<Value>>,
    events: Json<Vec<MessageEvent>>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl Row {
    fn message(&self) -> Message {
        let st = status(&self.status);
        Message {
            id: self.id,
            project: self.project.clone(),
            channel: templates::channel(&self.channel),
            direction: self.direction.clone(),
            // Mid-hand-off reads as queued.
            status: if st == MessageStatus::Sending {
                MessageStatus::Queued
            } else {
                st
            },
            to: self.to_addr.clone(),
            from: self.from_addr.clone(),
            from_name: self.from_name.clone(),
            template: self.template.clone(),
            template_version: self.template_version,
            lang: self.lang.clone(),
            subject: self.subject.clone(),
            preview: self.body_text.chars().take(160).collect(),
            attempts: self.attempts,
            error: self.error.clone(),
            next_attempt_at: self.next_attempt_at,
            sent_by: self.sent_by.clone(),
            idempotency_key: self.idempotency_key.clone(),
            provider: self.provider.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            events: self.events.0.clone(),
        }
    }
}

const SELECT: &str = "SELECT m.id, p.slug AS project, m.channel, m.direction, m.status, m.to_addr,
        m.from_addr, m.from_name, m.template, m.template_version, m.lang, m.subject, m.body_text,
        m.body_html, m.idempotency_key, m.sent_by, m.attempts, m.next_attempt_at, m.error,
        m.provider_ref, m.project_id, pr.name AS provider, m.builtin, m.data, m.events,
        m.created_at, m.updated_at
     FROM notify.messages m LEFT JOIN core.projects p ON p.id = m.project_id
     LEFT JOIN notify.providers pr ON pr.id = m.provider_id";

async fn row(s: &NotifyState, id: Uuid) -> Result<Row> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE m.id = $1")))
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| Error::not_found("no such message"))
}

/// Queue a message for a project. Returns it and whether it is new (false: the idempotency key
/// matched an earlier one).
pub async fn send(
    s: &NotifyState,
    slug: &str,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    if let Some(key) = &input.idempotency_key {
        if key.is_empty() || key.len() > 200 {
            return Err(Error::invalid("idempotency_key is 1 to 200 characters"));
        }
        if let Some(id) = earlier(s, project_id, key).await? {
            return Ok((row(s, id).await?.message(), false));
        }
    }
    match input.channel.unwrap_or(Channel::Email) {
        Channel::Push => send_push(s, slug, project_id, input, actor).await,
        Channel::Sms => send_sms(s, slug, project_id, input, actor).await,
        Channel::Email => send_email(s, slug, project_id, input, actor).await,
        Channel::Whatsapp => send_whatsapp(s, slug, project_id, input, actor).await,
    }
}

async fn earlier(s: &NotifyState, project_id: Uuid, key: &str) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM notify.messages WHERE project_id = $1 AND idempotency_key = $2",
    )
    .bind(project_id)
    .bind(key)
    .fetch_optional(&s.db)
    .await?)
}

/// A template of `channel`, rendered, or the text (and subject) sent.
async fn content(
    s: &NotifyState,
    slug: &str,
    input: &SendMessage,
    channel: Channel,
    need_subject: bool,
) -> Result<(Option<(String, Option<i32>)>, templates::Rendered)> {
    match &input.template {
        Some(name) => {
            let t = templates::get(s, slug, name).await?;
            if t.channel != channel {
                return Err(Error::invalid(format!(
                    "{name} is a{} {} template",
                    if t.channel == Channel::Email { "n" } else { "" },
                    match t.channel {
                        Channel::Whatsapp => "WhatsApp",
                        Channel::Sms => "SMS",
                        c => templates::channel_str(c),
                    }
                )));
            }
            let r =
                templates::render(&t.content, &t.variables, input.lang.as_deref(), &input.vars)?;
            Ok((Some((t.name, Some(t.version))), r))
        }
        None => {
            let subject = input.subject.clone().filter(|x| !x.trim().is_empty());
            let text = input.text.clone().filter(|x| !x.trim().is_empty());
            let Some(text) = text else {
                return Err(Error::invalid(if need_subject {
                    "send a template, or a subject and text"
                } else {
                    "send a template, or text"
                }));
            };
            if need_subject && subject.is_none() {
                return Err(Error::invalid("send a template, or a subject and text"));
            }
            Ok((
                None,
                templates::Rendered {
                    lang: input.lang.clone().unwrap_or_else(|| "en".into()),
                    subject,
                    text,
                    html: input.html.clone().filter(|_| channel == Channel::Email),
                },
            ))
        }
    }
}

/// One outgoing message, as queued.
struct Queued<'a> {
    project_id: Uuid,
    channel: Channel,
    status: MessageStatus,
    to: &'a str,
    from: &'a str,
    from_name: &'a str,
    /// The template's name, and its Floor version (none for a WhatsApp template Floor keeps no
    /// copy of).
    template: Option<(String, Option<i32>)>,
    rendered: &'a templates::Rendered,
    data: Option<&'a Value>,
    idempotency_key: Option<&'a str>,
    actor: &'a str,
    error: Option<String>,
    events: Value,
    builtin: bool,
}

/// Put it in the log (and the queue, unless it already failed). None: the same idempotency key
/// raced in from another request, whose message this returns.
async fn insert(s: &NotifyState, q: Queued<'_>) -> Result<(Message, bool)> {
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, status, to_addr, from_addr, from_name, template,
             template_version, lang, subject, body_text, body_html, data, idempotency_key,
             sent_by, next_attempt_at, error, events, builtin)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                 CASE WHEN $4 = 'queued' THEN now() END, $17, $18, $19)
         ON CONFLICT (project_id, idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING",
    )
    .bind(id)
    .bind(q.project_id)
    .bind(templates::channel_str(q.channel))
    .bind(status_str(q.status))
    .bind(q.to)
    .bind(q.from)
    .bind(q.from_name)
    .bind(q.template.as_ref().map(|t| t.0.clone()))
    .bind(q.template.as_ref().and_then(|t| t.1))
    .bind(&q.rendered.lang)
    .bind(&q.rendered.subject)
    .bind(&q.rendered.text)
    .bind(&q.rendered.html)
    .bind(q.data.map(Json))
    .bind(q.idempotency_key)
    .bind(q.actor)
    .bind(&q.error)
    .bind(Json(&q.events))
    .bind(q.builtin)
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        let first = earlier(s, q.project_id, q.idempotency_key.unwrap_or_default())
            .await?
            .ok_or_else(|| Error::conflict("that idempotency key is being used right now"))?;
        return Ok((row(s, first).await?.message(), false));
    }
    let message = row(s, id).await?.message();
    match q.status {
        MessageStatus::Failed => announce(s, &message),
        _ => wake(s, q.channel),
    }
    Ok((message, true))
}

/// Wake the sender of `channel`.
fn wake(s: &NotifyState, channel: Channel) {
    match channel {
        Channel::Push => s.push_wake.notify_one(),
        Channel::Email | Channel::Sms | Channel::Whatsapp => s.wake.notify_one(),
    }
}

fn queued_event(key: Option<&String>) -> Value {
    event(
        MessageStatus::Queued,
        key.map(|k| format!("idempotency key {k}")),
    )
}

/// The sender an email goes out as through a provider: the address asked for when it's on the
/// provider's domain, else the provider's own.
fn provider_sender(p: &Provider, asked: Option<&str>) -> Result<(String, String)> {
    let own = p.s("from_email");
    let name = p.s("from_name");
    let Some(asked) = asked else {
        return Ok((own, name));
    };
    let (address, asked_name) = email::parse_address(asked)?;
    let domain = |a: &str| {
        a.rsplit('@')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    if domain(&address) != domain(&own) {
        return Err(Error::invalid(format!(
            "{address} isn't on {}'s domain ({}); send from an address there",
            p.name,
            domain(&own)
        )));
    }
    Ok((
        address,
        if asked_name.is_empty() {
            name
        } else {
            asked_name
        },
    ))
}

async fn send_email(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let (to, _) = email::parse_address(&input.to)?;
    let (template, rendered) = content(s, slug, &input, Channel::Email, true).await?;
    if rendered
        .subject
        .as_deref()
        .is_none_or(|x| x.trim().is_empty())
    {
        return Err(Error::invalid("the email has no subject"));
    }
    if rendered.text.len() > 256 * 1024
        || rendered
            .html
            .as_ref()
            .is_some_and(|h| h.len() > 1024 * 1024)
    {
        return Err(Error::invalid(
            "the email is too large (256 KB of text, 1 MB of HTML)",
        ));
    }
    // The project's own provider, or Floor's built-in email while it has none.
    let routes = providers::route(s, project_id, Channel::Email).await?;
    let builtin = routes.is_empty();
    let (from, from_name) = match routes.first() {
        Some(p) => provider_sender(p, input.from.as_deref())?,
        None => {
            providers::builtin_allowance(s, project_id).await?;
            email::pick_sender(s, Some(project_id), input.from.as_deref()).await?
        }
    };

    let blocked = email::suppressed(s, &to).await?;
    let mut events = queued_event(input.idempotency_key.as_ref());
    let (status, error) = match &blocked {
        Some(reason) => {
            let why = format!("{to} is on the suppression list ({reason})");
            if let (Value::Array(a), Value::Array(b)) = (
                &mut events,
                event(MessageStatus::Failed, Some(format!("not sent: {why}"))),
            ) {
                a.extend(b);
            }
            (MessageStatus::Failed, Some(why))
        }
        None => (MessageStatus::Queued, None),
    };
    insert(
        s,
        Queued {
            project_id,
            channel: Channel::Email,
            status,
            to: &to,
            from: &from,
            from_name: &from_name,
            template,
            rendered: &rendered,
            data: None,
            idempotency_key: input.idempotency_key.as_deref(),
            actor,
            error,
            events,
            builtin,
        },
    )
    .await
}

/// SMS is at most 10 parts of 160 characters (or 70 outside GSM's alphabet).
const SMS_MAX_CHARS: usize = 1600;

async fn send_sms(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let to = drivers::phone(&input.to)?;
    if providers::route(s, project_id, Channel::Sms)
        .await?
        .is_empty()
    {
        return Err(Error::invalid(format!(
            "{slug} has no SMS provider: add Twilio, Vonage or your own endpoint under \
             Messages → Providers"
        )));
    }
    let (template, rendered) = content(s, slug, &input, Channel::Sms, false).await?;
    if rendered.text.chars().count() > SMS_MAX_CHARS {
        return Err(Error::invalid(format!(
            "an SMS is at most {SMS_MAX_CHARS} characters"
        )));
    }
    insert(
        s,
        Queued {
            project_id,
            channel: Channel::Sms,
            status: MessageStatus::Queued,
            to: &to,
            from: "",
            from_name: "",
            template,
            rendered: &rendered,
            data: None,
            idempotency_key: input.idempotency_key.as_deref(),
            actor,
            error: None,
            events: queued_event(input.idempotency_key.as_ref()),
            builtin: false,
        },
    )
    .await
}

/// A WhatsApp message is at most this long.
const WHATSAPP_MAX_CHARS: usize = 4096;

/// Queue a WhatsApp message: text (which WhatsApp delivers only within 24 hours of the person's
/// last message to the number), or an approved WhatsApp template by name with its variables
/// (which reaches people any time). It goes out through the main number, else the backup.
async fn send_whatsapp(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let to = format!("+{}", whatsapp::normalize_phone(&input.to)?);
    if providers::route(s, project_id, Channel::Whatsapp)
        .await?
        .is_empty()
    {
        return Err(Error::invalid(format!(
            "{slug} has no WhatsApp number: add one under Messages → Providers"
        )));
    }
    let (template, rendered, data) = match &input.template {
        Some(name) => {
            let name = name.trim();
            if name.is_empty()
                || name.len() > 512
                || !name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(Error::invalid(
                    "a WhatsApp template's name is as approved in WhatsApp Manager: lower-case \
                     letters, digits and _",
                ));
            }
            let lang = input.lang.clone().unwrap_or_else(|| "en".into());
            whatsapp::check_lang(&lang)?;
            let params = whatsapp::template_params(&input.vars)?;
            // Floor's own copy of the template, when the project keeps one, gives the log a
            // readable body; WhatsApp sends its approved version either way.
            let (kept, preview) = match templates::get(s, slug, name).await {
                Ok(t) if t.channel != Channel::Whatsapp => {
                    return Err(Error::invalid(format!(
                        "{name} is a{} {} template",
                        if t.channel == Channel::Email { "n" } else { "" },
                        match t.channel {
                            Channel::Sms => "SMS",
                            c => templates::channel_str(c),
                        }
                    )));
                }
                Ok(t) => {
                    let short = lang.split('_').next().unwrap_or("en");
                    let text =
                        templates::render(&t.content, &t.variables, Some(short), &input.vars)
                            .or_else(|_| {
                                templates::render(&t.content, &t.variables, None, &input.vars)
                            })
                            .ok()
                            .map(|r| r.text);
                    (Some((t.name, Some(t.version))), text)
                }
                Err(Error::NotFound(_)) => (Some((name.to_owned(), None)), None),
                Err(e) => return Err(e),
            };
            let text = preview.unwrap_or_else(|| whatsapp::template_preview(name, &lang, &params));
            let data = json!({ "whatsapp": { "name": name, "lang": lang, "params": params } });
            (
                kept,
                templates::Rendered {
                    lang,
                    subject: None,
                    text,
                    html: None,
                },
                Some(data),
            )
        }
        None => {
            let (_, rendered) = content(s, slug, &input, Channel::Whatsapp, false).await?;
            (None, rendered, None)
        }
    };
    if rendered.text.chars().count() > WHATSAPP_MAX_CHARS {
        return Err(Error::invalid(
            "a WhatsApp message is at most 4,096 characters",
        ));
    }
    insert(
        s,
        Queued {
            project_id,
            channel: Channel::Whatsapp,
            status: MessageStatus::Queued,
            to: &to,
            from: "",
            from_name: "",
            template,
            rendered: &rendered,
            data: data.as_ref(),
            idempotency_key: input.idempotency_key.as_deref(),
            actor,
            error: None,
            events: queued_event(input.idempotency_key.as_ref()),
            builtin: false,
        },
    )
    .await
}

/// Send a test through one provider now, whatever its role, and log it.
pub(crate) async fn send_test(
    s: &NotifyState,
    slug: &str,
    p: &Provider,
    to: &str,
    actor: &str,
) -> Result<Message> {
    let channel = p.kind.channel();
    let product: Option<String> =
        sqlx::query_scalar("SELECT name FROM core.projects WHERE id = $1")
            .bind(p.project_id)
            .fetch_optional(&s.db)
            .await?;
    let product = product.unwrap_or_else(|| slug.to_owned());
    let text = match channel {
        Channel::Email => format!(
            "This is a test from Floor. {product} can send email through {}.",
            p.name
        ),
        Channel::Sms => format!("Floor test: {product} can send SMS through {}.", p.name),
        Channel::Push => format!("{product} can send push notifications through {}.", p.name),
        Channel::Whatsapp => format!(
            "Floor test: {product} can send WhatsApp through {}.",
            p.name
        ),
    };
    let rendered = templates::Rendered {
        lang: "en".into(),
        subject: matches!(channel, Channel::Email | Channel::Push).then(|| match channel {
            Channel::Email => format!("Test email from {product}"),
            _ => "Floor test".into(),
        }),
        text,
        html: None,
    };
    let (to, from, from_name) = match channel {
        Channel::Email => {
            let (to, _) = email::parse_address(to)?;
            let (from, name) = provider_sender(p, None)?;
            (to, from, name)
        }
        Channel::Sms => (drivers::phone(to)?, String::new(), String::new()),
        Channel::Whatsapp => (
            format!("+{}", whatsapp::normalize_phone(to)?),
            String::new(),
            String::new(),
        ),
        Channel::Push => {
            push::check_recipient(s, p.project_id, to.trim()).await?;
            (to.trim().to_owned(), String::new(), String::new())
        }
    };
    let actor = format!("{actor} (test of {})", p.name);
    let (m, _) = insert(
        s,
        Queued {
            project_id: p.project_id,
            channel,
            // Sent now, below, rather than by the worker.
            status: MessageStatus::Sending,
            to: &to,
            from: &from,
            from_name: &from_name,
            template: None,
            rendered: &rendered,
            data: None,
            idempotency_key: None,
            actor: &actor,
            error: None,
            events: event(MessageStatus::Queued, Some(format!("a test of {}", p.name))),
            builtin: false,
        },
    )
    .await?;
    if channel == Channel::Push {
        push::send_now(s, m.id, Some(p)).await?;
    } else {
        let r = row(s, m.id).await?;
        deliver(s, &r, std::slice::from_ref(p), false).await?;
    }
    Ok(row(s, m.id).await?.message())
}

/// Whether Floor itself can send email: SMTP is set, and Floor has a sender of its own (one
/// that belongs to no project).
pub async fn platform_email_ready(s: &NotifyState) -> Result<()> {
    if s.mailer.is_none() {
        return Err(Error::invalid(
            "email is off on this Floor (notify.smtp_url isn't set)",
        ));
    }
    let sender: Option<String> = sqlx::query_scalar(
        "SELECT address FROM notify.email_senders WHERE project_id IS NULL LIMIT 1",
    )
    .fetch_optional(&s.db)
    .await?;
    sender.map(|_| ()).ok_or_else(|| {
        Error::invalid(
            "Floor has no email sender of its own yet: add one for all projects under \
             Messaging → Email senders",
        )
    })
}

/// Send an email from Floor itself to someone who isn't a project's user (an operator's
/// sign-in link), now rather than from the queue: the sender learns at once whether it went.
/// Messaging keeps `kept_text` as its body, so a secret in `text` (the link) isn't stored.
pub async fn send_platform_email(
    s: &NotifyState,
    to: &str,
    subject: &str,
    text: &str,
    kept_text: &str,
    actor: &str,
) -> Result<()> {
    let Some(mailer) = &s.mailer else {
        return Err(Error::invalid(
            "email is off on this Floor (notify.smtp_url isn't set)",
        ));
    };
    let (to, _) = email::parse_address(to)?;
    let (from, from_name) = email::pick_sender(s, None, None).await?;
    if let Some(reason) = email::suppressed(s, &to).await? {
        return Err(Error::invalid(format!(
            "{to} is on the suppression list ({reason}), so email to it isn't sent"
        )));
    }
    let signer = email::signer(s, &from).await?;
    if !signer.can_send {
        return Err(Error::invalid(format!(
            "Floor's email is paused until SPF and DKIM pass for {}",
            signer.domain
        )));
    }
    let id = Uuid::now_v7();
    let message = email::compose(
        &Outgoing {
            id,
            from: &from,
            from_name: &from_name,
            to: &to,
            subject,
            text,
            html: None,
        },
        &signer,
    )?;
    let sent = mailer.send(message).await;
    let (status, note, err) = match &sent {
        Ok(r) => (
            MessageStatus::Sent,
            format!(
                "accepted by the relay: {} {}",
                r.code(),
                r.message().collect::<Vec<_>>().join(" ")
            ),
            None,
        ),
        Err(e) => (MessageStatus::Failed, describe(e), Some(describe(e))),
    };
    let mut events = event(MessageStatus::Queued, None);
    if let (Value::Array(a), Value::Array(b)) = (&mut events, event(status, Some(note))) {
        a.extend(b);
    }
    sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, status, to_addr, from_addr, from_name, lang, subject,
             body_text, sent_by, attempts, error, events)
         VALUES ($1, NULL, 'email', $2, $3, $4, $5, 'en', $6, $7, $8, 1, $9, $10)",
    )
    .bind(id)
    .bind(status_str(status))
    .bind(&to)
    .bind(&from)
    .bind(&from_name)
    .bind(subject)
    .bind(kept_text)
    .bind(actor)
    .bind(&err)
    .bind(Json(&events))
    .execute(&s.db)
    .await?;
    match sent {
        Ok(_) => Ok(()),
        Err(e) => Err(Error::Upstream(format!(
            "the email didn't go out: {}",
            describe(&e)
        ))),
    }
}

/// Queue a push notification for a person's devices (`user:<id>`) or one token.
async fn send_push(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let to = input.to.trim().to_owned();
    push::check_recipient(s, project_id, &to).await?;
    let (template, rendered) = content(s, slug, &input, Channel::Push, false).await?;
    let size = rendered.text.len()
        + rendered.subject.as_ref().map_or(0, String::len)
        + input.data.as_ref().map_or(0, |d| d.to_string().len());
    if size > 3800 {
        return Err(Error::invalid(
            "a push notification is at most about 4 KB, title, text and data together",
        ));
    }
    if input.data.as_ref().is_some_and(|d| !d.is_object()) {
        return Err(Error::invalid("data must be a JSON object"));
    }
    insert(
        s,
        Queued {
            project_id,
            channel: Channel::Push,
            status: MessageStatus::Queued,
            to: &to,
            from: "",
            from_name: "",
            template,
            rendered: &rendered,
            data: input.data.as_ref(),
            idempotency_key: input.idempotency_key.as_deref(),
            actor,
            error: None,
            events: queued_event(input.idempotency_key.as_ref()),
            builtin: false,
        },
    )
    .await
}

/// Tell the project's backend (`message.status`).
fn announce(s: &NotifyState, m: &Message) {
    let (Some(w), Some(project)) = (&s.webhooks, &m.project) else {
        return;
    };
    let (w, project) = (w.clone(), project.clone());
    let data = json!({
        "id": m.id, "channel": m.channel, "to": m.to, "status": m.status, "error": m.error,
        "template": m.template, "idempotency_key": m.idempotency_key,
    });
    tokio::spawn(async move {
        w.emit(&project, "message.status", data).await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn record(
    s: &NotifyState,
    id: Uuid,
    st: MessageStatus,
    note: Option<String>,
    next: Option<OffsetDateTime>,
    error: Option<String>,
    provider_ref: Option<String>,
    attempted: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE notify.messages SET status = $2, next_attempt_at = $3, error = $4,
                provider_ref = coalesce($5, provider_ref),
                attempts = attempts + CASE WHEN $6 THEN 1 ELSE 0 END,
                events = events || $7, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(status_str(st))
    .bind(next)
    .bind(error.map(|e| e.chars().take(500).collect::<String>()))
    .bind(provider_ref.map(|p| p.chars().take(300).collect::<String>()))
    .bind(attempted)
    .bind(Json(event(st, note)))
    .execute(&s.db)
    .await?;
    Ok(())
}

fn describe(e: &lettre::transport::smtp::Error) -> String {
    let mut why = e.to_string();
    let mut src = e.source();
    while let Some(inner) = src {
        why.push_str(": ");
        why.push_str(&inner.to_string());
        src = inner.source();
    }
    why
}

async fn attempt(s: &NotifyState, r: Row) -> Result<()> {
    let channel = templates::channel(&r.channel);
    let Some(project_id) = r.project_id.filter(|_| !r.builtin) else {
        return attempt_builtin(s, r).await;
    };
    let routes = providers::route(s, project_id, channel).await?;
    if routes.is_empty() {
        let why = format!(
            "the project has no {} provider any more",
            templates::channel_str(channel)
        );
        record(
            s,
            r.id,
            MessageStatus::Failed,
            Some(why.clone()),
            None,
            Some(why),
            None,
            false,
        )
        .await?;
        return finish(s, r.id).await;
    }
    deliver(s, &r, &routes, true).await
}

/// The address an email goes out as through `p`: the message's when it's on the provider's
/// domain (it was queued while that provider was the main one), else the provider's own.
fn sender_for(p: &Provider, from: &str, from_name: &str) -> (String, String) {
    let domain = |a: &str| {
        a.rsplit('@')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let own = p.s("from_email");
    if !from.is_empty() && domain(from) == domain(&own) {
        (from.to_owned(), from_name.to_owned())
    } else {
        (own, p.s("from_name"))
    }
}

/// Through each provider in turn until one takes it. A provider that can't be reached hands
/// over to the next; one that refuses the message itself fails it. When the last can't be
/// reached, `retry` puts the message back in the queue (the worker), else it fails now (a test).
async fn deliver(s: &NotifyState, r: &Row, routes: &[Provider], retry: bool) -> Result<()> {
    let channel = templates::channel(&r.channel);
    let mut tried: Vec<String> = Vec::new();
    for (i, p) in routes.iter().enumerate() {
        let sent = match channel {
            Channel::Email => {
                let (from, from_name) = sender_for(p, &r.from_addr, &r.from_name);
                drivers::send_email(
                    s,
                    p,
                    &drivers::Email {
                        id: r.id,
                        from: &from,
                        from_name: &from_name,
                        to: &r.to_addr,
                        subject: r.subject.as_deref().unwrap_or_default(),
                        text: &r.body_text,
                        html: r.body_html.as_deref(),
                    },
                )
                .await
            }
            Channel::Sms => {
                drivers::send_sms(
                    s,
                    p,
                    &drivers::Sms {
                        id: r.id,
                        project: r.project.as_deref().unwrap_or_default(),
                        to: &r.to_addr,
                        text: &r.body_text,
                    },
                )
                .await
            }
            Channel::Whatsapp => {
                let template = r
                    .data
                    .as_ref()
                    .map(|d| &d.0["whatsapp"])
                    .filter(|t| t.is_object());
                whatsapp::send(s, p, &r.to_addr, &r.body_text, template).await
            }
            Channel::Push => {
                return Err(Error::Internal(anyhow::anyhow!("push has its own sender")));
            }
        };
        match sent {
            Ok(a) => {
                let note = if tried.is_empty() {
                    a.note
                } else {
                    format!("{} (after {})", a.note, tried.join("; "))
                };
                return sent_through(s, r.id, p.id, note, a.reference).await;
            }
            Err(Failure::Transient(why)) => {
                tried.push(format!("{}: {why}", p.name));
                if i + 1 < routes.len() {
                    continue;
                }
                let why = tried.join("; ");
                if retry {
                    return later(s, r, &why).await;
                }
                record(
                    s,
                    r.id,
                    MessageStatus::Failed,
                    Some(why.clone()),
                    None,
                    Some(why),
                    None,
                    true,
                )
                .await?;
            }
            Err(Failure::Bounce(why)) => {
                if channel == Channel::Email {
                    email::suppress(s, &r.to_addr, "bounce", &why, &p.name).await?;
                }
                record(
                    s,
                    r.id,
                    MessageStatus::Failed,
                    Some(why.clone()),
                    None,
                    Some(why),
                    None,
                    true,
                )
                .await?;
            }
            Err(Failure::Permanent(why) | Failure::Gone(why)) => {
                let why = format!("{}: {why}", p.name);
                record(
                    s,
                    r.id,
                    MessageStatus::Failed,
                    Some(why.clone()),
                    None,
                    Some(why),
                    None,
                    true,
                )
                .await?;
            }
        }
        return finish(s, r.id).await;
    }
    Ok(())
}

/// Sent: never let a failed write put it back in the queue (it would go out twice). Ride out a
/// database blip instead.
async fn sent_through(
    s: &NotifyState,
    id: Uuid,
    provider: Uuid,
    note: String,
    reference: Option<String>,
) -> Result<()> {
    let mut tries = 0;
    loop {
        let done = sqlx::query(
            "UPDATE notify.messages SET status = 'sent', next_attempt_at = NULL, error = NULL,
                    provider_id = $2, provider_ref = coalesce($3, provider_ref), sent_at = now(),
                    attempts = attempts + 1, events = events || $4, updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .bind(provider)
        .bind(
            reference
                .as_ref()
                .map(|p| p.chars().take(300).collect::<String>()),
        )
        .bind(Json(event(MessageStatus::Sent, Some(note.clone()))))
        .execute(&s.db)
        .await;
        match done {
            Ok(_) => return finish(s, id).await,
            Err(e) if tries < 5 => {
                tries += 1;
                tracing::warn!(message = %id, error = %e, "recording a sent message failed; retrying");
                tokio::time::sleep(Duration::from_secs(2u64 << tries)).await;
            }
            Err(e) => {
                tracing::error!(message = %id, error = %e, "a sent message could not be recorded as sent");
                return Ok(());
            }
        }
    }
}

/// Back in the queue after a wait, or failed once it has had its attempts.
async fn later(s: &NotifyState, r: &Row, why: &str) -> Result<()> {
    let attempt_no = r.attempts + 1;
    if attempt_no >= MAX_ATTEMPTS {
        record(
            s,
            r.id,
            MessageStatus::Failed,
            Some(format!("gave up after {attempt_no} attempts: {why}")),
            None,
            Some(why.to_owned()),
            None,
            true,
        )
        .await?;
        return finish(s, r.id).await;
    }
    let wait = BACKOFF[usize::try_from(attempt_no - 1)
        .unwrap_or(0)
        .min(BACKOFF.len() - 1)];
    sqlx::query(
        "UPDATE notify.messages SET status = 'queued', attempts = attempts + 1,
                next_attempt_at = now() + make_interval(secs => $2), error = $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(r.id)
    .bind(wait as f64)
    .bind(why.chars().take(500).collect::<String>())
    .execute(&s.db)
    .await?;
    Ok(())
}

/// A project's email through Floor's relay, or Floor's own.
async fn attempt_builtin(s: &NotifyState, r: Row) -> Result<()> {
    let Some(mailer) = &s.mailer else {
        return Ok(());
    };
    let signer = email::signer(s, &r.from_addr).await?;
    if !signer.can_send {
        let why = format!("paused until SPF and DKIM pass for {}", signer.domain);
        // Note the pause once, not on every look.
        let note = (r.error.as_deref() != Some(why.as_str())).then(|| why.clone());
        sqlx::query(
            "UPDATE notify.messages SET status = 'queued', error = $2,
                    next_attempt_at = now() + make_interval(secs => $3),
                    events = CASE WHEN $4::text IS NULL THEN events ELSE events || $5 END,
                    updated_at = now()
             WHERE id = $1",
        )
        .bind(r.id)
        .bind(&why)
        .bind(PAUSED_RECHECK as f64)
        .bind(&note)
        .bind(Json(event(MessageStatus::Queued, note.clone())))
        .execute(&s.db)
        .await?;
        return Ok(());
    }
    let outgoing = Outgoing {
        id: r.id,
        from: &r.from_addr,
        from_name: &r.from_name,
        to: &r.to_addr,
        subject: r.subject.as_deref().unwrap_or_default(),
        text: &r.body_text,
        html: r.body_html.as_deref(),
    };
    let message = match email::compose(&outgoing, &signer) {
        Ok(m) => m,
        Err(e) => {
            record(
                s,
                r.id,
                MessageStatus::Failed,
                Some(e.to_string()),
                None,
                Some(e.to_string()),
                None,
                true,
            )
            .await?;
            return finish(s, r.id).await;
        }
    };
    let attempt_no = r.attempts + 1;
    match mailer.send(message).await {
        Ok(resp) => {
            let answer = format!(
                "{} {}",
                resp.code(),
                resp.message().collect::<Vec<_>>().join(" ")
            );
            // It is sent: never let a failed write put it back in the queue (it would go out
            // twice). Ride out a database blip instead.
            let mut tries = 0;
            loop {
                let done = record(
                    s,
                    r.id,
                    MessageStatus::Sent,
                    Some(format!("accepted by the relay: {answer}")),
                    None,
                    None,
                    Some(answer.clone()),
                    true,
                )
                .await;
                match done {
                    Ok(()) => break,
                    Err(e) if tries < 5 => {
                        tries += 1;
                        tracing::warn!(message = %r.id, error = %e, "recording a sent email failed; retrying");
                        tokio::time::sleep(Duration::from_secs(2u64 << tries)).await;
                    }
                    Err(e) => {
                        tracing::error!(message = %r.id, error = %e, "a sent email could not be recorded as sent");
                        return Ok(());
                    }
                }
            }
        }
        Err(e) if e.is_permanent() => {
            let why = describe(&e);
            // The recipient doesn't exist or refuses mail: don't try that address again.
            let code = e.status().map(|c| c.to_string()).unwrap_or_default();
            if ["550", "551", "553"].contains(&code.as_str()) {
                email::suppress(s, &r.to_addr, "bounce", &why, "relay").await?;
            }
            record(
                s,
                r.id,
                MessageStatus::Failed,
                Some(why.clone()),
                None,
                Some(why),
                None,
                true,
            )
            .await?;
        }
        Err(e) => {
            let why = describe(&e);
            if attempt_no >= MAX_ATTEMPTS {
                record(
                    s,
                    r.id,
                    MessageStatus::Failed,
                    Some(format!("gave up after {attempt_no} attempts: {why}")),
                    None,
                    Some(why),
                    None,
                    true,
                )
                .await?;
            } else {
                let wait = BACKOFF[usize::try_from(attempt_no - 1)
                    .unwrap_or(0)
                    .min(BACKOFF.len() - 1)];
                let next = OffsetDateTime::now_utc() + Duration::from_secs(wait);
                sqlx::query(
                    "UPDATE notify.messages SET status = 'queued', attempts = attempts + 1,
                            next_attempt_at = $2, error = $3, updated_at = now()
                     WHERE id = $1",
                )
                .bind(r.id)
                .bind(next)
                .bind(why.chars().take(500).collect::<String>())
                .execute(&s.db)
                .await?;
                return Ok(());
            }
        }
    }
    finish(s, r.id).await
}

pub(crate) async fn finish(s: &NotifyState, id: Uuid) -> Result<()> {
    announce(s, &row(s, id).await?.message());
    Ok(())
}

/// Hand due email, SMS and WhatsApp to their providers (or the relay); returns how many were
/// tried.
/// Built-in email waits while Floor has no relay.
pub async fn run_due(s: &NotifyState) -> Result<usize> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE notify.messages SET status = 'sending', updated_at = now()
         WHERE id IN (SELECT id FROM notify.messages
                      WHERE status = 'queued' AND channel IN ('email', 'sms', 'whatsapp')
                        AND next_attempt_at <= now() AND (NOT builtin OR $2)
                      ORDER BY next_attempt_at LIMIT $1 FOR UPDATE SKIP LOCKED)
         RETURNING id",
    )
    .bind(BATCH)
    .bind(s.mailer.is_some())
    .fetch_all(&s.db)
    .await?;
    let n = ids.len();
    let mut set = tokio::task::JoinSet::new();
    for id in ids {
        let s = s.clone();
        set.spawn(async move {
            let r = match row(&s, id).await {
                Ok(r) => r,
                Err(e) => {
                    return tracing::warn!(message = %id, error = %e, "loading a message failed");
                }
            };
            if let Err(e) = attempt(&s, r).await {
                tracing::warn!(message = %id, error = %e, "sending a message failed");
                // Back in the queue for a later look.
                let _ = sqlx::query(
                    "UPDATE notify.messages SET status = 'queued',
                            next_attempt_at = now() + interval '1 minute'
                     WHERE id = $1 AND status = 'sending'",
                )
                .bind(id)
                .execute(&s.db)
                .await;
            }
        });
    }
    while set.join_next().await.is_some() {}
    Ok(n)
}

/// How long a message may wait to be sent (no provider to send it through, its domain not
/// passing SPF and DKIM): after that it would only arrive when it no longer means anything.
pub const GIVE_UP_AFTER_HOURS: i32 = 48;

async fn recover(s: &NotifyState) -> Result<()> {
    sqlx::query(
        "UPDATE notify.messages SET status = 'queued', next_attempt_at = now()
         WHERE status = 'sending' AND updated_at < now() - interval '5 minutes'",
    )
    .execute(&s.db)
    .await?;
    let gave_up: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE notify.messages SET status = 'failed', next_attempt_at = NULL, updated_at = now(),
                error = 'gave up after ' || $1 || ' hours waiting to send'
                        || coalesce(': ' || error, ''),
                events = events || jsonb_build_array(jsonb_build_object(
                    'status', 'failed', 'at', now(),
                    'note', 'gave up after ' || $1 || ' hours waiting to send'))
         WHERE status = 'queued' AND direction = 'out'
           AND created_at < now() - make_interval(hours => $1)
         RETURNING id",
    )
    .bind(GIVE_UP_AFTER_HOURS)
    .fetch_all(&s.db)
    .await?;
    for id in gave_up {
        if let Ok(r) = row(s, id).await {
            announce(s, &r.message());
        }
    }
    Ok(())
}

pub(crate) fn spawn(s: NotifyState) {
    let worker = s.clone();
    tokio::spawn(async move {
        let _ = recover(&worker).await;
        loop {
            match run_due(&worker).await {
                Ok(n) if n as i64 >= BATCH => continue,
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "sending messages failed"),
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), worker.wake.notified()).await;
        }
    });
    // Stuck messages go back in the queue (and old ones give up) every minute.
    let recovering = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(e) = recover(&recovering).await {
                tracing::warn!(error = %e, "recovering stuck messages failed");
            }
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "notify.retention", "hourly", async {
                let done = sqlx::query(
                    "DELETE FROM notify.messages WHERE created_at < now() - make_interval(days => $1)
                       AND status NOT IN ('queued', 'sending')",
                )
                .bind(KEEP_DAYS)
                .execute(&s.db)
                .await?;
                let n = done.rows_affected();
                // Files that came in with messages go at their own time (`media_keep_days`).
                let files = crate::media::sweep(&s).await?;
                Ok((n > 0 || files > 0)
                    .then(|| format!("{n} old messages and {files} old files removed")))
            })
            .await;
        }
    });
}

// --- the log ---------------------------------------------------------------------------------

/// Newest first. `status` filters; `queued` includes messages being handed over.
/// Which messages the log shows.
#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub status: Option<&'a str>,
    pub channel: Option<&'a str>,
    /// Looked for in the addresses, the template and the subject.
    pub q: Option<&'a str>,
    /// The last message of the page before.
    pub before: Option<Uuid>,
    pub limit: Option<i64>,
}

/// The log, newest first. `queued` counts the ones being sent, and `delivered` the ones read.
pub async fn list(s: &NotifyState, slug: Option<&str>, filter: Filter<'_>) -> Result<Vec<Message>> {
    let status_filter = filter.status;
    if let Some(st) = status_filter
        && !["queued", "sent", "delivered", "read", "failed", "received"].contains(&st)
    {
        return Err(Error::invalid(
            "status must be queued, sent, delivered, read, failed or received",
        ));
    }
    if let Some(c) = filter.channel
        && !["email", "sms", "whatsapp", "push"].contains(&c)
    {
        return Err(Error::invalid(
            "channel must be email, sms, whatsapp or push",
        ));
    }
    let like = filter.q.map(str::trim).filter(|q| !q.is_empty()).map(|q| {
        format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        )
    });
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1)
           AND ($2::text IS NULL OR m.status = $2 OR ($2 = 'queued' AND m.status = 'sending')
                OR ($2 = 'delivered' AND m.status = 'read'))
           AND ($3::text IS NULL OR m.channel = $3)
           AND ($4::text IS NULL OR m.to_addr ILIKE $4 OR m.from_addr ILIKE $4
                OR m.template ILIKE $4 OR m.subject ILIKE $4)
           AND ($5::uuid IS NULL OR (m.created_at, m.id) <
                (SELECT b.created_at, b.id FROM notify.messages b WHERE b.id = $5))
         ORDER BY m.created_at DESC, m.id DESC LIMIT $6"
    )))
    .bind(slug)
    .bind(status_filter)
    .bind(filter.channel)
    .bind(like)
    .bind(filter.before)
    .bind(filter.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.iter().map(Row::message).collect())
}

pub async fn detail(s: &NotifyState, slug: Option<&str>, id: Uuid) -> Result<MessageDetail> {
    let r = row(s, id).await?;
    if slug.is_some() && r.project.as_deref() != slug {
        return Err(Error::not_found("no such message"));
    }
    let devices = if r.channel == "push" {
        push::deliveries(s, id).await?
    } else {
        Vec::new()
    };
    Ok(MessageDetail {
        message: r.message(),
        text: r.body_text,
        html: r.body_html,
        provider_ref: r.provider_ref.clone(),
        data: r.data.clone().map(|d| d.0),
        devices,
    })
}

/// Send a failed message again with a fresh set of attempts.
pub async fn retry(s: &NotifyState, slug: Option<&str>, id: Uuid, actor: &str) -> Result<Message> {
    let r = row(s, id).await?;
    if slug.is_some() && r.project.as_deref() != slug {
        return Err(Error::not_found("no such message"));
    }
    if status(&r.status) != MessageStatus::Failed {
        return Err(Error::conflict("only failed messages can be retried"));
    }
    if r.channel == "email"
        && let Some(reason) = email::suppressed(s, &r.to_addr).await?
    {
        return Err(Error::conflict(format!(
            "{} is on the suppression list ({reason}); remove it there first",
            r.to_addr
        )));
    }
    sqlx::query(
        "UPDATE notify.messages SET status = 'queued', attempts = 0, next_attempt_at = now(),
                error = NULL, events = events || $2, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(Json(event(
        MessageStatus::Queued,
        Some(format!("retried by {actor}")),
    )))
    .execute(&s.db)
    .await?;
    wake(s, templates::channel(&r.channel));
    Ok(row(s, id).await?.message())
}

pub async fn stats(s: &NotifyState, slug: Option<&str>) -> Result<MessageStats> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT m.status, count(*),
                count(*) FILTER (WHERE m.direction = 'out' AND m.created_at > now() - interval '24 hours')
         FROM notify.messages m LEFT JOIN core.projects p ON p.id = m.project_id
         WHERE ($1::text IS NULL OR p.slug = $1) AND m.created_at > now() - interval '30 days'
         GROUP BY m.status",
    )
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    let mut out = MessageStats::default();
    for (st, n, day) in rows {
        out.total += n;
        out.sent_24h += day;
        match status(&st) {
            MessageStatus::Queued | MessageStatus::Sending => out.queued += n,
            MessageStatus::Sent => out.sent += n,
            MessageStatus::Delivered => out.delivered += n,
            MessageStatus::Read => out.read += n,
            MessageStatus::Failed => out.failed += n,
            MessageStatus::Received => out.received += n,
        }
    }
    Ok(out)
}

/// Send a template to `to` with its sample variables.
pub async fn test_template(
    s: &NotifyState,
    slug: &str,
    name: &str,
    to: &str,
    lang: Option<String>,
    actor: &str,
) -> Result<Message> {
    let t = templates::get(s, slug, name).await?;
    let (m, _) = send(
        s,
        slug,
        SendMessage {
            channel: Some(t.channel),
            to: to.to_owned(),
            template: Some(t.name.clone()),
            lang,
            vars: templates::samples(&t.variables),
            ..Default::default()
        },
        &format!("{actor} (test)"),
    )
    .await?;
    Ok(m)
}
