//! Identity API tests against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs).
//! The router is composed the way floord composes it.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::{CreateProject, Invited, LoginResponse, User};
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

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
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

async fn login(app: &Router, email: &str, password: &str) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        "/auth/login",
        None,
        Some(json!({ "email": email, "password": password })),
    )
    .await
}

async fn seed_project(db: &PgPool, slug: &str, roles: &[&str]) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: slug.into(),
            name: slug.to_uppercase(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let defs: Vec<_> = roles
        .iter()
        .map(|r| floor::api::RoleDef {
            role: (*r).into(),
            description: String::new(),
        })
        .collect();
    floor_identity::roles::set(db, slug, defs).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn operator_bootstrap_and_sign_in(db: PgPool) {
    let app = app(db);

    // Nothing without a token.
    let (status, _) = call(&app, Method::GET, "/users", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The admin token creates the first operator.
    let (status, body) = call(
        &app,
        Method::POST,
        "/users",
        Some(ADMIN),
        Some(json!({
            "email": " Ayesha@InLights.ai ",
            "name": "Ayesha Khan",
            "org": "inlights",
            "operator": true,
            "password": "correct horse battery"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let user: User = serde_json::from_value(body).unwrap();
    assert_eq!(user.email, "ayesha@inlights.ai");
    assert_eq!(user.org.unwrap().slug, "inlights");
    assert!(user.has_password);

    let (status, _) = login(&app, "ayesha@inlights.ai", "wrong password!!").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, "nobody@inlights.ai", "correct horse battery").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = login(&app, "AYESHA@inlights.ai", "correct horse battery").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session: LoginResponse = serde_json::from_value(body).unwrap();
    assert!(session.token.starts_with("fls_"));

    let (status, body) = call(&app, Method::GET, "/auth/me", Some(&session.token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "user");
    assert_eq!(body["user"]["email"], "ayesha@inlights.ai");
    assert!(body["user"]["last_sign_in_at"].is_string());

    // The session works on core routes too, and logout ends it.
    let (status, _) = call(&app, Method::GET, "/projects", Some(&session.token), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/logout",
        Some(&session.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, "/projects", Some(&session.token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = call(&app, Method::GET, "/auth/me", Some(ADMIN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "admin_token");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn product_users_cannot_use_the_console(db: PgPool) {
    let app = app(db.clone());
    seed_project(&db, "stc", &["operator", "warden"]).await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/users",
        Some(ADMIN),
        Some(json!({
            "email": "bilal@cta.example.pk",
            "name": "Bilal Ahmed",
            "password": "a long enough password",
            "roles": [{ "project": "stc", "role": "operator" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["roles"],
        json!([{ "project": "stc", "role": "operator" }])
    );

    let (status, body) = login(&app, "bilal@cta.example.pk", "a long enough password").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn invite_link_sets_password_and_activates(db: PgPool) {
    let app = app(db.clone());
    seed_project(&db, "sl", &["admin", "viewer"]).await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/orgs",
        Some(ADMIN),
        Some(json!({ "slug": "lahore-lighting", "name": "Lahore Lighting Co." })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/invites",
        Some(ADMIN),
        Some(json!({
            "email": "nadia@lahorelighting.example.pk",
            "name": "Nadia Hussain",
            "org": "lahore-lighting",
            "operator": true,
            "roles": [{ "project": "sl", "role": "viewer" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let invited: Invited = serde_json::from_value(body).unwrap();
    assert_eq!(invited.user.status, floor::api::UserStatus::Invited);
    assert!(invited.user.invite_expires_at.is_some());
    let token = invited
        .link
        .path
        .strip_prefix("/welcome#")
        .unwrap()
        .to_owned();

    // Invited users can't sign in yet.
    let (status, _) = login(&app, "nadia@lahorelighting.example.pk", "whatever password").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/links/info",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "invite");
    assert_eq!(body["org"], "Lahore Lighting Co.");

    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/links/redeem",
        None,
        Some(json!({ "token": token, "password": "short" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/links/redeem",
        None,
        Some(json!({ "token": token, "password": "nadia's new password" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "active");

    // One-time: the link is spent.
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/links/info",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = login(
        &app,
        "nadia@lahorelighting.example.pk",
        "nadia's new password",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The org now counts her and the project she has a role in.
    let (_, body) = call(
        &app,
        Method::GET,
        "/orgs/lahore-lighting",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["users"], 1);
    assert_eq!(body["projects"], json!(["sl"]));

    // An org with users can't be deleted.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/orgs/lahore-lighting",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn roles_must_be_defined_by_the_project(db: PgPool) {
    let app = app(db.clone());
    seed_project(&db, "sac", &["admin", "guard"]).await;
    let (_, body) = call(
        &app,
        Method::POST,
        "/users",
        Some(ADMIN),
        Some(json!({ "email": "usman@gv.example.pk", "name": "Usman Tariq" })),
    )
    .await;
    let id = body["id"].as_str().unwrap().to_owned();

    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("/users/{id}/roles"),
        Some(ADMIN),
        Some(json!({ "roles": [{ "project": "sac", "role": "warden" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("/users/{id}/roles"),
        Some(ADMIN),
        Some(json!({ "roles": [{ "project": "sac", "role": "guard" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["roles"][0]["role"], "guard");

    // Dropping "guard" from the project's role set removes it from the user too.
    let (status, _) = call(
        &app,
        Method::PUT,
        "/projects/sac/roles",
        Some(ADMIN),
        Some(json!({ "roles": [{ "role": "admin", "description": "Manages gates" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(
        &app,
        Method::GET,
        &format!("/users/{id}"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["roles"], json!([]));

    let (_, body) = call(
        &app,
        Method::GET,
        &format!("/users/{id}/events"),
        Some(ADMIN),
        None,
    )
    .await;
    let kinds: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["roles_changed", "created"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn disabling_signs_out_and_operators_cannot_lock_themselves_out(db: PgPool) {
    let app = app(db.clone());
    for (email, name) in [
        ("a@inlights.ai", "A Operator"),
        ("b@inlights.ai", "B Operator"),
    ] {
        call(
            &app,
            Method::POST,
            "/users",
            Some(ADMIN),
            Some(json!({ "email": email, "name": name, "operator": true, "password": "password for tests" })),
        )
        .await;
    }
    let (_, a) = login(&app, "a@inlights.ai", "password for tests").await;
    let (_, b) = login(&app, "b@inlights.ai", "password for tests").await;
    let a_token = a["token"].as_str().unwrap();
    let a_id = a["user"]["id"].as_str().unwrap();
    let b_token = b["token"].as_str().unwrap();
    let b_id = b["user"]["id"].as_str().unwrap();

    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/users/{a_id}"),
        Some(a_token),
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A disables B: B's session stops working and B can't sign in.
    let (status, body) = call(
        &app,
        Method::PATCH,
        &format!("/users/{b_id}"),
        Some(a_token),
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = call(&app, Method::GET, "/users", Some(b_token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, "b@inlights.ai", "password for tests").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A reset link for a disabled user is refused; re-enable, then it works.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/users/{b_id}/link"),
        Some(a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    call(
        &app,
        Method::PATCH,
        &format!("/users/{b_id}"),
        Some(a_token),
        Some(json!({ "status": "active" })),
    )
    .await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/users/{b_id}/link"),
        Some(a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "reset");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn repeated_wrong_passwords_are_throttled(db: PgPool) {
    let app = app(db);
    for _ in 0..10 {
        let (status, _) = login(&app, "target@inlights.ai", "not the password").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body) = login(&app, "target@inlights.ai", "not the password").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
}
