//! Floor's services through `Cx` (messages, blob URLs, devices, AI) and `#[cron]` handlers, on
//! the fake Floor.

use floor::link::{Call, TriggerSpec};
use floor::services::Sent;
use floor::testing::TestApp;
use floor::{App, Auth, Chat, Cx, Json, Method, Notification, Result, Upload};
use serde_json::{Value, json};

/// A gate goes offline: tell the guard, ask the model for a summary, turn on its fallback.
async fn nightly(cx: Cx) -> Result<()> {
    let gate = cx.device_info("gate-3").await?;
    if gate.health.as_ref().and_then(|h| h["relay"].as_str()) == Some("stuck") {
        let summary = cx
            .chat(Chat::new("Gate 3's relay is stuck").system("One line"))
            .await?;
        cx.notify(
            Notification::whatsapp("+923001234567")
                .template("gate-alert")
                .var("gate", &gate.name)
                .var("summary", &summary.text)
                .idempotency_key("gate-3-nightly"),
        )
        .await?;
        let mut set = serde_json::Map::new();
        set.insert("fallback".into(), json!(true));
        let config = cx.set_device_config("gate-3", set, &["schedule"]).await?;
        assert_eq!(config.desired["fallback"], json!(true));
    }
    Ok(())
}

async fn upload(cx: Cx) -> Result<Json<Value>> {
    let up = cx
        .upload_url(Upload::new("receipts/1.jpg", 2048).content_type("image/jpeg"))
        .await?;
    let down = cx.download_url("receipts/1.jpg", None).await?;
    let plate = cx.ocr(vec![0xff, 0xd8]).await?;
    Ok(Json(
        json!({ "put": up.method, "url": up.url, "get": down.method, "plate": plate.text }),
    ))
}

async fn email(cx: Cx) -> Result<Json<Value>> {
    let sent: Sent = cx
        .notify(
            Notification::email("ali@example.com")
                .subject("Visit approved")
                .text("LEB-4821 may enter"),
        )
        .await?;
    Ok(Json(serde_json::to_value(sent)?))
}

fn app() -> App {
    let mut app = App::new("services", "0.1.0");
    app.cron("reports.nightly", "0 2 * * *", None, nightly);
    app.cron("reports.weekly", "@weekly", Some("UTC"), nightly);
    app.route(Method::POST, "/api/upload", Auth::Public, upload);
    app.route(Method::POST, "/api/email", Auth::Public, email);
    app
}

#[tokio::test]
async fn cron_schedules_are_announced_and_run_as_jobs() {
    let a = app();
    assert!(a.check().is_ok());
    let triggers = a.triggers();
    assert!(triggers.contains(&TriggerSpec::Cron {
        name: "reports.nightly".into(),
        schedule: "0 2 * * *".into(),
        timezone: None,
    }));
    assert!(triggers.contains(&TriggerSpec::Cron {
        name: "reports.weekly".into(),
        schedule: "@weekly".into(),
        timezone: Some("UTC".into()),
    }));
    assert_eq!(a.describe()["cron"][1]["timezone"], json!("UTC"));

    let t = TestApp::start(a).await;
    t.add_device("gate-3", json!({ "relay": "stuck" }));
    t.answer_chat("Gate 3 can't open: its relay is stuck.");
    t.cron("reports.nightly").await.unwrap();

    let sent = t.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].channel.as_deref(), Some("whatsapp"));
    assert_eq!(sent[0].template.as_deref(), Some("gate-alert"));
    assert_eq!(
        sent[0].vars["summary"],
        json!("Gate 3 can't open: its relay is stuck.")
    );
    assert!(t.calls().iter().any(|c| matches!(
        c,
        Call::DeviceConfig { device, json } if device == "gate-3" && json.contains("\"remove\":[\"schedule\"]")
    )));

    // A cron run with no handler fails like an unknown queue.
    assert!(t.cron("reports.missing").await.is_err());
    t.close().await;
}

#[tokio::test]
async fn blob_urls_ocr_and_messages_come_from_floor() {
    let t = TestApp::start(app()).await;
    t.set_ocr_text("LEB-4821");
    let r = t.post("/api/upload", None, json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.json::<Value>(),
        json!({
            "put": "PUT",
            "url": "https://blob.test/test/receipts/1.jpg?signed",
            "get": "GET",
            "plate": "LEB-4821",
        })
    );
    assert!(t.calls().iter().any(|c| matches!(
        c,
        Call::BlobUploadUrl { json } if json.contains("\"size\":2048") && json.contains("image/jpeg")
    )));

    let r = t.post("/api/email", None, json!({})).await;
    let sent: Value = r.json();
    assert_eq!(
        (sent["channel"].clone(), sent["status"].clone()),
        (json!("email"), json!("queued"))
    );
    assert_eq!(t.sent()[0].subject.as_deref(), Some("Visit approved"));
    t.close().await;
}

#[test]
fn floor_queues_are_reserved() {
    async fn h(_cx: Cx, _job: floor::Job<Value>) -> Result<()> {
        Ok(())
    }
    let mut a = App::new("x", "0.1.0");
    a.job("floor.cron.x", 1, h);
    assert!(a.check().unwrap_err().contains("Floor's own"));
    let mut a = App::new("x", "0.1.0");
    a.cron("same", "@daily", None, nightly);
    a.cron("same", "@hourly", None, nightly);
    assert!(a.check().unwrap_err().contains("two cron handlers"));
}

/// A WhatsApp message comes in: answer it, and approve the gate it names.
async fn whatsapp_in(cx: Cx, e: floor::Event<Value>) -> Result<()> {
    let text = e.body["text"].as_str().unwrap_or_default();
    if let Some(gate) = text.strip_prefix("approve ") {
        let d = cx.approve_device(gate, None).await?;
        cx.notify(
            Notification::whatsapp(e.body["from"].as_str().unwrap_or_default())
                .from("support")
                .text(format!("{} is {}", d.name, d.status)),
        )
        .await?;
    }
    Ok(())
}

/// The admin pages SAC has: devices, cameras, people and what a role may do.
async fn admin(cx: Cx) -> Result<Json<Value>> {
    let pending = cx.devices(Some("pending")).await?;
    cx.revoke_device(&pending[0].hardware_id).await?;
    let codes = cx
        .claim_codes(floor::ClaimCodes::new(2).label("batch 7").auto_approve())
        .await?;
    let cameras = cx.cameras().await?;
    let lease = cx.open_lease(&["gate-1-entry"], "Ayesha").await?;
    cx.renew_lease(&lease.id).await?;
    cx.end_lease(&lease.id).await?;
    let invited = cx
        .grant(floor::Access::new("Ayesha@Example.com", "warden").name("Ayesha Khan"))
        .await?;
    let again = cx
        .grant(floor::Access::new("ayesha@example.com", "guard"))
        .await?;
    Ok(Json(json!({
        "pending": pending.len(),
        "codes": codes.codes.len(),
        "cameras": cameras.iter().map(|c| &c.name).collect::<Vec<_>>(),
        "whep": lease.cameras[0].whep_url,
        "invite_url": invited.invite_url,
        "again": again.invite_url,
        "role": again.role,
        "permissions": cx.permissions(),
    })))
}

#[tokio::test]
async fn events_reach_event_handlers_and_admin_calls_reach_floor() {
    let mut a = App::new("admin", "0.1.0");
    a.event(&["message.received"], whatsapp_in);
    a.route(Method::GET, "/api/admin", Auth::SignedIn, admin);
    a.permissions(floor::Permissions::new(&[
        ("gates:open", &["guard", "warden"]),
        ("people:invite", &["warden"]),
    ]));
    assert!(a.triggers().contains(&TriggerSpec::Event {
        patterns: vec!["message.received".into()],
    }));
    assert_eq!(a.describe()["events"], json!([["message.received"]]));

    let t = TestApp::start(a).await;
    t.add_pending_device("gate-7");
    t.event(
        "message.received",
        json!({ "channel": "whatsapp", "from": "+923001234567", "text": "approve gate-7" }),
    )
    .await
    .unwrap();
    // Another type isn't handled here.
    t.event("alert.fired", json!({})).await.unwrap();
    let sent = t.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].text.as_deref(), Some("gate-7 is active"));
    assert_eq!(sent[0].from.as_deref(), Some("support"));

    t.add_pending_device("gate-8");
    t.add_camera("gate-1-entry", "Gate 1 entry");
    let token = t.sign_in(&["guard"]);
    let r = t.get("/api/admin", Some(&token)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let v: Value = r.json();
    assert_eq!(v["pending"], json!(1));
    assert_eq!(v["codes"], json!(2));
    assert_eq!(v["cameras"], json!(["gate-1-entry"]));
    assert_eq!(
        v["whep"],
        json!("https://media.test/test/gate-1-entry/whep")
    );
    assert!(
        v["invite_url"]
            .as_str()
            .unwrap()
            .contains("#type=invite&token=")
    );
    assert_eq!(v["again"], Value::Null);
    assert_eq!(v["role"], json!("guard"));
    assert_eq!(v["permissions"], json!(["gates:open"]));
    assert_eq!(t.access("ayesha@example.com"), Some(Some("guard".into())));
    assert!(t.calls().iter().any(|c| matches!(
        c,
        Call::DeviceClaimCodes { json } if json.contains("\"auto_approve\":true")
    )));
    t.close().await;
}
