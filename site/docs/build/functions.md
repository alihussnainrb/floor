---
title: "Functions"
description: "Write routes and event handlers in TypeScript or Rust that Floor starts when a request or an event comes, and stops when they're quiet."
---

Functions are routes and event handlers that Floor starts on demand, in a sandbox of the project's own, and stops when they're quiet. A request, an MQTT message, a device going offline, a job or a schedule starts them. Write them in TypeScript, or in Rust with the framework the rest of these docs describe.

**Not released yet.** Functions need version 0.7 of the `floor` CLI and crate, and TypeScript also needs the `@usefloor/functions` package, which isn't on npm. Until they're out, use a checkout of Floor, as in [step 1](#1-make-a-project).

## Functions or a backend

A project runs one or the other. Both have the same routes, handlers, database and services.

| | Functions | [A backend](/docs/start/first-backend) |
|---|---|---|
| Languages | TypeScript, Rust | Rust |
| Runs | when there's something to do; stops after 60 seconds of quiet (`idle` changes that) | all the time |
| Keeps in memory | nothing it can't lose | what it likes, until the next deploy |
| Schedules | whole minutes and up | also ticks of seconds, such as `#[every("30s")]` |
| WebSockets and background tasks of its own | no: use [realtime channels](/docs/build/realtime-and-permissions) and jobs | yes |

Keep counters, locks and caches in key-value storage or the database, because Floor may stop an instance at any time.

## 1. Make a project

You need the CLI signed in and a local Postgres, as in [Install](/docs/start/install). TypeScript needs [Bun](https://bun.sh) 1.3 or newer, and Rust needs Cargo.

Until version 0.7 is released, build the CLI and the package from a checkout:

```bash
git clone https://github.com/alihussnainrb/floor.git
cargo install --path floor/crates/floor --features cli
(cd floor/sdk-functions && bun install && bun run build)
```

Then make the project:

```bash
floor new shop --ts --floor-path floor           # TypeScript
floor new shop --functions --floor-path floor    # or Rust
cd shop
bun install                                      # TypeScript only; commit bun.lock
```

`--floor-path` uses the framework from your checkout. It won't be needed once the packages are released.

A TypeScript project looks like this:

```text
shop/
├── floor.toml               project = "shop", and [functions]
├── package.json
├── api/health.ts            GET /api/health
├── permissions.ts           which roles may do what
├── channels.ts              realtime channels
├── db/migrations/           0001_init.sql …
└── test/app.test.ts
```

A Rust one has the files [`floor new`](/docs/build/dev-loop#1-make-a-backend) always makes, with `[functions]` in `floor.toml` in place of `[backend]`.

## 2. Add routes and handlers

The same commands work in both languages:

```bash
floor new route "orders/[id]" --can orders:read     # api/orders/[id].ts: GET /api/orders/{id}
floor new mqtt events --filter "+/events"           # on/mqtt/events.ts
floor new job receipts --queue receipts             # jobs/receipts.ts
floor new job prune --cron "15 3 * * *"             # jobs/prune.ts
```

A route is a [Hono](https://hono.dev) handler that says who may call it. It gets Hono's context and `cx`, Floor's services and the caller:

```ts
// api/orders/[id].ts
import { notFound, route } from '@usefloor/functions'

export const GET = route({ can: 'orders:read' }, async (c, cx) => {
  const [order] = await cx.db`select * from orders where id = ${c.req.param('id')} and org = ${cx.org()}`
  if (!order) throw notFound()
  return c.json(order)
})
```

An event handler is its file's default export:

```ts
// on/mqtt/events.ts
import { mqtt } from '@usefloor/functions'

export default mqtt('+/events', async (m, cx) => {
  const e = m.json<{ lane: string; plate: string }>()
  await cx.db`insert into visits (event_id, plate) values (${cx.event!.id}, ${e.plate}) on conflict do nothing`
  await cx.devices.command(m.device, 'open_gate', { lane: e.lane })
})
```

Everything a handler can use is in the [TypeScript functions reference](/docs/reference/functions-typescript). In Rust, handlers, attributes and `Cx` are the same as in a backend: see [Routes](/docs/build/routes) and [Triggers](/docs/build/triggers).

## 3. Run it while you write

```bash
floor dev
```

```text
floor dev: shop for shop
  http      http://127.0.0.1:3000
  database  127.0.0.1:5432/shop_dev

Floor sends the project's events here.
✓ ready in 0.2 s (build 0.0 s)
```

It builds and starts the functions again on every save, and applies new migrations to a local database.

- **Events are the project's real ones:** its devices' messages, jobs and schedules reach your machine. While the functions start again, events wait.
- **Deployed functions keep their events.** If the project has functions live, `floor dev` gets requests only. `floor dev --events` takes the events for as long as it runs, then gives them back.
- **Calls to Floor are real too.** Commands, messages, jobs and key-value changes happen in the project. Give a project with customers another one to develop in: `floor dev --project shop-dev`.
- **It doesn't apply** the sandbox, its limits, or the project's variables. For TypeScript, put variables in a `.env` file next to `package.json`.

Run the tests with `bun run test` in TypeScript, or `floor test` in Rust.

## 4. Deploy

```bash
floor deploy
```

`[functions]` in `floor.toml` says how they run. Every key is optional:

```toml
project = "shop"

[functions]
memory_mb = 128
idle = "2m"
```

Routes answer under `/api` on the project's own address unless [`mount`](/docs/reference/floor-toml#functions) says otherwise. The deploy:

1. builds the functions, and ships what's built with `db/migrations`;
2. applies the SQL migrations the project's database hasn't had;
3. starts an instance, to see that it starts;
4. moves the address and the events to the new version, while the old one finishes what it has.

If a step fails, the version before keeps serving. `floor deployments rollback` serves one of the last 3 versions again.

Deploying from GitHub works as for [a backend](/docs/ship/deploy#4-deploy-from-github-on-every-push).

## 5. See how they do

Ask your AI tool, once it's [connected over MCP](/docs/build/mcp): "How do the functions of `shop` do, and why did the last events fail?" Its `get_functions` tool reads the live version, each handler's counts, the latest failures, the instances running and what the functions printed.

It also has what they used on each of the last 7 days: calls, starts, processor time (`cpu_ms`) and memory (`memory_mb_s`: 256 MB in use for a minute is 15,360). Processor time counts only while the code works, not while it waits for the database or an answer. Starting an instance and its sandbox count too.

The same is at `GET /v1/projects/shop/functions` in Floor's API. What functions print isn't in `floor logs` or the console's Logs page yet.

## How events are delivered

- **At least once.** The same event can come twice, so make a handler safe to run again: `cx.event!.id` in TypeScript stays the same across tries.
- **In order per device.** One device's events reach a handler one at a time, in order. Different devices run side by side.
- **Tried again when a handler fails.** Messages and device events get 3 tries over about 30 seconds. Jobs and schedules follow their queue's retries. An error of the 400 kind (`badRequest()` in TypeScript, `Error::BadRequest` in Rust) refuses the event for good. So does a call to Floor that's wrong in itself, such as a message on a per-organization channel without an organization.
- **Time:** 60 seconds for an event, 280 seconds for a job or a schedule.
- **Waiting events are in memory.** Up to 10,000 per project wait while an instance starts. A restart of Floor's server loses the messages and device events that wait. Jobs and schedules are kept in the database.

## From a Rust backend to functions

Replace `[backend]` with `[functions]` in `floor.toml` and deploy. The code stays as it is, except for what needs a process that stays up. The build refuses these and says why:

| | Instead |
|---|---|
| `#[ws]` | a [realtime channel](/docs/build/realtime-and-permissions) |
| `#[background]` | `#[cron]` or `#[job]` |
| `#[every("30s")]` | whole minutes that divide an hour, or hours that divide a day, such as `#[every("5m")]` |
| Rust files in `db/migrations/` | SQL files, or a `#[job]` to run once |

`cx.subscribe` fails when it's called. The migrations your database has had aren't run again.

## Limits

Each instance has its memory and processor limits, and reaches the internet but no private network. See [Sandbox and limits](/docs/ship/sandbox-and-limits#functions).
