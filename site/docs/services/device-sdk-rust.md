---
title: "Device SDK for Rust"
description: "Run Floor's device protocol on Linux devices and gateways: an async Rust crate for the claim, token renewal, MQTT, readings that survive an outage, commands, settings and updates, and for gateways speaking for the devices behind them."
---

The Rust SDK is the device side of Floor for Linux: gateways, single-board computers, edge boxes. For a device that only needs to be on Floor and reachable, with no code of your own, use the ready program [floor-agent](/docs/services/floor-connect) instead.

You give the SDK a key and a few settings. It claims the device, gets the one-hour token, connects to Floor's MQTT broker over TLS, renews the token before it ends and connects again after a drop. Every reading waits in an outbox until Floor has stored it. You get a stream of events: commands, settings and release offers. A **gateway** does the same for several devices at once, such as nodes behind a radio, each with its own identity in Floor.

It runs on tokio. It lives in Floor's repository under [`sdk-device-rs/`](https://github.com/alihussnainrb/floor/tree/main/sdk-device-rs) and isn't on crates.io yet. [Devices and MQTT](/docs/services/devices-and-mqtt) explains the protocol it speaks.

## 1. Add it

```toml
[dependencies]
floor-device = { package = "usefloor-device", git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.4.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
serde_json = "1"
```

The crate is called `usefloor-device`; in code it's `floor_device`.

## 2. Claim and connect

```rust
use floor_device::{Config, Device, DeviceKey, Event, Outbox};
use serde_json::json;

#[tokio::main]
async fn main() -> floor_device::Result<()> {
    // Made on first boot (64 hex characters, readable only by its owner), then kept.
    let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;

    let device = Device::new(
        // Your project's address: copy it from the console.
        Config::new("https://sl.floor.example", "sl", "SL-GW-0142")
            .claim_code("K4M7-77Q2-X9AB")      // from the label; leave it out to wait for approval
            .kind("sl-gateway")
            .firmware_version("3.0.11")
            .outbox(Outbox::new().spool("/var/lib/floor/outbox")),   // readings survive a power cut
        key,
    )?;

    let claim = device.claim().await?;          // harmless to repeat with the same key
    println!("{:?}, key {}", claim.status, claim.key_fingerprint);

    let mut conn = device.connect_when_approved().await?;
    while let Some(event) = conn.next().await {
        match event {
            Event::Connected => conn.health(&json!({ "uptime_s": 12 })).await?,
            Event::Command(cmd) if cmd.name == "relay.set" => {
                cmd.ack(json!({ "switch": cmd.args["switch"], "state": "on" })).await?
            }
            Event::Command(cmd) => cmd.fail("unknown command").await?,
            Event::Config(desired) => desired.report_applied().await?,
            Event::Revoked => break,
            _ => {}
        }
    }
    Ok(())
}
```

- **`connect_when_approved`** asks for a token every two minutes while the device waits for an operator (`Config::approval_retry` changes that). `connect` returns `Error::Pending` instead.
- **The connection** subscribes to `cmd`, `config` and `ota`. It gets a new token 5 to 15 minutes before the old one ends, while the connection goes on, then reconnects once with it. If Floor can't be reached for it, the connection stays and it tries again. After a drop it reconnects within 5 seconds, then with a backoff of 1 to 60 seconds, all at random moments so a fleet doesn't come back at once. `Event::Connected` and `Event::Disconnected` tell you when.
- **`Event::Revoked`** means an operator revoked the device. The connection stops; the device needs a new key and a new claim (a factory reset).
- **The MQTT address** comes from the URL: `mqtts://<host>:8883` for `https`, `mqtt://<host>:1883` for `http`. Set it with `Config::mqtt` when the broker is elsewhere. TLS checks the broker's certificate against the public web roots.
- **Bad networks** need nothing from you. Where port 8883 is closed, it goes over WebSocket on port 443 (`wss://<host>/mqtt`) after two failed tries, unless you set the address yourself. On a link too slow for what you send, it waits up to 4 times longer for answers. It never gives up. This needs version 0.4.
- **The key file** is the same format `floor devices simulate` keeps. To keep the key in a TPM or secure element instead, use `DeviceKey::from_bytes` and `to_bytes`.

## 3. Publish

```rust
// Kept until Floor has stored it, online or not:
conn.telemetry(&json!({ "temp_c": 21.5, "lamps_on": 4 })).await?;
conn.publisher().event(&json!({ "id": "door-831", "door": "forced" })).await?;

// For right now only:
conn.health(&json!({ "uptime_s": 86400, "rssi_dbm": -71 })).await?;
conn.publish("app/display", b"hello".to_vec(), floor_device::QoS::AtLeastOnce, false).await?;
```

`conn.publisher()` is a cheap handle you can clone into other tasks to publish from them while one task reads events.

### Readings survive an outage

**`telemetry` stamps each reading** with the time it was taken (`ts`) and puts it in the outbox. Online it leaves at once. It stays in the outbox until Floor has stored it, because a connection that just died can look alive for a minute. After an outage the backlog goes in batches of up to 500, and Floor files each reading at its own time.

```rust
Outbox::new()
    .capacity(200_000)                        // default 50,000 readings
    .max_bytes(64 * 1024 * 1024)              // default 8 MiB
    .spool("/var/lib/floor/outbox")           // also in a file; one for each device
```

- **Full,** the outbox drops the oldest reading first. It drops readings over 6 days old too, because Floor files a reading at its own time only up to 7 days back.
- **`spool`** keeps it in a file, so readings survive a restart. New readings are added to the file every 5 seconds while they wait, the most a power cut can lose. Nothing is written while the device keeps up, so an SD card lasts.
- **`conn.publisher().outbox()`** says how many readings wait, were sent and were dropped. Put the numbers in `health` to see them in the console.
- **Events,** command answers, reported settings and update progress wait in the outbox too, ahead of the readings. An event can arrive twice when a connection breaks at the wrong moment, so give it an `id` if that matters. A reading sent twice is stored once.
- **`telemetry_batch`** takes readings the device collected itself, such as a sensor's buffer. Give each its own `ts`.
- **A clock that's set late** is fine: readings taken before it was right move to their correct time.

`health` and `publish` aren't kept. While the connection is down they fail with `Error::NotConnected`. `Config::no_outbox` does the same for telemetry.

### Only the newest, on a slow link

`publish` returns once the message is in the queue of what's to be sent, not when it has left. On slow internet, a camera that publishes every picture fills that queue, and the pictures arrive later and later. **`publish_and_wait`** returns once Floor has the message, so send one, wait, and then send the newest:

```rust
let p = conn.publisher();
tokio::spawn(async move {
    loop {
        let picture = camera.newest().await;          // skips the ones taken meanwhile
        match tokio::time::timeout(Duration::from_secs(30), p.publish_and_wait("app/preview", picture, false)).await {
            Ok(Ok(())) => {}                          // Floor has it
            _ => tokio::time::sleep(Duration::from_secs(1)).await,   // offline, or too slow
        }
    }
});
```

- **It sends at QoS 1,** and fails with `Error::NotConnected` when the connection is down or drops on the way. It doesn't send the message again.
- **Call it in a task of its own,** not in the one that reads `conn.next()`: the answer comes in with the events.
- **A message is at most 256 KiB,** topic included.

It's new in 0.4.

## 4. Commands, settings and updates

- **`Event::Command(cmd)`** has `cmd.name` and `cmd.args` (JSON). Answer with `cmd.ack(result)` or `cmd.fail(reason)` within the command's timeout (30 seconds by default). Commands past their `expires_at` are dropped before you see them, with a warning in the log.
- **`Event::Config(desired)`** has `desired.version` and `desired.config` (a JSON object). Apply what you can, then call `desired.report_applied()`, or `desired.report(&running)` with only what you applied. The settings are retained, so they come again on every connect; the connection hands each version over once.
- **`Event::Ota(Some(offer))`** is a firmware or model release. `Event::Ota(None)` means it was withdrawn.

```rust
use floor_device::{OtaState, VerifyingKey};

Event::Ota(Some(offer)) => {
    offer.report(OtaState::Downloading(Some(0))).await?;
    let image = std::path::Path::new("/var/lib/floor/update.img");
    let digest = offer.download_file(image, |_done, _size| {}).await?;   // checks the size and SHA-256
    offer.verify_digest(&digest, &RELEASE_KEY)?;    // the signing key built into your firmware
    offer.report(OtaState::Installing).await?;
    install_to_spare_partition(image)?;
    // After the new image boots:
    offer.report(OtaState::Installed(offer.version.clone())).await?;
}
```

**A message the SDK can't read is dropped with a warning** that says its topic and what's wrong, such as a command whose `id` is a number. The SDK logs with `tracing`: set up a subscriber (`tracing_subscriber::fmt().init()`) to see it. [Moving a device that has its own MQTT code](/docs/services/move-a-device) has the formats.

`download_file` streams the image to disk and goes on where it stopped after a broken link, a restart or a power cut. `download_to` streams into anything you can write to, such as a partition, and `download` keeps a small file in memory. Report `OtaState::Failed` or `OtaState::RolledBack` when it doesn't take. [Releases](https://github.com/alihussnainrb/floor/blob/main/docs/releases.md) has the rollout side.

## A shell from Floor

With the crate's `connect` feature, the device answers [Floor Connect](/docs/services/floor-connect): your team opens a shell on it or runs a command there, and AI tools read its logs and health, or control it once an owner allows that. The device dials out, so it needs no open port. It's off unless the device asks for it:

```rust
use floor_device::ConnectPolicy;

Config::new("https://sl.floor.example", "sl", "SL-GW-0142")
    .connect(ConnectPolicy::shell("/usr/sbin/runuser").args(["-l", "floor"]).max_sessions(2))
```

Shells and commands run as the user you choose and get a clean environment, so secrets in your program's variables don't reach them. The program you give has to take a shell's `-c <command>`, as `sh`, `bash`, `runuser -l <user>` and `su -l <user>` do. `max_sessions` counts shells and commands together.

`Event::Connect` tells you when a session starts, ends or is refused. A command that runs out of time is ended with everything it started.

Versions before 0.3 answer shells only.

### The screen

A policy can also name a command that shows the device's screen. It has to be a VNC server that talks over its own input and output, without a password. Since 0.4 floor-agent is one, so put it on the device beside your program and don't install it as a service:

```rust
ConnectPolicy::shell("/usr/sbin/runuser")
    .args(["-l", "pi"])
    .screen("exec /usr/local/bin/floor-agent screen")
```

The command runs like any other of the policy's, as the user whose desktop is on the screen. If the device already has a VNC server that listens only to itself, `nc 127.0.0.1 5900` passes that on. Without `screen` the device never shows its screen. A screen counts as a session for `max_sessions`.

Screenshots run `floor-agent screenshot` as a command, so they need the program at `/usr/local/bin/floor-agent` or in the user's `PATH`.

## Gateways

Floor confines each device token to its own `<project>/<hardware id>/` topics, so a gateway doesn't borrow its own identity for the devices behind it. It holds a key for each and runs each through the whole protocol: its own claim, token and MQTT connection. Each shows in the console as a device of its own, with its own presence, health, settings, commands and releases.

```rust
use floor_device::{Config, Event, Gateway};
use serde_json::json;

let mut gw = Gateway::new("/var/lib/floor/keys");    // one key file per device, made on first add
for node in ["SL-SW-0001", "SL-SW-0002"] {
    gw.add(Config::new("https://sl.floor.example", "sl", node).kind("sl-switch")).await?;
}

// Publish as one of them:
if let Some(p) = gw.publisher("SL-SW-0001") {
    p.telemetry(&json!({ "on": true })).await?;
}

// Events of every device, with the hardware ID:
while let Some((node, event)) = gw.next().await {
    match event {
        Event::Command(cmd) => {
            // Pass it over the radio to `node`, then answer.
            cmd.ack(json!({ "relayed": true })).await?;
        }
        Event::Waiting => println!("{node} waits for approval"),
        _ => {}
    }
}
```

A device added without a claim code waits for approval, sending `Event::Waiting`, and connects by itself once an operator lets it in. `gw.remove(node)` disconnects one; Floor keeps it until you revoke it there. Each device costs one MQTT connection, so a gateway with hundreds of nodes has hundreds of connections.

## Errors

| Error | Means |
|---|---|
| `Pending` | Waiting for approval |
| `Revoked` | Revoked: no tokens until it claims again with a new key |
| `Refused(reason)` | The project rejected this key or certificate (claim 403) |
| `Conflict(reason)` | The hardware ID is registered with another key (claim 409) |
| `Unauthorized` | The assertion was refused: check the URL, and before version 0.4 the clock |
| `NotConnected` | `health` or `publish` while the connection is down, or it dropped during `publish_and_wait` |
| `Reading(reason)` | A reading that isn't a JSON object, or is over 64 KiB |
| `Api { status, code, message }` | Any other answer from Floor |

The URL must be your project's address (copy it from the project's settings in the console; `sl.floor.example` stands for it here), or the public URL of a Floor you run yourself. The device signs its token request for `<url>/v1/devices/token`, so an IP address or another name is refused. A device whose clock is wrong gets in all the same from version 0.4: it goes by Floor's clock after the first refusal. Older ones must be within a minute of Floor's.

If that Floor's certificate comes from a CA of your own, give the CA to the device: `Config::root_certificate(pem)`.

## Examples and tests

```bash
FLOOR_PROJECT=sl FLOOR_HARDWARE_ID=SL-GW-0901 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
  cargo run -p usefloor-device --example sensor
```

- **`sensor`** is one device. It publishes telemetry and health, answers `relay.set` and `ping`, applies `telemetry_interval_s`, and acts out updates.
- **`gateway`** speaks for the devices in `FLOOR_NODES` (comma-separated).
- **`fleet`** is a thousand devices at once. Stop your Floor or cut the network while it runs; at the end it counts what Floor has against what the devices made.

They default to a Floor on your machine (`FLOOR_URL`, `http://127.0.0.1:8080`).

The end-to-end tests run against a Floor with an operator token. They claim, get a token, publish, take commands and settings, and for a gateway approve and revoke its devices:

```bash
FLOOR_E2E_TOKEN=flp_... FLOOR_E2E_PROJECT=sac \
  cargo test -p usefloor-device --test e2e -- --ignored --test-threads 1
```
