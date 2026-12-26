//! The pool, with plain processes: each instance is this test binary again, running
//! [`stand_in`]. The real framework in a real sandbox is in `real.rs`.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use floor::link::{Call, Reply};
use floor_core::SecretBox;
use floor_engine::functions::manifest::Manifest;
use floor_engine::functions::{Instance, Upstream, Version};
use floor_engine::services::BoxFut;
use floor_engine::{EngineConfig, EngineState, Services, Who};
use floor_functions::{Config, Pool, Release, Releases, Requests, Runner, Share, Times};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;
use uuid::Uuid;

/// What an instance runs. It's a test so that this binary can be the function too; it does
/// nothing unless the pool started it.
#[tokio::test]
#[ignore = "what the other tests' instances run"]
async fn stand_in() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::get;

    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let listen = var("FLOOR_LISTEN");
    let Some(socket) = listen.strip_prefix("unix:").map(PathBuf::from) else {
        return;
    };
    println!("mode {}", var("MODE"));
    match var("MODE").as_str() {
        "exits" => {
            eprintln!("Error: no such table: visits");
            std::process::exit(3);
        }
        "silent" => std::future::pending().await,
        "litters" => {
            std::fs::write(socket.with_file_name("notes.txt"), "x").unwrap();
        }
        // By a name that's allowed, but no socket, and it never gets as far as serving.
        "hides" => {
            std::fs::write(&socket, "x").unwrap();
            std::future::pending().await
        }
        _ => {}
    }
    let frozen = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f = frozen.clone();
    let app = axum::Router::new()
        .route(
            "/_floor/health",
            get(move || {
                let frozen = f.load(std::sync::atomic::Ordering::SeqCst);
                async move {
                    if frozen {
                        std::future::pending::<()>().await;
                    }
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/env/{name}",
            get(|Path(n): Path<String>| async move { std::env::var(n).unwrap_or_default() }),
        )
        .route("/pid", get(|| async { std::process::id().to_string() }))
        .route(
            "/work",
            get(|| async {
                // On a thread of its own, so that Floor's checks are answered meanwhile. By its
                // processor time and not the clock: on a busy machine it gets less of it.
                let work = tokio::task::spawn_blocking(|| {
                    let used = || {
                        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
                        Duration::try_from(t).unwrap()
                    };
                    let until = used() + Duration::from_millis(300);
                    while used() < until {
                        std::hint::spin_loop();
                    }
                });
                work.await.unwrap();
                "done"
            }),
        )
        .route("/die", get(|| async { std::process::exit(7) }))
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(400)).await;
                "done"
            }),
        )
        .route(
            "/freeze",
            get(move || async move {
                frozen.store(true, std::sync::atomic::Ordering::SeqCst);
            }),
        );
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            term.recv().await;
        })
        .await
        .unwrap();
}

struct NoServices;

impl Services for NoServices {
    fn call<'a>(&'a self, _who: &'a Who, _call: Call) -> BoxFut<'a, Result<Reply, String>> {
        Box::pin(async { Err("not_found: nothing here".into()) })
    }

    fn is_project<'a>(&'a self, _: &'a str, _: Uuid) -> BoxFut<'a, Result<bool, String>> {
        Box::pin(async { Ok(true) })
    }

    fn device_events(&self, _: &str) -> Option<mpsc::UnboundedReceiver<(String, String)>> {
        None
    }
}

/// Every version is the stand-in, with these variables. `late` has them a while before it starts.
struct StandIns {
    app: PathBuf,
    env: Mutex<HashMap<String, String>>,
}

impl Releases for StandIns {
    fn release<'a>(&'a self, v: &'a Version) -> BoxFut<'a, Result<Release, String>> {
        Box::pin(async move {
            if v.deployment == "gone" {
                return Err("its files are gone".into());
            }
            let env = self.env.lock().unwrap().clone().into_iter().collect();
            if v.project == "late" {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Ok(Release {
                dir: self.app.clone(),
                env,
                database_url: None,
                cpu: 1.0,
                outbound: None,
            })
        })
    }

    /// `acme-gate` is team acme's, which may have one instance at a time.
    fn share<'a>(&'a self, v: &'a Version) -> BoxFut<'a, Result<Option<Share>, String>> {
        let share = v.project.split_once('-').map(|(team, _)| Share {
            of: team.into(),
            memory_mb: 200,
        });
        Box::pin(async { Ok(share) })
    }
}

struct World {
    engine: EngineState,
    pool: Pool,
    releases: Arc<StandIns>,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn quick() -> Times {
    Times {
        ready_within: Duration::from_secs(5),
        stop_within: Duration::from_secs(2),
        check_every: Duration::from_millis(100),
        stuck_after: Duration::from_millis(300),
        not_live_idle: Duration::from_millis(200),
        make_room_after: Duration::from_millis(100),
        fresh_addresses: Duration::from_secs(3600),
    }
}

async fn world(memory_mb: u32, times: Times) -> World {
    let dir = std::env::temp_dir().join(format!(
        "floor-fn-{}",
        &Uuid::now_v7().simple().to_string()[20..]
    ));
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    let me = std::env::current_exe().unwrap();
    std::fs::write(
        app.join("run"),
        format!(
            "#!/bin/sh\nexec '{}' --exact stand_in --ignored --nocapture\n",
            me.display()
        ),
    )
    .unwrap();
    make_executable(&app.join("run"));

    let secrets =
        SecretBox::from_base64(&base64::engine::general_purpose::STANDARD.encode([7u8; 32]))
            .unwrap();
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://nobody@127.0.0.1:1/none")
        .unwrap();
    let config = EngineConfig::new("127.0.0.1:0");
    let engine = EngineState::new(db, secrets, Arc::new(NoServices), config);
    let releases = Arc::new(StandIns {
        app,
        env: Mutex::default(),
    });
    let config = Config {
        run_dir: dir.join("run"),
        runner: Runner::Process,
        bun: "bun".into(),
        memory_mb,
        starts: 4,
        times,
    };
    let pool = Pool::new(config, engine.clone(), releases.clone())
        .await
        .unwrap();
    engine.functions().set_instances(Arc::new(pool.clone()));
    World {
        engine,
        pool,
        releases,
        dir,
    }
}

fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn version(project: &str, deployment: &str, idle_s: u64) -> Version {
    let m = json!({
        "protocol": 1, "runtime": "native", "entry": "run",
        "limits": { "memory_mb": 128 },
    });
    let mut manifest = Manifest::parse(project, m.to_string().as_bytes()).unwrap();
    // Shorter than a manifest may say.
    manifest.limits.idle = Duration::from_secs(idle_s);
    Version {
        project: project.into(),
        project_id: Uuid::now_v7(),
        deployment: deployment.into(),
        manifest,
        secrets: vec!["whsec_test".into()],
    }
}

impl World {
    /// `deployment` is the project's live version from now on.
    fn live(&self, project: &str, deployment: &str, idle_s: u64) -> Arc<Version> {
        self.engine
            .activate_functions(version(project, deployment, idle_s));
        self.engine.functions().live(project).unwrap()
    }

    fn mode(&self, mode: &str) {
        self.set("MODE", mode);
    }

    fn set(&self, name: &str, value: &str) {
        let mut env = self.releases.env.lock().unwrap();
        env.insert(name.into(), value.into());
    }

    fn states(&self, project: &str) -> Vec<&'static str> {
        self.pool.status(project).iter().map(|i| i.state).collect()
    }

    /// What Floor said in the project's log.
    fn said(&self, project: &str) -> Vec<String> {
        let lines = self.pool.logs(project).into_iter();
        lines
            .filter(|l| l.from == "floor")
            .map(|l| l.text)
            .collect()
    }

    async fn none_left(&self, project: &str) {
        within(Duration::from_secs(5), || self.states(project).is_empty()).await;
    }
}

async fn within(most: Duration, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + most;
    while !ok() {
        assert!(Instant::now() < until, "it took too long");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// `GET path`'s body, or what went wrong.
async fn ask(i: &Instance, path: &str) -> std::io::Result<String> {
    let Upstream::Unix(socket) = &i.at else {
        panic!("not on a socket")
    };
    let mut s = floor_core::uds::connect(socket).await?;
    s.write_all(format!("GET {path} HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n").as_bytes())
        .await?;
    let mut all = String::new();
    s.read_to_string(&mut all).await?;
    let (_, body) = all
        .split_once("\r\n\r\n")
        .ok_or(std::io::ErrorKind::UnexpectedEof)?;
    Ok(body.to_owned())
}

#[tokio::test]
async fn one_start_serves_everyone_and_it_stops_when_idle() {
    let w = world(1024, quick()).await;
    let v = w.live("gate", "v1", 1);
    let asks = (0..20).map(|_| w.pool.get(&v));
    let got = futures_util::future::join_all(asks).await;
    let mut pids = Vec::new();
    for i in &got {
        pids.push(ask(i.as_ref().unwrap(), "/pid").await.unwrap());
    }
    pids.dedup();
    assert_eq!(pids.len(), 1);
    let s = w.pool.status("gate");
    assert_eq!((s.len(), s[0].in_use, s[0].state), (1, 20, "running"));

    // Longer than its idle time, but somebody has it.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(w.states("gate"), ["running"]);
    drop(got);
    assert_eq!(w.pool.status("gate")[0].in_use, 0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.states("gate"), ["running"], "not before its idle time");
    w.none_left("gate").await;
    // Nothing of it is left.
    let left: Vec<_> = std::fs::read_dir(w.dir.join("run"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["root"]);

    let again = w.pool.get(&v).await.unwrap();
    assert_ne!(ask(&again, "/pid").await.unwrap(), pids[0]);
}

#[tokio::test]
async fn an_instance_is_told_who_it_is_and_nothing_of_floords() {
    let w = world(1024, quick()).await;
    // A project can't pass for another, or read its events with a key it chose.
    w.set("FLOOR_PROJECT", "other");
    w.set("FLOOR_EVENT_SECRET", "mine");
    w.set("GREETING", "hello there");
    let i = w.pool.get(&w.live("gate", "v1", 60)).await.unwrap();
    for (name, value) in [
        ("FLOOR_PROJECT", "gate"),
        ("FLOOR_DEPLOYMENT", "v1"),
        ("FLOOR_EVENT_SECRET", "whsec_test"),
        ("GREETING", "hello there"),
        ("NODE_ENV", "production"),
        // This test's own, as floord's would be.
        ("CARGO_PKG_NAME", ""),
    ] {
        assert_eq!(
            ask(&i, &format!("/env/{name}")).await.unwrap(),
            value,
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_failed_start_says_why_and_is_tried_less_and_less() {
    let w = world(1024, quick()).await;
    let v = w.live("gate", "v1", 60);
    w.mode("exits");
    for _ in 0..3 {
        let e = w.pool.get(&v).await.err().unwrap();
        assert!(
            e.starts_with("it exited with code 3 before it was ready"),
            "{e}"
        );
        assert!(e.contains("no such table: visits"), "{e}");
    }
    assert!(w.states("gate").is_empty());
    // From now on not at once: it says the same, without a start.
    let starts = w.said("gate").len();
    let asked = Instant::now();
    w.pool.get(&v).await.err().unwrap();
    assert!(asked.elapsed() < Duration::from_millis(5));
    assert_eq!(w.said("gate").len(), starts);
    // New variables may have fixed it.
    w.mode("");
    w.pool.restart("gate");
    w.pool.get(&v).await.unwrap();

    let e = w.pool.get(&w.live("gate", "gone", 60)).await.err().unwrap();
    assert_eq!(e, "its release: its files are gone");
}

#[tokio::test]
async fn it_must_serve_in_time_and_leave_the_sockets_folder_alone() {
    let times = Times {
        ready_within: Duration::from_millis(600),
        ..quick()
    };
    let w = world(1024, times).await;
    w.mode("silent");
    let e = w.pool.get(&w.live("silent", "v1", 60)).await.err().unwrap();
    assert!(
        e.contains("it wasn't ready within 600ms: it doesn't listen on FLOOR_LISTEN"),
        "{e}"
    );
    w.mode("litters");
    let e = w
        .pool
        .get(&w.live("litters", "v1", 60))
        .await
        .err()
        .unwrap();
    assert!(e.contains(r#"it wrote "notes.txt" in /run/floor"#), "{e}");
    w.mode("hides");
    let e = w.pool.get(&w.live("hides", "v1", 60)).await.err().unwrap();
    assert!(e.contains(r#"it wrote "fn.sock" in /run/floor"#), "{e}");
}

#[tokio::test]
async fn a_request_that_comes_late_never_finds_another_projects() {
    let w = world(1024, quick()).await;
    let late = w.pool.get(&w.live("gate", "v1", 60)).await.unwrap();
    // It ends before that one has connected, and another project's starts.
    let _ = ask(&late, "/die").await;
    w.none_left("gate").await;
    let other = w.pool.get(&w.live("mall", "v1", 60)).await.unwrap();
    assert_eq!(ask(&other, "/env/FLOOR_PROJECT").await.unwrap(), "mall");
    let e = ask(&late, "/env/FLOOR_PROJECT").await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);

    // Its place is there for others once it's gone.
    let Upstream::Unix(was) = late.at.clone() else {
        panic!("not on a socket")
    };
    drop(late);
    let third = w.pool.get(&w.live("port", "v1", 60)).await.unwrap();
    assert!(matches!(&third.at, Upstream::Unix(s) if *s == was));
}

#[tokio::test]
async fn one_that_ends_or_stops_answering_is_replaced() {
    let w = world(1024, quick()).await;
    let v = w.live("gate", "v1", 60);
    let i = w.pool.get(&v).await.unwrap();
    let first = ask(&i, "/pid").await.unwrap();
    ask(&i, "/die").await.unwrap_err();
    within(Duration::from_secs(2), || w.states("gate").is_empty()).await;
    assert!(
        w.said("gate")
            .iter()
            .any(|l| l == "The instance exited with code 7")
    );
    drop(i);

    let i = w.pool.get(&v).await.unwrap();
    let second = ask(&i, "/pid").await.unwrap();
    assert_ne!(first, second);
    ask(&i, "/freeze").await.unwrap();
    // Though it's in use.
    w.none_left("gate").await;
    let i = w.pool.get(&v).await.unwrap();
    assert_ne!(ask(&i, "/pid").await.unwrap(), second);
}

#[tokio::test]
async fn whoever_is_idle_longest_makes_room() {
    // Room for two.
    let w = world(300, quick()).await;
    let (a, b, c) = (
        w.live("a", "v1", 60),
        w.live("b", "v1", 60),
        w.live("c", "v1", 60),
    );
    drop(w.pool.get(&a).await.unwrap());
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(w.pool.get(&b).await.unwrap());
    tokio::time::sleep(Duration::from_millis(150)).await;
    let held = w.pool.get(&c).await.unwrap();
    assert_eq!((w.states("a").len(), w.states("b").len()), (0, 1));
    assert!(w.said("a").iter().any(|l| l.contains("make room")));

    // Everything is in use: whoever asks has to wait, and says nothing against the version.
    let b2 = w.pool.get(&b).await.unwrap();
    for _ in 0..4 {
        let e = w.pool.get(&a).await.err().unwrap();
        assert!(e.starts_with("no room"), "{e}");
    }
    drop((held, b2));
    tokio::time::sleep(Duration::from_millis(150)).await;
    w.pool.get(&a).await.unwrap();

    let m = json!({
        "protocol": 1, "runtime": "native", "entry": "run", "limits": { "memory_mb": 512 },
    });
    let big = Arc::new(Version {
        manifest: Manifest::parse("big", m.to_string().as_bytes()).unwrap(),
        ..version("big", "v1", 60)
    });
    let e = w.pool.get(&big).await.err().unwrap();
    assert_eq!(
        e,
        "it asks for 512 MB, and functions have 300 MB on this server"
    );
}

#[tokio::test]
async fn a_team_leaves_room_for_the_others() {
    let w = world(4096, quick()).await;
    let gate = w.live("acme-gate", "v1", 60);
    let shop = w.live("acme-shop", "v1", 60);
    let other = w.live("zed-gate", "v1", 60);
    let busy = w.pool.get(&gate).await.unwrap();
    let e = w.pool.get(&shop).await.err().unwrap();
    assert_eq!(
        e,
        "no room: the team's functions in use have 128 of the 200 MB it may have"
    );
    drop(w.pool.get(&other).await.unwrap());
    // Its next version starts while this one still works.
    let next = w.live("acme-gate", "v2", 60);
    drop(w.pool.get(&next).await.unwrap());
    drop(busy);
    within(Duration::from_secs(5), || w.states("acme-gate").len() == 1).await;

    // One with nothing to do makes room for another of the team's, not another team's.
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _shop = w.pool.get(&shop).await.unwrap();
    assert_eq!(w.states("acme-gate").len(), 0);
    assert_eq!(w.states("zed-gate"), ["running"]);
}

#[tokio::test]
async fn a_restart_or_a_deploy_lets_the_old_one_finish() {
    let w = world(1024, quick()).await;
    w.set("GREETING", "old");
    let v = w.live("gate", "v1", 60);
    let old = w.pool.get(&v).await.unwrap();
    w.set("GREETING", "new");
    w.pool.restart("gate");
    let new = w.pool.get(&v).await.unwrap();
    assert_eq!(ask(&old, "/env/GREETING").await.unwrap(), "old");
    assert_eq!(ask(&new, "/env/GREETING").await.unwrap(), "new");
    assert_eq!(w.states("gate"), ["stopping", "running"]);
    drop(old);
    within(Duration::from_secs(2), || w.states("gate") == ["running"]).await;

    let v2 = w.live("gate", "v2", 60);
    let newest = w.pool.get(&v2).await.unwrap();
    drop(new);
    // It isn't live any more, so it doesn't stay for its idle time.
    within(Duration::from_secs(2), || w.states("gate").len() == 1).await;
    assert_eq!(w.pool.status("gate")[0].deployment, "v2");
    drop(newest);
}

#[tokio::test]
async fn a_restart_counts_for_one_that_is_starting() {
    let w = world(1024, quick()).await;
    w.set("GREETING", "old");
    let get = |v: Arc<Version>| {
        let pool = w.pool.clone();
        tokio::spawn(async move { pool.get(&v).await })
    };
    let asked = get(w.live("late", "v1", 60));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.states("late"), ["starting"]);
    w.set("GREETING", "new");
    w.pool.restart("late");
    let i = asked.await.unwrap().unwrap();
    assert_eq!(ask(&i, "/env/GREETING").await.unwrap(), "new");
    within(Duration::from_secs(2), || w.states("late") == ["running"]).await;

    // What it had then may be why it didn't start: the next one doesn't wait.
    w.mode("exits");
    let v = w.live("late", "v2", 60);
    let asked = get(v.clone());
    tokio::time::sleep(Duration::from_millis(150)).await;
    w.mode("");
    w.pool.restart("late");
    let e = asked.await.unwrap().err().unwrap();
    assert!(e.contains("it exited with code 3"), "{e}");
    w.pool.get(&v).await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_an_instance_uses_counts_for_its_project() {
    use floor_core::meter;

    let w = world(1024, quick()).await;
    let v = w.live("meter", "v1", 60);
    let i = w.pool.get(&v).await.unwrap();
    ask(&i, "/work").await.unwrap();
    let used = || {
        let s = w.pool.status("meter").remove(0);
        (s.cpu_ms.unwrap_or(0), s.memory_used_mb.unwrap_or(0))
    };
    within(Duration::from_secs(5), || used().0 >= 200).await;
    assert!((1..1024).contains(&used().1), "{:?}", used());
    // What it does until its end counts, also since the last look.
    let work = tokio::spawn(async move { ask(&i, "/work").await.map(|a| (a, i)) });
    tokio::time::sleep(Duration::from_millis(20)).await;
    w.pool.restart("meter");
    drop(work.await.unwrap().unwrap());
    w.none_left("meter").await;

    let counted = meter::take();
    let of = |m| {
        let mine = counted
            .iter()
            .filter(|(p, name, _)| p == "meter" && *name == m);
        mine.map(|(_, _, n)| n).sum::<i64>()
    };
    let cpu = of(meter::FUNCTION_CPU_MS);
    assert!((450..10_000).contains(&cpu), "{cpu}");
    assert!(of(meter::FUNCTION_MEMORY_MB_S) >= 1);
    assert_eq!(of(meter::FUNCTION_STARTS), 1);
}

#[tokio::test]
async fn stopping_lets_requests_finish_and_starts_no_more() {
    let w = world(1024, quick()).await;
    let v = w.live("gate", "v1", 60);
    let i = w.pool.get(&v).await.unwrap();
    let slow = async {
        let said = ask(&i, "/slow").await.unwrap();
        (said, Instant::now())
    };
    let stop = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        w.pool.stop_all().await;
        Instant::now()
    };
    let ((said, answered), stopped) = tokio::join!(slow, stop);
    assert_eq!(said, "done");
    assert!(stopped > answered);
    assert!(w.states("gate").is_empty());
    let e = w.pool.get(&v).await.err().unwrap();
    assert_eq!(e, "Floor is restarting");
}

#[tokio::test]
async fn what_an_earlier_floord_left_is_cleaned_up() {
    let w = world(1024, quick()).await;
    let run = w.dir.join("run");
    std::fs::create_dir_all(run.join("4/sock")).unwrap();
    std::fs::write(run.join("4/config.json"), "secrets").unwrap();
    std::fs::write(run.join("kept"), "").unwrap();
    let config = Config {
        run_dir: run.clone(),
        runner: Runner::Process,
        bun: "bun".into(),
        memory_mb: 512,
        starts: 1,
        times: quick(),
    };
    Pool::new(config, w.engine.clone(), w.releases.clone())
        .await
        .unwrap();
    assert!(!run.join("4").exists());
    assert!(run.join("kept").exists());
}

/// What the gateway gets for a request.
#[tokio::test]
async fn requests_start_an_instance_and_are_billed() {
    use axum::http::StatusCode;
    use floor_core::meter::{self, FUNCTION_CALLS, FUNCTION_WALL_MS, Gate};
    use floor_gateway::functions::{Asked, Functions as _};

    let w = world(1024, quick()).await;
    let requests = Requests::new(w.pool.clone());
    let route = Uuid::now_v7();
    let r = requests
        .open(route, Asked::default())
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        (r.status, r.code),
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    );

    let v = w.live("shop", "v1", 1);
    requests.serve(route, v);
    let open = requests
        .open(route, Asked::default())
        .await
        .map_err(|r| r.message)
        .unwrap();
    assert!(open.socket.ends_with("fn.sock"));
    assert_eq!(open.within, Duration::from_secs(60));
    assert_eq!(w.pool.status("shop")[0].in_use, 1);
    tokio::time::sleep(Duration::from_millis(30)).await;
    drop(open);
    assert_eq!(w.pool.status("shop")[0].in_use, 0);
    let used = |all: &[(String, &'static str, i64)], m: &str| {
        all.iter()
            .find(|(p, k, _)| p == "shop" && *k == m)
            .map_or(0, |u| u.2)
    };
    // (Nothing else in these tests takes what's metered.)
    let all = meter::take();
    assert_eq!(used(&all, FUNCTION_CALLS), 1);
    assert!((30..2_000).contains(&used(&all, FUNCTION_WALL_MS)));

    // So many at once, and no more; the next gets in when one is done.
    let mut open = Vec::new();
    let busy = loop {
        match requests.open(route, Asked::default()).await {
            Ok(o) => open.push(o),
            Err(r) => break r,
        }
    };
    assert_eq!(
        (open.len(), busy.code, busy.retry_after),
        (256, "busy", Some(1))
    );
    open.pop();
    drop(
        requests
            .open(route, Asked::default())
            .await
            .map_err(|r| r.code)
            .unwrap(),
    );
    drop(open);

    // Billing's holds: ten a second, then none at all. Neither wakes anything up.
    let gate = |slowed, stopped: &[&str]| {
        let stopped = stopped.iter().map(ToString::to_string).collect();
        meter::set_gates(HashMap::from([("shop".into(), Gate { slowed, stopped })]));
    };
    gate(true, &[]);
    let mut codes = Vec::new();
    for _ in 0..11 {
        codes.push(
            requests
                .open(route, Asked::default())
                .await
                .map_or_else(|r| r.code, |_| "ok"),
        );
    }
    assert_eq!(codes[..10], ["ok"; 10]);
    assert_eq!(codes[10], "too_many");
    gate(false, &[FUNCTION_CALLS]);
    w.none_left("shop").await;
    let r = requests
        .open(route, Asked::default())
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!((r.code, r.retry_after), ("paused", None));
    assert!(w.states("shop").is_empty());
    meter::set_gates(HashMap::new());

    // A version that doesn't start: the caller isn't told why, the project's log is.
    let route = Uuid::now_v7();
    requests.serve(route, w.live("broken", "gone", 1));
    let r = requests
        .open(route, Asked::default())
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!((r.code, r.retry_after), ("unavailable", Some(2)));
    assert!(!r.message.contains("files are gone"));
    assert!(
        w.said("broken")
            .iter()
            .any(|l| l.contains("files are gone"))
    );

    // Not served any more.
    requests.unserve(route);
    assert!(requests.version(route).is_none());
}
