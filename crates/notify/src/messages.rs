//! The message log and the sender: products queue messages, a worker hands them to the relay,
//! retrying transient failures; every change is a `message.status` webhook.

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

use crate::email::{self, Outgoing};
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
    number_id: Option<Uuid>,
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
            number_id: self.number_id,
            created_at: self.created_at,
            updated_at: self.updated_at,
            events: self.events.0.clone(),
        }
    }
}

const SELECT: &str = "SELECT m.id, p.slug AS project, m.channel, m.direction, m.status, m.to_addr,
        m.from_addr, m.from_name, m.template, m.template_version, m.lang, m.subject, m.body_text,
        m.body_html, m.idempotency_key, m.sent_by, m.attempts, m.next_attempt_at, m.error,
        m.provider_ref, m.number_id, m.data, m.events, m.created_at, m.updated_at
     FROM notify.messages m LEFT JOIN core.projects p ON p.id = m.project_id";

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
        let earlier: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM notify.messages WHERE project_id = $1 AND idempotency_key = $2",
        )
        .bind(project_id)
        .bind(key)
        .fetch_optional(&s.db)
        .await?;
        if let Some(id) = earlier {
            return Ok((row(s, id).await?.message(), false));
        }
    }
    if input.channel == Some(Channel::Whatsapp) {
        return send_whatsapp(s, slug, project_id, input, actor).await;
    }
    if input.channel == Some(Channel::Push) {
        return send_push(s, slug, project_id, input, actor).await;
    }
    let (to, _) = email::parse_address(&input.to)?;

    // A template, or a subject and text.
    let (template, rendered) = match &input.template {
        Some(name) => {
            let t = templates::get(s, slug, name).await?;
            if t.channel != Channel::Email {
                return Err(Error::invalid(format!("{name} is a WhatsApp template")));
            }
            let r =
                templates::render(&t.content, &t.variables, input.lang.as_deref(), &input.vars)?;
            (Some((t.name, t.version)), r)
        }
        None => {
            let subject = input.subject.clone().filter(|x| !x.trim().is_empty());
            let text = input.text.clone().filter(|x| !x.trim().is_empty());
            let (Some(subject), Some(text)) = (subject, text) else {
                return Err(Error::invalid("send a template, or a subject and text"));
            };
            let r = templates::Rendered {
                lang: input.lang.clone().unwrap_or_else(|| "en".into()),
                subject: Some(subject),
                text,
                html: input.html.clone(),
            };
            (None, r)
        }
    };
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
    let (from, from_name) = email::pick_sender(s, Some(project_id), input.from.as_deref()).await?;

    let blocked = email::suppressed(s, &to).await?;
    let (st, note, err) = match &blocked {
        Some(reason) => (
            MessageStatus::Failed,
            Some(format!(
                "not sent: {to} is on the suppression list ({reason})"
            )),
            Some(format!("{to} is on the suppression list ({reason})")),
        ),
        None => (MessageStatus::Queued, None, None),
    };
    let mut events = event(
        MessageStatus::Queued,
        input
            .idempotency_key
            .as_ref()
            .map(|k| format!("idempotency key {k}")),
    );
    if blocked.is_some()
        && let (Value::Array(a), Value::Array(b)) =
            (&mut events, event(MessageStatus::Failed, note))
    {
        a.extend(b);
    }
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, status, to_addr, from_addr, from_name, template,
             template_version, lang, subject, body_text, body_html, idempotency_key, sent_by,
             next_attempt_at, error, events)
         VALUES ($1, $2, 'email', $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14,
                 CASE WHEN $3 = 'queued' THEN now() END, $15, $16)
         ON CONFLICT (project_id, idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(status_str(st))
    .bind(&to)
    .bind(&from)
    .bind(&from_name)
    .bind(template.as_ref().map(|t| t.0.clone()))
    .bind(template.as_ref().map(|t| t.1))
    .bind(&rendered.lang)
    .bind(&rendered.subject)
    .bind(&rendered.text)
    .bind(&rendered.html)
    .bind(&input.idempotency_key)
    .bind(actor)
    .bind(&err)
    .bind(Json(&events))
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        // The same key raced in from another request.
        let earlier: Uuid = sqlx::query_scalar(
            "SELECT id FROM notify.messages WHERE project_id = $1 AND idempotency_key = $2",
        )
        .bind(project_id)
        .bind(&input.idempotency_key)
        .fetch_one(&s.db)
        .await?;
        return Ok((row(s, earlier).await?.message(), false));
    }
    let message = row(s, id).await?.message();
    if st == MessageStatus::Failed {
        announce(s, &message);
    } else {
        s.wake.notify_one();
    }
    Ok((message, true))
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

/// Queue a push notification for a person's devices (`user:<id>`) or one Expo token.
async fn send_push(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let to = input.to.trim().to_owned();
    push::check_recipient(s, project_id, &to).await?;
    let (template, rendered) = match &input.template {
        Some(name) => {
            let t = templates::get(s, slug, name).await?;
            if t.channel != Channel::Push {
                return Err(Error::invalid(format!("{name} isn't a push template")));
            }
            let r =
                templates::render(&t.content, &t.variables, input.lang.as_deref(), &input.vars)?;
            (Some((t.name, t.version)), r)
        }
        None => {
            let Some(text) = input.text.clone().filter(|x| !x.trim().is_empty()) else {
                return Err(Error::invalid(
                    "send a template, or text (and a subject for the title)",
                ));
            };
            let lang = input.lang.clone().unwrap_or_else(|| "en".into());
            let subject = input.subject.clone().filter(|x| !x.trim().is_empty());
            (
                None,
                templates::Rendered {
                    lang,
                    subject,
                    text,
                    html: None,
                },
            )
        }
    };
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
    let id = Uuid::now_v7();
    let events = event(
        MessageStatus::Queued,
        input
            .idempotency_key
            .as_ref()
            .map(|k| format!("idempotency key {k}")),
    );
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, status, to_addr, from_addr, template, template_version, lang,
             subject, body_text, data, idempotency_key, sent_by, next_attempt_at, events)
         VALUES ($1, $2, 'push', 'queued', $3, '', $4, $5, $6, $7, $8, $9, $10, $11, now(), $12)
         ON CONFLICT (project_id, idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(&to)
    .bind(template.as_ref().map(|t| t.0.clone()))
    .bind(template.as_ref().map(|t| t.1))
    .bind(&rendered.lang)
    .bind(&rendered.subject)
    .bind(&rendered.text)
    .bind(input.data.as_ref().map(Json))
    .bind(&input.idempotency_key)
    .bind(actor)
    .bind(Json(&events))
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        let earlier: Uuid = sqlx::query_scalar(
            "SELECT id FROM notify.messages WHERE project_id = $1 AND idempotency_key = $2",
        )
        .bind(project_id)
        .bind(&input.idempotency_key)
        .fetch_one(&s.db)
        .await?;
        return Ok((row(s, earlier).await?.message(), false));
    }
    s.push_wake.notify_one();
    Ok((row(s, id).await?.message(), true))
}

/// Queue a WhatsApp message; the sender picks the number when it goes out.
async fn send_whatsapp(
    s: &NotifyState,
    slug: &str,
    project_id: Uuid,
    input: SendMessage,
    actor: &str,
) -> Result<(Message, bool)> {
    let to = format!("+{}", whatsapp::normalize_phone(&input.to)?);
    if !whatsapp::has_numbers(s, project_id).await? {
        return Err(Error::invalid(format!(
            "no WhatsApp number is assigned to {slug}; add one under Messaging → Numbers"
        )));
    }
    let (template, rendered) = match &input.template {
        Some(name) => {
            let t = templates::get(s, slug, name).await?;
            if t.channel != Channel::Whatsapp {
                return Err(Error::invalid(format!("{name} is an email template")));
            }
            let r =
                templates::render(&t.content, &t.variables, input.lang.as_deref(), &input.vars)?;
            (Some((t.name, t.version)), r)
        }
        None => {
            let Some(text) = input.text.clone().filter(|x| !x.trim().is_empty()) else {
                return Err(Error::invalid("send a template, or text"));
            };
            let lang = input.lang.clone().unwrap_or_else(|| "en".into());
            (
                None,
                templates::Rendered {
                    lang,
                    subject: None,
                    text,
                    html: None,
                },
            )
        }
    };
    if rendered.text.chars().count() > 4096 {
        return Err(Error::invalid(
            "a WhatsApp message is at most 4,096 characters",
        ));
    }
    let id = Uuid::now_v7();
    let events = event(
        MessageStatus::Queued,
        input
            .idempotency_key
            .as_ref()
            .map(|k| format!("idempotency key {k}")),
    );
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, status, to_addr, from_addr, template, template_version, lang,
             body_text, idempotency_key, sent_by, next_attempt_at, events)
         VALUES ($1, $2, 'whatsapp', 'queued', $3, '', $4, $5, $6, $7, $8, $9, now(), $10)
         ON CONFLICT (project_id, idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(&to)
    .bind(template.as_ref().map(|t| t.0.clone()))
    .bind(template.as_ref().map(|t| t.1))
    .bind(&rendered.lang)
    .bind(&rendered.text)
    .bind(&input.idempotency_key)
    .bind(actor)
    .bind(Json(&events))
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        let earlier: Uuid = sqlx::query_scalar(
            "SELECT id FROM notify.messages WHERE project_id = $1 AND idempotency_key = $2",
        )
        .bind(project_id)
        .bind(&input.idempotency_key)
        .fetch_one(&s.db)
        .await?;
        return Ok((row(s, earlier).await?.message(), false));
    }
    s.wa_wake.notify_one();
    Ok((row(s, id).await?.message(), true))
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

/// Hand due email to the relay; returns how many were tried.
pub async fn run_due(s: &NotifyState) -> Result<usize> {
    if s.mailer.is_none() {
        return Ok(0);
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE notify.messages SET status = 'sending', updated_at = now()
         WHERE id IN (SELECT id FROM notify.messages
                      WHERE status = 'queued' AND channel = 'email' AND next_attempt_at <= now()
                      ORDER BY next_attempt_at LIMIT $1 FOR UPDATE SKIP LOCKED)
         RETURNING id",
    )
    .bind(BATCH)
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

/// How long a message may wait to be sent (no number to send it from, its domain not passing
/// SPF and DKIM): after that it would only arrive when it no longer means anything.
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
                Ok((n > 0).then(|| format!("{n} old messages removed")))
            })
            .await;
        }
    });
}

// --- the log ---------------------------------------------------------------------------------

/// Newest first. `status` filters; `queued` includes messages being handed over.
pub async fn list(
    s: &NotifyState,
    slug: Option<&str>,
    status_filter: Option<&str>,
    limit: Option<i64>,
) -> Result<Vec<Message>> {
    if let Some(st) = status_filter
        && !["queued", "sent", "delivered", "read", "failed", "received"].contains(&st)
    {
        return Err(Error::invalid(
            "status must be queued, sent, delivered, read, failed or received",
        ));
    }
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1)
           AND ($2::text IS NULL OR m.status = $2 OR ($2 = 'queued' AND m.status = 'sending'))
         ORDER BY m.created_at DESC LIMIT $3"
    )))
    .bind(slug)
    .bind(status_filter)
    .bind(limit.unwrap_or(100).clamp(1, 500))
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
    if let Some(reason) = email::suppressed(s, &r.to_addr).await? {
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
    s.wake.notify_one();
    Ok(row(s, id).await?.message())
}

pub async fn stats(s: &NotifyState, slug: Option<&str>) -> Result<MessageStats> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT m.status, count(*) FROM notify.messages m LEFT JOIN core.projects p ON p.id = m.project_id
         WHERE ($1::text IS NULL OR p.slug = $1) AND m.created_at > now() - interval '30 days'
         GROUP BY m.status",
    )
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    let mut out = MessageStats::default();
    for (st, n) in rows {
        out.total += n;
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
