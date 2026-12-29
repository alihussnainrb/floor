//! Where a deployed target answers, from what floor.toml says, against a real Postgres
//! (`DATABASE_URL`).

use floor::api::{
    CreateDeployment, CreateEnvironment, CreateProject, DeployEnvironment, DeployKind,
    DeployTargetSpec, UpdateProject,
};
use floor_core::{Error, MIGRATOR, ProjectsDomain, SecretBox, projects};
use floor_deploys::{DeploysConfig, DeploysState, deployments};
use floor_gateway::{GatewayConfig, GatewayState};
use floor_identity::{AdminToken, IdentityState, Principal};
use sqlx::PgPool;

fn deploys(db: &PgPool, projects_domain: Option<ProjectsDomain>) -> DeploysState {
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
        apps: false,
        projects_domain,
        ..DeploysConfig::default()
    };
    DeploysState::new(db.clone(), secrets, config, identity, data, gateway).unwrap()
}

/// Announce the target `name` of `slug`, mounted at `at`: the address it gets, or why not.
async fn announce(
    s: &DeploysState,
    slug: &str,
    name: &str,
    at: Option<&str>,
) -> Result<String, String> {
    let app = name == "api";
    let d = deployments::create(
        s,
        slug,
        CreateDeployment {
            target: DeployTargetSpec {
                name: name.into(),
                kind: Some(if app {
                    DeployKind::App
                } else {
                    DeployKind::Site
                }),
                hostname: at.map(Into::into),
                run: app.then(|| "./api".into()),
                ..DeployTargetSpec::default()
            },
            environment: DeployEnvironment::Production,
            pr: None,
            branch: "main".into(),
            commit: "aaaaaaa1".into(),
            message: String::new(),
            author: String::new(),
            ci_url: None,
        },
        &Principal::AdminToken,
    )
    .await
    .map_err(|e: Error| e.to_string())?;
    Ok(
        sqlx::query_scalar("SELECT hostname FROM deploys.deployments WHERE id = $1")
            .bind(d.id)
            .fetch_one(&s.db)
            .await
            .unwrap(),
    )
}

async fn project(db: &PgPool, slug: &str, hostnames: &[&str]) {
    projects::create(
        db,
        CreateProject {
            slug: slug.into(),
            name: slug.into(),
            hostnames: hostnames.iter().map(|h| (*h).into()).collect(),
        },
    )
    .await
    .unwrap();
}

async fn staging(db: &PgPool, slug: &str, domain: Option<&ProjectsDomain>) -> Vec<String> {
    let input = CreateEnvironment {
        name: "staging".into(),
        hostnames: None,
    };
    projects::create_environment(db, slug, input, domain)
        .await
        .unwrap()
        .hostnames
}

async fn set_hostnames(db: &PgPool, slug: &str, hostnames: &[&str]) {
    let change = UpdateProject {
        hostnames: Some(hostnames.iter().map(|h| (*h).into()).collect()),
        ..UpdateProject::default()
    };
    projects::update(db, slug, change).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_target_without_a_hostname_answers_at_the_projects_own(db: PgPool) {
    let s = deploys(&db, None);
    project(&db, "sac", &["sac.example.com"]).await;
    let ok = |a: &str| Ok(a.to_owned());

    // One hostname: there's nothing to say. A dashboard and its API share it.
    let api = announce(&s, "sac", "api", Some("/api")).await;
    assert_eq!(api, ok("sac.example.com/api"));
    assert_eq!(
        announce(&s, "sac", "dashboard", None).await,
        ok("sac.example.com")
    );
    // The same floor.toml serves staging at staging's.
    staging(&db, "sac", None).await;
    assert_eq!(
        announce(&s, "sac-staging", "api", Some("/api")).await,
        ok("staging.sac.example.com/api")
    );
    assert_eq!(
        announce(&s, "sac-staging", "api", Some("sac.example.com/api")).await,
        ok("staging.sac.example.com/api")
    );

    // Another hostname doesn't move what serves already, but something new has to choose.
    set_hostnames(&db, "sac", &["a.example.com", "sac.example.com"]).await;
    assert_eq!(announce(&s, "sac", "api", Some("/api")).await, api);
    let why = announce(&s, "sac", "docs", None).await.unwrap_err();
    assert!(why.contains("a.example.com, sac.example.com"), "{why}");
    // One it lost is not where it stays.
    set_hostnames(&db, "sac", &["a.example.com"]).await;
    assert_eq!(
        announce(&s, "sac", "api", Some("/api")).await,
        ok("a.example.com/api")
    );

    // What it can't serve says what it could.
    let why = announce(&s, "sac", "api", Some("other.example.com/api"))
        .await
        .unwrap_err();
    assert!(why.contains("(a.example.com)"), "{why}");
    project(&db, "bare", &[]).await;
    let why = announce(&s, "bare", "api", Some("/api")).await.unwrap_err();
    assert!(why.contains("bare has no hostname"), "{why}");
    // A site is still a whole hostname.
    assert!(announce(&s, "sac", "docs", Some("/docs")).await.is_err());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn on_floors_domain_a_first_deploy_needs_no_hostname(db: PgPool) {
    let domain = ProjectsDomain::new("floor-apps.test", Some("floor.test"), None, false).unwrap();
    let s = deploys(&db, Some(domain.clone()));
    let ok = |a: &str| Ok(a.to_owned());

    // A project from before Floor had the domain gets its address with its first deploy.
    project(&db, "gate", &[]).await;
    assert_eq!(
        announce(&s, "gate", "api", Some("/api")).await,
        ok("gate.floor-apps.test/api")
    );
    assert_eq!(
        projects::get(&db, "gate").await.unwrap().hostnames,
        ["gate.floor-apps.test"]
    );
    // Its environment has one beside it, whichever way floor.toml names production's.
    assert_eq!(
        staging(&db, "gate", Some(&domain)).await,
        ["gate-staging.floor-apps.test"]
    );
    for at in ["/api", "gate.floor-apps.test/api"] {
        assert_eq!(
            announce(&s, "gate-staging", "api", Some(at)).await,
            ok("gate-staging.floor-apps.test/api"),
            "{at}"
        );
    }
    // No project serves another's address, made or not.
    project(&db, "bank", &["bank.floor-apps.test"]).await;
    for at in ["bank.floor-apps.test/api", "shop.floor-apps.test/api"] {
        assert!(announce(&s, "gate", "api", Some(at)).await.is_err(), "{at}");
    }

    // One with a hostname of its own keeps to it, and has Floor's address for the asking.
    project(&db, "sac", &["sac.example.com"]).await;
    assert_eq!(
        announce(&s, "sac", "api", Some("/api")).await,
        ok("sac.example.com/api")
    );
    assert_eq!(
        announce(&s, "sac", "docs", Some("sac.floor-apps.test")).await,
        ok("sac.floor-apps.test")
    );
    // A project called what only Floor may be called has to be given a hostname.
    project(&db, "login", &[]).await;
    assert!(announce(&s, "login", "api", Some("/api")).await.is_err());
    let named = announce(&s, "login", "api", Some("login.floor-apps.test/api")).await;
    assert!(named.is_err());
}

/// Floor answers a project's devices at its address on Floor's domain. A deploy that would lose
/// requests to that is told so.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deploy_hears_what_floor_answers_itself(db: PgPool) {
    let domain = ProjectsDomain::new("floor-apps.test", Some("floor.test"), None, false).unwrap();
    let s = deploys(&db, Some(domain));
    project(&db, "gate", &["gate.floor-apps.test", "gate.example.com"]).await;
    let told = async |at: &str| -> Option<String> {
        announce(&s, "gate", "api", Some(at)).await.unwrap();
        sqlx::query_scalar(
            "SELECT message FROM deploys.events
              WHERE message LIKE '%Floor answers%'
                AND deployment_id = (SELECT id FROM deploys.deployments ORDER BY created_at DESC LIMIT 1)",
        )
        .fetch_optional(&db)
        .await
        .unwrap()
    };
    let all = told("gate.floor-apps.test").await.unwrap();
    for kept in [
        "POST /v1/devices/claim",
        "POST /v1/devices/token",
        "WebSockets at /v1/connect/agent",
        "WebSockets at /mqtt",
        "/auth/v1/gate/…",
        "/v1/projects/gate/realtime/sse",
    ] {
        assert!(all.contains(kept), "{kept}: {all}");
    }
    let some = told("gate.floor-apps.test/v1").await.unwrap();
    assert!(
        some.contains("/v1/devices/token") && !some.contains("/mqtt"),
        "{some}"
    );
    // Nothing of Floor's under it, or a hostname of the customer's own, where the app gets all.
    assert_eq!(told("gate.floor-apps.test/api").await, None);
    assert_eq!(told("gate.example.com").await, None);
    assert_eq!(told("gate.example.com/mqtt").await, None);
    // One Floor gave before its domain changed is still Floor's to answer devices at.
    sqlx::query("UPDATE core.project_hostnames SET from_floor = true WHERE hostname = $1")
        .bind("gate.example.com")
        .execute(&db)
        .await
        .unwrap();
    assert!(told("gate.example.com").await.is_some());
    // Mounted at one of them, the app would never be asked.
    let refused = announce(&s, "gate", "api", Some("gate.floor-apps.test/mqtt")).await;
    assert!(refused.unwrap_err().contains("Floor itself answers /mqtt"));
    for at in [
        "/auth/v1/gate",
        "/auth/v1/gate/token",
        "/v1/projects/gate/realtime/sse",
    ] {
        let at = format!("gate.floor-apps.test{at}");
        let refused = announce(&s, "gate", "api", Some(&at)).await;
        assert!(
            refused.unwrap_err().contains("Floor itself answers"),
            "{at}"
        );
    }
    // Paths that name nobody, or another project, are the app's.
    assert_eq!(told("gate.floor-apps.test/auth/v1/lamp").await, None);
}
