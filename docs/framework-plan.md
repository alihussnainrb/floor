# The Floor framework: a plan

Status: **proposal for review**, 2026-11-15. Nothing here is built yet.

Floor is the infrastructure. The framework is how InLights products are built on it: Next.js
and Vercel, but for us only. It doesn't try to be general or to win developers over. It should be
fast, small and complete for our products on one 4 GB server.

In one paragraph: **a product's backend is one Rust crate whose routes are files in `api/`,
whose MQTT, device and cron handlers are files in `on/` and `jobs/`, and whose migrations are
SQL files in `db/`. `floor build` compiles all of it into one WebAssembly component, generates a
typed TypeScript client for the dashboard, and packs both into the `.floor` release file. floord
runs the component on the Wasmtime runtime it already has, so a product's backend costs
megabytes, not a Bun process.** TypeScript handlers may sit next to the Rust ones in the same
folder, but they're optional, come last, and only for glue.

Working name: "the Floor framework", crate `floor` (it absorbs today's `floor-sdk`). The name is
open.

---

## 1. What the products need

Read from the three backends (`sac-floor` on its `floor` branch, `street-lights`,
`Smart Traffic System`). All of them are one main API process plus helpers, written in TS.

| | SAC | street-lights | STS |
|---|---|---|---|
| Stack | Bun 1.3, Hono 4, Drizzle, zod 4 | Bun, Hono 4, Prisma 7, zod 4 | Node 24, NestJS 11, Drizzle, class-validator, socket.io |
| Endpoints | ~190 in 25 route files | ~224 | ~138 in 34 controllers |
| Tables / migrations | 49 / 48 | 36 / 56 | 26 / 24 |
| Postgres features | pgvector (HNSW face kNN), pg_trgm, plpgsql triggers, advisory locks | TimescaleDB hypertables, `time_bucket` | TimescaleDB (5 hypertables) |
| Dashboard → API | **Hono RPC** (`hc<AppType>`), zod shared with the SPA | hand-written `fetch` modules | axios + socket.io |
| Auth | Better Auth + Floor OIDC; 4 roles; ~15 resources × actions | own HS256 JWTs; 3 roles, ~17 capabilities; org scoping checked at boot | own JWTs, ranked roles, wardens scoped to junctions; separate responder tokens |
| Devices | MQTT client in the API: events → ingest under an advisory lock → decide → `open_gate`; retained config; OTA; JPEG previews at ~2 fps | MQTT client with a Redis leader lease; LoRa child pairing and keys; a separate ingest process | MQTT client feeding a 914-line signals service; separate ingest |
| Realtime | own WebSocket: lane cards (JSON) and preview frames (binary) | own WebSocket, Redis pub/sub between replicas | socket.io rooms per junction, commands over the socket |
| Background | `setInterval` every 2 s / 30 s / 12 h; OCR sweep; WhatsApp bot with an LLM | 60 s schedule loop container; alert evaluator; liveness sweep | **1 Hz** priority arbiter sending signed leases every 2 s; trip sweep |
| Prod memory | `memory_mb = 512` for the one Bun process | API 200–300 MB (its deploy doc) | API, ingest and a 512 MB sim |

What this tells the design:

1. **Typed end-to-end is not optional.** SAC's dashboard is typed through Hono RPC today. A
   Rust backend that hands the SPA untyped JSON is a step back. The framework must generate the
   client.
2. **Most backend code is CRUD over Postgres with role and tenant checks**, plus a few hot
   paths (SAC's gate decision, street-lights' MQTT uplinks, STS' priority engine).
3. **Each product rebuilt the same plumbing**: its own MQTT client and bridge, its own
   WebSocket hub, its own device JWTs and JWKS, its own ingest process, its own interval loops,
   its own leader lease. Floor already does most of that in floord. The framework's job is to
   make the rest disappear from product code.
4. **Raw SQL matters.** ~160 `sql` fragments in SAC, `time_bucket` in street-lights, pgvector
   kNN. An ORM that hides SQL would get in the way. Typed SQL is the right level.
5. **Logic shared between the SPA and the API** (SAC's plate matching and access rules, with
   test-vector files; street-lights' MQTT contracts; STS' view-models) must keep one source of
   truth.
6. **Long-lived state lives in memory today** (nonces, leases, the 1 Hz engine, preview
   fan-out). Request-scoped handlers need somewhere else for it: KV with TTLs, the database,
   floord's realtime hub, and ticks.

---

## 2. What Floor already gives us

- **The runtime** (`crates/runtime`): Wasmtime 50 inside floord, WASI 0.2 components, HTTP
  through gateway `worker` routes, queue jobs and cron, memory/time/concurrency limits per
  invocation, numbered versions with hot swap and rollback, invocations and logs kept 7 days.
  Wasmtime 50 also supports WASI 0.3 (native async) by default.
- **The contract** (`wit/floor.wit`, `inlights:floor@0.1.0`): `log`, `kv`, `config` (vars and
  secrets), `realtime.publish`, `queue.enqueue`, and the `jobs` export. That's all there is
  today. **SQL, blob, notify, devices, AI and MQTT publish aren't in the WIT yet**
  (docs/workers.md, "Not built yet").
- **The guest crate** (`crates/floor-sdk`): `http_handler!`, `export_jobs!`, thin wrappers over
  the WIT, a whole-body HTTP model.
- **Everything around it in floord**: the gateway (TLS, routes, rate limits), the MQTT broker,
  device tokens and presence, config and commands with acks, ingest into Timescale, the
  realtime hub (`devices`, `mqtt:`, `app:` channels over SSE/WebSocket), job queues and cron,
  webhooks, notify (email, WhatsApp, push), blob storage, AI and OCR, OIDC with ES256 tokens
  and JWKS, per-project Postgres databases and roles, `floor db migrate` (sqlx-style files),
  deploys from GitHub with environments.
- **The release file** (in progress in the main checkout, `crates/bundle`): a `.floor` tar with
  `floor.json` and parts `sites/`, `apps/`, `workers/`. The framework adds to it; it doesn't
  replace it.
- **Clients**: `@inlights/floor` (TS: sign-in with PKCE, `verifyToken`, realtime, KV, blobs…)
  and `inlights-floor` (Rust, over HTTP).

So the hard parts (a sandboxed runtime next to every Floor service, and deploys) exist. What's
missing is the developer-facing layer and a dozen host functions.

---

## 3. Research: what's out there

**The one you probably saw is Motia.** Its pitch is backend "steps" as files in one `steps/`
folder, in TypeScript, JavaScript and Python side by side (`create-user.step.ts` next to
`process_step.py`), each with a `config` (its trigger: HTTP, queue, cron, state, stream) and a
`handler`. Ruby is beta and Go planned. Since 1.0 it runs on **iii**, a Rust engine (Tokio and
Axum) that keeps queues, state, streams, cron and observability; each language's handlers run
as their own worker process that connects to the engine over a WebSocket and registers its
functions. iii is under the Elastic License (SDKs Apache 2.0), and its model has been changing
quickly (triggers were removed in iii 0.26). The other "any language in one folder" product is
Vercel's own `api/` directory, where `api/a.ts`, `api/b.py` and `api/c.go` each become a function
on their own runtime.

| Framework | What it is | Take | Skip, and why |
|---|---|---|---|
| **Motia / iii** | Steps as files in any language; a Rust engine with queues, state, streams, cron; a process per language | Files as the unit; triggers declared next to the handler (HTTP, queue, cron); one place that shows every flow | A process per language and a WebSocket hop per call (the opposite of minimal); its own state and queue store beside ours; ELv2 engine; a moving API |
| **Fermyon Spin 3** | WASI components in many languages in one app, one process; component dependencies over WIT | The component model and WIT as the language-neutral contract; several languages in one app through components | Another daemon with its own triggers, KV and config, outside Floor's projects (already decided in Phase 6); one component per route is wasteful for 200 routes |
| **Encore (TS, Go)** | Declare APIs, databases, pub/sub and cron in code; the framework generates infra, clients and docs; Encore.ts runs HTTP and validation in a Rust runtime under Node | Infra from code: `db/` and `on/` files *are* the resources; generated typed clients; a local dashboard of calls and traces; types checked at the edge (Rust) before user code runs | Multi-cloud provisioning, Node as the host, its cloud |
| **Shuttle** | Rust, infra from annotations (`#[shuttle_runtime::main]`, `#[Postgres]`) | Resources from annotations reads well in Rust | Its hosting shut down in January 2026 (moving to a beta "Neptune"): a reminder not to build on someone else's platform |
| **Nitric** | Multi-language infra-from-code; one SDK per language over a gRPC sidecar | Same resource API in every language | A sidecar per service; multi-cloud |
| **Loco.rs** | Rails for Rust on Axum and SeaORM: generators, migrations, jobs, mailers | Conventions and generators (`floor new route`), a test harness with a real DB, migrations next to code | Native processes, SeaORM (we want SQL), its own jobs, mailers and auth instead of Floor's |
| **Leptos / Dioxus fullstack** | Rust UI in the browser (wasm) with "server functions" called like local functions | The server-function idea: a typed call with no hand-written client | Rewriting React dashboards in Rust UI: our dashboards, Radix/Mantine and the team's React stay |
| **Next.js + Vercel** | File routes, a build that knows the whole app, one deploy per push, previews, env vars | File routes; one build → one release; per-branch environments (Floor has them) | React Server Components and SSR (our dashboards are SPAs behind sign-in); Node at runtime |

**What we take, together:** files as the unit (Next.js, Motia), resources and triggers declared
in code (Encore, Motia), WIT components as the cross-language contract (Spin), generated typed
clients (Encore, Hono RPC, server functions), conventions and a real-DB test harness (Loco).

**What we skip, together:** a process per language, sidecars, another engine or daemon,
multi-cloud provisioning, ORMs, SSR, and rewriting the dashboards.

---

## 4. The framework's shape

### 4.1 A project

```
sac/
├── floor.toml
├── Cargo.toml              one crate: the backend
├── api/                    HTTP routes, one file per path
│   ├── venues/
│   │   ├── index.rs        GET, POST   /api/venues
│   │   └── [id].rs         GET, PATCH, DELETE   /api/venues/:id
│   ├── visits/
│   │   ├── index.rs
│   │   └── [id]/remarks.rs
│   ├── gates/[id]/open.rs  POST /api/gates/:id/open
│   └── edge/events.rs      the HTTPS fallback for Nanos
├── on/                     triggers from Floor
│   ├── mqtt/events.rs      sac/+/events
│   ├── mqtt/status.rs      sac/+/status
│   └── device/online.rs    a device came online
├── jobs/                   queue jobs, cron and ticks
│   ├── ocr-sweep.rs        every 30 s
│   └── media-retention.rs  0 */12 * * *
├── channels.rs             realtime channels and their message types
├── permissions.rs          roles × resources × actions (one source for API and UI)
├── src/                    shared Rust: models, domain logic (ingest, decide, plate matching)
├── db/
│   └── migrations/         0048_floor_sub.sql …  (sqlx-style, what `floor db migrate` reads)
└── web/                    the React + Vite dashboard, unchanged
    └── src/floor.gen.ts    generated: typed client, channels, permissions
```

- `[id]` is a path parameter, `[...rest]` a catch-all, as in Next.js. Files under `src/` are not
  routes.
- The whole backend is **one crate and one component**. The file layout is for people; the
  build turns it into one router. One component per route (as in Spin) would compile 200 copies
  of serde and SQL glue.
- A `build.rs` (crate `floor-build`) walks `api/`, `on/` and `jobs/` and generates the module
  tree and a static router (`match` on segments, no regex). So `cargo build`, `cargo test` and
  rust-analyzer work with nothing else installed.

### 4.2 A route

```rust
// api/visits/[id]/remarks.rs  →  POST /api/visits/:id/remarks
use floor::prelude::*;
use crate::model::Remark;

#[derive(Deserialize, Type)]
pub struct Input {
    pub text: String,
}

#[post(can = "visits:remark")]          // checked by floord before the component runs
pub fn post(cx: &Cx, id: Uuid, input: Json<Input>) -> Result<Remark> {
    let remark: Remark = cx.db()
        .query("insert into remarks (visit_id, author, text)
                select $1, $2, $3 from visits where id = $1 and organization_id = $4
                returning *")
        .bind(id).bind(cx.user()?.id).bind(&input.text).bind(cx.org()?)
        .one()?;                        // NotFound → 404 if the visit isn't this org's
    cx.realtime().publish(channels::Visits, &VisitChange::Remarked { id })?;
    Ok(remark)
}
```

- **Handlers are plain functions, not `async`.** Each request runs in its own instance, and
  every host call (SQL, KV, publish) is async on floord's side: the instance waits, floord's
  threads don't. So product code needs no async Rust at all, which is most of what makes Rust
  hard for a TS team. When two queries should run at once, `cx.join(a, b)` does it; WASI 0.3's
  native async can back that later without changing handlers.
- **Inputs are extractors:** path params by name and type, `Json<T>`, `Query<T>`, `Form<T>`,
  raw `Body`, headers. A body that doesn't parse is a `400` with the field, before the handler.
- **Outputs:** any `Serialize + Type` value (JSON, `200`), `Created<T>` (`201`), `Redirect`,
  `Stream` (files), `Response` for anything else. `Result` errors map to status codes.
- **Every route must say who may call it:** `public`, `signed_in`, `role = "…"` or
  `can = "resource:action"`. A route without one fails the build (street-lights checks this at
  boot today; we check it at compile time). The route table carries this, so **floord checks
  the token and the permission before it instantiates anything**: an unauthorized request costs
  nothing.

### 4.3 Triggers

```rust
// on/mqtt/events.rs
#[mqtt("+/events", qos = 1)]            // inside the project's prefix: sac/+/events
pub fn events(cx: &Cx, msg: Mqtt<EdgeEvents>) -> Result<()> {
    let decisions = ingest::batch(cx, msg.device(), &msg.body)?;   // tx + advisory lock
    for d in decisions.opens() {
        cx.devices().command(d.device, "open_gate", &d.args)?;     // Floor tracks the ack
    }
    Ok(())
}

// jobs/ocr-sweep.rs
#[every("30s")]
pub fn ocr_sweep(cx: &Cx) -> Result<()> { … }

// on/device/online.rs
#[device(online)]
pub fn online(cx: &Cx, dev: Device) -> Result<()> { … }
```

| Trigger | Delivered by | Replaces in products |
|---|---|---|
| `#[get]`, `#[post]`, … | the gateway | Hono/Nest routers |
| `#[mqtt("…")]` | floord's broker, in-process (a function call, not a socket) | each API's long-lived MQTT client, the bridge, EMQX REST calls |
| `#[device(online \| offline \| claimed)]`, `#[floor("message.received")]` | floord's events, in-process | webhooks to our own backends |
| `#[job(queue = "…")]` | the queue (retries with backoff) | ad-hoc `setInterval` retries |
| `#[cron("0 2 * * *")]` | floord's cron (Asia/Karachi) | the street-lights scheduler container |
| `#[every("2s")]` | a new tick in floord: one run at a time, skipped if the last is still going | `setInterval` loops, leader leases |

Ingest rules (Timescale writes) stay as Floor config, not product code: street-lights' and
STS' ingest processes go away with no framework code at all.

### 4.4 Floor's services, typed

`Cx` is the one handle. Every method maps to a WIT function that floord implements in-process
for the caller's project, so tenancy is enforced by floord, not by product code.

| `cx.` | Does | WIT today? |
|---|---|---|
| `db()` | parameterised queries, rows into `#[derive(Row)]` types, `tx(\|tx\| …)` with rollback when the invocation ends | **new: `sql`** |
| `kv()`, `cache()` | KV with TTL (nonces, leases, rate limits) | `kv` yes; cache new |
| `blob()` | put, get, presigned URLs | **new** |
| `queue()` | enqueue, delay | yes |
| `realtime()` | publish on typed channels | yes (`app:` only) |
| `devices()` | desired config, commands with acks, presence, revoke | **new** |
| `mqtt()` | publish raw (retained, QoS) inside the project's prefix | **new** |
| `notify()` | email, WhatsApp, push, templates | **new** |
| `ai()` | chat, OCR | **new** |
| `user()`, `org()`, `can()` | the caller, checked by floord: `sub`, org, roles, permissions | **new: `caller`** |
| `config()`, `secret()` | variables and secrets | yes |
| `fetch()` | outbound HTTP (public addresses only) | yes (`wasi:http`) |
| `log` / `tracing` | lines in the invocation's log | yes |

**The database.** floord keeps one small pool per project database, as the project's own role,
and shares it across invocations, instead of every Bun process holding 10–20 connections.
Statements get the invocation's remaining time as their timeout. Rows cross the boundary as
typed values (no JSON round trip). Advisory locks, pgvector, `time_bucket` and triggers work
unchanged: it's the same Postgres, through SQL.

**Migrations** are plain SQL in `db/migrations/` (sqlx-style names, which `floor db migrate`
already reads). They go in the release file. On deploy floord applies new ones before
activating the new version; a failing one fails the deploy and the old version keeps serving.
Rule: a migration must work with the version before it (add first, remove a release later),
because requests in flight finish on the old version. SAC's 48 Drizzle migrations and
street-lights' 56 Prisma ones are already SQL files and carry over as they are.

**Types from the database.** Phase 1: `#[derive(Row)]` structs written by hand, checked at
runtime with a clear error. Later, `floor db check` (in CI) prepares every query against a
throwaway database with the migrations applied and fails the build on a wrong column or type,
the way sqlx's offline mode does, but without a database connection at compile time.

### 4.5 Realtime and permissions, declared once

```rust
// channels.rs
channel!(Lanes = "lanes", LaneCard);          // app:lanes, messages are LaneCard
channel!(Visits = "visits", VisitChange);

// permissions.rs
permissions! {
    roles: [admin, guard, user, group_admin],
    visits:   { read: [admin, guard, group_admin], remark: [admin, guard] },
    persons:  { read: [admin, guard], write: [admin] },
    …
}
```

Both generate Rust (for `#[post(can = …)]` and `cx.can()`) and TypeScript (typed subscribe and
the UI's `can()`), so SAC's `permissions.ts` stops being shared by hand. Dashboards keep
listening through floord's hub as they can today; preview frames and other binary streams go
from the device's MQTT topic to the hub without passing through product code.

### 4.6 The dashboard's typed client

`floor build` (and `floor dev`) writes `web/src/floor.gen.ts`:

```ts
import { api, channels, can } from './floor.gen'

const remark = await api.visits.remarks.post(visitId, { text })   // → Remark
const page = await api.visits.get({ query: { lane, cursor } })    // → Page<Visit>
floor.realtime.subscribe(channels.lanes, (card) => …)             // card: LaneCard
if (can(user, 'visits:remark')) …
```

- How: the same crate also builds natively (for tests, below). A native run of it prints the
  route table and every input/output type, through `#[derive(Type)]` (specta), and `floor
  build` turns that into TypeScript types, a fetch client and an OpenAPI file. Nothing is
  hand-written and nothing can drift: a renamed field breaks `tsc` in `web/`.
- It uses `@inlights/floor`'s `FloorSignIn` for the token, and is plain functions, so TanStack
  Query (SAC) or the existing fetch modules (street-lights) wrap it as they like.
- Optional zod schemas for forms come from the same types.
- **Logic both sides need** (plate matching, access rules): it lives in Rust under `src/`, and
  the UI either keeps a TS copy checked against the same test-vector files (SAC already has
  them), or calls the API. Compiling it to browser wasm is possible but not worth it at first.

### 4.7 JS and TS handlers (optional)

A file `api/reports/monthly.ts` may sit next to the `.rs` files:

```ts
import { db, blob } from 'floor:app'          // the same WIT, through jco bindings
export const GET = route({ can: 'reports:read' }, async (cx, { query }) => { … })
```

`floor build` compiles every TS handler of the project into **one** JS component (with jco and
ComponentizeJS, or the experimental QuickJS build), and the route table sends those paths to it.
The Rust and TS components share the project, its database pool, KV, channels and types.

| | Rust handlers | TS handlers in wasm |
|---|---|---|
| Component size | ~1–4 MB for a whole backend | ~8 MB for the SpiderMonkey engine (StarlingMonkey), ~0.75 MB on QuickJS (experimental) |
| Speed | close to native | an interpreter in wasm: several times slower on CPU work |
| Memory per request | what the handler uses | the JS engine's heap on top |
| npm | none | pure-JS packages only; nothing using `node:` built-ins, Bun APIs or native addons |
| Maturity | Wasmtime and wit-bindgen are solid | ComponentizeJS is younger; a memory-growth report in long runs is open |
| Types to the dashboard | generated | generated from the same WIT and TS types |

**Recommendation:** Rust is the default and the only thing built at first. TS handlers come in
the last phase, only if a real need shows up (a pure-JS library we don't want to port), and
never on hot paths (MQTT, gate decisions). Python and other languages: anything that builds a
WASI component against `inlights:floor` already runs, but we won't write SDKs for them. The
"any language in one folder" idea is kept through components and WIT, not through a process per
language.

### 4.8 Native, when wasm is the wrong tool

The same crate builds natively with `--features native`. Then `Cx` talks to floord over a local
socket (the same WIT calls, as RPC) and `floor build` packs a binary that runs as an app under
`floor-app@.service`. That's for:

- **tests** (`cargo test` with a real Postgres and a fake host that records realtime, notify and
  commands: Loco's idea);
- **a crate that won't build for wasm** (threads, raw sockets, C libraries);
- **work that must hold state in memory at a fast rate**, like STS' 1 Hz priority arbiter with
  signed leases every 2 s. It might fit `#[every("1s")]` with its state in KV; if not, it runs
  native.

Native costs a process (a Rust binary is ~10–20 MB idle, still far below Bun) and loopback hops,
so it's the exception, chosen per backend in `floor.toml`.

### 4.9 floor.toml and the release file

```toml
project = "sac"

[backend]                                 # the framework's target
mount = "access-control.inlights.ai/api"  # path-mounted: SPA and API on one hostname, no CORS
memory_mb = 64                            # per request
timeout = "15s"
# mode = "native"                         # the exception (4.8)

[[sites]]
name = "dashboard"
build = "bun install --frozen-lockfile && bun run build"
dir = "web/dist"
hostname = "access-control.inlights.ai"
spa = true
```

`floor build` produces one `.floor` file:

```
sac-1.5.0+3f2c1ab.floor
├── floor.json            manifest: targets, routes (method, path, auth), triggers, channels
├── backend/api.wasm      the Rust component (precompiled by floord on upload, not at boot)
├── backend/api-js.wasm   only if there are TS handlers
├── backend/migrations.tar
└── sites/dashboard.tar.gz
```

This adds a `backend` kind to the format the deploys work is defining (`crates/bundle`); that
work owns the format, and this needs agreeing with it. A `backend` deploy is: apply migrations,
precompile, register routes and triggers, activate, in that order, with rollback to the
previous version as today.

Path-mounted targets (one hostname, SPA at `/`, API at `/api`) were also on SAC's list of Floor
gaps.

### 4.10 Local dev

```bash
floor new sac                 # the layout above, from a template
floor dev                     # everything below, one command
floor new route visits/[id]/remarks --post
floor test                    # cargo test, native, against a local Postgres
```

`floor dev`:

1. points at a dev floord: the local one (`deploy/compose.yml` + `cargo run -p floord`), or the
   project's `dev` environment on floor.inlights.ai (cheap now: a wasm backend in an
   environment costs megabytes, so every developer can have one);
2. watches `api/`, `on/`, `jobs/`, `src/`, `db/`: rebuilds the component (incremental, dev
   profile), uploads it as a dev version and swaps it in; applies new migrations; regenerates
   `floor.gen.ts` so Vite's HMR picks up type changes;
3. runs Vite for `web/` with `/api` proxied to floord;
4. prints each invocation (route, status, time, SQL count) as it happens, and links to the
   console's worker logs.

---

## 5. Footprint on the 4 GB server

The figures below are estimates from Floor's own worker numbers and typical runtimes. **Phase F0
measures them on a real SAC route before anything else is built.**

| | Bun/Node per product (today) | Floor framework (wasm in floord) |
|---|---|---|
| Processes | 1–3 per product (API, ingest, scheduler) | 0 new: inside floord |
| Idle memory | 200–300 MB (street-lights' API, its docs); SAC capped at 512 MB | compiled code of one component, ~5–20 MB |
| Under load | the JS heap grows and stays | + the memory of requests in flight (a few MB each), freed after |
| DB connections | a pool per process (SAC: 10) | one shared pool per project in floord, a few connections (each Postgres backend is several MB) |
| MQTT, realtime, ingest | each product's own client, hub and process | floord's, already running |
| A staging environment | another set of processes | another component, megabytes |
| CPU | JIT, fast once warm; GC pauses | Rust in wasm ~1.1–1.5× native on compute, no GC; JSON in serde; in-process host calls instead of network hops |
| Cold start | process boot, seconds | instantiation with a pooling allocator, microseconds; compile once at deploy |

On today's server that's the difference between "three products need ~1 GB of JS runtimes
before they do anything" and "three products fit in floord's existing ~100–200 MB plus tens of
MB". The rest of the box stays for Postgres, which is what the products actually lean on.

Runtime work this needs (part of F1): turn on Wasmtime's pooling allocator with copy-on-write
memory images (the feature is compiled in, not configured), and store precompiled components
so floord doesn't compile each active version at boot.

F0's gates, against SAC's current Bun API on the same box:

- idle cost per product backend ≤ 25 MB;
- p50 and p99 for a list route and the MQTT → `open_gate` path no worse than Bun's;
- instantiation overhead < 100 µs at p99;
- first request after a deploy < 50 ms (precompiled);
- a full rebuild in `floor dev` < 10 s for a SAC-sized crate.

If a gate fails, we learn it in a week and change course (for example, native as the default
mode with the same API).

---

## 6. Risks

| Risk | Mitigation |
|---|---|
| Rust is slower to write than TS for the team | sync handlers (no async), extractors, generated clients, `floor new` generators; typed end-to-end removes a class of bugs we fix today; port SAC route by route, not in one go |
| Crates that don't build for wasm (sockets, threads, tokio) | everything I/O goes through `Cx` anyway; outbound HTTP through `wasi:http`; native mode for the rest |
| Product code inside floord | each request is its own sandbox with memory and time limits (already true for workers); host functions are Floor's code, reviewed like any other; the alternative (a process per product) is what we're leaving |
| Compile times as the crate grows | one crate, dev profile with `opt-level = 1`, incremental; split domain logic into a second crate if it hurts |
| Losing what the TS ecosystem gave for free (Better Auth, zod, Drizzle) | Floor OIDC replaces Better Auth (SAC is already halfway); serde + `Type` replace zod; SQL replaces Drizzle; generated zod for forms |
| WASI 0.3 and ComponentizeJS still young | start on WASI 0.2 with sync handlers (works today); JS handlers last and optional |
| The `.floor` format is being changed by another session | the `backend` kind is a proposal to that work, merged after it lands |

---

## 7. Phases

Each phase ends with something running. Floor's phase numbers continue after this plan is
accepted; the F-numbers are for this plan.

| Phase | Scope | Done when |
|---|---|---|
| **F0 Spike** (~1 week) | One SAC list route and the MQTT events → `open_gate` path, hand-written against an `sql` host function, in floord; the same routes on Bun; measured | the gates in §5 have numbers, and we decide go / change course |
| **F1 Host** | WIT `inlights:floor@0.2.0`: `sql` (queries, transactions), `blob`, `devices`, `mqtt`, `notify`, `ai`, `caller`, cache; pooling allocator and precompiled components; MQTT and device-event triggers and `every` ticks in the runtime | `examples/workers/hello` uses every interface; triggers have tests |
| **F2 The crate** | `floor` (absorbing `floor-sdk`): `Cx`, extractors, errors, `#[get]`…`#[every]`, `permissions!`, `channel!`; `floor-build` file router; auth checked by floord from the route table; native build with a test host | a sample backend with routes, a trigger and a job passes `cargo test` and runs in floord |
| **F3 Release and deploy** | the `backend` target in `floor.toml` and the `.floor` file; migrations applied on deploy; path-mounted targets | a push deploys the sample backend and its site from one `.floor` file, with migrations, and rolls back |
| **F4 Typed client** | route table and types → `floor.gen.ts`, OpenAPI, optional zod; typed channels and `can()` | the sample dashboard calls every route through the generated client and `tsc` catches a renamed field |
| **F5 Dev loop** | `floor new`, `floor new route`, `floor dev` (watch, swap, migrate, regenerate, Vite proxy, invocation stream), `floor test` | edit a route → the dashboard sees the change in under 10 s |
| **F6 SAC** | port SAC behind the same hostname, a domain at a time: the gateway sends ported paths to the component and the rest to the Bun app until it's empty; MQTT ingest and decide first (the hot path), then directory, visits, devices, groups; Better Auth retired for Floor OIDC; then the Bun process goes | SAC runs with no Bun process; its memory and latency are compared with F0's numbers |
| **F7 `floor db check`** | queries checked against the migrations in CI | a wrong column fails CI |
| **F8 TS handlers** (only if needed) | one JS component per project from `api/**/*.ts`, the same `floor:app` API | a TS route and a Rust route share a table and a channel in one release |
| **Later** | street-lights (when 8c resumes) and STS on the framework; STS' priority engine tested on `every("1s")` or run native | |

**The first product is SAC.** It's being moved to Floor now, it uses almost every Floor
service (devices, MQTT, realtime, files, OCR, WhatsApp, AI, OIDC), its hot path (event → gate
decision) is where in-process MQTT triggers pay off most, and its dashboard already depends on a
typed client, so it shows whether the generated one is good enough. Its Floor gaps (device
token audience, service-client broker sign-in, service-client revoke, path-mounted targets) are
fixed in floord along the way, since the framework makes most of them disappear: a backend
inside floord doesn't sign in to the broker at all.

The port is gradual on purpose: at every step SAC works, half on Bun and half on the
framework, behind one hostname.

---

## 8. Decisions for review

1. **Wasm in floord by default, native as the exception.** (Alternative: native Rust apps under
   `floor-app@` by default, which is simpler to debug but costs a process per product.)
2. **Sync handlers** on WASI 0.2 now, `cx.join` for concurrency, WASI 0.3 underneath later.
3. **One crate and one component per backend**, file routes generated by `build.rs`.
4. **Auth declared on every route and checked by floord** before the component runs.
5. **Plain SQL with typed rows**, no ORM; checked queries later.
6. **TS handlers last and optional;** no Python or other language SDKs.
7. **SAC first**, ported gradually behind one hostname.
8. **The name.**

---

## Sources

- Motia: [GitHub](https://github.com/MotiaDev/motia), [multi-language guide](https://www.mintlify.com/MotiaDev/motia/guides/multi-language), [README for 1.0 RC](https://cdn.jsdelivr.net/npm/motia@1.0.4-rc.1/README.md)
- iii: [README](https://cdn.jsdelivr.net/gh/iii-hq/iii@main/README.md), [docs index](https://docs.iii.dev/docs/llms.txt)
- Spin 3: [Announcing Spin v3.0](https://spinframework.dev/blog/announcing-spin-3), [The New Stack](https://thenewstack.io/webassembly-gets-polyglot-development-boost-in-spin-3-0/)
- Encore: [Encore for TypeScript](https://encore.dev/blog/encore-for-typescript), [Rust runtime](https://encore.dev/blog/rust-runtime)
- Shuttle: [shutdown notice](https://docs.shuttle.dev/docs/shuttle-shutdown.md)
- Nitric: [v1 release](https://nitric-website-4ylokpljx-nitrictech.vercel.app/blog/v1-release)
- Loco: [loco.rs docs](https://loco.rs/llms-full.txt), [0.16 release](https://github-users.yhajoa.workers.dev/loco-rs/loco/releases/tag/v0.16.0)
- Leptos and Dioxus: [leptos on docs.rs](https://docs.rs/crate/leptos/latest), [Dioxus 0.7 RC notes](https://newreleases.io/project/github/DioxusLabs/dioxus/release/v0.7.0-rc.1)
- WASI 0.3: [wasi.dev](https://wasi.dev/releases/wasi-p3)
- ComponentizeJS: [GitHub](https://github.com/bytecodealliance/componentizejs), [QuickJS build thread](https://bytecodealliance.github.io/zulip-archive/stream/387620-ComponentizeJS/topic/componentize-js.20backed.20by.20.60quickjs.60.html), [memory growth thread](https://bytecodealliance.github.io/zulip-archive/stream/206238-general/topic/Continuous.20memory.20growth.20in.20jco.20component.html)
- Floor: [workers.md](workers.md), [architecture.md](architecture.md), [deploys.md](deploys.md), [data.md](data.md), [realtime.md](realtime.md), [`wit/floor.wit`](../wit/floor.wit)
