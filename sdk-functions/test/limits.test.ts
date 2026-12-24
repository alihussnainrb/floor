import { describe, expect, test } from 'bun:test'
import { createApp, HttpBindings, route, type Config } from '../src/index'
import { testApp } from '../src/testing'

/** A body sent in chunks, with no content-length. */
function chunked(bytes: number): RequestInit {
  let left = bytes
  const body = new ReadableStream<Uint8Array>({
    pull(c) {
      if (left <= 0) return c.close()
      const n = Math.min(left, 64 * 1024)
      left -= n
      c.enqueue(new Uint8Array(n).fill(97))
    },
  })
  return { method: 'POST', body, duplex: 'half' } as RequestInit
}

describe('body limits', () => {
  const app = createApp({
    routes: [
      { method: 'POST', path: '/small', def: route({ public: true, body: '1kb' }, async (c) => c.json({ n: (await c.req.text()).length })) },
      {
        method: 'POST',
        path: '/swallows',
        def: route({ public: true, body: '1kb' }, async (c) => {
          await c.req.text().catch(() => {
            throw new Error('could not read it')
          })
          return c.text('ok')
        }),
      },
      { method: 'POST', path: '/unread', def: route({ public: true, body: '1kb' }, (c) => c.text('ok')) },
    ],
  })

  test('hold for a chunked body, counted as it is read', async () => {
    await testApp(app)
    expect((await app.fetch(new Request('http://x/small', chunked(5 * 1024 * 1024)))).status).toBe(413)
    expect((await app.fetch(new Request('http://x/swallows', chunked(5 * 1024 * 1024)))).status).toBe(413)
    const ok = await app.fetch(new Request('http://x/small', chunked(1024)))
    expect(await ok.json()).toEqual({ n: 1024 })
    expect((await app.fetch(new Request('http://x/unread', chunked(10)))).status).toBe(200)
  })
})

describe('a handler whose time is up', () => {
  test('hears it on cx.signal', async () => {
    let stopped: unknown
    const app = createApp({
      routes: [
        {
          method: 'GET',
          path: '/slow',
          def: route({ public: true, timeout: '1s' }, async (c, cx) => {
            await new Promise<void>((done) =>
              cx.signal.addEventListener('abort', () => {
                stopped = cx.signal.reason
                done()
              }),
            )
            return c.text('late')
          }),
        },
      ],
    })
    const t = await testApp(app)
    expect((await t.get('/slow')).status).toBe(504)
    expect(stopped).toMatchObject({ code: 'timeout' })
  })
})

describe('tokens', () => {
  const app = () =>
    createApp({
      routes: [
        { method: 'GET', path: '/me', def: route({ signedIn: true }, (c, cx) => c.json({ sub: cx.user().sub })) },
        { method: 'GET', path: '/open', def: route({ public: true }, (c, cx) => c.json({ org: cx.maybeUser()?.org ?? null })) },
      ],
    })

  test('are all refused without a project or an issuer to check them against', async () => {
    const a = app()
    const t = await testApp(a, { project: 'gate' })
    const auth = { authorization: `Bearer ${await t.token({ project: 'someone-else' })}` }
    const config = (a as unknown as { config: Config }).config
    for (const missing of ['project', 'issuer'] as const) {
      a.configure({ ...config, jwks: `${config.jwks}`, [missing]: '' })
      expect((await a.fetch(new Request('http://x/me', { headers: auth }))).status).toBe(500)
      expect((await a.fetch(new Request('http://x/open', { headers: auth }))).status).toBe(200)
    }
  })

  test('signed with a new key are accepted once Floor gives that key, and Floor is asked rarely', async () => {
    const a = app()
    const t = await testApp(a, { project: 'gate' })
    const config = (a as unknown as { config: Config }).config
    const now = JSON.parse(config.jwks as string) as { keys: JsonWebKey[] }
    // The instance started before the rotation: it knows another key only.
    a.configure({ ...config, jwks: '{"keys":[]}' })
    let asked = 0
    const call = t.floor.call.bind(t.floor)
    t.floor.call = async (m, p, b) => {
      if (p === '/jwks') asked++
      return call(m, p, b)
    }
    t.floor.jwks = now
    const answers = await Promise.all([1, 2, 3].map(() => t.as({}).get('/me')))
    expect(answers.map((r) => r.status)).toEqual([200, 200, 200])
    expect(asked).toBe(1)
    // Someone sending made-up keys doesn't turn into calls.
    const head = btoa(JSON.stringify({ alg: 'ES256', kid: 'made-up' })).replace(/=+$/, '')
    const [, body, sig] = (await t.token()).split('.')
    for (let i = 0; i < 5; i++) {
      expect((await t.get('/me', { authorization: `Bearer ${head}.${body}.${sig}` })).status).toBe(401)
    }
    expect(asked).toBe(1)
  })

  test("a public route answers a device even when its organization can't be read", async () => {
    const a = app()
    const t = await testApp(a, { project: 'gate' })
    t.floor.call = async () => {
      throw new Error('down')
    }
    const res = await t.as({ device: 'gw-1' }).get('/open')
    expect(await res.json()).toEqual({ org: null })
  })
})

describe('calls to Floor', () => {
  test('a missing key is null, a path Floor does not have is an error', async () => {
    const server = Bun.serve({
      port: 0,
      fetch: (req) =>
        Response.json(
          { error: { code: req.url.includes('/kv/') ? 'not_found' : 'no_such_call', message: 'no' } },
          { status: 404 },
        ),
    })
    try {
      const b = new HttpBindings(`http://127.0.0.1:${server.port}`)
      expect(await b.call('GET', '/kv/a')).toBeNull()
      await expect(b.call('GET', '/kw/a')).rejects.toMatchObject({ code: 'no_such_call' })
      await expect(b.call('DELETE', '/kv/a')).rejects.toMatchObject({ status: 404 })
    } finally {
      server.stop(true)
    }
  })

  test('cx.mqtt.publish takes megabytes', async () => {
    const app = createApp({
      routes: [
        {
          method: 'POST',
          path: '/p',
          def: route({ public: true }, async (c, cx) => {
            await cx.mqtt.publish('gw-1/firmware', new Uint8Array(2 * 1024 * 1024).fill(7))
            return c.text('ok')
          }),
        },
      ],
    })
    const t = await testApp(app)
    expect((await t.post('/p')).status).toBe(200)
    expect(t.floor.mqtt[0]!.payload.length).toBe(2 * 1024 * 1024)
  })
})
