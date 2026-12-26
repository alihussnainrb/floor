# Floor Functions protocol v1

How Floor runs a project's code as functions, and what that code must do. Floor's own
frameworks implement it (`@usefloor/functions` for TypeScript in [`sdk-functions/`](../sdk-functions),
`usefloor` 0.7 for Rust), but any HTTP server that follows it works: a test harness, a
self-hosted floord or another platform can drive the same code. The plan behind it is
[framework v2](https://claude.ai/artifact/MJJkuMGnLWRoBo6Gmwbj9c); Linear YAR-176.

**Status:** both frameworks implement this page, and so does floord: events and the bindings
socket (`crates/engine/src/functions`), sandboxes started on demand and callers' requests
(`crates/functions`), and deploys (`crates/deploys/src/functions.rs`). A Rust app can be functions
([below](#rust)) or a backend on the [Floor link](engine.md), which `usefloor` 0.7 still has.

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
| `FLOOR_BINDINGS` | the bindings: `unix:/run/floor/bindings.sock`, or a URL in `floor dev` (`http://127.0.0.1:<port>/<path>`; calls go to `<url>/v1/…`) |
| `FLOOR_PROJECT`, `FLOOR_ENV`, `FLOOR_DEPLOYMENT` | who it is |
| `FLOOR_EVENT_SECRET` | the deployment's key for checking event signatures |
| `FLOOR_JWKS` | the project's public signing keys (a JWKS document), for checking callers' tokens offline; `GET /v1/jwks` has the current ones |
| `FLOOR_ISSUER` | the `iss` tokens must carry |
| `DATABASE_URL` | the project's Postgres, through a socket of the instance's own (`?host=/run/floor`), 20 connections at most; not set when the project has no database. A variable of the project's with this name goes first |
| the project's variables and secrets | as apps get them; changing one replaces the running instances |

There's no `REDIS_URL`: an instance can't reach the server's own ports, and KV, locks and rate
limits are in the [bindings](#the-bindings).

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

- **An instance doesn't last.** Besides being idle, it's stopped when another project needs the
  memory and it has had nothing to do for 5 s, when it hasn't answered its health path for 60 s,
  and, with an `outbound` list, after an hour, so that the next one looks the hosts up again. A
  version that was replaced has 5 minutes to finish what it's doing. A deleted project's instances
  are killed at once.

## While you write them

```
$ floor new shop --ts            # or --functions, for a Rust crate
$ cd shop && floor new mqtt events && floor new route orders/
$ floor dev
floor dev: shop for shop
  http      http://127.0.0.1:3000
  database  127.0.0.1:5432/shop_dev

Floor sends the project's events here.
✓ ready in 0.2 s (build 0.0 s)
```

`floor dev` runs the project's functions on your machine, against a Floor anywhere, and builds and
starts them again on every save. They run as this page says, with the same variables; `FLOOR_ENV`
is `development` and `FLOOR_DEPLOYMENT` is `dev`.

- **Requests** go to the local address.
- **Events are the project's real ones**, over a WebSocket (`/v1/functions/dev`) that `floor dev`
  opens. While the functions start again, or don't start, events wait. When the connection is lost
  it's made again.
- **The project's deployed functions keep its events** while it has any. `floor dev --events` takes
  them for as long as it runs, its schedules included. Of several `floor dev`s, the latest gets the
  events. A new deploy doesn't take them back from `--events`.
- **Calls to Floor are real too:** its KV, devices, queues and messages are the project's own. Give
  a project with customers another one to develop in (`floor dev --project shop-dev`). Its
  realtime channels are added to the project's while it runs.
- **The database is a local one:** `<name>_dev` on the local Postgres (`FLOOR_DEV_POSTGRES`) unless
  `--database-url` or `DATABASE_URL` says otherwise, with `db/migrations` applied at every build.
- **What it doesn't do:** the sandbox and its limits, the project's variables (a `.env` file next to
  `package.json` works for TypeScript), and callers' requests at the project's own address.
- **It isn't billed** as function calls: the code runs on your machine.

How it works: `floor dev` gets a link token for the project (`POST
/v1/projects/<project>/backends/tokens`), says hello on the WebSocket with it and the manifest
(`floor::api::FromDev` and `ToDev`), and posts the events it gets to the local server, signed with a
key made for that run. `FLOOR_BINDINGS` is a local address that passes calls on to
`/v1/functions/dev/<session>/v1/…` with the token; it has a secret in its path, so that a web page
open on the same machine can't make them.

## Deploying

`[functions]` in `floor.toml` makes `floor deploy` build the functions next to it and ship them:

```toml
project = "gate"

[functions]
# mount = "gate.example.com/api"   # default: /api on the project's own address
# build = "bun install --frozen-lockfile && bun run build"   # the default; with a Cargo.toml and
#                                  # no package.json, "cargo build --release --locked"
# include = ["templates"]          # files it reads as it runs, besides what's built
# memory_mb = 256                  # 64 to 8192; over the manifest's `limits`, like `idle`
# cpu = 1
# idle = "60s"                     # 10 s to 24 h
# outbound = ["api.github.com"]    # the only hosts it may reach
```

The release has `.floor/manifest.json`, the folder its `entry` is in, `db/migrations` and what
`include` names, and nothing else: no source, `.env` or `node_modules`. Functions with no routes
need no address. One target of a project can be functions, because its events go to one version.

Floor then makes the release live, and each step is in the deployment's log:

1. **It reads the manifest** and refuses a bad one, with the reason.
2. **It runs `db/migrations/*.sql`** that the project's database hasn't had, as the project's own
   database user. They're plain SQL files named `0001_what.sql`, with the bookkeeping of the Rust
   framework (`_sqlx_migrations`), so a backend that becomes functions carries on where it was.
   One that changed after it ran is refused. They have 10 minutes, may be 32 MB together, and
   shouldn't select rows: over 16 MB of answers ends them.
3. **It starts an instance**, to see that it does.
4. **The address and the events move to it**, and the version before finishes what it has. No
   request is dropped.

When a step fails, the version before serves on. Migrations that ran stay, so each should leave
the version before it working. `floor deployments rollback` serves an earlier release again; Floor
keeps the files of the last 3 that were ready.

`GET /v1/projects/{slug}/functions` says what's live, how its handlers do, which instances run and
what they printed lately (the last 1,000 lines or 256 KB; at most 10,000 lines per 30 s are taken).
`?lines=false` leaves those out. The console's Code › Functions page reads it, and
[every call](#every-call).

## The sandbox

On a Floor server each instance is a systemd unit (`floor-fn@`) with a throwaway user, and gVisor
in it: the function's system calls go to a kernel of its own, not to the server's.

- **Files:** the release, read-only, and a `/tmp` in memory, which counts towards the instance's
  memory. Going over that memory ends it.
- **Network:** the internet over IPv4, and never this server, private networks or the cloud's
  metadata service. With `outbound`, only the hosts it lists, by the addresses they had when the
  instance started; private addresses in the list are left out, and the log says so.
- **Memory and processor time:** `memory_mb` (and 96 MB for gVisor itself) and `cpu`. All
  instances on a server together get at most 60% of its memory. A team's functions also share the
  team's memory limit ([deploys.md](deploys.md#limits-idle-apps-and-outbound)), by what runs, not
  by what's deployed.

How a server gets this is in [server.md](server.md#functions).

### What it uses

floord reads each instance's processor time and memory every 10 s, when it's told to stop and
while it stops, and counts them for the project (`crates/functions/src/usage.rs`): `function_cpu_ms`
and `function_memory_mb_s` in `billing.usage`, and `function_starts` for each start. On a server
they come from the unit's cgroup, so gVisor and the start are included, and files that only stay
cached aren't. Without systemd they come from `/proc`: the instance's process and those under it.

An instance that's killed because it's stuck or its project is deleted, or that ends by itself where
systemd doesn't know its total, loses at most what it used since the last reading. A start that
fails isn't counted.

`GET /v1/projects/{slug}/functions` has the last 7 days, and each instance's `cpu_ms` and
`memory_used_mb` at the last reading.

## Requests from callers

The gateway forwards `https://<project>.usefloor.dev/<path>` as it came, with `x-request-id`
(the request's id, also in Floor's logs). Headers starting with `x-floor-` are taken off, so a
caller can't set one: they're what Floor itself tells an instance, such as
[`x-floor-call`](#printed-lines).

Floor answers for the function when it can't take the request, with `retry-after` where trying
again helps:

| Answer | Code | When |
|---|---|---|
| 429 | `too_many` | the project's calls are being slowed: its team is past its spend limit |
| 503 | `busy` | 256 of the project's requests are being worked on already |
| 503 | `unavailable` | the instance doesn't start, or there's no memory for one; the reason is in the project's log |
| 503 | `paused` | the project's function calls are stopped (Free's cap, or a payment that keeps failing) |

A route has the `timeout_ms` in the manifest to start its answer. The framework answers 504 itself
when it's up, and Floor ends the request 5 s later than that.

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

**A permission can hold for some records only** (a user's own vehicles, a group's visits). The
token says who the caller is, and the function compares that with each record: the caller's id for
`own`, or the keys the app's own function gives. A role with such a limit passes the route's
`can`, so an app whose handler forgets the limit doesn't build or start. A role that has the
permission in full wins over one that has it in a limit, and an organization's role that has it,
has it in full.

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

The frameworks answer 400 when a call to Floor is refused as `invalid` and the handler lets that
through: the next try would make the same call. After any other refusal they answer 5xx.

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
  A device's `telemetry/batch` pushes nothing out at first: while its readings don't fit, it
  waits up to 30 s, and the device with it.

Delivery is at least once: a handler must tolerate seeing an event twice. Use
`floor-event-id` (for example a unique key in the database, or KV compare-and-set).

## Every call

Floor keeps a record of each call for 24 hours (`crates/engine/src/functions/calls.rs`): a request,
or one try of an event. `GET /v1/projects/{slug}/functions/calls` lists them, newest first, and
`…/calls/{id}` has all there is about one.

| Query | |
|---|---|
| `limit` | 1 to 200, 50 without it |
| `before` | a call's id: the page after it. The answer's `next` is the one to pass |
| `kind` | `request`, `mqtt`, `device`, `event`, `job` or `cron` |
| `result` | `running`, `ok`, `rejected` (4xx), `dropped`, `left`, or `failed`: 5xx and no answer, tried again and dropped too |
| `cold` | `true`: only those that waited for an instance to start |
| `q` | part of a path, of a handler's name or of what an event was about, or an id as the console shows it (`job_80c4f0`) |

- **When it's there:** from the moment Floor begins with it. What runs, and what ended in the last
  second, is in floord's memory; the rest is in Postgres.
- **Times:** `queue_ms` is what an event waited after its order allowed it to go (a job: after it
  was due), `start_ms` the wait for an instance to start (none when one ran), `ran_ms` the function's
  own time. A request ends with the last byte of its answer.
- **`left`:** the caller went before the answer, or floord stopped in the middle.
- **Who called** is what the request's token says, once its signature is checked. Only a user's,
  service's or device's id is written.
- **Never kept:** a request's query, body, headers (but the first of its `User-Agent`), address,
  token, or what it was answered with. An event's first 1 KB is kept, 8 KB when it failed.

### What it costs

Records go to `functions.calls`, up to 500 at once and once a second. The table has a partition for
every 3 hours, and a day old one is dropped whole, so nothing is deleted row by row. It's
`UNLOGGED`: calls aren't in the WAL or in backups, and after a crash of Postgres the table is empty.

Measured on 2026-12-26: a request takes about 370 bytes with its indexes, an event 0.5 to 1.5 KB with
its body and lines. So 50,000 calls a day are 20 to 60 MB of disk. floord's own memory went from 28 to
41 MB under 3,000 requests a second (their connections included) and no further; at 50,000 calls a day
only a few records wait at any time. A page of the list takes 10 to 60 ms among 46,000 calls.

Every project has a share, so that one can't push out the others': 24 MB at once, filled up at 1.5 KB
a second (about 130 MB a day). Beyond it, calls that went well aren't written, and `left_out` counts
them; the last 6 MB are for calls that didn't. In memory at most 8 MB wait to be written, 3 MB for
one project. When all calls together pass 2 GB, the oldest partitions go early. Running calls are
only in memory: a floord that's killed loses them.

### Printed lines

Floor sends each call's id to the instance as `x-floor-call`, with requests and events alike. A line
says which call it's from by starting with

```
\x1e<x-floor-call> <level>\x1e
```

where `\x1e` is the record separator (one byte, 0x1E) and `<level>` is `debug`, `info`, `warn` or
`error`. Floor takes that off and keeps the line with the call: the last 100 or 8 KB of each, a line
cut at 2 KB. The TypeScript framework does it for `console` (`sdk-functions/src/lines.ts`), the Rust
one for `tracing` and panics (`crates/floor/src/logs.rs`), also after a wait and in the tasks a
handler starts through the framework.

A line that doesn't say is the call's that the instance worked on, when it was only one (or ended
less than 50 ms before). So a line from an app without either framework, from `println!`, or from
`@usefloor/functions` 0.1.0 and `usefloor` 0.7.1, which don't mark theirs, is known only while calls
come one at a time.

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
| `POST /v1/call` | one of the [link](engine.md)'s calls (`floor::link::Call`), in postcard | its `Reply`, in postcard; errors as above |

`/v1/call` is how the Rust framework calls Floor: everything `Cx` does on a linked backend, in the
link's own words. A call there is under the same rules and rates as its JSON twin. Subscriptions
aren't: their messages need a connection that stays.

Keys and names are URL-encoded path segments. Publishing on a channel the manifest declares with
`org: true` needs `org`: without it the message would go to nobody or to everybody, so it's
refused.

Each project has a rate per kind of call, and double that in a burst: KV 2,000 a second; realtime
and MQTT 1,000; devices, queues, locks and rate limits 500; commands and files 100; secrets 50;
messages 20. At most 64 calls run at once. Beyond that a call gets 429 (`too_many`).

## Rust

An app on the [Rust framework](framework.md) becomes functions by `[functions]` in `floor.toml` in
place of `[backend]`. Its files, attributes and `Cx` stay as they are;
[`examples/functions/gate-rust`](../examples/functions/gate-rust) is one.

`floor deploy` builds the crate, asks the binary for its manifest (`--functions-manifest`), and
ships the two with the migrations. In the sandbox Floor sets `FLOOR_LISTEN`, and `floor::run` then
serves requests and events there instead of linking.

What needs a process that stays, functions can't have, and the build refuses it with the reason:

| | Instead |
|---|---|
| `#[ws]`, `cx.subscribe` | a realtime channel: its connections are Floor's (`cx.subscribe` fails when it's called, the build can't see it) |
| `#[background]` | `#[cron]` or `#[job]` |
| `#[every("30s")]` | whole minutes that divide an hour, or hours that divide a day: they become a schedule, on the clock and not from the start |
| Rust files in `db/migrations` | SQL, or a `#[job]` to run once |

What a handler's error means for its event: `Error::BadRequest`, or a body that isn't what the
handler takes, refuses it for good. Any other error is tried again, as a linked backend's jobs are.
`#[mqtt]` and `#[device]` events are tried again too, which the link doesn't do. Two handlers on
overlapping MQTT filters each get the message, where a linked backend's first one gets it.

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
  "permissions": {
    "visits:read": { "roles": ["admin", "guard"] },
    "visits:edit": { "roles": ["admin"], "limited": { "user": ["own"] } }
  },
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
- Cron: five fields or `@daily`-style; without a `timezone`, the project's (Settings › General).
- Device events: `online`, `offline`, `health`, `config`, `command`.
- `permissions`: the `roles` that have each one on every record, and in `limited` the roles that
  have it only inside the limits named (`own`, or one of the app's). The function applies them; a
  channel can't use a permission with a limited role, because everyone who may listen hears
  every message. `org_roles` are organization roles: Floor gives them the permission when the
  release goes live in production ([auth.md](auth.md#organizations)).
- `limits`: `memory_mb` 64 to 8192 (default 256), `concurrency` up to 1,000 events at once
  (default 32), `idle` 10 s to 24 h (default 60 s).
- Up to 1,000 routes, 64 event handlers and 500 permissions; the file up to 4 MB.

An app that wasn't built by a Floor framework writes the same file itself, and serves the events
it declares. With `"runtime": "native"` its `entry` is a Linux program. `routes` may stay empty:
such an app decides itself who may call what, and has 60 s to start each answer. Say its `mount`
in `floor.toml` then, because Floor can't tell from the manifest that it takes requests.
