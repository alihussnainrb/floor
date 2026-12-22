import { FloorError, keyPath, seg, type TokenSource, Transport, workerPath } from './http.js'
import { subscribe, type Subscription, type SubscribeOptions } from './realtime.js'
import type {
  BlobPage,
  ChatRequest,
  ChatResponse,
  ClaimedJob,
  ClaimOptions,
  DeviceCommand,
  DeviceConfig,
  Enqueued,
  EnqueueOptions,
  Job,
  KvKey,
  KvPage,
  KvValue,
  Message,
  MessageDetail,
  OcrResult,
  PushToken,
  SendMessage,
  SignedUrl,
  ViewerLease,
} from './types.js'

export interface FloorOptions {
  /** Where floord answers, e.g. `https://app.usefloor.dev`. */
  url: string
  /** The project (product) slug, e.g. `sl`. */
  project: string
  /**
   * A service token (see `serviceToken`), a signed-in user's access token, an operator's
   * access token, or a function that returns one.
   */
  token?: TokenSource
  fetch?: typeof fetch
  userAgent?: string
}

const dec = new TextDecoder()

/** A body's length in bytes, when it can be known before sending. */
function sizeOf(body: BodyInit): number | undefined {
  if (typeof body === 'string') return new TextEncoder().encode(body).byteLength
  if (body instanceof ArrayBuffer) return body.byteLength
  if (ArrayBuffer.isView(body)) return body.byteLength
  if (typeof Blob !== 'undefined' && body instanceof Blob) return body.size
  if (body instanceof URLSearchParams) return new TextEncoder().encode(body.toString()).byteLength
  return undefined
}

/** Waits `ms`, or until `signal` aborts. */
function pause(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer)
      signal?.removeEventListener('abort', done)
      resolve()
    }
    const timer = setTimeout(done, ms)
    signal?.addEventListener('abort', done)
  })
}

/** The body for a KV put: text is stored as UTF-8, anything else as given. */
function kvBody(value: unknown): { body: BodyInit; type: string } {
  if (typeof value === 'string') return { body: value, type: 'text/plain; charset=utf-8' }
  if (value instanceof Uint8Array) return { body: value as unknown as BodyInit, type: 'application/octet-stream' }
  if (value instanceof ArrayBuffer) return { body: value, type: 'application/octet-stream' }
  if (typeof Blob !== 'undefined' && value instanceof Blob) {
    return { body: value, type: value.type || 'application/octet-stream' }
  }
  return { body: JSON.stringify(value), type: 'application/json' }
}

/**
 * Floor for one product: `const floor = new Floor({ url, project: 'sl', token })`, then
 * `floor.kv`, `floor.blobs`, `floor.jobs`, `floor.realtime`, `floor.messages`, `floor.push`,
 * `floor.devices`, `floor.ai`, `floor.media` and `floor.workers`.
 */
export class Floor {
  readonly http: Transport
  readonly project: string

  constructor(o: FloorOptions) {
    this.http = new Transport(o)
    this.project = o.project
  }

  private p(path: string): string {
    return `/v1/projects/${seg(this.project)}${path}`
  }

  // --- KV ------------------------------------------------------------------------------------

  /** Durable key-value storage (Postgres): values up to 1 MiB, optional TTL. */
  readonly kv = {
    /** The value, or `null` when the key doesn't exist (or expired). */
    get: async (key: string): Promise<KvValue | null> => {
      let res: Response | null
      try {
        res = await this.http.raw('GET', this.p(`/kv/${keyPath(key)}`))
      } catch (e) {
        // Only a missing key is `null`; an unknown project or a refusal is an error.
        if (e instanceof FloorError && e.code === 'no_such_key') return null
        throw e
      }
      if (!res) return null
      const bytes = new Uint8Array(await res.arrayBuffer())
      return {
        bytes,
        contentType: res.headers.get('content-type') ?? 'application/octet-stream',
        expiresAt: res.headers.get('x-floor-expires-at'),
        text: () => dec.decode(bytes),
        json: <T>() => JSON.parse(dec.decode(bytes)) as T,
      }
    },
    getText: async (key: string): Promise<string | null> => (await this.kv.get(key))?.text() ?? null,
    getJson: async <T = unknown>(key: string): Promise<T | null> => {
      const v = await this.kv.get(key)
      return v ? v.json<T>() : null
    },
    /** Strings are stored as text, bytes as given, anything else as JSON. */
    put: (key: string, value: unknown, o: { ttlSecs?: number; contentType?: string } = {}): Promise<KvKey> => {
      const { body, type } = kvBody(value)
      return this.http.call('PUT', this.p(`/kv/${keyPath(key)}`), {
        body,
        headers: { 'content-type': o.contentType ?? type },
        query: { ttl: o.ttlSecs },
      })
    },
    delete: (key: string): Promise<void> => this.http.call('DELETE', this.p(`/kv/${keyPath(key)}`)),
    list: (o: { prefix?: string; after?: string; limit?: number } = {}): Promise<KvPage> =>
      this.http.call('GET', this.p('/kv'), { query: o }),
    /** Every key under `prefix`, page by page: `for await (const k of floor.kv.keys('sites/'))`. */
    keys: (prefix?: string): AsyncGenerator<KvKey> => kvKeys(this, prefix),
  }

  // --- Blob storage --------------------------------------------------------------------------

  /** Files in the project's blob storage: presigned URLs go straight to the store. */
  readonly blobs = {
    list: (o: { prefix?: string; after?: string; limit?: number } = {}): Promise<BlobPage> =>
      this.http.call('GET', this.p('/blobs'), { query: o }),
    /**
     * A presigned PUT, e.g. to hand to a browser. It's signed for exactly `size` bytes (up to
     * 5 GiB): the store refuses a body of any other length.
     */
    uploadUrl: (key: string, o: { size: number; contentType?: string; expiresInSecs?: number }): Promise<SignedUrl> =>
      this.http.call('POST', this.p('/blobs/upload-url'), {
        json: { key, size: o.size, content_type: o.contentType, expires_in: o.expiresInSecs },
      }),
    /**
     * A presigned GET, valid for an hour unless told otherwise. With `filename` the browser
     * saves the file under that name; without, it opens what it can show.
     */
    downloadUrl: (key: string, o: { expiresInSecs?: number; filename?: string } = {}): Promise<SignedUrl> =>
      this.http.call('POST', this.p('/blobs/download-url'), { json: { key, expires_in: o.expiresInSecs, filename: o.filename } }),
    delete: (key: string): Promise<void> => this.http.call('DELETE', this.p(`/blobs/objects/${keyPath(key)}`)),
    /**
     * Upload in one request through a presigned URL (up to 5 GiB; use the CLI for more). The
     * size is read from the body; a stream needs `size`.
     */
    upload: async (key: string, body: BodyInit, o: { contentType?: string; size?: number } = {}): Promise<void> => {
      const size = o.size ?? sizeOf(body)
      if (size === undefined) throw new Error('blobs.upload: pass `size` for a streamed body')
      const signed = await this.blobs.uploadUrl(key, { size, contentType: o.contentType })
      // The signed headers already carry the content type when one was given: sending it a
      // second time (another case) would join the two and break the signature.
      const headers: Record<string, string> = { ...signed.headers }
      const signedType = Object.keys(headers).some((k) => k.toLowerCase() === 'content-type')
      if (o.contentType && !signedType) headers['content-type'] = o.contentType
      // The URL is signed for exactly `size` bytes, so a stream must go with its length, not
      // chunked. Node's fetch can send one so (`duplex: 'half'` and the length); a browser
      // can't set the length, so there the stream is read first.
      const init: RequestInit & { duplex?: 'half' } = { method: signed.method, headers, body }
      if (typeof ReadableStream !== 'undefined' && body instanceof ReadableStream) {
        // `process` through globalThis: browsers have none, and the build has no Node types.
        const proc = (globalThis as { process?: { versions?: { node?: string } } }).process
        const node = !!proc?.versions?.node
        if (node) {
          headers['content-length'] = String(size)
          init.duplex = 'half'
        } else {
          const blob = await new Response(body).blob()
          if (blob.size !== size) throw new Error(`blobs.upload: the stream had ${blob.size} bytes, not ${size}`)
          init.body = blob
        }
      }
      const res = await this.http.fetch(signed.url, init)
      if (!res.ok) throw new Error(`blob storage refused the upload: ${res.status} ${await res.text()}`)
    },
    /** The object's bytes, or `null` when there's no such key. */
    download: async (key: string): Promise<Uint8Array | null> => {
      const signed = await this.blobs.downloadUrl(key)
      const res = await this.http.fetch(signed.url, { headers: signed.headers })
      if (res.status === 404) return null
      if (!res.ok) throw new Error(`blob storage answered ${res.status}`)
      return new Uint8Array(await res.arrayBuffer())
    },
  }

  // --- Jobs ----------------------------------------------------------------------------------

  /** Durable job queues with retries; `work()` runs a worker loop. */
  readonly jobs = {
    enqueue: (queue: string, payload: unknown, o: EnqueueOptions = {}): Promise<Enqueued> =>
      this.http.call('POST', this.p(`/queues/${seg(queue)}/jobs`), {
        json: { payload, delay_secs: o.delaySecs, max_attempts: o.maxAttempts, dedupe_key: o.dedupeKey },
      }),
    get: (id: string): Promise<Job> => this.http.call('GET', this.p(`/jobs/${seg(id)}`)),
    claim: <P = unknown>(queue: string, o: ClaimOptions = {}): Promise<ClaimedJob<P>[]> =>
      this.http.call('POST', this.p(`/queues/${seg(queue)}/claim`), {
        json: { limit: o.limit, lease_secs: o.leaseSecs, wait_secs: o.waitSecs },
        signal: o.signal,
      }),
    complete: (job: ClaimedJob): Promise<Job> =>
      this.http.call('POST', this.p(`/jobs/${seg(job.id)}/complete`), { json: { lease_token: job.lease_token } }),
    fail: (job: ClaimedJob, error: string, o: { retryInSecs?: number } = {}): Promise<Job> =>
      this.http.call('POST', this.p(`/jobs/${seg(job.id)}/fail`), {
        json: { lease_token: job.lease_token, error, retry_in_secs: o.retryInSecs },
      }),
    extend: (job: ClaimedJob, leaseSecs: number): Promise<Job> =>
      this.http.call('POST', this.p(`/jobs/${seg(job.id)}/extend`), {
        json: { lease_token: job.lease_token, lease_secs: leaseSecs },
      }),
    /**
     * Claim and run jobs until `signal` aborts: `handler` finishing completes the job, throwing
     * fails it (Floor retries with backoff). Long handlers keep their lease extended. After an
     * abort it takes no more jobs and resolves once the ones it runs are done; while Floor can't
     * be reached it asks again after 1 second, then longer, up to 30.
     */
    work: async <P = unknown>(
      queue: string,
      handler: (payload: P, job: ClaimedJob<P>) => Promise<void> | void,
      o: { concurrency?: number; leaseSecs?: number; signal?: AbortSignal; onError?: (e: unknown) => void } = {},
    ): Promise<void> => {
      const leaseSecs = o.leaseSecs ?? 60
      const slots = Math.max(1, Math.min(o.concurrency ?? 1, 100))
      const running = new Set<Promise<void>>()
      const report = o.onError ?? ((e: unknown) => console.error('[floor] job worker:', e))
      let failures = 0
      while (!o.signal?.aborted) {
        if (running.size >= slots) {
          await Promise.race(running)
          continue
        }
        let claimed: ClaimedJob<P>[]
        try {
          claimed = await this.jobs.claim<P>(queue, { limit: slots - running.size, leaseSecs, waitSecs: 20, signal: o.signal })
          failures = 0
        } catch (e) {
          if (o.signal?.aborted) break
          report(e)
          // Some of it by chance, so many workers don't come back at the same moment.
          await pause(Math.min(1000 * 2 ** failures++, 30_000) * (0.75 + Math.random() / 2), o.signal)
          continue
        }
        for (const job of claimed) {
          const run = (async () => {
            const keep = setInterval(
              () => void this.jobs.extend(job, leaseSecs).catch(report),
              (leaseSecs * 1000) / 2,
            )
            try {
              try {
                await handler(job.payload, job)
              } catch (e) {
                await this.jobs.fail(job, e instanceof Error ? e.message : String(e)).catch(report)
                return
              }
              // The handler succeeded: if completing fails, the job isn't failed (it would run
              // again); its lease runs out and Floor decides.
              await this.jobs.complete(job).catch(report)
            } finally {
              clearInterval(keep)
            }
          })()
          running.add(run)
          void run.finally(() => running.delete(run))
        }
      }
      await Promise.all(running)
    },
  }

  // --- Realtime ------------------------------------------------------------------------------

  /** Channels for browsers and backends: `devices`, `app:<name>`, `mqtt:<topic filter>`. */
  readonly realtime = {
    /**
     * Publish on `app:<name>` (service and operator tokens). With `org` (an organization's id or
     * slug) only that organization's members hear it; without it, everyone allowed on the channel
     * does.
     */
    publish: (channel: string, data: unknown, o: { org?: string } = {}): Promise<{ delivered?: number }> =>
      this.http.call('POST', this.p('/realtime/publish'), { json: { channel, data, org: o.org } }),
    /**
     * Listen over Server-Sent Events. Reconnects by itself; `close()` stops it. Works in
     * browsers, Bun, Deno and Node (it reads the stream with fetch, so the token goes in a
     * header, never the URL).
     */
    subscribe: (channels: string[], o: SubscribeOptions): Subscription =>
      subscribe(this.http, this.p('/realtime/sse'), channels, o),
  }

  // --- Messages and push ---------------------------------------------------------------------

  /** WhatsApp, email and push through one API, with templates and a log. */
  readonly messages = {
    /** Queued; Floor sends it and retries. The answer is the logged message. */
    send: (m: SendMessage): Promise<Message> => this.http.call('POST', this.p('/messages'), { json: m }),
    /** The message with its text, provider reference and push deliveries. */
    get: (id: string): Promise<MessageDetail> => this.http.call('GET', this.p(`/messages/${seg(id)}`)),
    list: (o: { status?: string; limit?: number } = {}): Promise<Message[]> =>
      this.http.call('GET', this.p('/messages'), { query: o }),
  }

  /** Expo push tokens of the product's app, so `messages.send({ to: 'user:42' })` reaches them. */
  readonly push = {
    register: (t: { token: string; user: string; platform?: 'ios' | 'android' | 'web'; device?: string }): Promise<PushToken> =>
      this.http.call('PUT', this.p('/push/tokens'), { json: { device: '', ...t } }),
    unregister: (token: string): Promise<void> => this.http.call('DELETE', this.p(`/push/tokens/${seg(token)}`)),
  }

  // --- Devices -------------------------------------------------------------------------------

  /** The project's devices, by hardware id: desired config and commands. */
  readonly devices = {
    config: (hw: string): Promise<DeviceConfig> => this.http.call('GET', this.p(`/devices/${seg(hw)}/config`)),
    /** Change the desired config: `set` keys, `remove` keys. The device gets it retained. */
    patchConfig: (hw: string, patch: { set?: Record<string, unknown>; remove?: string[] }): Promise<DeviceConfig> =>
      this.http.call('PATCH', this.p(`/devices/${seg(hw)}/config`), { json: { set: {}, remove: [], ...patch } }),
    sendCommand: (hw: string, name: string, args: unknown = {}, o: { timeoutSecs?: number } = {}): Promise<DeviceCommand> =>
      this.http.call('POST', this.p(`/devices/${seg(hw)}/commands`), {
        json: { name, args, timeout_secs: o.timeoutSecs },
      }),
    commands: (hw: string): Promise<DeviceCommand[]> => this.http.call('GET', this.p(`/devices/${seg(hw)}/commands`)),
  }

  // --- AI ------------------------------------------------------------------------------------

  /** Hosted models and OCR, behind the project's keys, limits and usage log. */
  readonly ai = {
    chat: (req: ChatRequest): Promise<ChatResponse> => this.http.call('POST', this.p('/ai/chat'), { json: req }),
    /** Read the text in an image (PNG, JPEG, WebP or BMP, up to 16 MB). */
    ocr: (image: Blob | ArrayBuffer | Uint8Array): Promise<OcrResult> =>
      this.http.call('POST', this.p('/ai/ocr'), {
        body: image as BodyInit,
        headers: { 'content-type': 'application/octet-stream' },
      }),
  }

  // --- Media ---------------------------------------------------------------------------------

  /** Watching cameras: a lease makes them push while someone looks, and gives a WHEP token. */
  readonly media = {
    lease: (cameras: string[], o: { viewer?: string; pinned?: boolean } = {}): Promise<ViewerLease> =>
      this.http.call('POST', this.p('/media/leases'), { json: { cameras, viewer: o.viewer ?? '', pinned: !!o.pinned } }),
    renew: (id: string): Promise<ViewerLease> => this.http.call('POST', this.p(`/media/leases/${seg(id)}/renew`)),
    end: (id: string): Promise<void> => this.http.call('DELETE', this.p(`/media/leases/${seg(id)}`)),
    /** A JPEG of the camera now. */
    snapshot: async (camera: string): Promise<Uint8Array> => {
      const res = await this.http.raw('GET', this.p(`/media/cameras/${seg(camera)}/snapshot`))
      return new Uint8Array(await res!.arrayBuffer())
    },
  }

  // --- Workers -------------------------------------------------------------------------------

  /** Call a worker through the API (handy from backends; browsers use its own route). */
  readonly workers = {
    /**
     * The worker's own answer, whatever its status (check `res.ok`). Throws [`FloorError`] only
     * when Floor refuses the call (no such worker, no access).
     */
    invoke: async (name: string, path = '/', init: { method?: string; body?: BodyInit; headers?: Record<string, string> } = {}): Promise<Response> => {
      const p = workerPath(path)
      const res = await this.http.raw(init.method ?? 'GET', this.p(`/workers/${seg(name)}/invoke${p}`), {
        body: init.body,
        headers: init.headers,
        throwIf: (r) => !r.headers.has('x-floor-worker'),
      })
      return res!
    },
  }
}

async function* kvKeys(floor: Floor, prefix?: string): AsyncGenerator<KvKey> {
  let after: string | undefined
  for (;;) {
    const page = await floor.kv.list({ prefix, after, limit: 1000 })
    yield* page.keys
    if (!page.next) return
    after = page.next
  }
}
