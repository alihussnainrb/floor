# Device onboarding and tokens (for firmware)

Every device (ESP32 gateway, Raspberry Pi controller, Jetson edge box) gets its
identity from Floor. The device keeps its own private key; Floor never sees it. Floor stores
the public key and hands out 1-hour **device tokens** that floord's MQTT broker and MediaMTX accept, confined
to the device's own topics and video paths.

`floor devices simulate <project>` runs this whole protocol from a laptop. Read
[the CLI's devices.rs](../crates/floor/src/bin/floor/devices.rs) (`simulate`) as a reference implementation.

Firmware rarely needs to write it by hand: see [Device SDKs](#device-sdks) for Rust (Linux and
gateways), C (any RTOS), ESP-IDF and Arduino.

**Which address.** `{floor}` below is the project's own address: the project's settings in the
console show it, and `https://sl.floor.example` stands for it here. The broker is at the same
name: `sl.floor.example:8883`, or `wss://sl.floor.example/mqtt`. Only that
project's devices get in there. Floor's own address (`server.public_url`) works for every project,
and is the one to use on a Floor without project addresses. Build one of them into the firmware
and use it throughout: the device signs for the URL it calls, and Floor Connect rings it there. A
project's address answers from its first claim code, device type or enrollment group on
([gateway.md](gateway.md#project-addresses)).

## 1. First boot: make a key

Generate a P-256 (secp256r1) key pair and keep the private key in flash (NVS on ESP32, a
root-only file on Linux). Generate it again only on factory reset.

The device also needs:
- its **hardware ID**: 1-64 chars of letters, digits, `.`, `_`, `-` (e.g. `SL-GW-0142`);
  it becomes part of its MQTT topics;
- its **project** slug (`sac`, `stc`, `sl`, …), usually baked into the firmware;
- a way to prove it's the project's: a **certificate** from the project's factory CA, or a
  **claim code** printed on its label (or neither, and an operator decides; see
  [Provisioning](#provisioning)).

## 2. Claim (once, and again after a factory reset)

```http
POST {floor}/v1/devices/claim
Content-Type: application/json

{
  "project": "sl",
  "hardware_id": "SL-GW-0142",
  "public_key": { "kty": "EC", "crv": "P-256", "x": "<base64url>", "y": "<base64url>" },
  "claim_code": "K4M7-77Q2-X9AB",
  "certificate_chain": "-----BEGIN CERTIFICATE-----\n…",
  "kind": "ESP32 gateway",
  "firmware_version": "3.0.11"
}
```

`x` and `y` are the 32-byte public-key coordinates, base64url without padding. `claim_code` and
`certificate_chain` are optional; send whichever the device has. The chain is PEM: the device's
own certificate first (for this key, with the hardware ID as its common name), then any
intermediates. Response:

```json
{ "device_id": "…", "status": "pending" | "active", "key_fingerprint": "3B:91:F0:…",
  "group": "Batch 2612", "org": "acme" }
```

- `active` when an enrollment group admitted it (`group` names it), or with a pre-registered
  claim code marked *approve automatically* (each code works once by default).
- Otherwise `pending`: it waits in quarantine (**Fleet › Provisioning**) with the reason.
  Operators let it in or reject it; for a device with no certificate they compare the key
  fingerprint with the device (print it on the serial console or a display).
- `403` when the project rejected this key or certificate before, or blocks its CA.
- Claiming again with the same key is harmless. A different key for an already-active hardware
  ID is refused until an operator revokes the old one, so a cloned ID can't take over a device.

## 3. Get a device token (every hour)

Prove possession of the key with a short JWT signed by the device's private key (ES256):

```json
header:  { "alg": "ES256", "typ": "JWT" }
payload: { "iss": "sl/SL-GW-0142", "aud": "{floor}/v1/devices/token", "iat": <now>, "exp": <now + 120> }
```

`exp` must be at most 5 minutes after now; keep the device clock in sync (NTP or the GPS/RTC).
Every answer of Floor has a `Date`, so a device whose clock is wrong can sign the next try by
Floor's; the Rust SDK does.

```http
POST {floor}/v1/devices/token
Content-Type: application/json

{ "assertion": "<jwt>", "firmware_version": "3.0.11" }
```

```json
{
  "access_token": "<device token>",
  "token_type": "Bearer",
  "expires_in": 3600,
  "mqtt_username": "sl:SL-GW-0142",
  "mqtt_topics": "sl/SL-GW-0142/#",
  "media_path": "sl/SL-GW-0142"
}
```

`403` means the device is still waiting for approval or was revoked; retry every few minutes.
`401` means the assertion was wrong (bad signature, audience or clock).

## 4. Use the token

**MQTT** ([mqtt.md](mqtt.md)): connect with username = `mqtt_username` and password =
`access_token`. The device may publish and subscribe only under `sl/SL-GW-0142/#`; everything
else is denied. The broker disconnects the client when the token expires (and at once when the
device is revoked), so fetch a new token a few minutes before `expires_in` runs out and reconnect
with it. Pick that moment once for each token, and fetch the new one before leaving the old
connection.

Topic conventions (from [architecture.md](architecture.md)):

```
<project>/<device>/status      optional; Floor tracks online/offline from the broker itself
<project>/<device>/health      JSON: rssi_dbm, uptime_s, free_heap_kb, temp_c, firmware… (shown in the console)
<project>/<device>/telemetry   product data: one JSON object (may carry "ts")
<project>/<device>/telemetry/batch   a JSON array of up to 500 such objects (a backlog)
<project>/<device>/events, logs
<project>/<device>/config      desired config (retained, from Floor); the device reports on state
<project>/<device>/cmd         commands from Floor; the device answers on cmd/ack
<project>/<device>/ota         release offers, retained (progress on ota/status; docs/releases.md)
<project>/<device>/app/...     anything product-specific
```

**Video (MediaMTX):** publish to `sl/SL-GW-0142` or a sub-path such as
`sl/SL-GW-0142/cam1`, passing the token as `?jwt=<token>` (SRT: in the stream ID,
`publish:sl/SL-GW-0142/cam1:jwt:<token>`; WHIP: `Authorization: Bearer <token>`). Other paths
are refused.

Cameras registered with `floor media add` follow the `media.push` setting in the desired config
(below): push the streams it lists and stop the others ([docs/media.md](media.md)).

## Configuration

Floor keeps a **desired** config per device and publishes it **retained** on
`<project>/<device>/config`, so the device gets it on every connect:

```json
{ "version": 14, "config": { "telemetry_interval_s": 60, "dimming_profile": "night-70" } }
```

Subscribe to `<project>/<device>/config`, apply what you can, and publish what you now run on
`<project>/<device>/state` (retained), either the settings object itself or the same
`{"version", "config"}` shape. The console compares the two setting by setting ("In sync" or
"Pending"). Products change desired settings with
`PATCH /v1/projects/<project>/devices/<device>/config {"set": {...}, "remove": [...]}`.

## Commands

Commands arrive on `<project>/<device>/cmd`:

```json
{ "id": "01a1…", "name": "relay.set", "args": { "switch": 3, "on": true },
  "sent_at": 1794476520, "expires_at": 1794476550 }
```

Answer on `<project>/<device>/cmd/ack` with the same `id`:

```json
{ "id": "01a1…", "ok": true, "result": { "state": "on" } }
{ "id": "01a1…", "ok": false, "error": "switch 3 not answering" }
```

`id` is always text. The SDKs drop a command, settings or an offer that isn't in this format and
say so in the device's log, so a backend that publishes on `cmd` itself has to keep to it;
`cx.command` does.

Ignore commands past `expires_at` (Floor has already marked them timed out). Products send them
with `POST /v1/projects/<project>/devices/<device>/commands {"name", "args", "timeout_secs"}`;
the device must be online. `floor devices simulate --stay 60` answers commands (and fails on
`fail`, ignores `ignore`) and applies config, as a reference.

## Floor Connect (a shell and the screen of a Linux device)

`floor connect sl/SL-GW-0141` opens a shell on a device in your terminal (Ctrl-] leaves), and
the device page's **Connect** button opens the same shell in the console. The device dials out,
so nothing listens on it and no port is opened on its network.

1. A person (an operator or a project member, never an admin token or an AI tool's token) asks
   for a session: `POST /v1/projects/<project>/devices/<device>/connect {"kind":"shell","cols","rows"}`.
   The device must be active and online; at most 3 sessions per device and 20 per project are
   open at once. The answer has a WebSocket `path` with the person's single-use ticket.
2. Floor rings the device on `<project>/<device>/connect/ring` (not retained):

   ```json
   { "session": "01a2…", "ticket": "flx_…", "url": "https://sl.floor.example/v1/connect/agent",
     "kind": "shell", "cols": 120, "rows": 32, "expires_at": "2026-12-18T07:36:00Z" }
   ```

3. The device opens a WebSocket to `url?session=<session>&ticket=<ticket>`, starts a shell in a
   pseudo-terminal and pipes it: binary frames are terminal bytes both ways; text frames are JSON,
   `{"type":"resize","cols","rows"}` from the person and `{"type":"exit","code"}` from the device
   when the shell ends. Tickets work once and only for 60 seconds; a side that comes alone waits 30
   seconds more for the other.
4. A session ends when either side closes, the shell exits, nothing happens for 30 minutes, or
   after 8 hours. Frames are at most 64 KiB.

### One command, logs and files

A ring of kind `command` runs one command instead of opening a terminal. Everything but shells goes
this way: `floor connect <project>/<device> -- <command>`, and the logs, health check and files of
the AI tools, which are small scripts of Floor's (`crates/realtime/src/connect/run.rs`). Once the
device's WebSocket is open:

1. Floor sends `{"type":"run","command":"df -h /","timeout_secs":30}`, then what the command reads
   as binary frames, then `{"type":"eof"}`.
2. The device runs it without a terminal, as the user its policy picked, and sends what it prints
   as binary frames: the first byte says which, 1 for its output and 2 for its errors.
3. The device ends with `{"type":"exit","code":0}`; `{"type":"exit","code":null,"timed_out":true}`
   when it had to stop it, with everything it started; or `{"type":"error","message"}` when it
   couldn't run it.

Floor waits 45 seconds for the device to answer. A command gets 30 seconds unless the caller asks
for up to 300, and may print 16 MiB, of which the caller gets the beginning and the end. floord and
the gateway let these requests take that long (`crates/core/src/patience.rs`). A device answers only
the kinds it knows: 0.2 knows `shell` alone.

### Through a short drop

Whether a device is there goes by the broker's connections, not by what the console shows
(`crates/realtime/src/connect.rs`):

- One that shows online and has no connection is between two: Floor waits up to 20 seconds for it to
  come back and to subscribe to its ring.
- A ring sent into a connection that had died is lost. When the device comes back on a new
  connection and hasn't answered yet, Floor rings again. The ticket still works once, so that opens
  one session.
- The Rust SDK dials back up to 4 times while the network fails, and stops when Floor says no.

A session that's open ends with its WebSocket: a drop in the middle isn't picked up again.

| Under `/v1/projects/<project>/devices/<device>/connect` | |
|---|---|
| `GET` | whether it's online and answers, whether AI tools may control it, and how many sessions are open |
| `POST` | a terminal for a person (above) |
| `POST /run` | one command: `{command, timeout_secs?}` |
| `GET /logs` | the journal, or syslog: `?unit&lines&minutes&contains` |
| `GET /check` | a health check |
| `POST /read-file`, `/write-file` | a text file up to 1 MiB: `{path}`, `{path, content}` |
| `POST /screenshot` | a picture of the screen: `{max_side?}`, the longest side in pixels; answers `{session, media_type, width, height, size, data}` with the JPEG in base64 |
| `POST /shell` | a shell over plain requests, for AI tools; then `POST` and `DELETE /v1/projects/<project>/connect/shells/<id>` |

### The screen

`POST …/connect {"kind":"screen"}` works like a terminal, with three differences:

1. The ring goes to `<project>/<device>/connect/screen`. Only a device that shows its screen
   subscribes to that topic, so floord knows at once whether one will answer: `GET …/connect` says so
   in `screen`, and an SDK before 0.4 is never asked.
2. The binary frames are RFB 3.8 (VNC) both ways, without a password: the tickets decided who may
   come in. floord passes them on without reading them. The console's viewer is noVNC
   (`console/src/pages/devices/DeviceScreen.tsx`), and looking without control is a choice of the
   viewer's. The server lets the same people do both.
3. When the device can't show it, `{"type":"error","message"}` says why, and the person sees that.

A screenshot is a command (`floor-agent screenshot`), so any device that answers commands and has
floor-agent can take one.

On the device, `floor-agent screen` is the VNC server, over its input and output
(`sdk-device-rs/src/bin/floor-agent/screen/`): `x11.rs` takes pictures with MIT-SHM and sends input
through XTEST; `wayland.rs` uses wlr-screencopy, the virtual pointer and the virtual keyboard, which
GNOME and KDE don't have; `rfb.rs` sends only the parts that changed, as Tight JPEG, at most 30 times
a second, and waits for the viewer's fences so a slow link doesn't fall behind. Each runs as the
`[connect]` user and finds that user's desktop by itself. Nothing on the device says that somebody
is looking.

### AI tools

AI tools always get `GET`, `/logs` and `/check`. The rest needs a token that may write **and** the
project's switch, `PUT /v1/projects/<project>/connect/settings {"ai_tools": true}`, which only an
owner of the team can set, signed in to the console and not with a token. It's off for a new project.
A caller is an AI tool when its token came from Floor's OAuth sign-in, or when it calls through
`/mcp` with any token (`floor_identity::ai_tools::asking`). Turning the switch off, revoking the
token or the device, or taking the person off the team ends an open session within 30 seconds.

An AI tool that runs `floor connect` in somebody's terminal is that person to Floor: the switch
doesn't cover it.

### What's recorded

Every session is a row in `devices.connect_sessions`: who, through which AI tool, the kind, the
command (its first 2,000 characters) or the file's path, when, how long, the exit code or why it
ended, and the bytes each way. What was typed or printed, what a file held and what a screen showed is never
kept.
`GET /v1/projects/<project>/connect/sessions?device=<device>` lists them, and so does the device
page. The `devices` realtime channel hears `connect.started` and `connect.ended`.

### On the device

Try it on your own computer: `floor devices simulate sl --hardware-id SL-GW-0141 --stay 3600
--allow-shell` answers rings with your own shell.

**floor-agent** (`sdk-device-rs/src/bin/floor-agent/`, the crate's feature `agent`) is a ready
program for Linux devices without one of their own, built for x86-64 and ARM64 with each release of
the device SDKs. Its guide is [Floor Connect](../site/docs/services/floor-connect.md).

In a program of your own, the Rust SDK answers rings with its `connect` feature: give the device a
`ConnectPolicy` (what runs, as whom, how many at once) and it subscribes to rings, dials back only
to its own Floor's URL, and refuses rings past its session limit or ticket time. Without a policy
the device doesn't even listen for rings, so floord can't open a shell on a device that didn't
agree to it. Shells and commands get a clean environment (`PATH`, `HOME`, `USER`, `SHELL`, the
locale and `TZ`), not the agent's secrets. The C SDK hands rings to `on_connect_ring` for firmware
that runs its own agent, after checking that they lead to the device's own Floor; it should look at
the ring's `kind` and leave one it can't do alone.

Not built yet: the serial console for microcontrollers, forwarding ports, copying big files, sound
and the clipboard of a screen, clicks on it by AI tools, and
relaying between floords (today both sides must reach the same floord).

## Batches and offline readings

**Publish readings at QoS 1 to be sure of them.** floord acknowledges a QoS 1 message on
`telemetry` or `telemetry/batch` once the reading is in the telemetry store, not when it
arrives. While its database restarts the acknowledgment waits, for minutes if it has to, so
don't resend on the same connection before two minutes are up. A reading that was never
acknowledged goes again on the next connection. QoS 0 is for readings you can do without: they're
lost with the connection, which can look alive for a minute after it died.

A device that was offline, or samples faster than it sends, publishes its backlog as one message
on `<project>/<device>/telemetry/batch`: a JSON array of up to 500 readings, each a JSON object
with its own `ts` (unix seconds or milliseconds, or RFC 3339). floord expands it into ordinary
`telemetry` messages, in order, so the telemetry store, ingest rules, backend `#[mqtt]` handlers
(batched ones too), MQTT subscribers and the realtime hub see what they'd see had the readings
come one by one.

- Readings past 500, and items that aren't objects, are dropped and counted
  (`floor_mqtt_batch_rejected_total`; `floor_mqtt_batch_readings_total` counts the rest). A
  payload that isn't an array is rejected whole.
- Floor files a reading at its `ts` when it's within the last 7 days (and no more than 5 minutes
  ahead); older ones are filed when they arrive. The SDKs drop readings older than 6 days for
  that reason.
- A reading Floor already has (the same device, field and time) isn't stored twice, so a batch
  sent again after a lost acknowledgment does no harm.
- A device may send 1,000 readings a second, with bursts of 2,000. A faster backlog isn't
  dropped: floord reads the connection more slowly, which slows the device down.
- Send one batch at a time and wait for its acknowledgment, so a fleet sending backlogs at once
  waits in the devices, not in floord's memory. Past what floord can hold it closes the
  connection without acknowledging (`floor_mqtt_take_refused_total`), and the batch comes again.
- **Handle a backlog in batches in the backend too.** Each reading is its own call for a plain
  `#[mqtt("+/telemetry")]` handler, so 1,000 gateways coming back with 500 readings each are
  500,000 calls. `#[mqtt("+/telemetry", batch = 500, window = "1s")]`
  ([framework.md](framework.md)) makes that 1,000 or so.
- Each reading counts as one device message for billing. Past a Free project's cap, or a spend
  limit, readings are acknowledged and dropped ([billing.md](billing.md)).

## Presence and health

Floor knows when a device connects and disconnects from the broker itself, so firmware needs
nothing extra for online/offline. A device is offline once it has had no connection for 15 seconds,
so a new token or a short drop doesn't show. Publish a JSON object on `<project>/<device>/health` (every
minute is plenty) to show signal, uptime, memory and temperature in the console. See
[realtime.md](realtime.md).

A product backend hears about presence and command results through webhooks
(`device.online`, `device.offline`, `device.command`; see [webhooks.md](webhooks.md)), or live
over the realtime hub.

## The device list

`GET /v1/projects/{slug}/devices` (and `/v1/admin/devices`, across projects) in
`crates/devices/src/list.rs`:

- **Pages:** with `limit` (1-500) or `cursor` it answers `{devices, next}`; `next` is the cursor of
  the page after, `null` on the last. Without either it answers every device as a plain array, as
  before there were pages: older CLIs and apps read that. A backend's `cx.devices` is always the whole
  list too.
- **Filters:** `status`, `online`, `search` (hardware id, name, type, firmware and label values),
  `org`, `kind`, `firmware`, `ids` (up to 100).
- **Order:** `sort=id` (the default; nothing a device does moves it, so use it to read a whole
  fleet), `attention` (waiting, then offline with the longest gone first) or `recent`. A device
  that changes state between two pages can be missed or seen twice in the last two.
- **A cursor is the last device's place in the order**, not a count to skip, so a late page costs
  what the first does. It's opaque to callers and belongs to one `sort`.
- **`GET …/fleet/counts`** takes the same filters and counts the matches by state, type, firmware
  and organization in one query (the 200 largest of each).
- **`GET …/devices/{hw}/neighbors`** has the devices before and after one, for the arrows on its
  page.
- **Indexes:** `devices_project_state_idx` (project, status, online, hardware id) serves the
  states and the counts. `last_seen_at` has none on purpose: it changes with every message, and an
  index would make each of those writes dearer. Sorting 10,000 devices by it takes about 6 ms.

In the console, never read the whole list: `useDevicePage` for rows, `useFleetCounts` for numbers,
`useDevicesNamed` for a few known devices.

## Provisioning

**Fleet › Provisioning** decides who gets in:

- **Certificate authorities**: the CAs your factory signs device certificates with (their
  certificate only, PEM). *Trusted* and *retiring* ones admit devices; a *blocked* one gets its
  devices refused.
- **Enrollment groups** admit devices without anyone approving them. A *certificate* group takes
  a chain to its CA, optionally only for hardware IDs starting with a prefix (a batch's serials);
  a *claim-code* group takes one of its codes. Either can have a number of slots and a device
  type for devices that don't say. The most specific group for the CA (longest prefix) decides.
- **Quarantine**: every claim no group admits (an unknown CA, a group that's full or turned
  off, no proof) waits with its reason and how often it asked. *Let in* (into a group, if you
  pick one) or *Reject*, which revokes it and blocks its key and certificate in the project.
- **Recent enrollments**: every claim, decision and refusal; refusals repeated within the hour
  are counted on one line.

The API is under `/v1/projects/{slug}/`: `certificate-authorities`, `enrollment-groups`,
`quarantine`, `enrollments`, plus `POST /v1/admin/devices/{id}/admit` (`{ "group_id" }`) and
`POST /v1/admin/devices/{id}/reject` (`{ "reason" }`). Claim codes for a group:
`POST /v1/projects/{slug}/claim-codes` with `group_id`.

## Organizations

A device can belong to one of the project's Auth organizations (a customer, a site): claim
codes made with `org` (`ClaimCodes::new(n).org("acme")`, or `"org"` in
`POST /v1/projects/{slug}/claim-codes`) put the devices that claim with them in it;
`PUT /v1/projects/{slug}/devices/{hw}/org` moves one (`{"org": null}` takes it out); a backend
uses `cx.set_device_org` and `cx.devices_in(org, status)`. The device list shows it, a
device's claim answer says it (`org`), so does `cx.user()` for a device route (`org`, `org_id`), and the realtime
hub sends its `devices` and `mqtt:` messages only to that organization's members (see
[realtime.md](realtime.md)). Deleting an organization leaves its devices in none.

## Operators

```bash
floor claim-codes create sl --count 50 --label "Johar Town batch" --auto-approve   # printed once
floor devices list --status pending
floor devices list sl --offline --search "johar town" --limit 20   # also --online --org --type --firmware
floor devices approve sl/SL-GW-0231
floor devices revoke sl/SL-GW-0217     # no new tokens; the current one stops within the hour
```

## Moving an existing product

SAC, STS and street-lights already use P-256 device keys with claim codes and JWT passwords
for EMQX, and Floor's broker takes the same tokens and ACL format, so the change on the device is
small: point the claim and token calls at Floor, use
`<project>/<hardware_id>/` topics, and drop the product's own JWKS endpoint and ACL files.

Moving a device's own MQTT code to a device SDK, step by step (its key, topics, message formats
and the rollout): [Move an existing device to the SDK](../site/docs/services/move-a-device.md).

## Device SDKs

| SDK | For | Where |
|-----|-----|-------|
| `usefloor-device` (Rust) | Linux devices and gateways (Raspberry Pi, Jetson, industrial PCs) | [sdk-device-rs](../sdk-device-rs) |
| Floor C SDK | any C99 firmware: bring an HTTP POST and four MQTT calls | [sdk-c](../sdk-c) |
| ESP-IDF port | ESP32, -S3, -C3, -C6 on ESP-IDF 5 | [sdk-c/ports/esp-idf](../sdk-c/ports/esp-idf), [example](../examples/devices/esp-idf) |
| Arduino library | ESP32 with the Arduino core 3.x | [sdk-arduino](../sdk-arduino) |

### Install

The files are on [GitHub Releases](https://github.com/alihussnainrb/floor/releases), under *Device SDKs*. They aren't
in crates.io, the ESP Component Registry or the Arduino Library Manager yet.

- **A Linux device without a program of its own:** floor-agent, `floor-agent-<version>-linux-x86_64.tar.gz`
  or `-aarch64` ([how](../site/docs/services/floor-connect.md)).
- **Rust:** in `Cargo.toml`, with `features = ["connect"]` for Floor Connect:

  ```toml
  [dependencies]
  usefloor-device = { git = "https://github.com/alihussnainrb/floor", tag = "device-sdk-v0.4.0" }
  ```

- **ESP-IDF:** unzip `floor-esp-idf-example-<version>.zip`, a whole project, and run `idf.py
  menuconfig` for the Wi-Fi, project and claim code. For your own project, unzip
  `floor-device-c-<version>.zip` into its `components/` and add `floor_device` to your main
  component's `PRIV_REQUIRES`.
- **Arduino:** `FloorDevice-<version>.zip` with *Sketch › Include Library › Add .ZIP Library*.
- **Other C firmware:** unzip `floor-device-c-<version>.zip`, then
  `add_subdirectory(floor_device)` and link `floor_device` in CMake.

A new version: change it in the four files that `deploy/package-device-sdks.sh` compares and in
`Cargo.lock`, and write `docs/releases/device-sdk-<version>.md`. Once the
merge is live it waits for approval ([packages.md](packages.md#releasing)), and the
`device-sdk-release` workflow does the rest. The install steps name the version too, so once it's out, find the old one with
`grep -rnF 0.4.0 docs/devices.md sdk-device-rs/README.md site/docs/services`.

All of them claim, keep the hourly token fresh, reconnect, hand over config, commands and
release offers once each, and:

- **keep readings until Floor has them** in an outbox (the Rust SDK optionally in a spool on
  disk that survives a power cut; C in a buffer you give it, which can live in RTC memory
  through deep sleep and resets). Every reading goes through it, online too, stamped with the
  time it was taken, at QoS 1; several go as one `telemetry/batch`, oldest first, and leave the
  outbox once acknowledged. Full, the oldest reading goes first, and the drops are counted.
  Batches shrink on a link that keeps breaking and grow on one that keeps up;
- **get the time right**: no two readings of a device share a millisecond (Floor keeps one point
  per field and time), and readings taken before the clock was set get their real time once it
  is;
- **renew without a gap in between** (Rust): the new token is fetched while the old connection goes
  on, at a moment picked once for each token. When that fails the connection stays, and it's tried
  again within a minute;
- **spread reconnects**: after floord restarts every device drops at once, so each comes back at
  a random moment within 5 seconds, then backs off from 1 s to 60 s with jitter, also when it
  connects and drops again within a minute; tokens renew 5
  to 15 minutes before they end, not all at minute 55. For 1,000 gateways that's about 200
  sign-ins a second instead of 1,000 in the same instant, and again spread an hour later;
- **wait after connecting** a random 0-3 seconds before sending a backlog.

**Never erase a device's key by accident.** Floor doesn't let the same hardware ID in with
another key until somebody revokes the old one. Many ESP32 examples erase the whole flash
storage (`nvs_flash_erase`) when it can't be opened; the ESP-IDF port and the Arduino library
report the error instead.

On a bad network the Rust SDK also:

- **goes another way**: after two failed connects in a row it changes between MQTTS on 8883 and
  MQTT over WebSocket (`wss://<host>/mqtt`) on 443, and stays with the one that works. Not when the
  program set the address with `Config::mqtt`;
- **waits longer on a slow link**: a big message there keeps the answer to a ping behind it. After
  two connections in a row ended that way, its keep-alive and timeouts go up to 4 times as long;
- **goes by Floor's clock** when its own is more than 45 seconds off.

floor-agent does all of this, tries again at least once a minute whatever happened, and tells
systemd it's alive every 30 seconds: one that hangs for 3 minutes is started again.

The Rust SDK also downloads release images to
disk with `OtaOffer::download_file`, which carries on where it stopped when the link breaks or
the power goes, checks them with `verify_digest`, and answers Floor Connect rings (feature
`connect`). The C SDK checks release signatures on mbedTLS with `floor_mbedtls_verify_digest`.
