import { afterAll, describe, expect, test } from 'bun:test'
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Hono } from 'hono'
import { build, eventName, routePath, scan } from '../src/build'
import { floor, job, signEvent } from '../src/index'
import { testApp } from '../src/testing'

const runtime = join(import.meta.dir, '..', 'src', 'index.ts')
const dirs: string[] = []
afterAll(() => dirs.forEach((d) => rmSync(d, { recursive: true, force: true })))

function project(files: Record<string, string>): string {
  const d = mkdtempSync(join(tmpdir(), 'floor-fn-'))
  dirs.push(d)
  for (const [f, src] of Object.entries(files)) {
    mkdirSync(join(d, f, '..'), { recursive: true })
    writeFileSync(join(d, f), src.replaceAll('@usefloor/functions', runtime))
  }
  return d
}

describe('paths from file names', () => {
  test('index, params and the rest', () => {
    expect(routePath('api/health.ts')).toBe('/api/health')
    expect(routePath('api/visits/index.ts')).toBe('/api/visits')
    expect(routePath('api/visits/[id].ts')).toBe('/api/visits/{id}')
    expect(routePath('api/gates/[lane]/open.ts')).toBe('/api/gates/{lane}/open')
    expect(routePath('api/files/[...key].ts')).toBe('/api/files/{*key}')
    expect(() => routePath('api/[...a]/b.ts')).toThrow('must be last')
    expect(() => routePath('api/Bad Name.ts')).toThrow('not a path segment')
    expect(eventName('mqtt/events.ts')).toBe('mqtt.events')
  })

  test('helpers under _ and tests are skipped; on/ and jobs/ names must not clash', () => {
    const d = project({
      'api/_lib/x.ts': 'export const x = 1',
      'api/a.test.ts': '',
      'api/a.ts': '',
      'on/prune.ts': '',
      'jobs/other.ts': '',
    })
    expect(scan(d).routes.map((r) => r.file)).toEqual(['api/a.ts'])
    const clash = project({ 'on/prune.ts': '', 'jobs/prune.ts': '' })
    expect(() => scan(clash)).toThrow('both be the event "prune"')
  })
})

describe('the build refuses mistakes, naming the file', () => {
  const cases: [string, Record<string, string>, string][] = [
    [
      'a route that does not say who may call it',
      { 'api/x.ts': `export const GET = () => new Response('hi')` },
      `api/x.ts: GET doesn't say who may call it`,
    ],
    [
      'an access rule that is not one',
      { 'api/x.ts': `import { route } from '@usefloor/functions'\nexport const GET = route({ rol: 'admin' } as any, (c) => c.text('x'))` },
      'say who may call it',
    ],
    [
      'an event handler under api/',
      { 'api/x.ts': `import { cron } from '@usefloor/functions'\nexport const GET = cron('@daily', () => {})` },
      `GET doesn't say who may call it`,
    ],
    [
      'a route under on/',
      { 'on/x.ts': `import { route } from '@usefloor/functions'\nexport default route({ public: true }, (c) => c.text('x'))` },
      'on/x.ts: a route belongs under api/',
    ],
    [
      'an MQTT filter outside the project',
      { 'on/x.ts': `import { mqtt } from '@usefloor/functions'\nexport default mqtt('$SYS/#', () => {})` },
      "must stay inside the project's topics",
    ],
    [
      'two files on one path',
      {
        'api/v/index.ts': `import { route } from '@usefloor/functions'\nexport const GET = route({ public: true }, (c) => c.text('a'))`,
        'api/v.ts': `import { route } from '@usefloor/functions'\nexport const GET = route({ public: true }, (c) => c.text('b'))`,
      },
      'two handlers serve GET /api/v',
    ],
  ]
  for (const [what, files, msg] of cases) {
    test(what, async () => {
      await expect(build(project(files), { runtime })).rejects.toThrow(msg)
    })
  }
})

describe('the built bundle as Floor runs it', () => {
  test('serves on a Unix socket, checks event signatures and reaches Floor over the bindings socket', async () => {
    const d = project({
      'api/health.ts': `import { route } from '@usefloor/functions'\nexport const GET = route({ public: true }, (c) => c.json({ ok: true }))`,
      'on/mqtt/events.ts': `import { mqtt } from '@usefloor/functions'
export default mqtt('+/events', async (m, cx) => {
  const n = await cx.kv.incr('events')
  await cx.realtime.publish('lanes', { device: m.device, n }, { org: m.org })
})`,
    })
    await build(d, { runtime })

    // A stand-in for floord's side of the bindings socket.
    const calls: { method: string; path: string; body: unknown }[] = []
    const bindingsSock = join(d, 'bindings.sock')
    const bindings = Bun.serve({
      unix: bindingsSock,
      async fetch(req) {
        const url = new URL(req.url)
        const body = req.method === 'GET' || req.method === 'DELETE' ? undefined : await req.json()
        calls.push({ method: req.method, path: url.pathname, body })
        if (url.pathname === '/v1/kv/events/incr') return Response.json({ value: 7 })
        if (url.pathname === '/v1/realtime/publish') return Response.json({ delivered: 2 })
        return Response.json({ error: { code: 'nope', message: 'unknown' } }, { status: 404 })
      },
    })

    const fnSock = join(d, 'fn.sock')
    const proc = Bun.spawn(['bun', join(d, 'dist', 'server.js')], {
      env: {
        ...process.env,
        FLOOR_LISTEN: `unix:${fnSock}`,
        FLOOR_BINDINGS: `unix:${bindingsSock}`,
        FLOOR_PROJECT: 'gate',
        FLOOR_EVENT_SECRET: 'whsec_live',
        FLOOR_DEPLOYMENT: 'dep_1',
      },
      stdout: 'pipe',
      stderr: 'pipe',
    })
    try {
      let health: Response | undefined
      for (let i = 0; i < 100 && !health; i++) {
        health = await fetch('http://fn/_floor/health', { unix: fnSock } as RequestInit).catch(() => undefined)
        if (!health) await Bun.sleep(20)
      }
      expect(await health!.json()).toEqual({ ok: true, deployment: 'dep_1' })

      const body = JSON.stringify({ topic: 'gate/gw-9/events', device: 'gw-9', org: 'acme', text: '{}' })
      const sig = await signEvent('whsec_live', Math.floor(Date.now() / 1000), body)
      const res = await fetch('http://fn/_floor/events/mqtt.events', {
        unix: fnSock,
        method: 'POST',
        headers: { 'floor-signature': sig, 'floor-event-id': 'e1', 'floor-event-type': 'mqtt.message', 'content-type': 'application/json' },
        body,
      } as RequestInit)
      expect(res.status).toBe(204)
      expect(calls).toEqual([
        { method: 'POST', path: '/v1/kv/events/incr', body: { by: 1 } },
        { method: 'POST', path: '/v1/realtime/publish', body: { channel: 'lanes', data: { device: 'gw-9', n: 7 }, org: 'acme' } },
      ])

      const forged = await fetch('http://fn/_floor/events/mqtt.events', {
        unix: fnSock,
        method: 'POST',
        headers: { 'floor-signature': await signEvent('whsec_guess', Math.floor(Date.now() / 1000), body) },
        body,
      } as RequestInit)
      expect(forged.status).toBe(401)
      expect(calls).toHaveLength(2)

      // SIGTERM: it stops and exits cleanly.
      proc.kill('SIGTERM')
      expect(await proc.exited).toBe(0)
    } finally {
      proc.kill()
      bindings.stop(true)
    }
  }, 20_000)
})

describe('an existing Hono app', () => {
  test('keeps its routes and gains signed events', async () => {
    const hono = new Hono()
    hono.get('/hello', (c) => c.text('hi'))
    const app = floor(hono, {
      events: {
        receipts: job({ queue: 'receipts' }, async (j, cx) => {
          await cx.kv.set('last', j.payload)
        }),
      },
    })
    const t = await testApp(app)
    expect(await (await t.get('/hello')).text()).toBe('hi')
    expect((await t.job('receipts', { n: 1 })).status).toBe(204)
    expect(t.floor.kv.get('last')?.value).toEqual({ n: 1 })
    expect(app.manifest().events).toEqual([{ name: 'receipts', queue: 'receipts', concurrency: 1 }])
  })
})
