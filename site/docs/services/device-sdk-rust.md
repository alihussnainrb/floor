---
title: "Device SDK for Rust"
description: "Run Floor's device protocol on Linux devices and gateways: an async Rust crate for the claim, token renewal, MQTT, commands, settings and updates, and for gateways speaking for the devices behind them."
---

The Rust SDK is the device side of Floor for Linux: gateways, single-board computers, edge boxes. You give it a key and a few settings. It claims the device, gets the one-hour token, connects to Floor's MQTT broker over TLS, renews the token before it ends and connects again after a drop. You get a stream of events: commands, settings and release offers. A **gateway** does the same for several devices at once, such as nodes behind a radio, each with its own identity in Floor.

It runs on tokio. It lives in Floor's repository under [`sdk-device-rs/`](https://github.com/alihussnainrb/floor/tree/main/sdk-device-rs) and isn't on crates.io yet. [Devices and MQTT](/docs/services/devices-and-mqtt) explains the protocol it speaks.

## 1. Add it

```toml
[dependencies]
floor-device = { package = "usefloor-device", git = "https://github.com/alihussnainrb/floor" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
serde_json = "1"
```

The crate is called `usefloor-device`; in code it's `floor_device`.

## 2. Claim and connect

```rust
use floor_device::{Config, Device, DeviceKey, Event};
use serde_json::json;

#[tokio::main]
async fn main() -> floor_device::Result<()> {
    // Made on first boot (64 hex characters, readable only by its owner), then kept.
    let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;

    let device = Device::new(
        Config::new("https://app.usefloor.dev", "sl", "SL-GW-0142")
            .claim_code("K4M7-77Q2-X9AB")      // from the label; leave it out to wait for approval
            .kind("sl-gateway")
            .firmware_version("3.0.11"),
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
- **The connection** subscribes to `cmd`, `config` and `ota`. It gets a new token 5 minutes before the old one ends and reconnects with it. After a drop it reconnects with a backoff of 1 to 60 seconds. `Event::Connected` and `Event::Disconnected` tell you when.
- **`Event::Revoked`** means an operator revoked the device. The connection stops; the device needs a new key and a new claim (a factory reset).
- **The MQTT address** comes from the URL: `mqtts://<host>:8883` for `https`, `mqtt://<host>:1883` for `http`. Set it with `Config::mqtt` when the broker is elsewhere. TLS checks the broker's certificate against the public web roots.
- **The key file** is the same format `floor devices simulate` keeps. To keep the key in a TPM or secure element instead, use `DeviceKey::from_bytes` and `to_bytes`.

## 3. Publish

```rust
conn.telemetry(&json!({ "temp_c": 21.5, "lamps_on": 4 })).await?;
conn.health(&json!({ "uptime_s": 86400, "rssi": -71 })).await?;

// Anything else under the device's own topics:
conn.publish("app/display", b"hello".to_vec(), floor_device::QoS::AtLeastOnce, false).await?;
```

Nothing is queued. While the connection is down, publishing fails with `Error::NotConnected`; check `conn.is_connected()` first, or keep readings yourself if they must survive an outage.

`conn.publisher()` is a cheap handle you can clone into other tasks to publish from them while one task reads events.

## 4. Commands, settings and updates

- **`Event::Command(cmd)`** has `cmd.name` and `cmd.args` (JSON). Answer with `cmd.ack(result)` or `cmd.fail(reason)` within the command's timeout (30 seconds by default). Commands past their `expires_at` are dropped before you see them.
- **`Event::Config(desired)`** has `desired.version` and `desired.config` (a JSON object). Apply what you can, then call `desired.report_applied()`, or `desired.report(&running)` with only what you applied. The settings are retained, so they come again on every connect; the connection hands each version over once.
- **`Event::Ota(Some(offer))`** is a firmware or model release. `Event::Ota(None)` means it was withdrawn.

```rust
use floor_device::{OtaState, VerifyingKey};

Event::Ota(Some(offer)) => {
    offer.report(OtaState::Downloading(Some(0))).await?;
    let image = offer.download().await?;            // checks the size and SHA-256
    offer.verify(&image, &RELEASE_KEY)?;            // the signing key built into your firmware
    offer.report(OtaState::Installing).await?;
    install_to_spare_partition(&image)?;
    // After the new image boots:
    offer.report(OtaState::Installed(offer.version.clone())).await?;
}
```

`download` reads the whole file into memory. For big images, stream `offer.url` to disk yourself and call `verify` on what you wrote. Report `OtaState::Failed` or `OtaState::RolledBack` when it doesn't take. [Releases](https://github.com/alihussnainrb/floor/blob/main/docs/releases.md) has the rollout side.

## Gateways

Floor confines each device token to its own `<project>/<hardware id>/` topics, so a gateway doesn't borrow its own identity for the devices behind it. It holds a key for each and runs each through the whole protocol: its own claim, token and MQTT connection. Each shows in the console as a device of its own, with its own presence, health, settings, commands and releases.

```rust
use floor_device::{Config, Event, Gateway};
use serde_json::json;

let mut gw = Gateway::new("/var/lib/floor/keys");    // one key file per device, made on first add
for node in ["SL-SW-0001", "SL-SW-0002"] {
    gw.add(Config::new("https://app.usefloor.dev", "sl", node).kind("sl-switch")).await?;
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
| `Unauthorized` | The assertion was refused: check the clock and the URL |
| `NotConnected` | Publishing while the connection is down |
| `Api { status, code, message }` | Any other answer from Floor |

The URL must be Floor's public URL, the one it knows itself by, because the device signs its token request for `<url>/v1/devices/token`. The device's clock must be within a minute of Floor's.

MQTT over WebSocket isn't supported yet: use the broker's TCP port.

## Examples and tests

```bash
FLOOR_PROJECT=sl FLOOR_HARDWARE_ID=SL-GW-0901 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
  cargo run -p usefloor-device --example sensor
```

- **`sensor`** is one device. It publishes telemetry and health, answers `relay.set` and `ping`, applies `telemetry_interval_s`, and acts out updates.
- **`gateway`** speaks for the devices in `FLOOR_NODES` (comma-separated).

Both default to a Floor on your machine (`FLOOR_URL`, `http://127.0.0.1:8080`).

The end-to-end tests run against a Floor with an operator token. They claim, get a token, publish, take commands and settings, and for a gateway approve and revoke its devices:

```bash
FLOOR_E2E_TOKEN=flp_... FLOOR_E2E_PROJECT=sac \
  cargo test -p usefloor-device --test e2e -- --ignored --test-threads 1
```
