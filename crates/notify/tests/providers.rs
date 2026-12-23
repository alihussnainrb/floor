//! Providers end to end against a real Postgres (`DATABASE_URL`): email through a project's
//! SMTP providers, main then backup, SMS through the project's own endpoint, Floor's built-in
//! email allowance, roles, test sends, and secrets that never come back.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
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

/// The project's SMS endpoint: records what it gets and answers with its own id.
#[derive(Default)]
struct Gateway {
    got: Mutex<Vec<(String, Value)>>,
}

async fn gateway() -> (String, Arc<Gateway>) {
    let g = Arc::new(Gateway::default());
    let state = g.clone();
    let router = Router::new().route(
        "/sms",
        axum::routing::post(move |headers: HeaderMap, body: String| {
            let g = state.clone();
            async move {
                let sig = headers
                    .get("floor-signature")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                g.got
                    .lock()
                    .unwrap()
                    .push((sig, serde_json::from_str(&body).unwrap()));
                axum::Json(json!({ "id": "gw-1" }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/sms", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, g)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn providers_send_email_and_sms(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let (relay_url, relay) = relay().await;
    let relay_port = relay_url.rsplit(':').next().unwrap().to_owned();
    let notify = NotifyState::new(
        db.clone(),
        SecretBox::from_base64(KEY).unwrap(),
        EmailConfig {
            smtp_url: Some(relay_url),
            builtin_monthly: 1,
            ..Default::default()
        },
    )
    .unwrap()
    .allowing_private_endpoints()
    .unwrap();
    let app = app(db.clone(), notify.clone());
    let email = |subject: &'static str| json!({ "to": "kim@acme.test", "subject": subject, "text": "Gate 3 is open" });

    // Without an SMS provider, SMS is refused.
    let (status, e) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "sms", "to": "+44 7700 900123", "text": "Gate 3 is open" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e.to_string().contains("no SMS provider"), "{e}");

    // Without an email provider, Floor's built-in email, until the month's allowance is used.
    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/email/domains",
        json!({ "domain": DOMAIN, "project": "sl" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let (status, d) = call(
        &app,
        Method::POST,
        "/v1/email/senders",
        json!({ "address": format!("alerts@{DOMAIN}"), "name": "Street Lights" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{d}");
    let (_, o) = call(&app, Method::GET, "/v1/projects/sl/messaging", json!(null)).await;
    assert_eq!(o["builtin_email"]["available"], true, "{o}");
    assert_eq!(o["builtin_email"]["from"], format!("alerts@{DOMAIN}"));
    let (status, m) = call(&app, Method::POST, "/v1/projects/sl/messages", email("One")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    let (status, e) = call(&app, Method::POST, "/v1/projects/sl/messages", email("Two")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e.to_string().contains("used it up"), "{e}");
    assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
    assert_eq!(relay.mail.lock().unwrap().len(), 1);

    // An SMTP server that can't be reached is the main provider, a working one the backup.
    let smtp = |name: &str, port: &str| {
        json!({ "kind": "smtp", "name": name, "settings": {
            "host": "127.0.0.1", "port": port, "security": "none",
            "from_email": "hi@acme.test", "from_name": "Acme" } })
    };
    let (status, dead) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messaging/providers",
        smtp("Dead relay", "9"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{dead}");
    assert_eq!(dead["role"], "main");
    assert_eq!(dead["channel"], "email");
    assert!(dead["check_error"].is_string(), "{dead}");
    let mut fake = smtp("Fake relay", &relay_port);
    fake["secrets"] = json!({ "password": "pw-never-shown" });
    let (status, good) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messaging/providers",
        fake,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{good}");
    assert_eq!(good["role"], "backup");
    assert_eq!(good["secrets"], json!(["password"]));
    assert!(good["check_error"].is_null(), "{good}");
    let (_, o) = call(&app, Method::GET, "/v1/projects/sl/messaging", json!(null)).await;
    assert!(!o.to_string().contains("pw-never-shown"), "{o}");

    let (status, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        email("Three"),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(m["from"], "hi@acme.test");
    assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/admin/messages/{}", m["id"].as_str().unwrap()),
        json!(null),
    )
    .await;
    assert_eq!(d["status"], "sent", "{d}");
    assert_eq!(d["provider"], "Fake relay");
    assert!(
        d["events"][1]["note"]
            .as_str()
            .unwrap()
            .contains("after Dead relay"),
        "{d}"
    );
    let mail = relay.mail.lock().unwrap().last().unwrap().clone();
    assert!(mail.contains("From: Acme <hi@acme.test>"), "{mail}");

    // SMS through the project's own endpoint, signed.
    let (url, gw) = gateway().await;
    let (status, hook) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messaging/providers",
        json!({ "kind": "webhook", "settings": { "url": url } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{hook}");
    assert_eq!(hook["name"], "Your own endpoint");
    assert_eq!(hook["secrets"], json!(["signing_secret"]));
    let (status, m) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messages",
        json!({ "channel": "sms", "to": "+44 7700 900123", "text": "Gate 3 is open" }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{m}");
    assert_eq!(m["to"], "+447700900123");
    assert_eq!(messages::run_due(&notify).await.unwrap(), 1);
    {
        let got = gw.got.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert!(
            got[0].0.starts_with("t=") && got[0].0.contains(",v1="),
            "{}",
            got[0].0
        );
        assert_eq!(got[0].1["to"], "+447700900123");
        assert_eq!(got[0].1["text"], "Gate 3 is open");
        assert_eq!(got[0].1["project"], "sl");
    }
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/v1/projects/sl/messages/{}", m["id"].as_str().unwrap()),
        json!(null),
    )
    .await;
    assert_eq!(d["status"], "sent", "{d}");
    assert_eq!(d["provider_ref"], "gw-1");

    // Making the backup the main moves the old main to backup.
    let good_id = good["id"].as_str().unwrap();
    let dead_id = dead["id"].as_str().unwrap();
    let (status, p) = call(
        &app,
        Method::PATCH,
        &format!("/v1/projects/sl/messaging/providers/{good_id}"),
        json!({ "role": "main" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let (_, o) = call(&app, Method::GET, "/v1/projects/sl/messaging", json!(null)).await;
    let role = |id: &str| {
        o["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["role"]
            .clone()
    };
    assert_eq!(role(good_id), "main");
    assert_eq!(role(dead_id), "backup");
    // The secret survives a change that leaves it out.
    assert_eq!(p["secrets"], json!(["password"]));

    // A test send goes through that provider alone, and says how it went.
    let (status, t) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/messaging/providers/{dead_id}/test"),
        json!({ "to": "ops@acme.test" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["status"], "failed", "{t}");
    let (_, t) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/messaging/providers/{good_id}/test"),
        json!({ "to": "ops@acme.test" }),
    )
    .await;
    assert_eq!(t["status"], "sent", "{t}");
    assert!(
        t["sent_by"]
            .as_str()
            .unwrap()
            .contains("test of Fake relay"),
        "{t}"
    );

    // Unknown settings, and a push provider as a backup, are refused.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messaging/providers",
        json!({ "kind": "resend", "settings": { "from_email": "a@acme.test", "api_key": "re_x" } }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/messaging/providers",
        json!({ "kind": "expo", "role": "backup" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Removing the main makes the backup the main.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/projects/sl/messaging/providers/{good_id}"),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, o) = call(&app, Method::GET, "/v1/projects/sl/messaging", json!(null)).await;
    let email: Vec<_> = o["providers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["channel"] == "email")
        .collect();
    assert_eq!(email.len(), 1);
    assert_eq!(email[0]["id"], dead_id);
    assert_eq!(email[0]["role"], "main");
}
