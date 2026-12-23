//! Admin API tests against a real Postgres. Needs `DATABASE_URL` pointing at a server where
//! the user may create databases (`#[sqlx::test]` makes a fresh one per test), e.g. the dev
//! compose Postgres: `postgres://floor:floor@localhost:5432/floor`.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::{Extension, Router};
use floor::api::{ErrorBody, Project, SecretInfo};
use floor_core::{CoreState, MIGRATOR, ProjectsDomain, SecretBox, TeamScope, secrets};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

fn secret_box() -> SecretBox {
    // base64 of 32 x 0x07
    SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap()
}

fn app(db: PgPool) -> Router {
    floor_core::http::router(CoreState {
        db,
        secrets: secret_box(),
    })
}

/// A deploy that failed after its migrations puts the previous floord back: it starts on them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_older_floord_starts_on_a_newer_database(db: PgPool) {
    floor_core::migrate(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (99990101000001, 'from the next release', true, 'x', 1)",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(MIGRATOR.run(&db).await.is_err(), "sqlx alone refuses");
    floor_core::migrate(&db).await.unwrap();
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn project_lifecycle(db: PgPool) {
    let app = app(db);

    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(json!({
            "slug": "sl",
            "name": "Street Lights",
            "hostnames": ["Street-Lights.example.com.", "street-lights.example.com"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let created: Project = serde_json::from_value(body).unwrap();
    assert_eq!(created.slug, "sl");
    assert_eq!(created.hostnames, vec!["street-lights.example.com"]);

    let (status, body) = call(&app, Method::GET, "/projects", None).await;
    assert_eq!(status, StatusCode::OK);
    let all: Vec<Project> = serde_json::from_value(body).unwrap();
    assert_eq!(all, vec![created.clone()]);

    let (status, body) = call(
        &app,
        Method::PATCH,
        "/projects/sl",
        Some(json!({ "name": "Smart Street Lights", "hostnames": ["sl.example.com"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let updated: Project = serde_json::from_value(body).unwrap();
    assert_eq!(updated.name, "Smart Street Lights");
    assert_eq!(updated.hostnames, vec!["sl.example.com"]);
    assert!(updated.updated_at >= created.updated_at);
    assert_eq!(updated.color, None);

    // A colour is set, kept when other fields change, refused when it isn't #rrggbb, and
    // cleared with "".
    let patch = |body| call(&app, Method::PATCH, "/projects/sl", Some(body));
    let (status, body) = patch(json!({ "color": "#DC6803" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["color"], "#dc6803");
    let (_, body) = patch(json!({ "name": "Street lights" })).await;
    assert_eq!(body["color"], "#dc6803");
    let (status, _) = patch(json!({ "color": "orange" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, body) = patch(json!({ "color": "" })).await;
    assert_eq!(body["color"], Value::Null);

    // An environment is a project of its own under it, at staging.<each address>.
    let env = |body| call(&app, Method::POST, "/projects/sl/environments", Some(body));
    let (status, body) = env(json!({ "name": "Staging" })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let staging: Project = serde_json::from_value(body).unwrap();
    assert_eq!(staging.slug, "sl-staging");
    assert_eq!(staging.parent.as_deref(), Some("sl"));
    assert_eq!(staging.environment, "staging");
    assert_eq!(staging.name, "Street lights");
    assert_eq!(staging.hostnames, vec!["staging.sl.example.com"]);
    let (status, _) = env(json!({ "name": "staging" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "one staging per project");
    let (status, _) = env(json!({ "name": "production" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects/sl-staging/environments",
        Some(json!({ "name": "qa" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no environments of environments"
    );
    let (status, _) = call(&app, Method::DELETE, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "its environments go first");
    let (status, _) = call(&app, Method::DELETE, "/projects/sl-staging", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = call(&app, Method::DELETE, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, Method::GET, "/projects/sl", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let err: ErrorBody = serde_json::from_value(body).unwrap();
    assert_eq!(err.error.code, "not_found");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn conflicts_and_validation(db: PgPool) {
    let app = app(db);
    let create = |slug: &str, host: &str| json!({ "slug": slug, "name": "X", "hostnames": [host] });

    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("sac", "a.example.com")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("sac", "b.example.com")),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Hostname already routed to `sac`; the failed insert must not leave a half-made project.
    let (status, _) = call(
        &app,
        Method::POST,
        "/projects",
        Some(create("stc", "a.example.com")),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::GET, "/projects/stc", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for bad in [create("S", "c.example.com"), create("ok", "not a host")] {
        let (status, body) = call(&app, Method::POST, "/projects", Some(bad)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn secrets_are_write_only_and_versioned(db: PgPool) {
    let app = app(db.clone());
    call(
        &app,
        Method::POST,
        "/projects",
        Some(json!({ "slug": "sac", "name": "SAC" })),
    )
    .await;

    let (status, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/OPENWA_API_KEY",
        Some(json!({ "value": "first" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert_eq!(info.version, 1);

    let (_, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/OPENWA_API_KEY",
        Some(json!({ "value": "second" })),
    )
    .await;
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert_eq!(info.version, 2);

    let (status, body) = call(&app, Method::GET, "/projects/sac/secrets", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.to_string().contains("second"),
        "list must never return values"
    );
    let list: Vec<SecretInfo> = serde_json::from_value(body).unwrap();
    assert_eq!(list.len(), 1);

    // Stored encrypted, readable only through `reveal`.
    let raw: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM core.secrets")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!raw.windows(6).any(|w| w == b"second"));
    let project_id = floor_core::projects::id_for_slug(&db, "sac").await.unwrap();
    let value = secrets::reveal(&db, &secret_box(), project_id, "OPENWA_API_KEY")
        .await
        .unwrap();
    assert_eq!(value.as_deref(), Some("second"));

    let (status, _) = call(
        &app,
        Method::DELETE,
        "/projects/sac/secrets/OPENWA_API_KEY",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/projects/sac/secrets/OPENWA_API_KEY",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/lowercase",
        Some(json!({ "value": "x" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn app_values_can_be_plain_and_stay_secret_by_default(db: PgPool) {
    let app = app(db.clone());
    call(
        &app,
        Method::POST,
        "/projects",
        Some(json!({ "slug": "sac", "name": "SAC" })),
    )
    .await;
    let project_id = floor_core::projects::id_for_slug(&db, "sac").await.unwrap();

    // A value stored before plain values existed, written without the new column: still secret.
    let sealed = secret_box()
        .seal(project_id, "OLD_KEY", b"old-secret")
        .unwrap();
    sqlx::query(
        "INSERT INTO core.secrets (project_id, name, key_id, ciphertext) VALUES ($1, $2, $3, $4)",
    )
    .bind(project_id)
    .bind("OLD_KEY")
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .execute(&db)
    .await
    .unwrap();

    // Plain: shown in the response and the list, and read at runtime like a secret.
    let (status, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/WHATSAPP_REPLIES",
        Some(json!({ "value": "on", "secret": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert!(!info.secret);
    assert_eq!(info.value.as_deref(), Some("on"));
    // Plain values are sealed at rest too.
    let raw: Vec<u8> =
        sqlx::query_scalar("SELECT ciphertext FROM core.secrets WHERE name = 'WHATSAPP_REPLIES'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_ne!(raw, b"on");
    let v = secrets::reveal(&db, &secret_box(), project_id, "WHATSAPP_REPLIES")
        .await
        .unwrap();
    assert_eq!(v.as_deref(), Some("on"));

    // Left out, `secret` means secret.
    let (_, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/SMTP_PASSWORD",
        Some(json!({ "value": "hunter2" })),
    )
    .await;
    let info: SecretInfo = serde_json::from_value(body.clone()).unwrap();
    assert!(info.secret);
    assert!(!body.to_string().contains("hunter2"), "{body}");

    let (_, body) = call(&app, Method::GET, "/projects/sac/secrets", None).await;
    let text = body.to_string();
    assert!(
        !text.contains("hunter2") && !text.contains("old-secret"),
        "{text}"
    );
    let list: Vec<SecretInfo> = serde_json::from_value(body).unwrap();
    let kinds: Vec<(&str, bool, Option<&str>)> = list
        .iter()
        .map(|s| (s.name.as_str(), s.secret, s.value.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("OLD_KEY", true, None),
            ("SMTP_PASSWORD", true, None),
            ("WHATSAPP_REPLIES", false, Some("on")),
        ]
    );

    // Turning a plain value secret hides it from then on; the version still counts up.
    let (_, body) = call(
        &app,
        Method::PUT,
        "/projects/sac/secrets/WHATSAPP_REPLIES",
        Some(json!({ "value": "off", "secret": true })),
    )
    .await;
    let info: SecretInfo = serde_json::from_value(body).unwrap();
    assert_eq!((info.secret, info.version, info.value), (true, 2, None));
    let (_, body) = call(&app, Method::GET, "/projects/sac/secrets", None).await;
    assert!(!body.to_string().contains("off"), "{body}");
    let v = secrets::reveal(&db, &secret_box(), project_id, "WHATSAPP_REPLIES")
        .await
        .unwrap();
    assert_eq!(v.as_deref(), Some("off"));
}

/// Projects on the domain Floor itself is under: nobody's project answers at Floor's address, not
/// even one a super admin made with that name.
#[sqlx::test(migrator = "MIGRATOR")]
async fn projects_beside_floor_leave_its_address_alone(db: PgPool) {
    let (public, admin) = (Some("portal.floor.test"), Some("app.floor.test"));
    let domain = ProjectsDomain::new("floor.test", public, admin, true).unwrap();
    let floors = app(db.clone()).layer(Extension(domain));
    let org: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO identity.orgs (id, slug, name) VALUES (gen_random_uuid(), 'acme', 'Acme')
         RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let theirs = floors
        .clone()
        .layer(Extension(TeamScope { org_id: Some(org) }));
    let make = |app: &Router, slug: &str| {
        let (app, body) = (app.clone(), json!({ "slug": slug, "name": slug }));
        async move { call(&app, Method::POST, "/projects", Some(body)).await }
    };

    let (status, p) = make(&theirs, "gate").await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(p["hostnames"], json!(["gate.floor.test"]));
    for slug in ["portal", "app"] {
        let (status, _) = make(&theirs, slug).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{slug}");
        let (status, p) = make(&floors, slug).await;
        assert_eq!(status, StatusCode::CREATED, "{p}");
        assert_eq!(p["hostnames"], json!([]), "{slug}");
    }
}

/// Where Floor has a domain for projects, each answers at an address of its own from the start,
/// and a customer can't take another name on it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn projects_get_an_address_of_their_own(db: PgPool) {
    let domain = ProjectsDomain::new("floor-apps.test", Some("floor.test"), None, false).unwrap();
    let floors = app(db.clone()).layer(Extension(domain));
    let org: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO identity.orgs (id, slug, name) VALUES (gen_random_uuid(), 'acme', 'Acme')
         RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let theirs = floors
        .clone()
        .layer(Extension(TeamScope { org_id: Some(org) }));
    let make = |app: &Router, body: Value| {
        let app = app.clone();
        async move { call(&app, Method::POST, "/projects", Some(body)).await }
    };

    let (status, p) = make(&theirs, json!({ "slug": "gate", "name": "Gate" })).await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(p["hostnames"], json!(["gate.floor-apps.test"]));
    // An environment has its own beside it, not under it: one certificate covers both.
    let (status, p) = call(
        &theirs,
        Method::POST,
        "/projects/gate/environments",
        Some(json!({ "name": "staging" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(p["hostnames"], json!(["gate-staging.floor-apps.test"]));

    // Names that would pass for Floor's, and anybody else's address, are refused.
    for slug in ["login", "xn--pple-43d"] {
        let (status, _) = make(&theirs, json!({ "slug": slug, "name": "x" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{slug}");
    }
    let patch = |hostnames: Value| {
        let body = json!({ "hostnames": hostnames });
        call(&theirs, Method::PATCH, "/projects/gate", Some(body))
    };
    for taken in ["bank.floor-apps.test", "gate.example.com"] {
        let (status, _) = patch(json!([taken])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{taken}");
    }
    // They may drop the address and take it back.
    let (status, p) = patch(json!([])).await;
    assert_eq!((status, &p["hostnames"]), (StatusCode::OK, &json!([])));
    let (status, p) = patch(json!(["Gate.floor-apps.test"])).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["hostnames"], json!(["gate.floor-apps.test"]));

    // Floor's own admins say which hostnames a project has, or take the default. An
    // environment follows each hostname of its project, and has its own address too.
    let (_, p) = make(
        &floors,
        json!({ "slug": "sac", "name": "SAC", "hostnames": ["sac.example.com"] }),
    )
    .await;
    assert_eq!(p["hostnames"], json!(["sac.example.com"]));
    let (_, p) = call(
        &floors,
        Method::POST,
        "/projects/sac/environments",
        Some(json!({ "name": "staging" })),
    )
    .await;
    assert_eq!(
        p["hostnames"],
        json!(["sac-staging.floor-apps.test", "staging.sac.example.com"])
    );
    // Without a domain a project starts with none, as before.
    let (_, p) = make(&app(db), json!({ "slug": "plain", "name": "Plain" })).await;
    assert_eq!(p["hostnames"], json!([]));
}

/// What a deleted project leaves behind (files, retained messages, logs) goes by its slug, so
/// only the team that had the slug gets it back.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_projects_slug_stays_with_its_team(db: PgPool) {
    use floor::api::{CreateEnvironment, CreateProject};
    use floor_core::projects;
    use uuid::Uuid;

    let mut teams = Vec::new();
    for slug in ["kestrel", "heron"] {
        let id = Uuid::now_v7();
        sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
            .bind(id)
            .bind(slug)
            .execute(&db)
            .await
            .unwrap();
        teams.push(id);
    }
    let (kestrel, heron) = (teams[0], teams[1]);
    let new = |slug: &str| CreateProject {
        slug: slug.into(),
        name: "Meters".into(),
        hostnames: vec![],
    };
    let env = || serde_json::from_value::<CreateEnvironment>(json!({ "name": "staging" })).unwrap();
    let conflict = |r: floor_core::Result<Project>| matches!(r, Err(floor_core::Error::Conflict(m)) if m.contains("deleted"));

    for slug in ["meters", "pumps-staging"] {
        projects::create_for(&db, new(slug), Some(kestrel))
            .await
            .unwrap();
        projects::delete(&db, slug).await.unwrap();
    }
    assert!(conflict(
        projects::create_for(&db, new("meters"), Some(heron)).await
    ));
    assert!(conflict(projects::create(&db, new("meters")).await));
    // An environment takes a slug of its own: the same holds.
    projects::create_for(&db, new("pumps"), Some(heron))
        .await
        .unwrap();
    assert!(conflict(
        projects::create_environment(&db, "pumps", env(), None).await
    ));

    // Its own team takes it back once what's left of it is cleared, and may delete it again.
    let e = projects::create_for(&db, new("meters"), Some(kestrel)).await;
    assert!(
        matches!(&e, Err(floor_core::Error::Conflict(m)) if m.contains("try again")),
        "{e:?}"
    );
    for d in projects::leftovers(&db).await.unwrap() {
        projects::cleaned(&db, &d).await.unwrap();
    }
    projects::create_for(&db, new("meters"), Some(kestrel))
        .await
        .unwrap();
    projects::delete(&db, "meters").await.unwrap();
    // Any other name is free.
    projects::create_for(&db, new("meters2"), Some(heron))
        .await
        .unwrap();
    // Deleting what isn't there retires nothing.
    assert!(projects::delete(&db, "nope").await.is_err());
    projects::create_for(&db, new("nope"), Some(heron))
        .await
        .unwrap();
}

/// What floord has to clear after a deletion, when, and that it never clears a project in use.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_project_is_cleared_twice(db: PgPool) {
    use floor::api::CreateProject;
    use floor_core::projects::{self, Leftovers};
    use uuid::Uuid;

    let make = async || {
        let input = CreateProject {
            slug: "meters".into(),
            name: "Meters".into(),
            hostnames: vec![],
        };
        projects::create(&db, input).await.map(|p| p.id)
    };
    let sql = async |q: &'static str| sqlx::query(q).execute(&db).await.unwrap().rows_affected();
    let id = make().await.unwrap();
    assert_eq!(projects::leftovers(&db).await.unwrap(), []);

    // An app that was deployed twice, a site (its files go by the project's name), an upload
    // that wasn't finished, and an upload link that works for two more days.
    let mut apps = Vec::new();
    for (name, kind, times) in [("api", "app", 2), ("web", "site", 1)] {
        let target = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO deploys.targets (id, project_id, name, kind) VALUES ($1, $2, $3, $4)",
        )
        .bind(target)
        .bind(id)
        .bind(name)
        .bind(kind)
        .execute(&db)
        .await
        .unwrap();
        for _ in 0..times {
            let deployment = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO deploys.deployments (id, target_id, environment, status, created_by)
                 VALUES ($1, $2, 'production', 'ready', 'test')",
            )
            .bind(deployment)
            .bind(target)
            .execute(&db)
            .await
            .unwrap();
            if kind == "app" {
                apps.push(deployment);
            }
        }
    }
    sql(
        "INSERT INTO data.blob_uploads (upload_id, project_id, key, size, part_size)
         SELECT 'up-1', id, 'clips/a.mp4', 10, 10 FROM core.projects",
    )
    .await;
    sql(
        "INSERT INTO data.blob_reservations (project_id, size, expires_at)
         SELECT id, 10, now() + interval '2 days' FROM core.projects",
    )
    .await;

    projects::delete(&db, "meters").await.unwrap();
    let due = projects::leftovers(&db).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].slug.as_str(), due[0].again), ("meters", false));
    let mut left = due[0].leftovers.clone();
    left.apps.sort();
    let uploads = vec![("up-1".to_owned(), "clips/a.mp4".to_owned())];
    assert_eq!(left, Leftovers { apps, uploads });
    // Until it's cleared it's handed out again, and nobody has the name.
    assert_eq!(projects::leftovers(&db).await.unwrap(), due);
    assert!(make().await.is_err());

    projects::cleaned(&db, &due[0]).await.unwrap();
    assert_eq!(projects::leftovers(&db).await.unwrap(), []);

    // Once more when the last link has run out, not after an hour.
    let soon =
        "SELECT 1 FROM core.retired_slugs WHERE clean_again_at < now() + interval '47 hours'";
    assert_eq!(sql(soon).await, 0);
    let late = "UPDATE core.retired_slugs SET clean_again_at = now() - interval '1 minute'";
    sql(late).await;
    let again = projects::leftovers(&db).await.unwrap();
    assert!(again[0].again);
    assert_eq!(again[0].leftovers, due[0].leftovers);
    assert!(make().await.is_err(), "held back while it's cleared again");
    projects::cleaned(&db, &again[0]).await.unwrap();
    assert_eq!(projects::leftovers(&db).await.unwrap(), []);

    // A name in use is never cleared: not the second time, and not when an older floord, which
    // didn't hold names back, let someone have it.
    make().await.unwrap();
    projects::delete(&db, "meters").await.unwrap();
    let due = projects::leftovers(&db).await.unwrap();
    projects::cleaned(&db, &due[0]).await.unwrap();
    make().await.unwrap();
    sql(late).await;
    assert_eq!(projects::leftovers(&db).await.unwrap(), []);
    sql("UPDATE core.retired_slugs SET cleaned_at = NULL").await;
    assert_eq!(projects::leftovers(&db).await.unwrap(), []);
}
