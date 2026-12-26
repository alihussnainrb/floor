//! Every call of a project's functions, kept for a day: on a real Postgres.

use std::time::Duration;

use bytes::Bytes;
use floor::api::CreateProject;
use floor_core::MIGRATOR;
use floor_engine::functions::calls::{Began, Call, CallSummary, Calls, Filter, Printed, Went};
use floor_engine::functions::{Instance, Upstream};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

async fn project(db: &PgPool, slug: &str) -> Uuid {
    let input = CreateProject {
        slug: slug.into(),
        name: slug.into(),
        hostnames: vec![],
    };
    floor_core::projects::create(db, input).await.unwrap().id
}

fn all() -> Filter {
    Filter {
        limit: 50,
        ..Filter::default()
    }
}

fn request(path: &str) -> Began {
    Began {
        kind: "request",
        what: path.into(),
        method: Some("GET".into()),
        deployment: "v1".into(),
        attempt: 1,
        tries: 1,
        ..Began::default()
    }
}

fn job(id: Uuid, attempt: u32, zone: u32) -> Began {
    Began {
        kind: "job",
        what: "outage.check".into(),
        about: Some(format!("zone {zone}")),
        deployment: "v1".into(),
        event: Some(id),
        attempt,
        tries: 3,
        queued: Duration::from_millis(40),
        body: Some(Bytes::from(format!(r#"{{"zone":{zone}}}"#))),
        ..Began::default()
    }
}

fn instance(number: u32, waited_with: Option<u32>) -> Instance {
    Instance {
        at: Upstream::Tcp("127.0.0.1:9".parse().unwrap()),
        number,
        since: OffsetDateTime::now_utc(),
        waited_with,
        hold: Box::new(()),
    }
}

fn says(c: &Calls, project: &str, instance: u32, line: &str) -> Option<Uuid> {
    c.printed(project, instance, &Printed::read(line))
}

/// What's in Postgres, once nothing is left to write.
async fn written(db: &PgPool, n: i64) {
    for _ in 0..100 {
        let have: i64 = sqlx::query_scalar("SELECT count(*) FROM functions.calls")
            .fetch_one(db)
            .await
            .unwrap();
        if have == n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never {n} calls in Postgres");
}

fn what(calls: &[CallSummary]) -> Vec<(&str, &str)> {
    calls
        .iter()
        .map(|c| (c.what.as_str(), c.result.as_str()))
        .collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_call_shows_while_it_runs_and_stays(db: PgPool) {
    let shop = project(&db, "shop").await;
    let other = project(&db, "other").await;
    let calls = Calls::new(db.clone(), "http://floor.test");

    let a = calls.begin("shop", shop, request("/api/zones"));
    let id = a.id();
    let page = calls.list("shop", shop, &all()).await.unwrap();
    assert_eq!(what(&page.calls), [("/api/zones", "running")]);
    assert_eq!(page.calls[0].ran_ms, None);
    // Another project has none, and gets none of it.
    assert!(
        calls
            .list("other", other, &all())
            .await
            .unwrap()
            .calls
            .is_empty()
    );
    assert!(calls.one("other", other, id).await.unwrap().is_none());

    // It waited for a start with two others; its lines are its own, whichever way they come.
    a.runs_on(&instance(7, Some(2)));
    assert_eq!(says(&calls, "shop", 7, "reading zones"), Some(id));
    let tagged = format!("\x1e{id} error\x1eno rows");
    assert_eq!(says(&calls, "shop", 7, &tagged), Some(id));
    assert_eq!(says(&calls, "other", 7, &tagged), None);
    let b = calls.begin("shop", shop, request("/api/lights"));
    b.runs_on(&instance(7, None));
    // Two at work: a line that doesn't say is nobody's.
    assert_eq!(says(&calls, "shop", 7, "whose?"), None);
    b.over(Went::answered(404), Some(404), None);
    a.over(Went::answered(500), Some(500), None);
    // The last lines come after the answer.
    assert_eq!(says(&calls, "shop", 7, &tagged), Some(id));

    let page = calls.list("shop", shop, &all()).await.unwrap();
    let both = [("/api/lights", "rejected"), ("/api/zones", "failed")];
    assert_eq!(what(&page.calls), both);
    written(&db, 2).await;
    let page = calls.list("shop", shop, &all()).await.unwrap();
    assert_eq!(what(&page.calls), both);
    assert_eq!((page.next, page.left_out), (None, 0));

    let one = calls.one("shop", shop, id).await.unwrap().unwrap();
    assert_eq!(one.summary.status, Some(500));
    assert!(one.summary.name.starts_with("req_"));
    assert!(one.summary.start_ms.is_some());
    assert_eq!(one.waited_with, Some(2));
    assert_eq!(one.body, None);
    let lines: Vec<_> = one
        .lines
        .iter()
        .map(|l| (l.level.as_deref(), l.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (None, "reading zones"),
            (Some("error"), "no rows"),
            (Some("error"), "no rows")
        ]
    );
    assert!(calls.one("other", other, id).await.unwrap().is_none());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_try_of_a_job_and_what_to_look_for(db: PgPool) {
    let shop = project(&db, "shop").await;
    let calls = Calls::new(db.clone(), "http://floor.test");
    let job_id = Uuid::now_v7();
    let end = |c: Call, went| c.over(went, Some(500), Some("zone 6 timed out"));

    for attempt in 1..=2 {
        end(
            calls.begin("shop", shop, job(job_id, attempt, 6)),
            Went::Retried,
        );
    }
    written(&db, 2).await;
    let last = calls.begin("shop", shop, job(job_id, 3, 6));
    let id = last.id();
    end(last, Went::Dropped);
    calls
        .begin("shop", shop, job(Uuid::now_v7(), 1, 2))
        .over(Went::Ok, None, None);
    let r = calls.begin("shop", shop, request("/api/100%_sure"));
    r.runs_on(&instance(1, Some(0)));
    r.over(Went::answered(200), Some(200), None);
    // One that nobody waited for, and one that never got to the function.
    drop(calls.begin("shop", shop, request("/api/slow")));
    calls
        .begin("shop", shop, job(Uuid::now_v7(), 1, 9))
        .never_was();

    // Two in Postgres and the rest in memory, then all of them in Postgres: the same.
    for _ in 0..2 {
        let one = calls.one("shop", shop, id).await.unwrap().unwrap();
        let tries: Vec<_> = one
            .tries
            .iter()
            .map(|t| (t.attempt, t.result.as_str()))
            .collect();
        assert_eq!(tries, [(3, "dropped"), (2, "retried"), (1, "retried")]);
        assert_eq!(one.body.as_deref(), Some(r#"{"zone":6}"#));
        assert_eq!(one.summary.why.as_deref(), Some("zone 6 timed out"));
        assert_eq!(one.summary.queue_ms, 40);

        let look = async |f: Filter| {
            let page = calls.list("shop", shop, &f).await.unwrap();
            page.calls.into_iter().map(|c| c.what).collect::<Vec<_>>()
        };
        let q = |q: &str| Filter {
            q: Some(q.into()),
            ..all()
        };
        let result = |r: &str| Filter {
            result: Some(r.into()),
            ..all()
        };
        assert_eq!(look(all()).await.len(), 6);
        assert_eq!(look(result("failed")).await.len(), 3);
        assert_eq!(look(result("dropped")).await.len(), 1);
        assert_eq!(look(result("left")).await, ["/api/slow"]);
        assert_eq!(look(result("running")).await.len(), 0);
        assert_eq!(look(q("ZONE 6")).await.len(), 3);
        assert_eq!(look(q("100%_")).await, ["/api/100%_sure"]);
        assert_eq!(look(q("a_i")).await.len(), 0);
        assert_eq!(look(q(&one.summary.name)).await.len(), 3);
        let cold = Filter {
            cold: true,
            ..all()
        };
        assert_eq!(look(cold).await, ["/api/100%_sure"]);
        let requests = Filter {
            kind: Some("request".into()),
            ..all()
        };
        assert_eq!(look(requests).await.len(), 2);

        // A page at a time, nothing twice and nothing missed.
        let (mut seen, mut before) = (Vec::new(), None);
        loop {
            let f = Filter {
                limit: 4,
                before,
                ..Filter::default()
            };
            let page = calls.list("shop", shop, &f).await.unwrap();
            seen.extend(page.calls.iter().map(|c| c.id));
            before = page.next;
            if before.is_none() {
                break;
            }
        }
        assert_eq!(seen.len(), 6);
        assert!(seen.is_sorted_by(|a, b| a > b));
        written(&db, 6).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_busy_project_gets_its_share_and_no_more(db: PgPool) {
    let busy = project(&db, "busy").await;
    let quiet = project(&db, "quiet").await;
    let calls = Calls::new(db.clone(), "http://floor.test");
    // More at once than waits to be written: the rest is counted.
    let big = "x".repeat(8 * 1024);
    for _ in 0..2_000 {
        let b = Began {
            body: Some(Bytes::from(big.clone())),
            ..job(Uuid::now_v7(), 1, 1)
        };
        calls
            .begin("busy", busy, b)
            .over(Went::Dropped, None, Some("no"));
    }
    calls
        .begin("quiet", quiet, request("/"))
        .over(Went::Ok, Some(200), None);
    calls.finish().await;
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM functions.calls WHERE project_id = $1")
            .bind(busy)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!((100..1_000).contains(&kept), "{kept}");
    let page = calls.list("busy", busy, &all()).await.unwrap();
    assert_eq!(page.left_out, 2_000 - kept);
    let page = calls.list("quiet", quiet, &all()).await.unwrap();
    assert_eq!((page.calls.len(), page.left_out), (1, 0));

    // What one call printed is bounded too.
    let c = calls.begin("quiet", quiet, request("/loud"));
    let id = c.id();
    c.runs_on(&instance(1, None));
    for n in 0..500 {
        says(&calls, "quiet", 1, &format!("line {n}"));
    }
    says(&calls, "quiet", 1, "a \0 in it");
    c.over(Went::Ok, Some(200), None);
    calls.finish().await;
    let one = calls.one("quiet", quiet, id).await.unwrap().unwrap();
    assert_eq!((one.lines.len(), one.lines_lost), (100, 401));
    assert_eq!(one.lines[99].text, "a \u{fffd} in it");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_day_later_they_are_gone(db: PgPool) {
    let shop = project(&db, "shop").await;
    let calls = Calls::new(db.clone(), "http://floor.test");
    calls
        .begin("shop", shop, request("/"))
        .over(Went::Ok, Some(200), None);
    calls.finish().await;
    written(&db, 1).await;

    // A partition of the day before yesterday, and one that's only a day old.
    for (name, hours) in [("old", 60), ("recent", 24)] {
        let begins: OffsetDateTime = sqlx::query_scalar(
            "SELECT date_bin('3 hours', now() - make_interval(hours => $1),
                             timestamptz '2020-01-01 00:00:00+00')",
        )
        .bind(hours)
        .fetch_one(&db)
        .await
        .unwrap();
        let table: String = sqlx::query_scalar(
            "SELECT 'calls_' || to_char($1::timestamptz AT TIME ZONE 'UTC', 'YYYYMMDDHH24')",
        )
        .bind(begins)
        .fetch_one(&db)
        .await
        .unwrap();
        let sql = format!(
            "CREATE UNLOGGED TABLE functions.{table} PARTITION OF functions.calls
                FOR VALUES FROM ('{}') TO ('{}')",
            first_id(&db, begins).await,
            first_id(&db, begins + time::Duration::hours(3)).await,
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&db)
            .await
            .unwrap();
        println!("{name}: {table}");
    }
    let tables = async || -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM pg_inherits WHERE inhparent = 'functions.calls'::regclass",
        )
        .fetch_one(&db)
        .await
        .unwrap()
    };
    let turn = async |most: i64| -> i32 {
        sqlx::query_scalar("SELECT functions.turn_calls('24 hours', $1)")
            .bind(most)
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let before = tables().await;
    assert_eq!(turn(1 << 30).await, 0);
    assert_eq!(tables().await, before - 1, "the old one goes");
    // Too much of it: the oldest go early, the one that's written to stays.
    assert!(turn(1).await >= 1);
    written(&db, 1).await;

    // A deleted project's go with it.
    sqlx::query("DELETE FROM core.projects WHERE slug = 'shop'")
        .execute(&db)
        .await
        .unwrap();
    written(&db, 0).await;
}

async fn first_id(db: &PgPool, t: OffsetDateTime) -> Uuid {
    sqlx::query_scalar("SELECT functions.first_id($1)")
        .bind(t)
        .fetch_one(db)
        .await
        .unwrap()
}
