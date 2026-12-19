# usefloor-device

Floor's device SDK for Linux devices and gateways (Raspberry Pi, Jetson, industrial PCs): the
device side of Floor's protocol, so firmware gets it right without reading the server.

```rust
use floor_device::{Config, Device, DeviceKey, Event, Outbox};
use serde_json::json;

let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;
let device = Device::new(
    Config::new("https://usefloor.dev", "sl", "SL-GW-0142")
        .claim_code("K4M7-77Q2-X9AB")
        .kind("sl-gateway")
        .outbox(Outbox::new().spool("/var/lib/floor/outbox")),
    key,
)?;
device.claim().await?;
let mut conn = device.connect_when_approved().await?;
let readings = conn.publisher();
tokio::spawn(async move {
    loop {
        // Online: sent at once. Offline: kept, and sent in batches once back.
        readings.telemetry(&json!({ "temp_c": 21.5 })).await.ok();
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    }
});
while let Some(event) = conn.next().await {
    match event {
        Event::Command(cmd) => cmd.ack(json!({ "done": true })).await?,
        Event::Config(desired) => desired.report_applied().await?,
        _ => {}
    }
}
```

- **Claim and tokens:** a P-256 key made on first boot; claim codes or factory certificates; the
  hourly device token renewed 5-15 minutes before it ends.
- **MQTT:** over TLS (`mqtts://…:8883`), or WebSocket (`wss://<host>/mqtt`) where only HTTPS gets
  out. Reconnects spread with jitter, so a fleet doesn't come back at once.
- **Outbox:** readings taken offline wait (in memory, or a spool file that survives a restart)
  and go as `telemetry/batch` messages once connected, each removed once the broker
  acknowledged it. `Publisher::outbox()` says what it holds and dropped.
- **Settings, commands, releases:** each handed over once; `OtaOffer::download_to` streams an
  image to disk and `verify_digest` checks its signature.
- **Gateways:** `Gateway` speaks for many devices behind a radio, each with its own identity.
- **Floor Connect** (feature `connect`): answer a person's shell session with a
  `ConnectPolicy`. Off unless the device sets one.

The protocol is in [docs/devices.md](../docs/devices.md). End-to-end tests against a running
Floor: see the header of [tests/e2e.rs](tests/e2e.rs).
