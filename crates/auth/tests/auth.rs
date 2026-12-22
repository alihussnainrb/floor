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
    state: AuthState,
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
    let app = floor_auth::http::router(s.clone()).merge(
        floor_auth::admin::operator_router(s.clone()).layer(Extension(Principal::AdminToken)),
    );
    let mut t = T {
        app,
        state: s,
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
    // Phone codes need an SMS provider, and this project has none.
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

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_backend_manages_only_its_own_users(db: PgPool) {
    use floor_auth::backend::{self, Grant};
    let t = setup(db.clone()).await;
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": { "email_password": { "on": true, "confirm_email": true, "min_length": 10 } },
                "signup": "invite", "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let grant = |email: &str, role: Option<&str>| Grant {
        email: email.into(),
        name: Some("Ayesha Khan".into()),
        org: None,
        role: role.map(Into::into),
    };

    // No redirect URL yet: the invite can't be made, and no account is left behind.
    let refused = backend::grant(
        &t.state,
        "sac",
        grant("ayesha@example.com", Some("admin")),
        "backend:sac",
    )
    .await;
    assert!(refused.is_err());
    assert!(
        backend::person(&t.state, "sac", "ayesha@example.com")
            .await
            .unwrap()
            .is_none()
    );
    t.admin(
        Method::PUT,
        "/redirect-urls",
        json!({ "urls": [{ "url": "https://sac.test/*" }] }),
    )
    .await;

    // Not a role of the project: refused. Taking a role from a stranger: nothing happens.
    assert!(
        backend::grant(
            &t.state,
            "sac",
            grant("ayesha@example.com", Some("warden")),
            "b"
        )
        .await
        .is_err()
    );
    let none = backend::grant(&t.state, "sac", grant("nobody@example.com", None), "b")
        .await
        .unwrap();
    assert!(none.user.is_none());

    // A grant makes the account and an invite link to the product's own page; Floor sends nothing.
    let g = backend::grant(
        &t.state,
        "sac",
        grant("Ayesha@Example.com", Some("admin")),
        "b",
    )
    .await
    .unwrap();
    let link = g.invite_url.expect("an invite link");
    assert!(
        link.starts_with("https://sac.test/#type=invite&token=fal_"),
        "{link}"
    );
    assert!(t.outbox.lock().unwrap().is_empty());
    let u = g.user.unwrap();
    assert_eq!(u.role.as_deref(), Some("admin"));
    assert_eq!(serde_json::to_value(u.status).unwrap(), json!("invited"));
    let (status, s) = t
        .post(
            "/invite/accept",
            json!({ "token": token_of(&link), "password": "ayesha-password-1" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let refresh = s["refresh_token"].as_str().unwrap().to_owned();

    // Another role: the account stays, no new link.
    let g = backend::grant(
        &t.state,
        "sac",
        grant("ayesha@example.com", Some("guard")),
        "b",
    )
    .await
    .unwrap();
    assert!(g.invite_url.is_none());
    assert_eq!(g.user.unwrap().role.as_deref(), Some("guard"));

    // The role taken away: the account stays, its sessions end.
    let g = backend::grant(&t.state, "sac", grant("ayesha@example.com", None), "b")
        .await
        .unwrap();
    assert_eq!(g.user.unwrap().role, None);
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": refresh }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Disabled: can't sign in; enabled: can again. Someone the project lacks: not found.
    let u = backend::set_status(&t.state, "sac", "ayesha@example.com", false, "b")
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(u.status).unwrap(), json!("disabled"));
    let sign_in = json!({ "grant_type": "password", "email": "ayesha@example.com", "password": "ayesha-password-1" });
    assert_ne!(t.post("/token", sign_in.clone()).await.0, StatusCode::OK);
    backend::set_status(&t.state, "sac", "ayesha@example.com", true, "b")
        .await
        .unwrap();
    assert_eq!(t.post("/token", sign_in).await.0, StatusCode::OK);
    let missing = backend::set_status(&t.state, "sac", "nobody@example.com", false, "b").await;
    assert!(matches!(missing, Err(floor_core::Error::NotFound(_))));

    // Another project's backend sees none of them.
    sqlx::query("INSERT INTO core.projects (id, slug, name) VALUES ($1, 'other', 'Other')")
        .bind(Uuid::now_v7())
        .execute(&db)
        .await
        .unwrap();
    assert!(
        backend::person(&t.state, "other", "ayesha@example.com")
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn people_with_a_project_role_move_to_its_auth(db: PgPool) {
    let t = setup(db.clone()).await;
    let project: Uuid = sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = 'sac'")
        .fetch_one(&db)
        .await
        .unwrap();
    let hash = floor_identity::password::hash_blocking("old-password-1".into())
        .await
        .unwrap();
    let (ayesha, bilal) = (Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, status, password_hash) VALUES
            ($1, 'ayesha@example.com', 'Ayesha Khan', '01930000-0000-7000-8000-000000000001', 'active', $3),
            ($2, 'bilal@example.com', 'Bilal Ahmed', NULL, 'invited', NULL)",
    )
    .bind(ayesha)
    .bind(bilal)
    .bind(&hash)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO identity.user_roles (user_id, project_id, role, granted_by) VALUES
            ($1, $3, 'admin', 'test'), ($2, $3, 'resident', 'test')",
    )
    .bind(ayesha)
    .bind(bilal)
    .bind(project)
    .execute(&db)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO core.project_hostnames (hostname, project_id) VALUES ('sac.test', $1)",
    )
    .bind(project)
    .execute(&db)
    .await
    .unwrap();
    sqlx::raw_sql(include_str!(
        "../../../migrations/20261119000002_auth_move.sql"
    ))
    .execute(&db)
    .await
    .unwrap();

    // Email and password is on, and Ayesha signs in with her old password as the same `sub`.
    let (status, s) = t
        .post(
            "/token",
            json!({ "grant_type": "password", "email": "ayesha@example.com", "password": "old-password-1" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let c = claims(s["access_token"].as_str().unwrap());
    assert_eq!(c["sub"], json!(ayesha.to_string()));
    assert_eq!(c["roles"], json!(["admin"]));
    let (_, users) = t.admin(Method::GET, "/users", Value::Null).await;
    let users = users["users"].as_array().unwrap();
    let find = |e: &str| users.iter().find(|u| u["email"] == json!(e)).unwrap();
    assert_eq!(find("ayesha@example.com")["org"], json!("floor"));
    assert_eq!(find("ayesha@example.com")["email_confirmed"], json!(true));
    assert_eq!(find("bilal@example.com")["status"], json!("invited"));
    assert_eq!(find("bilal@example.com")["role"], json!("resident"));
    // Their links go back to the project's hostname.
    let (_, keys) = t.admin(Method::GET, "/keys", Value::Null).await;
    assert_eq!(
        keys["redirect_urls"][0]["url"],
        json!("https://sac.test/*"),
        "{keys}"
    );
}

/// Sign-ups open, by password (confirmed later, or not) and by code.
async fn open_sign_ups(t: &T) {
    let (status, r) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": {
                    "email_password": { "on": true, "confirm_email": false, "min_length": 10 },
                    "email_code": { "on": true, "send": "code" },
                },
                "signup": "open",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
}

/// Someone signs up with an address that isn't theirs and a password, and waits. When the
/// address's owner signs in with a code, that password and its sessions stop working.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_password_from_before_the_address_was_confirmed_goes(db: PgPool) {
    let t = setup(db.clone()).await;
    open_sign_ups(&t).await;
    let password = json!({ "email": "sana@example.com", "password": "not-sanas-password" });
    let (status, theirs) = t.post("/signup", password.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{theirs}");

    let sign_in = async || {
        let (status, _) = t
            .post("/code", json!({ "email": "sana@example.com" }))
            .await;
        assert_eq!(status, StatusCode::OK);
        let code = t.last(Kind::EmailCode).code.unwrap();
        let (status, s) = t
            .post(
                "/verify",
                json!({ "email": "sana@example.com", "code": code }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{s}");
        s
    };
    let by_password = async |pw: &str| {
        t.post(
            "/token",
            json!({ "grant_type": "password", "email": "sana@example.com", "password": pw }),
        )
        .await
        .0
    };
    let sana = sign_in().await;
    assert_eq!(sana["user"]["email_confirmed"], json!(true));
    assert_eq!(sana["user"]["has_password"], json!(false));
    assert_eq!(
        by_password("not-sanas-password").await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token",
                    "refresh_token": theirs["session"]["refresh_token"] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A password chosen after that is hers, and signing in with a code again leaves it.
    let (status, r) = t
        .call(
            Method::PATCH,
            "/auth/v1/sac/user",
            true,
            sana["access_token"].as_str(),
            json!({ "password": "sanas-own-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    sign_in().await;
    assert_eq!(by_password("sanas-own-password").await, StatusCode::OK);
}

/// A code allows five tries, also when the guesses arrive together.
#[sqlx::test(migrator = "MIGRATOR")]
async fn guesses_at_once_do_not_get_extra_tries(db: PgPool) {
    let t = setup(db.clone()).await;
    open_sign_ups(&t).await;
    let (status, _) = t
        .post(
            "/code",
            json!({ "email": "sana@example.com", "create_user": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let code = t.last(Kind::EmailCode).code.unwrap();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let guess = || {
        t.post(
            "/verify",
            json!({ "email": "sana@example.com", "code": wrong }),
        )
    };
    let guesses = futures_util::future::join_all((0..12).map(|_| guess())).await;
    assert!(
        guesses
            .iter()
            .all(|(status, _)| *status == StatusCode::UNPROCESSABLE_ENTITY)
    );
    // Only the guesses that were compared are failures; the rest were refused before.
    let compared: i64 =
        sqlx::query_scalar("SELECT count(*) FROM auth.events WHERE kind = 'sign_in_failed'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(compared, 5);
    let (status, _) = t
        .post(
            "/verify",
            json!({ "email": "sana@example.com", "code": code }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "used up");
}

/// The limit on one address holds whatever the caller writes in `X-Forwarded-For`: only what
/// the gateway saw counts.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_made_up_address_does_not_dodge_the_limit(db: PgPool) {
    let t = setup(db.clone()).await;
    let mut refused = 0;
    for i in 0..60 {
        let req = Request::builder()
            .uri("/auth/v1/sac/settings")
            .header("apikey", &t.key)
            .header("x-forwarded-for", format!("10.1.2.{i}, 203.0.113.9"))
            .header("x-real-ip", "203.0.113.9")
            .body(Body::empty())
            .unwrap();
        let res = t.app.clone().oneshot(req).await.unwrap();
        refused += usize::from(res.status() == StatusCode::TOO_MANY_REQUESTS);
    }
    assert!(refused > 0, "60 calls in a minute from one address");
}

/// A sign-up whose link has nowhere to go leaves no account behind.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_sign_up_that_cannot_send_its_link_makes_nothing(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, r) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": {
                    "email_password": { "on": true, "confirm_email": true, "min_length": 10 },
                },
                "signup": "open",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let (status, _) = t
        .post(
            "/signup",
            json!({ "email": "sana@example.com", "password": "sanas-own-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "no redirect URL");
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM auth.users")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(users, 0);
}

/// A role the project's users hold, or that new sign-ups get, stays on the project's list: their
/// tokens would go on carrying it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_role_people_hold_cant_be_removed(db: PgPool) {
    let t = setup(db.clone()).await;
    let set = async |roles: &[&str]| {
        let defs = roles
            .iter()
            .map(|r| floor::api::RoleDef {
                role: (*r).into(),
                description: String::new(),
            })
            .collect();
        floor_identity::roles::set(&db, "sac", defs).await
    };
    set(&["admin", "guard", "resident", "visitor"])
        .await
        .unwrap();
    let (status, v) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": { "email_password": { "on": true, "min_length": 10 } },
                "signup": "open", "signup_role": "resident",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, made) = t
        .admin(
            Method::POST,
            "/users",
            json!({ "email": "imran@sac.test", "password": "hunter22hunter", "role": "guard" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");

    let e = set(&["admin", "resident"]).await.unwrap_err().to_string();
    assert!(e.contains("1 user holds guard: choose"), "{e}");
    let e = set(&["admin", "guard"]).await.unwrap_err().to_string();
    assert!(e.contains("new sign-ups get resident"), "{e}");

    // Refused as a whole: the list is as it was. One nobody holds goes.
    let left = floor_identity::roles::list(&db, "sac").await.unwrap();
    assert_eq!(left.len(), 4);
    set(&["admin", "guard", "resident"]).await.unwrap();

    // Given another role first, guard may go too.
    let id = made["user"]["id"].as_str().unwrap();
    let (status, v) = t
        .admin(
            Method::PATCH,
            &format!("/users/{id}"),
            json!({ "role": "resident" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let left = set(&["admin", "resident"]).await.unwrap();
    assert_eq!(left.len(), 2);

    // Or their people move to another role as it goes, and sign-ups with them.
    let defs = |roles: &[&str]| -> Vec<floor::api::RoleDef> {
        roles
            .iter()
            .map(|r| floor::api::RoleDef {
                role: (*r).into(),
                description: String::new(),
            })
            .collect()
    };
    let to = |a: &str, b: &str| [(a.to_owned(), b.to_owned())].into();
    let replace = async |roles: &[&str], m: std::collections::BTreeMap<String, String>| {
        floor_identity::roles::replace(&db, "sac", defs(roles), &m, "test").await
    };
    // Only to a role that stays.
    let e = replace(&["admin"], to("resident", "warden")).await;
    assert!(
        e.unwrap_err()
            .to_string()
            .contains("isn't one of the roles that stay")
    );
    let left = replace(&["admin"], to("resident", "admin")).await.unwrap();
    assert_eq!((left[0].role.as_str(), left[0].users), ("admin", 1));
    let (_, v) = t
        .admin(Method::GET, &format!("/users/{id}"), Value::Null)
        .await;
    assert_eq!(v["role"], json!("admin"));
    let (_, v) = t.admin(Method::GET, "/settings", Value::Null).await;
    assert_eq!(v["signup_role"], json!("admin"));
    let (_, v) = t.admin(Method::GET, "/events", Value::Null).await;
    assert!(v.to_string().contains("role_changed"), "{v}");
}
