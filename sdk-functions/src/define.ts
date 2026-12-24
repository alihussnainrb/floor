import type { Context } from 'hono'
import type { Access } from './access.js'
import { validateAccess } from './access.js'
import type { Cx } from './cx.js'
import type { Grants, Limit, LimitKeys, Permissions } from './limit.js'

// --- routes ----------------------------------------------------------------------------------

/** `limit` says which records the caller may use the route's `can` on; see `permissions`. */
export type RouteHandler = (c: Context, cx: Cx, limit: Limit) => Response | Promise<Response>

export interface RouteOptions {
  /** Largest body: `"20mb"` (1kb to 1gb). Default 1 MiB. */
  body?: string | number
  /** How long the handler has: `"2m"` (1s to 30m). Default 60 s; past it the caller gets a 504. */
  timeout?: string | number
}

export interface RouteDef {
  readonly kind: 'route'
  readonly access: Access
  readonly options: RouteOptions
  readonly handler: RouteHandler
}

/**
 * A route handler, with who may call it. Export it as the method's name from a file under `api/`:
 *
 * ```ts
 * export const GET = route({ can: 'visits:read' }, async (c, cx) => c.json(await cx.db`select 1`))
 * ```
 */
export function route(access: Access & RouteOptions, handler: RouteHandler): RouteDef {
  const { body, timeout, ...a } = access as Access & RouteOptions
  return { kind: 'route', access: validateAccess(a, 'route'), options: { body, timeout }, handler }
}

// --- events ----------------------------------------------------------------------------------

/** One MQTT message from a device (or anyone allowed on the project's topics). */
export interface MqttMessage {
  /** The full topic, `<project>/<device>/events`. */
  topic: string
  /** The topic after the project's prefix, `<device>/events`. */
  subtopic: string
  /** The first level after the prefix: the device's hardware id, by Floor's topic layout. */
  device: string
  /** The device's organization (slug) from Floor's registry, when it has one. */
  org?: string
  payload: Uint8Array
  retain: boolean
  /** When the broker got it (RFC 3339). */
  at: string
  text(): string
  json<T = unknown>(): T
}

export interface DeviceEvent {
  event: 'online' | 'offline' | 'health' | 'config' | 'command' | string
  device: string
  org?: string
  at: string
  /** What the realtime hub's `devices` channel carries for it. */
  data: Record<string, unknown>
}

export interface JobRun<T = unknown> {
  queue: string
  id: string
  payload: T
  /** 1 on the first try; the queue retries failures with backoff. */
  attempt: number
}

export interface CronRun {
  name: string
  /** The time it was due (RFC 3339). */
  scheduledAt: string
}

/** A project event, as webhooks get it (`message.failed`, `alert.fired`, `device.online`, ...). */
export interface ProjectEvent<D = Record<string, unknown>> {
  id: string
  type: string
  createdAt: string
  data: D
}

type Handler<T> = (input: T, cx: Cx) => void | Promise<void>

export const DEVICE_EVENTS = ['online', 'offline', 'health', 'config', 'command'] as const

export type EventDef =
  | { readonly kind: 'mqtt'; filter: string; batch?: undefined; handler: Handler<MqttMessage> }
  | { readonly kind: 'mqtt'; filter: string; batch: { max: number; windowMs: number }; handler: Handler<MqttMessage[]> }
  | { readonly kind: 'device'; events: string[]; handler: Handler<DeviceEvent> }
  | { readonly kind: 'job'; queue: string; concurrency: number; handler: Handler<JobRun<any>> }
  | { readonly kind: 'cron'; schedule: string; timezone?: string; handler: Handler<CronRun> }
  | { readonly kind: 'event'; patterns: string[]; handler: Handler<ProjectEvent<any>> }

/** Checks an MQTT filter the way floord does: inside the project's prefix, `+` whole levels, `#` last. */
export function checkFilter(filter: string): void {
  if (!filter || filter.length > 256) throw new Error(`mqtt filter "${filter}" must be 1 to 256 characters`)
  if (filter.startsWith('$') || filter.startsWith('/')) throw new Error(`mqtt filter "${filter}" must stay inside the project's topics`)
  const levels = filter.split('/')
  levels.forEach((l, i) => {
    if (l.includes('#') && (l !== '#' || i !== levels.length - 1)) throw new Error(`mqtt filter "${filter}": # must be the whole last level`)
    if (l.includes('+') && l !== '+') throw new Error(`mqtt filter "${filter}": + must be a whole level`)
  })
}

/**
 * Messages on the project's topics: `"+/events"` means `<project>/+/events`. With `batch`, the
 * handler gets up to `max` messages at once (or what arrived within `windowMs`), for fleets
 * sending thousands a second.
 */
export function mqtt(filter: string, handler: Handler<MqttMessage>): EventDef
export function mqtt(filter: string, o: { batch: { max: number; windowMs: number } }, handler: Handler<MqttMessage[]>): EventDef
export function mqtt(filter: string, a: unknown, b?: unknown): EventDef {
  checkFilter(filter)
  if (typeof a === 'function') return { kind: 'mqtt', filter, handler: a as Handler<MqttMessage> }
  const batch = (a as { batch: { max: number; windowMs: number } }).batch
  if (!Number.isInteger(batch.max) || batch.max < 1 || batch.max > 5000) throw new Error('mqtt batch max must be 1 to 5000')
  if (!Number.isInteger(batch.windowMs) || batch.windowMs < 10 || batch.windowMs > 60_000) {
    throw new Error('mqtt batch windowMs must be 10 to 60000')
  }
  return { kind: 'mqtt', filter, batch, handler: b as Handler<MqttMessage[]> }
}

/** Device events: `online`, `offline`, `health`, `config`, `command` (empty: all of them). */
export function device(events: string[], handler: Handler<DeviceEvent>): EventDef {
  for (const e of events) {
    if (!(DEVICE_EVENTS as readonly string[]).includes(e)) throw new Error(`unknown device event "${e}" (${DEVICE_EVENTS.join(', ')})`)
  }
  return { kind: 'device', events, handler }
}

const QUEUE = /^[a-z0-9][a-z0-9._-]{0,63}$/

/** Jobs from one of the project's queues, up to `concurrency` at a time (default 1). A throw fails the job and the queue retries it. */
export function job<T = unknown>(o: { queue: string; concurrency?: number }, handler: Handler<JobRun<T>>): EventDef {
  if (!QUEUE.test(o.queue)) throw new Error(`queue "${o.queue}": lowercase letters, digits, . _ -, up to 64`)
  const concurrency = o.concurrency ?? 1
  if (!Number.isInteger(concurrency) || concurrency < 1 || concurrency > 64) throw new Error('job concurrency must be 1 to 64')
  return { kind: 'job', queue: o.queue, concurrency, handler }
}

const CRON_ALIASES = ['@yearly', '@annually', '@monthly', '@weekly', '@daily', '@midnight', '@hourly']

/** A schedule: five cron fields or `@daily` and the like, in `timezone` (default: the project's). Runs once per due time, even across deploys. */
export function cron(schedule: string, a: { timezone?: string } | Handler<CronRun>, b?: Handler<CronRun>): EventDef {
  const s = schedule.trim()
  if (!CRON_ALIASES.includes(s) && s.split(/\s+/).length !== 5) {
    throw new Error(`cron "${schedule}": five fields (minute hour day month weekday) or @daily, @hourly, ...`)
  }
  if (typeof a === 'function') return { kind: 'cron', schedule: s, handler: a }
  return { kind: 'cron', schedule: s, timezone: a.timezone, handler: b! }
}

/** Project events, the ones webhooks get: exact types, `prefix.*` or `*`. */
export function event<D = Record<string, unknown>>(patterns: string[], handler: Handler<ProjectEvent<D>>): EventDef {
  for (const p of patterns) {
    if (!/^(\*|[a-z0-9_]+(\.[a-z0-9_]+)*(\.\*)?)$/.test(p)) throw new Error(`event pattern "${p}": a type, prefix.* or *`)
  }
  return { kind: 'event', patterns, handler }
}

export function isEventDef(v: unknown): v is EventDef {
  return !!v && typeof v === 'object' && ['mqtt', 'device', 'job', 'cron', 'event'].includes((v as { kind?: string }).kind ?? '')
}

export function isRouteDef(v: unknown): v is RouteDef {
  return !!v && typeof v === 'object' && (v as { kind?: string }).kind === 'route'
}

// --- permissions and channels ----------------------------------------------------------------

/**
 * A role, an organization role (`'org:technician'`), or roles that have it only inside a limit:
 * `{ user: 'own', 'group-admin': ['own', 'group'] }`.
 */
export type Grant = string | Record<string, string | string[]>

/** `resource:action` and who may: `{ 'visits:read': ['admin', 'guard'] }`. */
export type PermissionMap = Record<string, Grant[]>

const ORG = 'org:'
const LIMIT = /^[a-z][a-z0-9_-]{0,63}$/i

/**
 * Which roles may do what. `'org:technician'` is an organization role: a deploy to production
 * gives those what it says here, and shows who gets and loses what. A project role can have a permission only on some records: `own` is
 * the caller's own (their user id), and any other limit is a function that gives the caller's
 * keys.
 *
 * ```ts
 * export default permissions(
 *   {
 *     'vehicles:read': ['admin', 'guard', { user: 'own' }],
 *     'vehicles:edit': ['admin', { user: 'own', 'group-admin': ['own', 'group'] }],
 *   },
 *   { group: (cx) => groupsOf(cx.user().sub) },
 * )
 * ```
 *
 * A route on such a permission takes the caller's limit and checks each record with it:
 *
 * ```ts
 * export const PATCH = route({ can: 'vehicles:edit' }, async (c, cx, limit) => {
 *   const v = await load(cx, c.req.param('id'))
 *   limit.check({ own: v.owner_id, group: v.group_id })
 *   ...
 * })
 * ```
 */
export function permissions(map: PermissionMap, limits: Record<string, LimitKeys> = {}): Permissions {
  const defined = new Map(Object.entries(limits))
  for (const [name, keys] of defined) {
    if (!LIMIT.test(name)) throw new Error(`limit "${name}": letters, digits, _ -, up to 64`)
    if (typeof keys !== 'function') throw new Error(`limit "${name}": a function that gives the caller's keys`)
  }
  const grants = new Map<string, Grants>()
  for (const [perm, who] of Object.entries(map)) {
    if (!/^[a-z0-9_.-]+:[a-z0-9_.*-]+$/i.test(perm)) throw new Error(`permission "${perm}" must be resource:action`)
    if (!Array.isArray(who)) throw new Error(`permission "${perm}": a list of roles`)
    const g: Grants = { roles: [], limited: new Map(), orgRoles: [] }
    for (const w of who) {
      if (typeof w === 'string' && w) {
        if (w.startsWith(ORG)) g.orgRoles.push(w.slice(ORG.length))
        else g.roles.push(w)
        continue
      }
      if (!w || typeof w !== 'object' || Array.isArray(w)) throw new Error(`permission "${perm}": a role, or { role: limit }`)
      for (const [role, l] of Object.entries(w)) {
        if (role.startsWith(ORG)) throw new Error(`permission "${perm}": ${role} is an organization role, which can't have a limit`)
        const names = Array.isArray(l) ? l : [l]
        if (names.length === 0) throw new Error(`permission "${perm}": say which limit ${role} has, or list it as a role`)
        for (const n of names) {
          if (n !== 'own' && !defined.has(n)) {
            throw new Error(`permission "${perm}" limits ${role} to "${n}", but nothing says what that is: permissions({ ... }, { ${n}: (cx) => keys })`)
          }
        }
        g.limited.set(role, [...new Set([...(g.limited.get(role) ?? []), ...names])])
      }
    }
    grants.set(perm, g)
  }
  return { kind: 'permissions', grants, limits: defined }
}

/** A plain map does too, when no role has a limit of the app's own. */
export function asPermissions(p: Permissions | PermissionMap | undefined): Permissions {
  return p && (p as Permissions).kind === 'permissions' ? (p as Permissions) : permissions((p ?? {}) as PermissionMap)
}

export interface ChannelAccess {
  /** Users with one of these project roles may listen. */
  roles?: string[]
  /** Or users whose active organization's role allows this. */
  permission?: string
  /** Publish into one organization at a time; only its members hear it. */
  org?: boolean
}

export interface Channel<T = unknown> extends ChannelAccess {
  readonly name: string
  /** Type only: what's published on it. */
  readonly __type?: T
}

/** A realtime channel `app:<name>` and who may listen. Without roles or a permission, any signed-in user may. */
export function channel<T = unknown>(name: string, access: ChannelAccess = {}): Channel<T> {
  if (!/^[a-z0-9][a-z0-9._-]{0,63}$/.test(name)) throw new Error(`channel "${name}": lowercase letters, digits, . _ -, up to 64`)
  return { name, ...access }
}
