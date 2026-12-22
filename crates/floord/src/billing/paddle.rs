//! Paddle Billing: the few API calls Floor makes (a checkout, usage charges, cancel at period
//! end, take back a cancel, a transaction to update the card), and its webhooks, which are how a
//! team's plan, card and receipts reach Floor. Card details only ever go into Paddle's own
//! checkout. Setting an account up is in `setup.rs`.

use floor_core::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgConnection;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

/// How far a webhook's timestamp may be from now: Paddle signs each delivery as it sends it.
const SIGNATURE_WINDOW_SECS: i64 = 300;

/// The least Paddle takes in one payment (USD). Usage billed with a renewal is always above it,
/// thanks to the base; a last charge on its own may not be.
pub const MINIMUM_CENTS: i64 = 70;

/// Why a call to Paddle failed.
#[derive(Debug, Clone)]
pub enum Failure {
    /// Paddle answered with an error: nothing happened there.
    Refused {
        status: u16,
        code: String,
        detail: String,
    },
    /// No answer, or one Floor can't read: it may or may not have happened.
    Unknown(String),
}

impl Failure {
    pub fn code(&self) -> &str {
        match self {
            Self::Refused { code, .. } => code,
            Self::Unknown(_) => "",
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused {
                status,
                code,
                detail,
            } => write!(f, "Paddle said {status} {code}: {detail}"),
            Self::Unknown(why) => write!(f, "can't reach Paddle: {why}"),
        }
    }
}

impl From<Failure> for Error {
    fn from(f: Failure) -> Self {
        Error::Upstream(f.to_string())
    }
}

/// Paddle's API with a key: what the server and the setup command share.
#[derive(Clone)]
pub struct Api {
    base: String,
    key: String,
    http: reqwest::Client,
}

impl Api {
    pub fn new(sandbox: bool, key: &str) -> Self {
        Self::at(
            if sandbox {
                "https://sandbox-api.paddle.com"
            } else {
                "https://api.paddle.com"
            },
            key,
        )
    }

    pub fn at(base: &str, key: &str) -> Self {
        Self {
            base: base.to_owned(),
            key: key.to_owned(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("http client"),
        }
    }

    pub async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> std::result::Result<Value, Failure> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.key)
            .header("Paddle-Version", "1");
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req
            .send()
            .await
            .map_err(|e| Failure::Unknown(e.to_string()))?;
        let status = res.status();
        let v: std::result::Result<Value, _> = res.json().await;
        if status.is_success() {
            return v.map_err(|e| Failure::Unknown(e.to_string()));
        }
        // A gateway's 5xx says nothing about whether the request was carried out.
        if status.is_server_error() {
            return Err(Failure::Unknown(format!("it answered {status}")));
        }
        let v = v.unwrap_or(Value::Null);
        Err(Failure::Refused {
            status: status.as_u16(),
            code: v["error"]["code"].as_str().unwrap_or("error").to_owned(),
            detail: v["error"]["detail"]
                .as_str()
                .unwrap_or("no detail")
                .to_owned(),
        })
    }

    pub async fn get(&self, path: &str) -> std::result::Result<Value, Failure> {
        self.call(reqwest::Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> std::result::Result<Value, Failure> {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> std::result::Result<Value, Failure> {
        self.call(reqwest::Method::PATCH, path, Some(body)).await
    }
}

#[derive(Clone)]
pub struct Paddle {
    pub environment: String,
    pub client_token: String,
    pub base_price_id: String,
    pub usage_product_id: String,
    api: Api,
    webhook_secret: String,
}

impl Paddle {
    pub fn new(c: &crate::config::PaddleConfig) -> Self {
        Self {
            environment: c.environment.clone(),
            client_token: c.client_token.clone(),
            base_price_id: c.base_price_id.clone(),
            usage_product_id: c.usage_product_id.clone(),
            api: Api::new(c.environment != "production", c.api_key.expose()),
            webhook_secret: c.webhook_secret.expose().to_owned(),
        }
    }

    /// Against a stand-in for Paddle's API.
    #[cfg(test)]
    pub fn test(base: &str) -> Self {
        Self {
            environment: "sandbox".into(),
            client_token: "test_token".into(),
            base_price_id: "pri_base".into(),
            usage_product_id: "pro_usage".into(),
            api: Api::at(base, "pdl_sdbx_apikey_test"),
            webhook_secret: "pdl_ntfset_test".into(),
        }
    }

    pub fn sandbox(&self) -> bool {
        self.environment != "production"
    }

    pub fn environment(&self) -> &'static str {
        if self.sandbox() {
            "sandbox"
        } else {
            "production"
        }
    }

    /// What checkouts carry so that the subscription and its events come back to the team.
    /// Signed: Paddle.js can open a checkout with any custom data, so an id alone would let
    /// someone's browser put a subscription on another team.
    pub fn custom_data(&self, org: Uuid) -> Value {
        json!({ "org_id": org, "org_sig": hex::encode(self.org_mac(org).finalize().into_bytes()) })
    }

    fn org_mac(&self, org: Uuid) -> Hmac<Sha256> {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(self.webhook_secret.as_bytes())
            .expect("HMAC takes any key");
        mac.update(format!("floor-org:{org}").as_bytes());
        mac
    }

    /// The team a checkout's custom data names, if Floor signed it.
    fn signed_org(&self, custom_data: &Value) -> Option<Uuid> {
        let org = Uuid::parse_str(custom_data["org_id"].as_str()?).ok()?;
        let sig = hex::decode(custom_data["org_sig"].as_str()?).ok()?;
        self.org_mac(org).verify_slice(&sig).ok()?;
        Some(org)
    }

    /// A transaction for Paddle.js to open: the base price, for this team.
    pub async fn checkout(&self, org: Uuid) -> Result<String> {
        let v = self
            .api
            .post(
                "/transactions",
                json!({
                    "items": [{ "price_id": self.base_price_id, "quantity": 1 }],
                    "custom_data": self.custom_data(org),
                }),
            )
            .await?;
        id_of(&v, "transaction")
    }

    /// Where a checkout opened earlier stands.
    pub async fn checkout_state(&self, transaction: &str) -> Result<CheckoutState> {
        let v = match self.api.get(&format!("/transactions/{transaction}")).await {
            Ok(v) => v,
            // From another Paddle account (sandbox, before going live), or gone.
            Err(Failure::Refused { status: 404, .. }) => return Ok(CheckoutState::Gone),
            Err(e) => return Err(e.into()),
        };
        let d = &v["data"];
        let same_price = d["items"]
            .as_array()
            .is_some_and(|i| i.len() == 1 && i[0]["price"]["id"] == self.base_price_id.as_str());
        Ok(match d["status"].as_str() {
            Some("draft" | "ready") if same_price => CheckoutState::Open,
            Some("billed" | "paid" | "completed") => CheckoutState::Paid,
            _ => CheckoutState::Gone,
        })
    }

    /// Adds a period's usage to the subscription. Paddle bills it with the renewal, or at once
    /// for a team that is leaving Paid (Paddle forgives what waits for a renewal when a
    /// subscription ends).
    pub async fn charge_usage(
        &self,
        subscription: &str,
        cents: i64,
        what: &str,
        immediately: bool,
    ) -> std::result::Result<(), Failure> {
        self.api
            .post(
                &format!("/subscriptions/{subscription}/charge"),
                json!({
                    "effective_from": if immediately { "immediately" } else { "next_billing_period" },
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
                }),
            )
            .await?;
        Ok(())
    }

    /// Whether this period's usage is already on the subscription: waiting for its renewal, or
    /// charged at once since the period began. Asked before trying again a charge whose answer
    /// never came, so nobody pays twice.
    pub async fn usage_charged(
        &self,
        subscription: &str,
        immediately: bool,
        since: OffsetDateTime,
    ) -> std::result::Result<bool, Failure> {
        let usage = self.usage_product_id.as_str();
        if immediately {
            let since = since
                .format(&Rfc3339)
                .map_err(|e| Failure::Unknown(e.to_string()))?;
            let v = self
                .api
                .get(&format!(
                    "/transactions?subscription_id={subscription}&origin=subscription_charge\
                     &status=billed,paid,completed&created_at%5BGTE%5D={since}&per_page=30"
                ))
                .await?;
            return Ok(v["data"].as_array().is_some_and(|list| {
                list.iter()
                    .flat_map(|t| t["items"].as_array().into_iter().flatten())
                    .any(|i| i["price"]["product_id"] == usage)
            }));
        }
        let v = self
            .api
            .get(&format!(
                "/subscriptions/{subscription}?include=next_transaction"
            ))
            .await?;
        Ok(v["data"]["next_transaction"]["details"]["line_items"]
            .as_array()
            .is_some_and(|lines| lines.iter().any(|l| l["product"]["id"] == usage)))
    }

    /// Moves the team to Free when the period ends.
    pub async fn cancel_at_period_end(&self, subscription: &str) -> Result<Option<OffsetDateTime>> {
        let v = self
            .api
            .post(
                &format!("/subscriptions/{subscription}/cancel"),
                json!({ "effective_from": "next_billing_period" }),
            )
            .await?;
        Ok(at(&v["data"]["scheduled_change"]["effective_at"]))
    }

    /// Ends a subscription at once.
    pub async fn cancel_now(&self, subscription: &str) -> Result<()> {
        let done = self
            .api
            .post(
                &format!("/subscriptions/{subscription}/cancel"),
                json!({ "effective_from": "immediately" }),
            )
            .await;
        match done {
            Ok(_) => Ok(()),
            Err(e) if e.code() == "subscription_update_when_canceled" => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Takes back a scheduled cancel.
    pub async fn keep(&self, subscription: &str) -> Result<()> {
        self.api
            .patch(
                &format!("/subscriptions/{subscription}"),
                json!({ "scheduled_change": null }),
            )
            .await?;
        Ok(())
    }

    /// A transaction Paddle.js opens to change the card on file.
    pub async fn card_change(&self, subscription: &str) -> Result<String> {
        let v = self
            .api
            .get(&format!(
                "/subscriptions/{subscription}/update-payment-method-transaction"
            ))
            .await?;
        id_of(&v, "transaction")
    }

    /// A short-lived link to a transaction's PDF invoice (Paddle's receipt).
    pub async fn invoice_url(&self, transaction: &str) -> Result<String> {
        let v = match self
            .api
            .get(&format!("/transactions/{transaction}/invoice"))
            .await
        {
            Ok(v) => v,
            // Paddle makes the invoice a little after the payment.
            Err(Failure::Refused { status: 404, .. }) => {
                return Err(Error::conflict(
                    "Paddle is still making this receipt: try again in a minute",
                ));
            }
            Err(e) => return Err(e.into()),
        };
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

/// Where a checkout opened earlier stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutState {
    /// Not paid yet: open it again.
    Open,
    /// Paid: its subscription is on its way.
    Paid,
    /// Canceled, or for another price: make a new one.
    Gone,
}

fn id_of(v: &Value, what: &str) -> Result<String> {
    v["data"]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Upstream(format!("Paddle sent no {what}")))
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

/// The team an event is about: the one whose subscription it is, or the one Floor signed into
/// the checkout.
async fn org_of(db: &mut PgConnection, paddle: &Paddle, data: &Value) -> Result<Option<Uuid>> {
    let sub = data["subscription_id"]
        .as_str()
        .or_else(|| data["id"].as_str().filter(|id| id.starts_with("sub_")));
    if let Some(sub) = sub {
        let known: Option<Uuid> = sqlx::query_scalar(
            "SELECT org_id FROM billing.accounts WHERE paddle_subscription_id = $1",
        )
        .bind(sub)
        .fetch_optional(&mut *db)
        .await?;
        if known.is_some() {
            return Ok(known);
        }
    }
    let Some(org) = paddle.signed_org(&data["custom_data"]) else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT id FROM identity.orgs WHERE id = $1")
            .bind(org)
            .fetch_optional(&mut *db)
            .await?,
    )
}

/// Handles one webhook event (already verified) in the caller's transaction. Returns what it
/// did, for the log. `limit_cents` is the spend limit a new team starts with.
pub async fn handle(
    db: &mut PgConnection,
    paddle: &Paddle,
    event: &Value,
    limit_cents: i64,
) -> Result<String> {
    let kind = event["event_type"].as_str().unwrap_or("");
    let data = &event["data"];
    if !kind.starts_with("subscription.") && !kind.starts_with("transaction.") {
        return Ok("ignored".into());
    }
    let Some(org) = org_of(db, paddle, data).await? else {
        return Ok("not for a team Floor knows".into());
    };
    let when = at(&event["occurred_at"]).unwrap_or_else(OffsetDateTime::now_utc);
    // The team's row, held until this event is applied: events come at once and out of order.
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, spend_limit_cents) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(org)
    .bind(i32::try_from(limit_cents).unwrap_or(i32::MAX))
    .execute(&mut *db)
    .await?;
    if kind.starts_with("subscription.") {
        subscription(db, paddle, org, kind, when, data).await
    } else {
        transaction(db, org, when, data).await
    }
}

async fn subscription(
    db: &mut PgConnection,
    paddle: &Paddle,
    org: Uuid,
    kind: &str,
    when: OffsetDateTime,
    d: &Value,
) -> Result<String> {
    let Some(id) = d["id"].as_str() else {
        return Ok("no subscription id".into());
    };
    let status = d["status"].as_str().unwrap_or("active");
    let paid = matches!(status, "active" | "trialing" | "past_due" | "paused");
    let (known, known_status, newest): (Option<String>, Option<String>, Option<OffsetDateTime>) =
        sqlx::query_as(
            "SELECT paddle_subscription_id, subscription_status, subscription_event_at
               FROM billing.accounts WHERE org_id = $1 FOR UPDATE",
        )
        .bind(org)
        .fetch_one(&mut *db)
        .await?;
    if let Some(known) = known.filter(|k| k != id) {
        let live = known_status.as_deref().is_some_and(|s| s != "canceled");
        if live && paid && kind == "subscription.created" {
            // The team already pays: a second subscription would charge it twice a month.
            paddle.cancel_now(id).await?;
            tracing::error!(
                %org, kept = %known, canceled = %id,
                "a team checked out twice: the second subscription is canceled; refund its payment in Paddle"
            );
            return Ok(format!("second subscription {id} canceled"));
        }
        if live || !paid {
            return Ok(format!("subscription {id} isn't the team's current one"));
        }
    }
    if newest.is_some_and(|n| n > when) {
        return Ok("older than what Floor knows".into());
    }
    let cancel_at = (d["scheduled_change"]["action"].as_str() == Some("cancel"))
        .then(|| at(&d["scheduled_change"]["effective_at"]))
        .flatten();
    sqlx::query(
        "UPDATE billing.accounts SET
            plan = $2,
            paddle_customer_id = COALESCE($3, paddle_customer_id),
            paddle_subscription_id = $4,
            subscription_status = $5,
            cancel_at = $6,
            paid_since = CASE WHEN $2 = 'paid' THEN COALESCE(paid_since, now()) END,
            -- Back on Free: its periods are calendar months again.
            period_start = CASE WHEN $2 = 'paid' THEN COALESCE($7, period_start) END,
            period_end = CASE WHEN $2 = 'paid' THEN COALESCE($8, period_end) END,
            -- A new period starts over: the limit and its emails are per period.
            limit_reached_at = CASE WHEN $2 = 'paid' AND $7 IS NOT DISTINCT FROM period_start
                                    THEN limit_reached_at END,
            past_due_since = CASE WHEN $5 = 'past_due' THEN COALESCE(past_due_since, now()) END,
            checkout_transaction_id = NULL,
            subscription_event_at = $9,
            updated_at = now()
          WHERE org_id = $1",
    )
    .bind(org)
    .bind(if paid { "paid" } else { "free" })
    .bind(d["customer_id"].as_str())
    .bind(id)
    .bind(status)
    .bind(cancel_at)
    .bind(at(&d["current_billing_period"]["starts_at"]))
    .bind(at(&d["current_billing_period"]["ends_at"]))
    .bind(when)
    .execute(&mut *db)
    .await?;
    Ok(format!("subscription {status}"))
}

async fn transaction(
    db: &mut PgConnection,
    org: Uuid,
    when: OffsetDateTime,
    d: &Value,
) -> Result<String> {
    let Some(id) = d["id"].as_str() else {
        return Ok("no transaction id".into());
    };
    let status = d["status"].as_str().unwrap_or("draft");
    let done = format!("transaction {status}");
    let total = d["details"]["totals"]["grand_total"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    // A receipt is money asked for or taken: not a checkout that's only open, nor a card change
    // for nothing.
    if total > 0 && matches!(status, "billed" | "paid" | "completed" | "past_due") {
        sqlx::query(
            "INSERT INTO billing.receipts
                (id, org_id, status, amount_cents, currency, invoice_number, billed_at, period_start, period_end, event_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status, amount_cents = EXCLUDED.amount_cents,
                invoice_number = COALESCE(EXCLUDED.invoice_number, billing.receipts.invoice_number),
                billed_at = COALESCE(EXCLUDED.billed_at, billing.receipts.billed_at),
                event_at = EXCLUDED.event_at, updated_at = now()
              WHERE billing.receipts.event_at IS NULL OR billing.receipts.event_at <= EXCLUDED.event_at",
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
        .bind(when)
        .execute(&mut *db)
        .await?;
    } else if status == "canceled" {
        sqlx::query(
            "UPDATE billing.receipts SET status = 'canceled', event_at = $2, updated_at = now()
              WHERE id = $1 AND (event_at IS NULL OR event_at <= $2)",
        )
        .bind(id)
        .bind(when)
        .execute(&mut *db)
        .await?;
    }
    // The card it was paid with, for the Billing page. A first payment's event can come before
    // its subscription's.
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
            (Some(m), Some(y)) => Some(format!("{m:02}/{:02}", y % 100)),
            _ => None,
        };
        sqlx::query(
            "UPDATE billing.accounts SET card_brand = $2, card_last4 = $3, card_expires = $4,
                    card_event_at = $5, updated_at = now()
              WHERE org_id = $1 AND (card_event_at IS NULL OR card_event_at <= $5)",
        )
        .bind(org)
        .bind(card["type"].as_str())
        .bind(card["last4"].as_str())
        .bind(expires)
        .bind(when)
        .execute(&mut *db)
        .await?;
    }
    Ok(done)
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
