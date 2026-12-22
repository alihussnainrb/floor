// Testing a Floor app without Floor: in-memory bindings, tokens signed by a key made for the
// test, and events signed the way floord signs them.
//
//   const t = await testApp(app)
//   const res = await t.as({ roles: ['guard'] }).get('/api/visits')
//   await t.mqtt('dev-1/events', { lane: 'in-1', plate: 'LEA-1234' })
//   expect(t.floor.realtime).toHaveLength(1)

import type { Config, FloorApp } from './app.js'
import type { Bindings } from './bindings.js'
import type { Db } from './cx.js'
import { checkFilter } from './define.js'
import { FloorCallError } from './errors.js'
import { signEvent } from './signature.js'

/** Floor in memory: what functions did, for a test to look at. */
export class MemoryFloor implements Bindings {
  kv = new Map<string, { value: unknown; until?: number }>()
  locks = new Map<string, { token: string; until: number }>()
  windows = new Map<string, { start: number; count: number }>()
  realtime: { channel: string; data: unknown; org?: string }[] = []
  mqtt: { topic: string; payload: string; retain: boolean }[] = []
  commands: { device: string; name: string; args: unknown; id: string }[] = []
  jobs: { queue: string; payload: unknown; delaySecs?: number; dedupKey?: string; id: string }[] = []
  messages: Record<string, unknown>[] = []
  devices = new Map<string, Record<string, unknown>>()
  secrets = new Map<string, string>()
  /** Floor's token keys now (a JWKS document), when a test rotates them. */
  jwks?: { keys: JsonWebKey[] }
  private n = 0

  private live(key: string) {
    const e = this.kv.get(key)
    if (e?.until && e.until <= Date.now()) {
      this.kv.delete(key)
      return undefined
    }
    return e
  }

  private ttl(secs?: number) {
    return secs ? Date.now() + secs * 1000 : undefined
  }

  async call(method: string, path: string, body?: any): Promise<unknown> {
    const [p, qs] = path.split('?')
    const seg = p!.split('/').slice(1).map(decodeURIComponent)
    const query = new URLSearchParams(qs ?? '')
    const id = () => `t${++this.n}`
    // Fixed paths as they are; keyed ones (`/kv/<key>/incr`) with the key as :x.
    if (method === 'GET' && p === '/jwks') return this.jwks ?? null
    const keyed = ['kv', 'locks', 'rate-limits', 'devices', 'queues', 'secrets'].includes(seg[0]!) || (seg[0] === 'files' && method === 'DELETE')
    const route = keyed ? `${method} /${seg[0]}${seg.length > 2 ? `/:x/${seg[2]}` : seg.length > 1 ? '/:x' : ''}` : `${method} /${seg.join('/')}`
    switch (route) {
      case 'GET /kv/:x': {
        const e = this.live(seg[1]!)
        return e ? { value: e.value } : null
      }
      case 'PUT /kv/:x':
        this.kv.set(seg[1]!, { value: body.value, until: this.ttl(body.ttl_secs) })
        return null
      case 'DELETE /kv/:x':
        this.kv.delete(seg[1]!)
        return null
      case 'POST /kv/:x/incr': {
        const e = this.live(seg[1]!)
        const value = Number(e?.value ?? 0) + (body.by ?? 1)
        this.kv.set(seg[1]!, { value, until: e?.until ?? this.ttl(body.ttl_secs) })
        return { value }
      }
      case 'POST /kv/:x/cas': {
        const e = this.live(seg[1]!)
        const now = e === undefined ? null : e.value
        if (JSON.stringify(now) !== JSON.stringify(body.expected ?? null)) return { ok: false }
        this.kv.set(seg[1]!, { value: body.value, until: this.ttl(body.ttl_secs) })
        return { ok: true }
      }
      case 'POST /locks/:x': {
        const l = this.locks.get(seg[1]!)
        if (l && l.until > Date.now()) throw new FloorCallError(409, 'locked', 'held by someone else', false)
        const token = id()
        this.locks.set(seg[1]!, { token, until: Date.now() + body.ttl_secs * 1000 })
        return { token }
      }
      case 'DELETE /locks/:x':
        if (this.locks.get(seg[1]!)?.token === query.get('token')) this.locks.delete(seg[1]!)
        return null
      case 'POST /rate-limits/:x': {
        const now = Date.now()
        let w = this.windows.get(seg[1]!)
        if (!w || now - w.start >= body.window_secs * 1000) w = { start: now, count: 0 }
        w.count++
        this.windows.set(seg[1]!, w)
        const allowed = w.count <= body.limit
        return {
          allowed,
          remaining: Math.max(0, body.limit - w.count),
          retry_after_secs: allowed ? 0 : Math.ceil((w.start + body.window_secs * 1000 - now) / 1000),
        }
      }
      case 'POST /realtime/publish':
        this.realtime.push({ channel: body.channel, data: body.data, org: body.org })
        return { delivered: 0 }
      case 'POST /mqtt/publish':
        this.mqtt.push({ topic: body.topic, payload: body.text ?? atob(body.payload_b64 ?? ''), retain: !!body.retain })
        return null
      case 'GET /devices/:x':
        return this.devices.get(seg[1]!) ?? null
      case 'POST /devices/:x/commands': {
        const c = { device: seg[1]!, name: body.name, args: body.args, id: id() }
        this.commands.push(c)
        return { id: c.id, status: 'sent' }
      }
      case 'PATCH /devices/:x/config': {
        const d = this.devices.get(seg[1]!) ?? {}
        const config = { ...((d.config as Record<string, unknown>) ?? {}), ...(body.set ?? {}) }
        for (const k of body.remove ?? []) delete config[k]
        this.devices.set(seg[1]!, { ...d, config })
        return config
      }
      case 'POST /queues/:x/jobs': {
        const j = { queue: seg[1]!, payload: body.payload, delaySecs: body.delay_secs, dedupKey: body.dedup_key, id: id() }
        if (j.dedupKey && this.jobs.some((x) => x.queue === j.queue && x.dedupKey === j.dedupKey)) {
          return { id: this.jobs.find((x) => x.dedupKey === j.dedupKey)!.id }
        }
        this.jobs.push(j)
        return { id: j.id }
      }
      case 'POST /messages':
        this.messages.push(body)
        return { id: id(), status: 'queued' }
      case 'GET /secrets/:x': {
        const v = this.secrets.get(seg[1]!)
        return v === undefined ? null : { value: v }
      }
      case 'POST /files/upload-url':
        return { url: `https://files.test/${body.key}?put`, method: 'PUT' }
      case 'POST /files/download-url':
        return { url: `https://files.test/${body.key}` }
      case 'DELETE /files/:x':
        return null
    }
    throw new FloorCallError(404, 'no_such_call', `the test bindings have no ${method} ${path}`, false)
  }
}

export interface TokenClaims {
  sub?: string
  roles?: string[]
  org?: string
  orgId?: string
  orgRole?: string
  orgPermissions?: string[]
  email?: string
  /** Default true, when there's an `email`. */
  emailVerified?: boolean
  phone?: string
  /** Default true, when there's a `phone`. */
  phoneVerified?: boolean
  /** A device token for this hardware id. */
  device?: string
  /** `access` (default), `service` or `device`. */
  use?: string
  /** Seconds from now; negative for an expired token. */
  expiresIn?: number
  project?: string
}

type Body = unknown

interface As {
  request(method: string, path: string, body?: Body, headers?: Record<string, string>): Promise<Response>
  get(path: string, headers?: Record<string, string>): Promise<Response>
  post(path: string, body?: Body, headers?: Record<string, string>): Promise<Response>
  put(path: string, body?: Body, headers?: Record<string, string>): Promise<Response>
  patch(path: string, body?: Body, headers?: Record<string, string>): Promise<Response>
  delete(path: string, headers?: Record<string, string>): Promise<Response>
}

function b64url(bytes: ArrayBuffer | Uint8Array | string): string {
  const b = typeof bytes === 'string' ? new TextEncoder().encode(bytes) : new Uint8Array(bytes)
  return btoa(String.fromCharCode(...b)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/** Matches an MQTT filter against a topic inside the project. */
export function topicMatches(filter: string, topic: string): boolean {
  const f = filter.split('/')
  const t = topic.split('/')
  for (let i = 0; i < f.length; i++) {
    if (f[i] === '#') return true
    if (i >= t.length) return false
    if (f[i] !== '+' && f[i] !== t[i]) return false
  }
  return f.length === t.length
}

export interface TestApp extends As {
  floor: MemoryFloor
  project: string
  /** A token Floor would sign for this project. */
  token(c?: TokenClaims): Promise<string>
  /** Requests as this caller. */
  as(c: TokenClaims): As
  /** An MQTT message to every handler whose filter matches; `topic` is inside the project (`dev-1/events`). Resolves to their answers. */
  mqtt(topic: string, payload: string | object | Uint8Array, o?: { retain?: boolean; org?: string; eventId?: string }): Promise<Response[]>
  device(device: string, event: string, data?: Record<string, unknown>, o?: { org?: string }): Promise<Response[]>
  job(queue: string, payload: unknown, o?: { attempt?: number }): Promise<Response>
  cron(name: string): Promise<Response>
  event(type: string, data?: Record<string, unknown>): Promise<Response[]>
  /** Sends a signed event to `/_floor/events/<name>` as floord would. */
  send(name: string, type: string, body: unknown, o?: { eventId?: string; attempt?: number; secret?: string }): Promise<Response>
}

export interface TestOptions {
  project?: string
  db?: Db
  floor?: MemoryFloor
  eventSecret?: string
}

/** The app with in-memory Floor, test tokens and signed events. */
export async function testApp(app: FloorApp, o: TestOptions = {}): Promise<TestApp> {
  const project = o.project ?? 'test'
  const floor = o.floor ?? new MemoryFloor()
  const eventSecret = o.eventSecret ?? 'whsec_test'
  const pair = (await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify'])) as CryptoKeyPair
  const jwk = { ...(await crypto.subtle.exportKey('jwk', pair.publicKey)), kid: 'test', alg: 'ES256', use: 'sig' }
  const issuer = 'https://floor.test'
  const config: Config = {
    project,
    environment: 'test',
    deployment: 'test',
    eventSecret,
    jwks: JSON.stringify({ keys: [jwk] }),
    issuer,
    bindings: floor,
    db: () => {
      if (!o.db) throw new Error('this test has no database: pass testApp(app, { db })')
      return o.db
    },
  }
  app.configure(config)

  const token = async (c: TokenClaims = {}) => {
    const now = Math.floor(Date.now() / 1000)
    const use = c.use ?? (c.device ? 'device' : 'access')
    const claims: Record<string, unknown> = {
      iss: issuer,
      sub: c.sub ?? (c.device ? `device:${c.device}` : '00000000-0000-4000-8000-000000000001'),
      aud: 'test',
      iat: now,
      exp: now + (c.expiresIn ?? 3600),
      project: c.project ?? project,
      token_use: use,
      roles: c.roles ?? [],
      email: c.email,
      email_verified: c.emailVerified ?? c.email !== undefined,
      phone: c.phone,
      phone_number_verified: c.phoneVerified ?? c.phone !== undefined,
      org: c.org,
      org_id: c.orgId,
      org_role: c.orgRole,
      org_permissions: c.orgPermissions,
      hardware_id: c.device,
    }
    const head = b64url(JSON.stringify({ alg: 'ES256', kid: 'test', typ: 'JWT' }))
    const body = b64url(JSON.stringify(claims))
    const sig = await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, pair.privateKey, new TextEncoder().encode(`${head}.${body}`))
    return `${head}.${body}.${b64url(sig)}`
  }

  const requester = (who?: TokenClaims): As => {
    const request = async (method: string, path: string, body?: Body, headers: Record<string, string> = {}) => {
      const h: Record<string, string> = { ...headers }
      if (who) h.authorization = `Bearer ${await token(who)}`
      let payload: BodyInit | undefined
      if (body !== undefined) {
        if (typeof body === 'string' || body instanceof Uint8Array || body instanceof FormData) payload = body as BodyInit
        else {
          payload = JSON.stringify(body)
          h['content-type'] ??= 'application/json'
        }
      }
      if (typeof payload === 'string') h['content-length'] ??= String(new TextEncoder().encode(payload).length)
      return app.fetch(new Request(`http://${project}.test${path}`, { method, headers: h, body: payload }))
    }
    return {
      request,
      get: (p, h) => request('GET', p, undefined, h),
      post: (p, b, h) => request('POST', p, b, h),
      put: (p, b, h) => request('PUT', p, b, h),
      patch: (p, b, h) => request('PATCH', p, b, h),
      delete: (p, h) => request('DELETE', p, undefined, h),
    }
  }

  let seq = 0
  const send: TestApp['send'] = async (name, type, body, so = {}) => {
    const raw = JSON.stringify(body)
    const t = Math.floor(Date.now() / 1000)
    const id = so.eventId ?? `evt_${++seq}`
    const attempt = String(so.attempt ?? 1)
    return app.fetch(
      new Request(`http://${project}.test/_floor/events/${name}`, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'floor-event-id': id,
          'floor-event-type': type,
          'floor-attempt': attempt,
          'floor-signature': await signEvent(so.secret ?? eventSecret, t, { id, name, type, attempt, body: raw }),
        },
        body: raw,
      }),
    )
  }

  const entries = () => app.eventEntries()

  return {
    ...requester(),
    floor,
    project,
    token,
    as: (c) => requester(c),
    send,
    async mqtt(topic, payload, mo = {}) {
      checkFilter(topic)
      const bytes =
        typeof payload === 'string'
          ? new TextEncoder().encode(payload)
          : payload instanceof Uint8Array
            ? payload
            : new TextEncoder().encode(JSON.stringify(payload))
      const msg = {
        topic: `${project}/${topic}`,
        device: topic.split('/')[0],
        org: mo.org ?? (floor.devices.get(topic.split('/')[0]!)?.org as string | undefined),
        payload_b64: Buffer.from(bytes).toString('base64'),
        retain: !!mo.retain,
        at: new Date().toISOString(),
      }
      const out: Response[] = []
      for (const e of entries()) {
        if (e.def.kind !== 'mqtt' || !topicMatches(e.def.filter, topic)) continue
        out.push(
          e.def.batch
            ? await send(e.name, 'mqtt.batch', { filter: e.def.filter, messages: [msg] }, { eventId: mo.eventId })
            : await send(e.name, 'mqtt.message', msg, { eventId: mo.eventId }),
        )
      }
      if (out.length === 0) throw new Error(`no mqtt handler listens on ${topic}`)
      return out
    },
    async device(dev, ev, data = {}, d = {}) {
      const out: Response[] = []
      for (const e of entries()) {
        if (e.def.kind !== 'device' || (e.def.events.length && !e.def.events.includes(ev))) continue
        out.push(await send(e.name, `device.${ev}`, { event: ev, device: dev, org: d.org, at: new Date().toISOString(), data }))
      }
      if (out.length === 0) throw new Error(`no device handler listens for ${ev}`)
      return out
    },
    async job(queue, payload, jo = {}) {
      const e = entries().find((x) => x.def.kind === 'job' && x.def.queue === queue)
      if (!e) throw new Error(`no job handler for the queue ${queue}`)
      const attempt = jo.attempt ?? 1
      return send(e.name, 'job', { queue, id: `job_${++seq}`, payload, attempt }, { attempt })
    },
    async cron(name) {
      const e = entries().find((x) => x.def.kind === 'cron' && x.name === name)
      if (!e) throw new Error(`no cron handler named ${name}`)
      return send(e.name, 'cron', { name, scheduled_at: new Date().toISOString() })
    },
    async event(type, data = {}) {
      const out: Response[] = []
      for (const e of entries()) {
        if (e.def.kind !== 'event') continue
        const hit = e.def.patterns.some((p) => p === '*' || p === type || (p.endsWith('.*') && type.startsWith(p.slice(0, -1))))
        if (hit) out.push(await send(e.name, 'event', { id: `evt_${++seq}`, type, created_at: new Date().toISOString(), data }))
      }
      if (out.length === 0) throw new Error(`no event handler listens for ${type}`)
      return out
    },
  }
}
