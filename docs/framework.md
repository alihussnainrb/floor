# The Floor framework: writing a backend

A product's backend is one Rust crate. Its routes are files in `api/`, its triggers are files
in `on/` and `jobs/`, and its migrations are SQL in `db/migrations/`. floord's engine runs it
([engine.md](engine.md)): it feeds the backend MQTT messages, device events, ticks and queue
jobs, checks callers' tokens, and swaps versions without losing anything. The plan behind it
is [framework-plan.md](framework-plan.md). A working example, cut down from SAC's gate, is
[`examples/backends/gate`](../examples/backends/gate).

## A backend

```
gate/
├── Cargo.toml            floor, sqlx, serde, serde_json; [build-dependencies] floor-build
├── build.rs              fn main() { floor_build::generate() }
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

The build step (`floor-build`, run from `build.rs`) turns the files into a module tree and
`pub fn app() -> floor::App`:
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

A token is checked by floord over the link (`VerifyUser`): Floor's signature, unexpired, and
**for this project**. The answer is remembered for a minute, or less if the token runs out
sooner. No token, or a token floord doesn't vouch for, is a 401; a valid token without the
permission is a 403.

**What a handler takes,** after `cx: Cx`:

| Extractor | |
|---|---|
| `Json<T>` | the body; one that doesn't fit is a 400 naming the field |
| `Query<T>` | the query string |
| `Path<T>` | path parameters: `Path<i64>`, `Path<(i64, String)>`, or a struct by name |
| `Body` | the raw body (up to 1 MiB) |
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
  | a failed call to Floor | 502 |
  | anything else | 500, logged; the caller sees "internal error" |

- **sqlx errors map themselves:** no row is 404, a unique violation is 409.

## Triggers

```rust
// on/mqtt/events.rs
#[mqtt("+/events")]                                   // <project>/+/events
pub async fn events(cx: Cx, msg: Mqtt<PlateEvent>) -> Result<()> { … }

// jobs/sweep.rs
#[every("30s")]                                       // one run at a time
pub async fn sweep(cx: Cx) -> Result<()> { … }

// jobs/receipts.rs
#[job(queue = "receipts", concurrency = 2)]           // an Err fails the job; the queue retries it
pub async fn send(cx: Cx, job: Job<Receipt>) -> Result<()> { … }

// on/presence.rs
#[device(online, offline)]
pub async fn presence(cx: Cx, ev: DeviceEvent) -> Result<()> { … }

#[background]                                         // in the live version, until it's drained
pub async fn arbiter(cx: Cx, mut stop: Stop) -> Result<()> { … }
```

- **Acks:** `Ok` acks the trigger; an `Err` is logged, counted and acked with its message.
  Delivery is at least once, so a handler that changes data should notice an event it has
  seen (the gate keeps event ids).
- **Message types:**
  - `Mqtt<T>` parses a JSON payload and gives the topic, the device (the level after the
    project) and the body;
  - `MqttRaw` gives the bytes;
  - `Job<T>` gives the job's id, its attempt and its body.
- **Tick names** are the file and function: `jobs/sweep.rs`'s `sweep` is `sweep.sweep`.
- **Cron:** floord's cron enqueues a job (`floor cron set … --queue receipts`), and a `#[job]`
  handler takes it.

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

## Permissions and channels

```rust
// permissions.rs
floor::permissions! {
    visits: { read: [admin, guard] },
    gates: { open: [admin, guard] },
    vehicles: { write: [admin] },
}

// channels.rs
floor::channel!(pub Lanes = "lanes", crate::model::LaneCard);
```

A `can = "…"` that `permissions.rs` doesn't define stops the backend at start, and fails its
tests.

## The dashboard's client

The backend writes its dashboard's client from what it registered, so the two can't drift:

```bash
gate --ts web/src/floor.gen.ts --zod web/src/floor.zod.ts --openapi web/openapi.json
```

```ts
import { api, channels, can, configure, listen, ApiError } from './floor.gen'

configure({ token: () => signIn.accessToken() })          // @inlights/floor's FloorSignIn, say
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
  - `listen`, which takes `@inlights/floor`'s `floor.realtime` or anything with the same
    `subscribe`;
  - `permissions`, `Permission` and `can`.
- **`--zod`** writes a schema per type (`VisitSchema.parse(x)`), typed against the client's
  types.
- **`--openapi`** writes an OpenAPI 3.1 document, with each route's auth as `x-floor-auth`.

Renaming `Visit.plate` in Rust and regenerating made `tsc` fail at each place the gate's
dashboard read `.plate` (`examples/backends/gate/web`).

The handler files are included by path, so `cargo fmt` doesn't reach them; run `rustfmt
--edition 2024` on `api/`, `on/` and `jobs/` (`floor dev` will).

## Running it

| Variable | |
|---|---|
| `FLOOR_LINK`, `FLOOR_LINK_TOKEN` | floord's engine (`unix:/run/floor/link.sock`, `127.0.0.1:7811` on a laptop) and the backend's token. Without them: HTTP only, no triggers, signed-in routes refused |
| `PORT`, or `FLOOR_HTTP` | HTTP on `127.0.0.1:$PORT` (default 3000), or `FLOOR_HTTP` as an address |
| `DATABASE_URL`, `FLOOR_DB_POOL` | the project's database (a pool of 4) |
| `FLOOR_MIGRATE=1` | apply `db/migrations` at start (on Floor, floord will) |
| `FLOOR_LOG` | the log filter, default `info` |

- **Lifecycle:** at start the backend connects, says what it wants to hear, serves HTTP and
  says it's ready. When a newer version takes over (drain) or it gets SIGTERM, it stops taking
  connections and stops its background tasks. It finishes what's in flight (up to 30 s), then
  exits 0.
- **If floord restarts,** it connects again, and floord sends again whatever wasn't acked.
- **`gate --describe`** prints the manifest: routes with who may call them, triggers,
  permissions and migrations.

A token for running a backend by hand:

```
POST /v1/projects/{slug}/backends/tokens   {"deployment": "optional"}   → {"token", "link"}
```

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

- **The database:** `TestApp` makes a fresh one on `FLOOR_TEST_DATABASE_URL` (a Postgres where
  tests may create databases, e.g. `postgres://floor:floor@127.0.0.1:5432/postgres`), applies
  the migrations, and drops it on `close`.
- **The fake Floor:**
  - `sign_in(&["guard"])` gives a token it vouches for;
  - it answers KV, commands, publishes and jobs;
  - it records every call, which `calls()`, `commands()` and `published()` return.
- **Triggers:** `mqtt`, `tick`, `job` and `device` run a trigger's handler and return what its
  ack would say.

## Not yet

- **F3:** a `backend` in `floor.toml` and the `.floor` file; floord applying migrations
  before start.
- **F5:** `floor dev`.
- **F7:** TypeScript handlers.
- **Smaller gaps:**
  - compile-time-checked queries (sqlx's `query!` works with its offline data; nothing
    generates it yet);
  - request size and time limits per route;
  - signed-in WebSockets.
