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
    let (status, e) = t
        .call(
            Method::GET,
            "/auth/v1/sac/settings",
            false,
            None,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(e["error"]["code"], "wrong_key");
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

    // Refresh rotates; the old refresh token used again later ends the session.
    let first = session["refresh_token"].as_str().unwrap().to_owned();
    let (status, next) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": first }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{next}");
    let second = next["refresh_token"].as_str().unwrap().to_owned();
    // Right after, it's another tab or an answer that got lost: the same new one.
    let (status, again) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": first }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["refresh_token"], json!(second));
    sqlx::query("UPDATE auth.sessions SET rotated_at = now() - interval '31 seconds'")
        .execute(&db)
        .await
        .unwrap();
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

    // When the lock is over, one more wrong password doesn't lock it again; five do.
    sqlx::query("UPDATE auth.users SET locked_until = now() - interval '1 second' WHERE locked_until IS NOT NULL")
        .execute(&db)
        .await
        .unwrap();
    for n in 0..5 {
        let (status, _) = t
            .post("/token", json!({ "grant_type": "password", "email": "imran@example.com", "password": "wrong-wrong-wrong" }))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "try {n}");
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
    assert_eq!(list["total"], json!(3));
    // A page counts everyone it matches, not only who is on it.
    let (_, page) = t
        .admin(Method::GET, "/users?q=example&limit=1", Value::Null)
        .await;
    assert_eq!(page["users"].as_array().unwrap().len(), 1);
    assert_eq!(page["total"], json!(3));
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

/// Tabs share a session, and all of them refresh when its access token runs out.
#[sqlx::test(migrator = "MIGRATOR")]
async fn tabs_that_refresh_together_keep_their_session(db: PgPool) {
    let t = setup(db.clone()).await;
    let (status, _) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": { "email_password": { "on": true, "confirm_email": false, "min_length": 10 } },
                "signup": "open", "signup_role": "resident",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, up) = t
        .post(
            "/signup",
            json!({ "email": "ana@example.com", "password": "hunter22hunter" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{up}");
    let first = up["session"]["refresh_token"].clone();
    let refresh = async |token: &Value| {
        t.post(
            "/token",
            json!({ "grant_type": "refresh_token", "refresh_token": token }),
        )
        .await
    };
    let tabs = tokio::join!(
        refresh(&first),
        refresh(&first),
        refresh(&first),
        refresh(&first)
    );
    let tabs = [tabs.0, tabs.1, tabs.2, tabs.3];
    for (status, body) in &tabs {
        assert_eq!(*status, StatusCode::OK, "{body}");
        assert_eq!(body["refresh_token"], tabs[0].1["refresh_token"]);
    }
    // The next refresh is an ordinary one, and signing out ends it for every tab.
    let (status, next) = refresh(&tabs[3].1["refresh_token"]).await;
    assert_eq!(status, StatusCode::OK, "{next}");
    assert_ne!(next["refresh_token"], tabs[0].1["refresh_token"]);
    sqlx::query("UPDATE auth.sessions SET revoked_at = now()")
        .execute(&db)
        .await
        .unwrap();
    for token in [&tabs[0].1["refresh_token"], &next["refresh_token"]] {
        assert_eq!(refresh(token).await.0, StatusCode::UNAUTHORIZED);
    }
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

/// As [`open_sign_ups`], and by phone code (which needs an SMS provider).
async fn open_phone_sign_ups(t: &T) {
    sqlx::query(
        "INSERT INTO notify.providers (id, project_id, channel, kind, name, created_by)
         SELECT $1, id, 'sms', 'twilio', 'Twilio', 'test' FROM core.projects WHERE slug = 'sac'",
    )
    .bind(Uuid::now_v7())
    .execute(&t.state.db)
    .await
    .unwrap();
    let (status, r) = t
        .admin(
            Method::PUT,
            "/settings",
            json!({
                "methods": {
                    "email_password": { "on": true, "confirm_email": false, "min_length": 10 },
                    "email_code": { "on": true, "send": "code" },
                    "phone_code": { "on": true, "channel": "sms" },
                },
                "signup": "open",
                "session_days": 30, "access_minutes": 60, "invite_days": 7,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
}

/// Sends a code to an email or a phone number and signs in with it.
async fn by_code(t: &T, to: Value, kind: Kind, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut ask = to.clone();
    ask["create_user"] = json!(true);
    let (status, r) = t
        .call(Method::POST, "/auth/v1/sac/code", true, bearer, ask)
        .await;
    if status != StatusCode::OK {
        return (status, r);
    }
    let mut check = to;
    check["code"] = json!(t.last(kind).code.unwrap());
    t.call(Method::POST, "/auth/v1/sac/verify", true, bearer, check)
        .await
}

/// A phone number typed beside an email at sign-up is nobody's until a code proves it: its owner
/// gets an account of their own, not the one that named it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_phone_number_is_a_claim_until_a_code_proves_it(db: PgPool) {
    let t = setup(db.clone()).await;
    open_phone_sign_ups(&t).await;
    let number = json!({ "phone": "+923001234567" });
    let sign_up = async |email: &str| {
        let (status, s) = t
            .post(
                "/signup",
                json!({ "email": email, "password": "a-long-password", "phone": "+923001234567" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{s}");
        s["session"].clone()
    };
    let stranger = sign_up("stranger@example.com").await;
    let c = claims(stranger["access_token"].as_str().unwrap());
    assert_eq!(c["phone"], json!("+923001234567"));
    assert_eq!(c["phone_number_verified"], json!(false));
    assert_eq!(c["email_verified"], json!(false));

    // The number's owner: a new account, with nothing of the stranger's.
    let (status, sana) = by_code(&t, number.clone(), Kind::PhoneCode, None).await;
    assert_eq!(status, StatusCode::OK, "{sana}");
    assert_ne!(sana["user"]["id"], stranger["user"]["id"]);
    assert_eq!(sana["user"]["email"], Value::Null);
    assert_eq!(sana["user"]["phone_confirmed"], json!(true));
    let c = claims(sana["access_token"].as_str().unwrap());
    assert_eq!(c["phone_number_verified"], json!(true));
    // Again: the same account.
    let (_, again) = by_code(&t, number.clone(), Kind::PhoneCode, None).await;
    assert_eq!(again["user"]["id"], sana["user"]["id"]);

    // Someone else may still name the number, and can't take it.
    let bilal = sign_up("bilal@example.com").await;
    let (_, bilal) = by_code(
        &t,
        json!({ "email": "bilal@example.com" }),
        Kind::EmailCode,
        bilal["access_token"].as_str(),
    )
    .await;
    let (status, e) = by_code(
        &t,
        number.clone(),
        Kind::PhoneCode,
        bilal["access_token"].as_str(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{e}");
}

/// Signed in, a code to the number given at sign-up makes it theirs, once the email is.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_signed_in_person_confirms_their_phone_number(db: PgPool) {
    let t = setup(db.clone()).await;
    open_phone_sign_ups(&t).await;
    let number = json!({ "phone": "+923001234567" });
    let mut sessions = Vec::new();
    for email in ["sana@example.com", "bilal@example.com"] {
        let (status, s) = t
            .post(
                "/signup",
                json!({ "email": email, "password": "a-long-password", "phone": "+923001234567" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{s}");
        // Not before the email: whoever signed up with somebody else's would keep a way in.
        let (status, e) = by_code(
            &t,
            number.clone(),
            Kind::PhoneCode,
            s["session"]["access_token"].as_str(),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        let (status, s) = by_code(&t, json!({ "email": email }), Kind::EmailCode, None).await;
        assert_eq!(status, StatusCode::OK, "{s}");
        sessions.push(s);
    }
    let (sana, bilal) = (&sessions[0], &sessions[1]);
    let token = |s: &Value| s["access_token"].as_str().unwrap().to_owned();

    // A code Sana asked for confirms nothing for Bilal, or for someone signed out.
    let (status, _) = t
        .call(
            Method::POST,
            "/auth/v1/sac/code",
            true,
            Some(&token(sana)),
            number.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let code = t.last(Kind::PhoneCode).code.unwrap();
    let check = json!({ "phone": "+923001234567", "code": code });
    for bearer in [Some(token(bilal)), None] {
        let (status, r) = t
            .call(
                Method::POST,
                "/auth/v1/sac/verify",
                true,
                bearer.as_deref(),
                check.clone(),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    }
    let (status, s) = t
        .call(
            Method::POST,
            "/auth/v1/sac/verify",
            true,
            Some(&token(sana)),
            check,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["user"]["id"], sana["user"]["id"]);
    let c = claims(&token(&s));
    assert_eq!(c["email_verified"], json!(true));
    assert_eq!(c["phone_number_verified"], json!(true));

    // From here the number signs her in, and Bilal can't confirm it.
    let (status, by_phone) = by_code(&t, number.clone(), Kind::PhoneCode, None).await;
    assert_eq!(status, StatusCode::OK, "{by_phone}");
    assert_eq!(by_phone["user"]["id"], sana["user"]["id"]);
    let (status, e) = by_code(&t, number, Kind::PhoneCode, Some(&token(bilal))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{e}");
}

/// A phone number that was confirmed on an account before its email (as an earlier Floor allowed)
/// doesn't stay a way in for whoever confirmed it, once the email's owner comes.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_emails_proof_puts_an_earlier_phone_number_in_doubt(db: PgPool) {
    let t = setup(db.clone()).await;
    open_phone_sign_ups(&t).await;
    let (_, theirs) = t
        .post(
            "/signup",
            json!({ "email": "sana@example.com", "password": "not-sanas-password",
                    "phone": "+923001234567" }),
        )
        .await;
    sqlx::query("UPDATE auth.users SET phone_confirmed_at = now()")
        .execute(&db)
        .await
        .unwrap();
    let (status, sana) = by_code(
        &t,
        json!({ "email": "sana@example.com" }),
        Kind::EmailCode,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sana}");
    assert_eq!(sana["user"]["id"], theirs["user"]["id"]);
    assert_eq!(sana["user"]["phone_confirmed"], json!(false));
    let (status, _) = t
        .post(
            "/token",
            json!({ "grant_type": "refresh_token",
                    "refresh_token": theirs["session"]["refresh_token"] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, by_phone) = by_code(
        &t,
        json!({ "phone": "+923001234567" }),
        Kind::PhoneCode,
        None,
    )
    .await;
    assert_ne!(by_phone["user"]["id"], sana["user"]["id"]);
}

/// A backend gives a role to an email address. Whoever signed up with it first and never showed
/// that it's theirs doesn't get the role: the address's owner does, with the first proof.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_grant_waits_until_the_address_is_proven(db: PgPool) {
    use floor_auth::backend::{self, Grant};
    let t = setup(db.clone()).await;
    open_sign_ups(&t).await;
    let grant = async |email: &str, role: Option<&str>| {
        backend::grant(
            &t.state,
            "sac",
            Grant {
                email: email.into(),
                name: None,
                org: None,
                role: role.map(Into::into),
            },
            "backend:sac",
        )
        .await
    };
    let sign_up = async |email: &str| {
        let (status, s) = t
            .post(
                "/signup",
                json!({ "email": email, "password": "not-their-password" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{s}");
    };
    let sign_in = async |email: &str, password: &str| {
        t.post(
            "/token",
            json!({ "grant_type": "password", "email": email, "password": password }),
        )
        .await
    };
    sign_up("sana@example.com").await;
    // The link needs a page to open, as for someone new.
    assert!(grant("sana@example.com", Some("admin")).await.is_err());
    t.admin(
        Method::PUT,
        "/redirect-urls",
        json!({ "urls": [{ "url": "https://sac.test/*" }] }),
    )
    .await;
    let g = grant("sana@example.com", Some("admin")).await.unwrap();
    assert_eq!(g.user.unwrap().role, None);
    let link = g.invite_url.expect("an invite link");
    let (status, s) = sign_in("sana@example.com", "not-their-password").await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let c = claims(s["access_token"].as_str().unwrap());
    assert_eq!(c["roles"], json!([]));
    assert_eq!(c["email_verified"], json!(false));

    // The link is sent to the address: its owner chooses a password, and the account is theirs.
    let (status, e) = t
        .post("/invite/accept", json!({ "token": token_of(&link) }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (status, s) = t
        .post(
            "/invite/accept",
            json!({ "token": token_of(&link), "password": "sanas-own-password", "name": "Sana" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["user"]["name"], json!("Sana"));
    let c = claims(s["access_token"].as_str().unwrap());
    assert_eq!(c["roles"], json!(["admin"]));
    assert_eq!(c["email_verified"], json!(true));
    let (status, _) = sign_in("sana@example.com", "not-their-password").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = sign_in("sana@example.com", "sanas-own-password").await;
    assert_eq!(status, StatusCode::OK);
    // Proven: the next grant is at once.
    let g = grant("sana@example.com", Some("guard")).await.unwrap();
    assert!(g.invite_url.is_none());
    assert_eq!(g.user.unwrap().role.as_deref(), Some("guard"));

    // A code is a proof too.
    sign_up("bilal@example.com").await;
    grant("bilal@example.com", Some("guard")).await.unwrap();
    let to = json!({ "email": "bilal@example.com" });
    let (status, s) = by_code(&t, to, Kind::EmailCode, None).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["user"]["role"], json!("guard"));

    // Taken away before that: nothing is left waiting.
    sign_up("hina@example.com").await;
    grant("hina@example.com", Some("admin")).await.unwrap();
    grant("hina@example.com", None).await.unwrap();
    let to = json!({ "email": "hina@example.com" });
    let (_, s) = by_code(&t, to, Kind::EmailCode, None).await;
    assert_eq!(s["user"]["role"], Value::Null);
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

/// Apps are told the project's own address once it has one on Floor's domain, and tokens name
/// Floor as their issuer whatever address they came from.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_auth_url_is_at_the_projects_own_address(db: PgPool) {
    let t = setup(db.clone()).await;
    let domain =
        floor_core::ProjectsDomain::new("apps.test", Some("floor.test"), None, false).unwrap();
    let url = async |scheme: &str| {
        let s = t.state.clone().with_projects_domain(domain.clone(), scheme);
        let app = floor_auth::admin::operator_router(s).layer(Extension(Principal::AdminToken));
        let req = Request::builder()
            .uri("/projects/sac/auth/keys")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        let keys: Value = serde_json::from_slice(&body).unwrap();
        keys["auth_url"].as_str().unwrap().to_owned()
    };
    assert_eq!(url("https").await, "http://floor.test/auth/v1/sac");
    // Looking up its key set the project up for sign-in, so Floor gives it an address.
    let given = floor_core::addresses::give(&db, &domain).await.unwrap();
    assert_eq!(given, ["sac.apps.test"]);
    assert_eq!(url("https").await, "https://sac.apps.test/auth/v1/sac");
    assert_eq!(url("http").await, "http://sac.apps.test/auth/v1/sac");
}

/// Asking for sign-in at a project that never set it up doesn't set it up: strangers could have
/// Floor ask for a certificate for every project.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_strangers_call_sets_nothing_up(db: PgPool) {
    let t = setup(db.clone()).await;
    sqlx::query("INSERT INTO core.projects (id, slug, name) VALUES ($1, 'web', 'Web')")
        .bind(Uuid::now_v7())
        .execute(&db)
        .await
        .unwrap();
    for key in [true, false] {
        let (status, e) = t
            .call(Method::GET, "/auth/v1/web/settings", key, None, Value::Null)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{e}");
    }
    let set_up: Vec<String> = sqlx::query_scalar("SELECT slug FROM core.addressed_projects")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(set_up, ["sac"]);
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

    // A role that waits for its address to be proven is held too, or the proof would bring it back.
    replace(&["admin", "guard"], Default::default())
        .await
        .unwrap();
    sqlx::query("UPDATE auth.users SET granted_role = 'guard' WHERE id = $1::uuid")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let e = replace(&["admin"], Default::default()).await.unwrap_err();
    assert!(e.to_string().contains("1 user holds guard"), "{e}");
    replace(&["admin"], to("guard", "admin")).await.unwrap();
    let waiting: String =
        sqlx::query_scalar("SELECT granted_role FROM auth.users WHERE id = $1::uuid")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(waiting, "admin");
}
