# Floor Functions protocol v1

How Floor runs a project's code as functions, and what that code must do. Floor's own
frameworks implement it (`@usefloor/functions` for TypeScript in [`sdk-functions/`](../sdk-functions),
`usefloor` 0.7 for Rust), but any HTTP server that follows it works: a test harness, a
self-hosted floord or another platform can drive the same code. The plan behind it is
[framework v2](https://claude.ai/artifact/MJJkuMGnLWRoBo6Gmwbj9c); Linear YAR-176.

**Status:** the TypeScript framework implements this page, and so does floord's engine: event
delivery (YAR-180) and the bindings socket (YAR-181), in `crates/engine/src/functions`. What's
missing is who starts the instances (gVisor sandboxes, YAR-182) and deploys that turn a bundle
into one (YAR-183); until then framework backends keep the [Floor link](engine.md).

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
| `FLOOR_JWKS` | the project's public signing keys (a JWKS document), for checking callers' tokens offline; `GET /v1/jwks` has the current ones |
| `FLOOR_ISSUER` | the `iss` tokens must carry |
| `DATABASE_URL`, `REDIS_URL` | the project's Postgres (through the pooler) and cache |
| the project's variables and secrets | as apps get them today |

## Lifecycle

- **Ready** when `GET /_floor/health` answers 200. Floor waits up to 10 s, then gives up and
  retries the start with backoff.
- **Stop:** `SIGTERM`, then up to 10 s to finish what's running, then `SIGKILL`. Floor sends
  nothing new after `SIGTERM`. An event that wasn't answered is delivered again.
- **Paths under `/_floor/` are Floor's.** The gateway answers 404 to a caller's request there,
  however the path is written (`/%5Ffloor/…`, `//_floor/…`), except `/_floor/health`.
- **No idle time limit of the server's own.** Floor decides how long a request may take; a server
  that closes quiet connections sooner cuts handlers off (Bun does after 10 s unless told
  `idleTimeout: 0`).

## Requests from callers

The gateway forwards `https://<project>.usefloor.dev/<path>` as it came, with `x-request-id`
(the request's id, also in Floor's logs). Headers starting with `x-floor-` are taken off: they
are for what Floor itself may tell an instance one day, so a caller can't set one.

The instance checks `Authorization: Bearer <token>` itself, against `FLOOR_JWKS`: ES256, not
expired (30 s leeway), `iss` = `FLOOR_ISSUER`, `project` = `FLOOR_PROJECT`, and a `token_use`
the route takes (`access` and `service` for people and services, `device` for devices). An
instance that wasn't told its project or issuer refuses every token. A token signed with a key
it doesn't know makes it ask `GET /v1/jwks` again (at most every 10 s), so a key can rotate
without a deploy.

**The caller's organization comes only from the token** (its active organization). An
organization named in a header, the query or the body is the caller's word, not a fact.

**What a token still allows after a change.** Checking offline is what makes it cheap, and it
means a token is good until it ends: someone disabled, or taken out of an organization or a
role, keeps what their last token allows for up to 15 minutes. A route where that's too long
(opening a gate, paying out) should also look the person up.

A device's organization isn't in its token (devices move between organizations): the framework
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

`<name>` is the handler's name from the manifest. **The signature** covers everything the
instance acts on, so a signed event can't be replayed as another one or at another handler:
`v1` is the hex HMAC-SHA256, keyed with `FLOOR_EVENT_SECRET`, of

```
<t>\n<floor-event-id>\n<name>\n<floor-event-type>\n<floor-attempt>\n<raw body>
```

While a secret rotates, Floor sends one `v1` per secret and either matches. The instance refuses
(401) a missing or wrong signature, and a `t` more than 300 s from its clock.

To check an implementation: with the secret `whsec_test`, `t` 1700000000, id `evt_1`, name
`mqtt.events`, type `mqtt.message`, attempt 1 and the body `{"topic":"gate/dev-1/events"}`, `v1`
is `c5609865e695abb940b1e010f2cc5a19e97ba4cc98a4b79acb83c7bfcb616816`.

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
| 429, 5xx, a timeout, a dropped connection | retries with backoff. Jobs and cron runs follow their queue's retry policy; other events get 3 tries over about 30 s, then are dropped and counted |
| any other answer | doesn't retry: logs the body's first 1 KB and counts the event as rejected. A job fails for good (it can be retried by hand) |

A handler has 60 s for an event, and 280 s for a job or a cron run.

Metrics: `floor_functions_events_total{project, type, outcome}` with `outcome` = `ok`,
`retried`, `dropped`, `rejected`; `floor_functions_event_seconds{project, type}`;
`floor_functions_start_failures_total{project}`.

### Order and concurrency

- One device's events for one handler are delivered one at a time, in order; a failed one is
  retried before the device's next. Different devices and handlers run in parallel, up to the
  manifest's `limits.concurrency`, handlers taking turns so that a busy one doesn't starve the rest.
- A job handler gets at most its `concurrency` jobs at once.
- A cron run is delivered once per due time, even across a deploy or a stopped instance.
- While an instance starts, events wait in Floor's queue; one start serves them all.
- An instance that can't start uses up no event's tries: events wait, jobs go back to their queue
  uncounted, and Floor tries the start again after 1 s, doubling up to a minute.
- At most 10,000 events and 64 MiB wait per project, one device having at most a tenth of that;
  beyond it the oldest are dropped and counted. They wait in memory: a restart of floord loses
  what waits (jobs and cron runs are in the database and aren't lost).

Delivery is at least once: a handler must tolerate seeing an event twice. Use
`floor-event-id` (for example a unique key in the database, or KV compare-and-set).

## The bindings

`FLOOR_BINDINGS` speaks HTTP/1.1 with JSON under `/v1`. Errors are
`{ "error": { "code", "message", "retryable" } }` with a 4xx or 5xx status. A 404 with the code
`not_found` means the thing isn't there; `no_such_call` means this Floor doesn't know the call.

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
| `GET /v1/jwks` | | the project's public signing keys now |

Keys and names are URL-encoded path segments. Publishing on a channel the manifest declares with
`org: true` needs `org`: without it the message would go to nobody or to everybody, so it's
refused.

Each project has a rate per kind of call, and double that in a burst: KV 2,000 a second; realtime
and MQTT 1,000; devices, queues, locks and rate limits 500; commands and files 100; secrets 50;
messages 20. At most 64 calls run at once. Beyond that a call gets 429 (`too_many`).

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
