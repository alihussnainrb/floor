# usefloor-device

Floor's device SDK for Linux devices and gateways (Raspberry Pi, Jetson, industrial PCs): the
device side of Floor's protocol, so firmware gets it right without reading the server.

A device that only has to be on Floor and reachable needs no code: use
[floor-agent](https://usefloor.dev/docs/services/floor-connect), the ready program built from this
crate (feature `agent`).

```toml
[dependencies]
usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.4.0" }
```

```rust
use floor_device::{Config, Device, DeviceKey, Event, Outbox};
use serde_json::json;

let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;
let device = Device::new(
    // Your project's address: copy it from the console.
    Config::new("https://sl.floor.example", "sl", "SL-GW-0142")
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
        // Kept until Floor has it: sent at once while online, in batches after an outage.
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
  hourly device token renewed 5-15 minutes before it ends, while the connection goes on.
- **MQTT:** over TLS (`mqtts://…:8883`), and by itself over WebSocket (`wss://<host>/mqtt`) where
  only HTTPS gets out. Reconnects spread with jitter, so a fleet doesn't come back at once.
- **Bad networks:** it keeps trying for as long as it takes, waits longer on a link too slow for
  what's sent, and goes by Floor's clock when the device's own is wrong.
- **Outbox:** every reading waits in it until Floor has stored it: 50,000 readings or 8 MiB, in
  memory, or with `spool(path)` also in a file that survives a power cut. Command answers,
  reported settings and events wait there too. Batches adapt to the link. Full, the oldest
  reading goes first. `Publisher::outbox()` says what it holds, sent and dropped.
- **Knowing it arrived:** `publish_and_wait` returns once Floor has the message, so a slow link
  gets the newest camera picture rather than a queue of old ones.
- **Messages it can't read** are dropped with a `tracing` warning that says why.
- **Spool:** an append-only journal, written every 5 s (`save_every`), so a day offline costs an
  SD card megabytes, not gigabytes. A power cut loses at most the readings since the last write.
  When the disk is full or broken the readings stay in memory, and it tries again every minute.
- **Time:** readings are stamped when they're made, a millisecond apart at least. When the clock
  is set or corrected later, the ones already waiting move with it.
- **Settings, commands, releases:** each handed over once. `OtaOffer::download_file` fetches an
  image to disk and carries on where it stopped after a broken link or a restart;
  `verify_digest` checks its signature.
- **Gateways:** `Gateway` speaks for many devices behind a radio, each with its own identity.
- **Floor Connect** (feature `connect`): answer shells and single commands with a
  `ConnectPolicy`. Off unless the device sets one. They get a clean environment, not the
  agent's variables, and a command that runs out of time ends with everything it started.
  `ConnectPolicy::screen` names the command that shows the device's screen, such as
  `floor-agent screen`.

The protocol is in [docs/devices.md](../docs/devices.md). [tests/links.rs](tests/links.rs) runs
the SDK over links that go silent, crawl, or cut in the middle of a message. End-to-end tests
against a running Floor: see the header of [tests/e2e.rs](tests/e2e.rs). To see how a whole
fleet behaves when Floor or the network goes away, use [examples/fleet.rs](examples/fleet.rs).
