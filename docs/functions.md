# Floor Functions protocol v1

How Floor runs a project's code as functions, and what that code must do. Floor's own
frameworks implement it (`@usefloor/functions` for TypeScript in [`sdk-functions/`](../sdk-functions),
`usefloor` 0.7 for Rust), but any HTTP server that follows it works: a test harness, a
self-hosted floord or another platform can drive the same code. The plan behind it is
[framework v2](https://claude.ai/artifact/MJJkuMGnLWRoBo6Gmwbj9c); Linear YAR-176.

**Status:** the TypeScript framework implements this page and is tested against it. floord's
side (event delivery YAR-180, the bindings socket YAR-181, gVisor sandboxes YAR-182) is next;
until then framework backends keep the [Floor link](engine.md).

## The idea

- A **function instance** is one process (Bun, or a native Rust binary) serving HTTP for one
  project environment. Floor starts it when a request or an event arrives and stops it after a
  quiet period. It may be stopped at any time, so it keeps nothing it can't lose: counters,
  locks and caches live in KV.
- **Every event is a request.** MQTT messages, device events, jobs, cron runs and project
  events arrive as signed `POST`s. The answer is the ack.
- **Floor's services are a socket away.** The instance calls the bindings socket floord opened
  for it. Which socket a call arrives on is the project's identity, so there is no token to
  steal or forge.

## What the instance gets

| Variable | Value |
|---|---|
| `FLOOR_LISTEN` | where to serve: `unix:/run/floor/fn.sock` in a sandbox, `127.0.0.1:<port>` locally |
| `FLOOR_BINDINGS` | the bindings: `unix:/run/floor/bindings.sock`, or a URL in `floor dev` |
| `FLOOR_PROJECT`, `FLOOR_ENV`, `FLOOR_DEPLOYMENT` | who it is |
| `FLOOR_EVENT_SECRET` | the deployment's key for checking event signatures |
| `FLOOR_JWKS` | the project's public signing keys (a JWKS document), for checking callers' tokens offline |
| `FLOOR_ISSUER` | the `iss` tokens must carry |
| `DATABASE_URL`, `REDIS_URL` | the project's Postgres (through the pooler) and cache |
| the project's variables and secrets | as apps get them today |

## Lifecycle

- **Ready** when `GET /_floor/health` answers 200. Floor waits up to 10 s, then gives up and
  retries the start with backoff.
- **Stop:** `SIGTERM`, then up to 10 s to finish what's running, then `SIGKILL`. Floor sends
  nothing new after `SIGTERM`. An event that wasn't answered is delivered again.
- **Paths under `/_floor/` are Floor's.** The gateway never forwards a caller's request there.

## Requests from callers

The gateway forwards `https://<project>.usefloor.dev/<path>` as it came, plus:

| Header | |
|---|---|
| `x-request-id` | the request's id, also in Floor's logs |
| `x-floor-org` | the caller's active organization (slug), when signed in with one |

The instance checks `Authorization: Bearer <token>` itself, against `FLOOR_JWKS`: ES256, not
expired (30 s leeway), `iss` = `FLOOR_ISSUER`, `project` = `FLOOR_PROJECT`, and a `token_use`
the route takes (`access` and `service` for people and services, `device` for devices). A
device's organization isn't in its token (devices move between organizations): the framework
asks the bindings (`GET /v1/devices/{id}`) and keeps the answer for a minute.

Answers for refused callers: 401 with no or a bad token, 403 with a valid token that isn't
allowed (another project, a missing role or permission, a device token on a non-device route).
Errors are JSON: `{ "error": { "code": "forbidden", "message": "you may not visits:read" } }`.

## Events

Floor delivers each event as:

```
POST /_floor/events/<name>
content-type: application/json
floor-event-id: evt_01JF…            stable across retries: the idempotency key
floor-event-type: mqtt.message
floor-attempt: 1
floor-signature: t=1734600000,v1=5f2c…
```

`<name>` is the handler's name from the manifest. **The signature** is the webhook scheme:
`v1` is the hex HMAC-SHA256 of `<t>.<raw body>` keyed with `FLOOR_EVENT_SECRET`. While a
secret rotates, Floor sends one `v1` per secret and either matches. The instance refuses (401)
a missing or wrong signature, and a `t` more than 300 s from its clock.

### Bodies

| `floor-event-type` | Body |
|---|---|
| `mqtt.message` | `{ topic, device, org, payload_b64, retain, at }`: `topic` is the full topic (`<project>/gw-1/events`), `device` its first level after the prefix, `org` the device's organization from Floor's registry. `text` may replace `payload_b64` when the payload is UTF-8 |
| `mqtt.batch` | `{ filter, messages: [ <mqtt.message body>, … ] }`, up to the handler's `max` |
| `device.online`, `device.offline`, `device.health`, `device.config`, `device.command` | `{ event, device, org, at, data }`, `data` being what the realtime `devices` channel carries |
| `job` | `{ queue, id, payload, attempt }` |
| `cron` | `{ name, scheduled_at }` |
| `event` | the webhook event: `{ id, type, created_at, data }` |

### The answer is the ack

| Answer | Floor |
|---|---|
| 2xx | done |
| 429, 5xx, a timeout, a dropped connection | retries with backoff. Jobs follow their queue's retry policy; MQTT and device events get 3 tries over about 30 s, then are dropped and counted |
| any other 4xx | doesn't retry: logs the body's first 1 KB and counts the event as rejected |

Metric: `floor_functions_events_total{project, type, outcome}` with `outcome` = `ok`,
`retried`, `dropped`, `rejected`.

### Order and concurrency

- One device's events for one handler are delivered one at a time, in order. Different devices
  and handlers run in parallel, up to the project's concurrency cap.
- A job handler gets at most its `concurrency` jobs at once.
- A cron run is delivered once per due time, even across a deploy or a stopped instance.
- While an instance starts, events wait in Floor's queue; one start serves them all.

Delivery is at least once: a handler must tolerate seeing an event twice. Use
`floor-event-id` (for example a unique key in the database, or KV compare-and-set).

## The bindings

`FLOOR_BINDINGS` speaks HTTP/1.1 with JSON under `/v1`. Errors are
`{ "error": { "code", "message", "retryable" } }` with a 4xx or 5xx status.

| Call | Body | Answer |
|---|---|---|
| `POST /v1/realtime/publish` | `{ channel, data, org? }` | `{ delivered }` |
| `POST /v1/mqtt/publish` | `{ topic, text \| payload_b64, retain }`, `topic` inside the project's prefix | 204 |
| `GET /v1/devices/{id}` | | the device (presence, health, `org`), or 404 |
| `POST /v1/devices/{id}/commands` | `{ name, args, timeout_secs? }` | the command, with `id` |
| `PATCH /v1/devices/{id}/config` | `{ set?, remove? }` | the device's config |
| `GET /v1/kv/{key}` | | `{ value }`, or 404 |
| `PUT /v1/kv/{key}` | `{ value, ttl_secs? }` | 204 |
| `DELETE /v1/kv/{key}` | | 204 |
| `POST /v1/kv/{key}/incr` | `{ by, ttl_secs? }` | `{ value }` |
| `POST /v1/kv/{key}/cas` | `{ expected, value, ttl_secs? }` (`expected: null` = only if missing) | `{ ok }` |
| `POST /v1/locks/{key}` | `{ ttl_secs }` | `{ token }`, or 409 while held |
| `DELETE /v1/locks/{key}?token=` | | 204 |
| `POST /v1/rate-limits/{key}` | `{ limit, window_secs }` | `{ allowed, remaining, retry_after_secs }` |
| `POST /v1/queues/{queue}/jobs` | `{ payload, delay_secs?, dedup_key? }` | `{ id }` |
| `POST /v1/files/upload-url` | `{ key, size, content_type?, expires_in? }` | `{ url, method, headers? }` |
| `POST /v1/files/download-url` | `{ key, expires_in? }` | `{ url }` |
| `DELETE /v1/files/{key}` | | 204 |
| `POST /v1/messages` | as `POST /v1/projects/{slug}/messages` | the message |
| `GET /v1/secrets/{name}` | | `{ value }`, or 404 |

Keys and names are URL-encoded path segments. Each project has caps on bindings calls per
second, counted per call kind.

## The manifest

The build writes `.floor/manifest.json` into the release bundle; floord reads it at deploy and
refuses a bad one with the reason (as it refuses a bad link hello today).

```json
{
  "protocol": 1,
  "runtime": "bun",
  "entry": "dist/server.js",
  "routes": [
    { "method": "GET", "path": "/api/visits/{id}", "access": { "can": "visits:read" }, "body_bytes": 1048576, "timeout_ms": 60000 }
  ],
  "events": [
    { "name": "mqtt.events", "mqtt": "+/events" },
    { "name": "mqtt.telemetry", "mqtt": "+/telemetry/#", "batch": { "max": 500, "window_ms": 200 } },
    { "name": "presence", "device": ["online", "offline"] },
    { "name": "prune", "cron": "15 3 * * *", "timezone": "Asia/Karachi" },
    { "name": "receipts", "queue": "receipts", "concurrency": 2 },
    { "name": "alerts", "events": ["alert.*"] }
  ],
  "channels": [{ "name": "lanes", "roles": ["admin", "guard"], "org": true }],
  "permissions": { "visits:read": ["admin", "guard"] },
  "limits": { "memory_mb": 256, "concurrency": 32, "idle": "60s" }
}
```

Rules floord checks, the same as the link's today:

- `access` is exactly one of `{ "public": true }`, `{ "signedIn": true }`, `{ "role" }`,
  `{ "roles" }`, `{ "can" }`, `{ "device": true }`.
- MQTT filters stay inside the project's prefix: no leading `$` or `/`, `+` a whole level, `#`
  only as the whole last level.
- Batches: `max` 1 to 5,000, `window_ms` 10 to 60,000.
- Queues and channels: lowercase letters, digits, `.`, `_`, `-`, up to 64.
- Cron: five fields or `@daily`-style; timezone defaults to Asia/Karachi.
- Device events: `online`, `offline`, `health`, `config`, `command`.

An app that wasn't built by a Floor framework can declare the same events by hand in
`floor.toml` and serve them itself:

```toml
[functions]
runtime = "bun"
entry = "dist/server.js"

[[events]]
name = "mqtt.events"
mqtt = "+/events"
```
