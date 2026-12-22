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
    )
    .hosted(true);
    let core = CoreState { db, secrets };
    floor_core::http::router(core)
        .nest(
            "/admin",
            floor_identity::http::admin_router(identity.clone()),
        )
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
    // It sees who asked for early access, and can't let anyone in or open sign-ups.
    let (status, _) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for (method, uri) in [
        (
            Method::POST,
            format!(
                "/admin/early-access/requests/{}/approve",
                uuid::Uuid::now_v7()
            ),
        ),
        (Method::PUT, "/admin/early-access/mode".to_owned()),
    ] {
        let (status, body) = call(
            &app,
            method,
            &uri,
            Some(&token),
            Some(json!({ "mode": "open" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {body}");
    }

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

const EMAIL: &str = "ali@floor.example.com";

/// A super user with a password and no second factor yet, as the installer makes one.
async fn installed(db: &PgPool, email: &str) -> uuid::Uuid {
    assert!(
        floor_identity::superusers::install(db, email, "Ali", PASSWORD.into())
            .await
            .unwrap()
    );
    sqlx::query_scalar("SELECT id FROM identity.superusers WHERE email = $1")
        .bind(email)
        .fetch_one(db)
        .await
        .unwrap()
}

/// Signs in with the password: the session's token and what it needs next.
async fn sign_in(app: &Router, email: &str) -> (String, String) {
    let (status, body) = call(
        app,
        Method::POST,
        "/admin/sign-in",
        None,
        Some(json!({ "email": email, "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["token"].as_str().unwrap().to_owned(),
        body["next"].as_str().unwrap().to_owned(),
    )
}

async fn set_up(app: &Router, session: &str) -> (StatusCode, String) {
    let (status, body) = call(
        app,
        Method::POST,
        "/admin/mfa/totp/setup",
        Some(session),
        None,
    )
    .await;
    (
        status,
        body["secret"].as_str().unwrap_or_default().to_owned(),
    )
}

async fn try_code(app: &Router, how: &str, session: &str, code: String) -> StatusCode {
    call(
        app,
        Method::POST,
        &format!("/admin/mfa/totp{how}"),
        Some(session),
        Some(json!({ "code": code })),
    )
    .await
    .0
}

/// Codes work once: lets a test use this half minute's again.
async fn forget_last_step(db: &PgPool) {
    sqlx::query("UPDATE identity.superusers SET totp_last_step = NULL")
        .execute(db)
        .await
        .unwrap();
}

/// A new authenticator app takes over only once a code from it checks out.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_unfinished_set_up_leaves_the_old_authenticator_on(db: PgPool) {
    let app = app(db.clone());
    installed(&db, EMAIL).await;
    let (session, next) = sign_in(&app, EMAIL).await;
    assert_eq!(next, "setup_totp");
    let (_, old) = set_up(&app, &session).await;
    assert_eq!(
        try_code(&app, "/confirm", &session, code(&old, 0)).await,
        StatusCode::OK
    );

    // Starts on a new phone, and never finishes: the password still isn't enough.
    let (status, new) = set_up(&app, &session).await;
    assert_eq!(status, StatusCode::OK);
    let (pending, next) = sign_in(&app, EMAIL).await;
    assert_eq!(next, "totp");
    assert_eq!(set_up(&app, &pending).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        try_code(&app, "/confirm", &pending, code(&new, 0)).await,
        StatusCode::FORBIDDEN
    );
    forget_last_step(&db).await;
    assert_eq!(
        try_code(&app, "", &pending, code(&new, 0)).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        try_code(&app, "", &pending, code(&old, 0)).await,
        StatusCode::OK
    );

    // Finishing it swaps them.
    assert_eq!(
        try_code(&app, "/confirm", &session, code(&new, 0)).await,
        StatusCode::OK
    );
    let (pending, _) = sign_in(&app, EMAIL).await;
    forget_last_step(&db).await;
    assert_eq!(
        try_code(&app, "", &pending, code(&old, 0)).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        try_code(&app, "", &pending, code(&new, 0)).await,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_code_works_once_even_at_the_same_moment(db: PgPool) {
    let app = app(db.clone());
    installed(&db, EMAIL).await;
    let (session, _) = sign_in(&app, EMAIL).await;
    let (_, secret) = set_up(&app, &session).await;
    assert_eq!(
        try_code(&app, "/confirm", &session, code(&secret, 0)).await,
        StatusCode::OK
    );
    let (a, _) = sign_in(&app, EMAIL).await;
    let (b, _) = sign_in(&app, EMAIL).await;
    forget_last_step(&db).await;
    let now = code(&secret, 0);
    let (a, b) = tokio::join!(
        try_code(&app, "", &a, now.clone()),
        try_code(&app, "", &b, now)
    );
    let mut both = [a, b];
    both.sort();
    assert_eq!(both, [StatusCode::OK, StatusCode::UNPROCESSABLE_ENTITY]);
}

/// Someone copied from an operator with a passkey and no authenticator app: the password alone
/// doesn't let them (or whoever has it) add one.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_account_with_a_passkey_finishes_with_it(db: PgPool) {
    let app = app(db.clone());
    let id = installed(&db, EMAIL).await;
    sqlx::query(
        "INSERT INTO identity.superuser_passkeys (id, superuser_id, credential_id, public_key, name)
         VALUES ($1, $2, 'cred', 'key', 'Laptop')",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(id)
    .execute(&db)
    .await
    .unwrap();

    let (pending, next) = sign_in(&app, EMAIL).await;
    assert_eq!(next, "passkey");
    assert_eq!(set_up(&app, &pending).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        try_code(&app, "/confirm", &pending, "123456".into()).await,
        StatusCode::FORBIDDEN
    );
    let (status, _) = call(&app, Method::GET, "/admin/superusers", Some(&pending), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A new password doesn't change that; forgetting the passkey, on the server, does.
    for (forget, next) in [(false, "passkey"), (true, "setup_totp")] {
        let made = floor_identity::superusers::recover(&db, EMAIL, None, forget)
            .await
            .unwrap();
        assert!(!made.created);
        let token = made.path.strip_prefix("/admin/welcome#").unwrap();
        let (status, body) = call(
            &app,
            Method::POST,
            "/admin/links/redeem",
            None,
            Some(json!({ "token": token, "password": PASSWORD })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["next"], next);
        // Either way, who was signed in before isn't any more.
        let (status, _) = call(&app, Method::GET, "/admin/me", Some(&pending), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

/// `floord superuser`: adding someone, letting a disabled one back in, the installer's way.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_server_can_always_make_a_way_in(db: PgPool) {
    use floor_identity::superusers::{install, recover};
    let app = app(db.clone());
    // Someone new needs a name.
    assert!(recover(&db, EMAIL, None, false).await.is_err());
    let made = recover(&db, " Ali@Floor.example.com ", Some("Ali"), false)
        .await
        .unwrap();
    assert!(made.created);
    let token = made.path.strip_prefix("/admin/welcome#").unwrap();
    let (status, info) = call(
        &app,
        Method::POST,
        "/admin/links/info",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(
        (info["email"].as_str(), info["kind"].as_str()),
        (Some(EMAIL), Some("invite"))
    );

    // The installer leaves someone who's there already as they are.
    assert!(
        !install(&db, EMAIL, "Someone", PASSWORD.into())
            .await
            .unwrap()
    );
    assert!(
        install(&db, "sara@floor.example.com", "Sara", "short".into())
            .await
            .is_err()
    );
    let sara = installed(&db, "sara@floor.example.com").await;

    // Disabled: turned back on, with a link to a new password.
    sqlx::query("UPDATE identity.superusers SET status = 'disabled' WHERE id = $1")
        .bind(sara)
        .execute(&db)
        .await
        .unwrap();
    let back = recover(&db, "sara@floor.example.com", None, false)
        .await
        .unwrap();
    assert!(!back.created);
    assert_eq!(
        sign_in(&app, "sara@floor.example.com").await.1,
        "setup_totp"
    );
}

/// Another super user resets a lost phone; nobody resets their own that way.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_super_user_resets_anothers_authenticator(db: PgPool) {
    let app = app(db.clone());
    let sara_email = "sara@floor.example.com";
    let ali = installed(&db, EMAIL).await;
    let sara = installed(&db, sara_email).await;
    let mut sessions = Vec::new();
    for email in [EMAIL, sara_email] {
        let (session, _) = sign_in(&app, email).await;
        let (_, secret) = set_up(&app, &session).await;
        assert_eq!(
            try_code(&app, "/confirm", &session, code(&secret, 0)).await,
            StatusCode::OK
        );
        sessions.push(session);
    }
    let reset = |id: uuid::Uuid, how: Option<Value>| {
        let (app, session) = (app.clone(), sessions[0].clone());
        async move {
            call(
                &app,
                Method::POST,
                &format!("/admin/superusers/{id}/reset"),
                Some(&session),
                how,
            )
            .await
        }
    };
    let forget = Some(json!({ "forget_authenticator": true }));
    let (status, _) = reset(ali, forget.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A password link alone leaves her authenticator app, and her session, on.
    let (status, body) = reset(sara, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(sign_in(&app, sara_email).await.1, "totp");
    let me = async |session: &str| {
        call(&app, Method::GET, "/admin/me", Some(session), None)
            .await
            .0
    };
    assert_eq!(me(&sessions[1]).await, StatusCode::OK);

    let (status, body) = reset(sara, forget).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(link_token(&body).starts_with("fsk_"));
    assert_eq!(me(&sessions[1]).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sign_in(&app, sara_email).await.1, "setup_totp");
}
