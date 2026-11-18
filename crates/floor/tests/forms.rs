//! Requests beyond JSON: multipart forms, raw bodies, repeated query keys, a WebSocket's query,
//! and the services SAC's port asked for (cameras, device claims and tokens, people, file names).

use floor::link::Call;
use floor::testing::{FormPart, TestApp};
use floor::ws::Socket;
use floor::{App, Auth, Body, Cx, Headers, Json, Method, Multipart, Query, RawQuery, Result};
use serde::Deserialize;
use serde_json::{Value, json};

async fn upload(cx: Cx, form: Multipart) -> Result<Json<Value>> {
    let doc = form
        .file("document")
        .ok_or_else(|| floor::Error::bad_request("a document is needed"))?;
    let link = cx
        .download_url_as("docs/1", doc.filename.as_deref().unwrap_or("file"), None)
        .await?;
    Ok(Json(json!({
        "title": form.text("title"),
        "file": doc.filename,
        "type": doc.content_type,
        "size": doc.data.len(),
        "first": doc.data[0],
        "tags": form.all("tag").map(|p| p.text()).collect::<Vec<_>>(),
        "link": link.url,
    })))
}

async fn raw(_cx: Cx, Headers(h): Headers, Body(b): Body) -> Result<Json<Value>> {
    Ok(Json(json!({
        "type": h.get("content-type").and_then(|v| v.to_str().ok()),
        "size": b.len(),
    })))
}

#[derive(Deserialize, floor::Type)]
struct Filter {
    vehicle: Vec<i64>,
    lane: Option<String>,
}

async fn filter(_cx: Cx, Query(f): Query<Filter>, RawQuery(q): RawQuery) -> Result<Json<Value>> {
    Ok(Json(
        json!({ "vehicle": f.vehicle, "lane": f.lane, "raw": q }),
    ))
}

async fn pairs(_cx: Cx, Query(p): Query<Vec<(String, String)>>) -> Result<Json<Value>> {
    Ok(Json(json!(p)))
}

#[derive(Deserialize)]
struct Live {
    lanes: Vec<i64>,
}

async fn live(_cx: Cx, mut socket: Socket) -> Result<()> {
    let q: Live = socket.query()?;
    socket
        .send_json(&json!({ "lanes": q.lanes, "raw": socket.query_string() }))
        .await?;
    while socket.recv().await.is_some() {}
    Ok(())
}

async fn admin(cx: Cx) -> Result<Json<Value>> {
    let cam = cx
        .register_camera(
            floor::Camera::new("gate-2-entry", "nano-2", "cam1")
                .label("Gate 2 entry")
                .record(14),
        )
        .await?;
    let claimed = cx
        .claim_device(&json!({
            "hardware_id": "nano-9",
            "public_key": { "kty": "EC", "crv": "P-256", "x": "x", "y": "y" },
            "claim_code": "GATE-2-ABCD",
        }))
        .await?;
    let token = cx
        .device_token(
            &json!({ "assertion": "test/nano-9" }),
            Some("https://sac.test/api/devices/token"),
        )
        .await?;
    let nobody = cx.person("nobody@example.com").await?;
    cx.grant(floor::Access::new("guard@example.com", "guard").name("Guard"))
        .await?;
    let guard = cx.person("guard@example.com").await?;
    cx.remove_camera("gate-2-entry").await?;
    Ok(Json(json!({
        "camera": cam.name,
        "claimed": claimed.status,
        "mqtt": token.mqtt_username,
        "nobody": nobody.is_none(),
        "guard": guard.map(|p| (p.status, p.role)),
        "cameras_left": cx.cameras().await?.len(),
    })))
}

fn app() -> App {
    let mut app = App::new("forms", "0.1.0");
    app.route(Method::POST, "/api/documents", Auth::Public, upload);
    app.route(Method::POST, "/api/raw", Auth::Public, raw);
    app.route(Method::GET, "/api/filter", Auth::Public, filter);
    app.route(Method::GET, "/api/pairs", Auth::Public, pairs);
    app.route(Method::POST, "/api/admin", Auth::Public, admin);
    app.ws("/api/live", Auth::SignedIn, live);
    app
}

#[test]
fn multipart_parses_fields_and_files() {
    let body = b"preamble\r\n--XyZ\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nInsurance\r\n--XyZ\r\nContent-Disposition: form-data; name=\"document\"; filename=\"policy 2026.pdf\"\r\nContent-Type: application/pdf\r\n\r\n%PDF\r\n--XyZ-ish\r\n--XyZ--\r\n";
    let f = Multipart::parse("XyZ", body).unwrap();
    assert_eq!(f.parts.len(), 2);
    assert_eq!(f.text("title").as_deref(), Some("Insurance"));
    let d = f.file("document").unwrap();
    assert_eq!(d.filename.as_deref(), Some("policy 2026.pdf"));
    assert_eq!(d.content_type.as_deref(), Some("application/pdf"));
    // A line that only starts like the boundary is part of the data.
    assert_eq!(&d.data[..], b"%PDF\r\n--XyZ-ish");
    assert!(Multipart::parse("XyZ", b"--XyZ\r\nno end").is_err());
}

#[tokio::test]
async fn forms_raw_bodies_queries_and_sockets() {
    let t = TestApp::start(app()).await;

    let pdf = [0x25u8, 0x50, 0x44, 0x46, 0x00, 0xff];
    let r = t
        .post_form(
            "/api/documents",
            None,
            &[
                FormPart::text("title", "Insurance"),
                FormPart::text("tag", "car"),
                FormPart::text("tag", "2026"),
                FormPart::file("document", "policy.pdf", "application/pdf", &pdf),
            ],
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    let v: Value = r.json();
    assert_eq!(v["title"], json!("Insurance"));
    assert_eq!(v["file"], json!("policy.pdf"));
    assert_eq!(v["type"], json!("application/pdf"));
    assert_eq!(v["size"], json!(6));
    assert_eq!(v["first"], json!(0x25));
    assert_eq!(v["tags"], json!(["car", "2026"]));
    assert!(t.calls().iter().any(|c| matches!(
        c,
        Call::BlobDownloadUrl { json } if json.contains("\"filename\":\"policy.pdf\"")
    )));
    // JSON where a form is wanted is a 400 that says so.
    let r = t.post("/api/documents", None, json!({})).await;
    assert_eq!(r.status, 400);
    assert!(r.text().contains("multipart/form-data"));

    let r = t
        .send_raw(
            Method::POST,
            "/api/raw",
            None,
            "image/jpeg",
            vec![0xffu8, 0xd8, 0xff],
        )
        .await;
    assert_eq!(
        r.json::<Value>(),
        json!({ "type": "image/jpeg", "size": 3 })
    );

    let r = t.get("/api/filter?vehicle=1&vehicle=2&lane=in", None).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.json::<Value>(),
        json!({ "vehicle": [1, 2], "lane": "in", "raw": "vehicle=1&vehicle=2&lane=in" })
    );
    let r = t.get("/api/filter?vehicle=3", None).await;
    assert_eq!(r.json::<Value>()["vehicle"], json!([3]));
    let r = t.get("/api/pairs?a=1&a=2&b=x", None).await;
    assert_eq!(
        r.json::<Value>(),
        json!([["a", "1"], ["a", "2"], ["b", "x"]])
    );

    let token = t.sign_in(&["guard"]);
    let mut s = t
        .ws(
            &format!("/api/live?lanes=1&lanes=4&access_token={token}"),
            None,
        )
        .await
        .unwrap();
    let hello = s.recv_json().await.unwrap();
    assert_eq!(hello, json!({ "lanes": [1, 4], "raw": "lanes=1&lanes=4" }));
    s.close().await;

    t.add_device("nano-2", json!({}));
    let r = t.post("/api/admin", None, json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.json::<Value>(),
        json!({
            "camera": "gate-2-entry", "claimed": "active", "mqtt": "test:nano-9",
            "nobody": true, "guard": ["invited", "guard"], "cameras_left": 0,
        })
    );
    assert!(t.calls().iter().any(|c| matches!(
        c,
        Call::DeviceToken { audience: Some(a), .. } if a == "https://sac.test/api/devices/token"
    )));
    t.close().await;
}
