import { beforeAll, describe, expect, test } from 'bun:test'
import { join } from 'node:path'
import { build } from '../src/build'
import type { FloorApp } from '../src/app'
import { callerOf } from '../src/access'
import { createApp, FloorCallError, mqtt } from '../src/index'
import { testApp, type TestApp } from '../src/testing'

const root = join(import.meta.dir, 'fixtures', 'gate')
const runtime = join(import.meta.dir, '..', 'src', 'index.ts')
let app: FloorApp
let t: TestApp

beforeAll(async () => {
  await build(root, { runtime, minify: false })
  app = ((await import(join(root, '.floor', 'entry.ts'))) as { app: FloorApp }).app
  t = await testApp(app, { project: 'gate' })
})

describe('routes and who may call them', () => {
  test('a public route answers anyone, and a bad token on it is ignored', async () => {
    expect(await (await t.get('/api/health')).json()).toEqual({ ok: true, project: 'gate', signedIn: false })
    const res = await t.get('/api/health', { authorization: 'Bearer nope' })
    expect(res.status).toBe(200)
    expect(await (await t.as({ roles: [] }).get('/api/health')).json()).toMatchObject({ signedIn: true })
  })

  test('no token is 401; an expired one or another project 401/403', async () => {
    expect((await t.get('/api/visits/1')).status).toBe(401)
    expect((await t.as({ expiresIn: -120 }).get('/api/visits/1')).status).toBe(401)
    const other = await t.as({ project: 'someone-else' }).get('/api/visits/1')
    expect(other.status).toBe(403)
    expect(((await other.json()) as { error: { code: string } }).error.code).toBe('forbidden')
  })

  test("an email or phone nobody showed to be theirs says so, and so does a token that doesn't tell", () => {
    const c = { sub: 'u', exp: 0, email: 'a@example.com', phone: '+923001234567' }
    expect(callerOf(c)).toMatchObject({ email: 'a@example.com', emailVerified: false, phoneVerified: false })
    const shown = callerOf({ ...c, email_verified: true, phone_number_verified: false })
    expect([shown.emailVerified, shown.phoneVerified]).toEqual([true, false])
    // Floor writes null for what someone doesn't have.
    expect(callerOf({ sub: 'u', exp: 0, email: null, phone: null })).toMatchObject({ email: undefined, phone: undefined })
  })

  test('path parameters, and thrown HttpErrors become their status', async () => {
    expect(await (await t.as({}).get('/api/visits/42')).json()).toEqual({ id: '42' })
    const res = await t.as({}).get('/api/visits/404')
    expect(res.status).toBe(404)
    expect(await res.json()).toEqual({ error: { code: 'not_found', message: 'no such visit' } })
  })

  test('can: the permission map, or the org role, lets in; others get 403', async () => {
    expect((await t.as({ roles: ['viewer'], org: 'acme' }).get('/api/visits')).status).toBe(403)
    expect((await t.as({ roles: ['guard'], org: 'acme' }).get('/api/visits')).status).toBe(200)
    const viaOrg = await t.as({ sub: 'org-user', roles: [], org: 'acme', orgPermissions: ['visits:read'] }).get('/api/visits')
    expect(viaOrg.status).toBe(200)
    expect(await viaOrg.json()).toEqual({ org: 'acme', visits: [] })
  })

  test('cx.org() is what the token says: a header a caller sends changes nothing', async () => {
    const none = t.as({ sub: 'no-org', roles: ['guard'] })
    expect((await none.get('/api/visits')).status).toBe(403)
    expect((await none.get('/api/visits', { 'x-floor-org': 'victim' })).status).toBe(403)
    const res = await t.as({ sub: 'in-acme', roles: ['guard'], org: 'acme' }).get('/api/visits', { 'x-floor-org': 'victim' })
    expect(await res.json()).toEqual({ org: 'acme', visits: [] })
  })

  test('a rate limit in a handler is a 429 with Retry-After', async () => {
    const as = t.as({ sub: 'busy', roles: ['admin'], org: 'acme' })
    for (let i = 0; i < 3; i++) expect((await as.get('/api/visits')).status).toBe(200)
    const res = await as.get('/api/visits')
    expect(res.status).toBe(429)
    expect(Number(res.headers.get('retry-after'))).toBeGreaterThan(0)
  })

  test('role routes, body limit (413) and timeout (504)', async () => {
    expect((await t.as({ roles: ['guard'] }).post('/api/visits', { plate: 'LEA-1' })).status).toBe(403)
    const ok = await t.as({ roles: ['admin'] }).post('/api/visits', { plate: 'LEA-1' })
    expect(ok.status).toBe(201)
    expect(await ok.json()).toEqual({ id: 1, plate: 'LEA-1' })
    expect((await t.as({ roles: ['admin'] }).post('/api/visits', { plate: 'x'.repeat(2000) })).status).toBe(413)
    expect((await t.as({ roles: ['admin'] }).post('/api/visits', { plate: 'LEA-2', slow: true })).status).toBe(504)
  })

  test('device routes take device tokens only, and devices are refused elsewhere', async () => {
    t.floor.devices.set('gw-1', { hardware_id: 'gw-1', org: 'acme' })
    const res = await t.as({ device: 'gw-1' }).post('/api/devices/a/b', {})
    expect(res.status).toBe(200)
    expect(await res.json()).toEqual({ device: 'gw-1', org: 'acme' })
    expect(t.floor.mqtt.at(-1)).toEqual({ topic: 'gw-1/ack', payload: '{"rest":"/api/devices/a/b"}', retain: false })
    expect((await t.as({ roles: ['admin'] }).post('/api/devices/a', {})).status).toBe(401)
    expect((await t.as({ device: 'gw-1' }).get('/api/visits/1')).status).toBe(401)
  })

  test('unknown routes are a JSON 404', async () => {
    const res = await t.get('/api/nope')
    expect(res.status).toBe(404)
    expect(((await res.json()) as { error: { code: string } }).error.code).toBe('not_found')
  })
})

describe('events', () => {
  test('an MQTT message runs its handler once, even when delivered twice', async () => {
    t.floor.devices.set('gw-2', { hardware_id: 'gw-2', org: 'acme' })
    const [res] = await t.mqtt('gw-2/events', { lane: 'in-1', plate: 'LEA-1234' }, { eventId: 'e-1' })
    expect(res!.status).toBe(204)
    expect(t.floor.realtime.at(-1)).toEqual({ channel: 'lanes', data: { lane: 'in-1', plate: 'LEA-1234' }, org: 'acme' })
    expect(t.floor.commands.at(-1)).toMatchObject({ device: 'gw-2', name: 'open_gate', args: { lane: 'in-1' } })
    const before = t.floor.commands.length
    await t.mqtt('gw-2/events', { lane: 'in-1', plate: 'LEA-1234' }, { eventId: 'e-1' })
    expect(t.floor.commands.length).toBe(before)
  })

  test('a 4xx from a handler is final; a crash is a 500 so Floor retries', async () => {
    const [bad] = await t.mqtt('gw-2/events', { bad: true })
    expect(bad!.status).toBe(422)
    const flaky = await t.send('mqtt.events', 'mqtt.message', {
      topic: 'gate/gw-2/events',
      text: JSON.stringify({ lane: 'in-2', plate: 'X', flaky: true }),
    })
    expect(flaky.status).toBe(500)
    const retry = await t.send(
      'mqtt.events',
      'mqtt.message',
      { topic: 'gate/gw-2/events', text: JSON.stringify({ lane: 'in-2', plate: 'X', flaky: true }) },
      { attempt: 2 },
    )
    expect(retry.status).toBe(204)
  })

  test('a call that Floor finds wrong is final; one that failed is tried again', async () => {
    const refusals: Record<string, FloorCallError> = {
      wrong: new FloorCallError(400, 'invalid', 'channel "lanes" is per organization: say which with `org`', false),
      gone: new FloorCallError(404, 'not_found', 'no organization "acme" in this project', false),
      down: new FloorCallError(503, 'unavailable', 'realtime isn\'t available', true),
    }
    const refused = mqtt('+/refused', async (m) => {
      throw refusals[m.text()]!
    })
    const app = createApp({ events: [{ name: 'refused', def: refused }] })
    const t = await testApp(app, { project: 'gate' })
    const answers = async (why: string) => {
      const [res] = await t.mqtt('gw-2/refused', why)
      return [res!.status, ((await res!.json()) as { error: { code: string } }).error.code]
    }
    expect(await answers('wrong')).toEqual([400, 'invalid'])
    expect(await answers('gone')).toEqual([502, 'not_found'])
    expect(await answers('down')).toEqual([502, 'unavailable'])
  })

  test('batches arrive as one call', async () => {
    const res = await t.send('mqtt.telemetry', 'mqtt.batch', {
      filter: '+/telemetry/#',
      messages: [1, 2, 3].map((i) => ({ topic: `gate/gw-${i}/telemetry/temp`, text: String(20 + i) })),
    })
    expect(res.status).toBe(204)
    expect(t.floor.kv.get('telemetry:messages')?.value).toBe(3)
  })

  test('device events, jobs and cron', async () => {
    await t.device('gw-3', 'offline')
    expect(t.floor.kv.get('presence:gw-3')?.value).toBe('offline')
    await expect(t.device('gw-3', 'health')).rejects.toThrow('no device handler')
    expect((await t.job('receipts', { to: 'a@example.com' })).status).toBe(204)
    expect(t.floor.messages.at(-1)).toEqual({ channel: 'email', to: 'a@example.com', template: 'receipt' })
    expect((await t.job('receipts', { to: 'b@example.com', fail: true })).status).toBe(500)
    expect((await t.cron('prune')).status).toBe(204)
    expect(t.floor.kv.get('pruned')?.value).toBe('prune')
  })

  test('unsigned, wrongly signed or unknown events are refused', async () => {
    const raw = await app.fetch(
      new Request('http://gate.test/_floor/events/presence', { method: 'POST', body: '{}', headers: { 'content-type': 'application/json' } }),
    )
    expect(raw.status).toBe(401)
    expect((await t.send('presence', 'device.online', {}, { secret: 'whsec_wrong' })).status).toBe(401)
    expect((await t.send('nothing', 'job', {})).status).toBe(404)
  })
})

describe('the manifest', () => {
  test('lists routes with access and limits, events, declared channels and permissions', async () => {
    const m = JSON.parse(await Bun.file(join(root, '.floor', 'manifest.json')).text())
    expect(m.protocol).toBe(1)
    expect(m.runtime).toBe('bun')
    expect(m.routes).toContainEqual({ method: 'GET', path: '/api/health', access: { public: true }, body_bytes: 1048576, timeout_ms: 60000 })
    expect(m.routes).toContainEqual({ method: 'POST', path: '/api/visits', access: { role: 'admin' }, body_bytes: 1024, timeout_ms: 1000 })
    expect(m.routes).toContainEqual(expect.objectContaining({ method: 'GET', path: '/api/visits/{id}' }))
    expect(m.routes).toContainEqual(expect.objectContaining({ path: '/api/devices/{*rest}', access: { device: true } }))
    expect(m.events).toEqual([
      { name: 'mqtt.events', mqtt: '+/events' },
      { name: 'mqtt.telemetry', mqtt: '+/telemetry/#', batch: { max: 500, window_ms: 200 } },
      { name: 'presence', device: ['online', 'offline'] },
      { name: 'prune', cron: '15 3 * * *', timezone: 'Asia/Karachi' },
      { name: 'receipts', queue: 'receipts', concurrency: 2 },
    ])
    expect(m.channels).toEqual([{ name: 'lanes', roles: ['admin', 'guard'], org: true }])
    expect(m.permissions['visits:read']).toEqual({ roles: ['admin', 'guard'] })
  })
})
