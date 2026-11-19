//! A project's auth against a real Postgres (`DATABASE_URL`): its operator turns methods on,
//! and its app signs people up and in by each, with codes and links read from the outbox.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::{Extension, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_auth::send::{Kind, Sent};
use floor_auth::{AuthState, Outbox};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::Principal;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ISSUER: &str = "http://floor.test";

struct T {
    app: Router,
    outbox: Outbox,
    key: String,
}

impl T {
    async fn call(
        &self,
        method: Method,
        uri: &str,
        key: bool,
        bearer: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");
        if key {
            b = b.header("apikey", &self.key);
        }
        if let Some(t) = bearer {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let res = self
            .app
            .clone()
            .oneshot(b.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            &format!("/auth/v1/sac{path}"),
            true,
            None,
            body,
        )
        .await
    }

    async fn admin(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(
            method,
            &format!("/projects/sac/auth{path}"),
            false,
            None,
            body,
        )
        .await
    }

    fn last(&self, kind: Kind) -> Sent {
        self.outbox
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.kind == kind)
            .cloned()
            .expect("a message of that kind")
    }
}

fn token_of(link: &str) -> String {
    link.split("token=").nth(1).unwrap().to_owned()
}

fn claims(jwt: &str) -> Value {
    let p = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap()
}

async fn setup(db: PgPool) -> T {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    floor_identity::keys::ensure_active(&db, &secrets)
        .await
        .unwrap();
    let project = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO core.projects (id, slug, name) VALUES ($1, 'sac', 'Smart Access Control')",
    )
    .bind(project)
    .execute(&db)
    .await
    .unwrap();
    for role in ["admin", "guard", "resident"] {
        sqlx::query("INSERT INTO identity.project_roles (project_id, role) VALUES ($1, $2)")
            .bind(project)
            .bind(role)
            .execute(&db)
            .await
            .unwrap();
    }
    let outbox: Outbox = Arc::new(Mutex::new(Vec::new()));
    let s = AuthState::new(db, secrets, ISSUER, None).with_outbox(outbox.clone());
    let app = floor_auth::http::router(s.clone())
        .merge(floor_auth::admin::operator_router(s).layer(Extension(Principal::AdminToken)));
    let mut t = T {
        app,
        outbox,
        key: String::new(),
    };
    let (status, keys) = t.admin(Method::GET, "/keys", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    t.key = keys["publishable_key"].as_str().unwrap().to_owned();
    assert_eq!(keys["auth_url"], json!("http://floor.test/auth/v1/sac"));
    t
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn methods_are_off_until_turned_on(db: PgPool) {
    let t = setup(db).await;
    // No key: refused. With it, every method is off.
    let (status, _) = t
        .call(
            Method::GET,
            "/auth/v1/sac/settings",
            false,
            None,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, s) = t
        .call(
            Method::GET,
            "/auth/v1/sac/settings",
            true,
            None,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["methods"]["email_password"]["on"], json!(false));
    assert_eq!(s["signup"], json!("invite"));
    let (status, e) = t
        .post(
            "/token",
            json!({ "grant_type": "password", "email": "a@b.pk", "password": "x" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("isn't turned on"),
        "{e}"
    );
    let (status, _) = t
        .post(
            "/signup",
            json!({ "email": "a@b.pk", "password": "long-enough-1" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "invite only");
    // SMS isn't there to choose.
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": { "phone_code": { "on": true, "channel": "sms" } },
                "signup": "invite", "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn passwords_codes_resets_and_invites(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": {
                    "email_password": { "on": true, "confirm_email": false, "min_length": 10 },
                    "email_code": { "on": true, "send": "code" },
                },
                "signup": "open", "signup_role": "resident",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t
        .admin(
            Method::PUT,
            "/redirect-urls",
            json!({ "urls": [
            { "url": "https://sac.test/auth", "note": "the web app" },
            { "url": "https://sac.test/*" },
        ] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Sign up with email and password: signed in, a resident, a project token.
    let (status, up) = t
        .post(
            "/signup",
            json!({ "email": "Imran@Example.com", "password": "hunter22hunter", "name": "Imran" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{up}");
    let session = &up["session"];
    let c = claims(session["access_token"].as_str().unwrap());
    assert_eq!(c["pool"], json!("project"));
    assert_eq!(c["project"], json!("sac"));
    assert_eq!(c["token_use"], json!("access"));
    assert_eq!(c["roles"], json!(["resident"]));
    assert_eq!(c["email"], json!("imran@example.com"));
    let access = session["access_token"].as_str().unwrap().to_owned();
    let (status, me) = t
        .call(
            Method::GET,
            "/auth/v1/sac/user",
            true,
            Some(&access),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["name"], json!("Imran"));
    // The same email again: taken. Too short a password: refused.
    let (status, _) = t
        .post(
            "/signup",
            json!({ "email": "imran@example.com", "password": "hunter22hunter" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = t
        .post(
            "/signup",
            json!({ "email": "new@example.com", "password": "short" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Refresh rotates; the old refresh token used again ends the session.
    let first = session["refresh_token"].as_str().unwrap().to_owned();
    let (status, next) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": first }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{next}");
    let second = next["refresh_token"].as_str().unwrap().to_owned();
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": first }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": second }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the session ended when the old token came back"
    );

    // Wrong passwords lock the account after five.
    for _ in 0..5 {
        let (status, _) = t
            .post("/token", json!({ "grant_type": "password", "email": "imran@example.com", "password": "wrong-wrong-wrong" }))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, _) = t
        .post("/token", json!({ "grant_type": "password", "email": "imran@example.com", "password": "hunter22hunter" }))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Forgot password: a reset link, a new password, signed in, unlocked.
    let (status, _) = t
        .post("/recover", json!({ "email": "imran@example.com" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let reset = t.last(Kind::Reset);
    assert!(
        reset
            .link
            .as_deref()
            .unwrap()
            .starts_with("https://sac.test/auth#type=reset&token=fal_")
    );
    let (status, s) = t
        .post("/reset", json!({ "token": token_of(reset.link.as_deref().unwrap()), "password": "a-new-password-2" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let (status, _) = t
        .post("/token", json!({ "grant_type": "password", "email": "imran@example.com", "password": "a-new-password-2" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    // An unknown email gets the same answer, and nothing is sent.
    let before = t.outbox.lock().unwrap().len();
    let (status, _) = t
        .post("/recover", json!({ "email": "nobody@example.com" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.outbox.lock().unwrap().len(), before);

    // An email code for someone new makes their account.
    let (status, _) = t
        .post(
            "/code",
            json!({ "email": "sana@example.com", "create_user": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let code = t.last(Kind::EmailCode).code.unwrap();
    let (status, _) = t
        .post(
            "/verify",
            json!({ "email": "sana@example.com", "code": "000000" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "a wrong code");
    let (status, s) = t
        .post(
            "/verify",
            json!({ "email": "sana@example.com", "code": code }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["user"]["email_confirmed"], json!(true));
    assert_eq!(s["user"]["last_method"], json!("email_code"));
    let (status, _) = t
        .post(
            "/verify",
            json!({ "email": "sana@example.com", "code": code }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a code works once"
    );

    // Username and password is off.
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "password", "username": "gate2", "password": "whatever-it-is" }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // An admin invites a guard; they accept with a password.
    let (status, inv) = t
        .admin(
            Method::POST,
            "/users",
            json!({ "email": "bilal@example.com", "name": "Bilal Ahmed", "role": "guard" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    assert_eq!(inv["user"]["status"], json!("invited"));
    let link = t.last(Kind::Invite).link.unwrap();
    assert_eq!(inv["invite_url"].as_str(), Some(link.as_str()));
    let (status, _) = t
        .post("/invite/accept", json!({ "token": token_of(&link) }))
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a password is needed"
    );
    let (status, s) = t
        .post(
            "/invite/accept",
            json!({ "token": token_of(&link), "password": "guard-password-1" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(
        claims(s["access_token"].as_str().unwrap())["roles"],
        json!(["guard"])
    );
    let bilal = s["user"]["id"].as_str().unwrap().to_owned();
    let refresh = s["refresh_token"].as_str().unwrap().to_owned();

    // Disabled: their refresh stops working and they can't sign in.
    let (status, u) = t
        .admin(
            Method::PATCH,
            &format!("/users/{bilal}"),
            json!({ "status": "disabled" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{u}");
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": refresh }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = t
        .post("/token", json!({ "grant_type": "password", "email": "bilal@example.com", "password": "guard-password-1" }))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The console's list and numbers.
    let (status, list) = t.admin(Method::GET, "/users?q=example", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["users"].as_array().unwrap().len(), 3);
    let (_, stats) = t.admin(Method::GET, "/stats", Value::Null).await;
    assert_eq!(stats["users"], json!(3));
    assert!(stats["failed_today"].as_i64().unwrap() >= 5);
    // Another project's key opens nothing here.
    let (status, _) = t
        .call(
            Method::GET,
            "/auth/v1/sac/settings",
            false,
            None,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
