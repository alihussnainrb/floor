//! Push notifications: products register their app's push tokens per person (Expo tokens, or
//! Firebase and Apple device tokens) and send with the messages API (`"channel": "push"`,
//! `"to": "user:42"`). Floor sends to every active device of the person through the provider for
//! its token's service, the project's own or, for Expo, Floor's; it records each device's result,
//! reads Expo's receipts later, and stops using a device whose app was removed.

use std::time::Duration;

use floor::api::{MessageStatus, PushDelivery, PushKind, PushToken, RegisterPushToken};
use floor_core::{Error, Result, projects};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;
use crate::drivers::{self, Failure};
use crate::messages::{self, event, status_str};
use crate::providers::{self, Provider};

/// Floor's own Expo access, for projects without an Expo provider.
#[derive(Debug, Clone)]
pub struct PushConfig {
    /// `https://exp.host` (tests point it at a fake).
    pub expo_url: String,
    /// Expo's access token, when the Expo project requires one ("enhanced security").
    pub access_token: Option<String>,
    /// How long to wait before asking Expo for receipts (Expo suggests about 15 minutes).
    pub receipt_after: Duration,
}

impl Default for PushConfig {
    fn default() -> Self {
        Self {
            expo_url: "https://exp.host".into(),
            access_token: None,
            receipt_after: Duration::from_secs(15 * 60),
        }
    }
}

pub(crate) struct Push {
    pub cfg: PushConfig,
}

impl Push {
    pub fn new(cfg: PushConfig) -> anyhow::Result<Self> {
        Ok(Self { cfg })
    }
}

/// Where Expo is and the access token to use: a project's Expo provider's, or Floor's own.
struct Expo {
    url: String,
    token: Option<String>,
    provider: Option<Uuid>,
}

fn expo(s: &NotifyState, provider: Option<&Provider>) -> Option<Expo> {
    let url = s
        .push
        .as_ref()
        .map_or_else(|| "https://exp.host".to_owned(), |p| p.cfg.expo_url.clone());
    match provider {
        Some(p) => Some(Expo {
            url,
            token: Some(p.secret("access_token")).filter(|t| !t.is_empty()),
            provider: Some(p.id),
        }),
        None => s.push.as_ref().map(|p| Expo {
            url,
            token: p.cfg.access_token.clone(),
            provider: None,
        }),
    }
}

fn kind_str(k: PushKind) -> &'static str {
    match k {
        PushKind::Expo => "expo",
        PushKind::Fcm => "fcm",
        PushKind::Apns => "apns",
    }
}

fn kind_of(s: &str) -> PushKind {
    match s {
        "fcm" => PushKind::Fcm,
        "apns" => PushKind::Apns,
        _ => PushKind::Expo,
    }
}

/// `ExponentPushToken[…]` or `ExpoPushToken[…]`.
pub fn valid_token(token: &str) -> bool {
    let inner = token
        .strip_prefix("ExponentPushToken[")
        .or_else(|| token.strip_prefix("ExpoPushToken["))
        .and_then(|r| r.strip_suffix(']'));
    inner.is_some_and(|i| {
        !i.is_empty()
            && i.len() <= 200
            && i.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

// --- tokens ----------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct TokenRow {
    id: Uuid,
    project: String,
    token: String,
    kind: String,
    user_ref: String,
    platform: Option<String>,
    device: String,
    created_at: OffsetDateTime,
    last_seen_at: OffsetDateTime,
    disabled_at: Option<OffsetDateTime>,
    disabled_reason: Option<String>,
}

impl From<TokenRow> for PushToken {
    fn from(r: TokenRow) -> Self {
        Self {
            id: r.id,
            project: r.project,
            token: r.token,
            kind: kind_of(&r.kind),
            user: r.user_ref,
            platform: r.platform,
            device: r.device,
            created_at: r.created_at,
            last_seen_at: r.last_seen_at,
            disabled_at: r.disabled_at,
            disabled_reason: r.disabled_reason,
        }
    }
}

/// Register (or refresh) a device. An app reinstalled on a device gets the token back in use.
pub async fn register(s: &NotifyState, slug: &str, input: RegisterPushToken) -> Result<PushToken> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let token = input.token.trim();
    let kind = match input.kind {
        Some(k) => k,
        None if valid_token(token) => PushKind::Expo,
        None => {
            return Err(Error::invalid(
                "kind is fcm or apns for a Firebase or Apple device token (Expo tokens, \
                 ExponentPushToken[…], need none)",
            ));
        }
    };
    if !drivers::valid_device_token(kind, token) {
        return Err(Error::invalid(match kind {
            PushKind::Expo => "token must be an Expo push token, like ExponentPushToken[xxxxxxxx]",
            PushKind::Fcm => "token must be a Firebase registration token",
            PushKind::Apns => "token must be an Apple device token (64 hex characters)",
        }));
    }
    let user = input.user.trim();
    if user.is_empty() || user.chars().count() > 200 {
        return Err(Error::invalid(
            "user is the product's id for the person (1 to 200 characters)",
        ));
    }
    if let Some(p) = &input.platform
        && !["ios", "android", "web"].contains(&p.as_str())
    {
        return Err(Error::invalid("platform must be ios, android or web"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO notify.push_tokens (id, project_id, token, user_ref, platform, device, kind)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (project_id, token) DO UPDATE SET user_ref = EXCLUDED.user_ref,
             kind = EXCLUDED.kind,
             platform = coalesce(EXCLUDED.platform, notify.push_tokens.platform),
             device = CASE WHEN EXCLUDED.device = '' THEN notify.push_tokens.device ELSE EXCLUDED.device END,
             last_seen_at = now(), disabled_at = NULL, disabled_reason = NULL
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(token)
    .bind(user)
    .bind(&input.platform)
    .bind(input.device.trim().chars().take(100).collect::<String>())
    .bind(kind_str(kind))
    .fetch_one(&s.db)
    .await?;
    let row: TokenRow = sqlx::query_as(
        "SELECT t.id, p.slug AS project, t.token, t.kind, t.user_ref, t.platform, t.device, t.created_at,
                t.last_seen_at, t.disabled_at, t.disabled_reason
         FROM notify.push_tokens t JOIN core.projects p ON p.id = t.project_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    Ok(row.into())
}

pub async fn tokens(s: &NotifyState, slug: &str, user: Option<&str>) -> Result<Vec<PushToken>> {
    projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<TokenRow> = sqlx::query_as(
        "SELECT t.id, p.slug AS project, t.token, t.kind, t.user_ref, t.platform, t.device, t.created_at,
                t.last_seen_at, t.disabled_at, t.disabled_reason
         FROM notify.push_tokens t JOIN core.projects p ON p.id = t.project_id
         WHERE p.slug = $1 AND ($2::text IS NULL OR t.user_ref = $2)
         ORDER BY t.user_ref, t.last_seen_at DESC",
    )
    .bind(slug)
    .bind(user)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Forget a device (the person signed out of the app on it).
pub async fn unregister(s: &NotifyState, slug: &str, token: &str) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM notify.push_tokens t USING core.projects p
         WHERE p.id = t.project_id AND p.slug = $1 AND t.token = $2",
    )
    .bind(slug)
    .bind(token)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such push token in this project"));
    }
    Ok(())
}

/// Whether `to` (`user:<id>` or a token) has a device to send to; checked when queueing.
pub(crate) async fn check_recipient(s: &NotifyState, project_id: Uuid, to: &str) -> Result<()> {
    if let Some(user) = to.strip_prefix("user:") {
        let any: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM notify.push_tokens
                            WHERE project_id = $1 AND user_ref = $2 AND disabled_at IS NULL)",
        )
        .bind(project_id)
        .bind(user)
        .fetch_one(&s.db)
        .await?;
        if !any {
            return Err(Error::invalid(format!(
                "user {user:?} has no registered device"
            )));
        }
        Ok(())
    } else if valid_token(to) || registered(s, project_id, to).await?.is_some() {
        Ok(())
    } else {
        Err(Error::invalid(
            "to is user:<id> (the person's registered devices), an Expo push token, or a \
             registered Firebase or Apple token",
        ))
    }
}

/// A token registered in the project: its id and service.
async fn registered(
    s: &NotifyState,
    project_id: Uuid,
    token: &str,
) -> Result<Option<(Uuid, String)>> {
    Ok(sqlx::query_as(
        "SELECT id, kind FROM notify.push_tokens WHERE project_id = $1 AND token = $2",
    )
    .bind(project_id)
    .bind(token)
    .fetch_optional(&s.db)
    .await?)
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    token: String,
    kind: Option<String>,
    device: Option<String>,
    platform: Option<String>,
    status: String,
    error: Option<String>,
}

pub(crate) async fn deliveries(s: &NotifyState, message: Uuid) -> Result<Vec<PushDelivery>> {
    let rows: Vec<DeliveryRow> = sqlx::query_as(
        "SELECT d.token, t.kind, t.device, t.platform, d.status, d.error FROM notify.push_deliveries d
         LEFT JOIN notify.push_tokens t ON t.id = d.token_id
         WHERE d.message_id = $1 ORDER BY d.created_at",
    )
    .bind(message)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| PushDelivery {
            kind: r.kind.as_deref().map_or(PushKind::Expo, kind_of),
            token: r.token,
            device: r.device.unwrap_or_default(),
            platform: r.platform,
            status: r.status,
            error: r.error,
        })
        .collect())
}

// --- sending ---------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Ticket {
    status: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    details: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct Tickets {
    #[serde(default)]
    data: Vec<Ticket>,
    #[serde(default)]
    errors: Vec<Value>,
}

/// Expo's error code (`DeviceNotRegistered`, `MessageTooBig`, …) and message.
fn reason(message: &Option<String>, details: &Option<Value>) -> String {
    let code = details
        .as_ref()
        .and_then(|d| d["error"].as_str())
        .unwrap_or("error");
    match message {
        Some(m) => format!("{code}: {m}"),
        None => code.to_owned(),
    }
}

fn not_registered(details: &Option<Value>) -> bool {
    details.as_ref().and_then(|d| d["error"].as_str()) == Some("DeviceNotRegistered")
}

async fn disable(s: &NotifyState, token_id: Option<Uuid>, why: &str) -> Result<()> {
    if let Some(id) = token_id {
        sqlx::query(
            "UPDATE notify.push_tokens SET disabled_at = now(), disabled_reason = $2
             WHERE id = $1 AND disabled_at IS NULL",
        )
        .bind(id)
        .bind(why.chars().take(300).collect::<String>())
        .execute(&s.db)
        .await?;
    }
    Ok(())
}

const NOT_ON_DEVICE: &str = "The app is no longer on the device";

#[derive(sqlx::FromRow)]
struct Pending {
    id: Uuid,
    project_id: Option<Uuid>,
    to_addr: String,
    subject: Option<String>,
    body_text: String,
    data: Option<Json<Value>>,
    attempts: i32,
}

enum Outcome {
    Done,
    Retry(String),
}

async fn post(
    s: &NotifyState,
    e: &Expo,
    path: &str,
    body: &Value,
) -> std::result::Result<Value, (bool, String)> {
    let mut req = s
        .http
        .post(format!("{}{path}", e.url.trim_end_matches('/')))
        .header("accept", "application/json")
        .json(body);
    if let Some(t) = &e.token {
        req = req.bearer_auth(t);
    }
    let res = req
        .send()
        .await
        .map_err(|e| (true, format!("couldn't reach Expo: {e}")))?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let why = v["errors"][0]["message"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("HTTP {status}"));
        // 429 and server trouble are worth retrying; anything else is the request itself.
        return Err((
            status.as_u16() == 429 || status.is_server_error(),
            format!("Expo answered {}: {why}", status.as_u16()),
        ));
    }
    Ok(v)
}

/// One device's result.
#[allow(clippy::too_many_arguments)]
async fn delivered(
    s: &NotifyState,
    message: Uuid,
    token_id: Option<Uuid>,
    token: &str,
    provider: Option<Uuid>,
    ticket: Option<&str>,
    status: &str,
    error: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO notify.push_deliveries
            (id, message_id, token_id, token, ticket_id, status, error, provider_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(message)
    .bind(token_id)
    .bind(token)
    .bind(ticket)
    .bind(status)
    .bind(error)
    .bind(provider)
    .execute(&s.db)
    .await?;
    Ok(())
}

/// Tallies of one send.
#[derive(Default)]
struct Tally {
    ok: usize,
    errors: Vec<String>,
    /// Failures another try could get past.
    transient: Vec<String>,
}

async fn through_expo(
    s: &NotifyState,
    e: &Expo,
    m: &Pending,
    targets: &[(Option<Uuid>, String)],
    t: &mut Tally,
) -> Result<()> {
    for chunk in targets.chunks(100) {
        let batch: Vec<Value> = chunk
            .iter()
            .map(|(_, token)| {
                let mut msg = json!({ "to": token, "body": m.body_text, "sound": "default" });
                if let Some(title) = &m.subject {
                    msg["title"] = json!(title);
                }
                if let Some(d) = &m.data {
                    msg["data"] = d.0.clone();
                }
                msg
            })
            .collect();
        let tickets: Tickets = match post(s, e, "/--/api/v2/push/send", &Value::Array(batch)).await
        {
            Ok(v) => serde_json::from_value(v)
                .map_err(|e| Error::Internal(anyhow::anyhow!("Expo's answer: {e}")))?,
            Err((true, why)) => {
                t.transient.push(why);
                continue;
            }
            Err((_, why)) => {
                t.errors.push(why);
                continue;
            }
        };
        if let Some(err) = tickets.errors.first() {
            t.errors.push(
                err["message"]
                    .as_str()
                    .unwrap_or("Expo refused the request")
                    .to_owned(),
            );
        }
        for ((token_id, token), ticket) in chunk.iter().zip(tickets.data) {
            let failed = ticket.status != "ok";
            let error = failed.then(|| reason(&ticket.message, &ticket.details));
            delivered(
                s,
                m.id,
                *token_id,
                token,
                e.provider,
                ticket.id.as_deref(),
                if failed { "failed" } else { "sent" },
                error.as_deref(),
            )
            .await?;
            if failed {
                if not_registered(&ticket.details) {
                    disable(
                        s,
                        *token_id,
                        &format!("{NOT_ON_DEVICE} (DeviceNotRegistered)"),
                    )
                    .await?;
                }
                t.errors.push(error.unwrap_or_default());
            } else {
                t.ok += 1;
            }
        }
    }
    Ok(())
}

async fn through_device_service(
    s: &NotifyState,
    p: &Provider,
    m: &Pending,
    targets: &[(Option<Uuid>, String)],
    t: &mut Tally,
) -> Result<()> {
    for (token_id, token) in targets {
        let push = drivers::Push {
            token,
            title: m.subject.as_deref(),
            body: &m.body_text,
            data: m.data.as_ref().map(|d| &d.0),
        };
        let sent = if p.kind == floor::api::ProviderKind::Apns {
            drivers::send_apns(s, p, &push).await
        } else {
            drivers::send_fcm(s, p, &push).await
        };
        match sent {
            // Apple and Google have it: as far as Floor can know, delivered.
            Ok(a) => {
                delivered(
                    s,
                    m.id,
                    *token_id,
                    token,
                    Some(p.id),
                    a.reference.as_deref(),
                    "delivered",
                    None,
                )
                .await?;
                t.ok += 1;
            }
            Err(Failure::Transient(why)) => t.transient.push(why),
            Err(f) => {
                let why = f.why().to_owned();
                delivered(
                    s,
                    m.id,
                    *token_id,
                    token,
                    Some(p.id),
                    None,
                    "failed",
                    Some(&why),
                )
                .await?;
                if matches!(f, Failure::Gone(_)) {
                    disable(s, *token_id, &format!("{NOT_ON_DEVICE} ({why})")).await?;
                }
                t.errors.push(why);
            }
        }
    }
    Ok(())
}

/// Send `m` to its devices. `only`: through this provider alone (a test).
async fn attempt(s: &NotifyState, m: &Pending, only: Option<&Provider>) -> Result<Outcome> {
    let Some(project_id) = m.project_id else {
        fail(s, m.id, "push is for a project's devices").await?;
        return Ok(Outcome::Done);
    };
    // The devices: the person's active tokens, or the one token given.
    let targets: Vec<(Option<Uuid>, String, PushKind)> = match m.to_addr.strip_prefix("user:") {
        Some(user) => sqlx::query_as(
            "SELECT id, token, kind FROM notify.push_tokens
             WHERE project_id = $1 AND user_ref = $2 AND disabled_at IS NULL ORDER BY last_seen_at DESC",
        )
        .bind(project_id)
        .bind(user)
        .fetch_all(&s.db)
        .await?
        .into_iter()
        .map(|(id, token, kind): (Uuid, String, String)| (Some(id), token, kind_of(&kind)))
        .collect(),
        None => match registered(s, project_id, &m.to_addr).await? {
            Some((id, kind)) => vec![(Some(id), m.to_addr.clone(), kind_of(&kind))],
            None => vec![(None, m.to_addr.clone(), PushKind::Expo)],
        },
    };
    if targets.is_empty() {
        fail(
            s,
            m.id,
            "no active device for this person (every app was removed or signed out)",
        )
        .await?;
        return Ok(Outcome::Done);
    }
    let routes = match only {
        Some(p) => p
            .kind
            .push_kind()
            .map(|k| (k, p.clone()))
            .into_iter()
            .collect(),
        None => providers::push_routes(s, project_id).await?,
    };
    let mut t = Tally::default();
    for kind in [PushKind::Expo, PushKind::Fcm, PushKind::Apns] {
        let these: Vec<(Option<Uuid>, String)> = targets
            .iter()
            .filter(|(_, _, k)| *k == kind)
            .map(|(id, token, _)| (*id, token.clone()))
            .collect();
        if these.is_empty() {
            continue;
        }
        let provider = routes.get(&kind);
        if only.is_some() && provider.is_none() {
            continue;
        }
        match kind {
            PushKind::Expo => match expo(s, provider) {
                Some(e) => through_expo(s, &e, m, &these, &mut t).await?,
                None => t
                    .errors
                    .push("no Expo provider: add one under Messages → Providers".to_owned()),
            },
            _ => match provider {
                Some(p) => through_device_service(s, p, m, &these, &mut t).await?,
                None => t.errors.push(format!(
                    "no {} provider for {} device{}: add one under Messages → Providers",
                    if kind == PushKind::Fcm {
                        "Firebase"
                    } else {
                        "Apple"
                    },
                    these.len(),
                    if these.len() == 1 { "" } else { "s" }
                )),
            },
        }
    }
    let total = targets.len();
    if t.ok == 0 {
        if !t.transient.is_empty() && only.is_none() {
            return Ok(Outcome::Retry(t.transient.join("; ")));
        }
        let mut all = t.errors;
        all.extend(t.transient);
        let why = all
            .first()
            .cloned()
            .unwrap_or_else(|| "no device took it".into());
        fail(s, m.id, &why).await?;
        return Ok(Outcome::Done);
    }
    let mut problems = t.errors;
    problems.extend(t.transient);
    let note = if problems.is_empty() {
        format!(
            "sent to {} device{}",
            t.ok,
            if t.ok == 1 { "" } else { "s" }
        )
    } else {
        format!(
            "sent to {} of {total} devices; {}",
            t.ok,
            problems.join("; ")
        )
    };
    sqlx::query(
        "UPDATE notify.messages SET status = 'sent', next_attempt_at = NULL, error = NULL,
                provider_id = $3, sent_at = now(), attempts = attempts + 1, events = events || $2,
                updated_at = now()
         WHERE id = $1",
    )
    .bind(m.id)
    .bind(Json(event(MessageStatus::Sent, Some(note))))
    .bind(only.map(|p| p.id))
    .execute(&s.db)
    .await?;
    // Firebase and Apple devices are delivered already; Expo's wait for receipts.
    settle(s, m.id).await?;
    messages::finish(s, m.id).await?;
    Ok(Outcome::Done)
}

async fn fail(s: &NotifyState, id: Uuid, why: &str) -> Result<()> {
    sqlx::query(
        "UPDATE notify.messages SET status = 'failed', next_attempt_at = NULL, error = $2,
                attempts = attempts + 1, events = events || $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(why.chars().take(500).collect::<String>())
    .bind(Json(event(
        MessageStatus::Failed,
        Some(why.chars().take(500).collect()),
    )))
    .execute(&s.db)
    .await?;
    messages::finish(s, id).await
}

const BACKOFF: [u64; 5] = [60, 300, 900, 3600, 10_800];

async fn pending(s: &NotifyState, id: Uuid) -> Result<Pending> {
    Ok(sqlx::query_as(
        "SELECT id, project_id, to_addr, subject, body_text, data, attempts FROM notify.messages
         WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?)
}

/// Send a push message now (a provider's test), through `only` when given.
pub(crate) async fn send_now(s: &NotifyState, id: Uuid, only: Option<&Provider>) -> Result<()> {
    let m = pending(s, id).await?;
    if let Outcome::Retry(why) = attempt(s, &m, only).await? {
        fail(s, id, &why).await?;
    }
    Ok(())
}

/// Hand due push messages to their providers.
pub async fn run_due(s: &NotifyState) -> Result<usize> {
    let due: Vec<Pending> = sqlx::query_as(
        "UPDATE notify.messages m SET status = 'sending', updated_at = now()
         FROM (SELECT id FROM notify.messages
               WHERE status = 'queued' AND channel = 'push' AND next_attempt_at <= now()
               ORDER BY next_attempt_at LIMIT 20 FOR UPDATE SKIP LOCKED) due
         WHERE m.id = due.id
         RETURNING m.id, m.project_id, m.to_addr, m.subject, m.body_text, m.data, m.attempts",
    )
    .fetch_all(&s.db)
    .await?;
    let n = due.len();
    for m in due {
        let outcome = match attempt(s, &m, None).await {
            Ok(o) => o,
            Err(e) => Outcome::Retry(e.to_string()),
        };
        if let Outcome::Retry(why) = outcome {
            let attempt_no = m.attempts + 1;
            if attempt_no >= messages::MAX_ATTEMPTS {
                // One message's trouble mustn't strand the others claimed with it.
                if let Err(e) = fail(
                    s,
                    m.id,
                    &format!("gave up after {attempt_no} attempts: {why}"),
                )
                .await
                {
                    tracing::warn!(message = %m.id, error = %e, "recording a failed push failed");
                }
                continue;
            }
            let wait = BACKOFF[usize::try_from(attempt_no - 1)
                .unwrap_or(0)
                .min(BACKOFF.len() - 1)];
            if let Err(e) = sqlx::query(
                "UPDATE notify.messages SET status = 'queued', attempts = attempts + 1,
                        next_attempt_at = now() + make_interval(secs => $2), error = $3, updated_at = now()
                 WHERE id = $1",
            )
            .bind(m.id)
            .bind(wait as f64)
            .bind(why.chars().take(500).collect::<String>())
            .execute(&s.db)
            .await
            {
                tracing::warn!(message = %m.id, error = %e, "re-queueing a push failed");
            }
        }
    }
    Ok(n)
}

// --- receipts --------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Receipt {
    status: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    details: Option<Value>,
}

/// Ask Expo what Apple and Google said about tickets old enough to have a receipt, with the
/// access token each ticket was sent with.
pub async fn check_receipts(s: &NotifyState) -> Result<usize> {
    let after = s
        .push
        .as_ref()
        .map_or(15.0 * 60.0, |p| p.cfg.receipt_after.as_secs_f64());
    // id, message, token, ticket, provider.
    type Pending = (Uuid, Uuid, Option<Uuid>, String, Option<Uuid>);
    let pending: Vec<Pending> = sqlx::query_as(
        "SELECT id, message_id, token_id, ticket_id, provider_id FROM notify.push_deliveries
         WHERE status = 'sent' AND ticket_id IS NOT NULL
           AND created_at <= now() - make_interval(secs => $1)
           AND created_at > now() - interval '1 day'
         ORDER BY created_at LIMIT 1000",
    )
    .bind(after)
    .fetch_all(&s.db)
    .await?;
    let mut by_provider: std::collections::HashMap<Option<Uuid>, Vec<_>> = Default::default();
    for p in pending {
        by_provider.entry(p.4).or_default().push(p);
    }
    let mut touched = std::collections::HashSet::new();
    for (provider, rows) in by_provider {
        let provider = match provider {
            Some(id) => match providers::by_id(s, id).await? {
                Some(p) => Some(p),
                None => continue,
            },
            None => None,
        };
        let Some(e) = expo(s, provider.as_ref()) else {
            continue;
        };
        let ids: Vec<&str> = rows.iter().map(|r| r.3.as_str()).collect();
        let v = match post(s, &e, "/--/api/v2/push/getReceipts", &json!({ "ids": ids })).await {
            Ok(v) => v,
            Err((_, why)) => {
                tracing::warn!(error = %why, "reading Expo push receipts failed");
                continue;
            }
        };
        let receipts: std::collections::HashMap<String, Receipt> =
            serde_json::from_value(v["data"].clone()).unwrap_or_default();
        for (id, message, token_id, ticket, _) in &rows {
            let Some(r) = receipts.get(ticket) else {
                continue;
            };
            let ok = r.status == "ok";
            sqlx::query("UPDATE notify.push_deliveries SET status = $2, error = $3, receipt_at = now() WHERE id = $1")
                .bind(id)
                .bind(if ok { "delivered" } else { "failed" })
                .bind((!ok).then(|| reason(&r.message, &r.details)))
                .execute(&s.db)
                .await?;
            if !ok && not_registered(&r.details) {
                disable(
                    s,
                    *token_id,
                    &format!("{NOT_ON_DEVICE} (DeviceNotRegistered)"),
                )
                .await?;
            }
            touched.insert(*message);
        }
    }
    for message in &touched {
        if settle(s, *message).await? {
            messages::finish(s, *message).await?;
        }
    }
    Ok(touched.len())
}

/// A message is delivered once any device's receipt is; failed when every device failed.
/// Whether the status changed.
async fn settle(s: &NotifyState, id: Uuid) -> Result<bool> {
    let (current, delivered, failed, total): (String, i64, i64, i64) = sqlx::query_as(
        "SELECT m.status,
                count(*) FILTER (WHERE d.status = 'delivered'),
                count(*) FILTER (WHERE d.status = 'failed'),
                count(d.id)
         FROM notify.messages m LEFT JOIN notify.push_deliveries d ON d.message_id = m.id
         WHERE m.id = $1 GROUP BY m.status",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    let next = if delivered > 0 && current == "sent" {
        Some((
            MessageStatus::Delivered,
            format!("Apple or Google took it for {delivered} of {total} devices"),
        ))
    } else if failed == total && total > 0 && current == "sent" {
        Some((
            MessageStatus::Failed,
            "every device's receipt failed".to_owned(),
        ))
    } else {
        None
    };
    let Some((st, note)) = next else {
        return Ok(false);
    };
    sqlx::query(
        "UPDATE notify.messages SET status = $2, error = CASE WHEN $2 = 'failed' THEN $3 ELSE error END,
                events = events || $4, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(status_str(st))
    .bind(&note)
    .bind(Json(event(st, Some(note.clone()))))
    .execute(&s.db)
    .await?;
    Ok(true)
}

pub(crate) fn spawn(s: NotifyState) {
    let sender = s.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = run_due(&sender).await {
                tracing::warn!(error = %e, "sending push notifications failed");
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), sender.push_wake.notified()).await;
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(e) = check_receipts(&s).await {
                tracing::warn!(error = %e, "checking push receipts failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_reasons() {
        assert!(valid_token("ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]"));
        assert!(valid_token("ExpoPushToken[abc-DEF_123]"));
        assert!(!valid_token("ExponentPushToken[]"));
        assert!(!valid_token("fcm-token"));
        assert!(!valid_token("ExponentPushToken[a b]"));
        let details = Some(json!({ "error": "DeviceNotRegistered" }));
        assert!(not_registered(&details));
        assert_eq!(
            reason(
                &Some(
                    "\"ExponentPushToken[x]\" is not a registered push notification recipient"
                        .into()
                ),
                &details
            ),
            "DeviceNotRegistered: \"ExponentPushToken[x]\" is not a registered push notification recipient"
        );
    }
}
