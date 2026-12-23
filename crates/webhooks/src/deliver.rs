//! Queueing events and delivering them.

use std::time::{Duration, Instant};

use floor::api::{DeliveryStatus, WebhookDelivery, WebhookDeliveryDetail};
use floor_core::{Error, Result, projects};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::types::Json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::{WebhooksState, endpoints, matches};

/// Wait before attempt n+1 after attempt n failed; 8 attempts in about 24 hours.
const BACKOFF: [u64; 7] = [30, 120, 600, 1800, 7200, 21_600, 54_000];
pub const MAX_ATTEMPTS: i32 = 8;
const BATCH: i64 = 32;
/// Deliveries of one project under way at once, of the 64 there is room for.
const PER_PROJECT: i64 = 16;
/// How much of an endpoint's answer is read (bytes) and kept (characters).
const READ_RESPONSE: usize = 8 * 1024;
const KEEP_RESPONSE: usize = 2048;
const KEEP_DAYS: i32 = 7;
const KEEP_FAILED_DAYS: i32 = 30;

/// Store an event and queue deliveries to the project's matching endpoints (or only to `only`).
pub(crate) async fn emit(
    s: &WebhooksState,
    event_id: Uuid,
    project: &str,
    kind: &str,
    data: Value,
    only: Option<Uuid>,
) -> Result<usize> {
    let project_id = projects::id_for_slug(&s.db, project).await?;
    let targets: Vec<(Uuid, Vec<String>)> = sqlx::query_as(
        "SELECT id, events FROM webhooks.endpoints
         WHERE project_id = $1 AND enabled AND ($2::uuid IS NULL OR id = $2)",
    )
    .bind(project_id)
    .bind(only)
    .fetch_all(&s.db)
    .await?;
    let targets: Vec<Uuid> = targets
        .into_iter()
        .filter(|(id, pats)| only == Some(*id) || matches(pats, kind))
        .map(|(id, _)| id)
        .collect();
    if targets.is_empty() {
        return Ok(0);
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO webhooks.events (id, project_id, type, data) VALUES ($1, $2, $3, $4)")
        .bind(event_id)
        .bind(project_id)
        .bind(kind)
        .bind(Json(&data))
        .execute(&mut *tx)
        .await?;
    for endpoint in &targets {
        sqlx::query(
            "INSERT INTO webhooks.deliveries (id, event_id, endpoint_id, status, next_attempt_at)
             VALUES ($1, $2, $3, 'pending', now())",
        )
        .bind(Uuid::now_v7())
        .bind(event_id)
        .bind(endpoint)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    s.wake.notify_one();
    Ok(targets.len())
}

/// `t=<unix>,v1=<hex HMAC-SHA256(secret, "<t>.<body>")>`.
pub fn signature(secret: &[u8], t: i64, body: &str) -> String {
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(secret).expect("HMAC takes any key length");
    mac.update(format!("{t}.{body}").as_bytes());
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

#[derive(sqlx::FromRow)]
struct Job {
    id: Uuid,
    attempts: i32,
    event_id: Uuid,
    kind: String,
    data: Json<Value>,
    event_at: OffsetDateTime,
    project_id: Uuid,
    project: String,
    endpoint_id: Uuid,
    url: String,
    enabled: bool,
    key_id: i16,
    secret: Vec<u8>,
}

/// The JSON body a delivery posts.
fn body(event_id: Uuid, kind: &str, project: &str, at: OffsetDateTime, data: &Value) -> Value {
    json!({
        "id": event_id, "type": kind, "project": project,
        "created_at": at.format(&Rfc3339).unwrap_or_default(), "data": data,
    })
}

async fn attempt(s: &WebhooksState, j: Job) -> Result<()> {
    let attempt_no = j.attempts + 1;
    if !j.enabled {
        sqlx::query(
            "UPDATE webhooks.deliveries SET status = 'failed', last_error = 'endpoint disabled',
                    updated_at = now(), next_attempt_at = NULL
             WHERE id = $1",
        )
        .bind(j.id)
        .execute(&s.db)
        .await?;
        return Ok(());
    }
    if let Err(why) = s.check_target(&j.url) {
        sqlx::query(
            "UPDATE webhooks.deliveries SET status = 'failed', attempts = $2, last_error = $3,
                    updated_at = now(), next_attempt_at = NULL
             WHERE id = $1",
        )
        .bind(j.id)
        .bind(attempt_no)
        .bind(why)
        .execute(&s.db)
        .await?;
        return Ok(());
    }
    let payload = body(j.event_id, &j.kind, &j.project, j.event_at, &j.data).to_string();
    let secret = endpoints::open_secret(s, j.project_id, j.endpoint_id, j.key_id, j.secret)?;
    let t = OffsetDateTime::now_utc().unix_timestamp();
    let clock = Instant::now();
    let res = s
        .http
        .post(&j.url)
        .header("content-type", "application/json")
        .header("floor-event", &j.kind)
        .header("floor-delivery", j.id.to_string())
        .header("floor-signature", signature(&secret, t, &payload))
        .body(payload)
        .send()
        .await;
    let latency = i32::try_from(clock.elapsed().as_millis()).unwrap_or(i32::MAX);
    let (code, ok, error, response) = match res {
        Ok(r) => {
            let code = i32::from(r.status().as_u16());
            let ok = r.status().is_success();
            let text: String = floor_core::net::text_up_to(r, READ_RESPONSE)
                .await
                .chars()
                .take(KEEP_RESPONSE)
                .collect();
            (
                Some(code),
                ok,
                (!ok).then(|| format!("HTTP {code}")),
                Some(text),
            )
        }
        Err(e) => {
            let why = if e.is_timeout() {
                "timeout".to_owned()
            } else if e.is_connect() {
                "couldn't connect".to_owned()
            } else {
                e.to_string().chars().take(500).collect()
            };
            (None, false, Some(why), None)
        }
    };
    let (status, next) = if ok {
        ("delivered", None)
    } else if attempt_no >= MAX_ATTEMPTS {
        ("failed", None)
    } else {
        let wait = BACKOFF[usize::try_from(attempt_no - 1)
            .unwrap_or(0)
            .min(BACKOFF.len() - 1)];
        (
            "retrying",
            Some(OffsetDateTime::now_utc() + Duration::from_secs(wait)),
        )
    };
    sqlx::query(
        "UPDATE webhooks.deliveries SET status = $2, attempts = $3, next_attempt_at = $4,
                last_status_code = $5, last_error = $6, last_latency_ms = $7, last_response = $8,
                delivered_at = CASE WHEN $2 = 'delivered' THEN now() ELSE delivered_at END,
                updated_at = now()
         WHERE id = $1",
    )
    .bind(j.id)
    .bind(status)
    .bind(attempt_no)
    .bind(next)
    .bind(code)
    .bind(error)
    .bind(latency)
    .bind(response)
    .execute(&s.db)
    .await?;
    if !ok {
        tracing::debug!(delivery = %j.id, url = %j.url, attempt = attempt_no, status, "webhook not delivered");
    }
    Ok(())
}

/// Claim up to `limit` due deliveries. An endpoint gets at most 4 in flight and a project
/// [`PER_PROJECT`], so endpoints that never answer can't take every slot.
async fn claim(s: &WebhooksState, limit: i64) -> Result<Vec<Job>> {
    Ok(sqlx::query_as(
        "WITH busy AS (
            SELECT x.endpoint_id, e.project_id, count(*) AS n
              FROM webhooks.deliveries x JOIN webhooks.endpoints e ON e.id = x.endpoint_id
             WHERE x.status = 'delivering' GROUP BY 1, 2
         ), waiting AS (
            SELECT d.id, d.next_attempt_at, d.endpoint_id, e.project_id,
                   row_number() OVER (PARTITION BY d.endpoint_id ORDER BY d.next_attempt_at) AS n
              FROM webhooks.deliveries d JOIN webhooks.endpoints e ON e.id = d.endpoint_id
             WHERE d.status IN ('pending', 'retrying') AND d.next_attempt_at <= now()
         ), ranked AS (
            SELECT w.id, w.next_attempt_at, w.project_id,
                   row_number() OVER (PARTITION BY w.project_id ORDER BY w.next_attempt_at) AS n
              FROM waiting w
             WHERE w.n + coalesce((SELECT b.n FROM busy b WHERE b.endpoint_id = w.endpoint_id), 0) <= 4
         ), due AS (
            SELECT d.id FROM webhooks.deliveries d JOIN ranked r ON r.id = d.id
             WHERE r.n + coalesce((SELECT sum(b.n) FROM busy b WHERE b.project_id = r.project_id), 0) <= $2
             ORDER BY r.next_attempt_at LIMIT $1
             FOR UPDATE OF d SKIP LOCKED
         ), claimed AS (
            UPDATE webhooks.deliveries d SET status = 'delivering', updated_at = now()
            FROM due WHERE d.id = due.id
            RETURNING d.id, d.attempts, d.event_id, d.endpoint_id
         )
         SELECT c.id, c.attempts, c.event_id, ev.type AS kind, ev.data, ev.created_at AS event_at,
                p.id AS project_id, p.slug AS project, e.id AS endpoint_id, e.url, e.enabled,
                e.key_id, e.secret
         FROM claimed c
         JOIN webhooks.events ev ON ev.id = c.event_id
         JOIN webhooks.endpoints e ON e.id = c.endpoint_id
         JOIN core.projects p ON p.id = ev.project_id",
    )
    .bind(limit)
    .bind(PER_PROJECT)
    .fetch_all(&s.db)
    .await?)
}

/// Attempt `j` in its own task, holding a slot until it is done.
fn start(
    s: &WebhooksState,
    j: Job,
    slot: tokio::sync::OwnedSemaphorePermit,
) -> tokio::task::JoinHandle<()> {
    let s = s.clone();
    tokio::spawn(async move {
        let id = j.id;
        if let Err(e) = attempt(&s, j).await {
            tracing::warn!(delivery = %id, error = %e, "webhook attempt failed to record");
        }
        drop(slot);
        // A slot is free: there may be more waiting.
        s.wake.notify_one();
    })
}

/// Start as many due deliveries as there are free slots, without waiting for them; returns how
/// many started.
async fn fill_slots(s: &WebhooksState) -> Result<usize> {
    let free = s.slots.available_permits().min(BATCH as usize);
    if free == 0 {
        return Ok(0);
    }
    let jobs = claim(s, free as i64).await?;
    let n = jobs.len();
    for j in jobs {
        let slot = s
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| floor_core::Error::Internal(e.into()))?;
        start(s, j, slot);
    }
    Ok(n)
}

/// Claim due deliveries, attempt them, and wait for them all; returns how many ran.
pub async fn run_due(s: &WebhooksState) -> Result<usize> {
    let jobs = claim(s, BATCH).await?;
    let n = jobs.len();
    let mut handles = Vec::with_capacity(n);
    for j in jobs {
        let slot = s
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| floor_core::Error::Internal(e.into()))?;
        handles.push(start(s, j, slot));
    }
    for h in handles {
        let _ = h.await;
    }
    Ok(n)
}

/// Deliveries left `delivering` by a floord that stopped mid-attempt go back in the queue.
async fn recover(s: &WebhooksState) -> Result<()> {
    sqlx::query(
        "UPDATE webhooks.deliveries SET status = 'retrying', next_attempt_at = now()
         WHERE status = 'delivering' AND updated_at < now() - interval '2 minutes'",
    )
    .execute(&s.db)
    .await?;
    Ok(())
}

async fn prune(s: &WebhooksState) -> Result<u64> {
    let done = sqlx::query(
        "DELETE FROM webhooks.events ev
         WHERE ev.created_at < now() - make_interval(days => $1)
           AND NOT EXISTS (SELECT 1 FROM webhooks.deliveries d WHERE d.event_id = ev.id
                           AND (d.status IN ('pending', 'delivering', 'retrying')
                                OR (d.status = 'failed'
                                    AND d.updated_at > now() - make_interval(days => $2))))",
    )
    .bind(KEEP_DAYS)
    .bind(KEEP_FAILED_DAYS)
    .execute(&s.db)
    .await?;
    Ok(done.rows_affected())
}

pub(crate) fn spawn(s: WebhooksState) {
    let worker = s.clone();
    tokio::spawn(async move {
        let _ = recover(&worker).await;
        loop {
            // Deliveries run in their own tasks; a slow endpoint holds only its own slots.
            match fill_slots(&worker).await {
                // A full batch: there may be more waiting.
                Ok(n) if n as i64 >= BATCH => continue,
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "delivering webhooks failed"),
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), worker.wake.notified()).await;
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let _ = recover(&s).await;
            floor_jobs::platform::run(&s.db, "webhooks.retention", "hourly", async {
                let n = prune(&s).await?;
                Ok((n > 0).then(|| format!("{n} old events removed")))
            })
            .await;
        }
    });
}

// --- the delivery log ------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct LogRow {
    id: Uuid,
    event_id: Uuid,
    event: String,
    project: String,
    endpoint_id: Uuid,
    url: String,
    status: String,
    attempts: i32,
    created_at: OffsetDateTime,
    next_attempt_at: Option<OffsetDateTime>,
    last_status_code: Option<i32>,
    last_error: Option<String>,
    last_latency_ms: Option<i32>,
    delivered_at: Option<OffsetDateTime>,
}

impl From<LogRow> for WebhookDelivery {
    fn from(r: LogRow) -> Self {
        Self {
            id: r.id,
            event_id: r.event_id,
            event: r.event,
            project: r.project,
            endpoint_id: r.endpoint_id,
            url: r.url,
            status: match r.status.as_str() {
                "delivered" => DeliveryStatus::Delivered,
                "failed" => DeliveryStatus::Failed,
                "retrying" => DeliveryStatus::Retrying,
                _ => DeliveryStatus::Pending,
            },
            attempts: r.attempts,
            created_at: r.created_at,
            next_attempt_at: r.next_attempt_at,
            last_status_code: r.last_status_code,
            last_error: r.last_error,
            last_latency_ms: r.last_latency_ms,
            delivered_at: r.delivered_at,
        }
    }
}

macro_rules! select_log {
    ($tail:literal) => {
        concat!(
            "SELECT d.id, d.event_id, ev.type AS event, p.slug AS project, d.endpoint_id, e.url,
                    d.status, d.attempts, d.created_at, d.next_attempt_at, d.last_status_code,
                    d.last_error, d.last_latency_ms, d.delivered_at
             FROM webhooks.deliveries d
             JOIN webhooks.events ev ON ev.id = d.event_id
             JOIN webhooks.endpoints e ON e.id = d.endpoint_id
             JOIN core.projects p ON p.id = ev.project_id ",
            $tail
        )
    };
}

/// Which deliveries the log shows.
#[derive(Debug, Default)]
pub struct Filter<'a> {
    /// pending, delivered, retrying or failed.
    pub status: Option<&'a str>,
    pub endpoint: Option<Uuid>,
    /// The last delivery of the page before.
    pub before: Option<Uuid>,
    pub limit: Option<i64>,
}

/// The delivery log, newest first.
pub async fn list(
    s: &WebhooksState,
    slug: Option<&str>,
    filter: Filter<'_>,
) -> Result<Vec<WebhookDelivery>> {
    if let Some(st) = filter.status
        && !matches!(st, "pending" | "delivered" | "retrying" | "failed")
    {
        return Err(Error::invalid(
            "status must be pending, delivered, retrying or failed",
        ));
    }
    // A delivery mid-attempt reads as pending.
    let rows: Vec<LogRow> = sqlx::query_as(select_log!(
        "WHERE ($1::text IS NULL OR p.slug = $1)
           AND ($2::text IS NULL OR d.status = $2
                OR ($2 = 'pending' AND d.status = 'delivering'))
           AND ($3::uuid IS NULL OR d.endpoint_id = $3)
           AND ($4::uuid IS NULL OR (d.created_at, d.id) <
                (SELECT b.created_at, b.id FROM webhooks.deliveries b WHERE b.id = $4))
         ORDER BY d.created_at DESC, d.id DESC LIMIT $5"
    ))
    .bind(slug)
    .bind(filter.status)
    .bind(filter.endpoint)
    .bind(filter.before)
    .bind(filter.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn detail(
    s: &WebhooksState,
    slug: Option<&str>,
    id: Uuid,
) -> Result<WebhookDeliveryDetail> {
    let row: Option<LogRow> = sqlx::query_as(select_log!(
        "WHERE d.id = $1 AND ($2::text IS NULL OR p.slug = $2)"
    ))
    .bind(id)
    .bind(slug)
    .fetch_optional(&s.db)
    .await?;
    let row = row.ok_or_else(|| Error::not_found("no such delivery"))?;
    let (data, at, response): (Json<Value>, OffsetDateTime, Option<String>) = sqlx::query_as(
        "SELECT ev.data, ev.created_at, d.last_response FROM webhooks.deliveries d
         JOIN webhooks.events ev ON ev.id = d.event_id WHERE d.id = $1",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    let delivery: WebhookDelivery = row.into();
    Ok(WebhookDeliveryDetail {
        body: body(
            delivery.event_id,
            &delivery.event,
            &delivery.project,
            at,
            &data.0,
        ),
        last_response: response,
        delivery,
    })
}

/// Put deliveries back in the queue with a fresh set of attempts.
pub async fn redeliver(s: &WebhooksState, slug: Option<&str>, ids: &[Uuid]) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE webhooks.deliveries d SET status = 'pending', attempts = 0, next_attempt_at = now(),
                updated_at = now()
         FROM webhooks.events ev, core.projects p
         WHERE ev.id = d.event_id AND p.id = ev.project_id AND d.id = ANY($1)
           AND ($2::text IS NULL OR p.slug = $2) AND d.status IN ('failed', 'delivered', 'retrying')",
    )
    .bind(ids)
    .bind(slug)
    .execute(&s.db)
    .await?;
    s.wake.notify_one();
    Ok(done.rows_affected())
}

/// Every failed delivery (optionally of one project).
pub async fn redeliver_failed(s: &WebhooksState, slug: Option<&str>) -> Result<u64> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT d.id FROM webhooks.deliveries d JOIN webhooks.events ev ON ev.id = d.event_id
         JOIN core.projects p ON p.id = ev.project_id
         WHERE d.status = 'failed' AND ($1::text IS NULL OR p.slug = $1)",
    )
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    redeliver(s, slug, &ids).await
}

/// A `webhook.test` event to one endpoint.
pub async fn test(s: &WebhooksState, slug: &str, endpoint: Uuid, actor: &str) -> Result<Uuid> {
    endpoints::get(s, slug, endpoint).await?;
    let n = emit(
        s,
        Uuid::now_v7(),
        slug,
        "webhook.test",
        json!({ "message": "A test event from Floor", "sent_by": actor }),
        Some(endpoint),
    )
    .await?;
    if n == 0 {
        return Err(Error::conflict(
            "this endpoint is disabled; enable it to send a test",
        ));
    }
    let id: Uuid = sqlx::query_scalar(
        "SELECT id FROM webhooks.deliveries WHERE endpoint_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(endpoint)
    .fetch_one(&s.db)
    .await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_hmac_sha256() {
        // HMAC-SHA256("key", "1700000000.{}"), computed with Python's hmac module.
        assert_eq!(
            signature(b"key", 1_700_000_000, "{}"),
            "t=1700000000,v1=9d713ed406bb7076d4123f0dc2c39d2df5c654ed4b0cd56b52c8b4c940bd63ae"
        );
        assert_eq!(BACKOFF.iter().sum::<u64>(), 85_350, "about 24 hours");
        assert_eq!(BACKOFF.len() + 1, MAX_ATTEMPTS as usize);
    }
}
