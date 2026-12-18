//! Paddle Billing: the few API calls Floor makes (charge usage, cancel at period end, take back
//! a cancel, a transaction to update the card), and its webhooks, which are how a team's plan,
//! card and receipts reach Floor. Card details only ever go into Paddle's own checkout.

use floor_core::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

/// How far a webhook's timestamp may be from now: Paddle signs each delivery as it sends it.
const SIGNATURE_WINDOW_SECS: i64 = 300;

#[derive(Clone)]
pub struct Paddle {
    pub environment: String,
    pub client_token: String,
    pub base_price_id: String,
    pub usage_product_id: String,
    api_key: String,
    webhook_secret: String,
    http: reqwest::Client,
}

impl Paddle {
    pub fn new(c: &crate::config::PaddleConfig) -> Self {
        Self {
            environment: c.environment.clone(),
            client_token: c.client_token.clone(),
            base_price_id: c.base_price_id.clone(),
            usage_product_id: c.usage_product_id.clone(),
            api_key: c.api_key.expose().to_owned(),
            webhook_secret: c.webhook_secret.expose().to_owned(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("http client"),
        }
    }

    pub fn sandbox(&self) -> bool {
        self.environment != "production"
    }

    fn base(&self) -> &'static str {
        if self.sandbox() {
            "https://sandbox-api.paddle.com"
        } else {
            "https://api.paddle.com"
        }
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base()))
            .bearer_auth(&self.api_key);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req
            .send()
            .await
            .map_err(|e| Error::Upstream(format!("can't reach Paddle: {e}")))?;
        let status = res.status();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let why = v["error"]["detail"].as_str().unwrap_or("no detail");
            return Err(Error::Upstream(format!("Paddle said {status}: {why}")));
        }
        Ok(v)
    }

    /// Adds a period's usage to the subscription: Paddle bills it with the renewal.
    pub async fn charge_usage(&self, subscription: &str, cents: i64, what: &str) -> Result<()> {
        self.call(
            reqwest::Method::POST,
            &format!("/subscriptions/{subscription}/charge"),
            Some(json!({
                "effective_from": "next_billing_period",
                "items": [{
                    "quantity": 1,
                    "price": {
                        "description": what,
                        "name": "Usage",
                        "product_id": self.usage_product_id,
                        "tax_mode": "account_setting",
                        "unit_price": { "amount": cents.to_string(), "currency_code": "USD" },
                    }
                }]
            })),
        )
        .await?;
        Ok(())
    }

    /// Moves the team to Free when the period ends.
    pub async fn cancel_at_period_end(&self, subscription: &str) -> Result<Option<OffsetDateTime>> {
        let v = self
            .call(
                reqwest::Method::POST,
                &format!("/subscriptions/{subscription}/cancel"),
                Some(json!({ "effective_from": "next_billing_period" })),
            )
            .await?;
        Ok(at(&v["data"]["scheduled_change"]["effective_at"]))
    }

    /// Takes back a scheduled cancel.
    pub async fn keep(&self, subscription: &str) -> Result<()> {
        self.call(
            reqwest::Method::PATCH,
            &format!("/subscriptions/{subscription}"),
            Some(json!({ "scheduled_change": null })),
        )
        .await?;
        Ok(())
    }

    /// A transaction Paddle.js opens to change the card on file.
    pub async fn card_change(&self, subscription: &str) -> Result<String> {
        let v = self
            .call(
                reqwest::Method::GET,
                &format!("/subscriptions/{subscription}/update-payment-method-transaction"),
                None,
            )
            .await?;
        v["data"]["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::Upstream("Paddle sent no transaction".into()))
    }

    /// A short-lived link to a transaction's PDF invoice (Paddle's receipt).
    pub async fn invoice_url(&self, transaction: &str) -> Result<String> {
        let v = self
            .call(
                reqwest::Method::GET,
                &format!("/transactions/{transaction}/invoice"),
                None,
            )
            .await?;
        v["data"]["url"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::Upstream("Paddle sent no invoice link".into()))
    }

    /// Checks `Paddle-Signature: ts=<unix>;h1=<hex HMAC-SHA256(secret, "<ts>:<body>")>`.
    pub fn verify(&self, header: &str, body: &[u8], now: i64) -> bool {
        verify(&self.webhook_secret, header, body, now)
    }
}

pub fn verify(secret: &str, header: &str, body: &[u8], now: i64) -> bool {
    let mut ts = None;
    let mut sigs = Vec::new();
    for part in header.split(';') {
        match part.trim().split_once('=') {
            Some(("ts", v)) => ts = v.parse::<i64>().ok(),
            Some(("h1", v)) => sigs.push(v.to_owned()),
            _ => {}
        }
    }
    let Some(ts) = ts else { return false };
    if (now - ts).abs() > SIGNATURE_WINDOW_SECS {
        return false;
    }
    sigs.iter().any(|sig| {
        let Ok(sig) = hex::decode(sig) else {
            return false;
        };
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(ts.to_string().as_bytes());
        mac.update(b":");
        mac.update(body);
        mac.verify_slice(&sig).is_ok()
    })
}

fn at(v: &Value) -> Option<OffsetDateTime> {
    v.as_str()
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
}

/// The team an event is about: its `custom_data.org_id` (set at checkout), or the subscription
/// Floor already knows.
async fn org_of(db: &PgPool, data: &Value) -> Result<Option<Uuid>> {
    if let Some(id) = data["custom_data"]["org_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
    {
        let known: Option<Uuid> = sqlx::query_scalar("SELECT id FROM identity.orgs WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?;
        if known.is_some() {
            return Ok(known);
        }
    }
    let sub = data["subscription_id"]
        .as_str()
        .or_else(|| data["id"].as_str().filter(|id| id.starts_with("sub_")));
    Ok(match sub {
        Some(sub) => {
            sqlx::query_scalar(
                "SELECT org_id FROM billing.accounts WHERE paddle_subscription_id = $1",
            )
            .bind(sub)
            .fetch_optional(db)
            .await?
        }
        None => None,
    })
}

/// Handles one webhook event (already verified). Returns what it did, for the event log.
pub async fn handle(db: &PgPool, event: &Value) -> Result<String> {
    let kind = event["event_type"].as_str().unwrap_or("");
    let data = &event["data"];
    let Some(org) = org_of(db, data).await? else {
        return Ok("not for a team Floor knows".into());
    };
    if kind.starts_with("subscription.") {
        subscription(db, org, data).await?;
        Ok(format!(
            "subscription {}",
            data["status"].as_str().unwrap_or("?")
        ))
    } else if kind.starts_with("transaction.") {
        transaction(db, org, data).await?;
        Ok(format!(
            "transaction {}",
            data["status"].as_str().unwrap_or("?")
        ))
    } else {
        Ok("ignored".into())
    }
}

async fn subscription(db: &PgPool, org: Uuid, d: &Value) -> Result<()> {
    let status = d["status"].as_str().unwrap_or("active");
    let paid = matches!(status, "active" | "trialing" | "past_due" | "paused");
    let cancel_at = (d["scheduled_change"]["action"].as_str() == Some("cancel"))
        .then(|| at(&d["scheduled_change"]["effective_at"]))
        .flatten();
    sqlx::query(
        "INSERT INTO billing.accounts
            (org_id, plan, paddle_customer_id, paddle_subscription_id, subscription_status, cancel_at,
             paid_since, period_start, period_end, past_due_since)
         VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $2 = 'paid' THEN now() END, $7, $8,
                 CASE WHEN $5 = 'past_due' THEN now() END)
         ON CONFLICT (org_id) DO UPDATE SET
            plan = EXCLUDED.plan,
            paddle_customer_id = COALESCE(EXCLUDED.paddle_customer_id, billing.accounts.paddle_customer_id),
            paddle_subscription_id = EXCLUDED.paddle_subscription_id,
            subscription_status = EXCLUDED.subscription_status,
            cancel_at = EXCLUDED.cancel_at,
            paid_since = CASE WHEN EXCLUDED.plan = 'paid'
                              THEN COALESCE(billing.accounts.paid_since, now()) END,
            period_start = COALESCE(EXCLUDED.period_start, billing.accounts.period_start),
            period_end = COALESCE(EXCLUDED.period_end, billing.accounts.period_end),
            -- A new period starts over: the limit and its emails are per period.
            limit_reached_at = CASE WHEN EXCLUDED.period_start IS DISTINCT FROM billing.accounts.period_start
                                    THEN NULL ELSE billing.accounts.limit_reached_at END,
            past_due_since = CASE WHEN EXCLUDED.subscription_status = 'past_due'
                                  THEN COALESCE(billing.accounts.past_due_since, now()) END,
            updated_at = now()",
    )
    .bind(org)
    .bind(if paid { "paid" } else { "free" })
    .bind(d["customer_id"].as_str())
    .bind(d["id"].as_str())
    .bind(status)
    .bind(cancel_at)
    .bind(at(&d["current_billing_period"]["starts_at"]))
    .bind(at(&d["current_billing_period"]["ends_at"]))
    .execute(db)
    .await?;
    if !paid {
        // Back on Free: its periods are calendar months again.
        sqlx::query(
            "UPDATE billing.accounts SET period_start = NULL, period_end = NULL, limit_reached_at = NULL
              WHERE org_id = $1",
        )
        .bind(org)
        .execute(db)
        .await?;
    }
    Ok(())
}

async fn transaction(db: &PgPool, org: Uuid, d: &Value) -> Result<()> {
    let Some(id) = d["id"].as_str() else {
        return Ok(());
    };
    let status = d["status"].as_str().unwrap_or("draft");
    // A zero-value card change is no receipt.
    if d["origin"].as_str() == Some("subscription_payment_method_change") && status != "completed" {
        return Ok(());
    }
    let total = d["details"]["totals"]["grand_total"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    if total > 0 || status == "past_due" {
        sqlx::query(
            "INSERT INTO billing.receipts
                (id, org_id, status, amount_cents, currency, invoice_number, billed_at, period_start, period_end)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status, amount_cents = EXCLUDED.amount_cents,
                invoice_number = COALESCE(EXCLUDED.invoice_number, billing.receipts.invoice_number),
                billed_at = COALESCE(EXCLUDED.billed_at, billing.receipts.billed_at), updated_at = now()",
        )
        .bind(id)
        .bind(org)
        .bind(status)
        .bind(i32::try_from(total).unwrap_or(i32::MAX))
        .bind(d["currency_code"].as_str().unwrap_or("USD"))
        .bind(d["invoice_number"].as_str())
        .bind(at(&d["billed_at"]).or_else(|| at(&d["created_at"])))
        .bind(at(&d["billing_period"]["starts_at"]))
        .bind(at(&d["billing_period"]["ends_at"]))
        .execute(db)
        .await?;
    }
    // The card it was paid with, for the Billing page.
    if let Some(card) = d["payments"]
        .as_array()
        .and_then(|p| {
            p.iter()
                .find(|p| p["status"] == "captured" || p["status"] == "authorized")
        })
        .map(|p| &p["method_details"]["card"])
        .filter(|c| c.is_object())
    {
        let expires = match (card["expiry_month"].as_i64(), card["expiry_year"].as_i64()) {
            (Some(m), Some(y)) => Some(format!("{m:02}/{}", y % 100)),
            _ => None,
        };
        sqlx::query(
            "UPDATE billing.accounts SET card_brand = $2, card_last4 = $3, card_expires = $4, updated_at = now()
              WHERE org_id = $1",
        )
        .bind(org)
        .bind(card["type"].as_str())
        .bind(card["last4"].as_str())
        .bind(expires)
        .execute(db)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, ts: i64, body: &[u8]) -> String {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}:").as_bytes());
        mac.update(body);
        format!("ts={ts};h1={}", hex::encode(mac.finalize().into_bytes()))
    }

    #[test]
    fn signatures_are_checked() {
        let body = br#"{"event_id":"evt_1"}"#;
        let header = sign("pdl_ntfset_secret", 1_000, body);
        assert!(verify("pdl_ntfset_secret", &header, body, 1_010));
        // Another secret, another body, or an old delivery: refused.
        assert!(!verify("other", &header, body, 1_010));
        assert!(!verify(
            "pdl_ntfset_secret",
            &header,
            br#"{"event_id":"evt_2"}"#,
            1_010
        ));
        assert!(!verify(
            "pdl_ntfset_secret",
            &header,
            body,
            1_000 + SIGNATURE_WINDOW_SECS + 1
        ));
        assert!(!verify("pdl_ntfset_secret", "garbage", body, 1_000));
    }
}
