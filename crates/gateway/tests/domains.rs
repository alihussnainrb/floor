//! Customers' own domains against a real Postgres, with a stand-in for public DNS: proof before
//! anything else, one project per domain, the limits, and letting go of a domain that left.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::{CreateProject, CreateRoute, RouteKind};
use floor_core::{MIGRATOR, SecretBox, projects};
use floor_gateway::domains::{Answers, Looked, Names};
use floor_gateway::{AcmeConfig, GatewayConfig, GatewayState, own};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const HERE: &str = "18.138.97.107";
const ELSEWHERE: &str = "93.184.215.14";
const DOMAINS: &str = "/v1/projects/gate/domains";
const APP: &str = "app.acme.com";

/// Public DNS, as a test sets it.
#[derive(Default)]
struct Dns {
    a: Mutex<HashMap<String, String>>,
    txt: Mutex<HashMap<String, String>>,
    down: Mutex<bool>,
}

impl Dns {
    fn point(&self, host: &str, to: Option<&str>) {
        let mut a = self.a.lock().unwrap();
        match to {
            Some(ip) => a.insert(host.into(), ip.into()),
            None => a.remove(host),
        };
    }
}

impl Names for Dns {
    fn answers<'a>(&'a self, hostname: &'a str) -> Looked<'a, Answers> {
        Box::pin(async move {
            if *self.down.lock().unwrap() {
                return Err("no answer".into());
            }
            let labels: Vec<&str> = hostname.split('.').collect();
            Ok(Answers {
                a: self
                    .a
                    .lock()
                    .unwrap()
                    .get(hostname)
                    .map(|ip| ip.parse().unwrap())
                    .into_iter()
                    .collect(),
                zone: Some(labels[labels.len() - 2..].join(".")),
                nameservers: vec!["ns1.dnsimple.com".into()],
                ..Answers::default()
            })
        })
    }

    fn txt<'a>(&'a self, name: &'a str, _: &'a [String]) -> Looked<'a, Vec<String>> {
        Box::pin(async move {
            Ok(self
                .txt
                .lock()
                .unwrap()
                .get(name)
                .cloned()
                .into_iter()
                .collect())
        })
    }
}

struct Floor {
    db: PgPool,
    dns: Arc<Dns>,
    gw: GatewayState,
    app: Router,
    news: Arc<Mutex<Vec<(String, bool)>>>,
    owner: String,
    developer: String,
    rival: String,
}

impl Floor {
    async fn new(db: PgPool) -> Self {
        let secrets = || SecretBox::from_base64(KEY).unwrap();
        let mut config = GatewayConfig::off("http://127.0.0.1:9".into());
        config.server_hostname = Some("floor.test".into());
        config.kept_names = vec!["files.floor-stuff.test".into()];
        config.acme = Some(AcmeConfig {
            // Nobody answers there: every order fails.
            directory: "http://127.0.0.1:9/dir".into(),
            contact: vec![],
            ca_pem: None,
            dns: None,
            check_dns: true,
        });
        let dns = Arc::new(Dns::default());
        dns.point("floor.test", Some(HERE));
        let gw = GatewayState::new(db.clone(), secrets(), config)
            .unwrap()
            .with_names(dns.clone());
        let news = Arc::new(Mutex::new(Vec::new()));
        let heard = news.clone();
        gw.set_domain_news(Arc::new(move |n| {
            heard
                .lock()
                .unwrap()
                .push((n.hostname, n.lets_go_at.is_some()));
            Box::pin(async {})
        }));
        let identity = IdentityState::new(
            db.clone(),
            AdminToken::new(ADMIN),
            secrets(),
            "http://floor.test",
        );
        let core = floor_core::CoreState {
            db: db.clone(),
            secrets: secrets(),
        };
        let v1 = floor_core::http::router(core)
            .merge(floor_gateway::http::project_router(gw.clone()))
            .layer(axum::middleware::from_fn_with_state(
                identity,
                require_operator,
            ));
        let app = Router::new().nest("/v1", v1);
        let acme = team(&db, "acme").await;
        let rivals = team(&db, "rivals").await;
        for (slug, org) in [("gate", acme), ("rival", rivals)] {
            let input = CreateProject {
                slug: slug.into(),
                name: slug.into(),
                hostnames: vec![],
            };
            projects::create_for(&db, input, Some(org)).await.unwrap();
        }
        Self {
            owner: person(&db, acme, "owner").await,
            developer: person(&db, acme, "developer").await,
            rival: person(&db, rivals, "owner").await,
            db,
            dns,
            gw,
            app,
            news,
        }
    }

    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {who}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn add(&self, who: &str, path: &str, host: &str) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, json!({ "hostname": host }))
            .await
    }

    /// Make the TXT record an answer asks for.
    fn make_proof(&self, d: &Value) {
        self.dns.txt.lock().unwrap().insert(
            d["proof_name"].as_str().unwrap().into(),
            d["proof"]["value"].as_str().unwrap().into(),
        );
    }

    /// Every domain is due, `ago` after what was last noted.
    async fn later(&self, ago: &str) {
        sqlx::query(
            "UPDATE core.domains SET next_check_at = now(), checked_at = checked_at - $1::interval,
                    waiting_since = waiting_since - $1::interval,
                    away_since = away_since - $1::interval, warned_at = warned_at - $1::interval",
        )
        .bind(ago)
        .execute(&self.db)
        .await
        .unwrap();
        own::run_due(&self.gw).await.unwrap();
    }

    async fn first(&self) -> Value {
        self.call(&self.owner, Method::GET, DOMAINS, json!({}))
            .await
            .1["domains"][0]
            .clone()
    }

    async fn hostnames(&self, slug: &str) -> Vec<String> {
        projects::get(&self.db, slug).await.unwrap().hostnames
    }

    /// `app.acme.com`, proven and pointing here.
    async fn connected(&self) {
        let (_, d) = self.add(&self.owner, DOMAINS, APP).await;
        self.make_proof(&d);
        self.dns.point(APP, Some(HERE));
        self.later("1 minute").await;
        assert_eq!(self.first().await["state"], "ready");
    }
}

async fn team(db: &PgPool, slug: &str) -> uuid::Uuid {
    sqlx::query_scalar(
        "INSERT INTO identity.orgs (id, slug, name) VALUES (gen_random_uuid(), $1, $1) RETURNING id",
    )
    .bind(slug)
    .fetch_one(db)
    .await
    .unwrap()
}

/// Someone in a team, and a token of theirs.
async fn person(db: &PgPool, org: uuid::Uuid, role: &str) -> String {
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO identity.users (id, email, name, customer, status, org_id, team_role)
         VALUES (gen_random_uuid(), gen_random_uuid()::text || '@example.com', 'P', true, 'active', $1, $2)
         RETURNING id",
    )
    .bind(org)
    .bind(role)
    .fetch_one(db)
    .await
    .unwrap();
    let token = format!("fls_{id}");
    sqlx::query(
        "INSERT INTO identity.sessions (id, user_id, token_hash, expires_at)
         VALUES (gen_random_uuid(), $1, $2, now() + interval '1 hour')",
    )
    .bind(id)
    .bind(floor_identity::tokens::hash(&token))
    .execute(db)
    .await
    .unwrap();
    token
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_before_the_proof(db: PgPool) {
    let f = Floor::new(db).await;
    // Pointing here is no proof.
    f.dns.point(APP, Some(HERE));
    let (status, d) = f.add(&f.owner, DOMAINS, "https://App.Acme.com/").await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(
        (&d["hostname"], &d["state"]),
        (&json!(APP), &json!("needs_proof"))
    );
    assert_eq!(d["proof_name"], "_floor.app.acme.com");
    assert_eq!(
        (&d["proof"]["kind"], &d["proof"]["name"]),
        (&json!("TXT"), &json!("_floor.app"))
    );
    assert_eq!(f.hostnames("gate").await, Vec::<String>::new());
    f.later("1 minute").await;
    assert_eq!(f.first().await["state"], "needs_proof");

    // Another's token isn't this project's proof.
    let wrong = json!({ "proof_name": d["proof_name"], "proof": { "value": "floor-domain=abc" } });
    f.make_proof(&wrong);
    f.later("1 minute").await;
    let seen = f.first().await;
    assert_eq!(seen["state"], "needs_proof");
    assert!(
        seen["message"].as_str().unwrap().contains("another value"),
        "{seen}"
    );
    assert_eq!(f.hostnames("gate").await, Vec::<String>::new());

    f.make_proof(&d);
    let (status, d) = f
        .call(
            &f.developer,
            Method::POST,
            &format!("{DOMAINS}/{APP}/check"),
            json!({}),
        )
        .await;
    assert_eq!(
        (status, &d["state"]),
        (StatusCode::OK, &json!("needs_proof")),
        "asked seconds after: {d}"
    );
    f.later("1 minute").await;
    let d = f.first().await;
    assert_eq!(
        (&d["state"], &d["proof"]),
        (&json!("ready"), &Value::Null),
        "{d}"
    );
    assert_eq!(f.hostnames("gate").await, [APP]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn who_may_and_what_not(db: PgPool) {
    let f = Floor::new(db).await;
    let (status, _) = f.add(&f.developer, DOMAINS, APP).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Another team's project isn't theirs to see or change.
    for (method, path) in [(Method::GET, DOMAINS), (Method::POST, DOMAINS)] {
        let (status, _) = f
            .call(&f.rival, method, path, json!({ "hostname": APP }))
            .await;
        assert!(
            status.is_client_error() && status != StatusCode::UNPROCESSABLE_ENTITY,
            "{status}"
        );
    }
    for floors in ["floor.test", "x.floor.test", "a.files.floor-stuff.test"] {
        let (status, b) = f.add(&f.owner, DOMAINS, floors).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{floors}: {b}");
    }
    let may = async |who: &str| {
        f.call(who, Method::GET, DOMAINS, json!({})).await.1["may_change"].clone()
    };
    assert_eq!(
        (may(&f.owner).await, may(&f.developer).await),
        (json!(true), json!(false))
    );

    f.connected().await;
    let (status, _) = f
        .call(
            &f.developer,
            Method::DELETE,
            &format!("{DOMAINS}/{APP}"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Nor by leaving it out of the project's hostnames, or putting one in.
    for hostnames in [json!([]), json!([APP, "other.com"])] {
        let body = json!({ "hostnames": hostnames });
        let (status, _) = f
            .call(&f.developer, Method::PATCH, "/v1/projects/gate", body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    // Floor's admins need no proof.
    let (status, d) = f.add(ADMIN, DOMAINS, "vouched.acme.com").await;
    assert_eq!(
        (status, &d["state"]),
        (StatusCode::CREATED, &json!("needs_dns")),
        "{d}"
    );

    let (status, _) = f
        .call(
            &f.owner,
            Method::DELETE,
            &format!("{DOMAINS}/{APP}"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(f.hostnames("gate").await, ["vouched.acme.com"]);

    for n in 0..own::LIMIT - 1 {
        let (status, b) = f.add(&f.owner, DOMAINS, &format!("n{n}.acme.com")).await;
        assert_eq!(status, StatusCode::CREATED, "{b}");
    }
    let (status, b) = f.add(&f.owner, DOMAINS, "onemore.acme.com").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_project_has_a_domain(db: PgPool) {
    let f = Floor::new(db).await;
    // Both may try; the first to prove it has it.
    let theirs = "/v1/projects/rival/domains";
    let (status, d) = f.add(&f.rival, theirs, APP).await;
    assert_eq!(status, StatusCode::CREATED);
    f.connected().await;
    f.make_proof(&d);
    f.later("1 minute").await;
    assert_eq!(f.hostnames("gate").await, [APP]);
    assert_eq!(f.hostnames("rival").await, Vec::<String>::new());
    let (_, list) = f.call(&f.rival, Method::GET, theirs, json!({})).await;
    assert_eq!(list["domains"][0]["state"], "needs_proof");
    assert!(
        list["domains"][0]["message"]
            .as_str()
            .unwrap()
            .contains("another project")
    );
    f.call(
        &f.rival,
        Method::DELETE,
        &format!("{theirs}/{APP}"),
        json!({}),
    )
    .await;
    let (status, _) = f.add(&f.rival, theirs, APP).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(f.hostnames("gate").await, [APP]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_that_leaves_is_warned_about_then_let_go(db: PgPool) {
    let f = Floor::new(db).await;
    f.connected().await;
    // DNS that doesn't answer says nothing.
    *f.dns.down.lock().unwrap() = true;
    f.later("30 days").await;
    f.later("30 days").await;
    assert_eq!(f.first().await["state"], "ready");
    *f.dns.down.lock().unwrap() = false;

    f.dns.point(APP, Some(ELSEWHERE));
    f.later("1 minute").await;
    let d = f.first().await;
    assert_eq!(d["state"], "away", "{d}");
    assert!(d["lets_go_at"].is_string());
    assert!(f.news.lock().unwrap().is_empty());
    assert_eq!(
        own::troubled(&f.db).await.unwrap().1,
        [("gate".to_owned(), APP.to_owned())]
    );
    f.later("2 hours").await;
    f.later("2 hours").await;
    assert_eq!(*f.news.lock().unwrap(), [(APP.to_owned(), true)]);
    f.later("10 days").await;
    assert_eq!(f.hostnames("gate").await, [APP]);

    // Coming back in time starts it over.
    f.dns.point(APP, Some(HERE));
    f.later("1 minute").await;
    assert_eq!(f.first().await["state"], "ready");
    f.dns.point(APP, Some(ELSEWHERE));
    f.later("1 minute").await;
    f.later("2 hours").await;
    f.later("13 days").await;
    assert_eq!(f.hostnames("gate").await, [APP]);
    f.later("1 day").await;
    assert_eq!(f.hostnames("gate").await, Vec::<String>::new());
    assert_eq!(
        f.news.lock().unwrap().last().unwrap(),
        &(APP.to_owned(), false)
    );

    // Its old proof alone doesn't bring it back; pointing here does.
    f.later("1 minute").await;
    assert_eq!(f.first().await["state"], "let_go");
    f.dns.point(APP, Some(HERE));
    f.later("1 minute").await;
    assert_eq!(f.first().await["state"], "ready");
    assert_eq!(f.hostnames("gate").await, [APP]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn floor_stops_looking_after_three_days(db: PgPool) {
    let f = Floor::new(db).await;
    let (_, d) = f.add(&f.owner, DOMAINS, APP).await;
    f.later("4 days").await;
    assert_eq!(f.first().await["checking"], false);
    f.make_proof(&d);
    own::run_due(&f.gw).await.unwrap();
    assert_eq!(f.first().await["state"], "needs_proof");
    sqlx::query("UPDATE core.domains SET checked_at = now() - interval '1 minute'")
        .execute(&f.db)
        .await
        .unwrap();
    let (_, d) = f
        .call(
            &f.owner,
            Method::POST,
            &format!("{DOMAINS}/{APP}/check"),
            json!({}),
        )
        .await;
    assert_eq!(
        (&d["state"], &d["checking"]),
        (&json!("needs_dns"), &json!(true)),
        "{d}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_environment_shares_its_projects_proof(db: PgPool) {
    let f = Floor::new(db).await;
    f.connected().await;
    let body = json!({ "name": "staging" });
    let (status, b) = f
        .call(
            &f.owner,
            Method::POST,
            "/v1/projects/gate/environments",
            body,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
    own::run_due(&f.gw).await.unwrap();
    let path = "/v1/projects/gate-staging/domains";
    let (_, list) = f.call(&f.owner, Method::GET, path, json!({})).await;
    let d = &list["domains"][0];
    assert_eq!(
        (&d["hostname"], &d["state"]),
        (&json!("staging.app.acme.com"), &json!("needs_dns"))
    );
    assert_eq!(d["proof"], Value::Null);
}

/// A team that fails, or asks for many, stops being asked for: Let's Encrypt's limits are all of
/// Floor's.
#[sqlx::test(migrator = "MIGRATOR")]
async fn certificates_are_rationed(db: PgPool) {
    let f = Floor::new(db).await;
    f.connected().await;
    let route = CreateRoute {
        hostname: APP.into(),
        path_prefix: "/".into(),
        project: Some("gate".into()),
        kind: RouteKind::Upstream,
        upstreams: vec!["http://127.0.0.1:9".into()],
        redirect_to: None,
        strip_prefix: false,
        rate_limit: None,
        note: String::new(),
    };
    floor_gateway::routes::create(&f.gw, route).await.unwrap();
    let orders = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM gateway.certificate_orders")
            .fetch_one(&f.db)
            .await
            .unwrap()
    };
    for _ in 0..7 {
        sqlx::query("UPDATE gateway.certificates SET next_attempt_at = now()")
            .execute(&f.db)
            .await
            .unwrap();
        floor_gateway::certs::run_due(&f.gw).await.unwrap();
    }
    assert_eq!(orders().await, 4);
    let d = f.first().await;
    assert_eq!(d["state"], "certificate_failed", "{d}");
    assert!(d["certificate_error"].is_string());
    assert_eq!(
        own::troubled(&f.db).await.unwrap().0,
        [("gate".to_owned(), APP.to_owned())]
    );
}
