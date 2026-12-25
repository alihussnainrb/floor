# @usefloor/functions

Floor's framework for functions: Hono routes and event handlers that Floor starts on demand,
in a sandbox per project, and stops when they're quiet. MQTT messages, device events, jobs and
cron runs arrive as signed requests; Floor's services (KV, realtime, devices, queues, files,
messages) are a typed `cx` away. The contract underneath is [docs/functions.md](../docs/functions.md).

`floor new <name> --ts` makes a project with it (version 0.7 of the `floor` CLI or newer). In a
project you have: `bun add @usefloor/functions hono@4`. The guide is at
[usefloor.dev/docs/build/functions](https://usefloor.dev/docs/build/functions), and there's a
[gate example](../examples/functions/gate).

## A project

```
gate/
├── api/health.ts            GET  /api/health
├── api/visits/index.ts      GET, POST /api/visits
├── api/visits/[id].ts       GET  /api/visits/{id}
├── on/mqtt/events.ts        mqtt("+/events")
├── on/presence.ts           device(["online", "offline"])
├── jobs/receipts.ts         job({ queue: "receipts" })
├── jobs/prune.ts            cron("15 3 * * *")
├── permissions.ts
└── channels.ts
```

```ts
// api/visits/[id].ts
import { notFound, route } from '@usefloor/functions'

export const GET = route({ can: 'visits:read' }, async (c, cx) => {
  const [visit] = await cx.db`select * from visits where id = ${c.req.param('id')} and org = ${cx.org()}`
  if (!visit) throw notFound()
  return c.json(visit)
})
```

```ts
// on/mqtt/events.ts
import { mqtt } from '@usefloor/functions'
import { lanes } from '../../channels'

export default mqtt('+/events', async (m, cx) => {
  const ev = m.json<{ lane: string; plate: string }>()
  if (!(await cx.kv.cas(`seen:${cx.event!.id}`, null, true, { ttlSecs: 3600 }))) return // delivered twice
  await cx.realtime.publish(lanes, ev, { org: m.org })
  await cx.devices.command(m.device, 'open_gate', { lane: ev.lane })
})
```

- **Every route says who may call it:** `{ public: true }`, `{ signedIn: true }`, `{ role }`,
  `{ roles }`, `{ can: 'visits:read' }` (from `permissions.ts`, or the caller's organization
  role) or `{ device: true }`. The build fails otherwise. Limits per route:
  `route({ role: 'admin', body: '20mb', timeout: '2m' }, …)` (default 1 MiB and 60 s).
- **Organization roles** are marked: `'gates:open': ['admin', 'org:guard']`. A deploy to production
  gives them what the file says, and shows who gets and loses what.
- **A role can have a permission on some records only**, such as its own:

  ```ts
  // permissions.ts: `own` is the caller's user id; another limit is a function giving their keys
  export default permissions(
    { 'vehicles:edit': ['admin', { user: 'own', 'group-admin': ['own', 'group'] }] },
    { group: (cx) => groupsOf(cx) },
  )

  // api/vehicles/[id].ts
  export const PATCH = route({ can: 'vehicles:edit' }, async (c, cx, limit) => {
    const v = await load(cx, c.req.param('id'))
    limit.check({ own: v.owner_id, group: v.group_id }) // 403 when it isn't theirs
    …
  })
  ```

  `limit.allows(keys)` answers instead of throwing, and `limit.all()` and `limit.keys('own')` are
  for a query. The build fails when such a route's handler doesn't take `limit` as its third
  argument. On a `signedIn` route ask `await cx.limit('vehicles:edit')`; `cx.can()` is false for
  someone who has it only on some records.
- **Event handlers:** `mqtt(filter)`, `mqtt(filter, { batch: { max, windowMs } })`,
  `device(events)`, `job({ queue, concurrency })`, `cron(schedule, { timezone })`,
  `event(patterns)`. Throw an `HttpError` with a 4xx to reject an event for good; any other
  throw makes Floor retry.
- **`cx`:** `db`, `kv` (get, set, delete, incr, cas, lock, rateLimit), `realtime.publish`,
  `mqtt.publish`, `devices` (get, command, config), `queue(name).add`, `files`,
  `messages.send`, `secret`, and the caller: `user()`, `org()`, `device()`, `can()`,
  `require()`, `limit()`; `event` (id, type, attempt) in a handler; `signal`, aborted when nobody waits for
  the answer any more.
- **An existing Hono app:** `export const app = floor(hono, { events: { receipts: job(…) } })`,
  then `serve(app)`. Don't make it the default export: Bun would also serve it on port 3000.

## Build and run

```bash
floor new shop --ts             # a new project; then `floor new route|job|mqtt` in it
floor dev                       # runs it here with the project's real events, again on every save
bunx floor-functions build      # → dist/server.js and .floor/manifest.json
bunx floor-functions start      # serves on FLOOR_LISTEN (default 127.0.0.1:7800)
```

## Deploy

```toml
# floor.toml
project = "gate"

[functions]            # routes answer under /api on the project's own address
memory_mb = 128
```

`floor deploy` installs, builds and ships it, with the SQL files in `db/migrations`, which Floor
runs on the project's database first. [Deploying](../docs/functions.md#deploying) has the rest.

## Test

```ts
import { testApp } from '@usefloor/functions/testing'
import app from '../.floor/entry'

const t = await testApp(app, { project: 'gate' })
expect((await t.as({ roles: ['guard'], org: 'acme' }).get('/api/visits')).status).toBe(200)
await t.mqtt('gw-1/events', { lane: 'in-1', plate: 'LEA-1234' })
expect(t.floor.commands).toHaveLength(1)
```

`t.floor` is Floor in memory: KV, published realtime and MQTT messages, commands, jobs and
messages, for a test to look at.
