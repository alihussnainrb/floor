//! WhatsApp numbers on Meta's WhatsApp Business Platform (the Cloud API, through the Graph API):
//! checking a number against Meta, sending text and approved templates, Meta's webhook (its GET
//! challenge, the `X-Hub-Signature-256` check, delivery statuses and the messages that come in),
//! and the images and documents people send, kept through [`crate::media`].
//!
//! Each number is one of the project's providers (kind `whatsapp_cloud`, channel `whatsapp`): its
//! name is the number's label and its role says whether it's the main number, the backup or off.
//! Its settings are Meta's phone number id and business account id and the webhook's verify
//! token; its permanent access token and the Meta app's secret are sealed. What Meta last said
//! about the number is in `notify.wa_cloud`.
//!
//! Sending goes through the messages queue like SMS (idempotency keys, retries, failover to the
//! backup); this module holds the Graph calls and what Meta's error codes mean.

use std::collections::HashMap;
use std::time::Duration;

use floor::api::{MessageStatus, NumberStatus, WhatsappNumber};
use floor_core::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value, json};
use sha2::Sha256;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::drivers::{Accepted, Failure};
use crate::messages::{self, event, status_str};
use crate::providers::{self, Provider};
use crate::{NotifyState, media};

/// Where floord reaches Meta's Graph API, and how Meta reaches floord.
#[derive(Debug, Clone)]
pub struct WhatsappConfig {
    /// `https://graph.facebook.com`; tests point it at a fake.
    pub graph_url: String,
    /// The Graph API version, e.g. `v26.0`.
    pub graph_version: String,
    /// floord's public address (`server.public_url`), for the webhook URL shown to people.
    pub public_url: String,
}

impl Default for WhatsappConfig {
    fn default() -> Self {
        Self {
            graph_url: "https://graph.facebook.com".into(),
            graph_version: "v26.0".into(),
            public_url: String::new(),
        }
    }
}

fn graph(s: &NotifyState, path: &str) -> String {
    format!(
        "{}/{}/{}",
        s.whatsapp.graph_url.trim_end_matches('/'),
        s.whatsapp.graph_version,
        path.trim_start_matches('/')
    )
}

/// The webhook URL of a number, to paste into the Meta app.
pub fn webhook_url(s: &NotifyState, id: Uuid) -> String {
    format!(
        "{}/v1/whatsapp/webhook/{id}",
        s.whatsapp.public_url.trim_end_matches('/')
    )
}

// --- the Graph API ---------------------------------------------------------------------------

/// What went wrong talking to Meta. Never holds the access token.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphError {
    /// The HTTP status; None when Meta couldn't be reached.
    pub status: Option<u16>,
    /// Meta's error code (`error.code`), e.g. 131047.
    pub code: Option<i64>,
    pub message: String,
    /// `error.error_data.details`, Meta's explanation when there is one.
    pub details: Option<String>,
}

impl GraphError {
    fn unreachable(e: reqwest::Error) -> Self {
        // Without the URL: people read this on the provider's page, and it says nothing to them.
        // With the cause: reqwest's own text is only "error sending request".
        let why = anyhow::Error::from(e.without_url());
        Self {
            status: None,
            code: None,
            message: format!("couldn't reach Meta's Graph API: {why:#}"),
            details: None,
        }
    }

    /// Meta's words for it, the code and the details.
    pub fn describe(&self) -> String {
        let mut out = self.message.clone();
        if let Some(d) = self
            .details
            .as_deref()
            .filter(|d| !d.is_empty() && *d != out)
        {
            out.push_str(": ");
            out.push_str(d);
        }
        if let Some(c) = self.code {
            out.push_str(&format!(" (code {c})"));
        }
        out
    }
}

/// Take any trace of `secret` out of a text that is going to a log or the message log.
fn redact(text: &str, secret: &str) -> String {
    if secret.len() >= 8 {
        text.replace(secret, "[redacted]")
    } else {
        text.to_owned()
    }
}

/// Meta's error object, from a failed call's body.
fn graph_error(status: u16, body: &str, token: &str) -> GraphError {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    let message = e["error_user_msg"]
        .as_str()
        .or_else(|| e["message"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Meta answered {status}"));
    GraphError {
        status: Some(status),
        code: e["code"].as_i64(),
        message: redact(&message.chars().take(300).collect::<String>(), token),
        details: e["error_data"]["details"]
            .as_str()
            .map(|d| redact(&d.chars().take(300).collect::<String>(), token)),
    }
}

async fn call(token: &str, req: reqwest::RequestBuilder) -> std::result::Result<Value, GraphError> {
    let res = req
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| GraphError::unreachable(e))?;
    let status = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        Ok(serde_json::from_str(&body).unwrap_or(Value::Null))
    } else {
        Err(graph_error(status, &body, token))
    }
}

// --- what Meta's error codes mean ------------------------------------------------------------

/// A sentence for a Meta error, saying what to do about it where that's clear.
pub fn explain(e: &GraphError) -> String {
    let said = e.describe();
    let what = match e.code {
        Some(131047) => {
            "more than 24 hours have passed since this person last messaged the number, so \
             WhatsApp only takes an approved template now: send a `template` instead of text"
        }
        Some(131026) => {
            "WhatsApp couldn't deliver it: the number may not be on WhatsApp, or the person \
             hasn't accepted WhatsApp's latest terms"
        }
        Some(131049) => {
            "Meta held back this marketing message to keep people's experience healthy; try \
             later or send a utility template"
        }
        Some(131050) => "this person has stopped marketing messages from the business",
        Some(131021) => "the recipient is the sending number itself",
        Some(131051) => "WhatsApp doesn't support this kind of message",
        Some(131052) => "WhatsApp couldn't download the media this message sent",
        Some(131053) => "WhatsApp couldn't upload the media this message sent",
        Some(132000) => {
            "the number of variables doesn't match the approved template: send one `vars` \
             entry for each {{n}} in it"
        }
        Some(132001) => {
            "there's no approved template with this name in this language: check the name and \
             `lang` (e.g. en or en_US) in WhatsApp Manager"
        }
        Some(132005) => "the template's text with these variables is too long",
        Some(132007) => "the template's text breaks WhatsApp's formatting rules",
        Some(132012) => "a variable isn't in the format the template expects",
        Some(132015) => "the template is paused for low quality: edit it or use another",
        Some(132016) => "the template was disabled for low quality",
        Some(131056) => "too many messages to this person in a short time; Floor tries again later",
        Some(130429) => "the number's throughput limit was reached; Floor tries again later",
        Some(131048) => "the number is limited for spam reports; Floor tries again later",
        Some(4) | Some(80007) => "Meta's rate limit was reached; Floor tries again later",
        Some(190) => {
            "Meta refused the access token (it expired or was revoked): save a new permanent \
             system-user token on this number"
        }
        Some(10) | Some(200) | Some(3) | Some(131005) => {
            "the access token lacks permission for this number: give the system user \
             whatsapp_business_messaging and whatsapp_business_management on the business account"
        }
        Some(133010) => {
            "the number isn't registered with the Cloud API yet: finish its registration in \
             WhatsApp Manager"
        }
        Some(131031) => "Meta locked the business account; see WhatsApp Manager",
        Some(131042) => {
            "the business account has a payment problem: add a payment method in WhatsApp \
             Manager"
        }
        Some(368) => "Meta temporarily blocked the number for a policy violation",
        Some(131016) | Some(131000) | Some(1) | Some(2) | Some(133004) => {
            "WhatsApp is having trouble; Floor tries again later"
        }
        Some(100) | Some(131008) | Some(131009) => "WhatsApp refused the request",
        _ => return format!("WhatsApp refused it: {said}"),
    };
    format!("{what} [{said}]")
}

/// Whether another try (later, or through the backup) could work. Meta being down or busy,
/// limits, and the number's own trouble (its token, registration, account) are worth another
/// try or the backup; anything about the message itself or its recipient isn't.
pub(crate) fn failure(e: &GraphError) -> Failure {
    let why = explain(e);
    let transient = match e.code {
        Some(
            1 | 2 | 3 | 4 | 10 | 190 | 200 | 368 | 80007 | 130429 | 131000 | 131005 | 131016
            | 131031 | 131042 | 131048 | 131056 | 133004 | 133010,
        ) => true,
        Some(_) => matches!(e.status, Some(429) | Some(500..)),
        None => e.status.is_none_or(|st| st == 429 || st >= 500),
    };
    if transient {
        Failure::Transient(why)
    } else {
        Failure::Permanent(why)
    }
}

// --- checking a number -----------------------------------------------------------------------

/// What Meta says about a number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NumberInfo {
    pub display_phone_number: Option<String>,
    pub verified_name: Option<String>,
    pub quality_rating: Option<String>,
    pub meta_status: Option<String>,
    pub name_status: Option<String>,
    pub code_verification: Option<String>,
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v[key]
        .as_str()
        .filter(|x| !x.is_empty())
        .map(|x| x.chars().take(100).collect())
}

/// Which of a number's settings Meta wouldn't show the token.
enum Unseen<'a> {
    Number(&'a str),
    Account(&'a str),
}

/// Meta answers "does not exist, cannot be loaded due to missing permissions" (code 100) or a
/// permission error (10, 200, 3) both for a wrong id and for a token that can't see it: say which
/// setting it was about and what to check, with Meta's own words after it.
///
/// Meta is splitting the WhatsApp Business Account in two: a Messaging account (templates,
/// billing, webhooks), which keeps the old WABA id, and a WhatsApp account per phone number.
/// The Messaging account id is the one the API takes; a WhatsApp account's id there answers
/// "This API is not supported for this WhatsApp Business Account".
fn unseen(e: GraphError, what: &Unseen) -> GraphError {
    if !matches!(e.status, Some(400..=499)) || !matches!(e.code, Some(100 | 10 | 200 | 3)) {
        return e;
    }
    let message = match what {
        Unseen::Account(id) if e.message.contains("not supported") => format!(
            "{id} looks like a WhatsApp account's ID, not the business account's. Use the \
             Messaging account ID that the app's WhatsApp › API Setup shows next to the phone \
             number ID: it is the WhatsApp Business Account ID (Business Settings › Accounts › \
             Messaging accounts)"
        ),
        Unseen::Number(id) => format!(
            "Meta won't show phone number ID {id} to this token. Check that it's the Phone \
             number ID from the app's WhatsApp › API Setup (not the phone number itself), and \
             that the token's system user has this WhatsApp account assigned"
        ),
        Unseen::Account(id) => format!(
            "Meta won't show business account {id} to this token. Check that it's the \
             Messaging account ID that the app's WhatsApp › API Setup shows next to the phone \
             number ID. Then check that the system user has that Messaging account assigned \
             (Business Settings › Accounts › Messaging accounts), with full control, and that \
             the token has whatsapp_business_management"
        ),
    };
    GraphError {
        status: e.status,
        code: None,
        message,
        details: Some(format!("Meta said: {}", e.describe())),
    }
}

/// Ask Meta for the number with the token, and check it belongs to the business account.
pub(crate) async fn look_up(
    s: &NotifyState,
    phone_number_id: &str,
    waba_id: &str,
    token: &str,
) -> std::result::Result<NumberInfo, GraphError> {
    const FIELDS: &str = "display_phone_number,verified_name,quality_rating,code_verification_status,name_status,status";
    let get = |fields: &'static str| {
        s.http
            .get(graph(s, phone_number_id))
            .query(&[("fields", fields)])
    };
    let v = match call(token, get(FIELDS)).await {
        // A field Meta no longer knows: the essentials alone.
        Err(e) if e.code == Some(100) && e.message.contains("field") => {
            call(
                token,
                get("display_phone_number,verified_name,quality_rating"),
            )
            .await?
        }
        other => other.map_err(|e| unseen(e, &Unseen::Number(phone_number_id)))?,
    };
    let numbers = call(
        token,
        s.http
            .get(graph(s, &format!("{waba_id}/phone_numbers")))
            .query(&[("fields", "id"), ("limit", "100")]),
    )
    .await
    .map_err(|e| unseen(e, &Unseen::Account(waba_id)))?;
    let listed = numbers["data"]
        .as_array()
        .is_some_and(|d| d.iter().any(|n| n["id"].as_str() == Some(phone_number_id)));
    if !listed {
        return Err(GraphError {
            status: Some(400),
            code: None,
            message: format!(
                "phone number {phone_number_id} isn't in WhatsApp Business Account {waba_id}"
            ),
            details: None,
        });
    }
    Ok(NumberInfo {
        display_phone_number: str_of(&v, "display_phone_number"),
        verified_name: str_of(&v, "verified_name"),
        quality_rating: str_of(&v, "quality_rating"),
        meta_status: str_of(&v, "status"),
        name_status: str_of(&v, "name_status"),
        code_verification: str_of(&v, "code_verification_status"),
    })
}

/// A number's state from what Meta said (None: Floor couldn't ask).
pub fn status_of(info: Option<&NumberInfo>) -> NumberStatus {
    let Some(info) = info else {
        return NumberStatus::Unreachable;
    };
    match info
        .meta_status
        .as_deref()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        None | Some("CONNECTED") => NumberStatus::Connected,
        Some("FLAGGED") => NumberStatus::Flagged,
        Some(
            "RESTRICTED" | "BANNED" | "RATE_LIMITED" | "DISCONNECTED" | "DELETED" | "MIGRATED",
        ) => NumberStatus::Restricted,
        Some(_) => NumberStatus::Pending,
    }
}

/// Ask Meta about a number for adding or changing it: a clear error people can act on, never
/// an internal one.
pub(crate) async fn verify(
    s: &NotifyState,
    phone_number_id: &str,
    waba_id: &str,
    token: &str,
) -> Result<NumberInfo> {
    look_up(s, phone_number_id, waba_id, token)
        .await
        .map_err(|e| match e.status {
            None | Some(500..) => Error::Upstream(format!(
                "couldn't check the number with Meta: {}",
                e.describe()
            )),
            // Floor's own sentence about which setting is wrong.
            _ if e.code.is_none() => Error::invalid(format!(
                "Meta didn't accept these settings: {}",
                e.describe()
            )),
            _ => Error::invalid(format!(
                "Meta didn't accept these settings: {}",
                explain(&e)
            )),
        })
}

/// One phone number id belongs to one provider on this Floor (webhooks are routed by it).
pub(crate) async fn ensure_free(
    s: &NotifyState,
    phone_number_id: &str,
    except: Option<Uuid>,
) -> Result<()> {
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM notify.wa_cloud WHERE phone_number_id = $1
                          AND provider_id IS DISTINCT FROM $2)",
    )
    .bind(phone_number_id)
    .bind(except)
    .fetch_one(&s.db)
    .await?;
    if taken {
        return Err(Error::conflict(
            "this WhatsApp number is already added on this Floor (here or in another project); \
             remove it there first",
        ));
    }
    Ok(())
}

/// Store a number's ids and what Meta said (inside the provider's transaction).
pub(crate) async fn save(
    tx: &mut sqlx::PgConnection,
    id: Uuid,
    phone_number_id: &str,
    waba_id: &str,
    info: &NumberInfo,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO notify.wa_cloud (provider_id, phone_number_id, waba_id, display_phone_number,
                verified_name, quality_rating, meta_status, name_status, code_verification,
                last_error, checked_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NULL, now())
         ON CONFLICT (provider_id) DO UPDATE SET phone_number_id = $2, waba_id = $3,
                display_phone_number = $4, verified_name = $5, quality_rating = $6,
                meta_status = $7, name_status = $8, code_verification = $9, last_error = NULL,
                checked_at = now(),
                subscribed_at = CASE WHEN notify.wa_cloud.waba_id = $3
                                     THEN notify.wa_cloud.subscribed_at END",
    )
    .bind(id)
    .bind(phone_number_id)
    .bind(waba_id)
    .bind(&info.display_phone_number)
    .bind(&info.verified_name)
    .bind(&info.quality_rating)
    .bind(&info.meta_status)
    .bind(&info.name_status)
    .bind(&info.code_verification)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Subscribe the Meta app to the business account's webhooks (`POST /{waba}/subscribed_apps`),
/// without which no message reaches the callback URL. Noted on the number either way.
pub(crate) async fn subscribe(s: &NotifyState, p: &Provider) {
    let token = p.secret("access_token");
    let res = call(
        &token,
        s.http
            .post(graph(s, &format!("{}/subscribed_apps", p.s("waba_id")))),
    )
    .await;
    let error = match &res {
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(number = %p.id, error = %e.describe(), "subscribing the Meta app to the business account failed");
            Some(format!(
                "subscribing the app to the business account's webhooks failed: {}",
                explain(e)
            ))
        }
    };
    let _ = sqlx::query(
        "UPDATE notify.wa_cloud SET
                subscribed_at = CASE WHEN $2::text IS NULL THEN now() ELSE subscribed_at END,
                last_error = coalesce($2, last_error)
         WHERE provider_id = $1",
    )
    .bind(p.id)
    .bind(error)
    .execute(&s.db)
    .await;
}

/// Ask Meta about the number again and note what it said: the provider's check.
pub(crate) async fn refresh(s: &NotifyState, p: &Provider) -> std::result::Result<(), String> {
    let res = look_up(
        s,
        &p.s("phone_number_id"),
        &p.s("waba_id"),
        &p.secret("access_token"),
    )
    .await;
    match res {
        Ok(info) => {
            sqlx::query(
                "UPDATE notify.wa_cloud SET display_phone_number = $2, verified_name = $3,
                        quality_rating = $4, meta_status = $5, name_status = $6,
                        code_verification = $7, last_error = NULL, checked_at = now()
                 WHERE provider_id = $1",
            )
            .bind(p.id)
            .bind(&info.display_phone_number)
            .bind(&info.verified_name)
            .bind(&info.quality_rating)
            .bind(&info.meta_status)
            .bind(&info.name_status)
            .bind(&info.code_verification)
            .execute(&s.db)
            .await
            .map_err(|e| e.to_string())?;
            match status_of(Some(&info)) {
                NumberStatus::Connected | NumberStatus::Flagged => Ok(()),
                NumberStatus::Pending => Err(format!(
                    "Meta says the number is {}: finish its registration in WhatsApp Manager",
                    info.meta_status.as_deref().unwrap_or("not ready")
                )),
                _ => Err(format!(
                    "Meta says the number is {}",
                    info.meta_status.as_deref().unwrap_or("restricted")
                )),
            }
        }
        Err(e) => {
            let why = explain(&e);
            let _ = sqlx::query(
                "UPDATE notify.wa_cloud SET last_error = $2, checked_at = now() WHERE provider_id = $1",
            )
            .bind(p.id)
            .bind(why.chars().take(500).collect::<String>())
            .execute(&s.db)
            .await;
            Err(why)
        }
    }
}

// --- numbers as the API shows them -----------------------------------------------------------

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: String,
    label: String,
    phone_number_id: String,
    waba_id: String,
    display_phone_number: Option<String>,
    verified_name: Option<String>,
    quality_rating: Option<String>,
    meta_status: Option<String>,
    name_status: Option<String>,
    code_verification: Option<String>,
    last_error: Option<String>,
    checked_at: Option<OffsetDateTime>,
    verify_token: Option<String>,
    webhook_verified_at: Option<OffsetDateTime>,
    subscribed_at: Option<OffsetDateTime>,
    last_event_at: Option<OffsetDateTime>,
    sent_7d: i64,
    delivered_7d: i64,
    replies_7d: i64,
    failed_7d: i64,
}

const SELECT: &str = "SELECT c.provider_id AS id, p.slug AS project, pr.name AS label,
        c.phone_number_id, c.waba_id, c.display_phone_number, c.verified_name, c.quality_rating,
        c.meta_status, c.name_status, c.code_verification, c.last_error, c.checked_at,
        pr.settings->>'verify_token' AS verify_token, c.webhook_verified_at, c.subscribed_at,
        c.last_event_at,
        (SELECT count(*) FROM notify.messages m WHERE m.provider_id = c.provider_id AND m.direction = 'out'
           AND m.sent_at > now() - interval '7 days') AS sent_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.provider_id = c.provider_id AND m.direction = 'out'
           AND m.sent_at > now() - interval '7 days' AND m.status IN ('delivered', 'read')) AS delivered_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.provider_id = c.provider_id AND m.direction = 'in'
           AND m.created_at > now() - interval '7 days') AS replies_7d,
        (SELECT count(*) FROM notify.messages m WHERE m.provider_id = c.provider_id AND m.direction = 'out'
           AND m.status = 'failed' AND m.updated_at > now() - interval '7 days') AS failed_7d
     FROM notify.wa_cloud c JOIN notify.providers pr ON pr.id = c.provider_id
     JOIN core.projects p ON p.id = pr.project_id";

impl Row {
    fn api(&self, s: &NotifyState) -> WhatsappNumber {
        let info = NumberInfo {
            display_phone_number: self.display_phone_number.clone(),
            verified_name: self.verified_name.clone(),
            quality_rating: self.quality_rating.clone(),
            meta_status: self.meta_status.clone(),
            name_status: self.name_status.clone(),
            code_verification: self.code_verification.clone(),
        };
        // A number Floor couldn't read the last time it asked.
        let reachable = self.last_error.is_none() || self.display_phone_number.is_some();
        let status = if self.checked_at.is_some() && self.display_phone_number.is_none() {
            NumberStatus::Unreachable
        } else {
            status_of(reachable.then_some(&info))
        };
        WhatsappNumber {
            phone_number_id: self.phone_number_id.clone(),
            waba_id: self.waba_id.clone(),
            display_phone_number: self.display_phone_number.clone(),
            verified_name: self.verified_name.clone(),
            quality_rating: self.quality_rating.clone(),
            status,
            meta_status: self.meta_status.clone(),
            name_status: self.name_status.clone(),
            last_error: self.last_error.clone(),
            checked_at: self.checked_at,
            webhook_url: webhook_url(s, self.id),
            verify_token: self.verify_token.clone().unwrap_or_default(),
            webhook_verified_at: self.webhook_verified_at,
            subscribed_at: self.subscribed_at,
            last_event_at: self.last_event_at,
            sent_7d: self.sent_7d,
            delivered_7d: self.delivered_7d,
            replies_7d: self.replies_7d,
            failed_7d: self.failed_7d,
        }
    }
}

/// The numbers of a project, by provider id, for its providers list.
pub(crate) async fn numbers(
    s: &NotifyState,
    project_id: Uuid,
) -> Result<HashMap<Uuid, WhatsappNumber>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE pr.project_id = $1"
    )))
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.iter().map(|r| (r.id, r.api(s))).collect())
}

/// Every number on this Floor, for the metrics sampler: (project, label, number).
pub async fn all(s: &NotifyState) -> Result<Vec<(String, String, WhatsappNumber)>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} ORDER BY p.slug, pr.created_at"
    )))
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| (r.project.clone(), r.label.clone(), r.api(s)))
        .collect())
}

/// One of `slug`'s numbers; another project's reads as none.
pub async fn get(s: &NotifyState, slug: &str, id: Uuid) -> Result<WhatsappNumber> {
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE c.provider_id = $1 AND p.slug = $2"
    )))
    .bind(id)
    .bind(slug)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such WhatsApp number in this project"))?;
    Ok(r.api(s))
}

/// Ask Meta about one of `slug`'s numbers now (and subscribe the app again).
pub async fn check_now(s: &NotifyState, slug: &str, id: Uuid) -> Result<WhatsappNumber> {
    get(s, slug, id).await?;
    let p = providers::by_id(s, id)
        .await?
        .ok_or_else(|| Error::not_found("no such WhatsApp number in this project"))?;
    let checked = refresh(s, &p).await;
    if checked.is_ok() {
        subscribe(s, &p).await;
    }
    sqlx::query("UPDATE notify.providers SET checked_at = now(), check_error = $2 WHERE id = $1")
        .bind(id)
        .bind(
            checked
                .err()
                .map(|e| e.chars().take(500).collect::<String>()),
        )
        .execute(&s.db)
        .await?;
    get(s, slug, id).await
}

/// Ask Meta about every number now and then, so quality and status stay current.
pub(crate) fn spawn(s: NotifyState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30 * 60));
        loop {
            tick.tick().await;
            let ids: Vec<Uuid> = match sqlx::query_scalar("SELECT provider_id FROM notify.wa_cloud")
                .fetch_all(&s.db)
                .await
            {
                Ok(ids) => ids,
                Err(e) => {
                    tracing::warn!(error = %e, "listing WhatsApp numbers failed");
                    continue;
                }
            };
            for id in ids {
                if let Ok(Some(p)) = providers::by_id(&s, id).await {
                    let checked = refresh(&s, &p).await;
                    let _ = sqlx::query(
                        "UPDATE notify.providers SET checked_at = now(), check_error = $2 WHERE id = $1",
                    )
                    .bind(id)
                    .bind(checked.err().map(|e| e.chars().take(500).collect::<String>()))
                    .execute(&s.db)
                    .await;
                }
            }
        }
    });
}

// --- sending ---------------------------------------------------------------------------------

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
        Err(Error::invalid(
            "that isn't a phone number; use the international form, like +92 345 5550977",
        ))
    }
}

/// A template language as Meta names them: `en`, `en_US`, `ur`, `pt_BR`.
pub fn check_lang(lang: &str) -> Result<()> {
    let ok = (2..=8).contains(&lang.len())
        && lang.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
        && lang.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(
            "lang is the template's language as WhatsApp Manager names it, like en, en_US or ur",
        ))
    }
}

/// The body parameters of a WhatsApp template from a message's `vars`: positional when every
/// name is a number (`1`, `2`, …, in that order), else named (`parameter_name`). Meta refuses
/// line breaks, tabs and runs of spaces in a parameter, so whitespace is folded to one space.
pub fn template_params(vars: &Map<String, Value>) -> Result<Vec<Value>> {
    let positional = vars.keys().all(|k| k.parse::<u32>().is_ok_and(|n| n > 0));
    let mut entries: Vec<(&String, &Value)> = vars.iter().collect();
    if positional {
        entries.sort_by_key(|(k, _)| k.parse::<u32>().unwrap_or(0));
    }
    entries
        .into_iter()
        .map(|(k, v)| {
            let raw = match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return Err(Error::invalid(format!(
                    "WhatsApp template variable {k} is empty, and WhatsApp refuses empty ones"
                )));
            }
            if text.chars().count() > 1024 {
                return Err(Error::invalid(format!(
                    "WhatsApp template variable {k} is over 1,024 characters"
                )));
            }
            Ok(if positional {
                json!({ "type": "text", "text": text })
            } else {
                json!({ "type": "text", "parameter_name": k, "text": text })
            })
        })
        .collect()
}

/// A readable line for the message log when Floor has no copy of the template.
pub fn template_preview(name: &str, lang: &str, params: &[Value]) -> String {
    let values: Vec<&str> = params.iter().filter_map(|p| p["text"].as_str()).collect();
    if values.is_empty() {
        format!("[{name} · {lang}]")
    } else {
        format!("[{name} · {lang}] {}", values.join(" · "))
    }
}

/// The body sent to `POST /{phone_number_id}/messages`: a text, or the template in `template`
/// (`{"name", "lang", "params"}` as kept on the message).
pub fn message_body(to: &str, text: &str, template: Option<&Value>) -> Value {
    let to = to.trim_start_matches('+');
    match template {
        Some(t) => {
            let params = t["params"].as_array().cloned().unwrap_or_default();
            let mut tpl = json!({
                "name": t["name"],
                "language": { "code": t["lang"].as_str().unwrap_or("en") },
            });
            if !params.is_empty() {
                tpl["components"] = json!([{ "type": "body", "parameters": params }]);
            }
            json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": to,
                    "type": "template", "template": tpl })
        }
        None => json!({
            "messaging_product": "whatsapp", "recipient_type": "individual", "to": to,
            "type": "text", "text": { "preview_url": false, "body": text },
        }),
    }
}

/// Send one message through a number.
pub(crate) async fn send(
    s: &NotifyState,
    p: &Provider,
    to: &str,
    text: &str,
    template: Option<&Value>,
) -> std::result::Result<Accepted, Failure> {
    let body = message_body(to, text, template);
    let v = call(
        &p.secret("access_token"),
        s.http
            .post(graph(s, &format!("{}/messages", p.s("phone_number_id"))))
            .json(&body),
    )
    .await
    .map_err(|e| failure(&e))?;
    let id = v["messages"][0]["id"].as_str().map(str::to_owned);
    Ok(Accepted {
        note: format!(
            "Meta took it{}",
            match v["messages"][0]["message_status"].as_str() {
                Some(st) => format!(" ({st})"),
                None => String::new(),
            }
        ),
        reference: id,
    })
}

// --- Meta's webhook --------------------------------------------------------------------------

type HmacSha256 = Hmac<Sha256>;

/// `X-Hub-Signature-256: sha256=<hex>`: an HMAC-SHA256 of the raw body keyed with the app
/// secret, compared in constant time.
pub fn valid_signature(app_secret: &str, header: &str, body: &[u8]) -> bool {
    if app_secret.is_empty() {
        return false;
    }
    let Some(hex_sig) = header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Ok(want) = hex::decode(hex_sig) else {
        return false;
    };
    let mut mac =
        <HmacSha256 as KeyInit>::new_from_slice(app_secret.as_bytes()).expect("HMAC takes any key");
    mac.update(body);
    mac.verify_slice(&want).is_ok()
}

fn same(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

async fn number_provider(s: &NotifyState, id: Uuid) -> Option<Provider> {
    providers::by_id(s, id)
        .await
        .ok()
        .flatten()
        .filter(|p| p.kind == floor::api::ProviderKind::WhatsappCloud)
}

/// Meta's GET when the callback URL is saved: the challenge back when the verify token matches.
pub async fn challenge(
    s: &NotifyState,
    id: Uuid,
    mode: Option<&str>,
    token: Option<&str>,
    challenge: Option<&str>,
) -> Result<String> {
    let deny = || Error::forbidden("the verify token doesn't match this number's");
    let Some(p) = number_provider(s, id).await else {
        return Err(deny());
    };
    let (Some("subscribe"), Some(token), Some(challenge)) = (mode, token, challenge) else {
        return Err(deny());
    };
    let want = p.s("verify_token");
    if want.is_empty() || !same(token, &want) || challenge.len() > 200 {
        return Err(deny());
    }
    sqlx::query("UPDATE notify.wa_cloud SET webhook_verified_at = now() WHERE provider_id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    tracing::info!(number = %id, "Meta verified the WhatsApp webhook");
    Ok(challenge.to_owned())
}

/// A signed delivery from Meta to a number's callback URL: delivery statuses and the messages
/// that came in, for that number and any other on the same Meta app.
pub async fn webhook(
    s: &NotifyState,
    id: Uuid,
    signature: Option<&str>,
    body: &[u8],
) -> Result<()> {
    let Some(p) = number_provider(s, id).await else {
        return Err(Error::not_found("no such WhatsApp number"));
    };
    let Some(sig) = signature else {
        return Err(Error::Unauthorized);
    };
    if !valid_signature(&p.secret("app_secret"), sig, body) {
        tracing::warn!(number = %id, "a WhatsApp webhook with a bad signature was refused");
        return Err(Error::Unauthorized);
    }
    let v: Value =
        serde_json::from_slice(body).map_err(|_| Error::invalid("not a WhatsApp webhook"))?;
    if v["object"].as_str() != Some("whatsapp_business_account") {
        return Ok(());
    }
    // Numbers of the same app share its callback URL: each change goes to the number it's for,
    // when that number's app secret signed it too.
    let mut targets: HashMap<String, Option<Provider>> = HashMap::new();
    targets.insert(p.s("phone_number_id"), Some(p));
    for entry in v["entry"].as_array().into_iter().flatten() {
        for change in entry["changes"].as_array().into_iter().flatten() {
            if change["field"].as_str() != Some("messages") {
                continue;
            }
            let value = &change["value"];
            let Some(pnid) = value["metadata"]["phone_number_id"].as_str() else {
                continue;
            };
            if !targets.contains_key(pnid) {
                let found = route(s, pnid).await?;
                let found = found.filter(|q| valid_signature(&q.secret("app_secret"), sig, body));
                targets.insert(pnid.to_owned(), found);
            }
            let Some(number) = targets.get(pnid).cloned().flatten() else {
                tracing::debug!(number = %id, "a WhatsApp webhook for a number this app doesn't own here");
                continue;
            };
            sqlx::query("UPDATE notify.wa_cloud SET last_event_at = now() WHERE provider_id = $1")
                .bind(number.id)
                .execute(&s.db)
                .await?;
            for st in value["statuses"].as_array().into_iter().flatten() {
                status_update(s, &number, st).await?;
            }
            for m in value["messages"].as_array().into_iter().flatten() {
                received(s, &number, value, m).await?;
            }
        }
    }
    Ok(())
}

/// The number with Meta's phone number id.
async fn route(s: &NotifyState, phone_number_id: &str) -> Result<Option<Provider>> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT c.provider_id FROM notify.wa_cloud c JOIN notify.providers pr ON pr.id = c.provider_id
         WHERE c.phone_number_id = $1 AND pr.kind = 'whatsapp_cloud'",
    )
    .bind(phone_number_id)
    .fetch_optional(&s.db)
    .await?;
    match id {
        Some(id) => providers::by_id(s, id).await,
        None => Ok(None),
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

/// A delivery status for a message sent through `number`. Statuses only move forward; a
/// failure after Meta took the message (e.g. 131047 outside the 24-hour window) fails it with
/// Meta's reason.
async fn status_update(s: &NotifyState, number: &Provider, st: &Value) -> Result<()> {
    let (Some(wamid), Some(status)) = (st["id"].as_str(), st["status"].as_str()) else {
        return Ok(());
    };
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, status FROM notify.messages
         WHERE channel = 'whatsapp' AND direction = 'out' AND provider_ref = $1 AND provider_id = $2",
    )
    .bind(wamid)
    .bind(number.id)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, current)) = row else {
        return Ok(());
    };
    let (next, error) = match status {
        "sent" | "delivered" | "read" if rank(status) > rank(&current) => {
            (messages::status(status), None)
        }
        "failed" if matches!(current.as_str(), "sent" | "sending" | "queued") => {
            let e = &st["errors"][0];
            let why = explain(&GraphError {
                status: None,
                code: e["code"].as_i64(),
                message: e["title"]
                    .as_str()
                    .or_else(|| e["message"].as_str())
                    .unwrap_or("WhatsApp reported it failed")
                    .chars()
                    .take(300)
                    .collect(),
                details: e["error_data"]["details"]
                    .as_str()
                    .map(|d| d.chars().take(300).collect()),
            });
            (MessageStatus::Failed, Some(why))
        }
        _ => return Ok(()),
    };
    sqlx::query(
        "UPDATE notify.messages SET status = $2, error = coalesce($3, error),
                events = events || $4, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(status_str(next))
    .bind(&error)
    .bind(Json(event(next, error.clone())))
    .execute(&s.db)
    .await?;
    messages::finish(s, id).await
}

/// Why a file that came in wasn't kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NotKept {
    /// Over `media_max_bytes`.
    TooLarge,
    /// Meta had none to give, or couldn't be reached.
    Unavailable,
}

impl NotKept {
    fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "too_large",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Whether a media URL from Meta may get the access token: Meta's own hosts, or the Graph
/// API's host itself.
fn media_host_ok(s: &NotifyState, url: &reqwest::Url) -> bool {
    let graph_host = reqwest::Url::parse(&s.whatsapp.graph_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    let Some(host) = url.host_str() else {
        return false;
    };
    if graph_host.as_deref() == Some(host) {
        return true;
    }
    url.scheme() == "https"
        && [".fbsbx.com", ".facebook.com", ".fbcdn.net", ".whatsapp.net"]
            .iter()
            .any(|d| host.ends_with(d))
}

/// A file people sent: its URL from Graph (`GET /{media_id}`), then the bytes with the token,
/// never more than `max`.
pub(crate) async fn download(
    s: &NotifyState,
    p: &Provider,
    media_id: &str,
    max: u64,
) -> std::result::Result<(Vec<u8>, Option<String>), NotKept> {
    let token = p.secret("access_token");
    let fail = |e: GraphError| {
        // Meta's status and message: never the file or who sent it.
        tracing::warn!(number = %p.id, error = %e.describe(), "downloading a WhatsApp file failed");
        NotKept::Unavailable
    };
    let meta = call(
        &token,
        s.http
            .get(graph(s, media_id))
            .query(&[("phone_number_id", p.s("phone_number_id"))]),
    )
    .await
    .map_err(fail)?;
    if meta["file_size"].as_u64().is_some_and(|n| n > max) {
        return Err(NotKept::TooLarge);
    }
    let Some(url) = meta["url"]
        .as_str()
        .and_then(|u| reqwest::Url::parse(u).ok())
    else {
        return Err(NotKept::Unavailable);
    };
    if !media_host_ok(s, &url) {
        tracing::warn!(number = %p.id, "a WhatsApp file's URL isn't on Meta's hosts; not fetched");
        return Err(NotKept::Unavailable);
    }
    let mut res = s
        .http
        .get(url)
        .bearer_auth(&token)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| fail(GraphError::unreachable(e)))?;
    if !res.status().is_success() {
        let status = res.status().as_u16();
        return Err(fail(GraphError {
            status: Some(status),
            code: None,
            message: format!("the media download answered {status}"),
            details: None,
        }));
    }
    if res.content_length().is_some_and(|n| n > max) {
        return Err(NotKept::TooLarge);
    }
    let mut bytes = Vec::new();
    loop {
        match res.chunk().await {
            Ok(Some(c)) => {
                if bytes.len() as u64 + c.len() as u64 > max {
                    return Err(NotKept::TooLarge);
                }
                bytes.extend_from_slice(&c);
            }
            Ok(None) => break,
            Err(e) => return Err(fail(GraphError::unreachable(e))),
        }
    }
    Ok((bytes, meta["mime_type"].as_str().map(media::clean_mimetype)))
}

/// A message's type as products see it: `text`, `image`, `document`, or Meta's own word for
/// anything else (`video`, `audio`, `voice`, `sticker`, `location`, `contacts`, `button`, …).
pub fn message_type(m: &Value) -> String {
    match m["type"].as_str().unwrap_or("text") {
        "audio" if m["audio"]["voice"].as_bool() == Some(true) => "voice".into(),
        other => other.to_owned(),
    }
}

/// A message that came in on `number`: stored once, its image or document kept, and announced
/// as `message.received` (the same body whatever the provider).
async fn received(s: &NotifyState, number: &Provider, value: &Value, m: &Value) -> Result<()> {
    // Groups, reactions and WhatsApp's own notices aren't messages to the business.
    let raw_type = m["type"].as_str().unwrap_or("text");
    if !m["group_id"].is_null() || matches!(raw_type, "reaction" | "system" | "ephemeral") {
        return Ok(());
    }
    let Some(wamid) = m["id"].as_str().filter(|x| !x.is_empty()) else {
        return Ok(());
    };
    // The sender's number, or (for someone who uses a WhatsApp username and shares no number)
    // their business-scoped user id. Senders stay out of the log.
    let from = match m["from"].as_str().filter(|x| !x.is_empty()) {
        Some(digits) => match normalize_phone(digits) {
            Ok(d) => format!("+{d}"),
            Err(_) => digits.to_owned(),
        },
        None => match m["from_user_id"].as_str().filter(|x| !x.is_empty()) {
            Some(u) => u.to_owned(),
            None => return Ok(()),
        },
    };
    let seen: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM notify.messages WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref = $1)",
    )
    .bind(wamid)
    .fetch_one(&s.db)
    .await?;
    if seen {
        return Ok(());
    }
    let sender_id = m["from"].as_str().or_else(|| m["from_user_id"].as_str());
    let name = value["contacts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| {
            c["wa_id"].as_str().is_some_and(|w| Some(w) == sender_id)
                || c["user_id"].as_str().is_some_and(|u| Some(u) == sender_id)
        })
        .and_then(|c| c["profile"]["name"].as_str())
        .unwrap_or_default()
        .to_owned();
    let to = value["metadata"]["display_phone_number"]
        .as_str()
        .and_then(|d| normalize_phone(d).ok())
        .map(|d| format!("+{d}"));
    let kind = message_type(m);
    let media_obj = match raw_type {
        "image" | "document" | "video" | "audio" | "sticker" => Some(&m[raw_type]),
        _ => None,
    };
    // A media message's text is its caption (empty without one); a button or list reply, what
    // was tapped; text, its body.
    let caption = media_obj.map(|o| o["caption"].as_str().unwrap_or_default().trim().to_owned());
    let text = match (&caption, raw_type) {
        (Some(c), _) => c.clone(),
        (None, "text") => m["text"]["body"].as_str().unwrap_or_default().to_owned(),
        (None, "button") => m["button"]["text"].as_str().unwrap_or_default().to_owned(),
        (None, "interactive") => m["interactive"]["button_reply"]["title"]
            .as_str()
            .or_else(|| m["interactive"]["list_reply"]["title"].as_str())
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    };
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO notify.messages
            (id, project_id, channel, direction, status, to_addr, from_addr, from_name, body_text,
             sent_by, provider_id, provider_ref, events)
         VALUES ($1, $2, 'whatsapp', 'in', 'received', $3, $4, $5, $6, 'whatsapp', $7, $8, $9)
         ON CONFLICT (provider_ref)
             WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref IS NOT NULL
             DO NOTHING",
    )
    .bind(id)
    .bind(number.project_id)
    .bind(to.clone().unwrap_or_default())
    .bind(&from)
    .bind(&name)
    .bind(&text)
    .bind(number.id)
    .bind(wamid)
    .bind(Json(event(MessageStatus::Received, None)))
    .execute(&s.db)
    .await?;
    // A redelivery of a message stored meanwhile (the check above raced it): stored once,
    // announced once.
    if inserted.rows_affected() == 0 {
        return Ok(());
    }

    // Images and documents are kept for the project; other media is described only.
    let media = match media_obj {
        Some(o) => {
            let mimetype = o["mime_type"].as_str().map(media::clean_mimetype);
            let filename = o["filename"].as_str().and_then(media::clean_filename);
            let mut out =
                json!({ "id": null, "mimetype": mimetype, "filename": filename, "size": null });
            let media_id = o["id"].as_str().unwrap_or_default();
            if matches!(kind.as_str(), "image" | "document") && !media_id.is_empty() {
                match download(s, number, media_id, s.media.max_bytes).await {
                    Ok((bytes, served)) => {
                        let mimetype = mimetype
                            .clone()
                            .filter(|t| t != "application/octet-stream")
                            .or(served)
                            .unwrap_or_else(|| "application/octet-stream".into());
                        let kept = media::store(
                            s,
                            number.project_id,
                            Some(id),
                            &mimetype,
                            filename.as_deref(),
                            &bytes,
                        )
                        .await?;
                        out = json!({
                            "id": kept.id, "mimetype": kept.mimetype, "filename": kept.filename,
                            "size": kept.size,
                        });
                    }
                    Err(why) => {
                        if why == NotKept::TooLarge {
                            tracing::info!(number = %number.id, message = %id, max = s.media.max_bytes, "a WhatsApp file was over the size Floor keeps");
                        }
                        out["error"] = json!(why.as_str());
                    }
                }
            } else {
                out["error"] = json!(if media_id.is_empty() {
                    "unavailable"
                } else {
                    "not_kept"
                });
            }
            Some(out)
        }
        None => None,
    };
    let caption_out = caption.as_ref().filter(|c| !c.is_empty());
    let data = json!({ "type": kind, "caption": caption_out, "media": media });
    sqlx::query("UPDATE notify.messages SET data = $2 WHERE id = $1")
        .bind(id)
        .bind(Json(&data))
        .execute(&s.db)
        .await?;

    if let Some(hooks) = &s.webhooks {
        hooks
            .emit(
                &number_project(s, number).await?,
                "message.received",
                json!({
                    "id": id, "channel": "whatsapp", "from": from, "from_name": name,
                    "to": to, "number": { "id": number.id, "label": number.name },
                    "text": text, "caption": caption_out, "type": kind, "media": media,
                    "received_at": OffsetDateTime::now_utc()
                        .format(&time::format_description::well_known::Rfc3339)
                        .unwrap_or_default(),
                }),
            )
            .await;
    }
    Ok(())
}

async fn number_project(s: &NotifyState, p: &Provider) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT slug FROM core.projects WHERE id = $1")
            .bind(p.project_id)
            .fetch_one(&s.db)
            .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(code: i64) -> GraphError {
        GraphError {
            status: Some(400),
            code: Some(code),
            message: "(#131047) Re-engagement message".into(),
            details: Some("Message failed to send because more than 24 hours have passed".into()),
        }
    }

    #[test]
    fn error_codes_say_what_to_do() {
        let outside = failure(&err(131047));
        assert!(matches!(outside, Failure::Permanent(_)), "{outside:?}");
        assert!(outside.why().contains("template"), "{}", outside.why());
        assert!(outside.why().contains("131047"), "{}", outside.why());

        for code in [131026, 132000, 132001, 132012, 131050, 100] {
            assert!(
                matches!(failure(&err(code)), Failure::Permanent(_)),
                "{code}"
            );
        }
        for code in [130429, 131056, 190, 133010, 131016, 80007] {
            assert!(
                matches!(failure(&err(code)), Failure::Transient(_)),
                "{code}"
            );
        }
        assert!(failure(&err(190)).why().contains("token"));
        assert!(failure(&err(132001)).why().contains("approved template"));
        // Meta unreachable, or a 5xx without a code: another try.
        let down = GraphError {
            status: None,
            code: None,
            message: "couldn't reach".into(),
            details: None,
        };
        assert!(matches!(failure(&down), Failure::Transient(_)));
    }

    #[test]
    fn errors_never_carry_the_token() {
        let token = "EAAGtokentokentoken123";
        let e = graph_error(
            401,
            &json!({ "error": { "message": format!("Invalid OAuth access token {token}"), "code": 190 } })
                .to_string(),
            token,
        );
        assert_eq!(e.code, Some(190));
        assert!(!e.describe().contains(token), "{}", e.describe());
    }

    #[test]
    fn signatures() {
        let body = br#"{"object":"whatsapp_business_account"}"#;
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(b"app-secret").unwrap();
        mac.update(body);
        let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        assert!(valid_signature("app-secret", &sig, body));
        assert!(!valid_signature("other-secret", &sig, body));
        assert!(!valid_signature("app-secret", &sig, b"{}"));
        assert!(!valid_signature("app-secret", "sha1=abc", body));
        assert!(!valid_signature("", &sig, body));
    }

    #[test]
    fn template_bodies() {
        let vars: Map<String, Value> =
            serde_json::from_value(json!({ "2": 3, "1": "SL-GW\n0217", "10": "x" })).unwrap();
        let params = template_params(&vars).unwrap();
        assert_eq!(params[0]["text"], "SL-GW 0217", "whitespace folded");
        assert_eq!(params[1]["text"], "3");
        assert_eq!(params[2]["text"], "x", "10 comes after 2");
        assert!(params[0].get("parameter_name").is_none());
        let named: Map<String, Value> =
            serde_json::from_value(json!({ "gate": "Gate 3" })).unwrap();
        assert_eq!(
            template_params(&named).unwrap()[0]["parameter_name"],
            "gate"
        );
        let empty: Map<String, Value> = serde_json::from_value(json!({ "1": " " })).unwrap();
        assert!(template_params(&empty).is_err());

        let t = json!({ "name": "gate_alert", "lang": "en_US", "params": params });
        let body = message_body("+923001234567", "", Some(&t));
        assert_eq!(body["to"], "923001234567");
        assert_eq!(body["template"]["language"]["code"], "en_US");
        assert_eq!(body["template"]["components"][0]["type"], "body");
        let text = message_body("+923001234567", "hi", None);
        assert_eq!(text["text"]["body"], "hi");
        assert_eq!(text["type"], "text");
        assert!(check_lang("en_US").is_ok() && check_lang("ur").is_ok());
        assert!(check_lang("EN").is_err() && check_lang("en-US").is_err());
    }

    #[test]
    fn statuses_and_phones() {
        let info = |st: &str| NumberInfo {
            meta_status: Some(st.into()),
            ..Default::default()
        };
        assert_eq!(status_of(Some(&info("CONNECTED"))), NumberStatus::Connected);
        assert_eq!(status_of(Some(&info("PENDING"))), NumberStatus::Pending);
        assert_eq!(status_of(Some(&info("FLAGGED"))), NumberStatus::Flagged);
        assert_eq!(status_of(Some(&info("BANNED"))), NumberStatus::Restricted);
        assert_eq!(status_of(None), NumberStatus::Unreachable);
        assert_eq!(normalize_phone("+92 345 555-0977").unwrap(), "923455550977");
        assert_eq!(normalize_phone("03455550977").unwrap(), "923455550977");
        assert!(normalize_phone("12345").is_err());
    }
}
