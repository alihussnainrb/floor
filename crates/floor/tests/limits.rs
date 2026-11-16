//! A route's own limits: past its time the caller gets a 504; over its body size, a 413.

use std::time::{Duration, Instant};

use floor::testing::TestApp;
use floor::{App, Auth, Cx, Limits, Method, Result};

async fn slow(_cx: Cx) -> Result<&'static str> {
    tokio::time::sleep(Duration::from_secs(3)).await;
    Ok("late")
}

async fn quick(_cx: Cx) -> Result<&'static str> {
    Ok("ok")
}

#[tokio::test]
async fn a_route_past_its_time_answers_504() {
    let mut app = App::new("limits", "0.1.0");
    let one_second = Limits {
        body: Some(1024),
        timeout_ms: Some(1_000),
    };
    app.route_with(Method::GET, "/api/slow", Auth::Public, one_second, slow);
    app.route_with(Method::POST, "/api/quick", Auth::Public, one_second, quick);
    let t = TestApp::start(app).await;

    let started = Instant::now();
    let r = t.get("/api/slow", None).await;
    assert_eq!(r.status, 504, "{}", r.text());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "it didn't wait for the handler"
    );

    let small = t
        .post("/api/quick", None, serde_json::json!({ "x": "y" }))
        .await;
    assert_eq!(small.status, 200);
    let big = t
        .post(
            "/api/quick",
            None,
            serde_json::json!({ "x": "y".repeat(2000) }),
        )
        .await;
    assert_eq!(big.status, 413, "{}", big.text());
    t.close().await;
}
