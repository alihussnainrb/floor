import { SQL } from 'bun'
import { Hono } from 'hono'
import type { Context } from 'hono'
import type { Access, Caller, Permissions } from './access.js'
import { callerOf, check, usesFor } from './access.js'
import type { Bindings } from './bindings.js'
import { HttpBindings, NoBindings } from './bindings.js'
import type { Db, EventInfo } from './cx.js'
import { Cx } from './cx.js'
import type { Channel, CronRun, DeviceEvent, EventDef, JobRun, MqttMessage, ProjectEvent, RouteDef } from './define.js'
import { isEventDef, isRouteDef } from './define.js'
import { FloorCallError, HttpError, badRequest } from './errors.js'
import { TokenVerifier } from './jwt.js'
import { DEFAULT_BODY, DEFAULT_TIMEOUT, parseDuration, parseSize } from './limits.js'
import { SignatureError, verifyEvent } from './signature.js'

export const PROTOCOL = 1
export const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'] as const

/** Where the instance's settings come from. `fromEnv()` reads the variables Floor sets. */
export interface Config {
  project: string
  environment: string
  deployment: string
  /** The deployment's key for event signatures (`FLOOR_EVENT_SECRET`). */
  eventSecret: string
  /** The project's public keys (`FLOOR_JWKS`, a JWKS document). */
  jwks: string | { keys: JsonWebKey[] } | undefined
  /** `iss` to require on tokens (`FLOOR_ISSUER`), when set. */
  issuer?: string
  bindings: Bindings
  /** The project's database; by default Bun's SQL on `DATABASE_URL`, opened on first use. */
  db: () => Db
}

let sharedDb: Db | undefined

function bunDb(): Db {
  if (!sharedDb) {
    const url = process.env.DATABASE_URL
    if (!url) throw new Error('DATABASE_URL is not set')
    // Bun's built-in Postgres driver: tagged templates, parameters bound, a small pool.
    sharedDb = new SQL(url) as unknown as Db
  }
  return sharedDb
}

export function fromEnv(env: Record<string, string | undefined> = process.env): Config {
  return {
    project: env.FLOOR_PROJECT ?? '',
    environment: env.FLOOR_ENV ?? 'production',
    deployment: env.FLOOR_DEPLOYMENT ?? 'local',
    eventSecret: env.FLOOR_EVENT_SECRET ?? '',
    jwks: env.FLOOR_JWKS,
    issuer: env.FLOOR_ISSUER,
    bindings: env.FLOOR_BINDINGS ? new HttpBindings(env.FLOOR_BINDINGS) : new NoBindings(),
    db: bunDb,
  }
}

// --- what an app is made of ------------------------------------------------------------------

export interface RouteEntry {
  method: string
  /** Floor's path syntax: `/api/visits/{id}`, `/api/files/{*rest}`. */
  path: string
  def: RouteDef
  /** Where it came from, for errors. */
  file?: string
}

export interface EventEntry {
  /** Its name in `/_floor/events/<name>`: `mqtt.events` for `on/mqtt/events.ts`. */
  name: string
  def: EventDef
  file?: string
}

export interface AppParts {
  routes?: RouteEntry[]
  events?: EventEntry[]
  permissions?: Permissions
  channels?: Channel[]
  /** An existing Hono app to add Floor to (its own routes stay as they are). */
  hono?: Hono
  /** Instance limits for the manifest. */
  limits?: { memoryMb?: number; concurrency?: number; idle?: string }
  config?: Config
}

export interface Manifest {
  protocol: number
  runtime: 'bun'
  entry: string
  routes: { method: string; path: string; access: Access; body_bytes: number; timeout_ms: number }[]
  events: Record<string, unknown>[]
  channels: { name: string; roles: string[]; permission?: string; org: boolean }[]
  permissions: Permissions
  limits: { memory_mb?: number; concurrency?: number; idle?: string }
}

const EVENT_NAME = /^[a-z0-9][a-z0-9._-]{0,127}$/

/** `/api/visits/{id}` → Hono's `/api/visits/:id`; `{*rest}` → `*`. */
export function honoPath(path: string): string {
  return path.replace(/\{\*[^}]+\}/g, '*').replace(/\{([^}]+)\}/g, ':$1')
}

export class FloorApp {
  readonly hono: Hono
  private config: Config | undefined
  private verifier: TokenVerifier | undefined
  private verifierFor: unknown
  private routes: RouteEntry[]
  private events: Map<string, EventEntry>
  readonly permissions: Permissions
  readonly channels: Channel[]
  private deviceOrgs = new Map<string, { org?: string; at: number }>()

  constructor(private parts: AppParts) {
    this.routes = parts.routes ?? []
    this.permissions = parts.permissions ?? {}
    this.channels = parts.channels ?? []
    this.config = parts.config
    this.events = new Map()
    for (const e of parts.events ?? []) {
      const where = e.file ?? e.name
      if (!EVENT_NAME.test(e.name)) throw new Error(`${where}: event name "${e.name}" must be lowercase letters, digits, . _ -`)
      if (!isEventDef(e.def)) throw new Error(`${where}: export default mqtt(...), device(...), job(...), cron(...) or event(...)`)
      if (this.events.has(e.name)) throw new Error(`${where}: two event handlers are named ${e.name}`)
      this.events.set(e.name, e)
    }
    const seen = new Set<string>()
    for (const r of this.routes) {
      const where = r.file ?? r.path
      if (!isRouteDef(r.def)) throw new Error(`${where}: ${r.method} doesn't say who may call it; wrap it in route({ ... }, handler)`)
      if (!(METHODS as readonly string[]).includes(r.method)) throw new Error(`${where}: ${r.method} is not an HTTP method`)
      if (!r.path.startsWith('/') || r.path.startsWith('/_floor')) throw new Error(`${where}: path ${r.path} is reserved or not absolute`)
      const key = `${r.method} ${r.path.replace(/\{[^}]+\}/g, '{}')}`
      if (seen.has(key)) throw new Error(`${where}: two handlers serve ${r.method} ${r.path}`)
      seen.add(key)
      parseSize(r.def.options.body ?? DEFAULT_BODY, `${where} ${r.method}`)
      parseDuration(r.def.options.timeout ?? DEFAULT_TIMEOUT, `${where} ${r.method} timeout`)
    }
    this.hono = parts.hono ?? new Hono()
    this.mount()
  }

  /** Replaces the instance settings (tests use this). */
  configure(config: Config): this {
    this.config = config
    return this
  }

  private cfg(): Config {
    if (!this.config) this.config = fromEnv()
    return this.config
  }

  private tokens(): TokenVerifier | undefined {
    const c = this.cfg()
    if (!c.jwks) return undefined
    if (this.verifierFor !== c.jwks) {
      this.verifier = new TokenVerifier(c.jwks as string, { issuer: c.issuer, project: c.project || undefined })
      this.verifierFor = c.jwks
    }
    return this.verifier
  }

  /** The handler Bun.serve (or a test) calls. */
  fetch = (req: Request): Response | Promise<Response> => this.hono.fetch(req)

  private cx(c: Context | undefined, extra: { caller?: Caller; event?: EventInfo }): Cx {
    const cfg = this.cfg()
    return new Cx({
      bindings: cfg.bindings,
      db: cfg.db,
      permissions: this.permissions,
      project: cfg.project,
      environment: cfg.environment,
      deployment: cfg.deployment,
      requestId: c?.req.header('x-request-id'),
      ...extra,
    })
  }

  private async callerFor(c: Context, access: Access): Promise<Caller | undefined> {
    const h = c.req.header('authorization')
    if (!h) return undefined
    const m = /^Bearer\s+(.+)$/i.exec(h)
    if (!m) {
      if ('public' in access) return undefined
      throw new HttpError(401, 'unauthorized', 'Authorization must be a Bearer token')
    }
    const v = this.tokens()
    if (!v) throw new HttpError(500, 'not_configured', 'FLOOR_JWKS is not set, so tokens cannot be checked')
    let caller: Caller
    try {
      caller = callerOf(await v.verify(m[1]!, 'public' in access ? ['access', 'service', 'device'] : usesFor(access)))
    } catch (e) {
      // A bad token on a public route is ignored, as if none was sent.
      if ('public' in access) return undefined
      throw e
    }
    // The active org comes from the session for users, from Floor's registry for devices.
    const org = c.req.header('x-floor-org')
    if (caller.kind !== 'device' && org && !caller.org) caller.org = org
    if (caller.kind === 'device' && caller.device) caller.org = await this.deviceOrg(caller.device)
    return caller
  }

  private async deviceOrg(hw: string): Promise<string | undefined> {
    const hit = this.deviceOrgs.get(hw)
    if (hit && Date.now() - hit.at < 60_000) return hit.org
    const d = (await this.cfg().bindings.call('GET', `/devices/${encodeURIComponent(hw)}`)) as { org?: string | null } | null
    const org = d?.org ?? undefined
    if (this.deviceOrgs.size > 10_000) this.deviceOrgs.clear()
    this.deviceOrgs.set(hw, { org, at: Date.now() })
    return org
  }

  private mount(): void {
    const h = this.hono
    h.get('/_floor/health', (c) => c.json({ ok: true, deployment: this.cfg().deployment }))
    h.post('/_floor/events/:name', (c) => this.deliver(c))

    for (const r of this.routes) {
      const limit = parseSize(r.def.options.body ?? DEFAULT_BODY, r.path)
      const timeout = parseDuration(r.def.options.timeout ?? DEFAULT_TIMEOUT, r.path)
      h.on(r.method, honoPath(r.path), async (c) => {
        const len = Number(c.req.header('content-length') ?? 0)
        if (len > limit) throw new HttpError(413, 'too_large', `the body is over ${limit} bytes`)
        const caller = await this.callerFor(c, r.def.access)
        check(r.def.access, caller, this.permissions)
        const cx = this.cx(c, { caller })
        let timer: ReturnType<typeof setTimeout> | undefined
        const late = new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new HttpError(504, 'timeout', `the handler took over ${timeout} ms`)), timeout)
        })
        try {
          return await Promise.race([Promise.resolve(r.def.handler(c, cx)), late])
        } finally {
          clearTimeout(timer)
        }
      })
    }

    // An existing Hono app keeps its own 404 and error answers.
    if (this.parts.hono) return
    h.notFound((c) => c.json({ error: { code: 'not_found', message: `no route for ${c.req.method} ${c.req.path}` } }, 404))
    h.onError((err, c) => errorResponse(err, `${c.req.method} ${c.req.path}`))
  }

  private async deliver(c: Context): Promise<Response> {
    try {
      return await this.deliverInner(c)
    } catch (e) {
      // 4xx: Floor doesn't retry. Anything else (500, 502 from a failed call): it does.
      return errorResponse(e, `event ${c.req.param('name')}`)
    }
  }

  private async deliverInner(c: Context): Promise<Response> {
    const name = c.req.param('name') ?? ''
    const raw = await c.req.text()
    try {
      await verifyEvent(this.cfg().eventSecret, c.req.header('floor-signature'), raw)
    } catch (e) {
      if (e instanceof SignatureError) return Response.json({ error: { code: 'bad_signature', message: e.message } }, { status: 401 })
      throw e
    }
    const entry = this.events.get(name)
    if (!entry) return Response.json({ error: { code: 'no_handler', message: `no event handler named ${name}` } }, { status: 404 })
    const info: EventInfo = {
      id: c.req.header('floor-event-id') ?? '',
      type: c.req.header('floor-event-type') ?? '',
      attempt: Number(c.req.header('floor-attempt') ?? 1),
    }
    let body: any
    try {
      body = JSON.parse(raw)
    } catch {
      throw badRequest('the event body is not JSON')
    }
    const cx = this.cx(c, { event: info })
    const d = entry.def
    switch (d.kind) {
      case 'mqtt':
        if (d.batch) {
          if (!Array.isArray(body.messages)) throw badRequest('a batch has messages')
          await d.handler((body.messages as WireMqtt[]).map((m) => mqttMessage(m, cx.project)), cx)
        } else {
          await d.handler(mqttMessage(body as WireMqtt, cx.project), cx)
        }
        break
      case 'device':
        await d.handler(body as DeviceEvent, cx)
        break
      case 'job':
        await d.handler({ queue: body.queue, id: body.id, payload: body.payload, attempt: body.attempt ?? info.attempt } as JobRun, cx)
        break
      case 'cron':
        await d.handler({ name: body.name, scheduledAt: body.scheduled_at } as CronRun, cx)
        break
      case 'event':
        await d.handler({ id: body.id, type: body.type, createdAt: body.created_at, data: body.data } as ProjectEvent, cx)
        break
    }
    return new Response(null, { status: 204 })
  }

  /** What floord needs to know about this app: written to `.floor/manifest.json` by the build. */
  manifest(entry = 'dist/server.js'): Manifest {
    const l = this.parts.limits ?? {}
    return {
      protocol: PROTOCOL,
      runtime: 'bun',
      entry,
      routes: this.routes.map((r) => ({
        method: r.method,
        path: r.path,
        access: r.def.access,
        body_bytes: parseSize(r.def.options.body ?? DEFAULT_BODY, r.path),
        timeout_ms: parseDuration(r.def.options.timeout ?? DEFAULT_TIMEOUT, r.path),
      })),
      events: [...this.events.values()].map(({ name, def: d }) => {
        switch (d.kind) {
          case 'mqtt':
            return d.batch
              ? { name, mqtt: d.filter, batch: { max: d.batch.max, window_ms: d.batch.windowMs } }
              : { name, mqtt: d.filter }
          case 'device':
            return { name, device: d.events }
          case 'job':
            return { name, queue: d.queue, concurrency: d.concurrency }
          case 'cron':
            return d.timezone ? { name, cron: d.schedule, timezone: d.timezone } : { name, cron: d.schedule }
          case 'event':
            return { name, events: d.patterns }
        }
      }),
      channels: this.channels
        .filter((ch) => ch.roles?.length || ch.permission || ch.org)
        .map((ch) => ({ name: ch.name, roles: ch.roles ?? [], permission: ch.permission, org: !!ch.org })),
      permissions: this.permissions,
      limits: { memory_mb: l.memoryMb, concurrency: l.concurrency, idle: l.idle },
    }
  }

  /** The event names and what they listen to, for tests and `floor dev`. */
  eventEntries(): EventEntry[] {
    return [...this.events.values()]
  }
}

function errorResponse(err: unknown, where: string): Response {
  if (err instanceof HttpError) return err.toResponse()
  if (err instanceof FloorCallError) {
    console.error(`[floor] ${where}: call to Floor failed: ${err.code}: ${err.message}`)
    return Response.json({ error: { code: 'floor_unavailable', message: 'a call to Floor failed' } }, { status: 502 })
  }
  const e = err as { status?: number; getResponse?: () => Response }
  if (typeof e?.status === 'number' && e.status >= 400 && e.status < 500 && typeof e.getResponse === 'function') {
    return e.getResponse()
  }
  console.error(`[floor] ${where}:`, err)
  return Response.json({ error: { code: 'internal', message: 'internal error' } }, { status: 500 })
}

interface WireMqtt {
  topic: string
  device?: string
  org?: string | null
  payload_b64?: string
  text?: string
  retain?: boolean
  at?: string
}

const dec = new TextDecoder()

function mqttMessage(m: WireMqtt, project: string): MqttMessage {
  const payload =
    m.payload_b64 !== undefined
      ? Uint8Array.from(atob(m.payload_b64), (ch) => ch.charCodeAt(0))
      : new TextEncoder().encode(m.text ?? '')
  const prefix = project ? `${project}/` : ''
  const subtopic = prefix && m.topic.startsWith(prefix) ? m.topic.slice(prefix.length) : m.topic.split('/').slice(1).join('/')
  return {
    topic: m.topic,
    subtopic,
    device: m.device ?? subtopic.split('/')[0] ?? '',
    org: m.org ?? undefined,
    payload,
    retain: !!m.retain,
    at: m.at ?? new Date().toISOString(),
    text: () => dec.decode(payload),
    json: <T>() => JSON.parse(dec.decode(payload)) as T,
  }
}

/** An app from parts: what the build generates from `api/`, `on/` and `jobs/`. */
export function createApp(parts: AppParts): FloorApp {
  return new FloorApp(parts)
}

/**
 * Floor added to an existing Hono app: its routes stay as they are (guard them yourself or
 * with `floorAuth`), and the events listed here are served at `/_floor/events/<name>`.
 */
export function floor(
  hono: Hono,
  o: { events?: Record<string, EventDef>; permissions?: Permissions; channels?: Channel[]; config?: Config } = {},
): FloorApp {
  return new FloorApp({
    hono,
    events: Object.entries(o.events ?? {}).map(([name, def]) => ({ name, def })),
    permissions: o.permissions,
    channels: o.channels,
    config: o.config,
  })
}
