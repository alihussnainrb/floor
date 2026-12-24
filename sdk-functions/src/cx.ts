import type { Bindings } from './bindings.js'
import type { Caller } from './access.js'
import { allows, limitFor, type Limit, type Permissions } from './limit.js'
import { forbidden, tooManyRequests, unauthorized } from './errors.js'
import type { Channel } from './define.js'

/** Tagged-template SQL: ``await cx.db`select * from t where id = ${id}` ``. Values are bound, never pasted in. */
export type Sql = <T = Record<string, unknown>>(strings: TemplateStringsArray, ...values: unknown[]) => Promise<T[]>

/** The project's Postgres. */
export interface Db extends Sql {
  /**
   * One transaction: committed when `run` is done, rolled back when it throws. Everything in it
   * goes through `tx`, not `cx.db`, which is another connection.
   */
  begin<T>(run: (tx: Sql) => Promise<T>): Promise<T>
}

/** What an event handler knows about the event it was given. */
export interface EventInfo {
  /** Stable across retries: use it to make a handler idempotent. */
  id: string
  type: string
  /** 1 on the first delivery. */
  attempt: number
}

export interface RateLimit {
  allowed: boolean
  remaining: number
  retryAfterSecs: number
  /** Throws a 429 with Retry-After when not allowed. */
  check(): void
}

export interface Lock {
  /** Lets it go before its TTL. */
  release(): Promise<void>
}

const k = encodeURIComponent

export interface CxInit {
  bindings: Bindings
  db: () => Db
  permissions: Permissions
  caller?: Caller
  event?: EventInfo
  project: string
  environment: string
  deployment: string
  requestId?: string
  signal?: AbortSignal
}

/** Floor's services and who's calling, for one request or event. */
export class Cx {
  readonly project: string
  readonly environment: string
  readonly deployment: string
  readonly requestId: string | undefined
  /**
   * Aborted when nobody waits for the answer any more: the route's time is up, or the caller (for
   * an event, Floor) went away. Pass it to `fetch` and check it in long loops, so work stops.
   */
  readonly signal: AbortSignal
  /** Set inside an event handler. */
  readonly event: EventInfo | undefined
  private caller: Caller | undefined

  constructor(private init: CxInit) {
    this.project = init.project
    this.environment = init.environment
    this.deployment = init.deployment
    this.requestId = init.requestId
    this.event = init.event
    this.signal = init.signal ?? new AbortController().signal
    this.caller = init.caller
  }

  // --- who --------------------------------------------------------------------------------

  /** The caller, or a 401. */
  user(): Caller {
    if (!this.caller) throw unauthorized()
    return this.caller
  }

  /** The caller, if any. */
  maybeUser(): Caller | undefined {
    return this.caller
  }

  /** The caller's active organization (slug), or a 403. */
  org(): string {
    const o = this.user().org
    if (!o) throw forbidden('choose an organization first')
    return o
  }

  /** A device caller's hardware id, or a 403. */
  device(): string {
    const d = this.user().device
    if (!d) throw forbidden('only devices may call this')
    return d
  }

  /**
   * Whether the caller may `perm` on every record. False for a role that may only on some
   * (`{ user: 'own' }`): ask `limit` which.
   */
  can(perm: string): boolean {
    return allows(this.init.permissions, this.caller, perm)
  }

  /** A 403 unless the caller may `perm` on every record. */
  require(perm: string): void {
    if (!this.can(perm)) throw forbidden(`you may not ${perm}`)
  }

  /**
   * Which records the caller may use `perm` on; a 403 when none. For a `signedIn` route or a
   * second permission: a route with `can` has it as its handler's third argument.
   */
  async limit(perm: string): Promise<Limit> {
    return limitFor(this.init.permissions, this.user(), perm, this)
  }

  // --- data -------------------------------------------------------------------------------

  /** The project's Postgres (`DATABASE_URL`, through Floor's pooler). */
  get db(): Db {
    return this.init.db()
  }

  private call(method: string, path: string, body?: unknown) {
    return this.init.bindings.call(method, path, body)
  }

  /** The project's KV: JSON values, optional TTL, atomic counters, compare-and-set, locks, rate limits. */
  readonly kv = {
    get: async <T = unknown>(key: string): Promise<T | null> => {
      const r = (await this.call('GET', `/kv/${k(key)}`)) as { value: T } | null
      return r ? r.value : null
    },
    set: async (key: string, value: unknown, o: { ttlSecs?: number } = {}): Promise<void> => {
      await this.call('PUT', `/kv/${k(key)}`, { value, ttl_secs: o.ttlSecs })
    },
    delete: async (key: string): Promise<void> => {
      await this.call('DELETE', `/kv/${k(key)}`)
    },
    /** Adds `by` (default 1) and returns the new value; a missing key starts at 0. */
    incr: async (key: string, by = 1, o: { ttlSecs?: number } = {}): Promise<number> => {
      const r = (await this.call('POST', `/kv/${k(key)}/incr`, { by, ttl_secs: o.ttlSecs })) as { value: number }
      return r.value
    },
    /** Sets `value` only if the key holds `expected` (`null`: only if it's missing). */
    cas: async (key: string, expected: unknown, value: unknown, o: { ttlSecs?: number } = {}): Promise<boolean> => {
      const r = (await this.call('POST', `/kv/${k(key)}/cas`, { expected, value, ttl_secs: o.ttlSecs })) as { ok: boolean }
      return r.ok
    },
    /** A lock held for at most `ttlSecs` (default 30), or `null` when someone else holds it. */
    lock: async (key: string, o: { ttlSecs?: number } = {}): Promise<Lock | null> => {
      try {
        const r = (await this.call('POST', `/locks/${k(key)}`, { ttl_secs: o.ttlSecs ?? 30 })) as { token: string }
        return { release: async () => void (await this.call('DELETE', `/locks/${k(key)}?token=${k(r.token)}`)) }
      } catch (e) {
        if ((e as { status?: number }).status === 409) return null
        throw e
      }
    },
    /** A fixed-window limit: `limit` calls per `windowSecs` for `key`. */
    rateLimit: async (key: string, o: { limit: number; windowSecs: number }): Promise<RateLimit> => {
      const r = (await this.call('POST', `/rate-limits/${k(key)}`, { limit: o.limit, window_secs: o.windowSecs })) as {
        allowed: boolean
        remaining: number
        retry_after_secs: number
      }
      return {
        allowed: r.allowed,
        remaining: r.remaining,
        retryAfterSecs: r.retry_after_secs,
        check() {
          if (!r.allowed) throw tooManyRequests(r.retry_after_secs)
        },
      }
    },
  }

  readonly realtime = {
    /** Publishes on `app:<name>`; with `org`, only that organization's members hear it. Resolves to how many listeners got it. */
    publish: async <T>(channel: Channel<T> | string, data: T, o: { org?: string } = {}): Promise<number> => {
      const name = typeof channel === 'string' ? channel : channel.name
      const r = (await this.call('POST', '/realtime/publish', { channel: name, data, org: o.org })) as { delivered: number }
      return r.delivered
    },
  }

  readonly mqtt = {
    /** Publishes inside the project's prefix: `dev-1/config` goes to `<project>/dev-1/config`. */
    publish: async (topic: string, payload: string | Uint8Array | object, o: { retain?: boolean } = {}): Promise<void> => {
      const body =
        typeof payload === 'string'
          ? { topic, text: payload }
          : payload instanceof Uint8Array
            ? { topic, payload_b64: Buffer.from(payload.buffer, payload.byteOffset, payload.byteLength).toString('base64') }
            : { topic, text: JSON.stringify(payload) }
      await this.call('POST', '/mqtt/publish', { ...body, retain: o.retain ?? false })
    },
  }

  readonly devices = {
    get: (device: string) => this.call('GET', `/devices/${k(device)}`) as Promise<Record<string, unknown> | null>,
    /** A command Floor tracks (delivery, reply, timeout). Resolves to the command, with its id. */
    command: (device: string, name: string, args: unknown = {}, o: { timeoutSecs?: number } = {}) =>
      this.call('POST', `/devices/${k(device)}/commands`, { name, args, timeout_secs: o.timeoutSecs }) as Promise<{
        id: string
        [k: string]: unknown
      }>,
    /** Changes the device's desired config; Floor saves it and publishes it retained. */
    config: (device: string, change: { set?: Record<string, unknown>; remove?: string[] }) =>
      this.call('PATCH', `/devices/${k(device)}/config`, change) as Promise<Record<string, unknown>>,
  }

  /** One of the project's job queues. */
  queue(name: string) {
    return {
      add: async (payload: unknown, o: { delaySecs?: number; dedupKey?: string } = {}): Promise<string> => {
        const r = (await this.call('POST', `/queues/${k(name)}/jobs`, {
          payload,
          delay_secs: o.delaySecs,
          dedup_key: o.dedupKey,
        })) as { id: string }
        return r.id
      },
    }
  }

  readonly files = {
    uploadUrl: (o: { key: string; size: number; contentType?: string; expiresIn?: number }) =>
      this.call('POST', '/files/upload-url', {
        key: o.key,
        size: o.size,
        content_type: o.contentType,
        expires_in: o.expiresIn,
      }) as Promise<{ url: string; method: string; headers?: Record<string, string> }>,
    downloadUrl: (key: string, o: { expiresIn?: number } = {}) =>
      this.call('POST', '/files/download-url', { key, expires_in: o.expiresIn }) as Promise<{ url: string }>,
    delete: async (key: string) => void (await this.call('DELETE', `/files/${k(key)}`)),
  }

  readonly messages = {
    /** An email, SMS or push, as `POST /v1/projects/{slug}/messages` takes it. */
    send: (message: Record<string, unknown>) => this.call('POST', '/messages', message) as Promise<Record<string, unknown>>,
  }

  /** A secret that isn't in the environment. */
  async secret(name: string): Promise<string | null> {
    const r = (await this.call('GET', `/secrets/${k(name)}`)) as { value: string } | null
    return r ? r.value : null
  }
}
