/** How the client gets its bearer token: a fixed string, or a function (refreshes, rotates). */
export type TokenSource = string | (() => string | Promise<string>)

/** An error answer from Floor: `status`, and Floor's own `code` and `message`. */
export class FloorError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.name = 'FloorError'
    this.status = status
    this.code = code
  }

  /** Whether trying the same request again later may work (rate limits, outages). */
  get retryable(): boolean {
    return this.status === 429 || this.status >= 500
  }
}

export interface TransportOptions {
  /** Where floord answers, e.g. `https://floor.inlights.ai`. */
  url: string
  token?: TokenSource
  /** A fetch to use instead of the global one (tests, proxies). */
  fetch?: typeof fetch
  /** Sent as `User-Agent` where the runtime allows it. */
  userAgent?: string
}

export interface RequestOptions {
  query?: Record<string, string | number | boolean | undefined | null>
  json?: unknown
  body?: BodyInit
  headers?: Record<string, string>
  signal?: AbortSignal
  /** Answer `null` for a 404 instead of throwing. */
  nullOn404?: boolean
  /** Hand back any answer, errors included, unless `throwIf` says it's Floor's own refusal. */
  throwIf?: (res: Response) => boolean
}

/** Whether a path segment is `.` or `..`, which URL parsing resolves (`%2e` forms too). */
function isDotSegment(p: string): boolean {
  const d = p.replace(/%2e/gi, '.')
  return d === '.' || d === '..'
}

/**
 * Encode one path segment (a slug, a key part, an id). `.` and `..` are refused: encoded or
 * not, URL parsing resolves them and the request would reach another route.
 */
export function seg(s: string): string {
  if (isDotSegment(s)) {
    throw new FloorError(400, 'invalid', `${JSON.stringify(s)} can't be a name`)
  }
  return encodeURIComponent(s)
}

/**
 * A path below a worker (`/api/items?x=1`): kept as written, but no `.`/`..` segments, which
 * would leave the worker for another of the project's routes.
 */
export function workerPath(path: string): string {
  const p = path.startsWith('/') ? path : `/${path}`
  const end = p.search(/[?#]/)
  const pathPart = end < 0 ? p : p.slice(0, end)
  if (pathPart.split('/').some(isDotSegment)) {
    throw new FloorError(400, 'invalid', `${JSON.stringify(path)}: a worker path can't have . or .. segments`)
  }
  return p
}

/**
 * A KV key or blob key: each `/`-separated part encoded, the slashes kept. `.` and `..` parts
 * are refused: URL parsing resolves them, so `x/../../messages` would reach another route.
 */
export function keyPath(key: string): string {
  const parts = key.split('/')
  if (parts.some(isDotSegment)) {
    throw new FloorError(400, 'invalid', `${JSON.stringify(key)}: keys can't have . or .. segments`)
  }
  return parts.map(encodeURIComponent).join('/')
}

export class Transport {
  readonly url: string
  private readonly token?: TokenSource
  /** The fetch every request goes through. */
  readonly fetch: typeof fetch
  private readonly userAgent?: string

  constructor(o: TransportOptions) {
    this.url = o.url.replace(/\/+$/, '')
    this.token = o.token
    this.fetch = o.fetch ?? globalThis.fetch.bind(globalThis)
    this.userAgent = o.userAgent
  }

  async bearer(): Promise<string | undefined> {
    if (this.token === undefined) return undefined
    return typeof this.token === 'string' ? this.token : await this.token()
  }

  href(path: string, query?: RequestOptions['query']): string {
    const u = new URL(this.url + path)
    for (const [k, v] of Object.entries(query ?? {})) {
      if (v !== undefined && v !== null) u.searchParams.set(k, String(v))
    }
    return u.toString()
  }

  /** The raw response; throws [`FloorError`] for an error answer. */
  async raw(method: string, path: string, o: RequestOptions = {}): Promise<Response | null> {
    const headers: Record<string, string> = { ...(o.headers ?? {}) }
    const token = await this.bearer()
    if (token) headers.authorization = `Bearer ${token}`
    if (this.userAgent) headers['user-agent'] = this.userAgent
    let body = o.body
    if (o.json !== undefined) {
      headers['content-type'] = 'application/json'
      body = JSON.stringify(o.json)
    }
    const res = await this.fetch(this.href(path, o.query), {
      method,
      headers,
      body,
      signal: o.signal,
    })
    if (res.status === 404 && o.nullOn404) return null
    if (!res.ok && (o.throwIf ? o.throwIf(res) : true)) throw await errorFrom(res)
    return res
  }

  /** JSON in, JSON out (`undefined` for 204). */
  async call<T>(method: string, path: string, o: RequestOptions = {}): Promise<T> {
    const res = await this.raw(method, path, o)
    if (res === null) return null as T
    if (res.status === 204) return undefined as T
    const text = await res.text()
    return (text ? JSON.parse(text) : undefined) as T
  }
}

export async function errorFrom(res: Response): Promise<FloorError> {
  const text = await res.text().catch(() => '')
  try {
    const body = JSON.parse(text) as { error?: { code?: string; message?: string } | string; error_description?: string }
    if (typeof body.error === 'object' && body.error) {
      return new FloorError(res.status, body.error.code ?? 'error', body.error.message ?? res.statusText)
    }
    if (typeof body.error === 'string') {
      // OAuth endpoints answer RFC 6749 errors.
      return new FloorError(res.status, body.error, body.error_description ?? body.error)
    }
  } catch {
    // not JSON
  }
  return new FloorError(res.status, 'http_error', text.slice(0, 300) || res.statusText)
}
