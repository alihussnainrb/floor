//! Customers against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs): owners
//! invite, change roles and take people out; developers only look; and customers sign the CLI
//! in and make access tokens that reach no further than they do.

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
        "/admin/early-access/requests",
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
        &format!("/admin/early-access/requests/{id}/approve"),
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

/// `floor login`: start, approve in the console, pick up the token.
async fn cli_login(app: &Router, session: &str, host: &str) -> String {
    let (status, started) = call(
        app,
        Method::POST,
        "/auth/cli/start",
        None,
        Some(json!({ "host": host })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let device = started["device_code"].as_str().unwrap().to_owned();
    let code = started["user_code"].as_str().unwrap().to_owned();
    let (status, _) = call(
        app,
        Method::POST,
        "/auth/cli/approve",
        Some(session),
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        app,
        Method::POST,
        "/auth/cli/poll",
        None,
        Some(json!({ "device_code": device })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_sign_the_cli_in_and_make_tokens(db: PgPool) {
    let app = app(db.clone());
    // Floor's own project, which no customer token may reach.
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
    let maya = founder(&app, "maya@kestrel.io", "Kestrel Water").await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({"slug": "meters", "name": "Meters"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // `floor login` starts a sign-in; until someone approves it, the CLI waits.
    let (status, started) = call(
        &app,
        Method::POST,
        "/auth/cli/start",
        None,
        Some(json!({ "host": "maya-laptop" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert!(
        started["verification_uri"]
            .as_str()
            .unwrap()
            .ends_with("/cli")
    );
    assert!(
        started["verification_uri_complete"]
            .as_str()
            .unwrap()
            .ends_with(&format!(
                "/cli?code={}",
                started["user_code"].as_str().unwrap()
            ))
    );
    let device = started["device_code"].as_str().unwrap().to_owned();
    let code = started["user_code"].as_str().unwrap().to_owned();
    let poll = json!({ "device_code": device });
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/cli/poll",
        None,
        Some(poll.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "waiting");

    // Maya types the code (however she types it) and sees which machine asked.
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/cli/info",
        Some(&maya),
        Some(json!({ "code": "BBBB-BBBB" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/cli/info",
        Some(&maya),
        Some(json!({ "code": code.to_lowercase().replace('-', " ") })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["host"], "maya-laptop");
    // The admin token belongs to no one, so it can't sign a CLI in.
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/cli/approve",
        Some(ADMIN),
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        Method::POST,
        "/auth/cli/approve",
        Some(&maya),
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        Method::POST,
        "/auth/cli/poll",
        None,
        Some(poll.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "approved");
    assert_eq!(body["email"], "maya@kestrel.io");
    let cli = body["token"].as_str().unwrap().to_owned();
    assert!(cli.starts_with("flp_"));
    let (status, _) = call(&app, Method::POST, "/auth/cli/poll", None, Some(poll)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The CLI's token reaches what Maya does: her team's projects, nothing of Floor's.
    let (status, body) = call(&app, Method::GET, "/projects", Some(&cli), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 1);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&cli), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/projects/sac", Some(&cli), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in [
        "/admin/users",
        "/admin/orgs",
        "/admin/early-access/requests",
    ] {
        let (status, _) = call(&app, Method::GET, path, Some(&cli), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let (status, body) = call(&app, Method::GET, "/team", Some(&cli), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A token can't make tokens, or sign another CLI in.
    let (status, _) = call(
        &app,
        Method::POST,
        "/access-tokens",
        Some(&cli),
        Some(json!({"name": "more"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // From the console she makes a read-only token; only her team's projects can be named.
    let (status, _) = call(
        &app,
        Method::POST,
        "/access-tokens",
        Some(&maya),
        Some(json!({"name": "ci", "projects": ["sac"]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, body) = call(
        &app,
        Method::POST,
        "/access-tokens",
        Some(&maya),
        Some(json!({"name": "ci", "scope": "read", "projects": ["meters"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let ci = body["secret"].as_str().unwrap().to_owned();
    let ci_id = body["token"]["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&ci), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::DELETE, "/projects/meters", Some(&ci), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, body) = call(&app, Method::GET, "/access-tokens", Some(&maya), None).await;
    assert_eq!(body.as_array().unwrap().len(), 2);

    // Someone in another team sees none of hers, and can't revoke them.
    let ravi = founder(&app, "ravi@plover.io", "Plover Grid").await;
    let (_, body) = call(&app, Method::GET, "/access-tokens", Some(&ravi), None).await;
    assert_eq!(body, json!([]));
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/access-tokens/{ci_id}"),
        Some(&ravi),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/access-tokens/{ci_id}"),
        Some(&maya),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&ci), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Taking someone out of the team stops their tokens too.
    let (_, body) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&maya),
        Some(json!({"email": "sam@kestrel.io"})),
    )
    .await;
    let sam_id = body["member"]["id"].as_str().unwrap().to_owned();
    let sam = redeem(&app, body["link"].as_str().unwrap()).await;
    let sam_cli = cli_login(&app, &sam, "sam-desktop").await;
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&sam_cli), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/team/members/{sam_id}"),
        Some(&maya),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&sam_cli), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A suspended team's tokens stop as well.
    let (status, _) = call(
        &app,
        Method::PATCH,
        "/admin/orgs/kestrel-water",
        Some(ADMIN),
        Some(json!({"status": "suspended"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/projects/meters", Some(&cli), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// News about a project goes to the person who did the thing, or to the owners when that was a
/// machine or someone who left.
#[sqlx::test(migrator = "MIGRATOR")]
async fn news_goes_to_the_person_or_the_owners(db: PgPool) {
    let app = app(db.clone());
    let maya = founder(&app, "maya@lights.example.com", "lights").await;
    founder(&app, "kim@water.example.com", "water").await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(&maya),
        Some(json!({ "slug": "sl", "name": "Street Lights" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role, status)
         SELECT $1, 'sam@lights.example.com', 'Sam', id, true, 'developer', 'active'
           FROM identity.orgs WHERE slug = 'lights'",
    )
    .bind(uuid::Uuid::now_v7())
    .execute(&db)
    .await
    .unwrap();

    let tell = async |actor: &str| {
        floor_identity::orgs::emails_to_tell(&db, "sl", actor)
            .await
            .unwrap()
    };
    let owner = ["maya@lights.example.com"];
    assert_eq!(
        tell("sam@lights.example.com (token 01a29b6d)").await,
        ["sam@lights.example.com"]
    );
    assert_eq!(tell("github acme/lights").await, owner);
    assert_eq!(tell("admin token").await, owner);
    assert_eq!(
        tell("kim@water.example.com").await,
        owner,
        "another team's person isn't told"
    );
    sqlx::query("UPDATE identity.users SET status = 'disabled' WHERE email LIKE 'sam@%'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(tell("sam@lights.example.com").await, owner);
}

/// An access token, whatever it may change, doesn't change who's in the team: it could make
/// itself a way in that outlives it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn access_tokens_do_not_manage_the_team(db: PgPool) {
    let app = app(db.clone());
    let maya = founder(&app, "maya@kestrel.io", "Kestrel Water").await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/access-tokens",
        Some(&maya),
        Some(json!({ "name": "laptop", "scope": "write" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = body["secret"].as_str().unwrap().to_owned();

    let (status, team) = call(&app, Method::GET, "/team", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "it may look: {team}");
    let me = team["you"].as_str().unwrap().to_owned();
    for (method, path, body) in [
        (
            Method::POST,
            "/team/members".to_owned(),
            Some(json!({ "name": "Eve", "email": "eve@example.com", "role": "owner" })),
        ),
        (
            Method::PATCH,
            format!("/team/members/{me}"),
            Some(json!({ "role": "developer" })),
        ),
        (Method::DELETE, format!("/team/members/{me}"), None),
        (Method::POST, format!("/team/members/{me}/resend"), None),
    ] {
        let (status, r) = call(&app, method.clone(), &path, Some(&token), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {r}");
        assert!(r.to_string().contains("access tokens"), "{r}");
    }
    let (_, after) = call(&app, Method::GET, "/team", Some(&maya), None).await;
    assert_eq!(after["members"], team["members"]);
}

/// Two owners stepping each other down at the same moment must not leave the team with none.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_keeps_an_owner_when_two_act_at_once(db: PgPool) {
    let app = app(db.clone());
    let maya = founder(&app, "maya@northwind.example", "Northwind").await;
    let (status, invited) = call(
        &app,
        Method::POST,
        "/team/members",
        Some(&maya),
        Some(json!({ "name": "Sam", "email": "sam@northwind.example", "role": "owner" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{invited}");
    let sam = redeem(&app, invited["link"].as_str().unwrap()).await;
    let id = |email: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM identity.users WHERE email = $1")
                .bind(email)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let maya_id = id("maya@northwind.example").await;
    let sam_id = id("sam@northwind.example").await;
    for round in 0..10 {
        let to_sam = format!("/team/members/{sam_id}");
        let to_maya = format!("/team/members/{maya_id}");
        let down = || Some(json!({ "role": "developer" }));
        let (a, b) = tokio::join!(
            call(&app, Method::PATCH, &to_sam, Some(&maya), down()),
            call(&app, Method::PATCH, &to_maya, Some(&sam), down()),
        );
        let owners: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM identity.users WHERE team_role = 'owner' AND id = ANY($1)",
        )
        .bind([maya_id, sam_id])
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(owners, 1, "round {round}: {a:?} {b:?}");
        sqlx::query("UPDATE identity.users SET team_role = 'owner' WHERE id = ANY($1)")
            .bind([maya_id, sam_id])
            .execute(&db)
            .await
            .unwrap();
    }
}
