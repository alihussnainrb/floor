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

/// Early access makes an account a customer; here the flag is set directly.
async fn customer(db: &PgPool, email: &str) {
    sqlx::query("UPDATE identity.users SET customer = true, team_role = 'owner' WHERE email = $1")
        .bind(email)
        .execute(db)
        .await
        .unwrap();
}

/// A super user signed in to the admin panel, second factor done (crates/identity/tests/superusers.rs
/// walks the real sign-in).
async fn superuser(db: &PgPool, email: &str) -> String {
    let id = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO identity.superusers (id, email, name, status) VALUES ($1, $2, 'Super user', 'active')")
        .bind(id)
        .bind(email)
        .execute(db)
        .await
        .unwrap();
    let token = format!("fsu_test{}", id.simple());
    sqlx::query(
        "INSERT INTO identity.superuser_sessions (id, superuser_id, token_hash, mfa_at, expires_at)
         VALUES ($1, $2, $3, now(), now() + interval '1 hour')",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(id)
    .bind(floor_identity::tokens::hash(&token))
    .execute(db)
    .await
    .unwrap();
    token
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_sign_in_and_the_operator_flag_is_refused(db: PgPool) {
    let app = app(db.clone());

    // Nothing without a token.
    let (status, _) = call(&app, Method::GET, "/admin/users", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Super users are accounts of their own: the old operator flag is refused.
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        Some(json!({ "email": "ayesha@example.com", "name": "Ayesha Khan", "operator": true })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // The admin token creates an account in a team; early access makes it a customer.
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        Some(json!({
            "email": " Ayesha@Example.com ",
            "name": "Ayesha Khan",
            "org": "floor",
            "password": "correct horse battery"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    customer(&db, "ayesha@example.com").await;
    let user: User = serde_json::from_value(body).unwrap();
    assert_eq!(user.email, "ayesha@example.com");
    assert_eq!(user.org.unwrap().slug, "floor");
    assert!(user.has_password);

    let (status, _) = login(&app, "ayesha@example.com", "wrong password!!").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, "nobody@example.com", "correct horse battery").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = login(&app, "AYESHA@example.com", "correct horse battery").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session: LoginResponse = serde_json::from_value(body).unwrap();
    assert!(session.token.starts_with("fls_"));

    let (status, body) = call(&app, Method::GET, "/auth/me", Some(&session.token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "user");
    assert_eq!(body["user"]["email"], "ayesha@example.com");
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
        "/admin/users",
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
        "/admin/orgs",
        Some(ADMIN),
        Some(json!({ "slug": "lahore-lighting", "name": "Lahore Lighting Co." })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/invites",
        Some(ADMIN),
        Some(json!({
            "email": "nadia@lahorelighting.example.pk",
            "name": "Nadia Hussain",
            "org": "lahore-lighting",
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

    customer(&db, "nadia@lahorelighting.example.pk").await;
    let (status, _) = login(
        &app,
        "nadia@lahorelighting.example.pk",
        "nadia's new password",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The org now counts her. It owns no projects: `sl` is Floor's own.
    let (_, body) = call(
        &app,
        Method::GET,
        "/admin/orgs/lahore-lighting",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["users"], 1);
    assert_eq!(body["projects"], json!([]));

    // An org with users can't be deleted.
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/admin/orgs/lahore-lighting",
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
        "/admin/users",
        Some(ADMIN),
        Some(json!({ "email": "usman@gv.example.pk", "name": "Usman Tariq" })),
    )
    .await;
    let id = body["id"].as_str().unwrap().to_owned();

    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("/admin/users/{id}/roles"),
        Some(ADMIN),
        Some(json!({ "roles": [{ "project": "sac", "role": "warden" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("/admin/users/{id}/roles"),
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
        &format!("/admin/users/{id}"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["roles"], json!([]));

    let (_, body) = call(
        &app,
        Method::GET,
        &format!("/admin/users/{id}/events"),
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
async fn disabling_a_customer_signs_them_out(db: PgPool) {
    let app = app(db.clone());
    let a_token = superuser(&db, "a@floor.example.com").await;
    let a_token = a_token.as_str();
    let (status, b) = call(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        Some(json!({ "email": "b@example.com", "name": "B Customer", "password": "password for tests" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
    customer(&db, "b@example.com").await;
    let (_, b) = login(&app, "b@example.com", "password for tests").await;
    let b_token = b["token"].as_str().unwrap();
    let b_id = b["user"]["id"].as_str().unwrap();

    // A disables B: B's session stops working and B can't sign in.
    let (status, body) = call(
        &app,
        Method::PATCH,
        &format!("/admin/users/{b_id}"),
        Some(a_token),
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = call(&app, Method::GET, "/projects", Some(b_token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, "b@example.com", "password for tests").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A reset link for a disabled user is refused; re-enable, then it works.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/admin/users/{b_id}/link"),
        Some(a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    call(
        &app,
        Method::PATCH,
        &format!("/admin/users/{b_id}"),
        Some(a_token),
        Some(json!({ "status": "active" })),
    )
    .await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/users/{b_id}/link"),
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
        let (status, _) = login(&app, "target@example.com", "not the password").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body) = login(&app, "target@example.com", "not the password").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
}

/// `team_role` makes an account a console one, in its team, and takes that away again.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_role_lets_an_account_use_the_console(db: PgPool) {
    let app = app(db.clone());
    let password = "a long password for tests";
    let user = |email: &str, extra: Value| {
        let mut body = json!({ "email": email, "name": "Omar", "password": password });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    for wrong in [
        json!({ "team_role": "owner" }),
        json!({ "team_role": "boss", "org": "floor" }),
    ] {
        let (status, body) = call(
            &app,
            Method::POST,
            "/admin/users",
            Some(ADMIN),
            Some(user("omar@floor.example.com", wrong)),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let (status, omar) = call(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        Some(user(
            "omar@floor.example.com",
            json!({ "team_role": "owner", "org": "floor" }),
        )),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{omar}");
    assert_eq!(
        (omar["customer"].as_bool(), omar["team_role"].as_str()),
        (Some(true), Some("owner"))
    );
    let path = format!("/admin/users/{}", omar["id"].as_str().unwrap());
    let (status, body) = login(&app, "omar@floor.example.com", password).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = body["token"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::GET, "/team", Some(&session), None).await;
    assert_eq!(status, StatusCode::OK);

    // Something else about them changes: the console stays.
    let (status, body) = call(
        &app,
        Method::PATCH,
        &path,
        Some(ADMIN),
        Some(json!({ "name": "Omar K" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["team_role"], "owner");

    // `null` takes it away, and signs them out.
    let (status, body) = call(
        &app,
        Method::PATCH,
        &path,
        Some(ADMIN),
        Some(json!({ "team_role": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["customer"].as_bool(), &body["team_role"]),
        (Some(false), &Value::Null)
    );
    let (status, _) = call(&app, Method::GET, "/team", Some(&session), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Invites carry it too; the old operator flag is refused there as well.
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/invites",
        Some(ADMIN),
        Some(json!({ "email": "sam@floor.example.com", "name": "Sam", "operator": true })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = call(
        &app,
        Method::POST,
        "/admin/invites",
        Some(ADMIN),
        Some(json!({
            "email": "sam@floor.example.com", "name": "Sam", "org": "floor", "team_role": "developer"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["user"]["team_role"], "developer");
}

/// Floor's own team reads the repositories Floor's GitHub App sees and Floor's email relay;
/// another team doesn't.
#[sqlx::test(migrator = "MIGRATOR")]
async fn floors_own_team_reaches_its_github_and_email(db: PgPool) {
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        "http://floor.test",
    );
    let ok = || axum::routing::get(async || "ok");
    let app = app(db.clone()).merge(
        Router::new()
            .route("/github/repositories", ok())
            .route("/email/domains", ok())
            .route("/emails", ok())
            .route("/admin/domains/routes", ok())
            .layer(axum::middleware::from_fn_with_state(
                identity,
                require_operator,
            )),
    );
    sqlx::query(
        "INSERT INTO identity.orgs (id, slug, name) VALUES (gen_random_uuid(), 'kestrel', 'Kestrel')",
    )
    .execute(&db)
    .await
    .unwrap();
    let password = "a long password for tests";
    for (org, floors) in [("floor", true), ("kestrel", false)] {
        let email = format!("dev@{org}.example.com");
        let (status, body) = call(
            &app,
            Method::POST,
            "/admin/users",
            Some(ADMIN),
            Some(json!({
                "email": email, "name": "Dev", "password": password, "org": org, "team_role": "developer"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let (_, body) = login(&app, &email, password).await;
        let session = body["token"].as_str().unwrap().to_owned();
        for (path, open) in [
            ("/github/repositories", floors),
            ("/email/domains", floors),
            ("/emails", false),
            ("/admin/domains/routes", false),
        ] {
            let (status, _) = call(&app, Method::GET, path, Some(&session), None).await;
            let want = if open {
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(status, want, "{org} {path}");
        }
    }
}
