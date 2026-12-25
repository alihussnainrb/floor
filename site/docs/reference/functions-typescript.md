---
title: "TypeScript functions"
description: "The @usefloor/functions package: routes and who may call them, event handlers, cx, permissions, channels, errors and tests."
---

`@usefloor/functions` is Floor's framework for [functions](/docs/build/functions) in TypeScript. Routes are [Hono](https://hono.dev) handlers, and it runs on Bun 1.3 or newer.

A project from [`floor new --ts`](/docs/build/functions#1-make-a-project) has it already. To add it to another project, with version 4 of Hono:

```bash
bun add @usefloor/functions hono@4
```

## Files

| File | |
|---|---|
| `api/**/*.ts` | Routes. The path is the URL: `api/visits/index.ts` is `/api/visits`, `api/visits/[id].ts` is `/api/visits/{id}`, and `[...path]` takes the rest of the URL |
| `on/**/*.ts`, `jobs/**/*.ts` | Event handlers, one per file, as the default export |
| `permissions.ts` | Which roles may do what |
| `channels.ts` | Realtime channels |
| `db/migrations/*.sql` | Migrations, `0001_what.sql`, applied by `floor dev` and by deploys |

## Routes

### `route(access, handler)`

Export it as the method's name: `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.

```ts
// api/visits/index.ts
import { route } from '@usefloor/functions'

export const GET = route({ can: 'visits:read' }, async (c, cx) => {
  return c.json(await cx.db`select * from visits where org = ${cx.org()}`)
})

export const POST = route({ roles: ['admin', 'guard'], body: '20mb', timeout: '2m' }, async (c, cx) => {
  const input = await c.req.json()
  return c.json({ ok: true }, 201)
})
```

Every route says who may call it, with exactly one of these. The build fails otherwise.

| Access | Who |
|---|---|
| `{ public: true }` | Anyone |
| `{ signedIn: true }` | Anyone signed in to the project, and its service clients |
| `{ role: 'admin' }`, `{ roles: ['admin', 'guard'] }` | Callers with that role, or one of them |
| `{ can: 'visits:read' }` | Callers whose project role has it in `permissions.ts`, or whose organization role has it |
| `{ device: true }` | Devices only. No other route takes a device's token |

`body` is the largest body it takes (default 1 MiB). `timeout` is how long the handler has (default 60 seconds, at most 30 minutes); after that the caller gets a 504.

## Event handlers

```ts
// jobs/receipts.ts
import { job } from '@usefloor/functions'

export default job<{ visit: string }>({ queue: 'receipts', concurrency: 2 }, async (j, cx) => {
  await cx.db`update visits set receipt_sent = now() where id = ${j.payload.visit}`
})
```

| | Runs on | The handler gets |
|---|---|---|
| `mqtt('+/events', handler)` | MQTT messages; the filter is inside the project's topics | `topic`, `subtopic`, `device`, `org`, `payload`, `retain`, `at`, `text()`, `json()` |
| `mqtt('+/telemetry/#', { batch: { max: 500, windowMs: 200 } }, handler)` | the same, many at once | a list of messages |
| `device(['online', 'offline'], handler)` | device events: `online`, `offline`, `health`, `config`, `command`; an empty list is all of them | `event`, `device`, `org`, `at`, `data` |
| `job({ queue, concurrency }, handler)` | a queue's jobs; `concurrency` at once (default 1, at most 64) | `queue`, `id`, `payload`, `attempt` |
| `cron('15 3 * * *', handler)` | a schedule, in the project's time zone; `cron(schedule, { timezone: 'Asia/Karachi' }, handler)` for another | `name`, `scheduledAt` |
| `event(['alert.*'], handler)` | the project's events, as [webhooks](/docs/reference/cli#messaging) get them | `id`, `type`, `createdAt`, `data` |

Returning acks the event. A thrown `HttpError` with a 4xx status refuses it for good, except 429. So does a `FloorCallError` with the code `invalid`: the call would be refused again. Any other error makes Floor try again: see [how events are delivered](/docs/build/functions#how-events-are-delivered).

## `cx`

The second argument of every handler.

### Who's calling

| | |
|---|---|
| `cx.user()` | The caller (`sub`, `kind`, `roles`, `email`, `emailVerified`, `org`, …), or a 401 |
| `cx.maybeUser()` | The caller, or `undefined` |
| `cx.org()` | The caller's active organization, or a 403 |
| `cx.device()` | A device caller's hardware ID, or a 403 |
| `cx.can('visits:edit')`, `cx.require('visits:edit')` | Whether the caller may, on every record; `require` answers 403 |
| `await cx.limit('visits:edit')` | Which records the caller may use it on; see [Permissions](#permissions) |

Give nobody rights by their `email` unless `emailVerified` is true: until then it's only what they typed.

An event has no caller. `cx.event` has its `id`, `type` and `attempt`.

### Data and services

| | |
|---|---|
| ``cx.db`select … where id = ${id}` `` | The project's Postgres. Values are bound, never pasted in. Answers the rows |
| `cx.db.begin(async (tx) => …)` | A transaction: use `tx` for every query in it |
| `cx.kv.get(key)`, `.set(key, value, { ttlSecs })`, `.delete(key)` | Key-value storage, with JSON values |
| `cx.kv.incr(key, by)`, `.cas(key, expected, value)` | A counter; a change only if the value is what you expect (`null`: missing) |
| `cx.kv.lock(key, { ttlSecs })` | A lock with `release()`, or `null` when someone else holds it |
| `cx.kv.rateLimit(key, { limit, windowSecs })` | `allowed`, `remaining`, `retryAfterSecs`, and `check()`, which answers 429 |
| `cx.realtime.publish(channel, data, { org })` | A message to everyone listening on a channel, or one organization's |
| `cx.mqtt.publish(topic, payload, { retain })` | An MQTT message inside the project's topics |
| `cx.devices.get(id)`, `.command(id, name, args)`, `.config(id, { set, remove })` | A device, a command to it, its desired configuration |
| `cx.queue('receipts').add(payload, { delaySecs, dedupKey })` | A job |
| `cx.files.uploadUrl({ key, size, contentType })`, `.downloadUrl(key)`, `.delete(key)` | Signed URLs for [files](/docs/services/files) |
| `cx.messages.send(message)` | An email, SMS or push, with the body [`POST /v1/projects/{slug}/messages`](/docs/services/messages) takes |
| `cx.secret(name)` | A secret's value, or `null` |

`cx.project`, `cx.environment` and `cx.deployment` say where it runs. `cx.signal` is aborted when nobody waits for the answer any more: pass it to `fetch`.

## Permissions

```ts
// permissions.ts
import { permissions } from '@usefloor/functions'

export default permissions({
  'visits:read': ['admin', 'guard'],
  'vehicles:edit': ['admin', { user: 'own' }],
})
```

`{ user: 'own' }` gives the `user` role the permission on its own records only. The route's handler then takes a third argument, `limit`, and checks each record with it. The build fails if it doesn't take it.

`'org:guard'` is the role `guard` inside a customer's organization, for apps with [organizations](/docs/services/sign-in#organizations-roles-and-permissions): `'gates:open': ['admin', 'org:guard']`. A production deploy then gives organization roles what the file says. They can't have limits.

```ts
// api/vehicles/[id].ts
import { notFound, route } from '@usefloor/functions'

export const DELETE = route({ can: 'vehicles:edit' }, async (c, cx, limit) => {
  const id = c.req.param('id')
  const [vehicle] = await cx.db<{ owner_id: string }>`select owner_id from vehicles where id = ${id}`
  if (!vehicle) throw notFound()
  limit.check({ own: vehicle.owner_id }) // 403 when it isn't theirs
  await cx.db`delete from vehicles where id = ${id}`
  return c.body(null, 204)
})
```

`limit.allows(keys)` answers instead of throwing. `limit.all()` and `limit.keys('own')` are for a query. Besides `own`, a limit of your own is a function that gives the caller's keys: `permissions({ 'vehicles:edit': [{ 'group-admin': 'group' }] }, { group: (cx) => groupsOf(cx) })`.

## Channels

```ts
// channels.ts
import { channel } from '@usefloor/functions'

export const lanes = channel<{ lane: string; plate: string }>('lanes', { roles: ['admin', 'guard'], org: true })
```

`roles` or `permission` says who may listen; with neither, anyone signed in may. With `org: true`, each message goes to one organization, so `cx.realtime.publish(lanes, data, { org })` needs `org`.

## Errors

Throw one, and the caller gets `{ "error": { "code", "message" } }` with its status: `badRequest()`, `unauthorized()`, `forbidden()`, `notFound()`, `conflict()`, `tooManyRequests(seconds)`, or `new HttpError(status, code, message)`. A call to Floor that fails throws `FloorCallError`, which has `status`, `code` and `retryable`.

## An existing Hono app

```ts
import { floor, serve, job } from '@usefloor/functions'
import { hono } from './app'

export const app = floor(hono, { events: { receipts: job({ queue: 'receipts' }, async (j, cx) => {}) } })
serve(app)
```

Don't make it the default export: Bun would also serve it on port 3000.

## Tests

`testApp` runs the app with Floor in memory, signed-in callers and signed events:

```ts
import { expect, test } from 'bun:test'
import { testApp } from '@usefloor/functions/testing'
import { app } from '../.floor/entry'

test('a plate opens the gate', async () => {
  const t = await testApp(app, { project: 'gate' })
  expect((await t.as({ roles: ['guard'], org: 'acme' }).get('/api/visits')).status).toBe(200)

  await t.mqtt('gw-1/events', { lane: 'in-1', plate: 'LEA-1234' })
  expect(t.floor.commands).toHaveLength(1)
})
```

`t.device`, `t.job`, `t.cron` and `t.event` send the other events. `t.floor` has what the code did: `realtime`, `mqtt`, `commands`, `jobs`, `messages` and `kv`. For routes that use `cx.db`, pass a database: `testApp(app, { db })`.

## Commands

| | |
|---|---|
| `bun run build` | `floor-functions build`: writes `dist/server.js` and `.floor/manifest.json`, which `floor deploy` ships |
| `bun run typecheck`, `bun run test` | Build, then check the types or run the tests |
