//! Queues and cron against a real Postgres (`DATABASE_URL`, see crates/core/tests/api.rs).

use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use floor::api::CreateProject;
use floor_core::{CoreState, MIGRATOR, SecretBox};
use floor_identity::{AdminToken, IdentityState, require_operator, require_project_caller};
use floor_jobs::JobsState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN: &str = "test-admin-token-test-admin-token-0000";

fn app(db: PgPool, jobs: JobsState) -> Router {
    let secrets = SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(ADMIN),
        secrets.clone(),
        "http://floor.test",
    );
    let project_api = floor_jobs::http::project_router(jobs.clone()).layer(
        axum::middleware::from_fn_with_state(identity.clone(), require_project_caller),
    );
    let v1 = floor_core::http::router(CoreState { db, secrets })
        .nest("/admin", floor_jobs::http::admin_router(jobs))
        .layer(axum::middleware::from_fn_with_state(
            identity,
            require_operator,
        ))
        .merge(project_api);
    Router::new().nest("/v1", v1)
}

async fn call(app: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ADMIN}"))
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

async fn setup(db: &PgPool) -> (Router, JobsState) {
    floor_core::projects::create(
        db,
        CreateProject {
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
        },
    )
    .await
    .unwrap();
    let jobs = JobsState::new(db.clone());
    (app(db.clone(), jobs.clone()), jobs)
}

/// Make every waiting job ready now (skip backoff).
async fn ready_now(db: &PgPool) {
    sqlx::query("UPDATE jobs.jobs SET run_at = now() WHERE state = 'waiting'")
        .execute(db)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn claim_complete_fail_retry(db: PgPool) {
    let (app, _) = setup(&db).await;
    let q = "/v1/projects/sl/queues/schedules";

    let (status, a) = call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": { "pole": "SL-1" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let (_, b) = call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": { "pole": "SL-2" }, "max_attempts": 2, "dedupe_key": "sl-2" }),
    )
    .await;
    // The same dedupe key while the job is live returns it instead of adding another.
    let (status, again) = call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": { "pole": "SL-2" }, "dedupe_key": "sl-2" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["created"], false);
    assert_eq!(again["job"]["id"], b["job"]["id"]);

    // Jobs come out oldest first, one per claim here.
    let (_, claimed) = call(
        &app,
        Method::POST,
        &format!("{q}/claim"),
        json!({ "lease_secs": 30 }),
    )
    .await;
    let first = &claimed[0];
    assert_eq!(first["id"], a["job"]["id"]);
    assert_eq!(first["attempt"], 1);
    let id = first["id"].as_str().unwrap();

    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/complete"),
        json!({ "lease_token": "00000000-0000-0000-0000-000000000000" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, done) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/complete"),
        json!({ "lease_token": first["lease_token"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["state"], "done");

    // Failing retries with backoff, then fails for good on the last attempt.
    let (_, claimed) = call(&app, Method::POST, &format!("{q}/claim"), json!({})).await;
    let job = &claimed[0];
    let id = job["id"].as_str().unwrap().to_owned();
    let (_, after) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/fail"),
        json!({ "lease_token": job["lease_token"], "error": "pole offline" }),
    )
    .await;
    assert_eq!(after["state"], "waiting");
    assert_eq!(after["last_error"], "pole offline");
    let (_, none) = call(&app, Method::POST, &format!("{q}/claim"), json!({})).await;
    assert_eq!(none, json!([]), "backoff keeps it out of reach for a while");

    ready_now(&db).await;
    let (_, claimed) = call(&app, Method::POST, &format!("{q}/claim"), json!({})).await;
    assert_eq!(claimed[0]["attempt"], 2);
    let (_, after) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/fail"),
        json!({ "lease_token": claimed[0]["lease_token"], "error": "still offline" }),
    )
    .await;
    assert_eq!(after["state"], "failed");

    let (_, stats) = call(&app, Method::GET, "/v1/admin/queues", json!(null)).await;
    assert_eq!(stats[0]["queue"], "schedules");
    assert_eq!(stats[0]["done_24h"], 1);
    assert_eq!(stats[0]["failed"], 1);

    let (_, failed) = call(
        &app,
        Method::GET,
        &format!("{q}/jobs?state=failed"),
        json!(null),
    )
    .await;
    assert_eq!(failed.as_array().unwrap().len(), 1);
    let (status, retried) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/retry"),
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(retried["state"], "waiting");
    assert_eq!(retried["attempts"], 0);
}

/// A claimed job nothing could run goes back with its attempt unused, however often.
#[sqlx::test(migrator = "MIGRATOR")]
async fn released_jobs_keep_their_attempts(db: PgPool) {
    let (app, jobs) = setup(&db).await;
    let q = "/v1/projects/sl/queues/ota";
    call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": {}, "max_attempts": 1 }),
    )
    .await;
    for _ in 0..3 {
        let (_, claimed) = call(&app, Method::POST, &format!("{q}/claim"), json!({})).await;
        assert_eq!(claimed[0]["attempt"], 1, "{claimed}");
        let id = claimed[0]["id"].as_str().unwrap().parse().unwrap();
        let lease = claimed[0]["lease_token"].as_str().unwrap().parse().unwrap();
        let release = || {
            let wait = std::time::Duration::from_secs(1);
            floor_jobs::queues::release(&jobs, "sl", id, lease, wait, "nothing ran it")
        };
        release().await.unwrap();
        // The lease is gone with it.
        assert!(release().await.is_err());
        ready_now(&db).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn expired_leases_go_back(db: PgPool) {
    let (app, jobs) = setup(&db).await;
    let q = "/v1/projects/sl/queues/ota";
    call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": {} }),
    )
    .await;
    let (_, claimed) = call(
        &app,
        Method::POST,
        &format!("{q}/claim"),
        json!({ "lease_secs": 5 }),
    )
    .await;
    let stale = claimed[0].clone();

    sqlx::query("UPDATE jobs.jobs SET lease_until = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(floor_jobs::queues::expire_leases(&jobs).await.unwrap(), 1);

    // Another worker takes it; the first worker's late answer is refused.
    let (_, again) = call(&app, Method::POST, &format!("{q}/claim"), json!({})).await;
    assert_eq!(again[0]["id"], stale["id"]);
    assert_eq!(again[0]["attempt"], 2);
    let (status, err) = call(
        &app,
        Method::POST,
        &format!(
            "/v1/projects/sl/jobs/{}/complete",
            stale["id"].as_str().unwrap()
        ),
        json!({ "lease_token": stale["lease_token"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");

    // Extending keeps a long job's lease alive.
    let (status, extended) = call(
        &app,
        Method::POST,
        &format!(
            "/v1/projects/sl/jobs/{}/extend",
            again[0]["id"].as_str().unwrap()
        ),
        json!({ "lease_token": again[0]["lease_token"], "lease_secs": 600 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(extended["lease_until"], again[0]["lease_until"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn long_poll_wakes_on_enqueue(db: PgPool) {
    let (app, _) = setup(&db).await;
    let q = "/v1/projects/sl/queues/events";
    let waiter = {
        let app = app.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let (_, jobs) = call(
                &app,
                Method::POST,
                &format!("{q}/claim"),
                json!({ "wait_secs": 10 }),
            )
            .await;
            (jobs, started.elapsed())
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    call(
        &app,
        Method::POST,
        &format!("{q}/jobs"),
        json!({ "payload": { "n": 1 } }),
    )
    .await;
    let (jobs, took) = waiter.await.unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 1);
    assert!(took < Duration::from_secs(3), "woke after {took:?}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn cron_enqueues_on_schedule(db: PgPool) {
    let (app, jobs) = setup(&db).await;
    let c = "/v1/projects/sl/cron";

    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("{c}/sweep"),
        json!({ "schedule": "every minute", "queue": "schedules" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("{c}/sweep"),
        json!({ "schedule": "* * * * *", "timezone": "Mars/Olympus", "queue": "schedules" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, entry) = call(
        &app,
        Method::PUT,
        &format!("{c}/sweep"),
        json!({ "schedule": "* * * * *", "queue": "schedules", "payload": { "kind": "sweep" } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{entry}");
    assert_eq!(entry["timezone"], "UTC");
    assert!(entry["next_run_at"].is_string());

    // Not due yet: nothing happens.
    assert_eq!(floor_jobs::cron::run_due(&jobs).await.unwrap(), 0);
    sqlx::query("UPDATE jobs.cron SET next_run_at = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(floor_jobs::cron::run_due(&jobs).await.unwrap(), 1);
    assert_eq!(floor_jobs::cron::run_due(&jobs).await.unwrap(), 0);

    let (_, queued) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/queues/schedules/jobs",
        json!(null),
    )
    .await;
    assert_eq!(queued[0]["source"], "cron:sweep");
    assert_eq!(queued[0]["payload"]["kind"], "sweep");

    let (_, overview) = call(&app, Method::GET, "/v1/admin/cron", json!(null)).await;
    assert_eq!(overview["entries"][0]["last_job_state"], "waiting");

    let (status, ran) = call(&app, Method::POST, &format!("{c}/sweep/run"), json!(null)).await;
    assert_eq!(status, StatusCode::CREATED, "{ran}");
    assert_eq!(ran["job"]["source"], "cron:sweep (run now)");

    // Paused entries don't run.
    let (_, paused) = call(
        &app,
        Method::PUT,
        &format!("{c}/sweep"),
        json!({ "schedule": "* * * * *", "queue": "schedules", "enabled": false }),
    )
    .await;
    assert_eq!(paused["enabled"], false);
    assert_eq!(paused["next_run_at"], Value::Null);

    let (status, _) = call(&app, Method::DELETE, &format!("{c}/sweep"), json!(null)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// Enqueues a job in `schedules` and claims it: its id and lease.
async fn claimed(jobs: &JobsState) -> (uuid::Uuid, uuid::Uuid) {
    let c = floor_jobs::queues::claim(
        jobs,
        "sl",
        "schedules",
        floor::api::Claim {
            limit: Some(1),
            lease_secs: Some(60),
            wait_secs: Some(0),
        },
    )
    .await
    .unwrap();
    (c[0].id, c[0].lease_token)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_released_job_lost_nothing_and_a_rejected_one_is_over(db: PgPool) {
    use floor_jobs::queues;
    let (app, jobs) = setup(&db).await;
    let q = "/v1/projects/sl/queues/schedules/jobs";
    // One attempt only: a release that counted would end it.
    call(
        &app,
        Method::POST,
        q,
        json!({ "payload": { "pole": "SL-1" }, "max_attempts": 1 }),
    )
    .await;

    let (id, lease) = claimed(&jobs).await;
    let wait = Duration::from_secs(30);
    // Only who holds the lease can.
    let other = uuid::Uuid::now_v7();
    assert!(
        queues::release(&jobs, "sl", id, other, wait, "x")
            .await
            .is_err()
    );
    queues::release(&jobs, "sl", id, lease, wait, "out of memory")
        .await
        .unwrap();
    let j = queues::get(&jobs, "sl", id).await.unwrap();
    assert_eq!(j.state, floor::api::JobState::Waiting);
    assert_eq!(j.attempts, 0);
    assert_eq!(j.last_error.as_deref(), Some("out of memory"));
    let in_secs = (j.run_at - time::OffsetDateTime::now_utc()).whole_seconds();
    assert!((25..=30).contains(&in_secs), "{in_secs}");
    // The lease ended with it.
    assert!(
        queues::release(&jobs, "sl", id, lease, wait, "x")
            .await
            .is_err()
    );

    ready_now(&db).await;
    let (again, lease) = claimed(&jobs).await;
    assert_eq!(again, id);

    // Refused: failed for good, with a reason, whatever tries it had left.
    sqlx::query("UPDATE jobs.jobs SET max_attempts = 5")
        .execute(&db)
        .await
        .unwrap();
    queues::reject(&jobs, "sl", id, lease, "422: no such pole")
        .await
        .unwrap();
    let j = queues::get(&jobs, "sl", id).await.unwrap();
    assert_eq!(j.state, floor::api::JobState::Failed);
    assert_eq!(j.last_error.as_deref(), Some("422: no such pole"));
    assert!(j.finished_at.is_some());
    assert!(
        queues::reject(&jobs, "sl", id, lease, "again")
            .await
            .is_err()
    );
    // A person can still run it again.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/projects/sl/jobs/{id}/retry"),
        json!(null),
    )
    .await;
    assert!(status.is_success(), "{status}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_run_due_during_a_deploy_still_happens(db: PgPool) {
    let (app, jobs) = setup(&db).await;
    let c = "/v1/projects/sl/cron";
    let put = async |name: &str, schedule: &str| {
        let (status, e) = call(
            &app,
            Method::PUT,
            &format!("{c}/{name}"),
            json!({ "schedule": schedule, "timezone": "UTC", "queue": "schedules" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{e}");
        e
    };
    put("floor.nightly", "0 2 * * *").await;
    put("nightly", "0 2 * * *").await;
    let due = "2026-12-20T02:00:00Z";
    sqlx::query("UPDATE jobs.cron SET next_run_at = $1::text::timestamptz")
        .bind(due)
        .execute(&db)
        .await
        .unwrap();

    // The deploy puts the same entry again before the run: it's still coming.
    let e = put("floor.nightly", "0 2 * * *").await;
    assert_eq!(e["next_run_at"], due);
    assert_eq!(floor_jobs::cron::run_due(&jobs).await.unwrap(), 2);
    let (_, queued) = call(
        &app,
        Method::GET,
        "/v1/projects/sl/queues/schedules/jobs",
        json!(null),
    )
    .await;
    let of = |source: &str| {
        let all = queued.as_array().unwrap();
        all.iter().find(|j| j["source"] == source).unwrap()["payload"].clone()
    };
    // A backend's own entry says which run it is; the project's others are left as they are.
    assert_eq!(of("cron:floor.nightly")["scheduled_at"], due);
    assert_eq!(of("cron:nightly")["scheduled_at"], Value::Null);

    // Another schedule starts from now.
    sqlx::query("UPDATE jobs.cron SET next_run_at = $1::text::timestamptz")
        .bind(due)
        .execute(&db)
        .await
        .unwrap();
    let e = put("floor.nightly", "0 3 * * *").await;
    assert_ne!(e["next_run_at"], due);
}

/// "02:00" is the project's, until a schedule names a zone of its own.
#[sqlx::test(migrator = "MIGRATOR")]
async fn schedules_follow_the_projects_time_zone(db: PgPool) {
    let (app, jobs) = setup(&db).await;
    let c = "/v1/projects/sl/cron";
    let put = async |name: &str, body: Value| {
        let (status, entry) = call(&app, Method::PUT, &format!("{c}/{name}"), body).await;
        assert_eq!(status, StatusCode::OK, "{entry}");
        entry
    };
    let move_to = async |zone: &str| {
        call(
            &app,
            Method::PATCH,
            "/v1/projects/sl",
            json!({ "timezone": zone }),
        )
        .await
    };
    let nightly = json!({ "schedule": "0 2 * * *", "queue": "reports" });
    let mut own = nightly.clone();
    own["timezone"] = json!("asia/tokyo");
    let mut paused = nightly.clone();
    paused["enabled"] = json!(false);

    let ours = put("ours", nightly.clone()).await;
    assert_eq!(ours["follows_project"], true);
    let tokyo = put("tokyo", own).await;
    assert_eq!(tokyo["timezone"], "Asia/Tokyo");
    assert_eq!(tokyo["follows_project"], false);
    put("paused", paused).await;

    for bad in ["Berlin", "+05:00", ""] {
        let (status, body) = move_to(bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
    }
    // Karachi has no summer time, so 02:00 there is 21:00 UTC all year.
    let (status, project) = move_to("asia/karachi").await;
    assert_eq!(status, StatusCode::OK, "{project}");
    assert_eq!(project["timezone"], "Asia/Karachi");
    assert_eq!(floor_jobs::cron::run_due(&jobs).await.unwrap(), 0);

    let of = async |name: &str| {
        let (_, list) = call(&app, Method::GET, c, json!(null)).await;
        let list = list.as_array().unwrap().clone();
        list.into_iter().find(|e| e["name"] == name).unwrap()
    };
    let moved = of("ours").await;
    assert_eq!(moved["timezone"], "Asia/Karachi");
    let next = moved["next_run_at"].as_str().unwrap();
    assert!(next.contains("T21:00:00"), "{next}");
    let still = of("tokyo").await;
    assert_eq!(still["timezone"], "Asia/Tokyo");
    assert_eq!(still["next_run_at"], tokyo["next_run_at"]);
    // A paused one moves without waking up.
    let paused = of("paused").await;
    assert_eq!(paused["timezone"], "Asia/Karachi");
    assert_eq!(paused["next_run_at"], Value::Null);

    // An environment starts on its project's zone.
    let (status, staging) = call(
        &app,
        Method::POST,
        "/v1/projects/sl/environments",
        json!({ "name": "staging" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{staging}");
    assert_eq!(staging["timezone"], "Asia/Karachi");
}
