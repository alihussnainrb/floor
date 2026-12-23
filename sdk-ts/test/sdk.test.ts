import { describe, expect, test } from 'bun:test'

import { Floor, FloorError, serviceToken, signWebhook, verifyToken, verifyWebhook, WebhookError } from '../src'
import { sseData } from '../src/realtime'
import { FloorSignIn, type Tokens } from '../src/auth'

/** A fake floord: records requests, answers from `route`. */
function fake(route: (req: Request) => Response | Promise<Response>) {
  const seen: Request[] = []
  const f = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const req = new Request(input, init)
    seen.push(req.clone())
    return route(req)
  }) as typeof fetch
  return { fetch: f, seen }
}

const json = (v: unknown, status = 200) =>
  new Response(JSON.stringify(v), { status, headers: { 'content-type': 'application/json' } })

describe('webhooks', () => {
  test('signatures match what floord sends', async () => {
    // The same vector as floor-webhooks' Rust test (HMAC-SHA256("key", "1700000000.{}")).
    expect(await signWebhook('key', 1_700_000_000, '{}')).toBe(
      't=1700000000,v1=9d713ed406bb7076d4123f0dc2c39d2df5c654ed4b0cd56b52c8b4c940bd63ae',
    )
  })

  test('verify accepts a good one and refuses the rest', async () => {
    const body = JSON.stringify({ id: 'e1', type: 'device.offline', project: 'sl', created_at: '2026-11-13T00:00:00Z', data: { device: 'SL-GW-1' } })
    const now = 1_800_000_000
    const header = await signWebhook('whsec_test', now, body)
    const ev = await verifyWebhook('whsec_test', header, body, { now })
    expect(ev.type).toBe('device.offline')
    expect(ev.data.device).toBe('SL-GW-1')
    // Two v1s (a secret rotation): either may match.
    expect((await verifyWebhook('whsec_test', `${header},v1=00`, body, { now })).id).toBe('e1')

    await expect(verifyWebhook('whsec_other', header, body, { now })).rejects.toBeInstanceOf(WebhookError)
    await expect(verifyWebhook('whsec_test', header, body + ' ', { now })).rejects.toBeInstanceOf(WebhookError)
    await expect(verifyWebhook('whsec_test', header, body, { now: now + 301 })).rejects.toThrow('too old')
    await expect(verifyWebhook('whsec_test', null, body, { now })).rejects.toThrow('no Floor-Signature')
  })
})

describe('client', () => {
  test('KV: keys with slashes, text and JSON values, 404 as null, TTL', async () => {
    const store = new Map<string, { body: string; type: string }>()
    const f = fake(async (req) => {
      const u = new URL(req.url)
      expect(req.headers.get('authorization')).toBe('Bearer tok')
      const key = decodeURIComponent(u.pathname.replace('/v1/projects/sl/kv/', ''))
      if (req.method === 'PUT') {
        store.set(key, { body: await req.text(), type: req.headers.get('content-type')! })
        return json({ key, size: 1, content_type: req.headers.get('content-type'), expires_at: null, updated_at: 'now' })
      }
      const v = store.get(key)
      if (u.pathname.startsWith('/v1/projects/sl/')) {
        if (!v) return json({ error: { code: 'no_such_key', message: 'no such key' } }, 404)
      } else {
        return json({ error: { code: 'not_found', message: 'project not found' } }, 404)
      }
      return new Response(v.body, { headers: { 'content-type': v.type } })
    })
    const floor = new Floor({ url: 'https://floor.test/', project: 'sl', token: () => 'tok', fetch: f.fetch })

    await floor.kv.put('sites/lahore', { lights: 12 }, { ttlSecs: 60 })
    await floor.kv.put('note', 'hello')
    expect(new URL(f.seen[0].url).pathname).toBe('/v1/projects/sl/kv/sites/lahore')
    expect(new URL(f.seen[0].url).searchParams.get('ttl')).toBe('60')
    expect(f.seen[0].headers.get('content-type')).toBe('application/json')
    expect(await floor.kv.getJson<{ lights: number }>('sites/lahore')).toEqual({ lights: 12 })
    expect(await floor.kv.getText('note')).toBe('hello')
    expect(await floor.kv.get('missing')).toBeNull()
    // An unknown project is an error, not a missing key.
    const other = new Floor({ url: 'https://floor.test/', project: 'nope', token: () => 'tok', fetch: f.fetch })
    await expect(other.kv.get('note')).rejects.toBeInstanceOf(FloorError)
    // Dot segments would be resolved away by URL parsing and reach another route.
    const before = f.seen.length
    await expect(floor.kv.get('x/../../messages')).rejects.toThrow('. or ..')
    expect(() => floor.kv.put('./a', 'v')).toThrow('. or ..')
    expect(f.seen.length).toBe(before)
  })

  test('a job worker finishes what it has and stops at once, also while waiting for a job', async () => {
    let claims = 0
    const f = fake(async (req) => {
      if (!req.url.endsWith('/claim')) return json({ id: 'j1', state: 'done' })
      claims++
      if (claims === 1) return json([{ id: 'j1', lease_token: 'l1', payload: { n: 1 } }])
      // A long poll: answers only when the caller gives up.
      return new Promise<Response>((_, refuse) => req.signal.addEventListener('abort', () => refuse(req.signal.reason)))
    })
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f.fetch })
    const stop = new AbortController()
    const errors: unknown[] = []
    const seen: number[] = []
    const work = floor.jobs.work<{ n: number }>(
      'mail',
      async ({ n }) => {
        stop.abort()
        await new Promise((r) => setTimeout(r, 20))
        seen.push(n)
      },
      { concurrency: 2, signal: stop.signal, onError: (e) => errors.push(e) },
    )
    await work
    expect(seen).toEqual([1])
    expect(f.seen.at(-1)!.url).toEndWith('/jobs/j1/complete')
    expect(errors).toEqual([])
  })

  test('blob uploads send the signed headers only', async () => {
    const f = fake(async (req) => {
      if (req.url.endsWith('/blobs/upload-url')) {
        return json({ url: 'https://store.test/put', method: 'PUT', headers: { 'Content-Type': 'image/png' }, expires_at: 'x' })
      }
      return new Response(null, { status: 200 })
    })
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f.fetch })
    await floor.blobs.upload('a.png', 'png', { contentType: 'image/png' })
    expect(f.seen[1].headers.get('content-type')).toBe('image/png')
    // The URL is asked for the body's exact size.
    expect(await f.seen[0].json()).toMatchObject({ key: 'a.png', size: 3 })
    await floor.blobs.upload('b.bin', new Uint8Array(10))
    expect(await f.seen[2].json()).toMatchObject({ size: 10 })
    await floor.blobs.downloadUrl('a.png', { filename: 'Gate 1.png' })
    expect(await f.seen[4].json()).toEqual({ key: 'a.png', filename: 'Gate 1.png' })
  })

  test('workers.invoke hands back the worker’s errors, throws Floor’s', async () => {
    const f = fake((req) =>
      req.url.includes('/workers/hello/')
        ? new Response('teapot', { status: 418, headers: { 'x-floor-worker': '1' } })
        : json({ error: { code: 'not_found', message: 'no running worker' } }, 404),
    )
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f.fetch })
    const res = await floor.workers.invoke('hello', '/x')
    expect(res.status).toBe(418)
    expect(await res.text()).toBe('teapot')
    await expect(floor.workers.invoke('gone')).rejects.toThrow('no running worker')
  })

  test('no . or .. segments reach another route', async () => {
    const f = fake(() => new Response('ok', { headers: { 'x-floor-worker': '1' } }))
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f.fetch })
    for (const path of ['/../../kv/secret', '/a/%2e%2e/b', '/./x', '..']) {
      await expect(floor.workers.invoke('hello', path)).rejects.toThrow('. or ..')
    }
    await expect(floor.workers.invoke('..', '/')).rejects.toThrow("can't be a name")
    expect(f.seen).toHaveLength(0)
    // Ordinary paths, queries with dots included, go as written.
    await floor.workers.invoke('hello', '/api/v1.2/items?next=../x')
    expect(new URL(f.seen[0]!.url).pathname).toBe('/v1/projects/sl/workers/hello/invoke/api/v1.2/items')
  })

  test('realtime: a handler that throws drops its connection; close() ends the wait', async () => {
    let opened = 0
    let aborted = 0
    const f = fake((req) => {
      opened++
      req.signal.addEventListener('abort', () => aborted++)
      const body = new ReadableStream<Uint8Array>({
        start(c) {
          c.enqueue(new TextEncoder().encode('data: {"channel":"a","data":1}\n\n'))
        },
      })
      return new Response(body, { headers: { 'content-type': 'text/event-stream' } })
    })
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f.fetch })
    const errors: unknown[] = []
    const sub = floor.realtime.subscribe(['a'], {
      onMessage: () => {
        throw new Error('handler broke')
      },
      onError: (e) => errors.push(e),
    })
    await new Promise((r) => setTimeout(r, 100))
    expect(opened).toBe(1)
    expect(aborted).toBe(1)
    expect(String(errors[0])).toContain('handler broke')
    const t = Date.now()
    sub.close()
    await sub.done
    expect(Date.now() - t).toBeLessThan(500)
  })

  test('errors carry floord’s code and message', async () => {
    const f = fake(() => json({ error: { code: 'forbidden', message: 'this token belongs to another project' } }, 403))
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'x', fetch: f.fetch })
    const e = await floor.messages.send({ to: 'crew@example.com', template: 't' }).catch((e) => e)
    expect(e).toBeInstanceOf(FloorError)
    expect(e.status).toBe(403)
    expect(e.code).toBe('forbidden')
    expect(e.retryable).toBe(false)
  })

  test('jobs: enqueue options and the worker loop completes or fails each job', async () => {
    let claims = 0
    const done: string[] = []
    const failed: { id: string; error: string }[] = []
    const stop = new AbortController()
    const f = fake(async (req) => {
      const path = new URL(req.url).pathname
      if (path.endsWith('/queues/alerts/jobs')) {
        const b = await req.json()
        expect(b).toEqual({ payload: { n: 1 }, delay_secs: 5, dedupe_key: 'k' })
        return json({ job: { id: 'j0' }, created: true }, 201)
      }
      if (path.endsWith('/claim')) {
        claims++
        if (claims > 1) {
          stop.abort()
          return json([])
        }
        return json([
          { id: 'j1', queue: 'alerts', payload: { ok: true }, attempt: 1, max_attempts: 5, lease_token: 'l1', lease_until: '' },
          { id: 'j2', queue: 'alerts', payload: { ok: false }, attempt: 1, max_attempts: 5, lease_token: 'l2', lease_until: '' },
        ])
      }
      const [, id, action] = path.match(/\/jobs\/([^/]+)\/(\w+)$/)!
      const b = (await req.json()) as { lease_token: string; error?: string }
      if (action === 'complete') done.push(`${id}:${b.lease_token}`)
      if (action === 'fail') failed.push({ id, error: b.error! })
      return json({ id })
    })
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'x', fetch: f.fetch })
    expect((await floor.jobs.enqueue('alerts', { n: 1 }, { delaySecs: 5, dedupeKey: 'k' })).created).toBe(true)
    await floor.jobs.work<{ ok: boolean }>(
      'alerts',
      (p) => {
        if (!p.ok) throw new Error('boom')
      },
      { concurrency: 2, signal: stop.signal },
    )
    expect(done).toEqual(['j1:l1'])
    expect(failed).toEqual([{ id: 'j2', error: 'boom' }])
  })

  test('realtime SSE is split into its data lines', async () => {
    const chunks = ['data: {"channel":"_ready","data":{"channels":1}}\n\n:keep', '-alive\n\ndata: {"channel":"app:x",', '"data":1}\r\n\r\n']
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        for (const s of chunks) c.enqueue(new TextEncoder().encode(s))
        c.close()
      },
    })
    const out: string[] = []
    for await (const d of sseData(body)) out.push(d)
    expect(out.map((d) => JSON.parse(d).channel)).toEqual(['_ready', 'app:x'])
  })
})

describe('streamed uploads', () => {
  test('a stream goes with its length, not chunked (Node)', async () => {
    const seen: { headers: Headers; duplex?: string; bytes: number }[] = []
    const f = (async (input: RequestInfo | URL, init?: RequestInit & { duplex?: string }) => {
      const url = String(input)
      if (url.includes('/blobs/upload-url')) {
        return json({ url: 'https://store.test/b/k', method: 'PUT', headers: {}, expires_at: '2026-11-14T00:00:00Z' })
      }
      const bytes = (await new Response(init?.body).arrayBuffer()).byteLength
      seen.push({ headers: new Headers(init?.headers), duplex: init?.duplex, bytes })
      return new Response(null, { status: 200 })
    }) as typeof fetch
    const floor = new Floor({ url: 'https://floor.test', project: 'sl', token: 'tok', fetch: f })
    const stream = new ReadableStream<Uint8Array>({
      start(c) {
        c.enqueue(new Uint8Array(3))
        c.enqueue(new Uint8Array(4))
        c.close()
      },
    })
    await floor.blobs.upload('k', stream, { size: 7 })
    expect(seen[0]!.headers.get('content-length')).toBe('7')
    expect(seen[0]!.duplex).toBe('half')
    expect(seen[0]!.bytes).toBe(7)
  })
})

describe('token source', () => {
  const tokens = (n: number, inSecs: number): Tokens => ({
    access_token: `a${n}`,
    refresh_token: `r${n}`,
    token_type: 'Bearer',
    expires_in: inSecs,
    expires_at: Date.now() + inSecs * 1000,
  })

  test('another tab’s refresh is used, not repeated; a failed refresh keeps the live token', async () => {
    let refreshes = 0
    let failing = false
    const f = (async () => {
      refreshes++
      if (failing) return new Response('down', { status: 503 })
      return json({ access_token: 'a9', refresh_token: 'r9', token_type: 'Bearer', expires_in: 3600 })
    }) as unknown as typeof fetch
    const signIn = new FloorSignIn({ issuer: 'https://floor.test', clientId: 'c', redirectUri: 'https://app.test/cb', fetch: f, storage: new Map() as never })
    // This tab holds tokens about to expire; another tab already refreshed and stored newer ones.
    let stored: Tokens = tokens(2, 3600)
    const source = signIn.tokenSource(tokens(1, 30), (t) => (stored = t), { load: () => stored })
    expect(await source()).toBe('a2')
    expect(refreshes).toBe(0)
    // Both near expiry: one refresh, kept.
    stored = tokens(3, 30)
    const again = signIn.tokenSource(tokens(3, 30), (t) => (stored = t), { load: () => stored })
    expect(await again()).toBe('a9')
    expect(stored.access_token).toBe('a9')
    expect(refreshes).toBe(1)
    // Floor down while the token still has seconds left: that token, not an error.
    failing = true
    const third = signIn.tokenSource(tokens(4, 30))
    expect(await third()).toBe('a4')
  })
})

describe('auth', () => {
  test('serviceToken caches until near expiry and sends client credentials', async () => {
    let n = 0
    const f = fake(async (req) => {
      n++
      expect(req.headers.get('authorization')).toBe(`Basic ${btoa('sl-backend:s3cret')}`)
      expect(await req.text()).toBe('grant_type=client_credentials')
      return json({ access_token: `t${n}`, token_type: 'Bearer', expires_in: 900 })
    })
    const token = serviceToken({ url: 'https://floor.test', clientId: 'sl-backend', clientSecret: 's3cret', fetch: f.fetch })
    const [a, b] = await Promise.all([token(), token()])
    expect([a, b, await token()]).toEqual(['t1', 't1', 't1'])
    expect(n).toBe(1)
  })

  test('verifyToken checks an ES256 token against the JWKS', async () => {
    const pair = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify'])
    const jwk = { ...(await crypto.subtle.exportKey('jwk', pair.publicKey)), kid: 'k1', alg: 'ES256', use: 'sig' }
    const b64 = (s: string | Uint8Array) =>
      btoa(typeof s === 'string' ? s : String.fromCharCode(...s)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
    const sign = async (claims: object, kid = 'k1') => {
      const head = `${b64(JSON.stringify({ alg: 'ES256', typ: 'JWT', kid }))}.${b64(JSON.stringify(claims))}`
      const sig = new Uint8Array(await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, pair.privateKey, new TextEncoder().encode(head)))
      return `${head}.${b64(sig)}`
    }
    const f = fake(() => json({ keys: [jwk] }))
    const now = Math.floor(Date.now() / 1000)
    const good = { iss: 'https://id.floor.test', sub: 'u1', aud: 'sl-dash', exp: now + 600, iat: now, project: 'sl', token_use: 'access', roles: ['viewer'] }
    const issuer = 'https://id.floor.test'

    const claims = await verifyToken(await sign(good), { issuer, project: 'sl', fetch: f.fetch })
    expect(claims.roles).toEqual(['viewer'])
    await expect(verifyToken(await sign(good), { issuer, project: 'stc', fetch: f.fetch })).rejects.toThrow('not stc')
    await expect(verifyToken(await sign({ ...good, exp: now - 120 }), { issuer, fetch: f.fetch })).rejects.toThrow('expired')
    await expect(verifyToken(await sign({ ...good, iss: 'https://evil.test' }), { issuer, fetch: f.fetch })).rejects.toThrow('issued by')
    const tampered = (await sign(good)).replace(/\.([^.]+)\./, (_, p) => `.${p.slice(0, -2)}AA.`)
    await expect(verifyToken(tampered, { issuer, fetch: f.fetch })).rejects.toBeInstanceOf(FloorError)
    await expect(verifyToken(await sign(good, 'gone'), { issuer, fetch: f.fetch })).rejects.toThrow('no longer publishes')
    // Other tokens Floor signs (ID tokens, deploy tokens) aren't access tokens.
    await expect(verifyToken(await sign({ ...good, token_use: 'id' }), { issuer, fetch: f.fetch })).rejects.toThrow('not access')
    const service = await sign({ ...good, token_use: 'service' })
    await expect(verifyToken(service, { issuer, fetch: f.fetch })).rejects.toThrow('not access')
    expect((await verifyToken(service, { issuer, uses: ['access', 'service'], fetch: f.fetch })).token_use).toBe('service')
    // Unknown kids don't refetch the JWKS every time.
    const fetches = f.seen.length
    await expect(verifyToken(await sign(good, 'made-up'), { issuer, fetch: f.fetch })).rejects.toThrow('no longer publishes')
    expect(f.seen.length).toBe(fetches)
  })
})
