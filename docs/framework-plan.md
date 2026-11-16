# The Floor framework: a plan

Status: **proposal for review**, revised 2026-11-15. Nothing here is built yet.

Floor is the infrastructure. The framework is how InLights products are built on it: Next.js
and Vercel, but for us only. It doesn't try to be general or to win developers over. It should be
fast, small and complete for our products on one 4 GB server. Products will be rewritten on it;
nothing has to stay on Bun or Node.

In one paragraph: **a product's backend is one Rust crate. Its routes are files in `api/`, its
MQTT, device and cron handlers are files in `on/` and `jobs/`, and its migrations are SQL files in
`db/`. `floor build` compiles it into one native Linux binary, generates a typed TypeScript client
for the dashboard, and packs both into the `.floor` release file. floord is the engine that runs
it, serverless-style: it starts the product's process in a sandbox, hands it requests, MQTT
messages, device events, jobs and ticks over a local socket, swaps versions with no downtime, and
stops idle environments.** Developers write handlers; they never manage processes. Backends are
Rust only for now (TypeScript handlers were built in F7 and taken out, 2026-11-16).

Working names: "the Floor framework" (crate `floor`) for what developers write against, and "the
engine" for the part of floord that runs it. Both names are open.

---

## 1. What the products need

Read from the three backends (`sac-floor` on its `floor` branch, `street-lights`,
`Smart Traffic System`). Each runs one main API process in TypeScript, plus helper processes.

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

What this means for the design:

1. **The client must be typed end to end.** SAC's dashboard is typed through Hono RPC today,
   and a Rust backend that gives the SPA untyped JSON would be a step back. So the framework
   generates the client.
2. **Most code is CRUD over Postgres with role and tenant checks.** There are a few hot paths:
   SAC's gate decision, street-lights' uplinks and STS' priority engine.
3. **Every product rebuilt the same plumbing:** an MQTT bridge, a WebSocket hub, device JWTs and
   JWKS, an ingest process, interval loops and leader leases. floord already does most of this.
   The framework should make the rest disappear from product code.
4. **The products depend on raw SQL:** ~160 `sql` fragments in SAC, `time_bucket` in
   street-lights and pgvector kNN. An ORM would get in the way, so the framework uses typed SQL.
5. **Some logic is shared between the SPA and the API** (SAC's plate matching and access rules,
   with test-vector files; street-lights' MQTT contracts; STS' view-models). It needs one source
   of truth.
6. **Some state really lives in memory:** STS' 1 Hz engine and SAC's preview fan-out. The
   runtime model must allow long-lived state, not only request-scoped handlers.

---

## 2. What Floor already has

- **Apps as sandboxed services**: the deploys rework in the main checkout runs apps as
  `floor-app@.service` systemd units (memory and CPU limits, 512 processes, no-new-privileges),
  without containers. Logs already land in the journal, which floord reads.
- **The release file** (`crates/bundle`, in progress): a `.floor` tar with `floor.json` and parts
  `sites/`, `apps/`, `workers/`. A framework backend ships as an `apps/` part plus its manifest.
- **Everything around it in floord**: the gateway (TLS, routes, rate limits, path routing), the
  MQTT broker, device tokens and presence, config and commands with acks, ingest into Timescale,
  the realtime hub (`devices`, `mqtt:`, `app:` channels over SSE/WebSocket), job queues and cron,
  webhooks, notify (email, WhatsApp, push), blob storage, AI and OCR, OIDC with ES256 tokens and
  JWKS, a Postgres database and role per project, `floor db migrate` (sqlx-style files), deploys
  from GitHub with environments.
- **Wasm workers** (`crates/runtime`, Wasmtime 50, `wit/floor.wit`): small functions with KV,
  config, realtime and queues. They stay for what they're good at: small, short, isolated jobs.
- **Clients**: `@inlights/floor` (TS: sign-in with PKCE, `verifyToken`, realtime, KV, blobs…)
  and `inlights-floor` (Rust, over HTTP).

What's missing: the engine's control of backends (start, feed, swap, stop), the local protocol
between floord and a backend, the framework crate itself, codegen, and the dev loop.

---

## 3. Research

### 3.1 Frameworks

**The one you probably saw is Motia.** Its backend "steps" are files in one `steps/` folder,
written in TypeScript, JavaScript and Python side by side (`create-user.step.ts` next to
`process_step.py`). Each step has a `config` (its trigger: HTTP, queue, cron, state or stream)
and a `handler`. Ruby is in beta and Go is planned. Since 1.0 it runs on **iii**, a Rust engine
(Tokio and Axum) that keeps queues, state, streams and cron. Each language runs as its own worker
process and talks to the engine over a WebSocket. iii is under the Elastic License (SDKs Apache
2.0) and changes quickly (triggers were removed in iii 0.26). The other "any language in one
folder" product is Vercel's `api/` directory, where `a.ts`, `b.py` and `c.go` each become a
function on its own runtime.

| Framework | Take | Skip, and why |
|---|---|---|
| **Motia / iii** | Files as the unit; the trigger declared next to the handler; an engine in Rust that owns triggers | A process per language and a WebSocket hop per call; its own state and queue store beside ours; ELv2; a moving API |
| **Fermyon Spin 3** | Many languages in one app through components and WIT | Another daemon outside Floor's projects (ruled out in Phase 6); wasm's costs (below) |
| **Encore** | Resources and triggers declared in code; generated typed clients; validation in Rust before user code runs; a local view of every call | Multi-cloud provisioning, Node as the host, its cloud |
| **Shuttle** | Resources from Rust annotations read well | Its hosting shut down in January 2026: a lesson in not building on someone else's platform |
| **Nitric** | The same resource API in every language | A gRPC sidecar per service; multi-cloud |
| **Loco.rs** | Conventions and generators; a test harness with a real database; migrations next to code | SeaORM (we want SQL), and its own jobs, mailers and auth instead of Floor's |
| **Leptos / Dioxus** | Server functions: a typed call with no hand-written client | Rewriting the React dashboards as a Rust UI |
| **Next.js + Vercel** | File routes; one build makes one release; environments per branch | Server components and SSR (our dashboards are SPAs behind sign-in); Node at runtime |

### 3.2 Ways to run many products on one server

Every multi-tenant platform needs a boundary between tenants: a process, a virtual machine, or
code that runs inside a sandbox the server controls. Native code from several products can't
share one process safely: a crash, stack overflow or out-of-memory in one ends the process for
all, an endless loop can't be stopped, nothing can cap one product's memory, and Rust can't
swap one product's code while the process runs.

| Engine | What it is | Finding | Verdict |
|---|---|---|---|
| **Wasmtime** (wasm in floord) | Wasm instances per request inside one process | Strong isolation, smallest idle memory. Recent benchmarks put Wasmtime at ~1.5–2.5× slower than native on CPU work (1.46× with AOT). Only wasm-compatible crates; a host interface to write for every Floor service; request-scoped, so long-lived state needs redesigning | Keep for small workers, not for whole backends |
| **V8 isolates** (workerd, Supabase edge-runtime on `deno_core`) | JS in isolates inside one Rust or C++ process | Supabase runs each function in its own isolate under a Rust supervisor with memory and CPU limits; isolates are reported at ~1–2 MB (not verified) | The model for our TS handlers |
| **Hyperlight** (Microsoft, Rust, CNCF) | Native code in micro-VMs embedded in our own process | VMs in 1–2 ms, calls in µs, snapshot and restore; native Rust guests, Linux apps through Unikraft (Nov 2026). Needs a hypervisor (`/dev/kvm`) | Not on our server: AWS offers nested virtualization only on some EC2 types (C7i, M7i, C8i, …), and nothing says Lightsail does. Revisit if we move to such an instance or bare metal |
| **Firecracker** | MicroVMs per tenant (Lambda, Fly) | Needs KVM, same as above | Same |
| **gVisor** (systrap) | A user-space kernel that intercepts system calls; no KVM needed | Works in a VM, but system-call-heavy work pays a real overhead | An optional stricter mode later, not the default |
| **Linux process sandboxing** | A process per tenant with cgroups v2, seccomp, namespaces and Landlock | Native speed and every crate; systemd already provides all of it on the server, and `floor-app@` uses it | **The default** |
| **Embedded scripting** (Rhai, Rune, Boa) | Interpreters written in Rust | Easy to sandbox but slow: Boa scores ~215 on the V8 benchmark against ~1,227 for QuickJS | No |
| **One native binary for all products** | A modular monolith | Fastest and smallest, but one product's crash stops all of them and any deploy restarts all | No |
| **Hot patching** (`subsecond`) | Swaps changed functions in a running Rust process | Experimental; no structural changes | Maybe for `floor dev`, never production |

**Why processes, and not wasm, after weighing it:** our products are always on (devices talk all
day), so wasm's scale-to-zero saves little in production, while native gives full speed, every
crate (including sqlx's compiled query checks), long-lived state, ordinary debugging, and less
Floor code (no host interface per service). The memory cost of a process per product is the one
thing to measure (§6). If the server ever gets KVM, the same backends could move into Hyperlight
micro-VMs without product changes, because the framework talks to floord through one protocol.

---

## 4. The engine (in floord)

### 4.1 What runs where

```
                 Internet (dashboards, apps, devices)
                                │
┌───────────────────────────────┴───────────────────────────────────┐
│ floord                                                            │
│  gateway ── checks the token and the route's permission           │
│  broker · devices · queues · cron · ticks · realtime hub · notify │
│  engine ── starts, feeds, swaps and stops backends                │
└──────┬────────────────────────┬────────────────────────┬──────────┘
       │ HTTP + Floor link      │                        │
       │ (Unix sockets)         │                        │
┌──────┴─────────┐     ┌────────┴────────┐      ┌────────┴────────┐
│ sac            │     │ sl              │      │ sac-staging     │
│ native binary  │     │ native binary   │      │ stopped when    │
│ floor-app@ unit│     │ floor-app@ unit │      │ idle            │
└──────┬─────────┘     └────────┬────────┘      └─────────────────┘
       └────────── Postgres (each as its project's own role) ───────
```

- **One process per backend per environment.** Tokio handles concurrency inside it. One server
  doesn't need more than one instance.
- **The sandbox is systemd's**, which is on the box anyway and which `floor-app@` already uses:
  its own user, `ProtectSystem=strict`, `PrivateTmp`, `NoNewPrivileges`, a system-call filter,
  `MemoryMax` and `CPUQuota` from `floor.toml`, a task limit, and outbound network limited to
  Postgres, floord's sockets and the hosts the product lists. floord drives units over systemd's
  D-Bus API; nothing new runs on the server.
- **Logs** are the journal's, which the console's log explorer already reads.

### 4.2 The protocol between floord and a backend

*As built in F1 ([engine.md](engine.md)): HTTP goes to the backend the way it goes to any app
(the deploys work's `floor-app@` units on a local port), and the link is one socket that every
backend connects to with its own sealed token. Both choices avoid a second path beside the
apps one.*

- **HTTP** for requests: the gateway proxies to the backend like any app. It adds the verified
  caller (`sub`, org, roles) as headers that only floord can set.
- **The Floor link** for everything else: postcard frames, multiplexed by id. floord sends
  **triggers** (an MQTT message, a device event, a tick; jobs later), and the backend acks each
  one when its handler returns, so MQTT QoS 1 stays at least once end to end. The backend makes
  **calls** (realtime publish, device commands, MQTT publish, KV, queues, secrets; notify, AI
  and blob URLs later), and floord answers in process, scoped to the caller's project.

The database is the exception: the backend connects to Postgres directly as its project's role
(`sac_app`), with a small pool the framework sets. That keeps queries as fast as any native app
and lets sqlx check them at compile time.

### 4.3 Lifecycle

| Step | What the engine does |
|---|---|
| Deploy | Applies new migrations (a failure stops the deploy; the old version keeps serving), starts the new version on new sockets, waits for its health check, switches the gateway and the trigger subscriptions to it, then sends the old one `SIGTERM`: it finishes in-flight requests and acks, and stops |
| Triggers during a swap | Held in a bounded buffer and delivered to the new version |
| Crash | systemd restarts it; floord redelivers unacked triggers; the console shows the crash and its last log lines |
| Idle environments | Staging and dev environments stop after `idle_stop` (default 15 min) and start on their next request or trigger. A Rust backend starts in milliseconds plus its first database connection |
| Rollback | Same as deploy, to an earlier release |

Ticks (`#[every]`), cron and jobs are scheduled by floord, not by timers inside the process. So
they keep working across restarts and swaps, run exactly one at a time per environment, and need
no leader lease.

---

## 5. The framework (what developers write)

### 5.1 A project

```
sac/
├── floor.toml
├── Cargo.toml              one crate: the backend
├── api/                    HTTP routes, one file per path
│   ├── venues/
│   │   ├── index.rs        GET, POST   /api/venues
│   │   └── [id].rs         GET, PATCH, DELETE   /api/venues/:id
│   ├── visits/[id]/remarks.rs
│   ├── gates/[id]/open.rs  POST /api/gates/:id/open
│   └── reports/monthly.ts  optional: a TypeScript handler (5.8)
├── on/                     triggers from Floor
│   ├── mqtt/events.rs      sac/+/events
│   └── device/online.rs
├── jobs/
│   ├── ocr-sweep.rs        every 30 s
│   └── media-retention.rs  0 */12 * * *
├── channels.rs             realtime channels and their message types
├── permissions.rs          roles × resources × actions, for API and UI
├── src/                    models and domain logic: ingest, decide, plate matching
├── db/migrations/          sqlx-style .sql files
└── web/                    React + Vite dashboard
    └── src/floor.gen.ts    generated: typed client, channels, permissions
```

- `[id]` is a path parameter and `[...rest]` a catch-all, as in Next.js. Files under `src/` are
  not routes.
- A `build.rs` (crate `floor-build`) walks `api/`, `on/` and `jobs/` and generates the module tree
  and a static router. Plain `cargo build`, `cargo test` and rust-analyzer work with nothing else
  installed.

### 5.2 A route

```rust
// api/visits/[id]/remarks.rs  →  POST /api/visits/:id/remarks
use floor::prelude::*;

#[derive(Deserialize, Type)]
pub struct Input {
    pub text: String,
}

#[post(can = "visits:remark")]          // the gateway checks this before the request arrives
pub async fn post(cx: Cx, id: Uuid, Json(input): Json<Input>) -> Result<Remark> {
    let remark = sqlx::query_as!(Remark,
        "insert into remarks (visit_id, author, text)
         select $1, $2, $3 from visits where id = $1 and organization_id = $4
         returning *",
        id, cx.user().id, input.text, cx.org())
        .fetch_optional(cx.db()).await?
        .or_not_found()?;               // 404 if the visit isn't this org's
    cx.realtime().publish(channels::Visits, &VisitChange::Remarked { id }).await?;
    Ok(remark)
}
```

- **Handlers are `async`, on Tokio**, as in any Rust web server. The framework keeps the async
  surface small: extractors in, one value out, `?` for errors. Developers rarely write more than
  `.await` on a call.
- **Inputs are extractors:** path params by name and type, `Json`, `Query`, `Form`, `Body` and
  headers. A body that doesn't parse gets a 400 naming the field, before the handler runs.
- **Outputs:** any `Serialize + Type` value (JSON, 200), `Created<T>` (201), `Redirect`,
  `Stream` (files), or a raw `Response`. Errors map to status codes.
- **Every route must say who may call it:** `public`, `signed_in`, `role = "…"` or
  `can = "resource:action"`. A route without one fails the build (street-lights checks this at
  boot; here it's checked at compile time). The route table goes into the manifest, so the
  gateway rejects unauthorized requests before they reach the backend at all.
- Under the hood it's hyper and a static router. Axum's extractor style is the model, but the
  framework doesn't expose Axum, so it can change underneath.

### 5.3 Triggers and background work

```rust
// on/mqtt/events.rs
#[mqtt("+/events", qos = 1)]            // within the project's prefix: sac/+/events
pub async fn events(cx: Cx, msg: Mqtt<EdgeEvents>) -> Result<()> {
    let decisions = ingest::batch(&cx, msg.device(), &msg.body).await?;   // tx + advisory lock
    for d in decisions.opens() {
        cx.devices().command(d.device, "open_gate", &d.args).await?;     // Floor tracks the ack
    }
    Ok(())
}

#[every("30s")]   pub async fn ocr_sweep(cx: Cx) -> Result<()> { … }
#[device(online)] pub async fn online(cx: Cx, dev: Device) -> Result<()> { … }

// For in-memory engines: one per environment, started after the old version stops
#[background]
pub async fn priority_arbiter(cx: Cx, stop: Stop) -> Result<()> { … }   // STS' 1 Hz loop
```

| Trigger | Delivered by | Replaces in products |
|---|---|---|
| `#[get]`, `#[post]`, … | the gateway | Hono and Nest routers |
| `#[mqtt("…")]` | floord's broker, over the Floor link | each API's own MQTT client and bridge, EMQX REST calls |
| `#[device(online \| offline \| claimed)]`, `#[floor("message.received")]` | floord's events | webhooks to our own backends |
| `#[job(queue = "…")]`, `#[cron("0 2 * * *")]` | queues and cron (Asia/Karachi) | the street-lights scheduler container, ad-hoc retries |
| `#[every("2s")]` | floord's ticks: one run at a time, skipped if the last is still running | `setInterval` loops, leader leases |
| `#[background]` | the process itself, started by the framework | long-lived engines (STS' arbiter), in-memory caches |

Ingest rules (Timescale writes) stay as Floor config, so the ingest processes in street-lights
and STS go away with no framework code.

### 5.4 Floor's services, typed

`Cx` is the single handle:

| `cx.` | Does | Through |
|---|---|---|
| `db()` | a sqlx pool as the project's role; `query!` checked at compile time; transactions, advisory locks, pgvector, `time_bucket` | Postgres directly |
| `user()`, `org()`, `can()` | the caller, already verified by the gateway | request headers set by floord |
| `realtime()` | publish on typed channels | Floor link |
| `devices()`, `mqtt()` | desired config, commands with acks, presence, revoke; raw publish within the prefix | Floor link |
| `kv()`, `blob()` | KV with TTLs (nonces, leases); presigned upload and download URLs | Floor link |
| `queue()` | enqueue, delay | Floor link |
| `notify()`, `ai()` | email, WhatsApp, push, templates; chat and OCR | Floor link |
| `config()`, `secret()` | the environment's variables and secrets | Floor link at start |
| `http()` | outbound HTTP to the hosts listed in `floor.toml` | a shared client |
| `tracing` | log lines, spans per request and trigger | the journal |

**Migrations** are plain SQL in `db/migrations/` and ship inside the release file. floord applies
them before starting the new version. A migration must also work with the version before it (add
first, remove a release later), because the old version serves until the swap. The products'
Drizzle and Prisma migrations are already SQL and can be kept as the starting history or squashed
into one baseline for the rewrite.

**Types from the database:** sqlx's `query!` and `query_as!` check every query against the
schema at compile time. `floor db prepare` writes sqlx's offline data from the dev database, so
CI builds without a database connection, and a wrong column fails the build.

### 5.5 Realtime and permissions, declared once

```rust
// channels.rs
channel!(Lanes = "lanes", LaneCard);          // app:lanes, messages are LaneCard
channel!(Visits = "visits", VisitChange);

// permissions.rs
permissions! {
    roles: [admin, guard, user, group_admin],
    visits:  { read: [admin, guard, group_admin], remark: [admin, guard] },
    persons: { read: [admin, guard], write: [admin] },
}
```

Both generate Rust (for `#[post(can = …)]` and `cx.can()`) and TypeScript (typed `subscribe` and
the UI's `can()`), so SAC's `permissions.ts` no longer has to be copied by hand. Dashboards listen
through floord's hub. Preview frames and other binary streams go from the device's topic to the
hub without passing through product code. A backend that really needs its own WebSocket (STS'
commands) can have one: the gateway proxies the upgrade like any request.

### 5.6 The dashboard's typed client

`floor build` and `floor dev` write `web/src/floor.gen.ts`:

```ts
import { api, channels, can } from './floor.gen'

const remark = await api.visits.remarks.post(visitId, { text })   // → Remark
const page = await api.visits.get({ query: { lane, cursor } })    // → Page<Visit>
floor.realtime.subscribe(channels.lanes, (card) => …)             // card: LaneCard
if (can(user, 'visits:remark')) …
```

- How: the built binary describes itself (`<binary> --describe` prints the route table, triggers,
  channels and every input and output type through `#[derive(Type)]`, using specta). `floor build`
  turns that into TypeScript types, a fetch client, OpenAPI and optional zod schemas. The same
  output becomes the release manifest. If a field is renamed, `tsc` fails in `web/`.
- It uses `@inlights/floor`'s `FloorSignIn` for the token, and it's plain functions, so TanStack
  Query or a fetch module can wrap it.
- **Logic both sides need** (plate matching, access rules) lives in Rust under `src/`. The UI keeps
  a TS copy checked against the same test-vector files (SAC already has them), or asks the API.

### 5.7 floor.toml and the release file

```toml
project = "sac"

[backend]
name = "api"
mount = "access-control.inlights.ai/api"   # one hostname for the SPA and the API, no CORS
memory_mb = 256                            # the process's limit
cpu = 1.0
outbound = ["graph.facebook.com"]          # hosts it may call; none by default
idle_stop = "15m"                          # environments only; production never stops

[[sites]]
name = "dashboard"
build = "bun install --frozen-lockfile && bun run build"
dir = "web/dist"
hostname = "access-control.inlights.ai"
spa = true
```

```
sac-1.5.0+3f2c1ab.floor
├── floor.json              manifest: targets, routes (method, path, auth), triggers, channels
├── apps/api.tar.gz         the binary (x86_64 Linux) and the TS bundle, if there is one
├── apps/api.migrations.tar
└── sites/dashboard.tar.gz
```

A framework backend is an `app` part with a richer manifest, so it builds on the format the
deploys work is defining in `crates/bundle` rather than adding a new kind. The manifest fields
(routes, triggers, channels, migrations) need agreeing with that work.

### 5.8 TypeScript handlers

**Taken out on 2026-11-16: backends are Rust only for now** (F7 below; the code is in git at
`9491978`). What follows is the design as it was built.

A file like `api/reports/monthly.ts` can sit next to the `.rs` files:

```ts
import { db, blob } from 'floor:app'          // the same Floor API, typed from the same manifest
import type { Report } from '../../web/src/floor.gen'

export const GET = route({ can: 'reports:read' }, async (cx, { query }) => { … })
```

When a project has `.ts` handlers, the framework compiles in a V8 isolate (through `deno_core`,
as Supabase's edge-runtime does) and `floor build` bundles the TS into the binary. The TS
handlers run **inside the same process** as the Rust ones:

- **One process, both languages.** TS handlers share the database pool, the Floor link and the
  route table. `floor:app` calls are Rust functions exposed to JS, so `db.query` runs on sqlx.
- **JIT speed:** V8 compiles hot code, so TS handlers run at Node or Bun speed, not interpreter
  speed.
- **Types:** TS handlers get the same generated types as the dashboard, and their own inputs and
  outputs go into the same client.
- **npm:** pure-JS packages and Web APIs (`fetch`, `URL`, `crypto.subtle`, streams). Nothing that
  needs `node:` built-ins, Bun APIs or native addons, unless we later add Deno's Node layer.
- **Cost:** V8 adds tens of MB to the binary and some memory to the process (to measure), so it's
  only compiled in when a project has TS files.
- **Use it for** glue code, quick features, or a pure-JS library we don't want to port. Keep hot
  paths (MQTT handlers, gate decisions) in Rust.

A lighter engine (QuickJS through `rquickjs`, as AWS's experimental LLRT does) is the fallback if
V8's size or memory turns out too high.

### 5.9 Local dev

```bash
floor new sac                 # the layout above, from a template
floor dev                     # everything below, one command
floor new route visits/[id]/remarks --post
floor test                    # cargo test against a local Postgres and a fake Floor link
```

`floor dev`:

1. connects to a dev floord: the local one (`deploy/compose.yml` and `cargo run -p floord`) or
   the project's `dev` environment on floor.inlights.ai, over an authenticated tunnel. Either way
   the backend on your laptop gets that environment's requests, MQTT messages and ticks, and its
   database;
2. watches the crate, rebuilds incrementally and restarts the process (a Rust backend restarts
   in well under a second; `subsecond` hot-patching can come later); applies new migrations;
   regenerates `floor.gen.ts` so Vite's HMR picks up type changes;
3. runs Vite for `web/` with `/api` proxied to the backend;
4. prints each request and trigger with its status, time and SQL count.

It runs on Windows too: in dev the link uses TCP on localhost instead of Unix sockets. Release
builds target x86_64 Linux in CI (or `cargo zigbuild` from a laptop).

`floor test` (Loco's idea) runs handlers natively against a real Postgres with migrations applied
and a fake Floor link that records publishes, commands and messages, so a test can assert "this
event opened gate 3 and published a lane card".

---

## 6. Footprint on the 4 GB server

**Measured in F0 (2026-11-16, on a laptop; see [framework-f0.md](framework-f0.md)):** a native
backend used 3.1 MB idle and 8.4 MB under load (PSS), against 55.7 and 125.1 MB for Bun. Gate
events went from 14.4 to 9.7 ms at p50. A native backend started in 12 ms, and a swap under load
lost nothing. The estimates below are kept for reference.

Estimates, to be replaced by F0's measurements. No reliable published figure exists for an idle
Rust web server with a database pool, so ours must be measured.

| | Bun/Node per product (today) | Native engine (estimate) | Wasm in floord (for reference) |
|---|---|---|---|
| Processes | 1–3 (API, ingest, scheduler) | 1 per backend per environment | 0 |
| Idle memory | 200–300 MB (street-lights' docs); SAC capped at 512 MB | ~5–20 MB; + V8 if TS handlers | ~5–20 MB of compiled code |
| Under load | the JS heap grows and stays | grows with requests in flight, returned to the OS | a few MB per request, freed |
| CPU | JIT, fast once warm; GC pauses | native, no GC | ~1.5–2.5× slower than native on compute |
| DB connections | a pool per process (SAC: 10) | a small pool per backend (e.g. 4) | one shared pool per project |
| MQTT, realtime, ingest | each product's own | floord's | floord's |
| A staging environment | another set of processes | stopped when idle, starts in ms | megabytes |

At about five products, each with staging, the estimate is ~50–200 MB of backend processes,
against ~1–1.5 GB for today's JS runtimes, leaving the box to Postgres. If the measured cost per
process is higher than expected, two levers remain: link the framework runtime as one shared
library so its code is in memory once for every backend (Floor builds every product with the same
pinned toolchain), and use jemalloc to return freed memory.

**F0's gates**, measured on the Lightsail server against SAC's Bun API:

- idle memory (PSS) per backend ≤ 25 MB, and ≤ 60 MB with TS handlers compiled in;
- p50 and p99 for a list route and for the MQTT → `open_gate` path well below Bun's;
- a deploy swap drops no requests and no MQTT messages;
- an idle environment answers its first request in < 300 ms (start + first DB connection);
- a rebuild and restart in `floor dev` < 10 s for a SAC-sized crate.

The spike also builds the same path as a wasm worker, so the choice between the two is made on
numbers.

---

## 7. Risks

| Risk | Mitigation |
|---|---|
| Rust is slower to write than TS for the team | extractors, `?` errors, generated clients, `floor new` generators, typed SQL; typed end to end removes a class of bugs we fix today; TS handlers for glue |
| A process per backend costs more than measured | the shared-library and allocator levers in §6; wasm stays available for small backends |
| A product bug takes its process down | systemd restarts it in milliseconds; unacked triggers are redelivered; other products and Floor are untouched |
| Sandbox gaps (a process can do more than a wasm instance) | systemd hardening, a system-call filter, outbound hosts allow-listed, its own database role; products are ours; gVisor or Hyperlight later if we ever run untrusted code |
| Release builds from Windows laptops | CI builds releases; `floor dev` runs natively on Windows |
| `deno_core` and V8 updates | only compiled in for TS projects; pinned versions; QuickJS as the fallback |
| The `.floor` format is changing elsewhere | the backend is an `app` part; the manifest fields are a proposal to that work |

---

## 8. Phases

Each phase ends with something running. Floor's own phase numbers continue after this plan is
accepted; the F-numbers are for this plan.

| Phase | Scope | Done when |
|---|---|---|
| **F0 Spike** (~1 week) | One SAC list route and the MQTT events → `open_gate` path as a hand-written native backend behind floord over a Unix socket; the same as a wasm worker; the same on Bun; measured on the server | the §6 gates have numbers, and we decide |
| **F1 Engine** | **Built (2026-11-16, [engine.md](engine.md)):** `floor-link` (postcard frames, the backend's client) and `floor-engine` in floord (sealed link tokens, MQTT and device-event triggers, single-flight ticks, at-least-once delivery with redelivery, swaps that drain the old version, calls for realtime, MQTT, device commands, KV, queues and secrets, an operator API). **Waiting for the deploys rework:** handing each `floor-app@` deployment its token, migrations before start, idle stop and start, jobs as triggers | a hand-written backend gets MQTT messages and ticks, and swaps with nothing lost (engine tests and the probe against a running floord) |
| **F2 The crate** | **Built (2026-11-16, [framework.md](framework.md)):** `floor` (`Cx`, extractors, errors as status codes, `Mqtt`/`Job`/`DeviceEvent` triggers, ticks, background tasks, `permissions!`, `channel!`, auth checked through floord, `floor::run` with reconnect and drain, `--describe`), `floor-build` (the file router, mistakes fail the build), `floor-macros`, `floor::testing` (a real Postgres, a fake Floor); jobs as triggers and `VerifyUser` in the engine; the gate sample (`examples/backends/gate`) | the gate passes its tests and runs on a real floord: auth through floord, MQTT through the broker, a job, a tick, a swap with nothing lost |
| **F3 Release and deploy** | **Built (2026-11-16, [deploys.md](deploys.md), [framework.md](framework.md#deploying-it)):** `[backend]` in floor.toml and the `.floor` release (with the deploys rework); migrations as a step of their own before the new version starts (`<backend> --migrate` in a `floor-migrate@` oneshot, logged per migration, a failure stops the deploy); SQL and Rust migrations in one order on sqlx's table; rollbacks onto a newer schema; `cpu`, `idle` (stop when idle, wake on the next request or trigger) and `outbound` per app; `[deploys] unsandboxed_apps` for laptops and CI | on a scratch floord the gate sample deployed, served through the gateway, took an MQTT trigger, swapped, rolled back past a migration, refused a broken migration with the old version serving, and slept and woke on a request and a trigger |
| **F4 Typed client** | **Built (2026-11-16, [framework.md](framework.md#the-dashboards-client)):** `#[derive(floor::Type)]` following serde, each route's inputs and output recorded at registration, and the backend writing `floor.gen.ts` (types, `api.<path>.<method>`, `ApiError`, typed channels and `listen`, `can`), zod schemas and OpenAPI 3.1 (`--ts`, `--zod`, `--openapi`) | renaming `Visit.plate` in Rust made `tsc` fail in the gate's dashboard at each use |
| **F5 Dev loop** | **Built (2026-11-16, [framework.md](framework.md#floor-dev)):** `floor new` (a backend, and `route`, `job`, `mqtt` handlers), `floor dev` (polls the files, builds, rewrites the TS client, restarts with migrations, waits for `/_floor/health`, streams each request and trigger, `--web` for the dashboard), a dev link token per machine, the link over a WebSocket at `/v1/link` for a floord elsewhere, `<name>_dev` databases | an edit to a route answered in 3.2-3.4 s (build about 2.6 s) on the gate; Windows: the CLI and the framework build there, and their tests that need no database pass (2026-11-16) |
| **F6 SAC on the framework** | a rewrite of SAC's backend, cut over one area at a time behind its hostname: the MQTT ingest and gate decision first, then directory, visits, devices, groups, edge API; Better Auth replaced by Floor OIDC; then the Bun process goes. **First slice built (2026-11-16, sac-floor branch `rust-backend`, `backend/`, `docs/rust-backend.md`):** the gate path. Edge events over MQTT or `POST /api/edge/events` become visits and decisions; it includes ingest, the same-road resolver, decisions, quota, charge, alerts and plate variants. `open_gate` goes out on `<hw>/cmd`, and lane cards on the `lanes` channel. It shares SAC's database, and Drizzle keeps the schema. The shared plate and access vectors pass, as do `access.test.ts`'s scenarios with Bun's answers. The framework gained `#[post(device)]` (Floor device tokens, `cx.device()`). **Second slice built (2026-11-16):** the device link: status, heartbeats, update reports, the retained config and update, open commands, and every HTTPS fallback. Bun's content-hash versions are kept, so a cutover restarts no pipeline, and what was sent is kept in Floor KV | SAC runs with no Bun process; memory and latency compared with F0 |
| **F7 TS handlers** | **Taken out (2026-11-16): backends are Rust only for now; the code is in git at `9491978`.** It was built (2026-11-16, [framework.md](framework.md#typescript-handlers)):** `api/**/*.ts` in a V8 isolate (`deno_core` 0.413) on its own thread inside the backend, `floor:app` (`route`, `cx.db`, `publish`, `kv`, `can`, `HttpError`, `status`) with its calls run on the backend's runtime and pool, types stripped by `deno_ast` in the build step, routes and auth read from `route({…})`, `floor-app.d.ts` for editors, `floor new route --ts`; behind the `js`/`ts` features | in the notes sample a TS route and a Rust route share a table and a channel; the isolate costs ~19 MB idle (29.7 against 11.0 MB) and V8 ~49 MB of binary (56 against 6.7 MB) |
| **F8 The rest of Floor, from Rust** | **Built (2026-11-16, [framework.md](framework.md#floor-through-cx), [engine.md](engine.md#calls)):** `cx.notify` (email, WhatsApp, push), `upload_url` / `download_url` / `delete_blob`, `device_info`, `set_device_config`, `chat` and `ocr` as Floor link calls into floord's modules; `#[cron]` (the live version's schedules become the project's cron entries `floor.<name>`, each run a job on `floor.cron.<name>`); `floor new job --cron`, `floor test`; the fake Floor answers them all; the framework crates at 0.2.0; the CLI and framework build on Windows | on a scratch floord the gate's nightly prune became a cron entry, ran as a job on the deployed backend (5.1 ms) and went with a version that dropped it; each new call reached its module |
| **Later** | street-lights (when 8c resumes) and STS (its arbiter as `#[background]`) rewritten on the framework; Hyperlight micro-VMs if the server gets KVM | |

**The first product is SAC.** It's moving to Floor now and uses almost every Floor service
(devices, MQTT, realtime, files, OCR, WhatsApp, AI, OIDC). Its hot path, an event leading to a
gate decision, shows what triggers delivered by floord are worth. Its dashboard already relies
on a typed client, so it shows whether the generated one is good enough. Most of its Floor gaps
disappear: a backend fed by floord never signs in to the broker, and path-mounted targets are
part of F3.

Rewriting doesn't mean switching over in one go: cutting over one area at a time behind the same
hostname keeps SAC working at every step and lets each area be checked against the old one.

---

## 9. Decisions for review

1. **Native processes run by floord** as the default, with systemd as the sandbox. Wasm stays
   for small workers. Hyperlight later, if the server gets KVM.
2. **floord schedules triggers, cron and ticks**; processes only handle them. `#[background]`
   for the rare in-memory engine.
3. **One crate and one binary per backend**, with file routes generated by `build.rs`.
4. **Auth declared on every route** and checked by the gateway before the request arrives.
5. **sqlx with compile-time-checked SQL**, connecting as the project's own role. No ORM.
6. **TypeScript handlers in a V8 isolate inside the same process**, compiled in only when used.
   Decided 2026-11-16: not for now; backends are Rust only.
7. **SAC first**, rewritten and cut over one area at a time.
8. **The names** of the framework and the engine.

---

## Sources

- Motia: [GitHub](https://github.com/MotiaDev/motia), [multi-language guide](https://www.mintlify.com/MotiaDev/motia/guides/multi-language), [README for 1.0 RC](https://cdn.jsdelivr.net/npm/motia@1.0.4-rc.1/README.md)
- iii: [README](https://cdn.jsdelivr.net/gh/iii-hq/iii@main/README.md), [docs index](https://docs.iii.dev/docs/llms.txt)
- Spin 3: [Announcing Spin v3.0](https://spinframework.dev/blog/announcing-spin-3), [The New Stack](https://thenewstack.io/webassembly-gets-polyglot-development-boost-in-spin-3-0/)
- Encore: [Encore for TypeScript](https://encore.dev/blog/encore-for-typescript), [Rust runtime](https://encore.dev/blog/rust-runtime)
- Shuttle: [shutdown notice](https://docs.shuttle.dev/docs/shuttle-shutdown.md); Nitric: [v1 release](https://nitric-website-4ylokpljx-nitrictech.vercel.app/blog/v1-release); Loco: [docs](https://loco.rs/llms-full.txt)
- Leptos: [docs.rs](https://docs.rs/crate/leptos/latest); Dioxus: [0.7 RC notes](https://newreleases.io/project/github/DioxusLabs/dioxus/release/v0.7.0-rc.1)
- Wasm speed: [Performance of WebAssembly runtimes in 2026](https://00f.net/2026/06/23/webassembly-runtimes-2026/); WASI 0.3: [wasi.dev](https://wasi.dev/releases/wasi-p3)
- Hyperlight: [GitHub](https://github.com/hyperlight-dev/hyperlight), [0.0009-second micro-VMs](https://opensource.microsoft.com/blog/2025/02/11/hyperlight-creating-a-0-0009-second-micro-vm-execution-time/), [Nanvix](https://opensource.microsoft.com/blog/2026/01/28/hyperlight-nanvix-posix-support-for-hyperlight-micro-vms/), [Linux apps with Unikraft](https://www.cncf.io/blog/2026/11/09/run-linux-applications-in-hypervisor-isolated-micro-vms-with-hyperlight/)
- Nested virtualization: [EC2 docs](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html), [The Register](https://www.theregister.com/software/2026/02/17/aws-adds-nested-virtualization-option-for-handful-for-ec2/4656942)
- gVisor: [platforms](https://gvisor.dev/docs/architecture_guide/platforms), [Firecracker vs gVisor](https://fly.io/learn/firecracker-vs-gvisor/)
- V8 isolates: [Supabase edge-runtime](https://supabase.com/blog/edge-runtime-self-hosted-deno-functions), [deno_core](https://docs.rs/deno_core)
- JS engines: [Boa 0.21](https://boajs.dev/blog/2025/10/22/boa-release-21), [LLRT](https://github.com/awslabs/llrt), [ComponentizeJS](https://github.com/bytecodealliance/componentizejs)
- Scripting: [Rhai benchmarks](https://rhai.rs/book/about/benchmarks.html); hot patching: [subsecond](https://docs.rs/subsecond/)
- Floor: [workers.md](workers.md), [architecture.md](architecture.md), [deploys.md](deploys.md), [data.md](data.md), [realtime.md](realtime.md), [server.md](server.md)
