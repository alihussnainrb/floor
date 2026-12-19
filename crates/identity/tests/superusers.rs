//! Super users against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs): the first
//! one made with the admin token, its invite, an authenticator app as the second factor, signing
//! in again, tokens, and adding and disabling others.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha1::Sha1;
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const PASSWORD: &str = "a long password for tests";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let core = CoreState { db, secrets };
    floor_core::http::router(core)
        .merge(floor_identity::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_identity::http::public_router(identity))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = app
        .clone()
        .oneshot(
            req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

fn unbase32(s: &str) -> Vec<u8> {
    let (mut buf, mut bits, mut out) = (0u32, 0u32, Vec::new());
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => panic!("not base32: {c}"),
        };
        buf = (buf << 5) | u32::from(v);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

/// What an authenticator app shows, `steps` 30-second steps from now.
fn code(secret: &str, steps: i64) -> String {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let counter = (now / 30 + steps) as u64;
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&unbase32(secret)).unwrap();
    mac.update(&counter.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let at = usize::from(h[19] & 0x0f);
    let bin = (u32::from(h[at]) & 0x7f) << 24
        | u32::from(h[at + 1]) << 16
        | u32::from(h[at + 2]) << 8
        | u32::from(h[at + 3]);
    format!("{:06}", bin % 1_000_000)
}

fn link_token(invited: &Value) -> String {
    let link = invited["link"].as_str().unwrap();
    assert!(link.contains("/admin/welcome#fsk_"), "{link}");
    link.rsplit_once('#').unwrap().1.to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn first_super_user_signs_in_with_a_second_factor(db: PgPool) {
    let app = app(db.clone());

    // The admin token makes the first super user, and only the first.
    let (status, ali) = call(
        &app,
        Method::POST,
        "/admin/superusers",
        Some(ADMIN),
        Some(json!({ "email": "Ali@Floor.example.com", "name": "Ali" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{ali}");
    assert_eq!(ali["superuser"]["email"], "ali@floor.example.com");
    assert_eq!(ali["superuser"]["status"], "invited");
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/superusers",
        Some(ADMIN),
        Some(json!({ "email": "other@floor.example.com", "name": "Other" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The invite: who it's for, then a password, then a session that can only finish signing in.
    let link = link_token(&ali);
    let (status, info) = call(
        &app,
        Method::POST,
        "/admin/links/info",
        None,
        Some(json!({ "token": link })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["kind"], "invite");
    let (status, pending) = call(
        &app,
        Method::POST,
        "/admin/links/redeem",
        None,
        Some(json!({ "token": link, "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pending}");
    assert_eq!(pending["next"], "setup_totp");
    let pending = pending["token"].as_str().unwrap().to_owned();
    assert!(pending.starts_with("fsu_"));
    // Used once.
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/links/info",
        None,
        Some(json!({ "token": link })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = call(&app, Method::GET, "/admin/superusers", Some(&pending), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // An authenticator app: set up, a wrong code, the right one.
    let (status, setup) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp/setup",
        Some(&pending),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{setup}");
    let secret = setup["secret"].as_str().unwrap().to_owned();
    assert!(
        setup["uri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/Floor%20admin:ali@floor.example.com?secret=")
    );
    let wrong = if code(&secret, 0) == "000000" {
        "111111"
    } else {
        "000000"
    };
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp/confirm",
        Some(&pending),
        Some(json!({ "code": wrong })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, me) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp/confirm",
        Some(&pending),
        Some(json!({ "code": code(&secret, 0) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["next"], "done");
    assert_eq!(me["totp"], true);
    let session = pending;

    let (status, list) = call(&app, Method::GET, "/admin/superusers", Some(&session), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list[0]["status"], "active");

    // Signing in again: a password, then a code (each code works once).
    let (status, again) = call(
        &app,
        Method::POST,
        "/admin/sign-in",
        None,
        Some(json!({ "email": "ali@floor.example.com", "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["next"], "totp");
    let again = again["token"].as_str().unwrap().to_owned();
    // The step before the one just used: used already (or, past a step's end, too old).
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp",
        Some(&again),
        Some(json!({ "code": code(&secret, -1) })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp",
        Some(&again),
        Some(json!({ "code": code(&secret, 1) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A password alone can't swap the authenticator app out.
    let (status, again2) = call(
        &app,
        Method::POST,
        "/admin/sign-in",
        None,
        Some(json!({ "email": "ali@floor.example.com", "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/mfa/totp/setup",
        Some(again2["token"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong passwords: the same answer as an unknown email, then a limit.
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/sign-in",
        None,
        Some(json!({ "email": "nobody@floor.example.com", "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let mut last = StatusCode::OK;
    for _ in 0..6 {
        last = call(
            &app,
            Method::POST,
            "/admin/sign-in",
            None,
            Some(
                json!({ "email": "ali@floor.example.com", "password": "not the password at all" }),
            ),
        )
        .await
        .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    // Tokens: they expire, 90 days at most; a token reads but can't add super users.
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/tokens",
        Some(&session),
        Some(json!({ "name": "ci", "expires_in_days": 91 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, made) = call(
        &app,
        Method::POST,
        "/admin/tokens",
        Some(&session),
        Some(json!({ "name": "ci", "expires_in_days": 30 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let token = made["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("fsa_"));
    let (status, _) = call(&app, Method::GET, "/admin/superusers", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/superusers",
        Some(&token),
        Some(json!({ "email": "sara@floor.example.com", "name": "Sara" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Adding and disabling another, from a session with a fresh second factor.
    let (status, sara) = call(
        &app,
        Method::POST,
        "/admin/superusers",
        Some(&session),
        Some(json!({ "email": "sara@floor.example.com", "name": "Sara" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sara}");
    let sara_id = sara["superuser"]["id"].as_str().unwrap().to_owned();
    let ali_id = list[0]["id"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/admin/superusers/{ali_id}"),
        Some(&session),
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, off) = call(
        &app,
        Method::PATCH,
        &format!("/admin/superusers/{sara_id}"),
        Some(&session),
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{off}");
    assert_eq!(off["status"], "disabled");
    // Her invite stops working with her.
    let (status, _) = call(
        &app,
        Method::POST,
        "/admin/links/info",
        None,
        Some(json!({ "token": link_token(&sara) })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // After 15 minutes, a sensitive change asks for a code again.
    sqlx::query("UPDATE identity.superuser_sessions SET mfa_at = now() - interval '16 minutes'")
        .execute(&db)
        .await
        .unwrap();
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/superusers",
        Some(&session),
        Some(json!({ "email": "omar@floor.example.com", "name": "Omar" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Signing out ends the session.
    let (status, _) = call(&app, Method::POST, "/admin/sign-out", Some(&session), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, "/admin/superusers", Some(&session), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
