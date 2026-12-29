//! What's left of a deleted project's apps, against a real Postgres (`DATABASE_URL`): they stop,
//! and their files go. Apps run as child processes here; the systemd side is the same calls.
#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use floor::api::CreateProject;
use floor_core::{MIGRATOR, SecretBox, projects};
use floor_deploys::{DeploysConfig, DeploysState};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// A project with one app that serves, its files where a deploy puts them.
async fn project_with_app(db: &PgPool, slug: &str, port: u16, apps: &Path) -> Uuid {
    let input = CreateProject {
        slug: slug.into(),
        name: slug.into(),
        hostnames: vec![],
    };
    let project = projects::create(db, input).await.unwrap().id;
    let (target, id) = (Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO deploys.targets (id, project_id, name, kind) VALUES ($1, $2, 'api', 'app')",
    )
    .bind(target)
    .bind(project)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO deploys.deployments (id, target_id, environment, status, created_by, artifact)
         VALUES ($1, $2, 'production', 'ready', 'test', $3)",
    )
    .bind(id)
    .bind(target)
    .bind(json!({ "port": port }))
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO deploys.active (target_id, environment, deployment_id, hostname)
         VALUES ($1, 'production', $2, '')",
    )
    .bind(target)
    .bind(id)
    .execute(db)
    .await
    .unwrap();
    let name = floor_core::unit_instance(id);
    std::fs::create_dir(apps.join(&name)).unwrap();
    let run = "echo $$ > pid\nexec sleep 1000\n";
    std::fs::write(apps.join(&name).join(".floor-run"), run).unwrap();
    std::fs::write(
        apps.join(format!("{name}.env")),
        "DB_PASSWORD=\"hunter2\"\n",
    )
    .unwrap();
    id
}

/// The app's process, once it runs.
async fn process(apps: &Path, id: Uuid) -> std::path::PathBuf {
    let file = apps.join(floor_core::unit_instance(id)).join("pid");
    for _ in 0..200 {
        if let Ok(pid) = std::fs::read_to_string(&file)
            && !pid.trim().is_empty()
        {
            return Path::new("/proc").join(pid.trim());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the app didn't start");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_projects_apps_and_files_go(db: PgPool) {
    let root = std::env::temp_dir().join(format!("floor-leftovers-{}", Uuid::now_v7()));
    let (apps, releases) = (root.join("apps"), root.join("releases"));
    std::fs::create_dir_all(&apps).unwrap();
    let gone = project_with_app(&db, "gone", 20_001, &apps).await;
    let kept = project_with_app(&db, "gone-too", 20_002, &apps).await;
    for slug in ["gone", "gone-too"] {
        std::fs::create_dir_all(releases.join(slug)).unwrap();
        std::fs::write(releases.join(slug).join("1.0.0.floor"), "x").unwrap();
    }

    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let url = std::env::var("DATABASE_URL").unwrap();
    let data = floor_data::DataState::new(
        db.clone(),
        secrets.clone(),
        floor_data::DataConfig {
            postgres_url: &url,
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: None,
            backup_repository: None,
            files_backup: None,
        },
    )
    .unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new("test-admin-token-test-admin-token-0000"),
        secrets.clone(),
        "http://floor.test",
    );
    let gateway = GatewayState::new(
        db.clone(),
        secrets.clone(),
        GatewayConfig::off("http://127.0.0.1:1".into()),
    )
    .unwrap();
    let config = DeploysConfig {
        apps_dir: apps.clone(),
        releases_dir: releases.clone(),
        unsandboxed_apps: true,
        ..DeploysConfig::default()
    };
    let deploys = DeploysState::new(db.clone(), secrets, config, identity, data, gateway).unwrap();
    deploys.start().await.unwrap();
    let (gones, kepts) = (process(&apps, gone).await, process(&apps, kept).await);
    assert!(gones.exists() && kepts.exists());

    projects::delete(&db, "gone").await.unwrap();
    let due = projects::leftovers(&db).await.unwrap();
    let left = &due[0].leftovers;
    assert_eq!(deploys.forget_project("gone", &left.apps).await.unwrap(), 1);

    assert!(!gones.exists(), "it still runs");
    let names = |dir: &Path| -> Vec<String> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    };
    let id = floor_core::unit_instance(kept);
    assert_eq!(
        names(&apps),
        [id.clone(), format!("{id}.env"), format!("{id}.log")]
    );
    assert_eq!(names(&releases), ["gone-too"]);
    assert!(kepts.exists(), "another project's app stopped");

    // Again changes nothing: a try that was cut off is done over.
    assert_eq!(deploys.forget_project("gone", &left.apps).await.unwrap(), 0);
    let _ = std::fs::remove_dir_all(&root);
}
