//! Email end to end against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs) and
//! a small SMTP server in the test that records what it is sent and can refuse recipients.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_notify::{EmailConfig, NotifyState, messages};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
/// NXDOMAIN everywhere, so DNS checks finish fast and find nothing.
const DOMAIN: &str = "floor-test.invalid";

/// Recipients the fake relay refuses for good (550) or for now (451); everything else it takes.
#[derive(Default)]
struct Relay {
    mail: Mutex<Vec<String>>,
    reject: Mutex<Vec<String>>,
    defer: Mutex<Vec<String>>,
}

async fn relay() -> (String, Arc<Relay>) {
    let r = Arc::new(Relay::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("smtp://{}", listener.local_addr().unwrap());
    let state = r.clone();
    tokio::spawn(async move {
        loop {
            let (sock, _) = listener.accept().await.unwrap();
            let r = state.clone();
            tokio::spawn(async move {
                let (read, mut write) = sock.into_split();
                let mut lines = BufReader::new(read);
                write.write_all(b"220 fake ESMTP\r\n").await.unwrap();
                let mut line = String::new();
                loop {
                    line.clear();
                    if lines.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let cmd = line.trim_end().to_ascii_uppercase();
                    let reply: String = if cmd.starts_with("EHLO") {
                        "250-fake\r\n250 8BITMIME\r\n".into()
                    } else if cmd.starts_with("RCPT TO:") {
                        let to = line[8..]
                            .trim()
                            .trim_matches(|c| c == '<' || c == '>')
                            .to_ascii_lowercase();
                        if r.reject.lock().unwrap().contains(&to) {
                            "550 5.1.1 no such user\r\n".into()
                        } else if r.defer.lock().unwrap().contains(&to) {
                            "451 4.3.0 try again later\r\n".into()
                        } else {
                            "250 OK\r\n".into()
                        }
                    } else if cmd == "DATA" {
                        write.write_all(b"354 go ahead\r\n").await.unwrap();
                        let mut data = String::new();
                        loop {
                            line.clear();
                            lines.read_line(&mut line).await.unwrap();
                            if line == ".\r\n" {
                                break;
                            }
                            data.push_str(&line);
                        }
                        r.mail.lock().unwrap().push(data);
                        "250 2.0.0 Ok: queued as F00D\r\n".into()
                    } else if cmd == "QUIT" {
                        write.write_all(b"221 bye\r\n").await.unwrap();
                        return;
                    } else {
                        "250 OK\r\n".into()
                    };
                    write.write_all(reply.as_bytes()).await.unwrap();
                }
            });
        }
    });
    (url, r)
}

fn app(db: PgPool, notify: NotifyState) -> Router {
    let secrets = SecretBox::from_base64(KEY).unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let project_api = floor_notify::http::project_router(notify.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest("/admin", floor_notify::http::admin_router(notify.clone()))
        .merge(floor_notify::http::operator_router(notify))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project_api);
    Router::new().nest("/v1", v1)
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A project with a sending domain, a sender and a template, mail going to the fake relay.
async fn setup(db: &PgPool, enforce_dns: bool) -> (Router, NotifyState, Arc<Relay>) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let (url, relay) = relay().await;
    let notify = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig {
            smtp_url: Some(url),
            relay: "Test relay".into(),
            enforce_dns,
            spf_include: Some("relay.example".into()),
            dmarc_rua: None,
            builtin_monthly: 1000,
        },
    )
    .unwrap()
    .with_webhooks(
        floor_webhooks::WebhooksState::new(db.clone(), SecretBox::from_base64(KEY).unwrap())
            .unwrap()
            .allowing_private_endpoints()
            .unwrap(),
    );
    let app = app(db.clone(), notify.clone());

    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/email/domains",
        json!({ "domain": DOMAIN, "project": "sl" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["dkim"], "missing");
    assert_eq!(
        d["records"][1]["name"],
        format!("floor._domainkey.{DOMAIN}")
    );
    assert!(
        d["records"][1]["value"]
            .as_str()
            .unwrap()
            .starts_with("v=DKIM1; k=rsa; p=MIIB")
    );
    assert_eq!(
        d["records"][0]["value"],
        "v=spf1 include:relay.example ~all"
    );
    let (status, sender) = call(
        &app,
        Method::POST,
        "/v1/email/senders",
        json!({ "address": format!("alerts@{DOMAIN}"), "name": "Street Lights" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sender}");
    assert_eq!(sender["project"], "sl");

    let (status, t) = call(
        &app,
        Method::PUT,
        "/v1/projects/sl/templates/sl_fault_alert",
        json!({
            "channel": "email",
            "description": "A pole stopped answering",
            "content": {
                "en": { "subject": "Fault at {{device}}", "text": "Switch {{switch}} at {{device}} is not responding.",
                        "html": "<p>Switch {{switch}} at <b>{{device}}</b> is not responding.</p>" },
                "ur": { "subject": "{{device}} پر خرابی", "text": "{{device}} پر سوئچ {{switch}} جواب نہیں دے رہا۔" }
            },
            "variables": [
                { "name": "device", "required": true, "sample": "SL-GW-0217" },
                { "name": "switch", "required": true, "sample": "3" }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["version"], 1);
    (app, notify, relay)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn sends_signed_template_email(db: PgPool) {
    let (app, notify, relay) = setup(&db, false).await;
    // The product listens for message.status.
    let hooks =
        floor_webhooks::WebhooksState::new(db.clone(), SecretBox::from_base64(KEY).unwrap())
            .unwrap()
            .allowing_private_endpoints()
            .unwrap();
    floor_webhooks::endpoints::create(
        &hooks,
        "sl",
        floor::api::CreateWebhook {
            url: "http://127.0.0.1:9/hooks".into(),
            description: String::new(),
            events: vec!["message.*".into()],
        },
        "test",
    )
    .await
    .unwrap();

    let send = json!({ "to": "Crew@Example.com", "template": "sl_fault_alert",
                       "vars": { "device": "SL-GW-0217", "switch": 3 }, "idempotency_key": "fault-0217-3" });
    let (status, m) = call(&app, Method::POST, "/v1/projects/sl/messages", send.clone()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(m["status"], "queued");
    assert_eq!(m["to"], "crew@example.com");
    assert_eq!(m["subject"], "Fault at SL-GW-0217");
    assert_eq!(m["template_version"], 1);
    // The same idempotency key gives back the same message.
    let (status, again) = call(&app, Method::POST, "/v1/projects/sl/messages", send).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["id"], m["id"]);

    assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
    let id = m["id"].as_str().unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "sent", "{d}");
    assert_eq!(d["provider_ref"], "250 2.0.0 Ok: queued as F00D");
    assert_eq!(d["events"].as_array().unwrap().len(), 2);
    assert_eq!(
        d["html"],
        "<p>Switch 3 at <b>SL-GW-0217</b> is not responding.</p>"
    );

    let raw = relay.mail.lock().unwrap()[0].clone();
    assert!(
        raw.contains(&format!(
            "DKIM-Signature: v=1; a=rsa-sha256; d={DOMAIN}; s=floor;"
        )),
        "{raw}"
    );
    assert!(raw.contains(&format!("Message-ID: <{id}@{DOMAIN}>")));
    assert!(
        raw.contains("From: \"Street Lights\" <alerts@floor-test.invalid>")
            || raw.contains("From: Street Lights <alerts@floor-test.invalid>"),
        "{raw}"
    );
    assert!(raw.contains("multipart/alternative"));

    // Urdu, a missing variable, and a plain message without a template.
    let (status, ur) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "to": "crew@example.com", "template": "sl_fault_alert", "lang": "ur", "vars": { "device": "SL-GW-0217", "switch": "3" } }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{ur}");
    assert_eq!(ur["preview"], "SL-GW-0217 پر سوئچ 3 جواب نہیں دے رہا۔");
    let (status, err) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "to": "crew@example.com", "template": "sl_fault_alert", "vars": { "device": "x" } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["error"]["message"].as_str().unwrap().contains("switch"),
        "{err}"
    );
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "to": "ops@example.com", "subject": "Daily report", "text": "All 214 poles answered." }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(messages::run_due(&notify).await.unwrap(), 2);
    assert_eq!(relay.mail.lock().unwrap().len(), 3);

    // Saving the template again bumps its version; a test send uses the sample values.
    let (_, t) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/templates/sl_fault_alert",
        json!({}),
    )
    .await;
    assert_eq!(t["sent_today"], 2);
    let (status, test) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/templates/sl_fault_alert/test",
        json!({ "to": "me@example.com" }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{test}");
    assert_eq!(test["subject"], "Fault at SL-GW-0217");

    let (_, stats) = call(&app, Method::GET, "/v1/admin/messages/stats", json!({})).await;
    assert_eq!(stats["sent"], 3);
    assert_eq!(stats["queued"], 1);
    assert_eq!(stats["sent_24h"], 4, "whatever became of them");

    // The log pages by its last message, and finds by address, template or subject.
    let (_, first) = call(&app, Method::GET, "/v1/admin/messages?limit=3", json!({})).await;
    let first = first.as_array().unwrap().clone();
    assert_eq!(first.len(), 3);
    let after = format!(
        "/v1/admin/messages?limit=3&before={}",
        first[2]["id"].as_str().unwrap()
    );
    let (_, rest) = call(&app, Method::GET, &after, json!({})).await;
    assert_eq!(rest.as_array().unwrap().len(), 1);
    assert!(first.iter().all(|m| m["id"] != rest[0]["id"]));
    let (_, found) = call(
        &app,
        Method::GET,
        "/v1/admin/messages?q=me@example",
        json!({}),
    )
    .await;
    assert_eq!(found.as_array().unwrap().len(), 1);
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/admin/messages?channel=fax",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, overview) = call(&app, Method::GET, "/v1/email", json!({})).await;
    assert_eq!(overview["sent_today"], 3);
    assert_eq!(
        overview["domains"][0]["senders"][0],
        format!("alerts@{DOMAIN}")
    );
    assert_eq!(
        overview["domains"][0]["can_send"], true,
        "DNS isn't enforced here"
    );

    // The product heard about each of the three sends.
    // Written in the background: up to 5 s on a slow machine.
    let mut events = 0;
    for _ in 0..250 {
        events = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM webhooks.events WHERE type = 'message.status'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        if events == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(events, 3);
    // The send that had an idempotency key reports it. (Not "the first event": the three can be
    // written in the same instant, with no order between them.)
    let keyed: Vec<Value> = sqlx::query_scalar(
        "SELECT data FROM webhooks.events
          WHERE type = 'message.status' AND data->>'idempotency_key' = 'fault-0217-3'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(keyed.len(), 1, "one status event carries the key");
    assert_eq!(keyed[0]["status"], "sent");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn bounces_retries_and_paused_domains(db: PgPool) {
    let (app, notify, relay) = setup(&db, false).await;
    relay.reject.lock().unwrap().push("gone@example.com".into());
    relay.defer.lock().unwrap().push("busy@example.com".into());
    let text = |to: &str| json!({ "to": to, "subject": "Report", "text": "Hello" });

    // A hard bounce fails the message and suppresses the address.
    let (_, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        text("gone@example.com"),
    )
    .await;
    messages::run_due(&notify).await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "failed");
    assert!(d["error"].as_str().unwrap().contains("550"), "{d}");
    let (_, list) = call(&app, Method::GET, "/v1/email/suppressions", json!({})).await;
    assert_eq!(list[0]["address"], "gone@example.com");
    assert_eq!(list[0]["reason"], "bounce");

    // Sending to it again fails at once; retrying waits until it's removed from the list.
    let (status, again) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        text("gone@example.com"),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(again["status"], "failed");
    let (status, _) = call(
        &app,
        Method::POST,
        &format!(
            "/v1/projects/sl/messages/{}/retry",
            m["id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/email/suppressions/gone@example.com",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    relay.reject.lock().unwrap().clear();
    let (status, r) = call(
        &app,
        Method::POST,
        &format!(
            "/v1/projects/sl/messages/{}/retry",
            m["id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    messages::run_due(&notify).await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "sent");

    // A temporary refusal is retried later.
    let (_, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        text("busy@example.com"),
    )
    .await;
    messages::run_due(&notify).await.unwrap();
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "queued", "{d}");
    assert_eq!(d["attempts"], 1);
    assert!(d["error"].as_str().unwrap().contains("451"));
    assert!(!d["next_attempt_at"].is_null());
    assert_eq!(messages::run_due(&notify).await.unwrap(), 0, "not due yet");

    // With DNS enforced, mail from a domain whose DKIM doesn't pass waits.
    let strict = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig {
            smtp_url: Some("smtp://127.0.0.1:9".into()),
            enforce_dns: true,
            ..Default::default()
        },
    )
    .unwrap();
    let (_, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        text("ops@example.com"),
    )
    .await;
    assert_eq!(messages::run_due(&strict).await.unwrap(), 1);
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!({}),
    )
    .await;
    assert_eq!(d["status"], "queued");
    assert_eq!(
        d["error"],
        format!("paused until SPF and DKIM pass for {DOMAIN}")
    );
    assert_eq!(d["attempts"], 0, "a pause isn't an attempt");

    // Senders must be on a registered domain; the From must be the project's.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/email/senders",
        json!({ "address": "x@unknown.example", "name": "X" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "to": "a@example.com", "from": "someone@else.example", "subject": "s", "text": "t" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// A customer of team `org`, which owns `projects`, signed in: their console session token.
async fn customer(db: &PgPool, org: &str, projects: &[&str]) -> String {
    let org_id = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org_id)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    let user_id = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role)
         VALUES ($1, $2, 'Owner', $3, true, 'owner')",
    )
    .bind(user_id)
    .bind(format!("owner@{org}.example.com"))
    .bind(org_id)
    .execute(db)
    .await
    .unwrap();
    let projects: Vec<String> = projects.iter().map(|p| p.to_string()).collect();
    sqlx::query("UPDATE core.projects SET org_id = $1 WHERE slug = ANY($2)")
        .bind(org_id)
        .bind(&projects)
        .execute(db)
        .await
        .unwrap();
    let mut conn = db.acquire().await.unwrap();
    floor_identity::sessions::create(
        &mut conn,
        user_id,
        floor_identity::sessions::Kind::Console,
        false,
        None,
    )
    .await
    .unwrap()
    .token
}

async fn call_as(app: &Router, method: Method, uri: &str, token: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_see_only_their_teams_messages(db: PgPool) {
    let (app, _notify, _relay) = setup(&db, false).await;
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "wt".into(),
            name: "Water Tanks".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    // A message of Street Lights, another team's.
    let send = json!({ "to": "crew@example.com", "template": "sl_fault_alert",
                       "vars": { "device": "SL-GW-0217", "switch": 3 } });
    let (status, m) = call(&app, Method::POST, "/v1/projects/sl/messages", send).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    let theirs = m["id"].as_str().unwrap();
    let kim = customer(&db, "water", &["wt"]).await;

    // Their project's messages, stats and templates.
    for path in [
        "/v1/projects/wt/messages",
        "/v1/projects/wt/messages/stats",
        "/v1/projects/wt/templates",
    ] {
        let (status, body) = call_as(&app, Method::GET, path, &kim).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }
    let (_, list) = call_as(&app, Method::GET, "/v1/projects/wt/messages", &kim).await;
    assert_eq!(list, json!([]));
    let (_, templates) = call_as(&app, Method::GET, "/v1/projects/wt/templates", &kim).await;
    assert_eq!(templates, json!([]));

    // Another team's project and message: not found. Floor-wide lists: super admins only.
    for (method, path) in [
        (Method::GET, "/v1/projects/sl/messages".to_owned()),
        (Method::GET, "/v1/projects/sl/messages/stats".to_owned()),
        (Method::GET, "/v1/projects/sl/messaging".to_owned()),
        (Method::GET, format!("/v1/projects/sl/messages/{theirs}")),
        (Method::GET, format!("/v1/projects/wt/messages/{theirs}")),
        (
            Method::POST,
            format!("/v1/projects/wt/messages/{theirs}/retry"),
        ),
    ] {
        let (status, _) = call_as(&app, method.clone(), &path, &kim).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    for path in [
        "/v1/admin/messages".to_owned(),
        "/v1/admin/messages/stats".to_owned(),
        "/v1/admin/templates".to_owned(),
        format!("/v1/admin/messages/{theirs}"),
        "/v1/email".to_owned(),
    ] {
        let (status, _) = call_as(&app, Method::GET, &path, &kim).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }

    // Super admins see Street Lights' stats through its project too.
    let (status, stats) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/messages/stats",
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stats}");
}

/// Floor's own domain (no project) is a super admin's, so it sends with DNS enforced before its
/// records are in place, without a signature DNS doesn't vouch for (the relay signs). A project's
/// domain still waits: its records prove the team owns it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn floors_own_domain_sends_before_its_dns(db: PgPool) {
    let (app, notify, relay) = setup(&db, true).await;
    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/email/domains",
        json!({ "domain": "mail.floor-own.invalid" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    assert_eq!(d["dkim"], "missing");
    assert_eq!(d["can_send"], true);
    let (status, sender) = call(
        &app,
        Method::POST,
        "/v1/email/senders",
        json!({ "address": "no-reply@mail.floor-own.invalid", "name": "Floor" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sender}");
    assert_eq!(sender["can_send"], true);

    let (_, overview) = call(&app, Method::GET, "/v1/email", json!({})).await;
    let can_send = |domain: &str| {
        overview["domains"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["domain"] == domain)
            .unwrap()["can_send"]
            .clone()
    };
    assert_eq!(can_send("mail.floor-own.invalid"), true);
    assert_eq!(
        can_send(DOMAIN),
        false,
        "a project's domain waits for its DNS"
    );

    messages::send_platform_email(
        &notify,
        "someone@example.com",
        "Your link to sign in to Floor",
        "https://floor.test/login#t=secret",
        "(the link isn't kept)",
        "sign-in",
    )
    .await
    .unwrap();
    let raw = relay.mail.lock().unwrap().last().unwrap().clone();
    assert!(
        raw.contains("From: Floor <no-reply@mail.floor-own.invalid>"),
        "{raw}"
    );
    assert!(!raw.contains("DKIM-Signature"), "{raw}");
}

/// A project with no sender of its own sends from Floor's, under its own name: its customers
/// have never heard of Floor.
#[sqlx::test(migrator = "MIGRATOR")]
async fn mail_from_floors_sender_carries_the_projects_name(db: PgPool) {
    let (app, notify, relay) = setup(&db, false).await;
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "wt".into(),
            name: "Water Tanks".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/email/domains",
        json!({ "domain": "mail.floor-own.invalid" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let (status, sender) = call(
        &app,
        Method::POST,
        "/v1/email/senders",
        json!({ "address": "no-reply@mail.floor-own.invalid", "name": "Floor" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sender}");

    // The default sender, and the same address asked for by name.
    for from in [None, Some("no-reply@mail.floor-own.invalid")] {
        let (status, m) = call(
            &app,
            Method::POST,
            "/v1/projects/wt/messages",
            json!({ "to": "crew@example.com", "subject": "Tank 4 is low", "text": "Fill it.", "from": from }),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{m}");
        assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
        let raw = relay.mail.lock().unwrap().last().unwrap().clone();
        assert!(
            raw.contains("Water Tanks via Floor")
                && raw.contains("<no-reply@mail.floor-own.invalid>"),
            "{raw}"
        );
    }

    // A project with its own sender keeps the name it chose.
    let (status, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "to": "crew@example.com", "subject": "Fault", "text": "Pole 3." }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
    let raw = relay.mail.lock().unwrap().last().unwrap().clone();
    assert!(!raw.contains("via Floor"), "{raw}");
}
