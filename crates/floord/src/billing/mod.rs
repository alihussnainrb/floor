//! Billing (docs/billing.md): what each team uses and pays.
//!
//! - Usage is counted per project (`floor_core::meter` for calls and messages, a level every
//!   15 minutes for devices, database, files and data out) into `billing.usage`.
//! - A team is Free (hard caps, no bill) or Paid: $5 a month plus usage past each allowance,
//!   at the rates in `prices.toml`. Paid comes from Paddle (checkout in the console, webhooks
//!   here), and a period's usage is charged to the subscription before it renews.
//! - A Paid team's spend limit caps usage (not the base): owners get an email at 50, 80 and
//!   100%, then 7 days of grace before the team is marked slowed.

pub mod http;
pub mod paddle;
pub mod prices;
pub mod setup;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use floor_core::{Error, Result};
use floor_identity::signin::Mailer;
use serde::Serialize;
use sqlx::PgPool;
use time::{Date, Month, OffsetDateTime, Time};
use uuid::Uuid;

use self::paddle::{Failure, Paddle};
use self::prices::{Bill, Prices};

#[derive(Clone)]
pub struct BillingState {
    pub db: PgPool,
    pub prices: Arc<Prices>,
    pub paddle: Option<Paddle>,
    pub data: floor_data::DataState,
    pub mailer: Option<Arc<dyn Mailer>>,
    pub public_url: String,
    /// Floor's hosted service: only it bills. A self-hosted Floor still counts usage.
    pub hosted: bool,
}

/// A team's account row (none: Free).
#[derive(Debug, Clone, Default, sqlx::FromRow)]
pub struct Account {
    pub plan: String,
    pub spend_limit_cents: Option<i32>,
    /// None for a Paid team too, when Floor gave it Paid (set in the database): it is never
    /// billed.
    pub paddle_subscription_id: Option<String>,
    pub subscription_status: Option<String>,
    pub cancel_at: Option<OffsetDateTime>,
    pub card_brand: Option<String>,
    pub card_last4: Option<String>,
    pub card_expires: Option<String>,
    pub paid_since: Option<OffsetDateTime>,
    pub period_start: Option<OffsetDateTime>,
    pub period_end: Option<OffsetDateTime>,
    pub limit_reached_at: Option<OffsetDateTime>,
    pub past_due_since: Option<OffsetDateTime>,
}

impl Account {
    pub fn paid(&self) -> bool {
        self.plan == "paid"
    }

    /// The Paddle subscription, while it isn't over.
    pub fn subscription(&self) -> Option<&str> {
        self.paddle_subscription_id
            .as_deref()
            .filter(|_| self.subscription_status.as_deref() != Some("canceled"))
    }
}

pub async fn account(db: &PgPool, org: Uuid, prices: &Prices) -> Result<Account> {
    let row: Option<Account> = sqlx::query_as(
        "SELECT plan, spend_limit_cents, paddle_subscription_id, subscription_status, cancel_at,
                card_brand, card_last4, card_expires, paid_since, period_start, period_end,
                limit_reached_at, past_due_since
           FROM billing.accounts WHERE org_id = $1",
    )
    .bind(org)
    .fetch_optional(db)
    .await?;
    Ok(row.unwrap_or_else(|| Account {
        plan: "free".into(),
        spend_limit_cents: Some(prices.default_limit_cents() as i32),
        ..Account::default()
    }))
}

/// The period a bill covers: Paddle's for a Paid team, else this calendar month (UTC).
pub fn period(a: &Account, now: OffsetDateTime) -> (OffsetDateTime, OffsetDateTime) {
    if let (true, Some(s), Some(e)) = (a.paid(), a.period_start, a.period_end)
        && e > now
    {
        return (s, e);
    }
    let first = Date::from_calendar_date(now.year(), now.month(), 1).expect("first of month");
    let next = match now.month() {
        Month::December => Date::from_calendar_date(now.year() + 1, Month::January, 1),
        m => Date::from_calendar_date(now.year(), m.next(), 1),
    }
    .expect("first of next month");
    (
        first.with_time(Time::MIDNIGHT).assume_utc(),
        next.with_time(Time::MIDNIGHT).assume_utc(),
    )
}

/// A team's usage per project and meter over [from, to): counters add up, levels take the top
/// day. Projects it has deleted since are in it too.
pub async fn usage(
    db: &PgPool,
    prices: &Prices,
    org: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> Result<HashMap<String, HashMap<String, i64>>> {
    let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT project, meter, sum(quantity)::bigint, max(quantity)
           FROM billing.usage
          WHERE org_id = $1 AND day >= $2 AND day < $3
          GROUP BY project, meter",
    )
    .bind(org)
    .bind(from.date())
    .bind(to.date())
    .fetch_all(db)
    .await?;
    let mut out: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for (project, meter, sum, max) in rows {
        let v = if prices.is_level(&meter) { max } else { sum };
        out.entry(project).or_default().insert(meter, v);
    }
    Ok(out)
}

/// What Free's caps count: a level as it is now, in the projects the team still has, so using
/// less lifts a cap; a counter as the period has it.
async fn against_caps(
    db: &PgPool,
    prices: &Prices,
    org: Uuid,
    used: &HashMap<String, i64>,
) -> Result<HashMap<String, i64>> {
    let now: Vec<(String, i64)> = sqlx::query_as(
        "SELECT meter, sum(level)::bigint FROM (
            SELECT DISTINCT ON (u.project, u.meter) u.meter, coalesce(u.latest, u.quantity) AS level
              FROM billing.usage u
              JOIN core.projects p ON p.slug = u.project AND p.org_id = u.org_id
             WHERE u.org_id = $1
             ORDER BY u.project, u.meter, u.day DESC) l
          GROUP BY meter",
    )
    .bind(org)
    .fetch_all(db)
    .await?;
    let mut out: HashMap<String, i64> = used
        .iter()
        .filter(|(m, _)| !prices.is_level(m))
        .map(|(m, v)| (m.clone(), *v))
        .collect();
    out.extend(now.into_iter().filter(|(m, _)| prices.is_level(m)));
    Ok(out)
}

/// A team's projects (slug, name).
pub async fn projects(db: &PgPool, org: Uuid) -> Result<Vec<(String, String)>> {
    Ok(
        sqlx::query_as("SELECT slug, name FROM core.projects WHERE org_id = $1 ORDER BY name")
            .bind(org)
            .fetch_all(db)
            .await?,
    )
}

/// Adds the team's projects together: counters add, levels add too (each project's devices
/// and bytes are its own).
pub fn total(per_project: &HashMap<String, HashMap<String, i64>>) -> HashMap<String, i64> {
    let mut t: HashMap<String, i64> = HashMap::new();
    for meters in per_project.values() {
        for (m, v) in meters {
            *t.entry(m.clone()).or_default() += v;
        }
    }
    t
}

/// Where a team stands this period, for its pages, emails and the admin panel.
#[derive(Debug, Clone, Serialize)]
pub struct Standing {
    pub plan: String,
    #[serde(with = "time::serde::rfc3339")]
    pub period_start: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub period_end: OffsetDateTime,
    pub bill: Bill,
    pub spend_limit_cents: Option<i64>,
    /// Usage as a share of the limit (0 without one).
    pub percent: i64,
    /// `ok`, `near` (80%+), `reached`, `slowed` (grace over), `past_due`, or `free`.
    pub state: &'static str,
    #[serde(with = "time::serde::rfc3339::option")]
    pub grace_ends_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub past_due_since: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cancel_at: Option<OffsetDateTime>,
    pub caps: Vec<prices::CapUse>,
    /// Per project: its slug, name, and what it used.
    pub projects: Vec<ProjectUse>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectUse {
    pub slug: String,
    pub name: String,
    pub used: HashMap<String, i64>,
    /// Deleted since: its usage this period is still on the bill.
    pub deleted: bool,
}

pub async fn standing(
    s: &BillingState,
    org: Uuid,
    now: OffsetDateTime,
) -> Result<(Account, Standing)> {
    let a = account(&s.db, org, &s.prices).await?;
    let (from, to) = period(&a, now);
    let list = projects(&s.db, org).await?;
    let mut per = usage(&s.db, &s.prices, org, from, to).await?;
    let used = total(&per);
    // A team Floor gave Paid isn't billed, so it has no limit to reach.
    let limit = a
        .spend_limit_cents
        .map(i64::from)
        .filter(|_| !a.paid() || a.subscription().is_some());
    let bill = s.prices.bill_within(&used, a.paid(), limit);
    let percent = match limit {
        Some(l) if l > 0 => bill.usage_cents * 100 / l,
        // A $0 limit: any usage past the allowance reaches it.
        Some(_) if bill.usage_cents > 0 => 100,
        _ => 0,
    };
    let grace_ends_at = a
        .limit_reached_at
        .map(|t| t + time::Duration::days(s.prices.paid.grace_days));
    // A payment that kept failing past the retries puts the team on Free's caps until it pays.
    let capped = !a.paid()
        || a.past_due_since
            .is_some_and(|t| t + time::Duration::days(s.prices.paid.past_due_days) <= now);
    let state = if !a.paid() {
        "free"
    } else if a.past_due_since.is_some() {
        "past_due"
    } else if grace_ends_at.is_some_and(|g| g <= now) {
        "slowed"
    } else if limit.is_some() && percent >= 100 {
        "reached"
    } else if limit.is_some() && percent >= 80 {
        "near"
    } else {
        "ok"
    };
    let mut projects: Vec<ProjectUse> = list
        .into_iter()
        .map(|(slug, name)| ProjectUse {
            used: per.remove(&slug).unwrap_or_default(),
            slug,
            name,
            deleted: false,
        })
        .collect();
    let mut gone: Vec<ProjectUse> = per
        .into_iter()
        .map(|(slug, used)| ProjectUse {
            name: slug.clone(),
            slug,
            used,
            deleted: true,
        })
        .collect();
    gone.sort_by(|a, b| a.slug.cmp(&b.slug));
    projects.append(&mut gone);
    Ok((
        a.clone(),
        Standing {
            plan: a.plan.clone(),
            period_start: from,
            period_end: to,
            caps: if capped {
                s.prices
                    .caps(&against_caps(&s.db, &s.prices, org, &used).await?)
            } else {
                Vec::new()
            },
            bill,
            spend_limit_cents: limit,
            percent,
            state,
            grace_ends_at,
            past_due_since: a.past_due_since,
            cancel_at: a.cancel_at,
            projects,
        },
    ))
}

// --- workers ------------------------------------------------------------------------------

pub fn spawn_workers(s: BillingState) {
    // Calls and messages counted in memory, written every minute.
    let db = s.db.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(e) = floor_core::meter::flush(&db).await {
                tracing::warn!(error = %e, "usage counts not written; trying again next minute");
            }
        }
    });
    let levels = s.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15 * 60));
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&levels.db, "billing.levels", "every 15 min", async {
                let n = record_levels(&levels).await?;
                Ok(Some(format!("{n} projects")))
            })
            .await;
        }
    });
    // What billing holds back: Free caps and slowed teams, every 5 minutes (hosted only).
    if s.hosted {
        let gates = s.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5 * 60));
            loop {
                tick.tick().await;
                floor_jobs::platform::run(&gates.db, "billing.gates", "every 5 min", async {
                    let notes = set_gates(&gates).await?;
                    Ok((!notes.is_empty()).then(|| notes.join("; ")))
                })
                .await;
            }
        });
    }
    // A period's usage, put on the bill before it renews: often, so a failed try has others
    // after it before Paddle locks the subscription.
    if s.hosted && s.paddle.is_some() {
        let charges = s.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(10 * 60));
            loop {
                tick.tick().await;
                floor_jobs::platform::run(&charges.db, "billing.charges", "every 10 min", async {
                    let notes = charge_teams(&charges, OffsetDateTime::now_utc()).await?;
                    Ok((!notes.is_empty()).then(|| notes.join("; ")))
                })
                .await;
            }
        });
    }
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "billing.limits", "hourly", async {
                let notes = check_teams(&s).await?;
                Ok((!notes.is_empty()).then(|| notes.join("; ")))
            })
            .await;
        }
    });
}

/// Works out every team's gate from its standing and hands them to `floor_core::meter`: a
/// slowed Paid team's projects run a few calls and messages a second; a Free team (or one whose
/// payment failed past the retries) stops each thing at its cap: function calls, device
/// messages, new devices, file uploads, and database writes (its app role reads only). Floor's
/// own team is never held back.
pub async fn set_gates(s: &BillingState) -> Result<Vec<String>> {
    let now = OffsetDateTime::now_utc();
    let orgs: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM identity.orgs WHERE slug <> 'floor'")
            .fetch_all(&s.db)
            .await?;
    let mut gates: HashMap<String, floor_core::meter::Gate> = HashMap::new();
    let mut caps: HashMap<Uuid, i64> = HashMap::new();
    let mut read_only: Vec<(String, bool)> = Vec::new();
    let mut notes = Vec::new();
    for (org, name) in orgs {
        let (_, st) = standing(s, org, now).await?;
        let slowed = st.state == "slowed";
        let stopped: std::collections::HashSet<String> = st
            .caps
            .iter()
            .filter(|c| c.used >= c.limit)
            .map(|c| c.meter.clone())
            .collect();
        if !st.caps.is_empty() {
            caps.insert(org, s.prices.free.projects);
        }
        if slowed {
            notes.push(format!("{name} slowed"));
        }
        if !stopped.is_empty() {
            let mut list: Vec<&str> = stopped.iter().map(String::as_str).collect();
            list.sort_unstable();
            notes.push(format!("{name} stopped: {}", list.join(", ")));
        }
        for p in st.projects.iter().filter(|p| !p.deleted) {
            read_only.push((p.slug.clone(), stopped.contains("database_bytes")));
            gates.insert(
                p.slug.clone(),
                floor_core::meter::Gate {
                    slowed,
                    stopped: stopped.clone(),
                },
            );
        }
    }
    floor_core::meter::set_gates(gates);
    floor_core::meter::set_project_caps(caps);
    for (slug, on) in read_only {
        match floor_data::databases::set_read_only(&s.data, &slug, on).await {
            Ok(true) => notes.push(format!(
                "{slug}'s database {}",
                if on { "reads only" } else { "writes again" }
            )),
            Ok(false) => {}
            Err(e) => tracing::warn!(project = %slug, error = %e, "database hold not changed"),
        }
    }
    Ok(notes)
}

/// Today's devices, database and file bytes, and data out, per project.
pub async fn record_levels(s: &BillingState) -> Result<usize> {
    let devices: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.slug, count(d.*) FILTER (WHERE d.status = 'active')
           FROM core.projects p LEFT JOIN devices.devices d ON d.project_id = p.id GROUP BY p.slug",
    )
    .fetch_all(&s.db)
    .await?;
    for (p, n) in &devices {
        floor_core::meter::level(&s.db, p, "active_devices", *n).await?;
    }
    if let Ok(server) = floor_data::databases::server(&s.data).await {
        let mut without: std::collections::HashSet<&str> =
            devices.iter().map(|(p, _)| p.as_str()).collect();
        for d in &server.databases {
            without.remove(d.project.as_str());
            if let Some(b) = d.size_bytes {
                floor_core::meter::level(&s.db, &d.project, "database_bytes", b).await?;
            }
        }
        // No database (any more) is no bytes, or a cap it reached would never lift.
        for p in without {
            floor_core::meter::level(&s.db, p, "database_bytes", 0).await?;
        }
    }
    if let Ok(store) = floor_data::blob::store_info(&s.data).await {
        for p in store.prefixes {
            if let Some(b) = p.bytes {
                floor_core::meter::level(
                    &s.db,
                    &p.project,
                    "file_bytes",
                    i64::try_from(b).unwrap_or(i64::MAX),
                )
                .await?;
            }
        }
    }
    // What the gateway sent for each project's hostnames today (it keeps it per minute).
    let out: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.slug, sum(t.bytes_out)::bigint
           FROM gateway.traffic t
           JOIN gateway.routes r ON r.id = t.route_id
           JOIN core.projects p ON p.id = r.project_id
          WHERE t.minute >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'
          GROUP BY p.slug",
    )
    .fetch_all(&s.db)
    .await?;
    for (p, b) in &out {
        floor_core::meter::level(&s.db, p, "data_out_bytes", *b).await?;
    }
    Ok(devices.len())
}

/// Every Paid team: the limit's emails and state. One team's trouble doesn't stop the rest.
pub async fn check_teams(s: &BillingState) -> Result<Vec<String>> {
    let now = OffsetDateTime::now_utc();
    let orgs: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT a.org_id, o.name FROM billing.accounts a JOIN identity.orgs o ON o.id = a.org_id
          WHERE a.plan = 'paid'",
    )
    .fetch_all(&s.db)
    .await?;
    let mut notes = Vec::new();
    let mut failed = Vec::new();
    for (org, name) in orgs {
        match check_limit(s, org, &name, now).await {
            Ok(mut n) => notes.append(&mut n),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    finish(notes, failed)
}

/// A pass over teams: what it did, or an error naming the teams it failed for (the platform's
/// tasks page shows it).
fn finish(mut notes: Vec<String>, failed: Vec<String>) -> Result<Vec<String>> {
    if failed.is_empty() {
        return Ok(notes);
    }
    notes.extend(failed);
    Err(Error::Upstream(notes.join("; ")))
}

async fn check_limit(
    s: &BillingState,
    org: Uuid,
    name: &str,
    now: OffsetDateTime,
) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let (a, st) = standing(s, org, now).await?;
    if st.spend_limit_cents.is_none() {
        return Ok(notes);
    }
    // Emails at 50, 80 and 100% of the limit, once each per period.
    for pct in s
        .prices
        .paid
        .notify_at
        .iter()
        .copied()
        .filter(|p| st.percent >= i64::from(*p))
    {
        let fresh = sqlx::query(
            "INSERT INTO billing.notices (org_id, period_start, percent) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(org)
        .bind(st.period_start)
        .bind(pct)
        .execute(&s.db)
        .await?
        .rows_affected()
            == 1;
        if fresh {
            tell_owners(s, org, name, &st, pct).await;
            notes.push(format!("{name}: {pct}% email"));
        }
    }
    if st.percent >= 100 && a.limit_reached_at.is_none() {
        sqlx::query("UPDATE billing.accounts SET limit_reached_at = now() WHERE org_id = $1")
            .bind(org)
            .execute(&s.db)
            .await?;
    }
    Ok(notes)
}

/// How long before a period ends its usage is charged…
const CHARGE_BEFORE: time::Duration = time::Duration::hours(3);
/// …and when that's over: Paddle locks a subscription 30 minutes before it renews.
const RENEWAL_LOCK: time::Duration = time::Duration::minutes(31);

/// The usage of every period about to end, charged to its subscription.
pub async fn charge_teams(s: &BillingState, now: OffsetDateTime) -> Result<Vec<String>> {
    let Some(paddle) = &s.paddle else {
        return Ok(Vec::new());
    };
    let due: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT a.org_id, o.name, a.paddle_subscription_id, a.cancel_at IS NOT NULL
           FROM billing.accounts a JOIN identity.orgs o ON o.id = a.org_id
          WHERE a.plan = 'paid' AND a.subscription_status = 'active'
            AND a.paddle_subscription_id IS NOT NULL
            AND a.period_end > $1 AND a.period_end <= $2",
    )
    .bind(now + RENEWAL_LOCK)
    .bind(now + CHARGE_BEFORE)
    .fetch_all(&s.db)
    .await?;
    let mut notes = Vec::new();
    let mut failed = Vec::new();
    for (org, name, sub, leaving) in due {
        match charge(s, paddle, org, &sub, leaving, now).await {
            Ok(Some(done)) => notes.push(format!("{name}: {done}")),
            Ok(None) => {}
            Err(e) => failed.push(format!("{name} not charged: {e}")),
        }
    }
    finish(notes, failed)
}

#[derive(sqlx::FromRow)]
struct Charge {
    amount_cents: i32,
    charged_at: Option<OffsetDateTime>,
    immediately: bool,
    gave_up: bool,
}

/// Charges a period's usage once. `None`: it was already.
async fn charge(
    s: &BillingState,
    paddle: &Paddle,
    org: Uuid,
    sub: &str,
    leaving: bool,
    now: OffsetDateTime,
) -> Result<Option<String>> {
    let (_, st) = standing(s, org, now).await?;
    let amount = match st.spend_limit_cents {
        // Never past the limit the team set.
        Some(l) => st.bill.usage_cents.min(l),
        None => st.bill.usage_cents,
    };
    let before: Option<Charge> = sqlx::query_as(
        "SELECT amount_cents, charged_at, immediately, gave_up FROM billing.charges
          WHERE org_id = $1 AND period_start = $2",
    )
    .bind(org)
    .bind(st.period_start)
    .fetch_optional(&s.db)
    .await?;
    if let Some(c) = &before {
        // A charge waiting for the renewal is forgiven when the team leaves: it counts only
        // while the team stays.
        let settled = c.charged_at.is_some() && (c.immediately || c.amount_cents == 0 || !leaving);
        if settled || c.gave_up {
            return Ok(None);
        }
    }
    sqlx::query(
        "INSERT INTO billing.charges (org_id, period_start, period_end, amount_cents, lines, immediately)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (org_id, period_start) DO UPDATE SET
            amount_cents = EXCLUDED.amount_cents, lines = EXCLUDED.lines,
            immediately = EXCLUDED.immediately, charged_at = NULL",
    )
    .bind(org)
    .bind(st.period_start)
    .bind(st.period_end)
    .bind(i32::try_from(amount).unwrap_or(i32::MAX))
    .bind(serde_json::to_value(&st.bill.lines).unwrap_or_default())
    .bind(leaving)
    .execute(&s.db)
    .await?;
    let settle = async |error: Option<String>, charged: bool, gave_up: bool| -> Result<()> {
        sqlx::query(
            "UPDATE billing.charges SET charged_at = CASE WHEN $3 THEN now() END, error = $4, gave_up = $5
              WHERE org_id = $1 AND period_start = $2",
        )
        .bind(org)
        .bind(st.period_start)
        .bind(charged)
        .bind(error)
        .bind(gave_up)
        .execute(&s.db)
        .await?;
        Ok(())
    };
    if amount == 0 {
        settle(None, true, false).await?;
        return Ok(Some("no usage past the allowance".into()));
    }
    if leaving && amount < paddle::MINIMUM_CENTS {
        settle(
            Some("less than Paddle takes on its own".into()),
            false,
            true,
        )
        .await?;
        return Ok(Some(format!("{amount} cents is too little to charge")));
    }
    // Tried before without an answer, or before the team chose to leave: ask Paddle first.
    if before.is_some() && paddle.usage_charged(sub, leaving, st.period_start).await? {
        settle(None, true, false).await?;
        return Ok(Some(format!("{amount} cents were already charged")));
    }
    let what = format!(
        "Usage past the allowance, {} to {}",
        st.period_start.date(),
        st.period_end.date()
    );
    match paddle.charge_usage(sub, amount, &what, leaving).await {
        Ok(()) => {
            settle(None, true, false).await?;
            Ok(Some(format!("charged {amount} cents")))
        }
        Err(e) => {
            // Asking a declined card again every ten minutes helps nobody.
            let declined = leaving
                && matches!(e, Failure::Refused { .. })
                && e.code() == "subscription_payment_declined";
            settle(Some(e.to_string()), false, declined).await?;
            Err(e.into())
        }
    }
}

pub fn dollars(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

async fn tell_owners(s: &BillingState, org: Uuid, team: &str, st: &Standing, pct: i32) {
    let Some(mailer) = &s.mailer else { return };
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT email FROM identity.users WHERE org_id = $1 AND team_role = 'owner' AND status = 'active'",
    )
    .bind(org)
    .fetch_all(&s.db)
    .await
    .unwrap_or_default();
    let limit = st.spend_limit_cents.unwrap_or(0);
    let subject = if pct >= 100 {
        format!("{team} reached its {} spend limit", dollars(limit))
    } else {
        format!("{team} is at {pct}% of its {} spend limit", dollars(limit))
    };
    let after = if pct >= 100 {
        format!(
            "Everything keeps running for {} days. After that Floor slows {team} down until the period ends or you raise the limit.",
            s.prices.paid.grace_days
        )
    } else {
        "Nothing changes yet. You can raise the limit any time.".into()
    };
    let text = format!(
        "{team} has used {} of usage past its allowance this period, {pct}% of the {} limit you set.\n\n{after}\n\nSee where it went, or change the limit: {}/billing\n\nThe period ends on {}.",
        dollars(st.bill.usage_cents),
        dollars(limit),
        s.public_url.trim_end_matches('/'),
        st.period_end.date(),
    );
    for to in owners {
        if let Err(e) = mailer.send(&to, &subject, &text, &text).await {
            tracing::warn!(team, error = %e, "spend limit email not sent");
        }
    }
}

#[cfg(test)]
mod period_tests {
    use super::*;

    fn at(y: i32, m: Month, d: u8, h: u8) -> OffsetDateTime {
        Date::from_calendar_date(y, m, d)
            .unwrap()
            .with_hms(h, 0, 0)
            .unwrap()
            .assume_utc()
    }

    #[test]
    fn free_periods_are_calendar_months() {
        let now = at(2026, Month::December, 18, 13);
        let (s, e) = period(
            &Account {
                plan: "free".into(),
                ..Account::default()
            },
            now,
        );
        assert_eq!(s, at(2026, Month::December, 1, 0));
        assert_eq!(e, at(2027, Month::January, 1, 0));
        let paid = Account {
            plan: "paid".into(),
            period_start: Some(at(2026, Month::December, 2, 9)),
            period_end: Some(at(2027, Month::January, 2, 9)),
            ..Account::default()
        };
        assert_eq!(period(&paid, now).0, at(2026, Month::December, 2, 9));
    }
}
