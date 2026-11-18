//! WhatsApp numbers through OpenWA: linking phones, following their sessions, warm-up and daily
//! caps, pacing, quiet hours, failover to backup numbers, and the messages that go out and
//! come in on them.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use floor::api::{
    CreateWhatsappNumber, MessageStatus, NumberLink, NumberStatus, StartWarmup,
    UpdateWhatsappNumber, WhatsappNumber,
};
use floor_core::{Error, Result, projects};
use rand_core::RngCore;
use serde_json::{Value, json};
use sqlx::types::Json;
use time::{Date, OffsetDateTime, Time, UtcOffset};
use uuid::Uuid;

use crate::NotifyState;
use crate::messages::{self, event, status_str};
use crate::openwa::{self, Openwa};

/// How floord reaches OpenWA, and where OpenWA posts its events.
#[derive(Debug, Clone)]
pub struct WhatsappConfig {
    /// OpenWA's API, e.g. `http://openwa:2785`.
    pub openwa_url: String,
    pub api_key: String,
    /// Signs OpenWA's webhooks to floord (16 characters or more).
    pub webhook_secret: String,
    /// floord's events URL as OpenWA reaches it, e.g. `http://floord:8080/v1/whatsapp/openwa-events`.
    pub callback_url: String,
}

pub(crate) struct Whatsapp {
    pub client: Openwa,
    pub cfg: WhatsappConfig,
    /// Sessions whose webhook is known to be registered in this run.
    hooked: Mutex<HashSet<String>>,
}

impl Whatsapp {
    pub fn new(cfg: WhatsappConfig) -> anyhow::Result<Self> {
        anyhow::ensure!(
            cfg.webhook_secret.len() >= 16,
            "notify.whatsapp.webhook_secret must be 16 characters or more"
        );
        Ok(Self {
            client: Openwa::new(&cfg.openwa_url, &cfg.api_key)?,
            cfg,
            hooked: Mutex::default(),
        })
    }
}

fn wa(s: &NotifyState) -> Result<&Whatsapp> {
    s.whatsapp
        .as_deref()
        .ok_or_else(|| Error::conflict("WhatsApp is off: floord has no notify.whatsapp settings"))
}

fn openwa_err(e: openwa::OpenwaError) -> Error {
    if e.is_transient() {
        Error::Internal(anyhow::anyhow!(e))
    } else {
        Error::invalid(e.to_string())
    }
}

// --- warm-up, caps, quiet hours (Pakistan time, UTC+5 all year) ------------------------------

/// The daily cap on each of the 14 warm-up days.
pub const WARMUP: [i32; 14] = [
    20, 30, 45, 60, 80, 100, 130, 160, 200, 240, 280, 320, 360, 400,
];
/// Sends only go out between these hours when quiet hours are on.
const SEND_FROM: u8 = 8;
const SEND_UNTIL: u8 = 22;
/// Random pause between two sends from one number.
const GAP_SECS: (u64, u64) = (4, 10);
const MAX_RECONNECTS: i32 = 5;
const BACKOFF: [u64; 5] = [60, 300, 900, 3600, 10_800];

fn pkt() -> UtcOffset {
    UtcOffset::from_hms(5, 0, 0).expect("valid offset")
}

fn pkt_date(t: OffsetDateTime) -> Date {
    t.to_offset(pkt()).date()
}

/// The next midnight, Pakistan time.
pub fn next_midnight(now: OffsetDateTime) -> OffsetDateTime {
    pkt_date(now)
        .next_day()
        .unwrap_or(pkt_date(now))
        .with_time(Time::MIDNIGHT)
        .assume_offset(pkt())
}

/// Within the sending window, or when it next opens.
pub fn send_window(now: OffsetDateTime) -> std::result::Result<(), OffsetDateTime> {
    let local = now.to_offset(pkt());
    let hour = local.hour();
    if (SEND_FROM..SEND_UNTIL).contains(&hour) {
        return Ok(());
    }
    let day = if hour < SEND_FROM {
        local.date()
    } else {
        local.date().next_day().unwrap_or(local.date())
    };
    Err(day
        .with_time(Time::from_hms(SEND_FROM, 0, 0).expect("valid time"))
        .assume_offset(pkt()))
}

#[derive(Debug, PartialEq)]
pub enum Warmup {
    NotStarted,
    Day(i32),
    Done,
}

pub fn warmup(starts: Option<OffsetDateTime>, skipped: bool, now: OffsetDateTime) -> Warmup {
    if skipped {
        return Warmup::Done;
    }
    match starts {
        Some(at) if at <= now => {
            let day = (pkt_date(now) - pkt_date(at)).whole_days() as i32 + 1;
            if day > WARMUP.len() as i32 {
                Warmup::Done
            } else {
                Warmup::Day(day)
            }
        }
        _ => Warmup::NotStarted,
    }
}

pub fn cap_today(w: &Warmup, full_cap: i32) -> i32 {
    match w {
        Warmup::NotStarted => WARMUP[0].min(full_cap),
        Warmup::Day(d) => {
            WARMUP[(*d as usize).saturating_sub(1).min(WARMUP.len() - 1)].min(full_cap)
        }
        Warmup::Done => full_cap,
    }
}

// --- numbers ---------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: Option<String>,
    label: String,
    purpose: String,
    role: String,
    session_id: String,
    session_name: String,
    link_status: String,
    state: String,
    phone: Option<String>,
    push_name: Option<String>,
    last_error: Option<String>,
    linked_at: Option<OffsetDateTime>,
    disconnected_at: Option<OffsetDateTime>,
    reconnect_attempts: i32,
    warmup_starts_at: Option<OffsetDateTime>,
    warmup_skipped: bool,
    full_cap: i32,
    quiet_hours: bool,
    pause_on_failures: bool,
    paused: bool,
    paused_reason: Option<String>,
    next_send_at: OffsetDateTime,
    last_activity_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    sent_today: i64,
    sent_7d: i64,
    delivered_7d: i64,
    replies_7d: i64,
    failed_7d: i64,
}

const SELECT: &str = "SELECT n.id, p.slug AS project, n.label, n.purpose, n.role, n.session_id,
        n.session_name, n.link_status, n.state, n.phone, n.push_name, n.last_error, n.linked_at,
        n.disconnected_at, n.reconnect_attempts, n.warmup_starts_at, n.warmup_skipped, n.full_cap,
        n.quiet_hours, n.pause_on_failures, n.paused, n.paused_reason, n.next_send_at,
        n.last_activity_at, n.created_at,
        (SELECT count(*) FROM notify.messages m WHERE m.number_id = n.id AND m.direction = 'out'
           AND m.sent_at >= date_trunc('day', now() AT TIME ZONE 'Asia/Karachi') AT TIME ZONE 'Asia/Karachi') AS sent_today,
        (SELECT count(*) FROM notify.messages m WHERE m.number_id = n.id AND m.direction = 'out'
           AND m.sent_at > now() - interval '7 days') AS sent_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.number_id = n.id AND m.direction = 'out'
           AND m.sent_at > now() - interval '7 days' AND m.status IN ('delivered', 'read')) AS delivered_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.number_id = n.id AND m.direction = 'in'
           AND m.created_at > now() - interval '7 days') AS replies_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.number_id = n.id AND m.direction = 'out'
           AND m.status = 'failed' AND m.updated_at > now() - interval '7 days') AS failed_7d
     FROM notify.wa_numbers n LEFT JOIN core.projects p ON p.id = n.project_id";

impl Row {
    fn status(&self, now: OffsetDateTime) -> NumberStatus {
        match self.state.as_str() {
            "pending_link" => NumberStatus::PendingLink,
            "reconnecting" => NumberStatus::Reconnecting,
            "disconnected" => NumberStatus::Disconnected,
            "logged_out" => NumberStatus::LoggedOut,
            "banned" => NumberStatus::Banned,
            _ if self.paused => NumberStatus::Paused,
            _ => match warmup(self.warmup_starts_at, self.warmup_skipped, now) {
                Warmup::NotStarted => NumberStatus::Connected,
                Warmup::Day(_) => NumberStatus::Warming,
                Warmup::Done => NumberStatus::Active,
            },
        }
    }

    fn api(&self, now: OffsetDateTime) -> WhatsappNumber {
        let w = warmup(self.warmup_starts_at, self.warmup_skipped, now);
        WhatsappNumber {
            id: self.id,
            project: self.project.clone(),
            label: self.label.clone(),
            purpose: self.purpose.clone(),
            role: self.role.clone(),
            phone: self.phone.clone(),
            push_name: self.push_name.clone(),
            status: self.status(now),
            link_status: self.link_status.clone(),
            session: self.session_name.clone(),
            last_error: self.last_error.clone(),
            paused_reason: self.paused_reason.clone(),
            linked_at: self.linked_at,
            disconnected_at: self.disconnected_at,
            reconnect_attempts: self.reconnect_attempts,
            warmup_starts_at: self.warmup_starts_at,
            warmup_day: match w {
                Warmup::Day(d) => Some(d),
                _ => None,
            },
            warmup_days: WARMUP.len() as i32,
            cap_today: cap_today(&w, self.full_cap),
            sent_today: self.sent_today,
            full_cap: self.full_cap,
            quiet_hours: self.quiet_hours,
            pause_on_failures: self.pause_on_failures,
            sent_7d: self.sent_7d,
            delivered_7d: self.delivered_7d,
            replies_7d: self.replies_7d,
            failed_7d: self.failed_7d,
            last_activity_at: self.last_activity_at,
            created_at: self.created_at,
        }
    }
}

async fn row(s: &NotifyState, id: Uuid) -> Result<Row> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE n.id = $1")))
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| Error::not_found("no such WhatsApp number"))
}

pub async fn list(s: &NotifyState, slug: Option<&str>) -> Result<Vec<WhatsappNumber>> {
    if let Some(slug) = slug {
        projects::id_for_slug(&s.db, slug).await?;
    }
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE ($1::text IS NULL OR p.slug = $1)
         ORDER BY p.slug NULLS LAST, n.role DESC, n.created_at"
    )))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    let now = OffsetDateTime::now_utc();
    Ok(rows.iter().map(|r| r.api(now)).collect())
}

pub async fn get(s: &NotifyState, id: Uuid) -> Result<WhatsappNumber> {
    Ok(row(s, id).await?.api(OffsetDateTime::now_utc()))
}

fn check_role(role: &str) -> Result<()> {
    if role == "primary" || role == "backup" {
        Ok(())
    } else {
        Err(Error::invalid("role must be primary or backup"))
    }
}

fn check_label(label: &str) -> Result<String> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > 80 {
        return Err(Error::invalid(
            "give the number a label (up to 80 characters)",
        ));
    }
    Ok(label.to_owned())
}

/// Digits with the country code: `+92 345 555-0977`, `923455550977` and `03455550977` (a
/// Pakistani number written locally) all become `923455550977`.
pub fn normalize_phone(raw: &str) -> Result<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = if let Some(rest) = digits.strip_prefix("00") {
        rest.to_owned()
    } else if digits.starts_with('0') && !raw.trim_start().starts_with('+') {
        format!("92{}", &digits[1..])
    } else {
        digits
    };
    if (8..=15).contains(&digits.len()) {
        Ok(digits)
    } else {
        Err(Error::invalid(format!(
            "{raw:?} isn't a phone number; use the international form, like +92 345 5550977"
        )))
    }
}

/// Make the OpenWA session and start it, so a QR code comes up.
pub async fn create(
    s: &NotifyState,
    input: CreateWhatsappNumber,
    actor: &str,
) -> Result<WhatsappNumber> {
    let w = wa(s)?;
    let label = check_label(&input.label)?;
    let role = input.role.unwrap_or_else(|| "primary".into());
    check_role(&role)?;
    let project_id = match &input.project {
        Some(slug) if !slug.is_empty() => Some(projects::id_for_slug(&s.db, slug).await?),
        _ => None,
    };
    let id = Uuid::now_v7();
    let name = format!("floor-{}", &id.simple().to_string()[24..]);
    let session = w.client.create_session(&name).await.map_err(openwa_err)?;
    sqlx::query(
        "INSERT INTO notify.wa_numbers
            (id, project_id, label, purpose, role, session_id, session_name, link_status, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(project_id)
    .bind(&label)
    .bind(input.purpose.trim())
    .bind(&role)
    .bind(&session.id)
    .bind(&name)
    .bind(&session.status)
    .bind(actor)
    .execute(&s.db)
    .await?;
    hook(s, &session.id).await;
    if let Err(e) = w.client.start(&session.id).await {
        tracing::warn!(number = %id, error = %e, "starting a new WhatsApp session failed");
    }
    tracing::info!(number = %id, %label, %actor, "WhatsApp number added");
    get(s, id).await
}

/// Register Floor's webhook on the session, once per run.
async fn hook(s: &NotifyState, session_id: &str) {
    let Some(w) = s.whatsapp.as_deref() else {
        return;
    };
    if w.hooked.lock().expect("hooked lock").contains(session_id) {
        return;
    }
    match w
        .client
        .ensure_webhook(session_id, &w.cfg.callback_url, &w.cfg.webhook_secret)
        .await
    {
        Ok(()) => {
            w.hooked
                .lock()
                .expect("hooked lock")
                .insert(session_id.to_owned());
        }
        Err(e) => {
            tracing::warn!(session = %session_id, error = %e, "registering Floor's OpenWA webhook failed")
        }
    }
}

/// Where linking stands; starts the session again when it isn't running.
pub async fn link(s: &NotifyState, id: Uuid) -> Result<NumberLink> {
    let w = wa(s)?;
    let r = row(s, id).await?;
    let mut session = w.client.session(&r.session_id).await.map_err(openwa_err)?;
    if matches!(r.state.as_str(), "pending_link" | "logged_out")
        && matches!(
            session.status.as_str(),
            "created" | "disconnected" | "failed"
        )
    {
        session = w.client.start(&r.session_id).await.map_err(openwa_err)?;
    }
    apply(s, &r, &session).await?;
    let qr = if session.status == "qr_ready" {
        w.client.qr(&r.session_id).await.map_err(openwa_err)?
    } else {
        None
    };
    let now = OffsetDateTime::now_utc();
    let r = row(s, id).await?;
    Ok(NumberLink {
        status: r.status(now),
        link_status: r.link_status.clone(),
        qr,
        phone: r.phone.clone(),
        last_error: r.last_error.clone(),
    })
}

pub async fn pairing_code(s: &NotifyState, id: Uuid, phone: &str) -> Result<String> {
    let w = wa(s)?;
    let r = row(s, id).await?;
    let digits = normalize_phone(phone)?;
    w.client
        .pairing_code(&r.session_id, &digits)
        .await
        .map_err(|e| match e.status {
            Some(409) => Error::conflict(
                "the phone link isn't ready for a code yet; try again in a few seconds",
            ),
            _ => openwa_err(e),
        })
}

/// Start over after WhatsApp unlinked the phone (or it was banned): a new QR code.
pub async fn relink(s: &NotifyState, id: Uuid) -> Result<WhatsappNumber> {
    let w = wa(s)?;
    let r = row(s, id).await?;
    if let Err(e) = w.client.logout(&r.session_id).await {
        tracing::debug!(number = %id, error = %e, "logout before relinking");
    }
    sqlx::query(
        "UPDATE notify.wa_numbers SET state = 'pending_link', phone = NULL, linked_at = NULL,
                disconnected_at = NULL, reconnect_attempts = 0, last_error = NULL
         WHERE id = $1",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    if let Err(e) = w.client.start(&r.session_id).await {
        tracing::warn!(number = %id, error = %e, "restarting the session to relink failed");
    }
    get(s, id).await
}

/// Try again after reconnecting gave up.
pub async fn reconnect(s: &NotifyState, id: Uuid) -> Result<WhatsappNumber> {
    let w = wa(s)?;
    let r = row(s, id).await?;
    sqlx::query(
        "UPDATE notify.wa_numbers SET state = 'reconnecting', reconnect_attempts = 1,
                disconnected_at = coalesce(disconnected_at, now())
         WHERE id = $1 AND state IN ('disconnected', 'reconnecting')",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    w.client.start(&r.session_id).await.map_err(openwa_err)?;
    get(s, id).await
}

pub async fn update(
    s: &NotifyState,
    id: Uuid,
    input: UpdateWhatsappNumber,
) -> Result<WhatsappNumber> {
    let label = input.label.as_deref().map(check_label).transpose()?;
    if let Some(r) = &input.role {
        check_role(r)?;
    }
    if input.full_cap.is_some_and(|c| !(1..=100_000).contains(&c)) {
        return Err(Error::invalid("the daily cap is between 1 and 100,000"));
    }
    // Some("") unassigns; Some(slug) assigns.
    let (set_project, project_id) = match input.project.as_deref() {
        None => (false, None),
        Some("") => (true, None),
        Some(slug) => (true, Some(projects::id_for_slug(&s.db, slug).await?)),
    };
    let done = sqlx::query(
        "UPDATE notify.wa_numbers SET label = coalesce($2, label), purpose = coalesce($3, purpose),
                project_id = CASE WHEN $4 THEN $5 ELSE project_id END, role = coalesce($6, role),
                quiet_hours = coalesce($7, quiet_hours),
                pause_on_failures = coalesce($8, pause_on_failures), full_cap = coalesce($9, full_cap)
         WHERE id = $1",
    )
    .bind(id)
    .bind(label)
    .bind(input.purpose.as_deref().map(str::trim))
    .bind(set_project)
    .bind(project_id)
    .bind(input.role)
    .bind(input.quiet_hours)
    .bind(input.pause_on_failures)
    .bind(input.full_cap)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such WhatsApp number"));
    }
    s.wa_wake.notify_one();
    get(s, id).await
}

pub async fn start_warmup(s: &NotifyState, id: Uuid, input: StartWarmup) -> Result<WhatsappNumber> {
    let r = row(s, id).await?;
    if r.state != "linked" {
        return Err(Error::conflict("link the phone first"));
    }
    if let Some(role) = &input.role {
        check_role(role)?;
    }
    let now = OffsetDateTime::now_utc();
    let starts = match input.start.as_deref().unwrap_or("midnight") {
        "now" => now,
        "midnight" => next_midnight(now),
        other => {
            return Err(Error::invalid(format!(
                "start must be now or midnight, not {other:?}"
            )));
        }
    };
    sqlx::query(
        "UPDATE notify.wa_numbers SET warmup_starts_at = $2, warmup_skipped = false,
                quiet_hours = coalesce($3, quiet_hours), pause_on_failures = coalesce($4, pause_on_failures),
                role = coalesce($5, role)
         WHERE id = $1",
    )
    .bind(id)
    .bind(starts)
    .bind(input.quiet_hours)
    .bind(input.pause_on_failures)
    .bind(input.role)
    .execute(&s.db)
    .await?;
    get(s, id).await
}

pub async fn skip_warmup(s: &NotifyState, id: Uuid, actor: &str) -> Result<WhatsappNumber> {
    row(s, id).await?;
    sqlx::query(
        "UPDATE notify.wa_numbers SET warmup_skipped = true,
                warmup_starts_at = coalesce(warmup_starts_at, now())
         WHERE id = $1",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    tracing::warn!(number = %id, %actor, "WhatsApp warm-up skipped: full cap from now");
    s.wa_wake.notify_one();
    get(s, id).await
}

pub async fn pause(s: &NotifyState, id: Uuid, paused: bool, actor: &str) -> Result<WhatsappNumber> {
    row(s, id).await?;
    sqlx::query("UPDATE notify.wa_numbers SET paused = $2, paused_reason = $3 WHERE id = $1")
        .bind(id)
        .bind(paused)
        .bind(paused.then(|| format!("Paused by {actor}")))
        .execute(&s.db)
        .await?;
    if !paused {
        s.wa_wake.notify_one();
    }
    get(s, id).await
}

/// Log the phone out of Floor and forget it. Its messages stay in the log.
pub async fn delete(s: &NotifyState, id: Uuid, actor: &str) -> Result<()> {
    let r = row(s, id).await?;
    if let Some(w) = s.whatsapp.as_deref() {
        if let Err(e) = w.client.logout(&r.session_id).await {
            tracing::debug!(number = %id, error = %e, "logout before removing");
        }
        if let Err(e) = w.client.delete(&r.session_id).await {
            tracing::warn!(number = %id, error = %e, "removing the OpenWA session failed");
        }
    }
    sqlx::query("DELETE FROM notify.wa_numbers WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    tracing::info!(number = %id, label = %r.label, %actor, "WhatsApp number removed");
    Ok(())
}

// --- following sessions ----------------------------------------------------------------------

fn restricted(v: &Option<Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::Object(o)) if o.is_empty() => None,
        Some(Value::Bool(false)) => None,
        Some(other) => Some(other.to_string().chars().take(300).collect()),
    }
}

/// Bring Floor's view of a number up to date with its OpenWA session.
async fn apply(s: &NotifyState, r: &Row, session: &openwa::Session) -> Result<()> {
    let phone = session
        .phone
        .as_deref()
        .and_then(|p| normalize_phone(p).ok())
        .map(|d| format!("+{d}"));
    let was_linked = matches!(r.state.as_str(), "linked" | "reconnecting" | "disconnected");
    let logged_out = session.last_error.as_deref().is_some_and(|e| {
        let e = e.to_ascii_lowercase();
        e.contains("logged out") || e.contains("loggedout") || e.contains("401")
    });
    let (state, start) = if let Some(why) = restricted(&session.restriction) {
        tracing::warn!(number = %r.id, %why, "WhatsApp restricted the number");
        ("banned", false)
    } else {
        match session.status.as_str() {
            "ready" => ("linked", false),
            "qr_ready" if was_linked => ("logged_out", false),
            "disconnected" | "failed" | "action_required" if was_linked && logged_out => {
                ("logged_out", false)
            }
            "disconnected" | "failed" | "action_required" if r.state == "linked" => {
                ("reconnecting", true)
            }
            "disconnected" | "failed" | "action_required" if r.state == "reconnecting" => {
                if r.reconnect_attempts >= MAX_RECONNECTS {
                    ("disconnected", false)
                } else {
                    ("reconnecting", true)
                }
            }
            _ => (r.state.as_str(), false),
        }
    };
    let state = if matches!(r.state.as_str(), "banned" | "logged_out") && session.status != "ready"
    {
        r.state.as_str()
    } else {
        state
    };
    sqlx::query(
        "UPDATE notify.wa_numbers SET link_status = $2, state = $3,
                phone = coalesce($4, phone), push_name = coalesce($5, push_name), last_error = $6,
                linked_at = CASE WHEN $3 = 'linked' THEN coalesce(linked_at, now()) ELSE linked_at END,
                disconnected_at = CASE WHEN $3 = 'linked' THEN NULL
                                       WHEN $3 = 'reconnecting' THEN coalesce(disconnected_at, now())
                                       ELSE disconnected_at END,
                reconnect_attempts = CASE WHEN $3 = 'linked' THEN 0
                                          WHEN $7 THEN reconnect_attempts + 1 ELSE reconnect_attempts END
         WHERE id = $1",
    )
    .bind(r.id)
    .bind(&session.status)
    .bind(state)
    .bind(&phone)
    .bind(&session.push_name)
    .bind(session.last_error.as_deref().map(|e| e.chars().take(500).collect::<String>()))
    .bind(start)
    .execute(&s.db)
    .await?;
    if state != r.state {
        tracing::info!(number = %r.id, from = %r.state, to = %state, "WhatsApp number state");
        if state == "linked" {
            s.wa_wake.notify_one();
        }
    }
    if start
        && let Some(w) = s.whatsapp.as_deref()
        && let Err(e) = w.client.start(&r.session_id).await
    {
        tracing::debug!(number = %r.id, error = %e, "reconnect attempt");
    }
    Ok(())
}

pub async fn reconcile_one(s: &NotifyState, id: Uuid) -> Result<()> {
    let w = wa(s)?;
    let r = row(s, id).await?;
    hook(s, &r.session_id).await;
    match w.client.session(&r.session_id).await {
        Ok(session) => apply(s, &r, &session).await,
        Err(e) if e.status == Some(404) => {
            sqlx::query(
                "UPDATE notify.wa_numbers SET state = 'logged_out',
                        last_error = 'OpenWA no longer has this session; link the phone again'
                 WHERE id = $1 AND state <> 'logged_out'",
            )
            .bind(id)
            .execute(&s.db)
            .await?;
            Ok(())
        }
        Err(e) => {
            tracing::debug!(number = %id, error = %e, "following a WhatsApp session");
            Ok(())
        }
    }
}

pub async fn reconcile(s: &NotifyState) -> Result<()> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM notify.wa_numbers")
        .fetch_all(&s.db)
        .await?;
    for id in ids {
        reconcile_one(s, id).await?;
    }
    Ok(())
}

// --- sending ---------------------------------------------------------------------------------

/// One of a project's numbers, as the sender sees it.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: Uuid,
    pub label: String,
    pub ready: bool,
    pub paused: bool,
    pub cap: i32,
    pub sent_today: i64,
    pub quiet_hours: bool,
    pub next_send_at: OffsetDateTime,
}

#[derive(Debug, PartialEq)]
pub enum Pick {
    Send(Uuid),
    Wait { until: OffsetDateTime, why: String },
}

/// The number to send from, in order (primary first). A number that can send but is pacing is
/// waited for; backups are used only when the ones before them can't send at all.
pub fn pick(numbers: &[Candidate], now: OffsetDateTime) -> Pick {
    let mut why = Vec::new();
    let mut soonest: Option<OffsetDateTime> = None;
    for n in numbers {
        let blocked = if !n.ready {
            Some((
                format!("{} isn't connected", n.label),
                now + Duration::from_secs(120),
            ))
        } else if n.paused {
            Some((
                format!("{} is paused", n.label),
                now + Duration::from_secs(600),
            ))
        } else if n.sent_today >= i64::from(n.cap) {
            Some((
                format!("{} reached today's cap of {}", n.label, n.cap),
                next_midnight(now),
            ))
        } else if n.quiet_hours
            && let Err(opens) = send_window(now)
        {
            Some((format!("{} sends between 08:00 and 22:00", n.label), opens))
        } else {
            None
        };
        match blocked {
            Some((w, until)) => {
                why.push(w);
                soonest = Some(soonest.map_or(until, |s| s.min(until)));
            }
            None if n.next_send_at > now => {
                return Pick::Wait {
                    until: n.next_send_at,
                    why: format!("pacing on {}", n.label),
                };
            }
            None => return Pick::Send(n.id),
        }
    }
    Pick::Wait {
        until: soonest.unwrap_or(now + Duration::from_secs(600)),
        why: if why.is_empty() {
            "no WhatsApp number for this project".into()
        } else {
            why.join("; ")
        },
    }
}

async fn candidates(
    s: &NotifyState,
    project_id: Option<Uuid>,
    now: OffsetDateTime,
) -> Result<Vec<(Candidate, Row)>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE n.project_id IS NOT DISTINCT FROM $1 AND n.project_id IS NOT NULL
         ORDER BY n.role DESC, n.created_at"
    )))
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let w = warmup(r.warmup_starts_at, r.warmup_skipped, now);
            (
                Candidate {
                    id: r.id,
                    label: r.label.clone(),
                    ready: r.state == "linked" && r.link_status == "ready",
                    paused: r.paused,
                    cap: cap_today(&w, r.full_cap),
                    sent_today: r.sent_today,
                    quiet_hours: r.quiet_hours,
                    next_send_at: r.next_send_at,
                },
                r,
            )
        })
        .collect())
}

/// Whether the project can send WhatsApp at all (some number assigned to it).
pub(crate) async fn has_numbers(s: &NotifyState, project_id: Uuid) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM notify.wa_numbers WHERE project_id = $1)")
            .bind(project_id)
            .fetch_one(&s.db)
            .await?,
    )
}

fn gap() -> Duration {
    let span = GAP_SECS.1 - GAP_SECS.0;
    Duration::from_millis(
        GAP_SECS.0 * 1000 + u64::from(rand_core::OsRng.next_u32()) % (span * 1000),
    )
}

#[derive(sqlx::FromRow)]
struct Pending {
    id: Uuid,
    project_id: Option<Uuid>,
    to_addr: String,
    body_text: String,
    attempts: i32,
    error: Option<String>,
}

async fn wait(s: &NotifyState, m: &Pending, until: OffsetDateTime, why: &str) -> Result<()> {
    let note = (m.error.as_deref() != Some(why)).then(|| format!("waiting: {why}"));
    sqlx::query(
        "UPDATE notify.messages SET status = 'queued', next_attempt_at = $2, error = $3,
                events = CASE WHEN $4::text IS NULL THEN events ELSE events || $5 END, updated_at = now()
         WHERE id = $1",
    )
    .bind(m.id)
    .bind(until)
    .bind(why)
    .bind(&note)
    .bind(Json(event(MessageStatus::Queued, note.clone())))
    .execute(&s.db)
    .await?;
    Ok(())
}

async fn fail(s: &NotifyState, m: &Pending, number: Option<Uuid>, why: &str) -> Result<()> {
    sqlx::query(
        "UPDATE notify.messages SET status = 'failed', next_attempt_at = NULL, error = $2,
                number_id = coalesce($3, number_id), attempts = attempts + 1,
                events = events || $4, updated_at = now()
         WHERE id = $1",
    )
    .bind(m.id)
    .bind(why.chars().take(500).collect::<String>())
    .bind(number)
    .bind(Json(event(MessageStatus::Failed, Some(why.to_owned()))))
    .execute(&s.db)
    .await?;
    if let Some(n) = number {
        guard_failures(s, n).await?;
    }
    messages::finish(s, m.id).await
}

/// Pause a number when more than 2% of its last day's sends (at least 20) failed.
async fn guard_failures(s: &NotifyState, number: Uuid) -> Result<()> {
    let (total, failed): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status = 'failed') FROM notify.messages
         WHERE number_id = $1 AND direction = 'out' AND updated_at > now() - interval '1 day'
           AND (sent_at IS NOT NULL OR status = 'failed')",
    )
    .bind(number)
    .fetch_one(&s.db)
    .await?;
    if total >= 20 && failed * 50 > total {
        let paused = sqlx::query(
            "UPDATE notify.wa_numbers SET paused = true,
                    paused_reason = $2
             WHERE id = $1 AND pause_on_failures AND NOT paused",
        )
        .bind(number)
        .bind(format!(
            "{failed} of the last {total} sends failed (over 2%)"
        ))
        .execute(&s.db)
        .await?;
        if paused.rows_affected() > 0 {
            tracing::warn!(%number, failed, total, "WhatsApp number paused after failures");
        }
    }
    Ok(())
}

async fn attempt(s: &NotifyState, w: &Whatsapp, m: Pending) -> Result<()> {
    let now = OffsetDateTime::now_utc();
    let numbers = candidates(s, m.project_id, now).await?;
    let only: Vec<Candidate> = numbers.iter().map(|(c, _)| c.clone()).collect();
    let id = match pick(&only, now) {
        Pick::Wait { until, why } => return wait(s, &m, until, &why).await,
        Pick::Send(id) => id,
    };
    let Some((_, number)) = numbers.into_iter().find(|(c, _)| c.id == id) else {
        return Ok(());
    };
    let phone = m.to_addr.trim_start_matches('+');
    match w.client.exists(&number.session_id, phone).await {
        Ok(false) => return fail(s, &m, Some(number.id), "this number isn't on WhatsApp").await,
        Ok(true) => {}
        Err(e) if e.is_transient() => return retry(s, &m, &e.to_string()).await,
        Err(e) => return fail(s, &m, Some(number.id), &e.to_string()).await,
    }
    match w
        .client
        .send_text(&number.session_id, phone, &m.body_text)
        .await
    {
        Ok(sent) => {
            let from = number.phone.clone().unwrap_or_default();
            // It is sent: never let a failed write put it back in the queue (it would go out
            // twice). Ride out a database blip instead.
            let mut tries = 0;
            loop {
                let done = sqlx::query(
                    "UPDATE notify.messages SET status = 'sent', next_attempt_at = NULL, error = NULL,
                            provider_ref = $2, number_id = $3, from_addr = $4, from_name = $5,
                            sent_at = now(), attempts = attempts + 1, events = events || $6, updated_at = now()
                     WHERE id = $1",
                )
                .bind(m.id)
                .bind(&sent.message_id)
                .bind(number.id)
                .bind(&from)
                .bind(&number.label)
                .bind(Json(event(MessageStatus::Sent, Some(format!("handed to OpenWA on {} ({})", from, number.label)))))
                .execute(&s.db)
                .await;
                match done {
                    Ok(_) => break,
                    Err(e) if tries < 5 => {
                        tries += 1;
                        tracing::warn!(message = %m.id, error = %e, "recording a sent message failed; retrying");
                        tokio::time::sleep(Duration::from_secs(2u64 << tries)).await;
                    }
                    Err(e) => {
                        tracing::error!(message = %m.id, error = %e, "a sent message could not be recorded as sent");
                        return Ok(());
                    }
                }
            }
            sqlx::query(
                "UPDATE notify.wa_numbers SET next_send_at = now() + make_interval(secs => $2),
                        last_activity_at = now()
                 WHERE id = $1",
            )
            .bind(number.id)
            .bind(gap().as_secs_f64())
            .execute(&s.db)
            .await?;
            messages::finish(s, m.id).await
        }
        Err(e) if e.is_transient() => retry(s, &m, &e.to_string()).await,
        Err(e) => fail(s, &m, Some(number.id), &e.to_string()).await,
    }
}

async fn retry(s: &NotifyState, m: &Pending, why: &str) -> Result<()> {
    let attempt_no = m.attempts + 1;
    if attempt_no >= messages::MAX_ATTEMPTS {
        return fail(
            s,
            m,
            None,
            &format!("gave up after {attempt_no} attempts: {why}"),
        )
        .await;
    }
    let wait_secs = BACKOFF[usize::try_from(attempt_no - 1)
        .unwrap_or(0)
        .min(BACKOFF.len() - 1)];
    sqlx::query(
        "UPDATE notify.messages SET status = 'queued', attempts = attempts + 1,
                next_attempt_at = now() + make_interval(secs => $2), error = $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(m.id)
    .bind(wait_secs as f64)
    .bind(why.chars().take(500).collect::<String>())
    .execute(&s.db)
    .await?;
    Ok(())
}

/// Hand due WhatsApp messages to OpenWA, one at a time so each number's pacing holds.
pub async fn run_due(s: &NotifyState) -> Result<usize> {
    let Some(w) = s.whatsapp.as_deref() else {
        return Ok(0);
    };
    let due: Vec<Pending> = sqlx::query_as(
        "UPDATE notify.messages m SET status = 'sending', updated_at = now()
         FROM (SELECT id FROM notify.messages
               WHERE status = 'queued' AND channel = 'whatsapp' AND direction = 'out'
                 AND next_attempt_at <= now()
               ORDER BY next_attempt_at LIMIT 20 FOR UPDATE SKIP LOCKED) due
         WHERE m.id = due.id
         RETURNING m.id, m.project_id, m.to_addr, m.body_text, m.attempts, m.error",
    )
    .fetch_all(&s.db)
    .await?;
    let n = due.len();
    for m in due {
        let id = m.id;
        if let Err(e) = attempt(s, w, m).await {
            tracing::warn!(message = %id, error = %e, "sending a WhatsApp message failed");
            let _ = sqlx::query(
                "UPDATE notify.messages SET status = 'queued', next_attempt_at = now() + interval '1 minute'
                 WHERE id = $1 AND status = 'sending'",
            )
            .bind(id)
            .execute(&s.db)
            .await;
        }
    }
    Ok(n)
}

pub(crate) fn spawn(s: NotifyState) {
    if s.whatsapp.is_none() {
        tracing::info!("notify.whatsapp not set: WhatsApp is off");
        return;
    }
    let sender = s.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = run_due(&sender).await {
                tracing::warn!(error = %e, "sending WhatsApp messages failed");
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), sender.wa_wake.notified()).await;
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        loop {
            tick.tick().await;
            if let Err(e) = reconcile(&s).await {
                tracing::warn!(error = %e, "following WhatsApp sessions failed");
            }
        }
    });
}

// --- OpenWA's events -------------------------------------------------------------------------

/// A signed event from OpenWA: acks, incoming messages, session changes.
pub async fn openwa_event(s: &NotifyState, signature: Option<&str>, body: &[u8]) -> Result<()> {
    let w = wa(s)?;
    if !signature.is_some_and(|sig| openwa::verify(&w.cfg.webhook_secret, sig, body)) {
        return Err(Error::Unauthorized);
    }
    let ev: openwa::Event = serde_json::from_slice(body)
        .map_err(|e| Error::invalid(format!("not an OpenWA event: {e}")))?;
    let number: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM notify.wa_numbers WHERE session_id = $1")
            .bind(&ev.session_id)
            .fetch_optional(&s.db)
            .await?;
    let Some(number) = number else {
        tracing::debug!(session = %ev.session_id, event = %ev.event, "event for a session Floor doesn't know");
        return Ok(());
    };
    match ev.event.as_str() {
        "message.ack" => ack(s, &ev.data).await,
        "message.received" => received(s, number, &ev.data).await,
        e if e.starts_with("session.") => reconcile_one(s, number).await,
        _ => Ok(()),
    }
}

fn rank(st: &str) -> i32 {
    match st {
        "sent" => 1,
        "delivered" => 2,
        "read" => 3,
        _ => 0,
    }
}

async fn ack(s: &NotifyState, data: &Value) -> Result<()> {
    let (Some(wa_id), Some(st)) = (data["messageId"].as_str(), data["status"].as_str()) else {
        return Ok(());
    };
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, status FROM notify.messages WHERE channel = 'whatsapp' AND provider_ref = $1",
    )
    .bind(wa_id)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, current)) = row else {
        return Ok(());
    };
    let next = match st {
        "delivered" | "read" if rank(st) > rank(&current) => messages::status(st),
        "failed" if current == "sent" => MessageStatus::Failed,
        _ => return Ok(()),
    };
    sqlx::query(
        "UPDATE notify.messages SET status = $2, error = CASE WHEN $2 = 'failed' THEN 'WhatsApp reported it failed' ELSE error END,
                events = events || $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(status_str(next))
    .bind(Json(event(next, None)))
    .execute(&s.db)
    .await?;
    messages::finish(s, id).await
}

async fn received(s: &NotifyState, number: Uuid, d: &Value) -> Result<()> {
    if d["fromMe"].as_bool() == Some(true)
        || d["isGroup"].as_bool() == Some(true)
        || d["isStatusBroadcast"].as_bool() == Some(true)
    {
        return Ok(());
    }
    let raw_from = d["from"].as_str().unwrap_or_default();
    if raw_from.ends_with("@broadcast")
        || raw_from.ends_with("@g.us")
        || raw_from.ends_with("@newsletter")
    {
        return Ok(());
    }
    // The sender's number: given outright, in the chat id, or (for WhatsApp's private
    // `…@lid` ids) looked up through OpenWA. A sender we can't put a number to is kept under
    // its id rather than dropped.
    let mut from = d["senderPhone"]
        .as_str()
        .and_then(|p| normalize_phone(p).ok())
        .or_else(|| openwa::phone_of(raw_from))
        .map(|p| format!("+{p}"));
    if from.is_none() && raw_from.ends_with("@lid") {
        let session: String =
            sqlx::query_scalar("SELECT session_id FROM notify.wa_numbers WHERE id = $1")
                .bind(number)
                .fetch_one(&s.db)
                .await?;
        from = match wa(s)?.client.phone_for(&session, raw_from).await {
            Ok(Some(p)) => Some(format!("+{p}")),
            Ok(None) => Some(raw_from.to_owned()),
            Err(e) => {
                tracing::debug!(sender = %raw_from, error = %e, "resolving a WhatsApp id to a number");
                Some(raw_from.to_owned())
            }
        };
    }
    let Some(from) = from else {
        tracing::debug!(sender = %raw_from, "ignoring a message from a non-person sender");
        return Ok(());
    };
    let wa_id = d["id"].as_str().unwrap_or_default().to_owned();
    if !wa_id.is_empty() {
        let seen: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM notify.messages WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref = $1)",
        )
        .bind(&wa_id)
        .fetch_one(&s.db)
        .await?;
        if seen {
            return Ok(());
        }
    }
    let kind = d["type"].as_str().unwrap_or("text");
    let body = d["body"].as_str().unwrap_or_default();
    let text = if body.is_empty() && kind != "text" && kind != "chat" {
        format!("[{kind}]")
    } else {
        body.to_owned()
    };
    let name = d["contact"]["pushName"]
        .as_str()
        .or_else(|| d["pushName"].as_str())
        .unwrap_or_default();
    let n = row(s, number).await?;
    let project_id: Option<Uuid> =
        sqlx::query_scalar("SELECT project_id FROM notify.wa_numbers WHERE id = $1")
            .bind(number)
            .fetch_one(&s.db)
            .await?;
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, direction, status, to_addr, from_addr, from_name, body_text,
             sent_by, number_id, provider_ref, events)
         VALUES ($1, $2, 'whatsapp', 'in', 'received', $3, $4, $5, $6, 'whatsapp', $7, $8, $9)
         ON CONFLICT (provider_ref)
             WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref IS NOT NULL
             DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(n.phone.clone().unwrap_or_default())
    .bind(&from)
    .bind(name)
    .bind(&text)
    .bind(number)
    .bind((!wa_id.is_empty()).then_some(&wa_id))
    .bind(Json(event(MessageStatus::Received, None)))
    .execute(&s.db)
    .await?;
    // A redelivery of a message stored meanwhile (the check above raced it): stored once,
    // announced once.
    if inserted.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query("UPDATE notify.wa_numbers SET last_activity_at = now() WHERE id = $1")
        .bind(number)
        .execute(&s.db)
        .await?;
    if let (Some(hooks), Some(project)) = (&s.webhooks, &n.project) {
        let media = d["media"].is_object().then(
            || json!({ "mimetype": d["media"]["mimetype"], "filename": d["media"]["filename"] }),
        );
        hooks
            .emit(
                project,
                "message.received",
                json!({
                    "id": id, "channel": "whatsapp", "from": from, "from_name": name,
                    "to": n.phone, "number": { "id": n.id, "label": n.label },
                    "text": text, "type": kind, "media": media,
                    "received_at": time::OffsetDateTime::now_utc()
                        .format(&time::format_description::well_known::Rfc3339)
                        .unwrap_or_default(),
                }),
            )
            .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn warmup_days_and_caps() {
        let start = datetime!(2026-11-12 19:00 UTC); // Nov 13, 00:00 Pakistan time
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-12 18:00 UTC)),
            Warmup::NotStarted
        );
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-13 10:00 UTC)),
            Warmup::Day(1)
        );
        // 18:59 UTC on the 13th is still the 13th in Pakistan; 19:00 is the 14th.
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-13 18:59 UTC)),
            Warmup::Day(1)
        );
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-13 19:00 UTC)),
            Warmup::Day(2)
        );
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-26 10:00 UTC)),
            Warmup::Day(14)
        );
        assert_eq!(
            warmup(Some(start), false, datetime!(2026-11-26 19:00 UTC)),
            Warmup::Done
        );
        assert_eq!(
            warmup(None, true, datetime!(2026-11-12 18:00 UTC)),
            Warmup::Done
        );
        assert_eq!(cap_today(&Warmup::Day(4), 1000), 60);
        assert_eq!(
            cap_today(&Warmup::Day(14), 300),
            300,
            "never above the full cap"
        );
        assert_eq!(cap_today(&Warmup::NotStarted, 1000), 20);
        assert_eq!(
            next_midnight(datetime!(2026-11-12 18:00 UTC)),
            datetime!(2026-11-12 19:00 UTC)
        );
    }

    #[test]
    fn quiet_hours_and_phones() {
        assert!(
            send_window(datetime!(2026-11-12 03:00 UTC)).is_ok(),
            "08:00 Pakistan time"
        );
        assert_eq!(
            send_window(datetime!(2026-11-12 02:59 UTC)),
            Err(datetime!(2026-11-12 03:00 UTC))
        );
        assert_eq!(
            send_window(datetime!(2026-11-12 17:00 UTC)),
            Err(datetime!(2026-11-13 03:00 UTC)),
            "22:00"
        );
        assert_eq!(normalize_phone("+92 345 555-0977").unwrap(), "923455550977");
        assert_eq!(normalize_phone("03455550977").unwrap(), "923455550977");
        assert_eq!(normalize_phone("0092 345 5550977").unwrap(), "923455550977");
        assert!(normalize_phone("12345").is_err());
    }

    #[test]
    fn picks_primary_then_backup() {
        let now = datetime!(2026-11-12 06:00 UTC); // 11:00 in Pakistan
        let n = |label: &str, ready: bool| Candidate {
            id: Uuid::now_v7(),
            label: label.into(),
            ready,
            paused: false,
            cap: 60,
            sent_today: 0,
            quiet_hours: true,
            next_send_at: now,
        };
        let primary = n("primary", true);
        let backup = n("backup", true);
        assert_eq!(
            pick(&[primary.clone(), backup.clone()], now),
            Pick::Send(primary.id)
        );
        // Pacing on the primary waits for it rather than spilling onto the backup.
        let pacing = Candidate {
            next_send_at: now + Duration::from_secs(5),
            ..primary.clone()
        };
        assert!(matches!(
            pick(&[pacing, backup.clone()], now),
            Pick::Wait { .. }
        ));
        // A primary that can't send (down, paused, out of cap) fails over.
        let down = Candidate {
            ready: false,
            ..primary.clone()
        };
        assert_eq!(
            pick(&[down.clone(), backup.clone()], now),
            Pick::Send(backup.id)
        );
        let full = Candidate {
            sent_today: 60,
            ..primary.clone()
        };
        assert_eq!(pick(&[full, backup.clone()], now), Pick::Send(backup.id));
        // Nobody can send: wait for the soonest of the reasons.
        let night = datetime!(2026-11-12 18:00 UTC); // 23:00 in Pakistan
        match pick(
            &[
                down,
                Candidate {
                    next_send_at: night,
                    ..backup
                },
            ],
            night,
        ) {
            Pick::Wait { until, why } => {
                assert_eq!(
                    until,
                    datetime!(2026-11-12 18:02 UTC),
                    "the primary is checked again in 2 minutes"
                );
                assert!(
                    why.contains("isn't connected") && why.contains("08:00"),
                    "{why}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}
