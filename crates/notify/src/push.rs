//! Push notifications through Expo's push service: products register their app's Expo push
//! tokens per person and send with the messages API (`"channel": "push"`, `"to": "user:42"`).
//! Floor sends to every active device of the person, records Expo's ticket per device, reads
//! the receipts later, and stops using a device whose app was removed.

use std::time::Duration;

use floor::api::{MessageStatus, PushDelivery, PushToken, RegisterPushToken};
use floor_core::{Error, Result, projects};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;
use crate::messages::{self, event, status_str};

/// How floord reaches Expo.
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
    http: reqwest::Client,
}

impl Push {
    pub fn new(cfg: PushConfig) -> anyhow::Result<Self> {
        Ok(Self {
            cfg,
            http: reqwest::Client::builder()
                .user_agent("Floor/1")
                .timeout(Duration::from_secs(30))
                .build()?,
        })
    }
}

fn push(s: &NotifyState) -> Result<&Push> {
    s.push
        .as_deref()
        .ok_or_else(|| Error::conflict("push is off: floord has no notify.push settings"))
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
    if !valid_token(token) {
        return Err(Error::invalid(
            "token must be an Expo push token, like ExponentPushToken[xxxxxxxx]",
        ));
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
        "INSERT INTO notify.push_tokens (id, project_id, token, user_ref, platform, device)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (project_id, token) DO UPDATE SET user_ref = EXCLUDED.user_ref,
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
    .fetch_one(&s.db)
    .await?;
    let row: TokenRow = sqlx::query_as(
        "SELECT t.id, p.slug AS project, t.token, t.user_ref, t.platform, t.device, t.created_at,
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
        "SELECT t.id, p.slug AS project, t.token, t.user_ref, t.platform, t.device, t.created_at,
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
    push(s)?;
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
    } else if valid_token(to) {
        Ok(())
    } else {
        Err(Error::invalid(
            "to is user:<id> (the person's registered devices) or an Expo push token",
        ))
    }
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    token: String,
    device: Option<String>,
    platform: Option<String>,
    status: String,
    error: Option<String>,
}

pub(crate) async fn deliveries(s: &NotifyState, message: Uuid) -> Result<Vec<PushDelivery>> {
    let rows: Vec<DeliveryRow> = sqlx::query_as(
        "SELECT d.token, t.device, t.platform, d.status, d.error FROM notify.push_deliveries d
         LEFT JOIN notify.push_tokens t ON t.id = d.token_id
         WHERE d.message_id = $1 ORDER BY d.created_at",
    )
    .bind(message)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| PushDelivery {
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

async fn disable(s: &NotifyState, token_id: Option<Uuid>) -> Result<()> {
    if let Some(id) = token_id {
        sqlx::query(
            "UPDATE notify.push_tokens SET disabled_at = now(),
                    disabled_reason = 'The app is no longer on the device (DeviceNotRegistered)'
             WHERE id = $1 AND disabled_at IS NULL",
        )
        .bind(id)
        .execute(&s.db)
        .await?;
    }
    Ok(())
}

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

async fn post(p: &Push, path: &str, body: &Value) -> std::result::Result<Value, (bool, String)> {
    let mut req = p
        .http
        .post(format!("{}{path}", p.cfg.expo_url.trim_end_matches('/')))
        .header("accept", "application/json")
        .json(body);
    if let Some(t) = &p.cfg.access_token {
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

async fn attempt(s: &NotifyState, p: &Push, m: &Pending) -> Result<Outcome> {
    // The devices: the person's active tokens, or the one token given.
    let targets: Vec<(Option<Uuid>, String)> = match m.to_addr.strip_prefix("user:") {
        Some(user) => sqlx::query_as(
            "SELECT id, token FROM notify.push_tokens
             WHERE project_id = $1 AND user_ref = $2 AND disabled_at IS NULL ORDER BY last_seen_at DESC",
        )
        .bind(m.project_id)
        .bind(user)
        .fetch_all(&s.db)
        .await?
        .into_iter()
        .map(|(id, token): (Uuid, String)| (Some(id), token))
        .collect(),
        None => {
            let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM notify.push_tokens WHERE project_id = $1 AND token = $2")
                .bind(m.project_id)
                .bind(&m.to_addr)
                .fetch_optional(&s.db)
                .await?;
            vec![(id, m.to_addr.clone())]
        }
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
    let mut ok = 0;
    let mut errors = Vec::new();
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
        let tickets: Tickets = match post(p, "/--/api/v2/push/send", &Value::Array(batch)).await {
            Ok(v) => serde_json::from_value(v)
                .map_err(|e| Error::Internal(anyhow::anyhow!("Expo's answer: {e}")))?,
            Err((true, why)) if ok == 0 => return Ok(Outcome::Retry(why)),
            Err((_, why)) => {
                errors.push(why);
                continue;
            }
        };
        if let Some(e) = tickets.errors.first() {
            errors.push(
                e["message"]
                    .as_str()
                    .unwrap_or("Expo refused the request")
                    .to_owned(),
            );
        }
        for ((token_id, token), ticket) in chunk.iter().zip(tickets.data) {
            let failed = ticket.status != "ok";
            let error = failed.then(|| reason(&ticket.message, &ticket.details));
            sqlx::query(
                "INSERT INTO notify.push_deliveries (id, message_id, token_id, token, ticket_id, status, error)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(Uuid::now_v7())
            .bind(m.id)
            .bind(token_id)
            .bind(token)
            .bind(&ticket.id)
            .bind(if failed { "failed" } else { "sent" })
            .bind(&error)
            .execute(&s.db)
            .await?;
            if failed {
                if not_registered(&ticket.details) {
                    disable(s, *token_id).await?;
                }
                errors.push(error.unwrap_or_default());
            } else {
                ok += 1;
            }
        }
    }
    let total = targets.len();
    if ok == 0 {
        let why = errors
            .first()
            .cloned()
            .unwrap_or_else(|| "Expo took none of it".into());
        fail(s, m.id, &why).await?;
    } else {
        let note = if errors.is_empty() {
            format!(
                "Expo took it for {ok} device{}",
                if ok == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "Expo took it for {ok} of {total} devices; {}",
                errors.join("; ")
            )
        };
        sqlx::query(
            "UPDATE notify.messages SET status = 'sent', next_attempt_at = NULL, error = NULL,
                    sent_at = now(), attempts = attempts + 1, events = events || $2, updated_at = now()
             WHERE id = $1",
        )
        .bind(m.id)
        .bind(Json(event(MessageStatus::Sent, Some(note))))
        .execute(&s.db)
        .await?;
        messages::finish(s, m.id).await?;
    }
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

/// Hand due push messages to Expo.
pub async fn run_due(s: &NotifyState) -> Result<usize> {
    let Some(p) = s.push.as_deref() else {
        return Ok(0);
    };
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
        let outcome = match attempt(s, p, &m).await {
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

/// Ask Expo what Apple and Google said about tickets old enough to have a receipt.
pub async fn check_receipts(s: &NotifyState) -> Result<usize> {
    let Some(p) = s.push.as_deref() else {
        return Ok(0);
    };
    let pending: Vec<(Uuid, Uuid, Option<Uuid>, String)> = sqlx::query_as(
        "SELECT id, message_id, token_id, ticket_id FROM notify.push_deliveries
         WHERE status = 'sent' AND ticket_id IS NOT NULL
           AND created_at <= now() - make_interval(secs => $1)
           AND created_at > now() - interval '1 day'
         ORDER BY created_at LIMIT 1000",
    )
    .bind(p.cfg.receipt_after.as_secs_f64())
    .fetch_all(&s.db)
    .await?;
    if pending.is_empty() {
        return Ok(0);
    }
    let ids: Vec<&str> = pending.iter().map(|(_, _, _, t)| t.as_str()).collect();
    let v = match post(p, "/--/api/v2/push/getReceipts", &json!({ "ids": ids })).await {
        Ok(v) => v,
        Err((_, why)) => {
            tracing::warn!(error = %why, "reading Expo push receipts failed");
            return Ok(0);
        }
    };
    let receipts: std::collections::HashMap<String, Receipt> =
        serde_json::from_value(v["data"].clone()).unwrap_or_default();
    let mut touched = std::collections::HashSet::new();
    for (id, message, token_id, ticket) in &pending {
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
            disable(s, *token_id).await?;
        }
        touched.insert(*message);
    }
    for message in &touched {
        settle(s, *message).await?;
    }
    Ok(touched.len())
}

/// A message is delivered once any device's receipt is; failed when every device failed.
async fn settle(s: &NotifyState, id: Uuid) -> Result<()> {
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
        return Ok(());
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
    messages::finish(s, id).await
}

pub(crate) fn spawn(s: NotifyState) {
    if s.push.is_none() {
        tracing::info!("notify.push not set: push notifications are off");
        return;
    }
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
