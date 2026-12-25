//! The device list of a large fleet against a real Postgres (`DATABASE_URL`): pages, filters,
//! counts and neighbours.

use std::collections::HashSet;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::{CreateProject, Device, DeviceNeighbors, DevicePage, FleetCounts};
use floor_core::{MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator};
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

fn app(db: PgPool) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(db, AdminToken::new(ADMIN), secrets, "http://floor.test");
    Router::new()
        .nest(
            "/admin",
            floor_devices::http::admin_router(identity.clone()),
        )
        .merge(floor_devices::http::operator_router(identity.clone()))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
}

async fn raw(app: &Router, uri: &str) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", format!("Bearer {ADMIN}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

async fn get<T: DeserializeOwned>(app: &Router, uri: &str) -> T {
    let (status, body) = raw(app, uri).await;
    let text = String::from_utf8_lossy(&body);
    assert_eq!(status, StatusCode::OK, "{uri}: {text}");
    serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{uri}: {e}: {text}"))
}

async fn refused(app: &Router, uri: &str) -> StatusCode {
    raw(app, uri).await.0
}

/// `n` devices `<prefix>-00001`…: every 10th offline (every 100th never heard from), every 50th
/// waiting, every 70th revoked; two firmware versions, two types, a third in the org `north`.
async fn fleet(db: &PgPool, slug: &str, prefix: &str, n: i32) {
    let project = floor_core::projects::create(
        db,
        CreateProject {
            slug: slug.into(),
            name: slug.into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO auth.orgs (id, project_id, slug, name) VALUES (gen_random_uuid(), $1, 'north', 'North')")
        .bind(project.id)
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO devices.devices (id, project_id, hardware_id, name, kind, status, public_key, labels,
                firmware_version, claimed_at, online, last_seen_at, org_id)
         SELECT gen_random_uuid(), $1, $2 || '-' || lpad(i::text, 5, '0'), 'Lamp ' || i,
                CASE WHEN i % 4 = 0 THEN 'gateway' ELSE 'lamp' END,
                CASE WHEN i % 50 = 0 THEN 'pending' WHEN i % 70 = 0 THEN 'revoked' ELSE 'active' END,
                decode(repeat('04', 65), 'hex'),
                jsonb_build_object('site', CASE WHEN i % 5 = 0 THEN 'Clifton 100%' ELSE 'Model Town' END, 'pole', i),
                CASE WHEN i % 3 = 0 THEN '1.4.1' ELSE '1.4.2' END,
                now() - interval '30 days' + make_interval(secs => i),
                i % 10 <> 0 AND i % 70 <> 0,
                CASE WHEN i % 50 <> 0 AND i % 110 <> 0 THEN now() - make_interval(mins => i) END,
                CASE WHEN i % 3 = 0 THEN (SELECT id FROM auth.orgs WHERE project_id = $1) END
         FROM generate_series(1, $3) i",
    )
    .bind(project.id)
    .bind(prefix)
    .bind(n)
    .execute(db)
    .await
    .unwrap();
}

/// Every page of `uri`, one after the other.
async fn pages(app: &Router, uri: &str) -> Vec<Device> {
    let mut all = Vec::new();
    let mut cursor = String::new();
    loop {
        let page: DevicePage = get(app, &format!("{uri}{cursor}")).await;
        all.extend(page.devices);
        match page.next {
            Some(next) => cursor = format!("&cursor={next}"),
            None => return all,
        }
    }
}

fn names(devices: &[Device]) -> Vec<&str> {
    devices.iter().map(|d| d.hardware_id.as_str()).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn pages_put_together_are_the_whole_list(db: PgPool) {
    fleet(&db, "sl", "SL", 1200).await;
    fleet(&db, "wt", "WT", 30).await;
    let app = app(db.clone());

    // Without a page size it answers as it did before pages: a plain list of all of them.
    let whole: Vec<Device> = get(&app, "/projects/sl/devices").await;
    assert_eq!(whole.len(), 1200);
    let waiting: Vec<Device> = get(&app, "/projects/sl/devices?status=pending").await;
    assert_eq!(waiting.len(), 24);

    for sort in ["id", "attention", "recent"] {
        let whole: Vec<Device> = get(&app, &format!("/projects/sl/devices?sort={sort}")).await;
        // 150 divides 1,200: the last page is full, and still the last.
        let paged = pages(&app, &format!("/projects/sl/devices?sort={sort}&limit=150")).await;
        assert_eq!(names(&paged), names(&whole), "{sort}");
        let unique: HashSet<_> = paged.iter().map(|d| d.id).collect();
        assert_eq!(unique.len(), 1200, "{sort}");
    }

    // Everyone's, for whoever runs Floor: both projects, one after the other.
    let everyone = pages(&app, "/admin/devices?limit=400").await;
    assert_eq!(everyone.len(), 1230);
    assert_eq!(everyone[1199].project, "sl");
    assert_eq!(everyone[1200].hardware_id, "WT-00001");
    let theirs: DevicePage = get(&app, "/admin/devices?project=wt&limit=5").await;
    assert_eq!(theirs.devices[0].hardware_id, "WT-00001");

    // A device that joins or goes on a page already read moves nobody on the next.
    let first: DevicePage = get(&app, "/projects/sl/devices?limit=10").await;
    sqlx::query("DELETE FROM devices.devices WHERE hardware_id = 'SL-00003'")
        .execute(&db)
        .await
        .unwrap();
    let uri = format!(
        "/projects/sl/devices?limit=2&cursor={}",
        first.next.unwrap()
    );
    let second: DevicePage = get(&app, &uri).await;
    assert_eq!(names(&second.devices), ["SL-00011", "SL-00012"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_needs_someone_comes_first(db: PgPool) {
    fleet(&db, "sl", "SL", 300).await;
    let app = app(db);
    let list: Vec<Device> = get(&app, "/projects/sl/devices?sort=attention").await;
    let state = |d: &Device| format!("{:?} {}", d.status, d.online);
    let mut states: Vec<String> = list.iter().map(state).collect();
    states.dedup();
    assert_eq!(
        states,
        [
            "Pending false",
            "Active false",
            "Active true",
            "Revoked false"
        ]
    );
    // Of the offline ones, those never heard from, then the longest gone.
    let offline: Vec<Device> = get(&app, "/projects/sl/devices?sort=attention&online=false").await;
    assert_eq!(
        names(&offline[..4]),
        ["SL-00110", "SL-00220", "SL-00290", "SL-00270"][..]
    );
    let recent: DevicePage = get(
        &app,
        "/projects/sl/devices?sort=recent&online=false&limit=2",
    )
    .await;
    assert_eq!(names(&recent.devices), ["SL-00010", "SL-00020"]);

    // A device's page steps through the same list, without those waiting to join.
    let n: DeviceNeighbors = get(&app, "/projects/sl/devices/SL-00220/neighbors").await;
    assert_eq!((n.at, n.total), (2, 294));
    assert_eq!(n.prev.unwrap().hardware_id, "SL-00110");
    assert_eq!(n.next.unwrap().hardware_id, "SL-00290");
    let n: DeviceNeighbors = get(&app, "/projects/sl/devices/SL-00110/neighbors").await;
    assert!(n.prev.is_none());
    let n: Option<DeviceNeighbors> = get(&app, "/projects/sl/devices/SL-00050/neighbors").await;
    assert_eq!(n, None);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn filters_and_counts_agree(db: PgPool) {
    fleet(&db, "sl", "SL", 1200).await;
    fleet(&db, "wt", "WT", 30).await;
    let app = app(db);

    let c: FleetCounts = get(&app, "/projects/sl/fleet/counts").await;
    assert_eq!(c.total, 1200);
    assert_eq!(c.online + c.offline + c.pending + c.revoked, 1200);
    assert_eq!(c.pending, 24);
    let all: Vec<_> = c
        .kinds
        .iter()
        .map(|k| (k.name.as_str(), k.devices))
        .collect();
    assert_eq!(all, [("lamp", 900), ("gateway", 300)]);
    assert_eq!(c.firmware[0].name, "1.4.2");
    assert_eq!(c.orgs[0].name, "north");
    assert_eq!(c.orgs[0].devices, 400);

    for filter in [
        "status=pending",
        "status=revoked",
        "online=true",
        "online=false",
        "org=north",
        "firmware=1.4.1",
        "kind=gateway",
        "search=clifton",
        "search=sl-0119",
        "search=100%25",
        "online=false&org=north&firmware=1.4.1&kind=gateway&search=lamp",
        "ids=SL-00001,SL-00002,nobody",
        "org=&search=&kind=",
    ] {
        let whole: Vec<Device> = get(&app, &format!("/projects/sl/devices?{filter}")).await;
        let paged = pages(&app, &format!("/projects/sl/devices?{filter}&limit=70")).await;
        let c: FleetCounts = get(&app, &format!("/projects/sl/fleet/counts?{filter}")).await;
        assert!(!whole.is_empty(), "{filter}");
        assert_eq!(whole.len(), paged.len(), "{filter}");
        assert_eq!(whole.len() as i64, c.total, "{filter}");
        assert!(whole.iter().all(|d| d.project == "sl"), "{filter}");
    }
    // A search takes `_` and `%` as they are, and looks at values, not at the labels' names.
    for nothing in [
        "search=SL_0001",
        "search=%25%25",
        "search=pole",
        "firmware=1.4",
        "ids=WT-00001",
    ] {
        let none: Vec<Device> = get(&app, &format!("/projects/sl/devices?{nothing}")).await;
        assert!(none.is_empty(), "{nothing}");
    }
    let one: Vec<Device> = get(&app, "/projects/sl/devices?ids=SL-00001").await;
    let by_id: Vec<Device> = get(&app, &format!("/projects/sl/devices?ids={}", one[0].id)).await;
    assert_eq!(by_id, one);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_wrong_question_is_refused(db: PgPool) {
    fleet(&db, "sl", "SL", 20).await;
    let app = app(db);
    let first: DevicePage = get(&app, "/projects/sl/devices?limit=5").await;
    let next = first.next.unwrap();
    let ids = vec!["x"; 101].join(",");
    for bad in [
        "limit=0".to_owned(),
        "limit=501".into(),
        "status=online".into(),
        "cursor=nonsense".into(),
        format!("sort=recent&cursor={next}"),
        format!("ids={ids}"),
    ] {
        let status = refused(&app, &format!("/projects/sl/devices?{bad}")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    for missing in [
        "/projects/sl/devices?org=south",
        "/projects/sl/fleet/counts?org=south",
        "/projects/no/devices?limit=5",
        "/projects/no/fleet/counts",
        "/projects/sl/devices/no/neighbors",
    ] {
        assert_eq!(
            refused(&app, missing).await,
            StatusCode::NOT_FOUND,
            "{missing}"
        );
    }
}
