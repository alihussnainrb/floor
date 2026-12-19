# Device SDKs against today's floord, 19 December 2026

Read: `sdk-device-rs` (usefloor-device 0.1.0) and `sdk-c` (0.1.0), both unchanged since
7 December, against floord on main (a198a7a): the broker (`crates/mqtt`), the bridge
(`realtime/bridge.rs`), Floor Connect (`realtime/connect.rs`), device orgs
(`devices/protocol.rs`, `engine/services.rs`), telemetry and ingest.

Both SDKs speak the protocol correctly as far as they go: claim, ES256 assertion, hourly token,
renewal five minutes early, reconnect, retained config and offers handed over once, expired
commands dropped, OTA reports and signature checks. What they lack is what a real fleet hits
after the first week.

## What a fleet loses today

| # | Gap | Rust | C | Fix in this round |
|---|-----|------|---|-------------------|
| 1 | **Readings sent while offline are lost.** `publish` fails with `NotConnected`; nothing is kept. A floord restart or a cellular drop loses every reading in between. | yes | yes | A bounded outbox for telemetry, stamped with `ts` when taken, flushed on reconnect. Caps, drop-oldest with a counter, optional file spool (Rust). |
| 2 | **No batch upload.** A backlog of 2,000 readings is 2,000 MQTT messages; on cellular every message costs a round of headers and, at QoS 1, an ack. floord only takes one JSON object per `telemetry` message. | yes | yes | New `telemetry/batch` subtopic: a JSON array of up to 500 readings. floord expands it into ordinary `telemetry` messages, so the telemetry store, ingest rules, backend `#[mqtt]` handlers and realtime see what they see today. |
| 3 | **Reconnect storms.** Backoff doubles from 1 s with no jitter, and every device renews its token exactly 55 min after it connected. After a floord restart 1,000 gateways retry, ask for tokens and reconnect in lockstep, and do it again every hour. | yes | yes (no helper) | Full-jitter backoff (Rust built in, C `floor_backoff_ms`), a random first delay after a drop, and the renewal spread over minutes 45-55. |
| 4 | **Floor Connect has no device agent.** floord rings `<p>/<d>/connect/ring`, but only `floor devices simulate --allow-shell` answers. A real Linux gateway can't be reached. | yes | ring not surfaced | Rust `connect` feature: an agent that answers rings with a shell in a pseudo-terminal, **off unless the device turns it on**, as a set user, capped sessions. C: an `on_connect_ring` callback with the session, ticket and URL. |
| 5 | **No MQTT over WebSocket.** floord serves `wss://<host>/mqtt` for networks that only let HTTPS out; the Rust SDK only does `mqtt://` and `mqtts://`. | yes | transport's job | `Config::mqtt("wss://…/mqtt")`. |
| 6 | **Device orgs are invisible to the device.** Claim codes put a device in an organization, but the claim answer doesn't say which, so a device can't show "Acme, Johar Town site" on its screen or pick a per-customer setting. | yes | yes | floord's claim answer gets `org` (the organization's slug, or null); both SDKs expose it. |
| 7 | **OTA images are read into memory.** `OtaOffer::download` returns a `Vec<u8>`; a 400 MB Jetson image or model doesn't fit a gateway's RAM. | yes | n/a | `download_to(writer)`: streams to a file or partition, checking size and SHA-256 as it goes, with the signature checked against the digest. |
| 8 | **No ESP-IDF port.** `CMakeLists.txt` registers an IDF component, but there's no `esp_http_client`/esp-mqtt transport, no NVS key storage and no example, so every ESP32 team writes the same 300 lines. (The component also failed to register at all: `ESP_PLATFORM` isn't set while ESP-IDF first reads a component's CMakeLists.) | | yes | `ports/esp-idf`, `idf_component.yml`, `examples/devices/esp-idf`, built for ESP32, C3 and S3 with ESP-IDF 5.4 in CI. |
| 9 | **No Arduino library.** | | yes | `sdk-arduino` (`FloorDevice`): the ESP-IDF port wrapped in a C++ class for the ESP32 Arduino core 3.x, compiled against ESP-IDF 5.4 in CI. |
| 10 | **Nothing is published.** `publish = false`; no crates.io, ESP Component Registry, Arduino Library Manager or PlatformIO entry. | yes | yes | Metadata, READMEs and licences made ready. **Publishing waits for Ali**: a published version can't be taken back. |

## Found on the way

- **floord: deleting a device could lose everyone's latest values.** Telemetry waits up to
  250 ms before it's written; a reading from a device deleted meanwhile failed the foreign key
  on `telemetry.latest`, and with it the whole write for every device in that batch. The write
  now skips devices that are gone. (devices/telemetry.rs)
- **The C SDK's end-to-end client lost acknowledgments** when a callback published while it was
  waiting for one (settings reported while subscribing). It keeps them for the outer wait now.
  (sdk-c/tests/e2e)

## Kept as is, with the reason

- **A gateway opens one MQTT connection per child.** Every device token is confined to its own
  topics, so a gateway with 200 Modbus nodes holds 200 connections. Changing it means a
  gateway token allowed to speak for its children, a server change with its own security
  review. Noted for the roadmap, not in this round.
- **Persistent sessions** (`clean_session = false`). The broker supports them, but commands need
  the device online and expire in seconds, config and offers are retained, and the outbox (1)
  covers telemetry. A persistent session would only add queued QoS 1 messages floord drops on
  restart anyway.
- **MCU console, files, tunnels** for Floor Connect aren't built in floord yet, so the SDKs
  can't speak them.

## Learnings for whoever picks this up

- **ESP-IDF names a component after its directory**, not after anything in its CMakeLists or
  manifest. `override_path` and symlinks don't change that, so the example pulls the SDK in with
  `EXTRA_COMPONENT_DIRS` and `PRIV_REQUIRES sdk-c`. When published to the ESP Component Registry
  the name comes from the registry entry instead.
- **ESP-IDF reads each component's CMakeLists once before `ESP_PLATFORM` is set** (early
  expansion), so the SDK registers when `ESP_PLATFORM OR CMAKE_BUILD_EARLY_EXPANSION OR COMMAND
  idf_component_register` holds.
- **Identical `ts` values collapse.** Readings insert `ON CONFLICT DO NOTHING`, so two readings
  from one device with the same millisecond count once. The SDKs stamp `ts` when a reading is
  made; callers batching by hand must keep them distinct.
- **rumqttc reports `Outgoing::Publish(pkid)` in send order**, which is how the outbox matches
  PUBACKs to leased batches. A pkid collision shows up as `AwaitAck`; the flush waits rather than
  resending.
- **Arduino's downloads host is blocked in the cloud containers**, so the Arduino library is
  checked by compiling it as an ESP-IDF component (`sdk-arduino/tools/idf-check`). Run it under
  `arduino-cli` with the ESP32 core 3.x before publishing.
- **Run `sdk-arduino/tools/vendor.sh` before packaging the Arduino library**: the library
  carries a copy of the C SDK, which is git-ignored.

## Still open

- Run on real hardware: an ESP32 board (example + Arduino sketch) and a Raspberry Pi gateway
  (Rust SDK, outbox spool across reboots, Connect shell).
- Compile and run the Arduino library with `arduino-cli` and the ESP32 core 3.x.
- Publish `usefloor-device` (crates.io), the C SDK (ESP Component Registry), the Arduino library
  (Library Manager) and maybe PlatformIO. Waits for Ali's go.
- Deploy floord with `telemetry/batch` before devices on SDK 0.2 come online.
- Gateway token that can speak for its children (see "Kept as is").
