//! F7: a TypeScript route and a Rust route share a table and a channel in one backend.

use floor::testing::TestApp;
use serde_json::{Value, json};

#[tokio::test]
async fn rust_and_typescript_share_a_table_and_a_channel() {
    let t = TestApp::start(notes::app()).await;
    let admin = t.sign_in(&["admin"]);

    // Rust writes a note…
    let r = t
        .post("/api/notes", Some(&admin), json!({ "text": "first" }))
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    // …TypeScript reads the same table, through the same pool, with the caller's permissions.
    let s = t.get("/api/notes/summary", Some(&admin)).await;
    assert_eq!(s.status, 200, "{}", s.text());
    assert_eq!(
        s.json::<Value>(),
        json!({ "notes": 1, "longest": "first", "mine": true })
    );

    // TypeScript writes one and publishes it on the channel Rust declared…
    let a = t
        .post(
            "/api/notes/announce",
            Some(&admin),
            json!({ "text": "from typescript" }),
        )
        .await;
    assert_eq!(a.status, 201, "{}", a.text());
    assert_eq!(
        a.json::<Value>(),
        json!({ "id": 2, "text": "from typescript" })
    );
    // …Rust reads it.
    let all = t.get("/api/notes", Some(&admin)).await.json::<Value>();
    assert_eq!(
        all,
        json!([{ "id": 1, "text": "first" }, { "id": 2, "text": "from typescript" }])
    );
    let on_channel: Vec<Value> = t
        .published()
        .into_iter()
        .filter(|(c, _)| c.ends_with("notes"))
        .map(|(_, m)| m)
        .collect();
    assert_eq!(
        on_channel,
        vec![
            json!({ "id": 1, "text": "first" }),
            json!({ "id": 2, "text": "from typescript" })
        ]
    );

    // A TypeScript route is checked like a Rust one, and its errors are statuses.
    assert_eq!(t.get("/api/notes/summary", None).await.status, 401);
    let guest = t.sign_in(&["guest"]);
    assert_eq!(t.get("/api/notes/summary", Some(&guest)).await.status, 403);
    let empty = t
        .post("/api/notes/announce", Some(&admin), json!({ "text": " " }))
        .await;
    assert_eq!(
        (empty.status, empty.json::<Value>()),
        (400, json!({ "error": "say something" }))
    );

    // The manifest lists them with the Rust routes.
    let d = notes::app().describe();
    let paths: Vec<String> = d["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["method"].as_str().unwrap(),
                r["path"].as_str().unwrap()
            )
        })
        .collect();
    for want in [
        "POST /api/notes",
        "GET /api/notes",
        "GET /api/notes/summary",
        "POST /api/notes/announce",
    ] {
        assert!(paths.contains(&want.to_owned()), "{want} in {paths:?}");
    }
    t.close().await;
}
