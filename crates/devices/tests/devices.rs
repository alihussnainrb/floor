//! Device lifecycle against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";
const ISSUER: &str = "http://floor.test";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db.clone(), AdminToken::new(ADMIN), secrets.clone(), ISSUER);
    floor_core::http::router(CoreState { db, secrets })
        .nest(
            "/admin",
            floor_devices::http::admin_router(identity.clone()),
        )
        .merge(floor_devices::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity.clone(),
            require_operator,
        ))
        .merge(floor_devices::http::device_router(identity))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    admin: bool,
    body: Value,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if admin {
        b = b.header("authorization", format!("Bearer {ADMIN}"));
    }
    let res = app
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

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

struct Sim {
    key: SigningKey,
    project: &'static str,
    hw: &'static str,
}

impl Sim {
    fn new(project: &'static str, hw: &'static str, seed: u8) -> Self {
        let key = SigningKey::from_slice(&[seed; 32]).unwrap();
        Self { key, project, hw }
    }

    fn jwk(&self) -> Value {
        let point = self.key.verifying_key().to_sec1_point(false);
        let bytes = point.as_bytes();
        json!({ "kty": "EC", "crv": "P-256", "x": b64(&bytes[1..33]), "y": b64(&bytes[33..65]) })
    }

    fn claim(&self, code: Option<&str>) -> Value {
        json!({
            "project": self.project, "hardware_id": self.hw, "public_key": self.jwk(),
            "claim_code": code, "kind": "ESP32 gateway", "firmware_version": "3.0.11"
        })
    }

    fn assertion(&self, aud: &str, lifetime: i64) -> String {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let header = b64(br#"{"alg":"ES256","typ":"JWT"}"#);
        let claims = json!({ "iss": format!("{}/{}", self.project, self.hw), "aud": aud, "iat": now, "exp": now + lifetime });
        let input = format!("{header}.{}", b64(claims.to_string().as_bytes()));
        let sig: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", b64(&sig.to_bytes()))
    }

    fn token_body(&self) -> Value {
        json!({ "assertion": self.assertion(&format!("{ISSUER}/v1/devices/token"), 120) })
    }
}

fn claims_of(jwt: &str) -> Value {
    let p = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn claim_approve_token_revoke(db: PgPool) {
    let app = app(db.clone());
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();

    // An unknown code: the device lands in the approval queue.
    let gw = Sim::new("sl", "SL-GW-0231", 7);
    let (status, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        gw.claim(Some("not-a-real-code")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "pending");
    let id = body["device_id"].as_str().unwrap().to_owned();

    // Pending devices can't get tokens.
    let (status, _) = call(&app, Method::POST, "/devices/token", false, gw.token_body()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, queue) = call(
        &app,
        Method::GET,
        "/admin/devices?status=pending",
        true,
        json!(null),
    )
    .await;
    assert_eq!(queue.as_array().unwrap().len(), 1);
    assert_eq!(queue[0]["claim_code_registered"], false);
    assert_eq!(queue[0]["key_fingerprint"].as_str().unwrap().len(), 95);
    assert_eq!(queue[0]["mqtt_topics"], "sl/SL-GW-0231/#");

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/admin/devices/{id}/approve"),
        true,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["approved_by"], "admin token");

    // Token: permissions confined to the device's own topics and video path.
    let (status, body) = call(&app, Method::POST, "/devices/token", false, gw.token_body()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["mqtt_username"], "sl:SL-GW-0231");
    let token = body["access_token"].as_str().unwrap();
    assert!(
        floor_identity::keys::verify(&db, token, ISSUER)
            .await
            .is_ok()
    );
    let c = claims_of(token);
    assert_eq!(c["token_use"], "device");
    assert_eq!(c["acl"][0]["topic"], "sl/SL-GW-0231/#");
    assert_eq!(
        c["mediamtx_permissions"][0]["path"],
        "~^sl/SL\\-GW\\-0231(/.*)?$"
    );
    let (_, d) = call(
        &app,
        Method::GET,
        &format!("/admin/devices/{id}"),
        true,
        json!(null),
    )
    .await;
    assert_eq!(d["token_count"], 1);
    assert_eq!(d["firmware_version"], "3.0.11");

    // Bad assertions: wrong audience, too long-lived, signed by another key.
    let wrong_aud = json!({ "assertion": gw.assertion("https://elsewhere/v1/devices/token", 120) });
    assert_eq!(
        call(&app, Method::POST, "/devices/token", false, wrong_aud)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let long = json!({ "assertion": gw.assertion(&format!("{ISSUER}/v1/devices/token"), 3600) });
    assert_eq!(
        call(&app, Method::POST, "/devices/token", false, long)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let impostor = Sim::new("sl", "SL-GW-0231", 9);
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/devices/token",
            false,
            impostor.token_body()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    // ...and an impostor can't re-claim an active device with its own key.
    let (status, _) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        impostor.claim(None),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // The real device re-claiming (e.g. after reboot) is a no-op.
    let (_, body) = call(&app, Method::POST, "/devices/claim", false, gw.claim(None)).await;
    assert_eq!(body["status"], "active");

    // Passed on by a product backend: the device may sign for the backend's own token URL,
    // and the backend gets tokens only for its own project's devices.
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        ISSUER,
    );
    let sac_aud = "https://sac.test/api/devices/token";
    let req = || floor::api::DeviceTokenRequest {
        assertion: gw.assertion(sac_aud, 120),
        firmware_version: None,
    };
    use floor_devices::protocol::{ForBackend, token as floor_token, token_for};
    let t = token_for(
        &identity,
        req(),
        Some(ForBackend {
            project: "sl",
            audience: Some(sac_aud),
        }),
    )
    .await
    .unwrap();
    assert_eq!(t.mqtt_username, "sl:SL-GW-0231");
    assert!(
        token_for(
            &identity,
            req(),
            Some(ForBackend {
                project: "other",
                audience: Some(sac_aud)
            }),
        )
        .await
        .is_err(),
        "another project's backend"
    );
    assert!(
        floor_token(&identity, req()).await.is_err(),
        "Floor's own endpoint wants Floor's audience"
    );
    assert!(
        token_for(
            &identity,
            req(),
            Some(ForBackend {
                project: "sl",
                audience: None
            })
        )
        .await
        .is_err(),
        "an audience the backend didn't name"
    );

    // Revoke: no more tokens.
    call(
        &app,
        Method::POST,
        &format!("/admin/devices/{id}/revoke"),
        true,
        json!(null),
    )
    .await;
    let (status, _) = call(&app, Method::POST, "/devices/token", false, gw.token_body()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn pre_registered_codes_auto_approve_once(db: PgPool) {
    let app = app(db.clone());
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sac".into(),
            name: "Smart Access Control".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects/sac/claim-codes",
        true,
        json!({ "count": 2, "label": "G-10 batch", "auto_approve": true }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let code = body["codes"][0].as_str().unwrap().to_lowercase();

    let gate = Sim::new("sac", "SAC-GATE-05", 3);
    let (_, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        gate.claim(Some(&code)),
    )
    .await;
    assert_eq!(body["status"], "active", "auto-approved: {body}");
    assert_eq!(body["org"], Value::Null, "no organization: {body}");
    let (status, _) = call(
        &app,
        Method::POST,
        "/devices/token",
        false,
        gate.token_body(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // A code made for an organization says so in the claim's answer, and again on a re-claim.
    sqlx::query(
        "INSERT INTO auth.orgs (id, project_id, slug, name, created_via)
         SELECT $1, id, 'acme', 'Acme', 'backend' FROM core.projects WHERE slug = 'sac'",
    )
    .bind(uuid::Uuid::now_v7())
    .execute(&db)
    .await
    .unwrap();
    let (status, body) = call(
        &app,
        Method::POST,
        "/projects/sac/claim-codes",
        true,
        json!({ "count": 1, "label": "Acme", "auto_approve": true, "org": "acme" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let acme_code = body["codes"][0].as_str().unwrap().to_owned();
    let acme = Sim::new("sac", "SAC-GATE-07", 5);
    let (_, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        acme.claim(Some(&acme_code)),
    )
    .await;
    assert_eq!(
        (body["status"].as_str(), body["org"].as_str()),
        (Some("active"), Some("acme")),
        "{body}"
    );
    let (_, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        acme.claim(None),
    )
    .await;
    assert_eq!(body["org"], "acme", "{body}");

    // Single use: a second device with the same code goes to review.
    let other = Sim::new("sac", "SAC-GATE-06", 4);
    let (_, body) = call(
        &app,
        Method::POST,
        "/devices/claim",
        false,
        other.claim(Some(&code)),
    )
    .await;
    assert_eq!(body["status"], "pending");

    let (_, codes) = call(
        &app,
        Method::GET,
        "/projects/sac/claim-codes",
        true,
        json!(null),
    )
    .await;
    let uses: Vec<i64> = codes
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["uses"].as_i64().unwrap())
        .collect();
    // One use of the G-10 code, one of Acme's.
    assert_eq!(uses.iter().sum::<i64>(), 2);

    // Claims are validated.
    let mut bad = gate.claim(None);
    bad["hardware_id"] = json!("bad/id");
    assert_eq!(
        call(&app, Method::POST, "/devices/claim", false, bad)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

/// A customer of team `org`, which owns `projects`, signed in: their console session token.
async fn customer(db: &PgPool, org: &str, projects: &[&str]) -> String {
    let org_id = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(org_id)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    let user_id = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, org_id, customer, team_role)
         VALUES ($1, $2, 'Owner', $3, true, 'owner')",
    )
    .bind(user_id)
    .bind(format!("owner@{org}.example.com"))
    .bind(org_id)
    .execute(db)
    .await
    .unwrap();
    let projects: Vec<String> = projects.iter().map(|p| p.to_string()).collect();
    sqlx::query("UPDATE core.projects SET org_id = $1 WHERE slug = ANY($2)")
        .bind(org_id)
        .bind(&projects)
        .execute(db)
        .await
        .unwrap();
    let mut conn = db.acquire().await.unwrap();
    floor_identity::sessions::create(
        &mut conn,
        user_id,
        floor_identity::sessions::Kind::Console,
        false,
        None,
    )
    .await
    .unwrap()
    .token
}

async fn call_as(
    app: &Router,
    method: Method,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn customers_see_only_their_teams_devices(db: PgPool) {
    let app = app(db.clone());
    for (slug, name) in [("sl", "Street Lights"), ("wt", "Water Tanks")] {
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: slug.into(),
                name: name.into(),
                hostnames: vec![],
            },
        )
        .await
        .unwrap();
    }
    let mut ids = Vec::new();
    for (i, sim) in [Sim::new("sl", "SL-1", 11), Sim::new("wt", "WT-1", 12)]
        .iter()
        .enumerate()
    {
        let (status, body) = call(
            &app,
            Method::POST,
            "/devices/claim",
            false,
            sim.claim(Some(&format!("code-{i}"))),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        ids.push(body["device_id"].as_str().unwrap().to_owned());
    }
    let (mine, theirs) = (&ids[0], &ids[1]);
    let maya = customer(&db, "lights", &["sl"]).await;

    // Their project's list, and nothing of another team's or Floor-wide.
    let (status, body) = call_as(
        &app,
        Method::GET,
        "/projects/sl/devices",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["id"], mine.as_str());
    let (status, _) = call_as(
        &app,
        Method::GET,
        "/projects/wt/devices",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in [
        "/admin/devices".to_owned(),
        format!("/admin/devices/{mine}"),
    ] {
        let (status, _) = call_as(&app, Method::GET, &path, &maya, json!(null)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }

    // Their own device, through its project.
    let (status, device) = call_as(
        &app,
        Method::GET,
        &format!("/projects/sl/devices/{mine}"),
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{device}");
    let (status, _) = call_as(
        &app,
        Method::GET,
        &format!("/projects/sl/devices/{mine}/connection"),
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call_as(
        &app,
        Method::PATCH,
        &format!("/projects/sl/devices/{mine}"),
        &maya,
        json!({ "name": "Gate 1" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Gate 1");
    let (status, body) = call_as(
        &app,
        Method::POST,
        &format!("/projects/sl/devices/{mine}/approve"),
        &maya,
        json!({ "fingerprint": device["key_fingerprint"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "active");

    // Named by its hardware id, as it is printed on the box, it is the same device.
    let (status, body) = call_as(
        &app,
        Method::GET,
        "/projects/sl/devices/SL-1",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], mine.as_str());
    let (status, body) = call_as(
        &app,
        Method::PATCH,
        "/projects/sl/devices/SL-1",
        &maya,
        json!({ "name": "Gate one" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Gate one");

    // Their fleet's online history counts the approved device; another team's is not theirs.
    let (status, body) = call_as(
        &app,
        Method::GET,
        "/projects/sl/fleet/online?hours=24",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["joined"], 1);
    assert_eq!(body["step"], 1800);
    assert!(body["points"].as_array().unwrap().len() >= 48, "{body}");
    let (status, _) = call_as(
        &app,
        Method::GET,
        "/projects/wt/fleet/online",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call_as(
        &app,
        Method::GET,
        "/projects/sl/fleet/online?hours=9000",
        &maya,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Another team's device: not found, whether named under their project or its own.
    for (method, path) in [
        (Method::GET, format!("/projects/sl/devices/{theirs}")),
        (
            Method::POST,
            format!("/projects/sl/devices/{theirs}/approve"),
        ),
        (
            Method::POST,
            format!("/projects/sl/devices/{theirs}/revoke"),
        ),
        (Method::DELETE, format!("/projects/sl/devices/{theirs}")),
        (Method::GET, format!("/projects/wt/devices/{theirs}")),
        (Method::GET, "/projects/sl/devices/WT-1".to_owned()),
        (Method::DELETE, "/projects/sl/devices/WT-1".to_owned()),
        (Method::GET, "/projects/wt/devices/WT-1".to_owned()),
        (
            Method::POST,
            format!("/projects/wt/devices/{theirs}/revoke"),
        ),
    ] {
        let (status, _) = call_as(&app, method.clone(), &path, &maya, json!(null)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let (_, body) = call(
        &app,
        Method::GET,
        &format!("/admin/devices/{theirs}"),
        true,
        json!(null),
    )
    .await;
    assert_eq!(body["status"], "pending");
}

/// A device picks its own hardware id when it claims. One that names itself after another's id
/// must not get what the console sends to that one.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_device_named_after_anothers_id_does_not_stand_in_for_it(db: PgPool) {
    let app = app(db.clone());
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let claim = async |body: Value| {
        let (status, body) = call(&app, Method::POST, "/devices/claim", false, body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["device_id"].as_str().unwrap().to_owned()
    };
    let real = claim(Sim::new("sl", "SL-1", 21).claim(None)).await;
    let mut odd = Sim::new("sl", "SL-2", 22).claim(None);
    odd["hardware_id"] = json!(real);
    let odd = claim(odd).await;

    let at = |id: &str| format!("/projects/sl/devices/{id}");
    let ask =
        async |method: Method, path: String| call(&app, method, &path, true, json!(null)).await;
    let (_, device) = ask(Method::GET, at(&real)).await;
    assert_eq!(device["hardware_id"], "SL-1", "{device}");
    let (status, body) = ask(Method::POST, format!("{}/revoke", at(&real))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ask(Method::GET, at(&odd)).await.1["status"], "pending");
    assert_eq!(ask(Method::GET, at(&real)).await.1["status"], "revoked");
    let (status, _) = ask(Method::DELETE, at(&real)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Its own id still finds it.
    let (_, device) = ask(Method::GET, at(&odd)).await;
    assert_eq!(device["id"], odd.as_str());
    assert_eq!(device["hardware_id"], real.as_str());
}

/// At a project's own address devices claim and sign in for that project only, and Floor notes
/// where, for Floor Connect.
#[sqlx::test(migrator = "MIGRATOR")]
async fn devices_sign_in_at_their_projects_address(db: PgPool) {
    use floor_core::ProjectAddress;
    use floor_core::addresses::project_at;
    for slug in ["sl", "wt"] {
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: slug.into(),
                name: slug.into(),
                hostnames: vec![format!("{slug}.floor-apps.test")],
            },
        )
        .await
        .unwrap();
    }
    assert_eq!(project_at(&db, "nobody.test").await.unwrap(), None);
    let at = project_at(&db, "sl.floor-apps.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(at.project, "sl");
    let floors = app(db.clone());
    // As floord's layer hands it on.
    let there = |at: &ProjectAddress| floors.clone().layer(axum::Extension(at.clone()));
    let sl = there(&at);
    let wt = there(
        &project_at(&db, "wt.floor-apps.test")
            .await
            .unwrap()
            .unwrap(),
    );

    let gw = Sim::new("sl", "SL-1", 7);
    let claim =
        async |app: &Router| call(app, Method::POST, "/devices/claim", false, gw.claim(None)).await;
    let (status, body) = claim(&wt).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = claim(&sl).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["device_id"].as_str().unwrap().to_owned();
    let approve = format!("/admin/devices/{id}/approve");
    call(&floors, Method::POST, &approve, true, Value::Null).await;

    let sign_in = async |app: &Router, aud: &str| {
        let body = json!({ "assertion": gw.assertion(&format!("{aud}/v1/devices/token"), 120) });
        call(app, Method::POST, "/devices/token", false, body)
            .await
            .0
    };
    let address = async || -> Option<String> {
        let path = format!("/admin/devices/{id}");
        let (_, body) = call(&floors, Method::GET, &path, true, Value::Null).await;
        body["address"].as_str().map(str::to_owned)
    };
    let (own, others) = ("https://sl.floor-apps.test", "https://wt.floor-apps.test");
    assert_eq!(sign_in(&sl, own).await, StatusCode::OK);
    assert_eq!(address().await.as_deref(), Some(own));
    // Refused, and nothing noted: another project's address, signed for either; another
    // project's audience at this one; the project's audience at Floor's own address.
    assert_eq!(sign_in(&wt, own).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sign_in(&wt, others).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sign_in(&wt, ISSUER).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sign_in(&sl, others).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sign_in(&floors, own).await, StatusCode::UNAUTHORIZED);
    assert_eq!(address().await.as_deref(), Some(own));
    // Floor's own address goes on working.
    assert_eq!(sign_in(&floors, ISSUER).await, StatusCode::OK);
    assert_eq!(address().await.as_deref(), Some(ISSUER));
}

/// A project from before Floor had a domain gets its address once it has devices.
#[sqlx::test(migrator = "MIGRATOR")]
async fn projects_with_devices_get_an_address(db: PgPool) {
    use floor_core::ProjectsDomain;
    let app = app(db.clone());
    for (slug, hostnames) in [
        ("sl", vec!["lights.example.com".to_owned()]),
        ("web", vec![]),
        ("app", vec![]),
        ("wt", vec![]),
        ("other", vec!["wt.usefloor.test".to_owned()]),
    ] {
        floor_core::projects::create(
            &db,
            CreateProject {
                slug: slug.into(),
                name: slug.into(),
                hostnames,
            },
        )
        .await
        .unwrap();
    }
    let domain =
        ProjectsDomain::new("usefloor.test", Some("app.usefloor.test"), None, true).unwrap();
    let give = async || floor_devices::addresses::give(&db, &domain).await.unwrap();
    assert!(give().await.is_empty(), "nobody has devices yet");
    // `app` is Floor's own name, and `wt`'s address is someone else's: they stay without.
    for (seed, project) in [(21, "sl"), (22, "app"), (23, "wt")] {
        let sim = Sim::new(project, "GW-1", seed);
        let (status, body) =
            call(&app, Method::POST, "/devices/claim", false, sim.claim(None)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    assert_eq!(give().await, ["sl.usefloor.test"]);
    assert!(give().await.is_empty());
    let hostnames = floor_core::projects::get(&db, "sl")
        .await
        .unwrap()
        .hostnames;
    assert_eq!(hostnames, ["lights.example.com", "sl.usefloor.test"]);

    // Floor moves to another domain: devices keep the address they have, and it's still known as
    // one Floor gave, also once the project's hostnames are edited.
    let next =
        ProjectsDomain::new("floor-apps.test", Some("app.usefloor.test"), None, false).unwrap();
    let given = floor_devices::addresses::give(&db, &next).await.unwrap();
    assert_eq!(given, ["sl.floor-apps.test", "wt.floor-apps.test"]);
    let change = floor::api::UpdateProject {
        hostnames: Some(vec![
            "sl.floor-apps.test".into(),
            "sl.usefloor.test".into(),
            "new.example.com".into(),
        ]),
        ..Default::default()
    };
    floor_core::projects::update(&db, "sl", change)
        .await
        .unwrap();
    let kept: Vec<(String, bool)> = sqlx::query_as(
        "SELECT h.hostname, h.from_floor FROM core.project_hostnames h
           JOIN core.projects p ON p.id = h.project_id WHERE p.slug = 'sl' ORDER BY 1",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let of = |host: &str, from_floor| (host.to_owned(), from_floor);
    assert_eq!(
        kept,
        [
            of("new.example.com", false),
            of("sl.floor-apps.test", true),
            of("sl.usefloor.test", true),
        ]
    );
}
