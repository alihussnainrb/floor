// The bindings: how a function reaches Floor. In a sandbox it's a Unix socket that floord opens
// for that one project (the socket is the identity, so there's no token). In `floor dev` it's a
// local URL. Tests use the in-memory bindings from `@usefloor/functions/testing`.

import { FloorCallError } from './errors.js'

export interface Bindings {
  /** One call: `method` and `path` under `/v1`, a JSON body. Resolves to the JSON answer, or `null` for a 204 or for something that isn't there. */
  call(method: string, path: string, body?: unknown): Promise<unknown>
}

/** Over HTTP to floord: `unix:/run/floor/bindings.sock` or `http://127.0.0.1:7801`. */
export class HttpBindings implements Bindings {
  private base: string
  private unix: string | undefined

  constructor(target: string) {
    if (target.startsWith('unix:')) {
      this.unix = target.slice(5)
      this.base = 'http://floor'
    } else {
      this.base = target.replace(/\/+$/, '')
    }
  }

  async call(method: string, path: string, body?: unknown): Promise<unknown> {
    const init: RequestInit & { unix?: string } = {
      method,
      headers: body === undefined ? {} : { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    }
    if (this.unix) init.unix = this.unix
    let res: Response
    try {
      res = await fetch(`${this.base}/v1${path}`, init)
    } catch (e) {
      throw new FloorCallError(502, 'bindings_unreachable', `can't reach Floor: ${(e as Error).message}`, true)
    }
    if (res.status === 204) return null
    const text = await res.text()
    let json: unknown = null
    try {
      json = text ? JSON.parse(text) : null
    } catch {
      if (res.ok) throw new FloorCallError(502, 'floor_error', `Floor's answer to ${method} ${path} is not JSON`, true)
    }
    if (!res.ok) {
      const err = (json as { error?: { code?: string; message?: string; retryable?: boolean } } | null)?.error
      // Nothing there, as opposed to a path Floor doesn't have (`no_such_call`).
      if (method === 'GET' && res.status === 404 && err?.code === 'not_found') return null
      throw new FloorCallError(
        res.status,
        err?.code ?? 'floor_error',
        err?.message ?? `Floor answered ${res.status}`,
        err?.retryable ?? (res.status >= 500 || res.status === 429),
      )
    }
    return json
  }
}

/** Bindings that refuse every call: for an instance started without FLOOR_BINDINGS. */
export class NoBindings implements Bindings {
  async call(_m: string, path: string): Promise<unknown> {
    throw new FloorCallError(503, 'no_bindings', `FLOOR_BINDINGS is not set, so ${path} can't reach Floor`, false)
  }
}
