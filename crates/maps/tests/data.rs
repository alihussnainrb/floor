//! Moving in from mapsd, live values from devices, and switching map data versions, against a
//! real Postgres (`DATABASE_URL`) and, for versions fetched from blob storage, S3 (`S3_*`).

use std::path::Path;
use std::time::Duration;

use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox};
use floor_data::blob::BlobConfig;
use floor_identity::{AdminToken, IdentityState};
use floor_maps::access::Caller;
use floor_maps::{MapsConfig, MapsState};
use serde_json::json;
use sqlx::PgPool;
use sqlx::postgres::PgConnectOptions;

const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn identity(db: &PgPool) -> IdentityState {
    IdentityState::new(
        db.clone(),
        AdminToken::new("test-admin-token-test-admin-token-0000"),
        SecretBox::from_base64(KEY).unwrap(),
        "http://floor.test",
    )
}

/// mapsd's tables (inlights-maps internal/db/migrations), in their own schema.
const MAPSD: &str = r#"
CREATE SCHEMA mapsd;
CREATE TABLE mapsd.products (id text PRIMARY KEY, name text NOT NULL, created_at timestamptz NOT NULL DEFAULT now());
CREATE TABLE mapsd.keys (
    id uuid PRIMARY KEY, product_id text NOT NULL, name text NOT NULL, kind text NOT NULL,
    prefix text NOT NULL, hash bytea NOT NULL, origins text[] NOT NULL DEFAULT '{}',
    allow_no_origin boolean NOT NULL DEFAULT false, rpm integer NOT NULL, created_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(), stops_at timestamptz, last_used_at timestamptz);
CREATE TABLE mapsd.layers (
    id text PRIMARY KEY, owner_product text NOT NULL, name text NOT NULL, geometry_type text NOT NULL,
    visibility text NOT NULL DEFAULT 'shared', public_fields text[] NOT NULL DEFAULT '{}',
    style jsonb NOT NULL DEFAULT '{}', created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(), last_sync_at timestamptz);
CREATE TABLE mapsd.features (
    layer_id text NOT NULL, external_id text NOT NULL, geom geometry(Geometry, 4326) NOT NULL,
    name text NOT NULL DEFAULT '', kind text NOT NULL DEFAULT '', properties jsonb NOT NULL DEFAULT '{}',
    status text NOT NULL DEFAULT '', status_detail text NOT NULL DEFAULT '', status_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz, live jsonb, live_at timestamptz, PRIMARY KEY (layer_id, external_id));
CREATE TABLE mapsd.feature_events (id bigserial PRIMARY KEY, layer_id text NOT NULL,
    external_id text NOT NULL, at timestamptz NOT NULL DEFAULT now(), text text NOT NULL);
CREATE TABLE mapsd.usage_daily (key_id uuid NOT NULL, day date NOT NULL, class text NOT NULL,
    count bigint NOT NULL DEFAULT 0, errors bigint NOT NULL DEFAULT 0, limited bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (key_id, day, class));

INSERT INTO mapsd.products (id, name) VALUES ('maps', 'Inlights Maps'), ('traffic', 'Smart Traffic'), ('safer', 'Safer');
INSERT INTO mapsd.keys (id, product_id, name, kind, prefix, hash, origins, rpm, created_by) VALUES
    ('0193a1b2-0000-7000-8000-000000000001', 'traffic', 'portal', 'browser', 'ilm_b_AbCd…',
     sha256('ilm_b_AbCdEfGhIjKlMnOpQrStUvWxYz012345'::bytea), '{https://*.inlights.ai}', 3000, 'ali');
INSERT INTO mapsd.layers (id, owner_product, name, geometry_type, style) VALUES
    ('traffic.junctions', 'traffic', 'Junctions', 'point', '{"icon": "junction", "minzoom": 12, "draw": "pie"}');
INSERT INTO mapsd.features (layer_id, external_id, geom, name, status, live, live_at) VALUES
    ('traffic.junctions', 'J1', ST_SetSRID(ST_MakePoint(73.06, 33.70), 4326), 'Zero Point', 'online',
     '{"aspect": "green"}', now()),
    ('traffic.junctions', 'J2', ST_SetSRID(ST_MakePoint(73.10, 33.65), 4326), 'Faizabad', 'offline', NULL, NULL);
INSERT INTO mapsd.feature_events (layer_id, external_id, text) VALUES ('traffic.junctions', 'J1', 'Added');
INSERT INTO mapsd.usage_daily (key_id, day, class, count) VALUES
    ('0193a1b2-0000-7000-8000-000000000001', current_date, 'tiles', 1200);
"#;

#[sqlx::test(migrator = "MIGRATOR")]
async fn moving_in_from_mapsd(db: PgPool) {
    sqlx::raw_sql(MAPSD).execute(&db).await.unwrap();
    let opts: PgConnectOptions = (*db.connect_options())
        .clone()
        .options([("search_path", "mapsd,public")]);
    let mapsd = PgPool::connect_with(opts).await.unwrap();

    let r = floor_maps::import::from_mapsd(&db, &mapsd).await.unwrap();
    assert_eq!(
        (r.keys, r.layers, r.things, r.events, r.usage),
        (1, 1, 2, 1, 1)
    );
    // Again: nothing doubles, and what changed on Floor since stays.
    sqlx::query("UPDATE maps.features SET name = 'Zero Point (new)', updated_at = now() + interval '1 minute' WHERE external_id = 'J1'")
        .execute(&db)
        .await
        .unwrap();
    let r = floor_maps::import::from_mapsd(&db, &mapsd).await.unwrap();
    assert_eq!(r.events, 0);
    let name: String =
        sqlx::query_scalar("SELECT name FROM maps.features WHERE external_id = 'J1'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(name, "Zero Point (new)");

    // The product's key works as before.
    let maps = MapsState::new(db.clone(), identity(&db), MapsConfig::default());
    maps.start().await.unwrap();
    let key = maps
        .keys
        .lookup(
            "ilm_b_AbCdEfGhIjKlMnOpQrStUvWxYz012345",
            time::OffsetDateTime::now_utc(),
        )
        .expect("the imported key");
    assert_eq!((key.owner.as_str(), key.rpm), ("traffic", 3000));
    let fs = maps
        .features(&Caller::Key(key), floor_maps::service::Query::default())
        .await
        .unwrap();
    assert_eq!(fs.len(), 2);
    assert_eq!(
        serde_json::to_value(&fs[0]).unwrap()["properties"]["live"],
        json!({"aspect": "green"})
    );
    let owners: Vec<String> = maps.owners.all().into_iter().map(|o| o.id).collect();
    assert!(owners.contains(&"safer".to_owned()));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn devices_send_live_values_over_mqtt(db: PgPool) {
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: "stc".into(),
            name: "Smart Traffic".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "UPDATE maps.owners SET project_id = (SELECT id FROM core.projects WHERE slug = 'stc') WHERE id = 'traffic';
         INSERT INTO maps.layers (id, owner, name, geometry_type) VALUES ('traffic.signals', 'traffic', 'Signals', 'point');
         INSERT INTO maps.features (layer_id, external_id, geom) VALUES ('traffic.signals', 'S1', ST_SetSRID(ST_MakePoint(73, 33), 4326));",
    )
    .execute(&db)
    .await
    .unwrap();
    let maps = MapsState::new(db.clone(), identity(&db), MapsConfig::default());
    maps.start().await.unwrap();
    let live = || async {
        sqlx::query_scalar::<_, Option<serde_json::Value>>(
            "SELECT live FROM maps.features WHERE external_id = 'S1'",
        )
        .fetch_one(&db)
        .await
        .unwrap()
    };
    let payload =
        json!({"layer": "traffic.signals", "features": {"S1": {"aspect": "red"}}}).to_string();
    // Another project's device is not heard.
    maps.on_device_live("other".into(), "dev-1".into(), payload.clone().into_bytes());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(live().await, None);
    maps.on_device_live("stc".into(), "ctl-7".into(), payload.into_bytes());
    for _ in 0..50 {
        if live().await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(live().await, Some(json!({"aspect": "red"})));
}

fn version(dir: &Path, v: &str) {
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(
        dir.join("assets/style.json"),
        r#"{"version":8,"sources":{},"layers":[]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("area.json"), json!({"version": v}).to_string()).unwrap();
}

async fn wait_done(maps: &MapsState) -> floor_maps::versions::Switching {
    for _ in 0..200 {
        let s = maps.switching.lock().unwrap().clone().unwrap();
        if s.finished_at.is_some() {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the switch did not finish");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn switching_map_data_versions(db: PgPool) {
    let dir = std::env::temp_dir().join(format!("floor-maps-d-{}", uuid::Uuid::now_v7().simple()));
    for v in ["2026-09-01", "2026-10-01", "2026-11-01"] {
        version(&dir.join(v), v);
    }
    let s3 = [
        "S3_ENDPOINT",
        "S3_REGION",
        "S3_BUCKET",
        "S3_ACCESS_KEY_ID",
        "S3_SECRET_ACCESS_KEY",
    ]
    .map(|k| std::env::var(k).ok());
    let blob = if s3.iter().all(Option::is_some) {
        let s3 = s3.map(Option::unwrap);
        let url = std::env::var("DATABASE_URL").unwrap();
        Some(
            floor_data::DataState::new(
                db.clone(),
                SecretBox::from_base64(KEY).unwrap(),
                floor_data::DataConfig {
                    postgres_url: &url,
                    postgres_host: None,
                    valkey_url: None,
                    valkey_host: None,
                    blob: Some(BlobConfig {
                        endpoint: &s3[0],
                        public_endpoint: None,
                        region: &s3[1],
                        bucket: &s3[2],
                        access_key_id: &s3[3],
                        secret_access_key: &s3[4],
                        path_style: true,
                        provider: "test",
                    }),
                    backup_repository: None,
                },
            )
            .unwrap(),
        )
    } else {
        eprintln!("S3_* not set: only switching between versions already on disk");
        None
    };
    let project = format!("m{}", &uuid::Uuid::now_v7().simple().to_string()[20..]);
    floor_core::projects::create(
        &db,
        CreateProject {
            slug: project.clone(),
            name: "Maps data".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let mut maps = MapsState::new(
        db.clone(),
        identity(&db),
        MapsConfig {
            data_dir: Some(dir.clone()),
            data_project: Some(project.clone()),
            ..MapsConfig::default()
        },
    );
    if let Some(b) = &blob {
        maps = maps.with_blob(b.clone());
    }
    maps.start().await.unwrap();

    maps.use_version("2026-10-01").await.unwrap();
    assert_eq!(wait_done(&maps).await.stage, "done");
    assert_eq!(
        maps.data.current().await.unwrap().area.version,
        "2026-10-01"
    );
    maps.use_version("2026-11-01").await.unwrap();
    assert_eq!(wait_done(&maps).await.stage, "done");
    assert_eq!(
        maps.data.current().await.unwrap().area.version,
        "2026-11-01"
    );
    let l = maps.versions().await.unwrap();
    assert_eq!(l.current.as_deref(), Some("2026-11-01"));
    // The previous version stays for a rollback; older ones go.
    assert_eq!(l.local, ["2026-11-01", "2026-10-01"]);
    assert!(maps.use_version("../etc").await.is_err());

    if let Some(b) = &blob {
        // A new version, as the monthly build uploads it.
        let staged =
            std::env::temp_dir().join(format!("floor-maps-s-{}", uuid::Uuid::now_v7().simple()));
        version(&staged, "2026-12-01");
        let mut tar = tar::Builder::new(Vec::new());
        tar.append_dir_all(".", &staged).unwrap();
        let body = tar.into_inner().unwrap();
        floor_data::blob::put_bytes(
            b,
            &project,
            "maps-data/2026-12-01.tar",
            body,
            "application/x-tar",
        )
        .await
        .unwrap();
        let l = maps.versions().await.unwrap();
        assert_eq!(l.stored[0].version, "2026-12-01");
        maps.use_version("2026-12-01").await.unwrap();
        let done = wait_done(&maps).await;
        assert_eq!(done.stage, "done", "{:?}", done.error);
        assert!(done.bytes > 0);
        assert_eq!(
            maps.data.current().await.unwrap().area.version,
            "2026-12-01"
        );
        assert_eq!(
            maps.versions().await.unwrap().local,
            ["2026-12-01", "2026-11-01"]
        );
        floor_data::blob::delete_prefix(b, &project, "maps-data/")
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&staged);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
