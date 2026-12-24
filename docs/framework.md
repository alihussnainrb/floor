# The Floor framework: writing a backend

A product's backend is one Rust crate. Its routes are files in `api/`, its triggers are files
in `on/` and `jobs/`, and its migrations are SQL and Rust files in `db/migrations/`. floord's engine runs it
([engine.md](engine.md)): it feeds the backend MQTT messages, device events, ticks and queue
jobs, checks callers' tokens, and swaps versions without losing anything. The plan behind it
is [framework-plan.md](framework-plan.md). A working example, cut down from SAC's gate, is
[`examples/backends/gate`](../examples/backends/gate).

## Starting one

```bash
floor new gate                                     # a backend in ./gate (add --floor-path <Floor checkout>)
cd gate
floor new route visits --can visits:read           # api/visits.rs: GET
floor new route "visits/[id]" --method post --role admin
floor new job sweep --every 30s                    # jobs/sweep.rs
floor new job prune --cron "15 3 * * *"            # jobs/prune.rs, nightly
floor new job receipts --queue receipts --concurrency 2
floor new mqtt events --filter "+/events"          # on/mqtt/events.rs
floor dev --project gate-dev                       # run it against Floor while you edit
floor test                                         # cargo test against the local Postgres
```

`floor new <name>` writes a crate that builds on its own: `Cargo.toml`, `floor.toml` (with a
`[backend]` to deploy), `build.rs`, `src/`, `api/health.rs`, `permissions.rs`, `channels.rs`, a
first migration, a test and `rust-toolchain.toml`. The framework comes from crates.io (the
`usefloor` crate, whose library is `floor`), or from a checkout with `--floor-path`. `floor new
route`, `job` and `mqtt` add a handler file, or another method to a route file that has some.

## A backend

```
gate/
├── Cargo.toml            floor, sqlx, serde, serde_json; floor again as a build-dependency
├── build.rs              fn main() { floor::build::generate() }
├── src/lib.rs            floor::app!();  plus the crate's own modules (models, logic)
├── src/main.rs           fn main() -> std::process::ExitCode { floor::run(gate::app()) }
├── api/
│   ├── health.rs                 GET  /api/health
│   ├── visits/index.rs           GET  /api/visits
│   ├── visits/[id].rs            GET  /api/visits/{id}
│   ├── gates/[lane]/open.rs      POST /api/gates/{lane}/open
│   └── vehicles/index.rs         POST /api/vehicles
├── on/
│   ├── mqtt/events.rs    #[mqtt("+/events")]
│   └── presence.rs       #[device(online, offline)]
├── jobs/
│   ├── sweep.rs          #[every("30s")]
│   └── receipts.rs       #[job(queue = "receipts", concurrency = 2)]
├── permissions.rs        floor::permissions! { … }
├── channels.rs           floor::channel!(pub Lanes = "lanes", LaneCard);
├── db/migrations/0001_gate.sql
└── tests/gate.rs         floor::testing::TestApp
```

The crate's Cargo.toml names one Floor crate, `floor`, twice: as the dependency, and as the
build-dependency whose `build` feature runs from `build.rs`:

```toml
[dependencies]
floor = { package = "usefloor", version = "0.7" }

[build-dependencies]
floor = { package = "usefloor", version = "0.7", default-features = false, features = ["build"] }
```

A build script, not a macro, because it's what lets Cargo rebuild when a handler file is added
(a macro can't watch a folder on stable Rust). serde, serde_json and sqlx stay your own
dependencies: their derives and `query!` look for them by name.

The build step turns the files into a module tree and `pub fn app() -> floor::App`:
- **Paths come from file names:** `index.rs` is its folder's path, `[id].rs` a parameter,
  `[...rest].rs` the rest of the path.
- **Files starting with `_` aren't read**, for helpers next to routes. Shared code goes under
  `src/`.

The build fails when:
- a route doesn't say who may call it;
- two files serve the same method and path;
- a handler isn't `pub async fn`;
- a trigger sits in `api/`, or a route outside it.

## Routes

```rust
// api/visits/[id].rs  →  GET /api/visits/{id}
use floor::prelude::*;
use crate::model::Visit;

#[get(can = "visits:read")]
pub async fn get(cx: Cx, Path(id): Path<i64>) -> Result<Json<Visit>> {
    let visit: Visit = sqlx::query_as("select … from visits where id = $1 and organization = $2")
        .bind(id)
        .bind(cx.org()?)
        .fetch_optional(cx.db())
        .await?
        .or_not_found()?;
    Ok(Json(visit))
}
```

**Who may call it:** every route says, and the backend checks it before the handler runs.

| Attribute | Lets in |
|---|---|
| `#[get(public)]` | anyone |
| `#[get(signed_in)]` | any valid Floor token for the project: a user's access token or a service client's |
| `#[get(role = "admin")]`, `#[get(roles = "admin, guard")]` | those roles |
| `#[get(can = "visits:read")]` | the roles `permissions.rs` allows for it |
| `#[post(device)]` | the project's devices, by the token Floor's device protocol gave them; `cx.device()` is the caller's hardware id. A device token is refused on every other kind of route |

**Limits:** a request body is at most 1 MiB and a handler has 60 s, unless the route says
otherwise: `#[post(can = "files:write", body = "20mb", timeout = "2m")]` (bodies 1kb to 1gb,
times 1s to 30m). Over the body limit is a 413 before the body is read; past the time, the
handler is stopped and the caller gets a 504.

A token is checked by floord over the link (`VerifyUser`): Floor's signature, unexpired, and
**for this project**. The answer is remembered for a minute, or less if the token runs out
sooner. No token, or a token floord doesn't vouch for, is a 401; a valid token without the
permission is a 403.

**What a handler takes,** after `cx: Cx`:

| Extractor | |
|---|---|
| `Json<T>` | the body; one that doesn't fit is a 400 naming the field |
| `Query<T>` | the query string; a repeated key fills a `Vec` field (`RawQuery` gives it as it came) |
| `Path<T>` | path parameters: `Path<i64>`, `Path<(i64, String)>`, or a struct by name |
| `Body` | the raw body (up to 1 MiB) |
| `Multipart` | a `multipart/form-data` body: fields and files |
| `Headers` | the headers |

**What it returns:**
- `Result<Json<T>>` (200), `Result<Created<T>>` (201), `Result<NoContent>` (204), a `String`, or
  a `Response`.
- **Errors become status codes:**

  | Error | Status |
  |---|---|
  | `Error::bad_request` | 400 |
  | `Error::forbidden` | 403 |
  | `Error::not_found` and `.or_not_found()` | 404 |
  | `Error::conflict` | 409 |
  | `Error::TooManyRequests { retry_after_secs }`, `cx.rate_limit(…).await?.check()?` | 429 with `Retry-After` |
  | a failed call to Floor | 502 |
  | anything else | 500, logged; the caller sees "internal error" |

- **sqlx errors map themselves:** no row is 404, a unique violation is 409.

## Hooks

`hooks.rs` at the crate root holds code that runs around routes:

```rust
// hooks.rs
use floor::prelude::*;

#[derive(Clone)]
pub struct Plan(pub String);

#[before(prefix = "/api/admin")]                       // under /api/admin only; none means every route
pub async fn paid_plan(cx: Cx, req: RequestInfo) -> Result<()> {
    let plan: String = sqlx::query_scalar("select plan from orgs where id = $1")
        .bind(cx.org_id()?).fetch_one(cx.db()).await?;
    if plan == "free" { return Err(Error::forbidden("upgrade to use the admin API")); }
    cx.set(Plan(plan));                                // the handler reads cx.get::<Plan>()
    Ok(())
}

#[after]
pub async fn slow(cx: Cx, req: RequestInfo, res: ResponseInfo) -> Result<()> {
    if res.duration.as_millis() > 500 { tracing::warn!(id = cx.request_id(), route = req.route, "slow"); }
    Ok(())
}
```

- **`#[before]`** hooks run in file order once Floor has checked who may call the route (its
  `public`/`signed_in`/`can`/`org` rules), inside the route's time limit. The first `Err` is the
  response; the handler doesn't run. They run for WebSocket upgrades too (`req.websocket`).
- **`#[after]`** hooks see every response of a route, Floor's own 401/403 included, once it's
  ready; they can't change it. They run off the request's path, at most 256 at once per
  backend: past that they're skipped and logged, so a slow hook never holds requests up. An
  `Err` is logged.
- `prefix` matches whole segments (`/api/admin` covers `/api/admin/users`, not
  `/api/administer`). Hooks don't run for unknown paths (404), wrong methods (405) or
  `/_floor/health`.
- `RequestInfo` has the method, path, matched route (`/api/visits/{id}`), query, headers and
  the route's `Auth`; not the body, which is the handler's.
- What to use them for: tenant and plan checks, per-route rate limits
  (`cx.rate_limit(&format!("api:{}", cx.user()?.sub), 600, Duration::from_secs(60))`), metrics, request logs.
  Auth itself stays in the route attribute, where the dashboard's client and `--describe` see it.

## WebSockets

A file in `api/` with `#[ws(…)]` serves its path as a WebSocket, for whoever its auth lets in
(the same as a route's: `public`, `signed_in`, `role`, `can`, `device`):

```rust
// api/live.rs: /api/live
#[ws(can = "visits:read")]
pub async fn live(cx: Cx, mut socket: Socket) -> Result<()> {
    socket.send_json(&json!({ "inside": inside(&cx).await? })).await?;
    while let Some(m) = socket.recv().await {
        if let Message::Text(t) = m && t == "refresh" {
            socket.send_json(&json!({ "inside": inside(&cx).await? })).await?;
        }
    }
    Ok(())
}
```

- **Who:** checked before the upgrade, so a refusal is a plain 401 or 403. The token comes as
  `Authorization: Bearer …`, or as `?access_token=…` from a browser, which can't set headers on
  a WebSocket.
- **The socket:** `recv()` (None once the caller goes), `recv_json()`, `send_text`, `send_json`,
  `send(Message::Binary(…))`, `close()`; pings are answered for you, and `param("id")` gives
  `api/rooms/[id]/live.rs`'s path parameter. A socket lasts as long as the caller stays: no
  body or time limit.
- **For many listeners,** a realtime channel (`cx.publish`) is usually the better tool; a
  WebSocket is for a conversation with one caller.
- **Tests:** `t.ws("/api/live", Some(&token))` opens it over an in-memory pipe, or gives back the
  refusal; `send_text`, `recv_text`, `recv_json`.

## Triggers

```rust
// on/mqtt/events.rs
#[mqtt("+/events")]                                   // <project>/+/events
pub async fn events(cx: Cx, msg: Mqtt<PlateEvent>) -> Result<()> { … }

// jobs/sweep.rs
#[every("30s")]                                       // one run at a time
pub async fn sweep(cx: Cx) -> Result<()> { … }

// jobs/reports.rs
#[cron("0 2 * * *")]                                  // 02:00 in the project's time zone; tz = "UTC" for another zone
pub async fn nightly(cx: Cx) -> Result<()> { … }

// jobs/receipts.rs
#[job(queue = "receipts", concurrency = 2)]           // an Err fails the job; the queue retries it
pub async fn send(cx: Cx, job: Job<Receipt>) -> Result<()> { … }

// on/presence.rs
#[device(online, offline)]
pub async fn presence(cx: Cx, ev: DeviceEvent) -> Result<()> { … }

// on/messages.rs
#[event("message.status")]                            // the project's events, as its webhooks get them
pub async fn status(cx: Cx, e: Event<StatusChange>) -> Result<()> { … }

#[background]                                         // in the live version, until it's drained
pub async fn arbiter(cx: Cx, mut stop: Stop) -> Result<()> { … }
```

**Batched MQTT:** a fleet that reports every few seconds is many small triggers. Ask for them
in batches instead:

```rust
// on/mqtt/telemetry.rs
#[mqtt("+/telemetry", batch = 500, window = "1s")]   // up to 500, or what came within 1 s of the first
pub async fn telemetry(cx: Cx, batch: MqttBatch<Reading>) -> Result<()> {
    // one multi-row INSERT for the lot
    for m in &batch.messages { … m.device, m.body … }
    Ok(())
}
```

- `batch` is 1 to 5,000 messages, `window` 10 ms to 60 s (1 s by default). A batch is also cut
  at 2 MiB of payloads. Messages are oldest first.
- `MqttBatch<T>` skips payloads that aren't a `T` and counts them in `skipped` (one bad device
  doesn't fail the rest); `MqttBatchRaw` gives bytes.
- A batch is one trigger and one ack: an `Err` is recorded for all of it and it isn't sent
  again, so write idempotently (`ON CONFLICT DO NOTHING` on the device and its timestamp).
- A filter can have a batched handler and a per-message one; each gets every message.
- Scale: 1,000 gateways at one message per 5 s is 200 messages/s; with `batch = 500,
  window = "1s"` that's about one trigger a second instead of 200. A reconnect storm (every
  gateway sending its backlog at once) fills batches to 500 and they go out as fast as the
  backend acks; past 10,000 waiting triggers the oldest are dropped, counted in
  `floor_engine_triggers_total{outcome="dropped"}`, which the built-in "Backend dropping
  triggers" alert watches, and shown on the deployment's **Triggers** panel.

- **Acks:** `Ok` acks the trigger; an `Err` is logged, counted and acked with its message.
  Delivery is at least once, so a handler that changes data should notice an event it has
  seen (the gate keeps event ids).
- **Message types:**
  - `Mqtt<T>` parses a JSON payload and gives the topic, the device (the level after the
    project) and the body;
  - `MqttRaw` gives the bytes;
  - `Job<T>` gives the job's id, its attempt and its body;
  - `Event<T>` gives an event's type and its data (`message.status`, `device.*`,
    `alert.*`). floord hands each event the webhooks module emits to the
    project's live backend too (`WebhooksState::listen`).
- **Tick names** are the file and function: `jobs/sweep.rs`'s `sweep` is `sweep.sweep`.
- **Cron:** a `#[cron]` schedule (five fields, or `@hourly`, `@daily`, `@weekly`, `@monthly`)
  becomes the project's cron entry `floor.<name>` when the version goes live; versions that
  drop it remove it. Each run is a job on `floor.cron.<name>`, so a run that falls during a
  deploy or a restart still happens, on the new version, one at a time. `<name>` is the tick
  name (`reports.nightly`). Queues starting with `floor.` are Floor's own.

## Floor through `Cx`

| `cx.` | Does |
|---|---|
| `db()` | the project's database (sqlx `PgPool`, the project's own role) |
| `user()`, `org()`, `can(p)`, `require(p)` | the caller |
| `publish(Lanes, &card)`, `publish_to("name", &msg)` | realtime on `app:<name>` |
| `command(device, name, &args)` | a device command Floor tracks |
| `mqtt_publish(topic, payload, retain)` | MQTT inside the project's prefix |
| `kv_get`, `kv_set`, `kv_delete`, `kv_get_json`, `kv_set_json` | the project's KV |
| `enqueue(queue, &payload)`, `enqueue_after(…, delay)` | a job |
| `secret(name)` | a project secret |
| `notify(Notification::email(to).template("visit-approved").var("plate", p))` | an email, SMS (`Notification::sms`) or push (`Notification::push`), through the project's providers; Floor queues it and retries |
| `upload_url(Upload::new(key, size).content_type(t))`, `download_url(key, expires)`, `delete_blob(key)` | the project's blob storage, through signed URLs the caller uses directly |
| `device_info(hw)` | one of the project's devices: online, last seen, health, firmware |
| `set_device_config(hw, set, &remove)` | its desired config, saved and published retained |
| `chat(Chat::new(prompt).system(s))` | Floor's AI module: the project's model key, limits and usage log |
| `devices(status)`, `approve_device(hw, fingerprint)`, `revoke_device(hw)`, `claim_codes(ClaimCodes::new(n))` | the project's device registry, as the console's Fleet pages use it |
| `cameras()`, `open_lease(&cams, viewer)`, `renew_lease(id)`, `end_lease(id)` | camera viewer leases: a WHEP token and URLs for the player (never pinned) |
| `grant(Access::new(email, role))`, `grant(Access::remove(email))` | a person's role in this project, inviting them when Floor doesn't know them (never an operator) |
| `permissions()` | what the caller's roles allow (`Permissions::of_role`, `for_roles`) |
| `register_camera(Camera::new(name, device, stream))`, `remove_camera(name)` | the project's cameras |
| `claim_device(&claim)`, `device_token(&req, audience)` | a device's claim and token request passed on by a product API that firmware already calls; the project is the backend's own; refusals are `Error::Device(DeviceRefusal::…)` |
| `person(email)` | a person's status and role in this project |
| `disable_person(email)`, `enable_person(email)` | for someone whose access is this project's alone (never an operator) |
| `download_url_as(key, filename, expires)` | a download under a file name (`Content-Disposition`) |
| `blob_get(key)`, `blob_put(key, bytes, type)`, `blob_head(key)` | small objects (at most 3 MiB) straight through the link: configs, reports, firmware manifests; bigger ones use signed URLs. `blob_put` counts toward the storage quota |
| `kv_set_nx(key, v, ttl)` | set only if absent: idempotency keys, dedupe markers, first writer wins |
| `kv_cas(key, expected, Some(new) \| None, ttl)` | compare and swap (or delete): read, change, swap, retry on `false` |
| `kv_incr(key, by, ttl)` | an atomic integer counter (absent is 0; `ttl` applies when it creates the key) |
| `lock(name, ttl, wait)` | a project-wide lock with a fencing token (`lock.token()`, growing with each holder); `renew(ttl)` says `false` once it's lost; `release()`. Dropped without releasing, it's let go in the background; a backend whose link closes lets go of all of its locks |
| `rate_limit(key, limit, window)`, `rate_limit_cost(…, cost)` | a sliding-window limit (exact under concurrency); `.check()?` is a 429 with `Retry-After` |
| `publish_in(Gates, org_id, &msg)`, `publish_to_in(name, org_id, &msg)` | realtime to one organization's members |
| `subscribe(&["app:alerts", "devices", "mqtt:sl/+/health"])`, `subscribe_in(channels, org_id)`, `subscribe_for_caller(channels)` | the project's realtime messages inside the backend (to bridge to a `#[ws]`, say); see below |
| `set_device_org(hw, Some(org))`, `devices_in(org, status)` | which organization a device belongs to |
| `audit(Audit::new(action).target(t).details(json))` | the project's audit log |
| `request_id()`, `set(value)`, `get::<T>()` | this request's id, and values hooks put on it |

**Realtime subscriptions:** `let mut sub = cx.subscribe(&["devices"]).await?;` then
`while let Some(m) = sub.next().await { … }`. A subscription holds up to 1,024 unread messages;
past that it skips and its next message is `_lagged` (`{"missed": n}`). It survives the link
to Floor being made again: the reader gets `_resubscribed` (messages in between were missed:
reload what you show). Dropping it ends it. A backend has at most 1,000 at once. The backend
is trusted, so `subscribe` hears every organization: when passing messages on to a person,
use `subscribe_for_caller` (their active organization's messages and unscoped ones) and check
`cx.can` for channels they may not see.

Outbound HTTP is the crate's own client (reqwest, or any): on a Floor server the sandbox only
lets it reach the hosts in floor.toml's `outbound`.

## Permissions and channels

```rust
// permissions.rs
floor::permissions! {
    visits: { read: [admin, guard] },
    gates: { open: [admin, guard] },
    vehicles: { write: [admin] },
}

// channels.rs
floor::channel!(pub Lanes = "lanes", crate::model::LaneCard);                     // any signed-in user
floor::channel!(pub Gates = "gates", crate::model::GateEvent, can = "gates:read", scope = org);
```

A `can = "…"` (on a route or a channel) that `permissions.rs` doesn't define stops the backend
at start, and fails its tests.

**Limits on records:** `user(own)` lets a role only on its own records, and `; group = groups_of`
at the end defines another limit as an `async fn(Cx)` giving the caller's keys. A route on such a
permission must take `limit: Limit` (`limit.check(&record)?`, `limit.keys("own")` for a query), or
the backend stops at start. `cx.can` is `false` for a limited role; `cx.limit("…").await?` asks
which records. Channels and `#[ws(can)]` can't use one. The manifest has it as `limited`, and the
client as `limitOf`.

**Organization roles** go in quotes with a mark: `open: [admin, "org:guard"]`. A deploy to production
gives them what this file says, and shows who gets and loses what ([auth.md](auth.md#organizations)).
They can't have a limit. In the manifest they're `org_roles`.

**Who may listen:** the backend declares its channels when it links, and Floor's realtime hub
enforces them for signed-in users (operators, service tokens and backends hear everything):

- `can = "gates:read"`: users whose project roles have it, or whose active organization's
  role has it. Without `can`, any signed-in user of the project.
- `scope = org`: messages are published per organization (`cx.publish_in(Gates, org_id, &e)`)
  and only that organization's members hear them; listening needs an active organization.
- Projects made from now on hear **only declared** `app:` channels, and their `devices` and
  `mqtt:` channels go to each organization for **its own devices only** (a device's
  organization comes from its claim code, `cx.set_device_org`, or
  `PUT /v1/projects/{slug}/devices/{hw}/org`); a device in no organization is heard by
  operators and backends only. Existing projects keep the old behaviour (every channel open
  to every signed-in user) until an operator changes it:
  `PUT /v1/projects/{slug}/realtime/settings {"device_channels": "org"|"all"|"none",
  "app_channels": "declared"|"open"}`.

## The dashboard's client

The backend writes its dashboard's client from what it registered, so the two can't drift:

```bash
gate --ts web/src/floor.gen.ts --zod web/src/floor.zod.ts --openapi web/openapi.json
```

```ts
import { api, channels, can, configure, listen, ApiError } from './floor.gen'

configure({ token: () => signIn.accessToken() })          // @usefloor/floor's FloorSignIn, say
const page = await api.visits.get({ limit: 20 })            // Visits
const visit = await api.visits.$id.get(42)                  // Visit
await api.vehicles.post({ plate: 'LEB-4821' })              // Vehicle
await api.gates.$lane.open.post(1)                          // Opened
listen(floor.realtime, channels.lanes, (card) => card.plate) // card: LaneCard
if (can(user, 'gates:open')) …                              // a typo here is a type error
```

- **Routes:** `api.<path>.<method>`. A path parameter is a `$name` level, and the method takes
  the parameters first, then the body or the query, then options (`signal`, `headers`).
- **Errors:** a failed call throws `ApiError` with the status and the backend's message.
- **Types:**
  - request and response types derive `floor::Type` (`#[derive(Serialize, Type)]`), and
    `Json<T>`, `Query<T>`, `Path<T>`, `Created<T>` and channel messages need it;
  - the shape follows serde: `rename`, `rename_all`, `tag`, `content`, `untagged`, `default`,
    `skip` and `skip_serializing_if`;
  - an `Option` field is `name?: T | null`;
  - a field written by custom serde code says its shape with `#[floor(as = "string")]`;
  - generic types and `flatten` aren't described yet: the derive says so at compile time.
- **Also in the file:**
  - `channels` (typed `Channel<T>`);
  - `listen`, which takes `@usefloor/floor`'s `floor.realtime` or anything with the same
    `subscribe`;
  - `permissions`, `Permission` and `can`.
- **`--zod`** writes a schema per type (`VisitSchema.parse(x)`), typed against the client's
  types.
- **`--openapi`** writes an OpenAPI 3.1 document, with each route's auth as `x-floor-auth`.

Renaming `Visit.plate` in Rust and regenerating made `tsc` fail at each place the gate's
dashboard read `.plate` (`examples/backends/gate/web`).

The handler files are included by path, so `cargo fmt` doesn't reach them; run `rustfmt
--edition 2024` on `api/`, `on/` and `jobs/`.

## `floor dev`

(For functions, TypeScript or Rust, see [functions.md](functions.md#while-you-write-them).)

`floor dev` in a backend's folder runs it against Floor and keeps it current while you edit:

```
$ floor dev --project sac
floor dev: gate for sac
  link      127.0.0.1:7811
  http      http://127.0.0.1:3000
  database  127.0.0.1:5432/gate_dev
  client    web/src/floor.gen.ts

✓ ready in 11.5 s (build 10.4 s)
INFO floor::request: GET /api/health 200 0.1 ms
INFO floor::trigger: mqtt sac/dev-1/events ok 10.5 ms

↻ changed: rebuilding
✓ ready in 3.0 s (build 2.7 s)
```

- **On every save** in `api/`, `on/`, `jobs/`, `src/`, `db/`, `permissions.rs`, `channels.rs`,
  `Cargo.toml` or `build.rs` (it polls, so it works on WSL's `/mnt` drives too):
  - it builds;
  - it rewrites the dashboard's client (`web/src/floor.gen.ts`, and `floor.zod.ts` if it's
    there; or `--ts <file>`);
  - it restarts the backend with its migrations applied (`FLOOR_MIGRATE=1`);
  - it says when the backend answers.
- **A failed build** keeps the last good version running.
- **Its token:** a link token from floord for `dev:<this machine>`.
- **The link:**
  - **floord on this machine:** its socket;
  - **floord elsewhere:** its API's `/v1/link`, over a WebSocket (`wss://app.usefloor.dev/v1/link`).
    floord sends the backend that project's triggers there, so use a dev environment
    (`--project sac-dev`), not production.
- **The database:** `--database-url`, `DATABASE_URL`, or `<name>_dev` on the local Postgres
  (`FLOOR_DEV_POSTGRES`, default the dev compose's), made if missing.
- **What it streams:** the backend's log, with a line per request and trigger: status and time.
- **`--web`** also runs `bun run dev` (or `npm run dev`) in `web/`, with `FLOOR_BACKEND` set to
  the backend's address. Point Vite's proxy at it:
  `server: { proxy: { '/api': process.env.FLOOR_BACKEND ?? 'http://127.0.0.1:3000' } }`.
- **Ctrl-C** stops the backend (it drains) and the dev server.

Measured on the gate (WSL, a dev build): changing what a route answers took **3.2 to 3.4 s** from
saving the file to the running backend answering with the change, about 2.6 s of it the build.
The first build and start took 11.5 s.

## Running it

| Variable | |
|---|---|
| `FLOOR_LISTEN` | set by Floor where the app runs as [functions](functions.md#rust): it serves there and doesn't link |
| `FLOOR_LINK`, `FLOOR_LINK_TOKEN` | floord's engine (`unix:/run/floor/link.sock`, `127.0.0.1:7811` on a laptop) and the backend's token. Without them: HTTP only, no triggers, signed-in routes refused |
| `PORT`, or `FLOOR_HTTP` | HTTP on `127.0.0.1:$PORT` (default 3000), or `FLOOR_HTTP` as an address |
| `DATABASE_URL`, `FLOOR_DB_POOL` | the project's database (a pool of 4) |
| `FLOOR_MIGRATE=1` | apply `db/migrations` at start (`floor dev`; a deploy migrates as a step of its own) |
| `FLOOR_LOG` | the log filter, default `info` |
| `FLOOR_LOG_FORMAT` | `text` or `json`: by default text in a terminal, else JSON, so the fields of each line can be searched ([observability.md](observability.md)) |

- **Lifecycle:** at start the backend connects, says what it wants to hear, serves HTTP and
  says it's ready. When a newer version takes over (drain) or it gets SIGTERM, it stops taking
  connections and stops its background tasks. It finishes what's in flight (up to 30 s), then
  exits 0.
- **If floord restarts,** it connects again, and floord sends again whatever wasn't acked.
- **`gate --describe`** prints the manifest: routes with who may call them, triggers,
  permissions and migrations. **`gate --migrate`** applies `db/migrations` to `DATABASE_URL`,
  prints each one it applied and exits.
- **`/_floor/health`** answers `ok` once the backend serves; deploys and `floor dev` wait for it.

A token for running a backend by hand:

```
POST /v1/projects/{slug}/backends/tokens   {"deployment": "optional"}   → {"token", "link"}
```

## Migrations

`db/migrations/` holds the schema's history, SQL and Rust files side by side, applied in
version order:

```
db/migrations/0001_gate.sql           SQL
db/migrations/0002_plate_loose.rs     Rust, for what SQL can't do
db/migrations/0003_drop_plate.sql
```

```rust
// db/migrations/0002_plate_loose.rs: the backend's own rules on old rows.
pub async fn up(db: &mut sqlx::PgConnection) -> floor::Result<()> {
    for (id, plate) in sqlx::query_as::<_, (i64, String)>("select id, plate from vehicles")
        .fetch_all(&mut *db).await?
    {
        sqlx::query("update vehicles set plate_loose = $2 where id = $1")
            .bind(id).bind(crate::model::loose(&plate)).execute(&mut *db).await?;
    }
    Ok(())
}
```

- **Each runs once, in its own transaction** (a SQL file whose first line is
  `-- no-transaction` doesn't), under a lock, recorded in sqlx's `_sqlx_migrations` table: a
  database sqlx migrated carries on.
- **On Floor, a deploy migrates before the new version starts:** floord runs
  `<backend> --migrate` in the new release's sandbox with its variables
  (`floor-migrate@<deployment>.service`), and the deployment's log shows each migration. One
  that fails stops the deploy, and the old version keeps serving.
- **A file that ran is never edited:** its checksum is kept, and a changed one fails the
  migration. Add a new file instead.
- **Rollbacks run on the newer schema:** migrations the database has and an older version
  doesn't know are no error. So keep each release working on the next one's schema: add a
  column in one release, stop using the old one, drop it in a later one.
- **`floor dev` and `floor test`** apply them too.

## Checked queries

sqlx's macros check SQL against the schema when the backend builds: a wrong column or type is a
build error, and the row comes back typed.

```rust
let device = sqlx::query_scalar!(
    "select device from lanes where id = $1 and organization = $2",
    lane,
    cx.org()?
)
.fetch_optional(cx.db())
.await?;
```

- **While you edit,** `floor dev` applies `db/migrations`' SQL files to its dev database and
  builds against it.
- **For deploys and CI,** `floor prepare` checks every query against the migrated dev database
  and writes what the builds need to `.sqlx/`: commit it. Builds then check offline
  (`SQLX_OFFLINE=true`), with no database; `floor deploy` sets that when `.sqlx/` is there.
- **After a migration or a query changes,** run `floor prepare` again; a build whose `.sqlx/`
  is out of date fails and says which query.
- Rust migrations run when the backend starts, so a query can't check against a table only a
  Rust migration makes: make tables in SQL.

## Deploying it

`floor.toml` next to the crate:

```toml
project = "gate"

[backend]
mount = "/api"                   # the path it serves under, on the project's own address;
                                 # or a hostname of the project's: "gate.example.com/api"
health = "/api/health"           # what must answer before it goes live (default /)
memory_mb = 128                  # default 256
cpu = 0.5                        # cores, default 1
idle = "15m"                     # optional: stop when idle, start on the next request or trigger
outbound = ["api.github.com"]    # optional: the only hosts it may reach
```

`floor deploy` builds it (`cargo build --release --locked`), packs the binary in the `.floor`
release and ships it. floord migrates, starts the new version next to the old one with its
link token, `DATABASE_URL` and variables, waits for its health path, switches the route and
the engine's live connection to it, and stops the old one. `floor deployments rollback`
serves an earlier release again the same way ([deploys.md](deploys.md)).

## Testing

```rust
#[tokio::test]
async fn a_known_plate_opens_the_gate() {
    let t = floor::testing::TestApp::start(gate::app()).await;
    let admin = t.sign_in(&["admin"]);
    t.post("/api/vehicles", Some(&admin), json!({ "plate": "LEB-4821" })).await;
    t.mqtt("dev-1/events", &json!({ "event_id": "e1", "lane_id": 1, "plate": "LEB-4821" })).await.unwrap();
    assert_eq!(t.commands(), vec![("dev-1".into(), "open_gate".into())]);
    t.close().await;
}
```

- **`floor test`** runs `cargo test` for the backend with `FLOOR_TEST_DATABASE_URL` set to the
  local Postgres (`FLOOR_DEV_POSTGRES`, or the dev compose's), and checked queries built
  against `<name>_dev` with its migrations applied, unless the crate has `.sqlx/`. Arguments
  after it go to `cargo test` (`floor test visits -- --nocapture`).
- **The database:** `TestApp` makes a fresh one on `FLOOR_TEST_DATABASE_URL` (a Postgres where
  tests may create databases, e.g. `postgres://floor:floor@127.0.0.1:5432/postgres`), applies
  the migrations, and drops it on `close`.
- **The fake Floor:**
  - `sign_in(&["guard"])` gives a token it vouches for;
  - it answers KV, commands, publishes, jobs, messages, blob URLs and device config;
  - `add_device(hw, health)` and `answer_chat(text)` set what `device_info` and `chat` get;
  - it records every call, which `calls()`, `commands()`, `published()` and `sent()` return.
- **Triggers:** `mqtt`, `mqtt_batch(filter, &[(topic, json)])`, `tick`, `cron`, `job` and
  `device` run a trigger's handler and return what its ack would say.
- **The rest:** KV atomics, locks (held ones are refused at once, without waiting), rate
  limits and small blobs behave like Floor's; `realtime(channel, org, json)` hands a message to
  the backend's subscriptions; `audited()`, `blob(key)`, `kv(key)` show what the backend
  wrote; `cx()` gives a Cx to call Floor from the test itself; `sign_in_to_org(org, role,
  &perms)` signs in an organization member.

## Not yet

- **TypeScript handlers:** backends are Rust only for now. TypeScript routes in a V8 isolate
  were built (F7) and taken out on 2026-11-16 to keep the framework Rust-first; they're in
  git (`9491978`) if we come back to them. Dashboards still get their TypeScript client.
