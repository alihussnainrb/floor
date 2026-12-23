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

## Round 2, 22 December: what a real fleet does to it

The first version passed its tests and still lost readings the first time 1,000 devices came
back at once. `sdk-device-rs/examples/fleet.rs` simulates that fleet: every device claims itself
and publishes numbered readings, and at the end Floor is asked what it has of each.

| What happens | Before | After |
|---|---|---|
| 1,000 devices reconnect, each with 500 readings from an outage, and keep publishing every second | 73% lost | 529,511 made, 529,511 stored |
| floord killed for 40 s under 1,000 devices | 200 lost | 89,273 of 89,273 |
| Postgres restarted, then stopped for 20 s, under 1,000 devices | 262 lost of 88,994 | 89,485 of 89,485 |
| 20 devices on the C SDK while floord is killed, Postgres restarts and the devices' own processes are killed | not tried before | 2,000 of 2,000 |

The Rust device also runs against floord's broker through a proxy that goes silent, crawls or
cuts out (`sdk-device-rs/tests/links.rs`, in CI), and updates are interrupted and resumed there.

### What broke, and what changed

- **floord acknowledged a batch before it had it**, then dropped what its queue couldn't hold.
  QoS 1 readings are now acknowledged once they're stored; a device is paced at 1,000 readings a
  second instead of being cut off, and a batch is metered as its readings.
- **A dead connection looks alive for up to a minute.** Readings sent "online" at QoS 0 in that
  time were gone. Every reading now goes through the outbox and leaves it when floord has it.
- **A restarting database isn't always "connection refused".** A pooler or load balancer in
  front of Postgres takes the connection and closes it, which sqlx reports as a protocol error;
  floord took that for a write that can never work. It waits those out now.
- **One reading the database refuses cost the whole batch.** The writer halves the batch until
  it has found the bad ones, and stores the rest.
- **The outbox's file was rewritten every 5 seconds**, up to 70 GB a day on an SD card. It's an
  appended journal now, and nothing is written while the device keeps up.
- **C and Arduino stamped whole seconds**, so of five readings in a second one was kept. Stamps
  are in milliseconds and never repeat; readings from before the clock was set get their time
  once it is.
- **Arduino's `begin()` erased NVS when it was full**, and the device's key with it. It reports
  the error now.
- **A paste into a program that doesn't read froze the Connect agent's connection**, and the
  shell inherited the agent's secrets. The terminal has its own threads and a clean environment.
- **One device's chart read the whole fleet's points**: 529,511 rows for one device's 529
  (303 ms). It uses the index that leads with the device now (0.4 ms).

### Learnings

- **esp-mqtt resends an unacknowledged publish every second and forgets it after 30** (read in
  its 5.4.1 source). With acknowledgments that wait for the database that means duplicates, then
  silence. The port sets a long retransmit timeout and reports an expired message as lost, so
  the outbox sends it again.
- **An acknowledgment is a promise.** Whatever answers QoS 1 has to have stored the reading, or
  the device deletes the only copy.
- **Test losses by counting at both ends.** Every one of these losses was invisible in the logs
  and in the unit tests; numbered readings and one query at the end showed all of them.
- **A person on the project's team opens Connect sessions**, not a super user (those only sign in
  to the admin panel), so the end-to-end test makes a team owner.

### Known limits

- floord holds at most 256 MiB of readings it hasn't stored yet, shared by all projects. Past
  that it closes the connection without acknowledging, and the device keeps its readings and
  comes back later (`floor_mqtt_take_refused_total`). A share per project is YAR-211.
- The SDKs drop readings older than 6 days: floord files anything older than 7 days under the
  time it arrives, which would be wrong data. A longer outage loses its oldest days whatever the
  outbox holds.
- A backlog reaches a plain `#[mqtt]` handler one reading at a time; use the batched handler for
  devices that come back with hours of readings (`docs/devices.md`).

## Learnings from round 1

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
- Deploy floord with `telemetry/batch` before devices on SDK 0.2 come online: an older floord
  acknowledges batches it doesn't know and drops them.
- Gateway token that can speak for its children (see "Kept as is").
