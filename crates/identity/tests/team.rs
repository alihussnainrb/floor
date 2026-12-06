//! A customer's team against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs):
//! owners invite, change roles and take people out; developers only look.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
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

/// Uses an onboarding link (as `/onboard` does) and returns the session token.
async fn redeem(app: &Router, link: &str) -> String {
    let token = link.split_once("#token=").unwrap().1;
    let (status, body) = call(
        app,
        Method::POST,
        "/auth/onboard/redeem",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

/// Someone approved through early access, with a team of their own.
async fn founder(app: &Router, email: &str, team: &str) -> String {
    let (status, _) = call(
        app,
        Method::POST,
        "/early-access",
        None,
        Some(json!({
            "name": "Maya Chen", "email": email, "company": team,
            "devices": "500_2000", "building": "Smart water meters.", "heard": "GitHub"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (_, body) = call(
        app,
        Method::GET,
        "/early-access/requests",
        Some(ADMIN),
        None,
    )
    .await;
    let id = body["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["email"] == email)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, body) = call(
        app,
        Method::POST,
        &format!("/early-access/requests/{id}/approve"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = redeem(app, body["link"].as_str().unwrap()).await;
    let slug = team.to_ascii_lowercase().replace(' ', "-");
    let (status, body) = call(
        app,
        Method::POST,
        "/team",
        Some(&session),
        Some(json!({ "name": team, "slug": slug })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    session
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn owners_invite_and_manage_their_team(db: PgPool) {
    let app = app(db.clone());
    let maya = founder(&app, "maya@kestrel.io", "Kestrel Water").await;

    // Before anyone's invited: just her, an owner.
    let (status, body) = call(&app, Method::GET, "/team", Some(&maya), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["slug"], "kestrel-water");
    assert_eq!(body["role"], "owner");
    assert_eq!(body["members"].as_array().unwrap().len(), 1);
    let maya_id = body["you"].as_str().unwrap().to_owned();

    // Super admins don't use this; they have Accounts › Teams.
    let (status, _) = call(&app, Method::GET, "/team", Some(ADMIN), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // She invites Sam. This Floor can't email, so she gets the link to send herself.
    let (status, body) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&maya),
        Some(json!({ "email": " Sam@Kestrel.io ", "name": "Sam Ortiz" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["emailed"], false);
    assert_eq!(body["member"]["email"], "sam@kestrel.io");
    assert_eq!(body["member"]["role"], "developer");
    assert_eq!(body["member"]["status"], "invited");
    let sam_id = body["member"]["id"].as_str().unwrap().to_owned();
    let first = body["link"].as_str().unwrap().to_owned();

    // Twice is a conflict; so is a bad role or address.
    for (invite, want) in [
        (json!({"email": "sam@kestrel.io"}), StatusCode::CONFLICT),
        (
            json!({"email": "x@kestrel.io", "role": "boss"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({"email": "nope"}), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let (status, _) = call(
            &app,
            Method::POST,
            "/team/members",
            Some(&maya),
            Some(invite),
        )
        .await;
        assert_eq!(status, want);
    }

    // A lost link: a new one, and the old one stops working.
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/team/members/{sam_id}/resend"),
        Some(&maya),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let link = body["link"].as_str().unwrap().to_owned();
    assert_ne!(link, first);
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/onboard/info",
        None,
        Some(json!({ "token": first.split_once("#token=").unwrap().1 })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Sam uses it: he's in Kestrel's team, a developer, and sees its projects.
    let sam = redeem(&app, &link).await;
    let (status, body) = call(&app, Method::GET, "/auth/me", Some(&sam), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({"slug": "meters", "name": "Meters"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&sam), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(&app, Method::GET, "/team", Some(&sam), None).await;
    assert_eq!(body["role"], "developer");
    let sam_row = body["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == sam_id.as_str())
        .unwrap()
        .clone();
    assert_eq!(sam_row["status"], "active");

    // Developers look but don't change who's in the team.
    let (status, _) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&sam),
        Some(json!({"email": "lee@kestrel.io"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/team/members/{maya_id}"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A team keeps an owner: Maya can't step down or leave until someone else is one.
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/team/members/{maya_id}"),
        Some(&maya),
        Some(json!({"role": "developer"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/team/members/{maya_id}"),
        Some(&maya),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = call(
        &app,
        Method::PATCH,
        &format!("/team/members/{sam_id}"),
        Some(&maya),
        Some(json!({"role": "owner"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["role"], "owner");
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/team/members/{sam_id}"),
        Some(&maya),
        Some(json!({"role": "developer"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Someone in another team can't be invited into this one.
    let other = founder(&app, "ravi@plover.io", "Plover Grid").await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&maya),
        Some(json!({"email": "ravi@plover.io"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, body) = call(&app, Method::GET, "/team", Some(&other), None).await;
    assert_eq!(body["members"].as_array().unwrap().len(), 1);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/team/members/{sam_id}"),
        Some(&other),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Taking Sam out ends his sessions at once.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/team/members/{sam_id}"),
        Some(&maya),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&sam), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, body) = call(&app, Method::GET, "/team", Some(&maya), None).await;
    assert_eq!(body["members"].as_array().unwrap().len(), 1);

    // And inviting him again brings the same account back.
    let (status, body) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&maya),
        Some(json!({"email": "sam@kestrel.io"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["member"]["id"], sam_id.as_str());
    assert_eq!(body["member"]["status"], "invited");
}
