//! Operators' other ways in: a link (and a code) by email, passkeys and GitHub, against a real
//! Postgres (`DATABASE_URL`) and a stand-in for GitHub.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::signin::{GithubSignIn, MailFuture, Mailer, SignInConfig};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{DerSignature, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";
const PASSWORD: &str = "correct horse battery";

#[derive(Default)]
struct Outbox(Mutex<Vec<(String, String, String)>>);

impl Mailer for Outbox {
    fn ready(&self) -> MailFuture<'_> {
        Box::pin(async { Ok(()) })
    }
    fn send<'a>(&'a self, to: &'a str, _: &'a str, text: &'a str, kept: &'a str) -> MailFuture<'a> {
        self.0
            .lock()
            .unwrap()
            .push((to.into(), text.into(), kept.into()));
        Box::pin(async { Ok(()) })
    }
}

fn app(db: PgPool, outbox: Arc<Outbox>, github: Option<String>) -> Router {
    app_with(db, outbox, github, true)
}

fn app_with(db: PgPool, outbox: Arc<Outbox>, github: Option<String>, passkeys: bool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let mut config = SignInConfig::for_issuer(ISSUER);
    config.passkeys = passkeys;
    config.github = github.map(|url| GithubSignIn {
        client_id: "gh-client".into(),
        client_secret: "gh-secret".into(),
        web_url: url.clone(),
        api_url: url,
    });
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER)
        .with_sign_in(config)
        .with_mailer(outbox);
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
        .merge(floor_identity::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_identity::http::public_router(identity));
    Router::new().nest("/v1", v1)
}

struct Res {
    status: StatusCode,
    location: String,
    json: Value,
}

async fn call(app: &Router, method: Method, uri: &str, token: Option<&str>, body: Value) -> Res {
    let mut b = Request::builder()
        .method(method)
        .uri(format!("/v1{uri}"))
        .header("content-type", "application/json")
        .header("origin", ISSUER);
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let res = app.clone().oneshot(b.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let location = res
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res {
        status,
        location,
        json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

/// An account; with `console`, a customer's (early access sets the flag; here it's set directly).
async fn seed(app: &Router, db: &PgPool, email: &str, console: bool) -> String {
    let r = call(
        app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        json!({ "email": email, "name": "Ayesha Khan", "password": PASSWORD }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    if console {
        sqlx::query("UPDATE identity.users SET customer = true WHERE email = $1")
            .bind(email)
            .execute(db)
            .await
            .unwrap();
    }
    r.json["id"].as_str().unwrap().to_owned()
}

async fn password_session(app: &Router, email: &str) -> String {
    let r = call(
        app,
        Method::POST,
        "/auth/login",
        None,
        json!({ "email": email, "password": PASSWORD }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    r.json["token"].as_str().unwrap().to_owned()
}

async fn events(db: &PgPool, user: &str) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT kind, detail FROM identity.user_events WHERE user_id = $1::uuid ORDER BY id",
    )
    .bind(user)
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_link_by_email_signs_in_once(db: PgPool) {
    let outbox = Arc::new(Outbox::default());
    let app = app(db.clone(), outbox.clone(), None);
    let id = seed(&app, &db, "ayesha@example.com", true).await;
    seed(&app, &db, "product-user@example.com", false).await;

    let r = call(&app, Method::GET, "/auth/methods", None, Value::Null).await;
    assert_eq!(
        r.json,
        json!({ "password": true, "passkey": true, "email_link": true, "github": false })
    );

    // Unknown addresses and product users get the same answer, and no email.
    for email in ["nobody@example.com", "product-user@example.com"] {
        let r = call(
            &app,
            Method::POST,
            "/auth/email-link",
            None,
            json!({ "email": email }),
        )
        .await;
        assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.json);
    }
    assert!(outbox.0.lock().unwrap().is_empty());

    let r = call(
        &app,
        Method::POST,
        "/auth/email-link",
        None,
        json!({ "email": " Ayesha@Example.com " }),
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let (to, text, kept) = outbox.0.lock().unwrap().pop().unwrap();
    assert_eq!(to, "ayesha@example.com");
    let token = text
        .split("http://floor.test/login#link=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert!(token.starts_with("flk_"));
    assert!(text.contains("15 minutes"));
    assert!(!kept.contains(&token), "the stored copy keeps no link");

    // It isn't an invite or reset link.
    let r = call(
        &app,
        Method::POST,
        "/auth/links/info",
        None,
        json!({ "token": token }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": token, "remember": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let session = r.json["token"].as_str().unwrap().to_owned();
    let me = call(&app, Method::GET, "/auth/me", Some(&session), Value::Null).await;
    assert_eq!(me.json["user"]["email"], "ayesha@example.com");

    // Once.
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": token }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A newer link voids the older one.
    for _ in 0..2 {
        call(
            &app,
            Method::POST,
            "/auth/email-link",
            None,
            json!({ "email": "ayesha@example.com" }),
        )
        .await;
    }
    let mails = outbox.0.lock().unwrap().clone();
    let link = |t: &str| {
        t.split("#link=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    };
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": link(&mails[0].1) }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": link(&mails[1].1) }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);

    // Five links per address per 15 minutes.
    for _ in 0..3 {
        call(
            &app,
            Method::POST,
            "/auth/email-link",
            None,
            json!({ "email": "ayesha@example.com" }),
        )
        .await;
    }
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link",
        None,
        json!({ "email": "ayesha@example.com" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);

    let ev = events(&db, &id).await;
    assert!(
        ev.iter()
            .any(|(k, d)| k == "signed_in" && d.contains("link by email"))
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_code_by_email_signs_in_once(db: PgPool) {
    let outbox = Arc::new(Outbox::default());
    let app = app(db.clone(), outbox.clone(), None);
    seed(&app, &db, "ayesha@example.com", true).await;

    let ask = || {
        call(
            &app,
            Method::POST,
            "/auth/email-link",
            None,
            json!({ "email": "ayesha@example.com" }),
        )
    };
    ask().await;
    let (_, text, kept) = outbox.0.lock().unwrap().pop().unwrap();
    let code = text
        .split("instead of the link:\n\n")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(code.len(), 8, "{text}");
    assert!(!kept.contains(&code), "the stored copy keeps no code");

    // The code redeems the same sign-in as the link, once.
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": code, "remember": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": code }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A newer email voids the older code too.
    ask().await;
    let (_, first, _) = outbox.0.lock().unwrap().pop().unwrap();
    let first = first
        .split("instead of the link:\n\n")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    ask().await;
    let r = call(
        &app,
        Method::POST,
        "/auth/email-link/redeem",
        None,
        json!({ "token": first }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn passkeys_stay_off_until_turned_on(db: PgPool) {
    let app = app_with(db.clone(), Arc::new(Outbox::default()), None, false);
    seed(&app, &db, "ayesha@example.com", true).await;
    let r = call(&app, Method::GET, "/auth/methods", None, Value::Null).await;
    assert_eq!(r.json["passkey"], false);
    let r = call(
        &app,
        Method::POST,
        "/auth/passkey/options",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.json);
    let session = password_session(&app, "ayesha@example.com").await;
    let r = call(
        &app,
        Method::POST,
        "/auth/passkeys/options",
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.json);
}

// --- passkeys: a software authenticator ---------------------------------------------------

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

fn unb64(s: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(s).unwrap()
}

fn cbor_bytes(major: u8, b: &[u8]) -> Vec<u8> {
    let mut out = if b.len() < 24 {
        vec![major | b.len() as u8]
    } else {
        vec![major | 24, b.len() as u8]
    };
    out.extend_from_slice(b);
    out
}

struct Authenticator {
    key: SigningKey,
    id: Vec<u8>,
    count: u32,
}

impl Authenticator {
    fn client_data(kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
        json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false })
            .to_string()
            .into_bytes()
    }

    fn auth_data(&self, rp: &str, flags: u8, attested: bool) -> Vec<u8> {
        let mut out = Sha256::digest(rp.as_bytes()).to_vec();
        out.push(flags);
        out.extend_from_slice(&self.count.to_be_bytes());
        if attested {
            out.extend_from_slice(&[0u8; 16]);
            out.extend_from_slice(&(self.id.len() as u16).to_be_bytes());
            out.extend_from_slice(&self.id);
            let point = self.key.verifying_key().to_sec1_point(false);
            let raw = point.as_bytes();
            out.extend_from_slice(&[0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21]);
            out.extend(cbor_bytes(0x40, &raw[1..33]));
            out.push(0x22);
            out.extend(cbor_bytes(0x40, &raw[33..65]));
        }
        out
    }

    /// `navigator.credentials.create`.
    fn create(&self, options: &Value) -> Value {
        let challenge = options["challenge"].as_str().unwrap();
        let rp = options["rp"]["id"].as_str().unwrap();
        let data = self.auth_data(rp, 0x01 | 0x04 | 0x40 | 0x08 | 0x10, true);
        let mut att = vec![0xa3];
        att.extend(cbor_bytes(0x60, b"fmt"));
        att.extend(cbor_bytes(0x60, b"none"));
        att.extend(cbor_bytes(0x60, b"attStmt"));
        att.push(0xa0);
        att.extend(cbor_bytes(0x60, b"authData"));
        att.extend(cbor_bytes(0x40, &data));
        json!({
            "name": "Test laptop",
            "client_data_json": b64(&Self::client_data("webauthn.create", challenge, ISSUER)),
            "attestation_object": b64(&att),
            "transports": ["internal", "made-up"],
        })
    }

    /// `navigator.credentials.get`.
    fn get(&mut self, options: &Value, user: &str) -> Value {
        self.count += 1;
        let challenge = options["challenge"].as_str().unwrap();
        let rp = options["rpId"].as_str().unwrap();
        let cd = Self::client_data("webauthn.get", challenge, ISSUER);
        let ad = self.auth_data(rp, 0x01 | 0x04, false);
        let mut signed = ad.clone();
        signed.extend_from_slice(&Sha256::digest(&cd));
        let sig: DerSignature = self.key.sign(&signed);
        let user = uuid::Uuid::parse_str(user).unwrap();
        json!({
            "id": b64(&self.id),
            "client_data_json": b64(&cd),
            "authenticator_data": b64(&ad),
            "signature": b64(sig.as_bytes()),
            "user_handle": b64(user.as_bytes()),
        })
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn passkeys_are_added_from_a_session_and_sign_in(db: PgPool) {
    let app = app(db.clone(), Arc::default(), None);
    let id = seed(&app, &db, "ayesha@example.com", true).await;
    let session = password_session(&app, "ayesha@example.com").await;

    // Passkeys belong to an account: not the admin token.
    let r = call(
        &app,
        Method::POST,
        "/auth/passkeys/options",
        Some(ADMIN),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let options = call(
        &app,
        Method::POST,
        "/auth/passkeys/options",
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(options.status, StatusCode::OK, "{}", options.json);
    assert_eq!(options.json["rp"]["id"], "floor.test");
    assert_eq!(
        unb64(options.json["user"]["id"].as_str().unwrap()),
        uuid::Uuid::parse_str(&id).unwrap().as_bytes()
    );
    assert_eq!(
        options.json["authenticatorSelection"]["residentKey"],
        "required"
    );

    let mut device = Authenticator {
        key: SigningKey::from_slice(&[9u8; 32]).unwrap(),
        id: b"device-credential-1".to_vec(),
        count: 0,
    };
    let created = device.create(&options.json);
    let r = call(
        &app,
        Method::POST,
        "/auth/passkeys",
        Some(&session),
        created.clone(),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    assert_eq!(r.json["name"], "Test laptop");
    assert_eq!(r.json["synced"], true);
    let passkey = r.json["id"].as_str().unwrap().to_owned();

    // The prompt is used up.
    let r = call(
        &app,
        Method::POST,
        "/auth/passkeys",
        Some(&session),
        created,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The next prompt excludes it.
    let again = call(
        &app,
        Method::POST,
        "/auth/passkeys/options",
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(again.json["excludeCredentials"][0]["id"], b64(&device.id));
    assert_eq!(
        again.json["excludeCredentials"][0]["transports"],
        json!(["internal"])
    );

    // Signing in, with no email asked.
    let options = call(
        &app,
        Method::POST,
        "/auth/passkey/options",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(options.json["rpId"], "floor.test");
    let assertion = device.get(&options.json, &id);
    let r = call(
        &app,
        Method::POST,
        "/auth/passkey/login",
        None,
        assertion.clone(),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let me = call(
        &app,
        Method::GET,
        "/auth/me",
        Some(r.json["token"].as_str().unwrap()),
        Value::Null,
    )
    .await;
    assert_eq!(me.json["user"]["email"], "ayesha@example.com");

    // Replaying it fails (the challenge is gone), and so does a wrong key.
    let r = call(&app, Method::POST, "/auth/passkey/login", None, assertion).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let options = call(
        &app,
        Method::POST,
        "/auth/passkey/options",
        None,
        Value::Null,
    )
    .await;
    let mut thief = Authenticator {
        key: SigningKey::from_slice(&[3u8; 32]).unwrap(),
        id: device.id.clone(),
        count: 10,
    };
    let r = call(
        &app,
        Method::POST,
        "/auth/passkey/login",
        None,
        thief.get(&options.json, &id),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let list = call(
        &app,
        Method::GET,
        "/auth/passkeys",
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(list.json.as_array().unwrap().len(), 1);
    assert!(list.json[0]["last_used_at"].is_string());

    // Removed, it no longer signs in.
    let r = call(
        &app,
        Method::DELETE,
        &format!("/auth/passkeys/{passkey}"),
        Some(&session),
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let options = call(
        &app,
        Method::POST,
        "/auth/passkey/options",
        None,
        Value::Null,
    )
    .await;
    let r = call(
        &app,
        Method::POST,
        "/auth/passkey/login",
        None,
        device.get(&options.json, &id),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let kinds: Vec<String> = events(&db, &id).await.into_iter().map(|(k, _)| k).collect();
    assert!(kinds.contains(&"passkey_added".into()) && kinds.contains(&"passkey_removed".into()));
}

// --- GitHub ------------------------------------------------------------------------------------

/// A stand-in for github.com and api.github.com: user 4242 (`ayesha-k`) with these emails.
async fn fake_github(emails: Value) -> String {
    use axum::routing::{get, post};
    let gh = Router::new()
        .route(
            "/login/oauth/access_token",
            post(|body: String| async move {
                let ok = body.contains("code=good")
                    && body.contains("client_secret=gh-secret")
                    && body.contains("code_verifier=");
                axum::Json(if ok {
                    json!({ "access_token": "gho_test", "token_type": "bearer" })
                } else {
                    json!({ "error": "bad_verification_code", "error_description": "The code is wrong." })
                })
            }),
        )
        .route(
            "/user",
            get(|h: axum::http::HeaderMap| async move {
                assert_eq!(h["authorization"], "Bearer gho_test");
                axum::Json(json!({ "id": 4242, "login": "ayesha-k" }))
            }),
        )
        .route("/user/emails", get(move || async move { axum::Json(emails) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, gh).await.unwrap() });
    format!("http://{addr}")
}

fn param(url: &str, key: &str) -> String {
    url.split(['?', '&', '#'])
        .find_map(|p| p.strip_prefix(&format!("{key}=")))
        .unwrap_or_default()
        .to_owned()
}

async fn github_round(app: &Router, code: &str) -> String {
    let r = call(
        app,
        Method::GET,
        "/auth/github/start?remember=true",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.json);
    assert!(
        r.location
            .contains("/login/oauth/authorize?client_id=gh-client")
    );
    assert!(r.location.contains("code_challenge_method=S256"));
    assert_eq!(
        param(&r.location, "redirect_uri"),
        "http%3A%2F%2Ffloor.test%2Fv1%2Fauth%2Fgithub%2Fcallback"
    );
    let state = param(&r.location, "state");
    let back = call(
        app,
        Method::GET,
        &format!("/auth/github/callback?code={code}&state={state}"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    back.location
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn github_links_by_verified_email_then_by_account(db: PgPool) {
    let url = fake_github(json!([
        { "email": "someone@else.com", "verified": true, "primary": true },
        { "email": "Ayesha@Example.com", "verified": true, "primary": false },
    ]))
    .await;
    let app = app(db.clone(), Arc::default(), Some(url));
    let id = seed(&app, &db, "ayesha@example.com", true).await;

    let methods = call(&app, Method::GET, "/auth/methods", None, Value::Null).await;
    assert_eq!(methods.json["github"], true);

    let back = github_round(&app, "good").await;
    assert!(
        back.starts_with("http://floor.test/login#github="),
        "{back}"
    );
    let code = param(&back, "github");
    let r = call(
        &app,
        Method::POST,
        "/auth/github/finish",
        None,
        json!({ "code": code }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["user"]["email"], "ayesha@example.com");
    // Kept signed in, as asked at the start.
    let days = (time::OffsetDateTime::parse(
        r.json["expires_at"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap()
        - time::OffsetDateTime::now_utc())
    .whole_days();
    assert!(days >= 29);
    // Once.
    let r = call(
        &app,
        Method::POST,
        "/auth/github/finish",
        None,
        json!({ "code": code }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Linked now: it holds even after the email changes on Floor.
    sqlx::query("UPDATE identity.users SET email = 'ayesha.khan@example.com' WHERE id = $1::uuid")
        .bind(&id)
        .execute(&db)
        .await
        .unwrap();
    let back = github_round(&app, "good").await;
    let r = call(
        &app,
        Method::POST,
        "/auth/github/finish",
        None,
        json!({ "code": param(&back, "github") }),
    )
    .await;
    assert_eq!(r.json["user"]["email"], "ayesha.khan@example.com");

    // GitHub refusing the code comes back as an error on the sign-in page.
    let back = github_round(&app, "bad").await;
    assert!(back.starts_with("http://floor.test/login#error="), "{back}");
    assert!(back.contains("code%20is%20wrong"));

    // A stale state.
    let r = call(
        &app,
        Method::GET,
        "/auth/github/callback?code=good&state=nope",
        None,
        Value::Null,
    )
    .await;
    assert!(
        r.location
            .contains("#error=That%20GitHub%20sign-in%20expired")
    );

    let ev = events(&db, &id).await;
    assert!(
        ev.iter()
            .any(|(k, d)| k == "github_linked" && d.contains("ayesha-k"))
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn github_without_a_matching_account_is_refused(db: PgPool) {
    let url = fake_github(json!([
        { "email": "ayesha@example.com", "verified": false, "primary": true },
    ]))
    .await;
    let app = app(db.clone(), Arc::default(), Some(url));
    seed(&app, &db, "ayesha@example.com", true).await;
    let back = github_round(&app, "good").await;
    assert!(back.contains("#error=No%20Floor%20account"), "{back}");
}
