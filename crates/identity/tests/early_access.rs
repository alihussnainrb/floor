//! Early access against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs): asking,
//! approving, onboarding, a customer's team, and what customers can and can't reach.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

fn app(db: PgPool) -> Router {
    app_with(db, true)
}

fn app_with(db: PgPool, hosted: bool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    )
    .hosted(hosted);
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

fn ask(email: &str) -> Value {
    json!({
        "name": "Maya Chen",
        "email": email,
        "company": "Kestrel Water",
        "devices": "500_2000",
        "building": "Smart water meters for apartment blocks.",
        "heard": "GitHub"
    })
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ask_approve_onboard_and_stay_in_your_team(db: PgPool) {
    let app = app(db.clone());
    // Floor's own project, which a customer must never see.
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sac".into(),
            name: "SAC".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();

    // Anyone can ask; asking again updates the waiting request.
    let (status, body) = call(&app, Method::GET, "/early-access/status", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "early_access");
    let (status, _) = call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask(" Maya@Kestrel.io ")),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut again = ask("maya@kestrel.io");
    again["building"] = json!("Water meters, with remote shut-off.");
    let (status, _) = call(&app, Method::POST, "/early-access", None, Some(again)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // A bot fills the hidden field: same answer, nothing kept.
    let mut bot = ask("bot@spam.example");
    bot["website"] = json!("http://spam.example");
    let (status, _) = call(&app, Method::POST, "/early-access", None, Some(bot)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(json!({"name": "x", "email": "nope", "building": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Super admins see one waiting request.
    let (status, body) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["waiting"], 1);
    let req = &body["requests"][0];
    assert_eq!(req["email"], "maya@kestrel.io");
    assert_eq!(req["building"], "Water meters, with remote shut-off.");
    let id = req["id"].as_str().unwrap().to_owned();

    // Approving makes the account; this Floor can't email, so super admins get the link.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/early-access/requests/{id}/approve"),
        Some(ADMIN),
        Some(json!({ "note": "Welcome!" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["emailed"], false);
    assert_eq!(body["request"]["status"], "approved");
    let first = body["link"].as_str().unwrap();
    let first = first.split_once("#token=").unwrap().1.to_owned();
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/admin/early-access/requests/{id}/approve"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // A lost link: a super admin sends a new one, and the old one stops working.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/early-access/requests/{id}/resend"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["link"].as_str().unwrap();
    let token = token.split_once("#token=").unwrap().1.to_owned();
    assert_ne!(token, first);
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/onboard/info",
        None,
        Some(json!({ "token": first })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The link opens a session, once.
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/onboard/info",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["company"], "Kestrel Water");
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/onboard/redeem",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let maya = body["token"].as_str().unwrap().to_owned();
    assert_eq!(body["user"]["customer"], true);
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/onboard/redeem",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/admin/early-access/requests/{id}/resend"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Before the team: her account, no projects, and nothing of Floor's.
    let (status, body) = call(&app, Method::GET, "/auth/me", Some(&maya), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&app, Method::GET, "/projects", Some(&maya), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({"slug": "meters", "name": "Meters"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for path in [
        "/admin/users",
        "/admin/orgs",
        "/admin/early-access/requests",
    ] {
        let (status, _) = call(&app, Method::GET, path, Some(&maya), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let (status, _) = call(&app, Method::GET, "/projects/sac", Some(&maya), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // She names her team and makes a project in it.
    let (status, body) = call(
        &app,
        Method::POST,
        "/team",
        Some(&maya),
        Some(json!({"name": "Kestrel Water", "slug": "kestrel-water"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _) = call(
        &app,
        Method::POST,
        "/team",
        Some(&maya),
        Some(json!({"name": "Again", "slug": "again"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({"slug": "meters", "name": "Meters", "hostnames": ["sac.example.com"]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({"slug": "meters", "name": "Meters"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["org"], "kestrel-water");
    let (_, body) = call(&app, Method::GET, "/projects", Some(&maya), None).await;
    let slugs: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["meters"]);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&maya), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::DELETE, "/projects/sac", Some(&maya), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Super admins see her team, its project and who approved it; Floor's own projects are Floor's.
    let (_, body) = call(
        &app,
        Method::GET,
        "/admin/orgs/kestrel-water",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["projects"], json!(["meters"]));
    assert_eq!(body["approved_by"], "admin token");
    assert_eq!(body["created_by"], "maya@kestrel.io");
    let (_, body) = call(&app, Method::GET, "/projects/sac", Some(ADMIN), None).await;
    assert_eq!(body["org"], "floor");

    // A suspended team's people are out until it's active again.
    let (status, _) = call(
        &app,
        Method::PATCH,
        "/admin/orgs/kestrel-water",
        Some(ADMIN),
        Some(json!({"status": "suspended"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&maya), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        Method::PATCH,
        "/admin/orgs/floor",
        Some(ADMIN),
        Some(json!({"status": "suspended"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn closed_and_open_sign_ups(db: PgPool) {
    let app = app(db);
    let (status, _) = call(
        &app,
        Method::PUT,
        "/admin/early-access/mode",
        Some(ADMIN),
        Some(json!({"mode": "closed"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask("a@example.com")),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Open: a request is approved as it arrives.
    call(
        &app,
        Method::PUT,
        "/admin/early-access/mode",
        Some(ADMIN),
        Some(json!({"mode": "open"})),
    )
    .await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask("b@example.com")),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (_, body) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests?status=approved",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["approved"], 1);
    assert_eq!(body["requests"][0]["decided_by"], "open sign-ups");

    // Declining.
    call(
        &app,
        Method::PUT,
        "/admin/early-access/mode",
        Some(ADMIN),
        Some(json!({"mode": "early_access"})),
    )
    .await;
    call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask("c@example.com")),
    )
    .await;
    let (_, body) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests?status=waiting",
        Some(ADMIN),
        None,
    )
    .await;
    let id = body["requests"][0]["id"].as_str().unwrap().to_owned();
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/early-access/requests/{id}/decline"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "declined");
    // Asking again after a decline changes nothing.
    call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask("c@example.com")),
    )
    .await;
    let (_, body) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(body["waiting"], 0);
    assert_eq!(body["declined"], 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_self_hosted_floor_takes_no_requests(db: PgPool) {
    let app = app_with(db, false);
    // No routes at all, so an empty 404 (a handler's 404 carries an error body).
    let (status, body) = call(
        &app,
        Method::POST,
        "/early-access",
        None,
        Some(ask("maya@kestrel.example")),
    )
    .await;
    assert_eq!((status, body), (StatusCode::NOT_FOUND, Value::Null));
    let (status, body) = call(&app, Method::GET, "/early-access/status", None, None).await;
    assert_eq!((status, body), (StatusCode::NOT_FOUND, Value::Null));
    let (status, body) = call(
        &app,
        Method::GET,
        "/admin/early-access/requests",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!((status, body), (StatusCode::NOT_FOUND, Value::Null));
    // Onboarding links stay: team invites use them too.
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/onboard/info",
        None,
        Some(json!({ "token": "nope" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.get("error").is_some(), "{body}");
}
