# Realtime and device presence

Floor has one realtime hub for every product, replacing each product's own (native WebSocket in
SAC and street-lights, Socket.IO in STS, SSE in maps). Dashboards and backends subscribe to
**channels** of their project and get JSON messages as things happen.

| Channel | What arrives |
|---|---|
| `devices` | `device.online`, `device.offline`, `device.health`, `device.config` (desired or reported changed) and `device.command` (sent, then answered or timed out) for the project's devices |
| `mqtt:<topic filter>` | messages devices publish, e.g. `mqtt:sl/+/telemetry` or `mqtt:sl/SL-GW-0142/#`; the filter must start with the project's prefix |
| `app:<name>` | whatever the product's backend publishes, e.g. `app:alerts` |

Every message looks like:

```json
{ "channel": "mqtt:sl/SL-GW-0142/telemetry",
  "data": { "topic": "sl/SL-GW-0142/telemetry", "payload": { "lux": 34 } },
  "at": "2026-11-12T08:49:15Z" }
```

MQTT payloads arrive parsed when they are JSON, as a string when they are other text, and as
`{"base64": "…"}` otherwise. Two special channels: `_ready` once connected, and `_lagged` if a
client fell more than 1,024 messages behind (it skipped ahead).

## Who can connect

- **Signed-in users of the project**: their OIDC access token from Floor (see
  [oidc.md](oidc.md)). They can listen, not publish. Disabled users are refused.
- **The product's backend**: a service token of the project. It can listen and publish.
- **Operators** (console sessions, the admin token).

Browsers can't set headers on `EventSource` or `WebSocket`, so pass the token as
`?access_token=`. Access tokens last 15 minutes: reconnect with a fresh one when it expires.

## From a browser: server-sent events

```js
const url = new URL('https://floor.inlights.ai/v1/projects/sl/realtime/sse')
url.searchParams.set('channels', 'devices,mqtt:sl/+/telemetry,app:alerts')
url.searchParams.set('access_token', accessToken)
const events = new EventSource(url)
events.onmessage = (e) => {
  const { channel, data } = JSON.parse(e.data)
  // update the map, the pole list, the alert banner…
}
```

`EventSource` reconnects on its own; Floor sends a keep-alive comment every 15 s.

## WebSocket (to change channels without reconnecting)

```
GET /v1/projects/sl/realtime/ws?channels=devices&access_token=…
```

Send JSON to change what you get:

```json
{ "subscribe": ["mqtt:sl/SL-GW-0142/#"] }
{ "unsubscribe": ["devices"] }
{ "publish": { "channel": "app:alerts", "data": { "pole": "SL-0142" } } }   // backends only
```

Each one is answered with `{"ok": true, …}` or `{"error": "…"}`. Floor pings every 30 s.

## Publishing from a backend

```http
POST {floor}/v1/projects/sl/realtime/publish
Authorization: Bearer <service token>

{ "channel": "app:alerts", "data": { "pole": "SL-0142", "kind": "lamp_failed" } }
```

Answers `{"delivered": <listeners>}`. Nothing is stored: listeners that aren't connected miss
it. Use the job queue or webhooks (Phase 4) for things that must arrive.

## Device presence and health

The MQTT broker runs inside floord ([mqtt.md](mqtt.md)), so floord hears every client connect
and disconnect directly. Devices sign in as `<project>:<hardware_id>`, so each event maps to one
device: **no firmware change is needed for online/offline.** Every minute floord also compares
with the broker's list of connected clients, so nothing missed lasts more than a minute.

- **Online / offline**, **connected since** and the client's IP are on every device
  (`GET /v1/devices/{id}`), and changes go out on the `devices` channel.
- **Last seen** is the last message the device sent (written every 15 s).
- **Health**: publish a JSON object on `<project>/<device>/health` (every minute is plenty);
  Floor keeps the latest and the console shows it. Known fields get friendly tiles:
  `rssi_dbm`, `uptime_s`, `free_heap_kb`, `temp_c`; any other short fields are shown as they
  are (`firmware`, `lora_switches`, …).
- **Connection history**: `GET /v1/devices/{id}/connection?hours=24` gives online and offline
  stretches, the share of
  time connected and the number of drops. Kept 30 days.

Try it without hardware:

```bash
floor realtime watch sl --channels 'devices,mqtt:sl/+/health' &
floor devices simulate sl --hardware-id SL-GW-TEST --stay 60 --health-every 5
```

## Device configuration and commands

Backends (service tokens) and operators manage devices through Floor, which publishes over MQTT
for them; the protocol on the device side is in [devices.md](devices.md).

```http
GET   /v1/projects/sl/devices/SL-GW-0142/config      # desired, reported, per-setting in sync
PATCH /v1/projects/sl/devices/SL-GW-0142/config      {"set": {"schedule_version": 15}, "remove": []}
POST  /v1/projects/sl/devices/SL-GW-0142/commands    {"name": "relay.set", "args": {...}, "timeout_secs": 30}
GET   /v1/projects/sl/devices/SL-GW-0142/commands    # recent commands with their answers
```

Desired config is published retained; the broker keeps retained messages in Postgres, and floord
publishes every device's desired config again when it starts. Commands need the device online
and are kept 30 days.

```bash
floor devices config sl/SL-GW-0142 --set schedule_version=15 --set dimming_profile=night-70
floor devices command sl/SL-GW-0142 relay.set --args '{"switch":3,"on":true}'
floor devices commands sl/SL-GW-0142
```

## Operating

The broker is configured under `[mqtt]` ([mqtt.md](mqtt.md)). `floor realtime status` shows
whether the bridge is running and who is listening;
`floor cron list` shows the `devices.presence` reconcile and `devices.history` cleanup tasks.

One floord holds every realtime connection in memory. Running two floord instances behind a load
balancer would need the hub to fan out across them (Valkey pub/sub); that comes with the
gateway in Phase 5.
