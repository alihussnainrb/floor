//! Webhook endpoints: where each project wants its events, and the secret that signs them.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::{CreateWebhook, UpdateWebhook, WebhookEndpoint, WebhookSecret};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{WebhooksState, check_patterns};

pub const SECRET_PREFIX: &str = "whsec_";

fn new_secret() -> Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| Error::Internal(anyhow::anyhow!("os rng: {e}")))?;
    Ok(format!("{SECRET_PREFIX}{}", URL_SAFE_NO_PAD.encode(b)))
}

/// AEAD context: the secret only opens for this endpoint of this project.
fn seal_name(id: Uuid) -> String {
    format!("webhook:{id}")
}

fn check_url(s: &WebhooksState, url: &str) -> Result<()> {
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2000
        && reqwest::Url::parse(url).is_ok_and(|u| u.host_str().is_some());
    if !ok {
        return Err(Error::invalid("the URL must be an absolute http(s) URL"));
    }
    s.check_target(url).map_err(Error::invalid)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: String,
    url: String,
    description: String,
    events: Vec<String>,
    enabled: bool,
    secret_hint: String,
    created_at: OffsetDateTime,
    created_by: String,
    last_delivery_at: Option<OffsetDateTime>,
    deliveries_24h: i64,
    delivered_24h: i64,
    failed: i64,
    retrying: i64,
}

impl From<Row> for WebhookEndpoint {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            project: r.project,
            url: r.url,
            description: r.description,
            events: r.events,
            enabled: r.enabled,
            secret_hint: r.secret_hint,
            created_at: r.created_at,
            created_by: r.created_by,
            last_delivery_at: r.last_delivery_at,
            deliveries_24h: r.deliveries_24h,
            delivered_24h: r.delivered_24h,
            failed: r.failed,
            retrying: r.retrying,
        }
    }
}

macro_rules! select_endpoints {
    ($tail:literal) => {
        concat!(
            "SELECT e.id, p.slug AS project, e.url, e.description, e.events, e.enabled,
                    e.secret_hint, e.created_at, e.created_by,
                    (SELECT max(coalesce(d.delivered_at, d.updated_at)) FROM webhooks.deliveries d
                      WHERE d.endpoint_id = e.id AND d.attempts > 0) AS last_delivery_at,
                    (SELECT count(*) FROM webhooks.deliveries d WHERE d.endpoint_id = e.id
                      AND d.status IN ('delivered', 'failed')
                      AND d.updated_at > now() - interval '24 hours') AS deliveries_24h,
                    (SELECT count(*) FROM webhooks.deliveries d WHERE d.endpoint_id = e.id
                      AND d.status = 'delivered'
                      AND d.updated_at > now() - interval '24 hours') AS delivered_24h,
                    (SELECT count(*) FROM webhooks.deliveries d WHERE d.endpoint_id = e.id
                      AND d.status = 'failed') AS failed,
                    (SELECT count(*) FROM webhooks.deliveries d WHERE d.endpoint_id = e.id
                      AND d.status = 'retrying') AS retrying
             FROM webhooks.endpoints e JOIN core.projects p ON p.id = e.project_id ",
            $tail
        )
    };
}

pub async fn list(s: &WebhooksState, slug: Option<&str>) -> Result<Vec<WebhookEndpoint>> {
    if let Some(slug) = slug {
        projects::id_for_slug(&s.db, slug).await?;
    }
    let rows: Vec<Row> = sqlx::query_as(select_endpoints!(
        "WHERE ($1::text IS NULL OR p.slug = $1) ORDER BY p.slug, e.created_at"
    ))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(s: &WebhooksState, slug: &str, id: Uuid) -> Result<WebhookEndpoint> {
    let row: Option<Row> = sqlx::query_as(select_endpoints!("WHERE p.slug = $1 AND e.id = $2"))
        .bind(slug)
        .bind(id)
        .fetch_optional(&s.db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("no such webhook endpoint in this project"))
}

pub async fn create(
    s: &WebhooksState,
    slug: &str,
    input: CreateWebhook,
    actor: &str,
) -> Result<WebhookSecret> {
    check_url(s, &input.url)?;
    check_patterns(&input.events)?;
    if input.description.chars().count() > 200 {
        return Err(Error::invalid("description is at most 200 characters"));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let id = Uuid::now_v7();
    let secret = new_secret()?;
    let sealed = s
        .secrets
        .seal(project_id, &seal_name(id), secret.as_bytes())?;
    sqlx::query(
        "INSERT INTO webhooks.endpoints
            (id, project_id, url, description, events, key_id, secret, secret_hint, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(project_id)
    .bind(&input.url)
    .bind(input.description.trim())
    .bind(&input.events)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(&secret[secret.len() - 4..])
    .bind(actor)
    .execute(&s.db)
    .await?;
    tracing::info!(project = %slug, url = %input.url, %actor, "webhook endpoint added");
    Ok(WebhookSecret {
        endpoint: get(s, slug, id).await?,
        secret,
    })
}

pub async fn update(
    s: &WebhooksState,
    slug: &str,
    id: Uuid,
    input: UpdateWebhook,
) -> Result<WebhookEndpoint> {
    if let Some(u) = &input.url {
        check_url(s, u)?;
    }
    if input
        .description
        .as_ref()
        .is_some_and(|d| d.chars().count() > 200)
    {
        return Err(Error::invalid("description is at most 200 characters"));
    }
    if let Some(e) = &input.events {
        check_patterns(e)?;
    }
    let done = sqlx::query(
        "UPDATE webhooks.endpoints e SET url = coalesce($3, e.url),
                description = coalesce($4, e.description), events = coalesce($5, e.events),
                enabled = coalesce($6, e.enabled)
         FROM core.projects p WHERE p.id = e.project_id AND p.slug = $1 AND e.id = $2",
    )
    .bind(slug)
    .bind(id)
    .bind(input.url.as_deref())
    .bind(input.description.as_deref().map(str::trim))
    .bind(input.events.as_deref())
    .bind(input.enabled)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such webhook endpoint in this project"));
    }
    get(s, slug, id).await
}

pub async fn delete(s: &WebhooksState, slug: &str, id: Uuid) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM webhooks.endpoints e USING core.projects p
         WHERE p.id = e.project_id AND p.slug = $1 AND e.id = $2",
    )
    .bind(slug)
    .bind(id)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such webhook endpoint in this project"));
    }
    Ok(())
}

/// A new signing secret; the old one stops working at once.
pub async fn rotate(s: &WebhooksState, slug: &str, id: Uuid, actor: &str) -> Result<WebhookSecret> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let secret = new_secret()?;
    let sealed = s
        .secrets
        .seal(project_id, &seal_name(id), secret.as_bytes())?;
    let done = sqlx::query(
        "UPDATE webhooks.endpoints SET key_id = $3, secret = $4, secret_hint = $5,
                secret_rotated_at = now()
         WHERE project_id = $1 AND id = $2",
    )
    .bind(project_id)
    .bind(id)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(&secret[secret.len() - 4..])
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such webhook endpoint in this project"));
    }
    tracing::info!(project = %slug, endpoint = %id, %actor, "webhook secret rotated");
    Ok(WebhookSecret {
        endpoint: get(s, slug, id).await?,
        secret,
    })
}

/// The endpoint's secret, for signing.
pub(crate) fn open_secret(
    s: &WebhooksState,
    project_id: Uuid,
    id: Uuid,
    key_id: i16,
    bytes: Vec<u8>,
) -> Result<Vec<u8>> {
    Ok(s.secrets
        .open(project_id, &seal_name(id), &Sealed { key_id, bytes })?)
}
