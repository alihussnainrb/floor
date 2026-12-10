//! Team limits against a real Postgres (`DATABASE_URL`): what a customer team's apps may take
//! together, counted over the apps that serve its projects.

use floor_core::MIGRATOR;
use floor_deploys::quotas::{self, PutTeamLimits, TeamLimits};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn team(db: &PgPool, slug: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO identity.orgs (id, slug, name) VALUES ($1, $2, $2)")
        .bind(id)
        .bind(slug)
        .execute(db)
        .await
        .unwrap();
    id
}

async fn project(db: &PgPool, slug: &str, org: Uuid) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO core.projects (id, slug, name, org_id) VALUES ($1, $2, $2, $3)")
        .bind(id)
        .bind(slug)
        .bind(org)
        .execute(db)
        .await
        .unwrap();
    id
}

/// An app of `project` serving production, with these caps.
async fn running(db: &PgPool, project: Uuid, name: &str, settings: serde_json::Value) {
    let target = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO deploys.targets (id, project_id, name, kind, settings)
         VALUES ($1, $2, $3, 'app', $4)",
    )
    .bind(target)
    .bind(project)
    .bind(name)
    .bind(&settings)
    .execute(db)
    .await
    .unwrap();
    let deployment = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO deploys.deployments (id, target_id, environment, status, created_by, settings)
         VALUES ($1, $2, 'production', 'ready', 'test', $3)",
    )
    .bind(deployment)
    .bind(target)
    .bind(&settings)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO deploys.active (target_id, environment, deployment_id, hostname)
         VALUES ($1, 'production', $2, $3)",
    )
    .bind(target)
    .bind(deployment)
    .bind(format!("{name}.test"))
    .execute(db)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_stays_within_its_limits(db: PgPool) {
    let defaults = TeamLimits {
        apps: 2,
        memory_mb: 512,
        cpu: 1.5,
    };
    let acme = team(&db, "acme").await;
    let web = project(&db, "acmeweb", acme).await;
    let api = project(&db, "acmeapi", acme).await;

    // Nothing runs yet: one app with the default caps fits.
    quotas::check(&db, &defaults, web, "site", "production", None, None)
        .await
        .unwrap();
    // Asking for more than the whole team may take doesn't.
    let e = quotas::check(&db, &defaults, web, "big", "production", Some(1024), None)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("1024 MB"), "{e}");

    running(&db, web, "site", json!({"memory_mb": 256, "cpu": 1.0})).await;
    // A new release of the running app replaces it, so it still fits.
    quotas::check(
        &db,
        &defaults,
        web,
        "site",
        "production",
        Some(512),
        Some(1.5),
    )
    .await
    .unwrap();
    // Counted over every project of the team: memory runs out first.
    let e = quotas::check(
        &db,
        &defaults,
        api,
        "api",
        "production",
        Some(512),
        Some(0.5),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("memory_mb"), "{e}");
    // Then CPU.
    let e = quotas::check(
        &db,
        &defaults,
        api,
        "api",
        "production",
        Some(128),
        Some(1.0),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("cores"), "{e}");
    quotas::check(
        &db,
        &defaults,
        api,
        "api",
        "production",
        Some(128),
        Some(0.5),
    )
    .await
    .unwrap();

    running(&db, api, "api", json!({"memory_mb": 128, "cpu": 0.25})).await;
    // Two apps run: a third is refused, however small.
    let e = quotas::check(
        &db,
        &defaults,
        api,
        "worker",
        "production",
        Some(32),
        Some(0.05),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("2 apps at once"), "{e}");

    // A super admin raises the team's apps; the rest stay floord's defaults.
    let now = quotas::put(
        &db,
        &defaults,
        "acme",
        PutTeamLimits {
            apps: Some(Some(5)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(now.custom);
    assert_eq!(now.limits.unwrap().apps, 5);
    assert_eq!(now.limits.unwrap().memory_mb, 512);
    assert_eq!(now.usage.apps, 2);
    assert_eq!(now.usage.memory_mb, 384);
    quotas::check(
        &db,
        &defaults,
        api,
        "worker",
        "production",
        Some(32),
        Some(0.05),
    )
    .await
    .unwrap();
    // `null` goes back to the default.
    let back = quotas::put(
        &db,
        &defaults,
        "acme",
        PutTeamLimits {
            apps: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(back.limits.unwrap().apps, 2);
    assert!(!back.custom);

    // Floor's own team has no limits.
    let floor: Uuid = sqlx::query_scalar("SELECT id FROM identity.orgs WHERE slug = 'floor'")
        .fetch_one(&db)
        .await
        .unwrap();
    let ours = project(&db, "ours", floor).await;
    quotas::check(
        &db,
        &defaults,
        ours,
        "huge",
        "production",
        Some(8192),
        Some(16.0),
    )
    .await
    .unwrap();
    assert!(
        quotas::get(&db, &defaults, "floor")
            .await
            .unwrap()
            .limits
            .is_none()
    );
}
