//! Billing against a real Postgres (`DATABASE_URL`, as in the other crates' tests) and a
//! stand-in for Paddle's API that records what it's asked.

use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, Request, StatusCode, Uri};
use axum::{Extension, Json, Router};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::Principal;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};
use tower::ServiceExt;
use uuid::Uuid;

use super::paddle::{Api, Paddle};
use super::prices::{BUILT_IN, Prices};
use super::*;

type Answer = Box<dyn Fn(&str, &str, &Value) -> Option<(u16, Value)> + Send>;

/// Paddle, as far as Floor uses it.
#[derive(Clone)]
struct Stand {
    calls: Arc<Mutex<Vec<(String, String, Value)>>>,
    answer: Arc<Mutex<Answer>>,
}

impl Stand {
    async fn start() -> (Self, String) {
        let me = Self {
            calls: Arc::default(),
            answer: Arc::new(Mutex::new(Box::new(|_, _, _| None))),
        };
        let app = Router::new().fallback(answer).with_state(me.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (me, base)
    }

    /// Answers by method, path (with its query) and body; `None` answers an empty 200.
    fn on(&self, f: impl Fn(&str, &str, &Value) -> Option<(u16, Value)> + Send + 'static) {
        *self.answer.lock().unwrap() = Box::new(f);
    }

    /// The calls since last asked, as `METHOD /path`.
    fn calls(&self) -> Vec<(String, String, Value)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn count(calls: &[(String, String, Value)], method: &str, ends: &str) -> usize {
        calls
            .iter()
            .filter(|(m, p, _)| m == method && p.ends_with(ends))
            .count()
    }
}

async fn answer(
    State(s): State<Stand>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let path = uri.to_string();
    let (status, v) = (s.answer.lock().unwrap())(method.as_str(), &path, &body)
        .unwrap_or((200, json!({ "data": {} })));
    s.calls
        .lock()
        .unwrap()
        .push((method.to_string(), path, body));
    (StatusCode::from_u16(status).unwrap(), Json(v))
}

fn refused(code: &str) -> (u16, Value) {
    (400, json!({ "error": { "code": code, "detail": "no" } }))
}

struct Team {
    s: BillingState,
    stand: Stand,
    org: Uuid,
    owner: Uuid,
}

async fn team(db: PgPool) -> Team {
    let (stand, base) = Stand::start().await;
    let url = std::env::var("DATABASE_URL").unwrap();
    let data = floor_data::DataState::new(
        db.clone(),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        floor_data::DataConfig {
            postgres_url: &url,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: None,
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap();
    let org = Uuid::now_v7();
    let owner = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, 'acme', 'Acme')")
        .bind(org)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO identity.users (id, org_id, email, name, team_role, customer)
         VALUES ($1, $2, 'o@acme.test', 'Olive', 'owner', true)",
    )
    .bind(owner)
    .bind(org)
    .execute(&db)
    .await
    .unwrap();
    let t = Team {
        s: BillingState {
            db,
            prices: Arc::new(Prices::parse(BUILT_IN).unwrap()),
            paddle: Some(Paddle::test(&base)),
            data,
            mailer: None,
            public_url: "https://floor.test".into(),
            hosted: true,
        },
        stand,
        org,
        owner,
    };
    t.project("lights").await;
    t
}

fn stamp(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap()
}

impl Team {
    async fn project(&self, slug: &str) {
        sqlx::query("INSERT INTO core.projects (id, slug, name, org_id) VALUES ($1, $2, $2, $3)")
            .bind(Uuid::now_v7())
            .bind(slug)
            .bind(self.org)
            .execute(&self.s.db)
            .await
            .unwrap();
    }

    async fn use_calls(&self, project: &str, n: i64) {
        sqlx::query(
            "INSERT INTO billing.usage (org_id, project, day, meter, quantity)
             VALUES ($1, $2, $3, 'function_calls', $4)
             ON CONFLICT (org_id, project, day, meter) DO UPDATE SET quantity = EXCLUDED.quantity",
        )
        .bind(self.org)
        .bind(project)
        .bind(OffsetDateTime::now_utc().date() - Duration::days(1))
        .bind(n)
        .execute(&self.s.db)
        .await
        .unwrap();
    }

    async fn account(&self) -> Account {
        super::account(&self.s.db, self.org, &self.s.prices)
            .await
            .unwrap()
    }

    async fn standing(&self) -> Standing {
        super::standing(&self.s, self.org, OffsetDateTime::now_utc())
            .await
            .unwrap()
            .1
    }

    async fn api(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let app = http::team_router(self.s.clone()).layer(Extension(Principal::Member {
            user_id: self.owner,
            email: "o@acme.test".into(),
            session_id: Uuid::now_v7(),
            org_id: Some(self.org),
            via_token: false,
        }));
        send(
            app,
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    /// Delivers an event the way Paddle does: signed.
    async fn event(&self, id: &str, kind: &str, at: OffsetDateTime, data: Value) -> StatusCode {
        let body =
            json!({ "event_id": id, "event_type": kind, "occurred_at": stamp(at), "data": data })
                .to_string();
        let ts = OffsetDateTime::now_utc().unix_timestamp();
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(b"pdl_ntfset_test").unwrap();
        mac.update(format!("{ts}:{body}").as_bytes());
        let sig = format!("ts={ts};h1={}", hex::encode(mac.finalize().into_bytes()));
        send(
            http::public_router(self.s.clone()),
            Request::post("/billing/paddle")
                .header("paddle-signature", sig)
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .0
    }

    /// What a subscription's events carry, for a period ending at `end`.
    fn sub(&self, id: &str, status: &str, end: OffsetDateTime) -> Value {
        json!({
            "id": id, "status": status, "customer_id": "ctm_1",
            "custom_data": self.s.paddle.as_ref().unwrap().custom_data(self.org),
            "current_billing_period": { "starts_at": stamp(end - Duration::days(30)), "ends_at": stamp(end) },
            "scheduled_change": null,
        })
    }

    async fn paid(&self, end: OffsetDateTime) {
        let now = OffsetDateTime::now_utc();
        let sent = self
            .event(
                "evt_paid",
                "subscription.created",
                now,
                self.sub("sub_1", "active", end),
            )
            .await;
        assert_eq!(sent, StatusCode::OK);
        assert!(self.account().await.paid());
        self.stand.calls();
    }
}

async fn send(app: Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_checks_out_and_paddle_makes_it_paid(db: PgPool) {
    let t = team(db).await;
    t.stand.on(|m, p, _| match (m, p) {
        ("POST", "/transactions") => Some((201, json!({ "data": { "id": "txn_1" } }))),
        ("GET", "/transactions/txn_1") => Some((
            200,
            json!({ "data": { "status": "ready", "items": [{ "price": { "id": "pri_base" } }] } }),
        )),
        _ => None,
    });
    let (code, v) = t
        .api(Method::POST, "/team/billing/checkout", json!({}))
        .await;
    assert_eq!(
        (code, &v["transaction_id"]),
        (StatusCode::OK, &json!("txn_1"))
    );
    // Another tab gets the same transaction: it can only be paid once.
    let (_, v) = t
        .api(Method::POST, "/team/billing/checkout", json!({}))
        .await;
    assert_eq!(v["transaction_id"], "txn_1");
    let calls = t.stand.calls();
    assert_eq!(Stand::count(&calls, "POST", "/transactions"), 1);
    let custom = calls[0].2["custom_data"].clone();

    // The first payment's event comes before the subscription's: the card isn't lost, and the
    // open checkout wasn't a receipt.
    let txn = |status: &str| {
        json!({
            "id": "txn_1", "status": status, "custom_data": custom, "subscription_id": null,
            "currency_code": "USD", "invoice_number": "1-1", "billed_at": stamp(now()),
            "details": { "totals": { "grand_total": "595" } },
            "payments": if status == "completed" { json!([{ "status": "captured", "method_details": {
                "type": "card", "card": { "type": "visa", "last4": "4242", "expiry_month": 1, "expiry_year": 2030 } } }]) } else { json!([]) },
        })
    };
    t.event("evt_1", "transaction.updated", now(), txn("ready"))
        .await;
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM billing.receipts")
        .fetch_one(&t.s.db)
        .await
        .unwrap();
    assert_eq!(receipts, 0);
    t.event("evt_2", "transaction.completed", now(), txn("completed"))
        .await;
    assert!(!t.account().await.paid());
    t.event(
        "evt_3",
        "subscription.created",
        now(),
        t.sub("sub_1", "active", now() + Duration::days(30)),
    )
    .await;
    let (_, b) = t.api(Method::GET, "/team/billing", json!({})).await;
    assert_eq!(b["plan"], "paid");
    assert_eq!(b["billed"], true);
    assert_eq!(
        b["card"],
        json!({ "brand": "visa", "last4": "4242", "expires": "01/30" })
    );
    assert_eq!(b["receipts"][0]["amount_cents"], 595);
    assert_eq!(b["spend_limit_cents"], 5000);
    // Paid already: no second checkout.
    let (code, _) = t
        .api(Method::POST, "/team/billing/checkout", json!({}))
        .await;
    assert_eq!(code, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_id_floor_did_not_sign_is_nobodys(db: PgPool) {
    let t = team(db).await;
    let end = now() + Duration::days(30);
    for custom in [
        json!({ "org_id": t.org }),
        json!({ "org_id": t.org, "org_sig": "00" }),
        // Another team's signature.
        json!({ "org_id": t.org, "org_sig": t.s.paddle.as_ref().unwrap().custom_data(Uuid::now_v7())["org_sig"] }),
    ] {
        let mut d = t.sub("sub_9", "active", end);
        d["custom_data"] = custom;
        let id = Uuid::now_v7().to_string();
        assert_eq!(
            t.event(&id, "subscription.created", now(), d).await,
            StatusCode::OK
        );
        assert!(!t.account().await.paid());
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn late_events_and_second_subscriptions_change_nothing(db: PgPool) {
    let t = team(db).await;
    let end = now() + Duration::days(20);
    t.paid(end).await;
    // A second live subscription is ended in Paddle, and the first one kept.
    let sent = t
        .event(
            "evt_b",
            "subscription.created",
            now(),
            t.sub("sub_2", "active", end),
        )
        .await;
    assert_eq!(sent, StatusCode::OK);
    let calls = t.stand.calls();
    assert_eq!(calls[0].1, "/subscriptions/sub_2/cancel");
    assert_eq!(calls[0].2["effective_from"], "immediately");
    t.event(
        "evt_c",
        "subscription.canceled",
        now(),
        t.sub("sub_2", "canceled", end),
    )
    .await;
    assert_eq!(
        t.account().await.paddle_subscription_id.as_deref(),
        Some("sub_1")
    );
    assert!(t.account().await.paid());

    // Canceled, then an update from before that arrives.
    let late = now();
    let gone = late + Duration::seconds(5);
    t.event(
        "evt_d",
        "subscription.canceled",
        gone,
        t.sub("sub_1", "canceled", end),
    )
    .await;
    t.event(
        "evt_e",
        "subscription.updated",
        late,
        t.sub("sub_1", "active", end),
    )
    .await;
    let a = t.account().await;
    assert!(!a.paid() && a.period_start.is_none());
    // Coming back later is a new subscription, and fine.
    t.event(
        "evt_f",
        "subscription.created",
        gone + Duration::seconds(5),
        t.sub("sub_3", "active", end),
    )
    .await;
    assert_eq!(t.account().await.subscription(), Some("sub_3"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_event_that_failed_is_handled_when_paddle_sends_it_again(db: PgPool) {
    let t = team(db).await;
    let end = now() + Duration::days(20);
    t.paid(end).await;
    t.stand
        .on(|_, p, _| p.ends_with("/cancel").then(|| (503, json!({}))));
    let second = t.sub("sub_2", "active", end);
    let sent = t
        .event("evt_b", "subscription.created", now(), second.clone())
        .await;
    assert!(sent.is_server_error());
    t.stand.on(|_, _, _| None);
    assert_eq!(
        t.event("evt_b", "subscription.created", now(), second)
            .await,
        StatusCode::OK
    );
    let tries = t.stand.calls();
    assert_eq!(
        Stand::count(&tries, "POST", "/subscriptions/sub_2/cancel"),
        2
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn usage_is_charged_once_before_the_renewal(db: PgPool) {
    let t = team(db).await;
    // 20M calls: 10M past the allowance at $0.30 per 1M.
    t.use_calls("lights", 20_000_000).await;
    t.paid(now() + Duration::hours(2)).await;
    // Too early, then too late (Paddle locks the last half hour).
    let run = async |at: OffsetDateTime| charge_teams(&t.s, at).await;
    assert!(run(now() - Duration::hours(4)).await.unwrap().is_empty());
    assert!(
        run(now() + Duration::minutes(100))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(t.stand.calls().is_empty());

    // Refused: said, and tried again, having asked whether it went on after all.
    t.stand
        .on(|m, _, _| (m == "POST").then(|| refused("subscription_locked_processing")));
    let e = run(now()).await.unwrap_err().to_string();
    assert!(e.contains("Acme not charged"), "{e}");
    t.stand.on(|_, _, _| None);
    assert_eq!(run(now()).await.unwrap(), ["Acme: charged 300 cents"]);
    assert!(run(now()).await.unwrap().is_empty());
    let calls = t.stand.calls();
    assert_eq!(
        Stand::count(&calls, "POST", "/subscriptions/sub_1/charge"),
        2
    );
    let (_, _, body) = calls.iter().rfind(|c| c.0 == "POST").unwrap();
    assert_eq!(body["effective_from"], "next_billing_period");
    assert_eq!(body["items"][0]["price"]["unit_price"]["amount"], "300");
    assert_eq!(body["items"][0]["price"]["product_id"], "pro_usage");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_charge_whose_answer_was_lost_is_not_made_twice(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 20_000_000).await;
    t.paid(now() + Duration::hours(2)).await;
    t.stand
        .on(|m, _, _| (m == "POST").then(|| (502, json!({}))));
    assert!(charge_teams(&t.s, now()).await.is_err());
    // It did go through: the next renewal has it.
    t.stand.on(|m, p, _| {
        (m == "GET" && p == "/subscriptions/sub_1?include=next_transaction").then(|| {
            (
                200,
                json!({ "data": { "next_transaction": { "details": { "line_items": [
                { "product": { "id": "pro_paid" } }, { "product": { "id": "pro_usage" } }
            ] } } } }),
            )
        })
    });
    let notes = charge_teams(&t.s, now()).await.unwrap();
    assert_eq!(notes, ["Acme: 300 cents were already charged"]);
    assert_eq!(Stand::count(&t.stand.calls(), "POST", "/charge"), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_leaving_paid_is_charged_at_once(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 20_000_000).await;
    let end = now() + Duration::hours(2);
    t.paid(end).await;
    // Charged with the renewal, then the team chooses to leave: Paddle forgives that charge.
    charge_teams(&t.s, now()).await.unwrap();
    super::http::can_stay(&t.s, t.org).await.unwrap();
    let mut leaving = t.sub("sub_1", "active", end);
    leaving["scheduled_change"] = json!({ "action": "cancel", "effective_at": stamp(end) });
    t.event("evt_l", "subscription.updated", now(), leaving)
        .await;
    t.stand.calls();
    assert_eq!(
        charge_teams(&t.s, now()).await.unwrap(),
        ["Acme: charged 300 cents"]
    );
    assert!(charge_teams(&t.s, now()).await.unwrap().is_empty());
    let calls = t.stand.calls();
    assert!(
        calls[0].1.contains("origin=subscription_charge"),
        "{calls:?}"
    );
    assert_eq!(calls[1].2["effective_from"], "immediately");
    assert_eq!(calls.len(), 2);
    // Staying now would bring the first charge back, and they'd pay twice.
    let e = super::http::can_stay(&t.s, t.org).await.unwrap_err();
    assert!(matches!(e, floor_core::Error::Conflict(_)), "{e}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_declined_last_charge_is_not_tried_every_ten_minutes(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 20_000_000).await;
    let end = now() + Duration::hours(2);
    t.paid(end).await;
    let mut leaving = t.sub("sub_1", "active", end);
    leaving["scheduled_change"] = json!({ "action": "cancel", "effective_at": stamp(end) });
    t.event("evt_l", "subscription.updated", now(), leaving)
        .await;
    t.stand
        .on(|m, _, _| (m == "POST").then(|| refused("subscription_payment_declined")));
    assert!(charge_teams(&t.s, now()).await.is_err());
    assert!(charge_teams(&t.s, now()).await.unwrap().is_empty());
    assert_eq!(Stand::count(&t.stand.calls(), "POST", "/charge"), 1);
    // Nothing was taken, so they may still stay.
    super::http::can_stay(&t.s, t.org).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_teams_failed_charge_does_not_stop_the_others(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 20_000_000).await;
    t.paid(now() + Duration::hours(2)).await;
    let other = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, 'zeta', 'Zeta')")
        .bind(other)
        .execute(&t.s.db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, plan, paddle_subscription_id, subscription_status, period_start, period_end)
         SELECT $1, plan, 'sub_z', subscription_status, period_start, period_end FROM billing.accounts WHERE org_id = $2",
    )
    .bind(other)
    .bind(t.org)
    .execute(&t.s.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO billing.usage (org_id, project, day, meter, quantity)
         SELECT $1, 'z', day, meter, quantity FROM billing.usage",
    )
    .bind(other)
    .execute(&t.s.db)
    .await
    .unwrap();
    t.stand.on(|_, p, _| {
        p.contains("sub_1")
            .then(|| refused("subscription_locked_processing"))
    });
    let e = charge_teams(&t.s, now()).await.unwrap_err().to_string();
    assert!(
        e.contains("Zeta: charged 300 cents") && e.contains("Acme not charged"),
        "{e}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn usage_stays_with_the_team_that_used_it(db: PgPool) {
    let t = team(db).await;
    t.paid(now() + Duration::days(20)).await;
    t.use_calls("lights", 20_000_000).await;
    floor_core::projects::delete(&t.s.db, "lights")
        .await
        .unwrap();
    let st = t.standing().await;
    assert_eq!(st.bill.usage_cents, 300);
    assert!(st.projects.iter().any(|p| p.slug == "lights" && p.deleted));
    // Another team's project takes the slug: its usage starts at nothing.
    let other = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, 'zeta', 'Zeta')")
        .bind(other)
        .execute(&t.s.db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO core.projects (id, slug, name, org_id) VALUES ($1, 'lights', 'L', $2)",
    )
    .bind(Uuid::now_v7())
    .bind(other)
    .execute(&t.s.db)
    .await
    .unwrap();
    let (_, theirs) = super::standing(&t.s, other, now()).await.unwrap();
    assert!(theirs.projects[0].used.is_empty());
    floor_core::meter::level(&t.s.db, "lights", "active_devices", 3)
        .await
        .unwrap();
    let (_, theirs) = super::standing(&t.s, other, now()).await.unwrap();
    assert_eq!(theirs.projects[0].used["active_devices"], 3);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn going_under_a_free_cap_lifts_it(db: PgPool) {
    let t = team(db).await;
    let devices = async || {
        let st = t.standing().await;
        let c = st
            .caps
            .iter()
            .find(|c| c.meter == "active_devices")
            .unwrap();
        let bill = st
            .bill
            .lines
            .iter()
            .find(|l| l.meter == "active_devices")
            .unwrap();
        (c.used, bill.used)
    };
    floor_core::meter::level(&t.s.db, "lights", "active_devices", 60)
        .await
        .unwrap();
    assert_eq!(devices().await, (60, 60));
    floor_core::meter::level(&t.s.db, "lights", "active_devices", 10)
        .await
        .unwrap();
    // The cap sees today's 10; the bill keeps the period's highest.
    assert_eq!(devices().await, (10, 60));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn saving_the_same_limit_does_not_restart_the_grace(db: PgPool) {
    let t = team(db).await;
    t.paid(now() + Duration::days(20)).await;
    t.use_calls("lights", 200_000_000).await; // $57 over a $50 limit.
    check_teams(&t.s).await.unwrap();
    let reached = t.account().await.limit_reached_at;
    assert!(reached.is_some());
    let st = t.standing().await;
    assert_eq!((st.bill.usage_cents, st.bill.total_cents), (5700, 5500));
    let limit = async |cents: Value| {
        let (code, _) = t
            .api(
                Method::PUT,
                "/team/billing/spend-limit",
                json!({ "limit_cents": cents }),
            )
            .await;
        assert_eq!(code, StatusCode::OK);
        t.account().await.limit_reached_at
    };
    assert_eq!(limit(json!(5000)).await, reached);
    // No email again for shares it's past.
    assert!(check_teams(&t.s).await.unwrap().is_empty());
    assert_eq!(limit(json!(10_000)).await, None);
}

/// Paid set by hand in the database: no card, no bill, and nothing held back.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_floor_gave_paid_is_never_billed_or_slowed(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 500_000_000).await;
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, plan, paid_since) VALUES ($1, 'paid', now())",
    )
    .bind(t.org)
    .execute(&t.s.db)
    .await
    .unwrap();
    assert!(check_teams(&t.s).await.unwrap().is_empty());
    assert!(charge_teams(&t.s, now()).await.unwrap().is_empty());
    let st = t.standing().await;
    assert_eq!(
        (st.state, st.spend_limit_cents, st.caps.len()),
        ("ok", None, 0)
    );
    let (_, b) = t.api(Method::GET, "/team/billing", json!({})).await;
    assert_eq!(b["billed"], false);
    assert!(t.stand.calls().is_empty());
}

/// It can add a card all the same: the usual checkout, and from then on the usual bill and limit.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_floor_gave_paid_can_add_a_card_and_start_paying(db: PgPool) {
    let t = team(db).await;
    t.use_calls("lights", 500_000_000).await;
    // As docs/billing.md gives it: no limit.
    sqlx::query(
        "INSERT INTO billing.accounts (org_id, plan, paid_since, spend_limit_cents)
         VALUES ($1, 'paid', now(), NULL)",
    )
    .bind(t.org)
    .execute(&t.s.db)
    .await
    .unwrap();
    // Nothing to change or cancel yet.
    for path in ["/team/billing/card", "/team/billing/move-to-free"] {
        let (code, _) = t.api(Method::POST, path, json!({})).await;
        assert_eq!(code, StatusCode::CONFLICT, "{path}");
    }
    assert!(t.stand.calls().is_empty());

    t.stand.on(|m, p, _| {
        (m == "POST" && p == "/transactions").then(|| (201, json!({ "data": { "id": "txn_1" } })))
    });
    let (code, v) = t
        .api(Method::POST, "/team/billing/checkout", json!({}))
        .await;
    assert_eq!(
        (code, &v["transaction_id"]),
        (StatusCode::OK, &json!("txn_1"))
    );
    // Only opened: still given, still not billed.
    let st = t.standing().await;
    assert_eq!((st.state, st.spend_limit_cents), ("ok", None));
    assert!(charge_teams(&t.s, now()).await.unwrap().is_empty());

    // Paid: a subscription like any other, whose period and usage start now.
    let mut sub = t.sub("sub_1", "active", now() + Duration::days(30));
    sub["current_billing_period"]["starts_at"] = json!(stamp(now()));
    t.event("evt_1", "subscription.created", now(), sub).await;
    let (_, b) = t.api(Method::GET, "/team/billing", json!({})).await;
    assert_eq!(b["billed"], true);
    assert_eq!(b["spend_limit_cents"], 5000);
    assert_eq!(b["bill"]["usage_cents"], 0);
    let (code, _) = t
        .api(Method::POST, "/team/billing/checkout", json!({}))
        .await;
    assert_eq!(code, StatusCode::CONFLICT);
}

/// Checkout's look is the whole Paddle account's: another product's isn't changed, and a key that
/// can't set it doesn't stop the setup.
#[tokio::test]
async fn setup_leaves_another_products_look() {
    for shared in [true, false] {
        let (stand, base) = Stand::start().await;
        stand.on(move |m, p, body| {
            if p == "/checkout-styles" {
                return Some((
                    403,
                    json!({ "error": { "code": "forbidden", "detail": "no" } }),
                ));
            }
            if m == "GET" {
                let of = if shared && p.starts_with("/products") {
                    json!([{ "id": "pro_other", "name": "Other", "custom_data": null }])
                } else {
                    json!([])
                };
                return Some((200, json!({ "data": of, "meta": { "pagination": {} } })));
            }
            let mut v = body.clone();
            v["id"] = json!("id_1");
            v["token"] = json!("test_abc");
            v["endpoint_secret_key"] = json!("pdl_ntfset_x");
            Some((201, json!({ "data": v })))
        });
        let prices = Prices::parse(BUILT_IN).unwrap();
        setup::set_up(&Api::at(&base, "k"), "https://floor.test", &prices, "saas")
            .await
            .unwrap();
        let asked = stand.calls().iter().any(|c| c.1 == "/checkout-styles");
        assert_eq!(asked, !shared);
    }
}

/// The setup command makes what's missing once, and finds it the next time.
#[tokio::test]
async fn setup_makes_everything_once() {
    let (stand, base) = Stand::start().await;
    let made: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let look: Arc<Mutex<Value>> = Arc::new(Mutex::new(json!({ "shared": {} })));
    stand.on(move |m, p, body| {
        if p == "/checkout-styles" {
            let mut look = look.lock().unwrap();
            if m == "PATCH" {
                *look = body.clone();
            }
            return Some((200, json!({ "data": *look })));
        }
        let mut made = made.lock().unwrap();
        let list = p.split('?').next().unwrap().to_owned();
        if m == "GET" {
            let of: Vec<Value> = made
                .iter()
                .filter(|(l, _)| *l == list)
                .map(|(_, v)| v.clone())
                .collect();
            return Some((
                200,
                json!({ "data": of, "meta": { "pagination": { "has_more": false } } }),
            ));
        }
        let mut v = body.clone();
        v["id"] = json!(format!("{}_{}", list.trim_start_matches('/'), made.len()));
        v["token"] = json!("test_abc");
        v["endpoint_secret_key"] = json!("pdl_ntfset_x");
        v["active"] = json!(true);
        if let Some(events) = body["subscribed_events"].as_array() {
            v["subscribed_events"] = events.iter().map(|e| json!({ "name": e })).collect();
        }
        made.push((list, v.clone()));
        Some((201, json!({ "data": v })))
    });
    let api = Api::at(&base, "k");
    let prices = Prices::parse(BUILT_IN).unwrap();
    let first = setup::set_up(&api, "https://floor.test/", &prices, "saas")
        .await
        .unwrap();
    assert_eq!(first.client_token, "test_abc");
    let calls = stand.calls();
    let posts: Vec<&str> = calls
        .iter()
        .filter(|c| c.0 == "POST")
        .map(|c| c.1.as_str())
        .collect();
    assert_eq!(
        posts,
        [
            "/products",
            "/prices",
            "/products",
            "/client-tokens",
            "/notification-settings"
        ]
    );
    let hook = calls.iter().rfind(|c| c.0 == "POST").unwrap();
    assert_eq!(
        hook.2["destination"],
        "https://floor.test/v1/billing/paddle"
    );
    // Paddle's form gets Floor's look, once.
    assert_eq!(Stand::count(&calls, "PATCH", "/checkout-styles"), 1);
    let again = setup::set_up(&api, "https://floor.test", &prices, "saas")
        .await
        .unwrap();
    assert_eq!(first, again);
    assert!(stand.calls().iter().all(|c| c.0 == "GET"));
    // Paddle can't reach a plain http address.
    assert!(
        setup::set_up(&api, "http://127.0.0.1:8080", &prices, "saas")
            .await
            .is_err()
    );
}
