//! Billing's HTTP API.
//!
//! A customer's team (console session):
//! - `GET /team/usage`: this period's usage, its bill, and per day (everyone in the team);
//! - `GET /team/billing`: the plan, card, receipts and what checkout needs (owners);
//! - `PUT /team/billing/spend-limit`: `{ "limit_cents": 5000 }`, or `null` for none (owners);
//! - `POST /team/billing/checkout`: a Paddle transaction to go Paid with, or for a team Floor
//!   gave Paid to add a card with (owners);
//! - `POST /team/billing/card`: a Paddle transaction to change the card with (owners);
//! - `GET /team/billing/receipts/{id}`: a link to a receipt's PDF (owners);
//! - `POST /team/billing/move-to-free` and `/keep-paid` (owners).
//!
//! Changes need the owner's own console session: an access token only reads.
//!
//! Super admins: `GET /admin/billing` (every team) and `GET /admin/teams/{slug}/billing`.
//! Paddle: `POST /billing/paddle`, its webhook (signed).

use std::collections::{BTreeMap, HashMap};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use floor_core::{Error, Result};
use floor_identity::Principal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::paddle::{CheckoutState, Paddle};
use super::{BillingState, Standing, account, period, standing};

pub fn team_router(state: BillingState) -> Router {
    Router::new()
        .route("/team/usage", get(team_usage))
        .route("/team/billing", get(team_billing))
        .route("/team/billing/spend-limit", put(set_limit))
        .route("/team/billing/checkout", post(checkout))
        .route("/team/billing/card", post(change_card))
        .route("/team/billing/move-to-free", post(move_to_free))
        .route("/team/billing/keep-paid", post(keep_paid))
        .route("/team/billing/receipts/{id}", get(receipt))
        .with_state(state)
}

pub fn admin_router(state: BillingState) -> Router {
    Router::new()
        .route("/billing", get(admin_billing))
        .route("/teams/{slug}/billing", get(admin_team))
        .with_state(state)
}

pub fn public_router(state: BillingState) -> Router {
    Router::new()
        .route("/billing/paddle", post(webhook))
        .with_state(state)
}

struct Caller {
    org_id: Uuid,
    email: String,
    owner: bool,
}

async fn caller(s: &BillingState, p: &Principal) -> Result<Caller> {
    let Principal::Member {
        user_id,
        email,
        org_id: Some(org_id),
        ..
    } = p
    else {
        return Err(Error::invalid(
            "this is a customer team's billing; super admins see every team's in the admin panel",
        ));
    };
    let role: Option<String> =
        sqlx::query_scalar("SELECT team_role FROM identity.users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&s.db)
            .await?;
    Ok(Caller {
        org_id: *org_id,
        email: email.clone(),
        owner: role.as_deref() == Some("owner"),
    })
}

fn owners_only(c: &Caller) -> Result<()> {
    if c.owner {
        Ok(())
    } else {
        Err(Error::forbidden(
            "only your team's owners see and change billing; ask one of them",
        ))
    }
}

/// The owner themselves, signed in to the console: an access token (the CLI, a script, an AI
/// tool) may read billing but not change what the team pays.
fn changes_billing(p: &Principal, c: &Caller) -> Result<()> {
    owners_only(c)?;
    if matches!(
        p,
        Principal::Member {
            via_token: true,
            ..
        }
    ) {
        return Err(Error::forbidden(
            "change billing in the console: an access token can only read it",
        ));
    }
    Ok(())
}

fn not_hosted(s: &BillingState) -> Result<()> {
    if s.hosted {
        Ok(())
    } else {
        Err(Error::not_found(
            "billing is part of Floor's hosted service",
        ))
    }
}

#[derive(Serialize)]
struct Day {
    /// `YYYY-MM-DD`.
    day: String,
    /// Usage past the allowance up to the end of this day, in cents.
    usage_cents: i64,
}

#[derive(Serialize)]
struct Usage {
    #[serde(flatten)]
    standing: Standing,
    days: Vec<Day>,
    currency: String,
}

/// The period day by day: what usage past the allowance had come to by each day's end.
async fn days(s: &BillingState, org: Uuid, st: &Standing, paid: bool) -> Result<Vec<Day>> {
    let rows: Vec<(time::Date, String, i64)> = sqlx::query_as(
        "SELECT day, meter, sum(quantity)::bigint FROM billing.usage
          WHERE org_id = $1 AND day >= $2 AND day < $3 GROUP BY day, meter ORDER BY day",
    )
    .bind(org)
    .bind(st.period_start.date())
    .bind(st.period_end.date())
    .fetch_all(&s.db)
    .await?;
    let mut by_day: BTreeMap<time::Date, HashMap<String, i64>> = BTreeMap::new();
    for (d, m, v) in rows {
        by_day.entry(d).or_default().insert(m, v);
    }
    let mut so_far: HashMap<String, i64> = HashMap::new();
    let mut out = Vec::new();
    for (day, meters) in by_day {
        for (m, v) in meters {
            let e = so_far.entry(m.clone()).or_default();
            *e = if s.prices.is_level(&m) {
                (*e).max(v)
            } else {
                *e + v
            };
        }
        out.push(Day {
            day: format!(
                "{:04}-{:02}-{:02}",
                day.year(),
                u8::from(day.month()),
                day.day()
            ),
            usage_cents: s.prices.bill(&so_far, paid).usage_cents,
        });
    }
    Ok(out)
}

async fn team_usage(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Usage>> {
    let c = caller(&s, &p).await?;
    let (a, st) = standing(&s, c.org_id, OffsetDateTime::now_utc()).await?;
    let days = days(&s, c.org_id, &st, a.paid()).await?;
    Ok(Json(Usage {
        standing: st,
        days,
        currency: s.prices.currency.clone(),
    }))
}

#[derive(Serialize, sqlx::FromRow)]
struct Receipt {
    id: String,
    status: String,
    amount_cents: i32,
    currency: String,
    invoice_number: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    billed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    period_start: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    period_end: Option<OffsetDateTime>,
}

#[derive(Serialize)]
struct Card {
    brand: Option<String>,
    last4: String,
    expires: Option<String>,
}

/// What Paddle.js needs to load in the page (`POST /team/billing/checkout` has what to open).
/// The client token is meant for browsers.
#[derive(Serialize)]
struct Checkout {
    environment: &'static str,
    client_token: String,
    email: String,
}

#[derive(Serialize)]
struct TeamBilling {
    #[serde(flatten)]
    standing: Standing,
    currency: String,
    base_cents: i64,
    default_limit_cents: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    paid_since: Option<OffsetDateTime>,
    card: Option<Card>,
    receipts: Vec<Receipt>,
    /// Whether a Paddle subscription pays for the plan. A Paid team without one was given Paid by
    /// Floor: no card, no bill, nothing to cancel.
    billed: bool,
    /// Set when Paddle is: how to open checkout (for Free, or Paid that Floor gave) or change the
    /// card (for Paid with a subscription).
    checkout: Option<Checkout>,
    owners: Vec<String>,
    /// The prices: Free's caps and every Paid line, for the plan table.
    prices: super::prices::Prices,
}

async fn billing_of(s: &BillingState, org: Uuid, email: &str) -> Result<TeamBilling> {
    let (a, st) = standing(s, org, OffsetDateTime::now_utc()).await?;
    let receipts: Vec<Receipt> = sqlx::query_as(
        "SELECT id, status, amount_cents, currency, invoice_number, billed_at, period_start, period_end
           FROM billing.receipts WHERE org_id = $1 ORDER BY billed_at DESC NULLS LAST LIMIT 24",
    )
    .bind(org)
    .fetch_all(&s.db)
    .await?;
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM identity.users WHERE org_id = $1 AND team_role = 'owner' AND status = 'active' ORDER BY name",
    )
    .bind(org)
    .fetch_all(&s.db)
    .await?;
    Ok(TeamBilling {
        currency: s.prices.currency.clone(),
        base_cents: s.prices.base_cents(),
        default_limit_cents: s.prices.default_limit_cents(),
        paid_since: a.paid_since,
        card: a.card_last4.clone().map(|last4| Card {
            brand: a.card_brand.clone(),
            last4,
            expires: a.card_expires.clone(),
        }),
        receipts,
        billed: a.subscription().is_some(),
        checkout: s.paddle.as_ref().map(|p| Checkout {
            environment: p.environment(),
            client_token: p.client_token.clone(),
            email: email.to_owned(),
        }),
        owners,
        prices: (*s.prices).clone(),
        standing: st,
    })
}

async fn team_billing(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<TeamBilling>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    owners_only(&c)?;
    Ok(Json(billing_of(&s, c.org_id, &c.email).await?))
}

#[derive(Deserialize)]
struct SetLimit {
    /// Cents of usage a period may reach; `null` for no limit.
    limit_cents: Option<i64>,
}

async fn set_limit(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<SetLimit>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    changes_billing(&p, &c)?;
    if let Some(l) = body.limit_cents
        && !(0..=100_000_000).contains(&l)
    {
        return Err(Error::invalid("a spend limit is between $0 and $1,000,000"));
    }
    let (_, st) = standing(&s, c.org_id, OffsetDateTime::now_utc()).await?;
    let used = st.bill.usage_cents;
    // Only a limit above what's used lifts the grace and the slowdown: saving the same one again
    // doesn't start the days over.
    let above = body.limit_cents.is_none_or(|l| used < l);
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, spend_limit_cents) VALUES ($1, $2)
         ON CONFLICT (org_id) DO UPDATE SET spend_limit_cents = EXCLUDED.spend_limit_cents,
            limit_reached_at = CASE WHEN $3 THEN NULL ELSE billing.accounts.limit_reached_at END,
            updated_at = now()",
    )
    .bind(c.org_id)
    .bind(body.limit_cents.map(|l| l as i32))
    .bind(above)
    .execute(&s.db)
    .await?;
    // The shares of the new limit not reached yet send their emails when they are.
    let percent = match body.limit_cents {
        Some(l) if l > 0 => used * 100 / l,
        Some(_) if used > 0 => 100,
        _ => 0,
    };
    let a = account(&s.db, c.org_id, &s.prices).await?;
    let (from, _) = period(&a, OffsetDateTime::now_utc());
    sqlx::query(
        "DELETE FROM billing.notices WHERE org_id = $1 AND period_start = $2 AND percent > $3",
    )
    .bind(c.org_id)
    .bind(from)
    .bind(i32::try_from(percent).unwrap_or(i32::MAX))
    .execute(&s.db)
    .await?;
    Ok(Json(json!({ "limit_cents": body.limit_cents })))
}

fn takes_payments(s: &BillingState) -> Result<&Paddle> {
    s.paddle
        .as_ref()
        .ok_or_else(|| Error::conflict("this Floor isn't set up to take payments yet"))
}

async fn subscription(s: &BillingState, c: &Caller) -> Result<(Paddle, String)> {
    let paddle = takes_payments(s)?.clone();
    let a = account(&s.db, c.org_id, &s.prices).await?;
    match (a.paid(), a.subscription()) {
        (true, Some(sub)) => Ok((paddle, sub.to_owned())),
        (true, None) => Err(Error::conflict(
            "Floor gave your team Paid: there's no subscription to change until you add a card",
        )),
        _ => Err(Error::conflict(
            "your team is on Free: there's no subscription to change",
        )),
    }
}

/// The transaction Paddle.js opens for a Free team to go Paid, or for a team Floor gave Paid to
/// put a card on it and pay from then on. Made here, not in the browser, so
/// that it is for this team and this price, and the same one until it's paid: two tabs, or two
/// owners, can't pay for the team twice.
async fn checkout(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    changes_billing(&p, &c)?;
    let paddle = takes_payments(&s)?;
    // The team's row, held while Paddle answers.
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, spend_limit_cents) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(c.org_id)
    .bind(i32::try_from(s.prices.default_limit_cents()).unwrap_or(i32::MAX))
    .execute(&mut *tx)
    .await?;
    let (status, open): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT subscription_status, checkout_transaction_id
           FROM billing.accounts WHERE org_id = $1 FOR UPDATE",
    )
    .bind(c.org_id)
    .fetch_one(&mut *tx)
    .await?;
    // On Paid without a subscription, Floor gave it: they may start paying for it.
    if status.is_some_and(|s| s != "canceled") {
        return Err(Error::conflict("your team pays for Paid already"));
    }
    let state = match &open {
        Some(txn) => paddle.checkout_state(txn).await?,
        None => CheckoutState::Gone,
    };
    let txn = match (state, open) {
        (CheckoutState::Open, Some(txn)) => txn,
        (CheckoutState::Paid, _) => {
            return Err(Error::conflict(
                "your team's payment went through: it moves to Paid in a moment",
            ));
        }
        _ => {
            let txn = paddle.checkout(c.org_id).await?;
            // A team Floor gave Paid has no limit, as it has no bill. It starts paying with the
            // usual one, whether or not its browser is there to set another after the payment.
            sqlx::query(
                "UPDATE billing.accounts SET checkout_transaction_id = $2,
                        spend_limit_cents = CASE WHEN plan = 'paid' THEN $3 ELSE spend_limit_cents END
                  WHERE org_id = $1",
            )
            .bind(c.org_id)
            .bind(&txn)
            .bind(i32::try_from(s.prices.default_limit_cents()).unwrap_or(i32::MAX))
            .execute(&mut *tx)
            .await?;
            txn
        }
    };
    tx.commit().await?;
    Ok(Json(json!({
        "transaction_id": txn,
        "environment": paddle.environment(),
        "client_token": paddle.client_token,
    })))
}

async fn change_card(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    changes_billing(&p, &c)?;
    let (paddle, sub) = subscription(&s, &c).await?;
    let txn = paddle.card_change(&sub).await?;
    Ok(Json(json!({
        "transaction_id": txn,
        "environment": paddle.environment(),
        "client_token": paddle.client_token,
    })))
}

async fn move_to_free(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    changes_billing(&p, &c)?;
    let (paddle, sub) = subscription(&s, &c).await?;
    let at = paddle.cancel_at_period_end(&sub).await?;
    sqlx::query("UPDATE billing.accounts SET cancel_at = $2, updated_at = now() WHERE org_id = $1")
        .bind(c.org_id)
        .bind(at)
        .execute(&s.db)
        .await?;
    Ok(Json(json!({ "cancel_at": at.map(|t| t.unix_timestamp()) })))
}

/// A receipt's PDF: a short-lived link from Paddle, for a transaction of the caller's team only.
async fn receipt(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    owners_only(&c)?;
    let paddle = takes_payments(&s)?;
    let theirs: Option<String> =
        sqlx::query_scalar("SELECT id FROM billing.receipts WHERE id = $1 AND org_id = $2")
            .bind(&id)
            .bind(c.org_id)
            .fetch_optional(&s.db)
            .await?;
    if theirs.is_none() {
        return Err(Error::not_found(format!("receipt {id}")));
    }
    Ok(Json(json!({ "url": paddle.invoice_url(&id).await? })))
}

async fn keep_paid(
    State(s): State<BillingState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>> {
    not_hosted(&s)?;
    let c = caller(&s, &p).await?;
    changes_billing(&p, &c)?;
    let (paddle, sub) = subscription(&s, &c).await?;
    can_stay(&s, c.org_id).await?;
    paddle.keep(&sub).await?;
    sqlx::query(
        "UPDATE billing.accounts SET cancel_at = NULL, updated_at = now() WHERE org_id = $1",
    )
    .bind(c.org_id)
    .execute(&s.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// A leaving team's usage is charged at once, near the period's end. If the same usage was put on
/// the renewal before they chose to leave, Paddle brings that back when the cancel is taken back,
/// and they'd pay twice. Paddle can't show or remove what waits while a cancel is scheduled.
pub(super) async fn can_stay(s: &BillingState, org: Uuid) -> Result<()> {
    let charged: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM billing.charges WHERE org_id = $1 AND period_end > now()
                           AND immediately AND amount_cents > 0 AND NOT gave_up)",
    )
    .bind(org)
    .fetch_one(&s.db)
    .await?;
    if charged {
        return Err(Error::conflict(
            "this period's usage was just charged because the team is leaving, so it can't stay now; go Paid again when the period ends",
        ));
    }
    Ok(())
}

// --- super admins -----------------------------------------------------------------------

#[derive(Serialize)]
struct AdminTeam {
    slug: String,
    name: String,
    plan: String,
    state: &'static str,
    usage_cents: i64,
    total_cents: i64,
    spend_limit_cents: Option<i64>,
    percent: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    past_due_since: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    period_end: OffsetDateTime,
}

#[derive(Serialize, sqlx::FromRow)]
struct AdminReceipt {
    id: String,
    team: String,
    slug: String,
    status: String,
    amount_cents: i32,
    currency: String,
    invoice_number: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    billed_at: Option<OffsetDateTime>,
}

#[derive(Serialize)]
struct AdminBilling {
    /// `sandbox`, `production`, or `null` when Paddle isn't set up.
    paddle: Option<&'static str>,
    currency: String,
    teams: Vec<AdminTeam>,
    paid_teams: usize,
    bases_cents: i64,
    usage_cents: i64,
    receipts: Vec<AdminReceipt>,
    prices: super::prices::Prices,
}

async fn admin_billing(State(s): State<BillingState>) -> Result<Json<AdminBilling>> {
    let now = OffsetDateTime::now_utc();
    let orgs: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, slug, name FROM identity.orgs ORDER BY name")
            .fetch_all(&s.db)
            .await?;
    let mut teams = Vec::new();
    for (id, slug, name) in orgs {
        let (_, st) = standing(&s, id, now).await?;
        teams.push(AdminTeam {
            slug,
            name,
            plan: st.plan.clone(),
            state: st.state,
            usage_cents: st.bill.usage_cents,
            total_cents: st.bill.total_cents,
            spend_limit_cents: st.spend_limit_cents,
            percent: st.percent,
            past_due_since: st.past_due_since,
            period_end: st.period_end,
        });
    }
    let receipts: Vec<AdminReceipt> = sqlx::query_as(
        "SELECT r.id, o.name AS team, o.slug, r.status, r.amount_cents, r.currency, r.invoice_number, r.billed_at
           FROM billing.receipts r JOIN identity.orgs o ON o.id = r.org_id
          ORDER BY r.billed_at DESC NULLS LAST LIMIT 30",
    )
    .fetch_all(&s.db)
    .await?;
    let paid: Vec<&AdminTeam> = teams.iter().filter(|t| t.plan == "paid").collect();
    Ok(Json(AdminBilling {
        paddle: s.paddle.as_ref().map(Paddle::environment),
        currency: s.prices.currency.clone(),
        paid_teams: paid.len(),
        bases_cents: paid.len() as i64 * s.prices.base_cents(),
        usage_cents: paid.iter().map(|t| t.usage_cents).sum(),
        teams,
        receipts,
        prices: (*s.prices).clone(),
    }))
}

async fn admin_team(
    State(s): State<BillingState>,
    Path(slug): Path<String>,
) -> Result<Json<TeamBilling>> {
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM identity.orgs WHERE slug = $1")
        .bind(&slug)
        .fetch_optional(&s.db)
        .await?;
    let Some(id) = id else {
        return Err(Error::not_found(format!("team {slug}")));
    };
    let mut b = billing_of(&s, id, "").await?;
    // Super admins don't open checkout for a team.
    b.checkout = None;
    Ok(Json(b))
}

// --- Paddle's webhook ---------------------------------------------------------------------

async fn webhook(
    State(s): State<BillingState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode> {
    let Some(paddle) = &s.paddle else {
        return Err(Error::not_found("payments aren't set up on this Floor"));
    };
    let sig = headers
        .get("paddle-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !paddle.verify(sig, &body, OffsetDateTime::now_utc().unix_timestamp()) {
        return Err(Error::Unauthorized);
    }
    let event: Value = serde_json::from_slice(&body).map_err(|_| Error::invalid("not JSON"))?;
    let Some(id) = event["event_id"].as_str() else {
        return Err(Error::invalid("no event_id"));
    };
    // Recorded and applied together: if applying it fails, or floord stops half way, it isn't
    // recorded, and Paddle sends it again.
    let mut tx = s.db.begin().await?;
    let fresh = sqlx::query(
        "INSERT INTO billing.paddle_events (id, type, occurred_at, payload)
         VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
    )
    .bind(id)
    .bind(event["event_type"].as_str().unwrap_or(""))
    .bind(event["occurred_at"].as_str().and_then(|t| {
        OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).ok()
    }))
    .bind(&event)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !fresh {
        return Ok(StatusCode::OK);
    }
    let note =
        super::paddle::handle(&mut tx, paddle, &event, s.prices.default_limit_cents()).await?;
    tx.commit().await?;
    tracing::info!(event = id, %note, "paddle event");
    Ok(StatusCode::OK)
}
