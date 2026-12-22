# The engine: product backends on Floor

The engine is the part of floord that runs product backends serverless-style
([framework-plan.md](framework-plan.md), phase F1). A backend is a native process (in Rust,
with the framework from F2 on). It connects to floord over the **Floor link**, and floord then:

- **feeds it triggers**: MQTT messages on its filters, device events and ticks;
- **delivers at least once**: a trigger stays in flight until the backend acks it, goes to the
  next backend if this one drops, and waits while no version is live;
- **swaps versions**: the newest backend that says it's ready takes over, and the one before
  drains;
- **answers its calls** in process, for its own project only: realtime, MQTT publish, device
  commands, KV, queues and secrets.

HTTP to a backend goes through the gateway like any app's. The engine handles everything that
isn't a request.

## Functions

A project's code can also be functions: an HTTP server that Floor starts when there's something to
do. [functions.md](functions.md) is what they're promised; `crates/engine/src/functions` is this
side of it, and works beside the link:

- `manifest` reads what a version declares and refuses what isn't right.
- `queue` holds a project's events: a lane per handler and device (one at a time, in order), the
  handlers taking turns, caps on how much waits.
- `deliver` sends one event, signed, and says what the answer means.
- `bindings` answers what a function calls, on a Unix socket per instance.
- `mod` puts them together: retries, jobs, an instance that doesn't start, a new version.

`EngineState::activate_functions` makes a version live, `Functions::status` says how it's doing, and
the `Instances` trait is who starts instances. A project with both a link backend and functions gets
each event at both; their schedules and channels are declared together.

## The Floor link

One connection per running backend: a Unix socket on a server (`unix:/run/floor/link.sock`), or
TCP on loopback on a laptop. Each message is a frame, a big-endian `u32` length and the message
in postcard ([`floor::link`](../crates/floor/src/link.rs)):

| From | Message | Means |
|---|---|---|
| backend | `Hello { version, token, triggers, name, pid }` | Who it is (the token names its project) and what it wants to hear |
| floord | `Welcome { project, deployment }` or `Refused { reason }` | |
| backend | `Ready` | Started: it becomes the project's live backend |
| floord | `Trigger { id, trigger }` | An MQTT message (full topic, payload), a device event (the hub's JSON) or a tick |
| backend | `Ack { id, error }` | Done. An error is logged and counted, and the trigger isn't sent again |
| backend | `Call { id, call }` | Something for floord to do |
| floord | `Reply { id, result }` | |
| floord | `Drain` | A newer version took over: finish what's running, then stop |

User data travels as bytes and JSON strings inside the frames. In F0, a JSON envelope was a
visible part of each event's CPU cost.

### Triggers a backend can ask for

| In the hello | Gets |
|---|---|
| `Mqtt { filter: "+/events" }` | Messages on `<project>/+/events`. Filters always stay inside the project's prefix: `#` means `<project>/#`, and `$SYS/…` is refused |
| `Device { events: ["online", "offline"] }` | Those device events (`online`, `offline`, `health`, `config`, `command`; empty means all) |
| `Every { name, millis }` | A tick every `millis` (100 or more), one at a time: a tick due while the last one runs is skipped |
| `Job { queue, concurrency }` | Jobs from one of the project's queues, up to `concurrency` at once. The engine claims them (a 5-minute lease); an ack completes the job, an error fails it and the queue retries it with backoff. A backend that drops fails its jobs at once, so they're retried soon, not after the lease |
| `MqttBatch { filter, max, window_ms }` | Messages on the filter in batches: one `Trigger::MqttBatch { filter, messages }` per `max` messages (1-5,000), 2 MiB, or `window_ms` (10 ms-60 s) after the batch's first message, whichever comes first. One ack for the batch. Metric `floor_engine_batch_size` |
| `Channel { name, roles, permission, org }` | Not a trigger: declares who may listen on `app:<name>` (see realtime.md). Synced to the realtime hub when the backend goes live |
| `Cron { name, schedule, timezone }` | A schedule (default zone Asia/Karachi). When the backend goes live, the engine makes the project's cron entries `floor.<name>` exactly its schedules (adding, changing and removing them); each run is a job on `floor.cron.<name>`, delivered like a `Job` trigger one at a time, so a run during a swap waits for the new version |

### Calls

| Call | Does |
|---|---|
| `RealtimePublish { channel, json }` | Publishes on the project's hub; `channel` is `app:<name>` |
| `MqttPublish { topic, payload, retain }` | Publishes as floord, inside the project's prefix (`dev-1/config` means `<project>/dev-1/config`) |
| `DeviceCommand { device, name, args, timeout_secs }` | Sends a device command that Floor tracks, as the API does; replies with its id |
| `KvGet`, `KvSet { ttl_secs }`, `KvDelete` | The project's KV |
| `Enqueue { queue, json, delay_secs }` | Adds a job to one of the project's queues |
| `Secret { name }` | One of the project's secrets |
| `Notify { json }` | Sends an email, SMS or push notification, as `POST /v1/projects/{slug}/messages`; replies with the message |
| `BlobUploadUrl { json }`, `BlobDownloadUrl { json }`, `BlobDelete { key }` | Signed URLs for the project's blob storage (the upload's size counts toward its quota), and deleting an object |
| `DeviceGet { device }` | One of the project's devices by hardware id, with its presence and health |
| `DeviceConfig { device, json }` | Changes its desired config (`set`, `remove`): saved, published retained, announced on `devices` |
| `AiChat { json }`, `AiOcr { image }` | A model call or OCR through Floor's AI module, under the project's limits and usage log |
| `BlobGet`, `BlobPut`, `BlobHead` | Small objects (3 MiB) through the link |
| `KvSetNx`, `KvCas`, `KvIncr` | Atomic KV writes (`Reply::Flag`, `Reply::Number`) |
| `Lock { name, ttl_ms, wait_ms }`, `LockRenew`, `Unlock` | Project-wide locks held by this link, with fencing tokens (`Reply::Lock`) |
| `RateLimit { key, limit, window_ms, cost }` | A sliding-window decision as JSON |
| `RealtimePublishIn { channel, org, json }` | Publishes to one organization's members |
| `Subscribe { sub, channels, org }`, `Unsubscribe { sub }` | Realtime messages to the backend as `ToBackend::Realtime { sub, … }`, up to 1,000 subscriptions per link; a backend that falls behind gets `_lagged` with how many it missed |
| `DeviceSetOrg`, `DeviceListIn` | Devices by organization |
| `Audit { json }` | An entry in the project's audit log (`ops.audit`, with `details`) |
| `VerifyUser { token }` | Who a request's bearer token belongs to: checked as Floor checks product tokens (its signature, unexpired, **this project's**), a user's access token or a service client's. Replies with the user: `sub`, `kind`, `org`, `roles`, `email`, `name`, `expires_at` |

## Delivery

- **In flight:** each backend has up to 256 triggers in flight. More wait in order.
- **When a backend drops** (a crash or a restart), its unacked triggers go back to the front of
  the queue and go to the next backend that's ready. Ticks are never queued or sent twice;
  jobs go back to their queue.
- **While no version is live**, the project's triggers wait, up to 10,000, oldest dropped first.
  Drops (here, and of a backend's in-flight triggers on disconnect when the queue is full) count
  in `floor_engine_triggers_total{outcome="dropped"}`; the built-in alert "Backend dropping
  triggers" fires on any, and the deployment page's **Triggers** panel shows in flight, waiting,
  dropped, redelivered and batch sizes (`GET /v1/projects/{slug}/backends`).
  Filters are remembered from the last live version, so nothing is missed during a restart.
- **During a swap,** the old version keeps what it had and its acks count. Everything new goes
  to the new version.

**Compatibility:** `MqttBatch` and `Channel` triggers and the calls above were added on
2026-12-11. A backend built with them needs a floord that has them (an older one refuses its
hello), so update floord first. Older backends keep working on a newer floord.

## Tokens

`fl1_…` tokens are sealed under Floor's master key and name the project and, for a deployed
backend, its deployment. They survive floord restarts and nothing is stored. A deployed backend
will get its token from its deployment in the environment file only systemd reads. Operators
issue one by hand for `floor dev` and tests:

```
POST /v1/projects/{slug}/backends/tokens   {"deployment": "optional"}  → {"token", "link"}
GET  /v1/projects/{slug}/backends          what's connected: each backend's state (starting,
                                           ready, live, draining), what it has in flight,
                                           delivered, acked and failed, and the project's
                                           waiting, redelivered, dropped and skipped ticks
```

## Configuration

```toml
[engine]
listen = "unix:/run/floor/link.sock"   # a server; "127.0.0.1:7811" on a laptop
```

Without `[engine]` it's off. A TCP listener takes connections from loopback only.

**Over the API:** `GET /v1/link` upgrades to a WebSocket that carries the same link (its bytes
in binary messages), for a backend that can't reach floord's socket: `floor dev` on a laptop
against a Floor server. The link token in the hello is what lets it in, as on the socket.

Metrics:
- `floor_engine_backends`: connected backends;
- `floor_engine_triggers_total{project,kind,outcome}`: kind is `mqtt`, `device`, `tick` or `job`;
  outcome is `delivered`, `redelivered`, `ok`, `error` or `dropped`.

## Deployed backends

A backend deployed from a `.floor` release ([deploys.md](deploys.md)) runs as its own
`floor-app@<deployment>` unit. Its variables file gives it `FLOOR_LINK` (this socket, bound into
its sandbox), `FLOOR_LINK_TOKEN` (sealed for its project and deployment), `DATABASE_URL` and
`FLOOR_MIGRATE=1`, so it applies its migrations before it serves; one that fails never goes
live, and the old version keeps serving. The socket is open to every local user (mode 0666):
the sealed token is what admits a backend.

Calls that answer with data (a message, a signed URL, a device) reply `Json(String)`. Each is
logged in Floor as `backend:<deployment>`.

Idle backends (floor.toml's `idle`) are stopped by the deploys module and started again by the
gateway or by a trigger waiting for them ([deploys.md](deploys.md)).

Backends are written with the `floor` crate ([framework.md](framework.md)).
