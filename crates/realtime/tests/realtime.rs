//! Presence and the realtime hub against a real Postgres (`DATABASE_URL`). The MQTT side is
//! exercised live with `floor devices simulate --stay` (see docs/realtime.md).

use std::collections::HashSet;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_devices::presence;
use floor_identity::{AdminToken, IdentityState, keys};
use floor_realtime::RealtimeState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

fn identity(db: &PgPool) -> IdentityState {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets, ISSUER)
}

async fn project(db: &PgPool, slug: &str) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: slug.into(),
            name: slug.into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
}

/// An approved device with a throwaway key.
async fn device(db: &PgPool, slug: &str, hw: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, status, public_key, claimed_at)
         SELECT $1, id, $3, 'active', $4, now() - interval '1 hour'
         FROM core.projects WHERE slug = $2",
    )
    .bind(id)
    .bind(slug)
    .bind(hw)
    .bind(vec![4u8; 65])
    .execute(db)
    .await
    .unwrap();
    id
}

fn t(secs: i64) -> OffsetDateTime {
    OffsetDateTime::now_utc() - time::Duration::seconds(600 - secs)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn presence_follows_broker_events(db: PgPool) {
    project(&db, "sl").await;
    let id = device(&db, "sl", "SL-GW-1").await;

    let c = presence::connected(&db, "sl:SL-GW-1", t(0), Some("10.0.0.7"))
        .await
        .unwrap();
    assert!(c.is_some_and(|c| c.online && c.device_id == id));
    // A second connect (session takeover) isn't a new change.
    assert!(
        presence::connected(&db, "sl:SL-GW-1", t(10), None)
            .await
            .unwrap()
            .is_none()
    );
    // The replaced session's disconnect is ignored.
    assert!(
        presence::disconnected(&db, "sl:SL-GW-1", t(11), Some("takenover"))
            .await
            .unwrap()
            .is_none()
    );
    // So is a disconnect older than the current connection.
    assert!(
        presence::disconnected(&db, "sl:SL-GW-1", t(5), Some("normal"))
            .await
            .unwrap()
            .is_none()
    );
    let off = presence::disconnected(&db, "sl:SL-GW-1", t(60), Some("keepalive_timeout"))
        .await
        .unwrap();
    assert!(off.is_some_and(|c| !c.online));
    // Unknown devices and non-device clients are ignored.
    assert!(
        presence::connected(&db, "sl:NOPE", t(70), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        presence::connected(&db, "floor", t(70), None)
            .await
            .unwrap()
            .is_none()
    );

    presence::touch(&db, &[("sl".into(), "SL-GW-1".into(), t(65))])
        .await
        .unwrap();
    presence::set_health(&db, "sl", "SL-GW-1", &json!({ "rssi_dbm": -70 }), t(66))
        .await
        .unwrap();
    let (online, seen, health): (bool, OffsetDateTime, Value) =
        sqlx::query_as("SELECT online, last_seen_at, health FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(!online);
    assert_eq!(seen.unix_timestamp(), t(66).unix_timestamp());
    assert_eq!(health["rssi_dbm"], -70);

    // The broker says it is connected after all: reconcile fixes it.
    let changes = presence::reconcile(
        &db,
        &HashSet::from(["sl:SL-GW-1".to_owned()]),
        time::OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    assert_eq!(changes.len(), 1);
    assert!(
        presence::reconcile(
            &db,
            &HashSet::from(["sl:SL-GW-1".to_owned()]),
            time::OffsetDateTime::now_utc()
        )
        .await
        .unwrap()
        .is_empty()
    );
    // A broker list taken before the latest event doesn't undo it.
    assert!(
        presence::reconcile(&db, &HashSet::new(), t(0))
            .await
            .unwrap()
            .is_empty()
    );

    let h = presence::history(&db, id, 24).await.unwrap();
    assert_eq!(h.drops, 1);
    assert_eq!(h.segments.last().map(|s| s.online), Some(true));
    assert_eq!(
        h.segments
            .iter()
            .rev()
            .find(|s| !s.online)
            .and_then(|s| s.reason.clone())
            .as_deref(),
        Some("keepalive_timeout")
    );
}

fn app(db: &PgPool) -> (Router, RealtimeState) {
    let state = RealtimeState::new(identity(db));
    let router = Router::new().nest("/v1", floor_realtime::http::router(state.clone()));
    (router, state)
}

async fn user_token(db: &PgPool, project: &str) -> String {
    user_token_with(db, project, json!({})).await
}

/// A user's access token with extra claims (`org_id`, `roles`, `org_permissions`).
async fn user_token_with(db: &PgPool, project: &str, extra: Value) -> String {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.users (id, email, name) VALUES ($1, $2, 'Test')")
        .bind(id)
        .bind(format!("{id}@example.pk"))
        .execute(db)
        .await
        .unwrap();
    let ident = identity(db);
    let key = keys::active(db, &ident.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let mut claims = json!({ "iss": ISSUER, "sub": id, "aud": "sl-dashboard", "iat": now, "exp": now + 600,
                 "token_use": "access", "project": project, "client_id": "sl-dashboard" });
    for (k, v) in extra.as_object().into_iter().flatten() {
        claims[k] = v.clone();
    }
    keys::sign(&key, &claims).unwrap()
}

/// Projects made before channel scoping: every signed-in user hears every device and any
/// `app:` channel.
async fn unscoped(db: &PgPool, slug: &str) {
    sqlx::query(
        "UPDATE core.projects SET realtime_device_channels = 'all', realtime_app_channels = 'open'
          WHERE slug = $1",
    )
    .bind(slug)
    .execute(db)
    .await
    .unwrap();
}

async fn sse(app: &Router, uri: &str) -> (StatusCode, Body) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    (res.status(), res.into_body())
}

/// The next event, or `None` when none comes within 300 ms.
async fn maybe_event(body: &mut Body) -> Option<Value> {
    tokio::time::timeout(Duration::from_millis(300), next_event(body))
        .await
        .ok()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn new_projects_scope_channels_by_organization(db: PgPool) {
    project(&db, "sl").await;
    let (app, state) = app(&db);
    let (org_a, org_b) = (Uuid::now_v7().to_string(), Uuid::now_v7().to_string());
    state.hub.set_device_org("sl", "GW-A", Some(&org_a));
    state.hub.set_device_org("sl", "GW-B", Some(&org_b));

    // Device channels: only with an organization, and only its devices.
    let loner = user_token(&db, "sl").await;
    let (status, _) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=devices&access_token={loner}"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Long-lived access tokens, a customer's or a super user's, don't go in a URL.
    for prefix in ["flp_", "fsa_"] {
        let (status, _) = sse(
            &app,
            &format!("/v1/projects/sl/realtime/sse?channels=devices&access_token={prefix}x"),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{prefix}");
    }
    let member = user_token_with(&db, "sl", json!({ "org_id": org_a, "roles": ["guard"] })).await;
    let (status, mut body) = sse(
        &app,
        &format!(
            "/v1/projects/sl/realtime/sse?channels=devices,mqtt:sl/%2B/health&access_token={member}"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(next_event(&mut body).await["channel"], "_ready");
    state.hub.publish(
        "sl",
        "devices".into(),
        json!({ "device": "GW-B", "online": true }),
    );
    state
        .hub
        .publish("sl", "mqtt:sl/GW-B/health".into(), json!({ "rssi": -60 }));
    state.hub.publish(
        "sl",
        "devices".into(),
        json!({ "device": "GW-X", "online": true }),
    );
    state
        .hub
        .publish("sl", "mqtt:sl/GW-A/health".into(), json!({ "rssi": -70 }));
    let ev = next_event(&mut body).await;
    assert_eq!(
        ev["channel"], "mqtt:sl/GW-A/health",
        "only org A's device, not B's nor an unassigned one: {ev}"
    );
    assert!(maybe_event(&mut body).await.is_none());

    // App channels: only declared ones, by role or organization permission.
    let (status, _) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=app:alerts&access_token={member}"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "undeclared");
    floor_realtime::access::set_channels(
        &state,
        "sl",
        vec![
            floor_realtime::access::ChannelAccess {
                name: "alerts".into(),
                roles: vec!["admin".into()],
                permission: Some("alerts:read".into()),
                org: true,
                from_settings: false,
            },
            floor_realtime::access::ChannelAccess {
                name: "lanes".into(),
                roles: vec![],
                permission: None,
                org: false,
                from_settings: false,
            },
        ],
    )
    .await
    .unwrap();
    let (status, _) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=app:alerts&access_token={member}"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a guard without alerts:read");
    let (status, _) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=app:lanes&access_token={loner}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "an open declared channel");
    let reader = user_token_with(
        &db,
        "sl",
        json!({ "org_id": org_a, "roles": [], "org_permissions": ["alerts:read"] }),
    )
    .await;
    let (status, mut body) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=app:alerts&access_token={reader}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(next_event(&mut body).await["channel"], "_ready");
    state
        .hub
        .publish_in("sl", "app:alerts".into(), &org_b, json!({ "for": "b" }));
    state
        .hub
        .publish_in("sl", "app:alerts".into(), &org_a, json!({ "for": "a" }));
    let ev = next_event(&mut body).await;
    assert_eq!(ev["data"]["for"], "a", "{ev}");

    // The operator can turn the old behaviour back on.
    floor_realtime::access::set_settings(&state, "sl", Some("all"), Some("open"))
        .await
        .unwrap();
    let (status, _) = sse(
        &app,
        &format!("/v1/projects/sl/realtime/sse?channels=devices,app:other&access_token={loner}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// A backend that isn't on the framework: its channels come from the settings, and it publishes
/// into an organization over HTTP.
#[sqlx::test(migrator = "MIGRATOR")]
async fn channels_declared_in_settings_keep_organizations_apart(db: PgPool) {
    use floor_realtime::access::{ChannelAccess, declare_channels, set_channels};

    project(&db, "desk").await;
    let (app, state) = app(&db);
    let mut orgs = Vec::new();
    for slug in ["acme", "globex"] {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO auth.orgs (id, project_id, slug, name)
             SELECT $1, id, $2, $2 FROM core.projects WHERE slug = 'desk'",
        )
        .bind(id)
        .bind(slug)
        .execute(&db)
        .await
        .unwrap();
        orgs.push(id.to_string());
    }
    let tickets = ChannelAccess {
        name: "tickets".into(),
        roles: vec![],
        permission: Some("tickets:read".into()),
        org: true,
        from_settings: true,
    };
    let settings = declare_channels(&state, "desk", std::slice::from_ref(&tickets))
        .await
        .unwrap();
    assert_eq!(settings.channels, std::slice::from_ref(&tickets));
    for bad in [
        ChannelAccess {
            name: "app:tickets".into(),
            ..tickets.clone()
        },
        ChannelAccess {
            name: "Tickets ".into(),
            ..tickets.clone()
        },
        ChannelAccess {
            permission: Some("tickets".into()),
            ..tickets.clone()
        },
    ] {
        assert!(
            declare_channels(&state, "desk", std::slice::from_ref(&bad))
                .await
                .is_err(),
            "{bad:?}"
        );
    }

    // One listener in each organization, and someone whose role doesn't allow it.
    let listen = async |org: &str, permissions: Value| {
        let token = user_token_with(
            &db,
            "desk",
            json!({ "org_id": org, "org_permissions": permissions }),
        )
        .await;
        let uri =
            format!("/v1/projects/desk/realtime/sse?channels=app:tickets&access_token={token}");
        sse(&app, &uri).await
    };
    let (status, _) = listen(&orgs[0], json!([])).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, mut acme) = listen(&orgs[0], json!(["tickets:read"])).await;
    assert_eq!(status, StatusCode::OK);
    let (_, mut globex) = listen(&orgs[1], json!(["tickets:read"])).await;
    assert_eq!(next_event(&mut acme).await["channel"], "_ready");
    assert_eq!(next_event(&mut globex).await["channel"], "_ready");

    // Published by slug, then by id: each reaches only its organization.
    let publish = async |org: &str, n: u32| {
        post(
            &app,
            "/v1/projects/desk/realtime/publish",
            ADMIN,
            json!({ "channel": "app:tickets", "org": org, "data": { "n": n } }),
        )
        .await
    };
    let (status, r) = publish("acme", 1).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let (status, r) = publish(&orgs[1], 2).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(next_event(&mut acme).await["data"]["n"], 1);
    assert_eq!(next_event(&mut globex).await["data"]["n"], 2);
    assert!(maybe_event(&mut acme).await.is_none());
    let (status, _) = publish("initech", 3).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "an organization that isn't there"
    );

    // A framework backend going live replaces its own channels, not these; and a name it
    // declares is its own from then on.
    let lanes = ChannelAccess {
        name: "lanes".into(),
        roles: vec![],
        permission: None,
        org: false,
        from_settings: false,
    };
    set_channels(&state, "desk", vec![lanes.clone()])
        .await
        .unwrap();
    let now = floor_realtime::access::settings(&state, "desk")
        .await
        .unwrap();
    assert_eq!(now.channels, [lanes.clone(), tickets]);
    let taken = declare_channels(&state, "desk", std::slice::from_ref(&lanes))
        .await
        .unwrap_err();
    assert!(matches!(taken, floor_core::Error::Conflict(_)), "{taken:?}");
    let cleared = declare_channels(&state, "desk", &[]).await.unwrap();
    assert_eq!(cleared.channels, [lanes]);
}

/// Someone signed in to the project's own auth, in organization `org`: their id and a token.
async fn org_member(db: &PgPool, org: Uuid, role: &str) -> (Uuid, String) {
    let (id, session) = (Uuid::now_v7(), Uuid::now_v7());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO auth.users (id, project_id, email, role, status)
         SELECT '{id}', id, '{id}@example.pk', '{role}', 'active' FROM core.projects WHERE slug = 'sl';
         INSERT INTO auth.orgs (id, project_id, slug, name)
         SELECT '{org}', id, 'org-{org}', 'Org' FROM core.projects WHERE slug = 'sl'
         ON CONFLICT DO NOTHING;
         INSERT INTO auth.roles (project_id, key, name)
         SELECT id, 'member', 'Member' FROM core.projects WHERE slug = 'sl' ON CONFLICT DO NOTHING;
         INSERT INTO auth.memberships (org_id, user_id, project_id, role)
         SELECT '{org}', '{id}', id, 'member' FROM core.projects WHERE slug = 'sl';
         INSERT INTO auth.sessions (id, project_id, user_id, refresh_hash, method, expires_at)
         SELECT '{session}', id, '{id}', '\\x{}', 'email_password', now() + interval '1 day'
           FROM core.projects WHERE slug = 'sl'",
        session.simple()
    )))
    .execute(db)
    .await
    .unwrap();
    let ident = identity(db);
    let key = keys::active(db, &ident.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let claims = json!({ "iss": ISSUER, "sub": id, "aud": "sl", "iat": now, "exp": now + 600,
                 "token_use": "access", "pool": "project", "project": "sl", "sid": session,
                 "roles": [role], "org_id": org, "org_permissions": [] });
    (id, keys::sign(&key, &claims).unwrap())
}

/// The stream's end, within 5 s.
async fn ends(body: &mut Body) {
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(f) = body.frame().await {
            f.unwrap();
        }
    });
    end.await.expect("the stream ends");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn open_streams_follow_roles_organizations_and_rules(db: PgPool) {
    use floor_realtime::access::{ChannelAccess, set_channels, set_settings};

    project(&db, "sl").await;
    let state = RealtimeState::new(identity(&db)).rechecked_every(Duration::from_millis(200));
    let app = Router::new().nest("/v1", floor_realtime::http::router(state.clone()));
    let org = Uuid::now_v7();
    state
        .hub
        .set_device_org("sl", "GW-A", Some(&org.to_string()));
    let channel = |roles: &[&str]| ChannelAccess {
        name: "alerts".into(),
        roles: roles.iter().map(|r| (*r).to_owned()).collect(),
        permission: None,
        org: false,
        from_settings: false,
    };
    set_channels(&state, "sl", vec![channel(&["guard"])])
        .await
        .unwrap();
    let uri = |channels: &str, token: &str| {
        format!("/v1/projects/sl/realtime/sse?channels={channels}&access_token={token}")
    };
    let open = async |channels: &str, token: &str| {
        let (status, mut body) = sse(&app, &uri(channels, token)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(next_event(&mut body).await["channel"], "_ready");
        body
    };
    let alert = || {
        state
            .hub
            .publish("sl", "app:alerts".into(), json!({ "n": 1 }))
    };

    // Someone who loses the role stops hearing the channel, and can't come back to it with the
    // token they have.
    let (id, token) = org_member(&db, org, "guard").await;
    let mut alerts = open("app:alerts", &token).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    alert();
    assert_eq!(next_event(&mut alerts).await["channel"], "app:alerts");
    sqlx::query("UPDATE auth.users SET role = 'viewer' WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    ends(&mut alerts).await;
    let (status, _) = sse(&app, &uri("app:alerts", &token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A changed rule counts from the next message.
    let mut devices = open("devices", &token).await;
    let online = || {
        state.hub.publish(
            "sl",
            "devices".into(),
            json!({ "device": "GW-A", "online": true }),
        )
    };
    online();
    assert_eq!(next_event(&mut devices).await["channel"], "devices");
    set_settings(&state, "sl", Some("none"), None)
        .await
        .unwrap();
    online();
    ends(&mut devices).await;
    set_settings(&state, "sl", Some("org"), None).await.unwrap();

    // So does leaving the organization, and signing out.
    let mut devices = open("devices", &token).await;
    sqlx::query("DELETE FROM auth.memberships WHERE user_id = $1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    ends(&mut devices).await;
    let (_, token) = org_member(&db, org, "guard").await;
    let mut devices = open("devices", &token).await;
    sqlx::query("UPDATE auth.sessions SET revoked_at = now()")
        .execute(&db)
        .await
        .unwrap();
    ends(&mut devices).await;
    let (status, _) = sse(&app, &uri("devices", &token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

async fn post(app: &Router, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The next `data:` line of an SSE body.
async fn next_event(body: &mut Body) -> Value {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event within 5 s")
            .expect("stream open")
            .unwrap();
        if let Some(bytes) = frame.data_ref() {
            let text = String::from_utf8_lossy(bytes);
            if let Some(line) = text.lines().find_map(|l| l.strip_prefix("data:")) {
                return serde_json::from_str(line.trim()).unwrap();
            }
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn users_listen_and_backends_publish(db: PgPool) {
    project(&db, "sl").await;
    project(&db, "sac").await;
    unscoped(&db, "sl").await;
    unscoped(&db, "sac").await;
    let (app, state) = app(&db);
    let user = user_token(&db, "sl").await;

    // A signed-in user of sl can listen, with the token in the query (as browsers do).
    let req = Request::builder()
        .uri(format!("/v1/projects/sl/realtime/sse?channels=app:alerts,mqtt:sl/%2B/health&access_token={user}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    assert_eq!(next_event(&mut body).await["channel"], "_ready");

    // ...but not publish; operators (and service tokens) can.
    let (status, _) = post(
        &app,
        "/v1/projects/sl/realtime/publish",
        &user,
        json!({ "channel": "app:alerts", "data": {} }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, r) = post(
        &app,
        "/v1/projects/sl/realtime/publish",
        ADMIN,
        json!({ "channel": "app:alerts", "data": { "pole": "SL-0142", "kind": "lamp_failed" } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["delivered"], 1);
    let ev = next_event(&mut body).await;
    assert_eq!(ev["channel"], "app:alerts");
    assert_eq!(ev["data"]["pole"], "SL-0142");

    // Bridged MQTT messages reach matching filters only.
    state.hub.publish(
        "sl",
        "mqtt:sl/SL-GW-1/telemetry".into(),
        json!({ "skip": true }),
    );
    state.hub.publish(
        "sl",
        "mqtt:sl/SL-GW-1/health".into(),
        json!({ "rssi_dbm": -70 }),
    );
    assert_eq!(
        next_event(&mut body).await["channel"],
        "mqtt:sl/SL-GW-1/health"
    );

    // The same user's token doesn't open another project's channels, nor another prefix.
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sac/realtime/sse?channels=devices&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sl/realtime/sse?channels=mqtt:sac/%23&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let req = Request::builder()
        .uri("/v1/projects/sl/realtime/sse?channels=devices")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // Disabled users lose access.
    sqlx::query("UPDATE identity.users SET status = 'disabled'")
        .execute(&db)
        .await
        .unwrap();
    let req = Request::builder()
        .uri(format!(
            "/v1/projects/sl/realtime/sse?channels=devices&access_token={user}"
        ))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn config_and_commands(db: PgPool) {
    use floor_devices::control;

    project(&db, "sl").await;
    device(&db, "sl", "SL-GW-1").await;
    let ident = identity(&db);
    let state = RealtimeState::new(ident.clone());
    let routes = floor_realtime::control::router(state).layer(
        axum::middleware::from_fn_with_state(ident, floor_identity::require_project_caller),
    );
    let app = Router::new().nest("/v1", routes);
    let base = "/v1/projects/sl/devices/SL-GW-1";

    // Desired config is saved even with no broker connection (it goes out on reconnect).
    let req = Request::builder()
        .method(Method::PATCH)
        .uri(format!("{base}/config"))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::from(
            json!({ "set": { "telemetry_interval_s": 60, "schedule_version": 14 } }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let c: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(c["version"], 1);
    assert!(c["pending_since"].is_string());
    let all = control::all_desired(&db).await.unwrap();
    assert_eq!(all[0].0, "sl/SL-GW-1/config");
    assert_eq!(all[0].1["config"]["schedule_version"], 14);

    // The device reports one setting behind.
    control::set_reported(
        &db,
        "sl",
        "SL-GW-1",
        &json!({ "version": 1, "config": { "telemetry_interval_s": 60, "schedule_version": 13 } }),
        OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    let c = control::config(&db, "sl", "SL-GW-1").await.unwrap();
    assert_eq!(c.settings.iter().filter(|s| !s.in_sync).count(), 1);
    control::set_reported(
        &db,
        "sl",
        "SL-GW-1",
        &json!({ "telemetry_interval_s": 60, "schedule_version": 14 }),
        OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    assert!(
        control::config(&db, "sl", "SL-GW-1")
            .await
            .unwrap()
            .pending_since
            .is_none()
    );

    // Commands need the device online...
    let (status, _) = post(
        &app,
        &format!("{base}/commands"),
        ADMIN,
        json!({ "name": "reboot" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    presence::connected(&db, "sl:SL-GW-1", OffsetDateTime::now_utc(), None)
        .await
        .unwrap();
    // ...and a broker connection: without one the command is marked failed, not left waiting.
    let (status, _) = post(
        &app,
        &format!("{base}/commands"),
        ADMIN,
        json!({ "name": "reboot" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let list = control::commands(&db, "sl", "SL-GW-1", None).await.unwrap();
    assert_eq!(list[0].status, floor::api::CommandStatus::Failed);

    // Acks match the command and the device; others are ignored.
    let (cmd, topic, msg) = control::create_command(
        &db,
        "sl",
        "SL-GW-1",
        floor::api::SendCommand {
            name: "relay.set".into(),
            args: json!({ "switch": 3 }),
            timeout_secs: Some(1),
        },
        "test",
    )
    .await
    .unwrap();
    assert_eq!(topic, "sl/SL-GW-1/cmd");
    assert_eq!(msg["name"], "relay.set");
    let now = OffsetDateTime::now_utc();
    let wrong = json!({ "id": Uuid::now_v7(), "ok": true });
    assert!(
        control::ack(&db, "sl", "SL-GW-1", &wrong, now)
            .await
            .unwrap()
            .is_none()
    );
    let acked = control::ack(
        &db,
        "sl",
        "SL-GW-1",
        &json!({ "id": cmd.id, "ok": true, "result": { "on": true } }),
        now,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(acked.status, floor::api::CommandStatus::Acked);
    assert_eq!(acked.result, Some(json!({ "on": true })));
    // A second ack for the same command changes nothing.
    assert!(
        control::ack(
            &db,
            "sl",
            "SL-GW-1",
            &json!({ "id": cmd.id, "ok": false }),
            now
        )
        .await
        .unwrap()
        .is_none()
    );

    // Unanswered commands time out.
    let (late, _, _) = control::create_command(
        &db,
        "sl",
        "SL-GW-1",
        floor::api::SendCommand {
            name: "lora.discover".into(),
            args: Value::Null,
            timeout_secs: Some(1),
        },
        "test",
    )
    .await
    .unwrap();
    sqlx::query("UPDATE devices.commands SET sent_at = now() - interval '5 seconds' WHERE id = $1")
        .bind(late.id)
        .execute(&db)
        .await
        .unwrap();
    let expired = control::expire_commands(&db).await.unwrap();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].1.status, floor::api::CommandStatus::TimedOut);
}

/// A real device token signs in to floord's broker; presence, health and a revoke follow.
#[sqlx::test(migrator = "MIGRATOR")]
async fn devices_on_floords_broker(db: PgPool) {
    use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};

    project(&db, "sl").await;
    let id = device(&db, "sl", "GW-1").await;
    let state = RealtimeState::new(identity(&db));
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        std::sync::Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        floor_realtime::hooks(&state),
        Some(db.clone()),
    );
    broker.start().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let b = broker.clone();
    tokio::spawn(async move { b.serve(listener).await });
    state.spawn_bridge(broker.clone());

    // A token as the claim flow mints it.
    let key = keys::active(&db, &state.identity.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let token = |username: &str, token_use: &str| {
        keys::sign(
            &key,
            &json!({
                "iss": ISSUER, "sub": format!("device:{id}"), "aud": "floor-device",
                "iat": now, "exp": now + 3600, "token_use": token_use,
                "mqtt_username": username,
                "acl": [{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }],
            }),
        )
        .unwrap()
    };
    let connect = |user: &str, pass: String| {
        let mut o = MqttOptions::new(format!("c-{}", Uuid::now_v7().simple()), "127.0.0.1", port);
        o.set_credentials(user, pass);
        AsyncClient::new(o, 16)
    };
    async fn connack(el: &mut rumqttc::EventLoop) -> rumqttc::ConnectReturnCode {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), el.poll())
                .await
                .unwrap()
            {
                Ok(Event::Incoming(Packet::ConnAck(a))) => return a.code,
                Ok(_) => {}
                Err(rumqttc::ConnectionError::ConnectionRefused(code)) => return code,
                Err(e) => panic!("{e}"),
            }
        }
    }

    // The wrong username, a non-device token, a forged password: refused.
    let (_c, mut el) = connect("sl:GW-2", token("sl:GW-1", "device"));
    assert_eq!(
        connack(&mut el).await,
        rumqttc::ConnectReturnCode::BadUserNamePassword
    );
    let (_c, mut el) = connect("sl:GW-1", token("sl:GW-1", "access"));
    assert_eq!(
        connack(&mut el).await,
        rumqttc::ConnectReturnCode::BadUserNamePassword
    );
    let (_c, mut el) = connect("sl:GW-1", "not-a-token".into());
    assert_eq!(
        connack(&mut el).await,
        rumqttc::ConnectReturnCode::BadUserNamePassword
    );

    // The device: online, and its health is saved.
    let (gw, mut el) = connect("sl:GW-1", token("sl:GW-1", "device"));
    assert_eq!(connack(&mut el).await, rumqttc::ConnectReturnCode::Success);
    gw.publish(
        "sl/GW-1/health",
        QoS::AtLeastOnce,
        false,
        r#"{"rssi": -61}"#,
    )
    .await
    .unwrap();
    let spin = tokio::spawn(async move { while el.poll().await.is_ok() {} });
    let mut online = false;
    let mut health = Value::Null;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let row: (bool, Option<Value>) =
            sqlx::query_as("SELECT online, health FROM devices.devices WHERE id = $1")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap();
        (online, health) = (row.0, row.1.unwrap_or(Value::Null));
        if online && health != Value::Null {
            break;
        }
    }
    assert!(online, "the device should be online");
    assert_eq!(health["rssi"], -61);

    // Revoked: its connection ends, and it's offline.
    floor_devices::registry::on_removed({
        let b = broker.clone();
        move |u| {
            b.disconnect_username(u);
        }
    });
    floor_devices::registry::revoke(&db, id, "test")
        .await
        .unwrap();
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !broker.connected_usernames().contains(&"sl:GW-1".to_owned()) {
            break;
        }
    }
    assert!(!broker.connected_usernames().contains(&"sl:GW-1".to_owned()));
    // ...and its token, still unexpired, no longer signs it in.
    let (_c, mut el) = connect("sl:GW-1", token("sl:GW-1", "device"));
    assert_eq!(
        connack(&mut el).await,
        rumqttc::ConnectReturnCode::NotAuthorized
    );
    spin.abort();
}

/// `telemetry/batch`: a device's backlog in one message comes out as ordinary readings.
#[sqlx::test(migrator = "MIGRATOR")]
async fn telemetry_batches_become_readings(db: PgPool) {
    use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
    use std::sync::atomic::Ordering;

    project(&db, "sl").await;
    let id = device(&db, "sl", "GW-1").await;
    let state = RealtimeState::new(identity(&db));
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        std::sync::Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        floor_realtime::hooks(&state),
        Some(db.clone()),
    );
    broker.start().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let b = broker.clone();
    tokio::spawn(async move { b.serve(listener).await });
    state.spawn_bridge(broker.clone());

    let key = keys::active(&db, &state.identity.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let token = keys::sign(
        &key,
        &json!({
            "iss": ISSUER, "sub": format!("device:{id}"), "aud": "floor-device",
            "iat": now, "exp": now + 3600, "token_use": "device", "mqtt_username": "sl:GW-1",
            "acl": [{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }],
        }),
    )
    .unwrap();
    let mut o = MqttOptions::new("gw-1", "127.0.0.1", port);
    o.set_credentials("sl:GW-1", token);
    let (gw, mut el) = AsyncClient::new(o, 16);
    gw.subscribe("sl/GW-1/telemetry", QoS::AtLeastOnce)
        .await
        .unwrap();
    // Wait for the SUBACK before publishing.
    loop {
        match tokio::time::timeout(Duration::from_secs(5), el.poll())
            .await
            .unwrap()
        {
            Ok(Event::Incoming(Packet::SubAck(_))) => break,
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
    }
    let batch = json!([
        { "ts": now - 120, "temp_c": 20.5 },
        { "ts": now - 60, "temp_c": 21.0 },
        "not an object",
        { "ts": now, "temp_c": 21.5 },
    ]);
    gw.publish(
        "sl/GW-1/telemetry/batch",
        QoS::AtLeastOnce,
        false,
        batch.to_string(),
    )
    .await
    .unwrap();
    let mut got = Vec::new();
    while got.len() < 3 {
        match tokio::time::timeout(Duration::from_secs(5), el.poll())
            .await
            .expect("the readings")
        {
            Ok(Event::Incoming(Packet::Publish(p))) => {
                assert_eq!(p.topic, "sl/GW-1/telemetry");
                got.push(serde_json::from_slice::<Value>(&p.payload).unwrap());
            }
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
    }
    // In the order the device sent them.
    let temps: Vec<f64> = got.iter().map(|v| v["temp_c"].as_f64().unwrap()).collect();
    assert_eq!(temps, [20.5, 21.0, 21.5]);
    assert_eq!(got[0]["ts"], now - 120);
    assert_eq!(state.bridge.batch_readings.load(Ordering::Relaxed), 3);
    assert_eq!(state.bridge.batch_rejected.load(Ordering::Relaxed), 1);

    // Not an array at all: refused whole, nothing goes on.
    gw.publish(
        "sl/GW-1/telemetry/batch",
        QoS::AtLeastOnce,
        false,
        r#"{"temp_c":1}"#,
    )
    .await
    .unwrap();
    let none = tokio::time::timeout(Duration::from_millis(500), async {
        loop {
            if let Ok(Event::Incoming(Packet::Publish(p))) = el.poll().await {
                return p;
            }
        }
    })
    .await;
    assert!(
        none.is_err(),
        "nothing should come of a batch that isn't an array"
    );
    assert_eq!(state.bridge.batch_rejected.load(Ordering::Relaxed), 2);
}

/// MQTT over WebSocket at `/mqtt` (subprotocol `mqtt`), as Smart Access Control's devices use it.
type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Sign in to MQTT over a WebSocket, calling `host`: the socket and the broker's answer.
async fn mqtt_ws(
    port: u16,
    host: &str,
    username: &str,
    token: &str,
) -> (Ws, rumqttc::ConnectReturnCode) {
    use bytes::BytesMut;
    use futures_util::{SinkExt, StreamExt};
    use rumqttc::mqttbytes::v4::{Connect, Login, Packet};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

    let mut req = format!("ws://127.0.0.1:{port}/mqtt")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("sec-websocket-protocol", "mqtt".parse().unwrap());
    req.headers_mut().insert("host", host.parse().unwrap());
    let (mut ws, res) = tokio_tungstenite::connect_async(req).await.unwrap();
    assert_eq!(res.headers()["sec-websocket-protocol"], "mqtt");
    let mut connect = Connect::new("dev-1");
    connect.login = Some(Login::new(username, token));
    let mut buf = BytesMut::new();
    connect.write(&mut buf).unwrap();
    ws.send(Message::Binary(buf.to_vec().into())).await.unwrap();
    let mut got = BytesMut::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
        {
            Some(Ok(Message::Binary(b))) => {
                got.extend_from_slice(&b);
                match Packet::read(&mut got, 1024) {
                    Ok(Packet::ConnAck(a)) => return (ws, a.code),
                    Ok(other) => panic!("{other:?}"),
                    Err(_) => {}
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn mqtt_over_websocket(db: PgPool) {
    project(&db, "sac").await;
    let id = device(&db, "sac", "dev-1").await;
    let state = RealtimeState::new(identity(&db));
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        std::sync::Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        floor_realtime::hooks(&state),
        None,
    );
    state.spawn_bridge(broker.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = floor_realtime::mqtt_ws::router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let key = keys::active(&db, &state.identity.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let token = keys::sign(
        &key,
        &json!({
            "iss": ISSUER, "sub": format!("device:{id}"), "iat": now, "exp": now + 3600,
            "token_use": "device", "mqtt_username": "sac:dev-1",
            "acl": [{ "permission": "allow", "action": "all", "topic": "sac/dev-1/#" }],
        }),
    )
    .unwrap();

    let (ws, code) = mqtt_ws(port, "floor.test", "sac:dev-1", &token).await;
    assert_eq!(code, rumqttc::ConnectReturnCode::Success);
    assert!(
        broker
            .connected_usernames()
            .contains(&"sac:dev-1".to_owned())
    );

    // The socket goes away without DISCONNECT (a power cut): the session ends properly, so the
    // device is no longer connected (and its presence goes offline).
    drop(ws);
    let mut gone = false;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !broker
            .connected_usernames()
            .contains(&"sac:dev-1".to_owned())
        {
            gone = true;
            break;
        }
    }
    assert!(
        gone,
        "the WebSocket session should end when its socket does"
    );
}

/// At a project's own address the broker takes that project's devices only, and Floor notes
/// which address each one uses.
#[sqlx::test(migrator = "MIGRATOR")]
async fn mqtt_at_a_projects_address(db: PgPool) {
    use rumqttc::ConnectReturnCode::{NotAuthorized, Success};

    for slug in ["sl", "wt"] {
        project(&db, slug).await;
    }
    let id = device(&db, "sl", "GW-1").await;
    let state = RealtimeState::new(identity(&db));
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        std::sync::Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        floor_realtime::hooks(&state),
        None,
    );
    state.spawn_bridge(broker.clone());
    // As floord hands it on: whose address it is, unless it's Floor's own.
    let serve = async |at: Option<&str>| {
        let mut app = floor_realtime::mqtt_ws::router(state.clone());
        if let Some(slug) = at {
            app = app.layer(axum::Extension(floor_core::ProjectAddress {
                hostname: format!("{slug}.apps.test"),
                project: slug.into(),
                project_id: Uuid::nil(),
            }));
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        port
    };
    let (floors, sl, wt) = (
        serve(None).await,
        serve(Some("sl")).await,
        serve(Some("wt")).await,
    );

    let key = keys::active(&db, &state.identity.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let token = keys::sign(
        &key,
        &json!({
            "iss": ISSUER, "sub": format!("device:{id}"), "iat": now, "exp": now + 3600,
            "token_use": "device", "project": "sl", "mqtt_username": "sl:GW-1",
            "acl": [{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }],
        }),
    )
    .unwrap();
    let mqtt_host = async || -> Option<String> {
        sqlx::query_scalar("SELECT mqtt_host FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let (_ws, code) = mqtt_ws(sl, "sl.apps.test", "sl:GW-1", &token).await;
    assert_eq!(code, Success);
    assert_eq!(mqtt_host().await.as_deref(), Some("sl.apps.test"));
    let (_ws, code) = mqtt_ws(wt, "wt.apps.test", "sl:GW-1", &token).await;
    assert_eq!(code, NotAuthorized);
    assert_eq!(mqtt_host().await.as_deref(), Some("sl.apps.test"));
    let (_ws, code) = mqtt_ws(floors, "floor.test:443", "sl:GW-1", &token).await;
    assert_eq!(code, Success);
    assert_eq!(mqtt_host().await.as_deref(), Some("floor.test"));
}

/// Floor Connect: a person starts a session, the device hears the ring on MQTT, both sides
/// come with their single-use tickets, bytes flow both ways, and the session is recorded.
#[sqlx::test(migrator = "MIGRATOR")]
async fn connect_pairs_a_person_and_a_device(db: PgPool) {
    use futures_util::{SinkExt, StreamExt};
    use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
    use tokio_tungstenite::tungstenite::Message;

    project(&db, "sl").await;
    let id = device(&db, "sl", "GW-1").await;
    let ident = identity(&db);
    let state = RealtimeState::new(ident.clone());
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        std::sync::Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        floor_realtime::hooks(&state),
        Some(db.clone()),
    );
    broker.start().await.unwrap();
    let mqtt = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mqtt_port = mqtt.local_addr().unwrap().port();
    let b = broker.clone();
    tokio::spawn(async move { b.serve(mqtt).await });
    state.spawn_bridge(broker.clone());

    let project_api = floor_realtime::connect::project_router(state.clone()).layer(
        axum::middleware::from_fn_with_state(ident.clone(), floor_identity::require_project_caller),
    );
    let operator_api = Router::new()
        .nest("/admin", floor_identity::http::admin_router(ident.clone()))
        .merge(floor_identity::http::operator_router(ident.clone()))
        .layer(axum::middleware::from_fn_with_state(
            ident.clone(),
            floor_identity::require_operator,
        ));
    let app = Router::new().nest(
        "/v1",
        project_api
            .merge(operator_api)
            .merge(floor_realtime::connect::public_router(state.clone()))
            .merge(floor_identity::http::public_router(ident)),
    );
    let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    tokio::spawn({
        let app = app.clone();
        async move { axum::serve(http, app).await.unwrap() }
    });

    // The admin token isn't a person: refused.
    let start = "/v1/projects/sl/devices/GW-1/connect";
    let body = json!({ "kind": "shell", "cols": 80, "rows": 24 });
    let (status, _) = post(&app, start, ADMIN, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A super user, signed in to the admin panel with their second factor (the real sign-in is
    // tested in crates/identity/tests/superusers.rs).
    let ops = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.superusers (id, email, name, status) VALUES ($1, 'ops@example.com', 'Ops', 'active')",
    )
    .bind(ops)
    .execute(&db)
    .await
    .unwrap();
    let session_token = format!("fsu_test{}", ops.simple());
    sqlx::query(
        "INSERT INTO identity.superuser_sessions (id, superuser_id, token_hash, mfa_at, expires_at)
         VALUES ($1, $2, $3, now(), now() + interval '1 hour')",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(ops)
    .bind(floor_identity::tokens::hash(&session_token))
    .execute(&db)
    .await
    .unwrap();

    // Offline devices can't answer.
    let (status, _) = post(&app, start, &session_token, body.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The device comes online and listens for rings.
    let key = keys::active(&db, &state.identity.secrets).await.unwrap();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let token = keys::sign(
        &key,
        &json!({
            "iss": ISSUER, "sub": format!("device:{id}"), "aud": "floor-device",
            "iat": now, "exp": now + 3600, "token_use": "device", "mqtt_username": "sl:GW-1",
            "acl": [{ "permission": "allow", "action": "all", "topic": "sl/GW-1/#" }],
        }),
    )
    .unwrap();
    let mut o = MqttOptions::new("gw-1", "127.0.0.1", mqtt_port);
    o.set_credentials("sl:GW-1", token);
    let (gw, mut el) = AsyncClient::new(o, 16);
    gw.subscribe("sl/GW-1/connect/ring", QoS::AtLeastOnce)
        .await
        .unwrap();
    // Online, and subscribed: a ring sent before the broker has the subscription is lost.
    let (mut online, mut subscribed) = (false, false);
    for _ in 0..50 {
        if let Ok(Ok(Event::Incoming(Packet::SubAck(_)))) =
            tokio::time::timeout(Duration::from_millis(100), el.poll()).await
        {
            subscribed = true;
        }
        let o: bool = sqlx::query_scalar("SELECT online FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
        if o && subscribed {
            online = true;
            break;
        }
    }
    assert!(online, "the device should be online");

    // It signed in at its project's own address, so it's rung there.
    sqlx::query("UPDATE devices.devices SET address = 'https://sl.apps.test' WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let (status, started) = post(&app, start, &session_token, body).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let ring: Value = loop {
        match tokio::time::timeout(Duration::from_secs(5), el.poll())
            .await
            .expect("a ring")
        {
            Ok(Event::Incoming(Packet::Publish(p))) if p.topic == "sl/GW-1/connect/ring" => {
                break serde_json::from_slice(&p.payload).unwrap();
            }
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(ring["session"], started["session"]);
    assert_eq!(ring["cols"], 80);
    assert_eq!(ring["url"], "https://sl.apps.test/v1/connect/agent");

    // A wrong ticket is refused before the upgrade.
    let base = format!("ws://127.0.0.1:{port}");
    let bad = format!(
        "{base}/v1/connect/agent?session={}&ticket=flx_nope",
        ring["session"].as_str().unwrap()
    );
    assert!(tokio_tungstenite::connect_async(bad).await.is_err());

    // Both sides come.
    let agent = format!(
        "{base}/v1/connect/agent?session={}&ticket={}",
        ring["session"].as_str().unwrap(),
        ring["ticket"].as_str().unwrap()
    );
    // Not at another project's address: refused there, and the ticket still works.
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let elsewhere = agent.replace(
        &port.to_string(),
        &other.local_addr().unwrap().port().to_string(),
    );
    let at_wt = app
        .clone()
        .layer(axum::Extension(floor_core::ProjectAddress {
            hostname: "wt.apps.test".into(),
            project: "wt".into(),
            project_id: Uuid::nil(),
        }));
    tokio::spawn(async move { axum::serve(other, at_wt).await.unwrap() });
    assert!(tokio_tungstenite::connect_async(elsewhere).await.is_err());
    let (mut dev, _) = tokio_tungstenite::connect_async(agent.clone())
        .await
        .unwrap();
    let (mut person, _) =
        tokio_tungstenite::connect_async(format!("{base}{}", started["path"].as_str().unwrap()))
            .await
            .unwrap();
    // A ticket works once.
    assert!(tokio_tungstenite::connect_async(agent).await.is_err());

    async fn next(
        ws: &mut (impl StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
    ) -> Message {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .unwrap()
            {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(m)) => return m,
                other => panic!("{other:?}"),
            }
        }
    }
    let connected = |m: Message| match m {
        Message::Text(t) => serde_json::from_str::<Value>(&t).unwrap()["state"] == "connected",
        _ => false,
    };
    // The person hears "connected" (after "waiting", having come second).
    let mut m = next(&mut person).await;
    if !connected(m.clone()) {
        m = next(&mut person).await;
    }
    assert!(connected(m));

    person
        .send(Message::Binary(b"ls\r".to_vec().into()))
        .await
        .unwrap();
    assert_eq!(
        next(&mut dev).await,
        Message::Binary(b"ls\r".to_vec().into())
    );
    dev.send(Message::Binary(b"floor.toml\r\n".to_vec().into()))
        .await
        .unwrap();
    assert_eq!(
        next(&mut person).await,
        Message::Binary(b"floor.toml\r\n".to_vec().into())
    );

    // The shell exits: the person hears it and the session is recorded.
    dev.send(Message::Text(
        json!({ "type": "exit", "code": 0 }).to_string().into(),
    ))
    .await
    .unwrap();
    assert!(matches!(next(&mut person).await, Message::Text(t) if t.contains("exit")));
    let mut row = None;
    for _ in 0..50 {
        let r: Option<(String, Option<String>, i64, i64)> = sqlx::query_as(
            "SELECT actor, end_reason, bytes_in, bytes_out FROM devices.connect_sessions
              WHERE ended_at IS NOT NULL",
        )
        .fetch_optional(&db)
        .await
        .unwrap();
        if r.is_some() {
            row = r;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (actor, reason, bytes_in, bytes_out) = row.expect("an ended session");
    assert_eq!(actor, "superuser:ops@example.com");
    assert_eq!(reason.as_deref(), Some("the shell exited"));
    assert_eq!((bytes_in, bytes_out), (3, 12));

    // The list shows it.
    let req = Request::builder()
        .uri("/v1/projects/sl/connect/sessions?device=GW-1")
        .header("authorization", format!("Bearer {session_token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let list: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1);
}

/// Someone in the team that `project` belongs to, with an access token of `scope`: their id and
/// the token.
async fn member(db: &PgPool, project: &str, scope: &str) -> (Uuid, String) {
    let (org, user) = (Uuid::now_v7(), Uuid::now_v7());
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org)
        .bind(format!("team-{}", &org.simple().to_string()[20..]))
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role, status)
         VALUES ($1, $2, 'Maya', $3, true, 'owner', 'active')",
    )
    .bind(user)
    .bind(format!("{user}@example.com"))
    .bind(org)
    .execute(db)
    .await
    .unwrap();
    sqlx::query("UPDATE core.projects SET org_id = $1 WHERE slug = $2")
        .bind(org)
        .bind(project)
        .execute(db)
        .await
        .unwrap();
    let token = floor_identity::access_tokens::create(
        db,
        user,
        serde_json::from_value(json!({ "name": "laptop", "scope": scope })).unwrap(),
    )
    .await
    .unwrap();
    (user, token.secret)
}

/// A look-only access token listens over the WebSocket but doesn't publish, a customer's too.
#[sqlx::test(migrator = "MIGRATOR")]
async fn look_only_tokens_listen_but_do_not_publish(db: PgPool) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let (app, _) = app(&db);
    let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(http, app).await.unwrap() });

    for (slug, scope, may) in [("sl", "read", false), ("sac", "write", true)] {
        project(&db, slug).await;
        let (_, token) = member(&db, slug, scope).await;
        let mut req =
            format!("ws://127.0.0.1:{port}/v1/projects/{slug}/realtime/ws?channels=app:alerts")
                .into_client_request()
                .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        ws.send(Message::Text(
            json!({ "publish": { "channel": "app:alerts", "data": { "n": 1 } } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let (mut heard, mut refused) = (false, false);
        while let Ok(Some(Ok(m))) =
            tokio::time::timeout(Duration::from_millis(700), ws.next()).await
        {
            if let Message::Text(t) = m {
                let v: Value = serde_json::from_str(&t).unwrap();
                heard |= v["channel"] == "app:alerts";
                refused |= v["error"].is_string();
            }
        }
        assert_eq!((heard, refused), (may, !may), "a {scope} token on {slug}");
    }
}

/// The ring carries the ticket that opens a shell: only the device hears it. And an open
/// session ends once its device is revoked, or its person may not open one any more.
#[sqlx::test(migrator = "MIGRATOR")]
async fn connect_rings_quietly_and_ends_with_access(db: PgPool) {
    use futures_util::StreamExt;
    use std::sync::{Arc, Mutex};

    project(&db, "sl").await;
    let id = device(&db, "sl", "GW-1").await;
    let (user, token) = member(&db, "sl", "write").await;

    let ident = identity(&db);
    let mut state = RealtimeState::new(ident.clone());
    state.connect = Arc::new(floor_realtime::connect::Sessions::rechecked_every(
        Duration::from_millis(200),
    ));
    // What the broker carries, as the device would hear it.
    let rings: Arc<Mutex<Vec<Value>>> = Arc::default();
    let mut hooks = floor_realtime::hooks(&state);
    let floors = hooks.message.take().unwrap();
    let seen = rings.clone();
    hooks.message = Some(Arc::new(move |m: &floor_mqtt::Message| {
        if m.topic == "sl/GW-1/connect/ring" {
            seen.lock()
                .unwrap()
                .push(serde_json::from_slice(&m.payload).unwrap());
        }
        floors(m);
    }));
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config::default(),
        Arc::new(floor_realtime::DeviceAuth(state.identity.clone())),
        hooks,
        Some(db.clone()),
    );
    broker.start().await.unwrap();
    state.spawn_bridge(broker);

    let app = Router::new().nest(
        "/v1",
        floor_realtime::connect::project_router(state.clone())
            .layer(axum::middleware::from_fn_with_state(
                ident,
                floor_identity::require_project_caller,
            ))
            .merge(floor_realtime::connect::public_router(state.clone()))
            .merge(floor_realtime::http::router(state)),
    );
    let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("ws://{}", http.local_addr().unwrap());
    tokio::spawn({
        let app = app.clone();
        async move { axum::serve(http, app).await.unwrap() }
    });

    let req = Request::builder()
        .uri("/v1/projects/sl/realtime/sse?channels=mqtt:sl/%23")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut everything = res.into_body();
    assert_eq!(next_event(&mut everything).await["channel"], "_ready");

    let open = async || {
        let before = rings.lock().unwrap().len();
        let mut started = (StatusCode::CONFLICT, Value::Null);
        // The bridge takes a moment to come up, and then says who isn't connected.
        for _ in 0..50 {
            sqlx::query("UPDATE devices.devices SET online = true WHERE id = $1")
                .bind(id)
                .execute(&db)
                .await
                .unwrap();
            started = post(
                &app,
                "/v1/projects/sl/devices/GW-1/connect",
                &token,
                json!({ "kind": "shell" }),
            )
            .await;
            if started.0 == StatusCode::CREATED {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(started.0, StatusCode::CREATED, "{}", started.1);
        let mut ring = None;
        for _ in 0..50 {
            ring = rings.lock().unwrap().get(before).cloned();
            if ring.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let ring = ring.expect("a ring");
        let (dev, _) = tokio_tungstenite::connect_async(format!(
            "{base}/v1/connect/agent?session={}&ticket={}",
            ring["session"].as_str().unwrap(),
            ring["ticket"].as_str().unwrap()
        ))
        .await
        .unwrap();
        let (person, _) = tokio_tungstenite::connect_async(format!(
            "{base}{}",
            started.1["path"].as_str().unwrap()
        ))
        .await
        .unwrap();
        (dev, person)
    };
    let ended = async |why: &str| {
        for _ in 0..50 {
            let n: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM devices.connect_sessions WHERE end_reason = $1",
            )
            .bind(why)
            .fetch_one(&db)
            .await
            .unwrap();
            if n == 1 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    };

    // Checked several times over, it stays open while nothing changes.
    let (mut dev, person) = open().await;
    assert!(
        maybe_event(&mut everything).await.is_none(),
        "nobody else hears the ring"
    );
    let quiet = tokio::time::timeout(Duration::from_millis(700), async {
        while let Some(Ok(m)) = dev.next().await {
            if m.is_close() {
                break;
            }
        }
    });
    assert!(quiet.await.is_err(), "it ended early");

    // The person leaves the team.
    sqlx::query("UPDATE identity.users SET org_id = NULL WHERE id = $1")
        .bind(user)
        .execute(&db)
        .await
        .unwrap();
    assert!(ended("the person can't open sessions here any more").await);
    drop((dev, person));

    // Back again, and the device is revoked.
    sqlx::query(
        "UPDATE identity.users SET org_id = (SELECT org_id FROM core.projects WHERE slug = 'sl')
          WHERE id = $1",
    )
    .bind(user)
    .execute(&db)
    .await
    .unwrap();
    let _open = open().await;
    sqlx::query("UPDATE devices.devices SET status = 'revoked' WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    assert!(ended("the device was revoked").await);
}
