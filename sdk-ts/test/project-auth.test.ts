import { describe, expect, test } from 'bun:test'

import { type AuthSession, createAuth, FloorError } from '../src'

const json = (v: unknown, status = 200) =>
  new Response(JSON.stringify(v), { status, headers: { 'content-type': 'application/json' } })

function memory() {
  const m = new Map<string, string>()
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
    m,
  }
}

const user = { id: 'u1', email: 'imran@example.com', name: 'Imran', status: 'active', email_confirmed: true, has_password: true, created_at: 'now' }

function session(n: number, expiresIn = 3600): AuthSession {
  const now = Math.floor(Date.now() / 1000)
  return { access_token: `access-${n}`, token_type: 'bearer', expires_in: expiresIn, expires_at: now + expiresIn, refresh_token: `far_${n}`, user } as AuthSession
}

/** A fake auth API: records calls, answers from `route`. */
function fake(route: (path: string, body: any, req: Request) => Response | Promise<Response>) {
  const seen: { path: string; body: any; key: string | null; auth: string | null }[] = []
  const f = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const req = new Request(input, init)
    const path = new URL(req.url).pathname.replace('/auth/v1/sac', '')
    const body = req.method === 'GET' ? null : await req.clone().json().catch(() => null)
    seen.push({ path, body, key: req.headers.get('apikey'), auth: req.headers.get('authorization') })
    return route(path, body, req)
  }) as typeof fetch
  return { fetch: f, seen }
}

describe('Floor Auth', () => {
  test('settings, password sign-in, the session kept, and the key on every call', async () => {
    const f = fake((path, body) => {
      if (path === '/settings') return json({ methods: { email_password: { on: true, confirm_email: false, min_length: 10 } }, signup: 'invite' })
      if (path === '/token' && body.grant_type === 'password') {
        expect(body).toEqual({ grant_type: 'password', email: 'imran@example.com', password: 'hunter22hunter' })
        return json(session(1))
      }
      return json({ error: { code: 'not_found', message: 'no' } }, 404)
    })
    const storage = memory()
    const auth = createAuth({ url: 'https://floor.test/', project: 'sac', key: 'pk_sac_x', storage, fetch: f.fetch })
    expect((await auth.settings()).methods.email_password.on).toBe(true)
    const changes: (string | null)[] = []
    auth.onChange((s) => changes.push(s?.access_token ?? null))
    await auth.signInWithPassword({ email: 'imran@example.com', password: 'hunter22hunter' })
    expect(await auth.accessToken()).toBe('access-1')
    expect(changes).toEqual(['access-1'])
    expect(f.seen.every((c) => c.key === 'pk_sac_x')).toBe(true)
    // A new page finds the session.
    const again = createAuth({ url: 'https://floor.test', project: 'sac', key: 'pk_sac_x', storage, fetch: f.fetch })
    expect(await again.accessToken()).toBe('access-1')
  })

  test('refreshes before the token runs out, once for calls at the same time', async () => {
    let refreshes = 0
    const f = fake((path, body) => {
      if (path === '/token' && body.grant_type === 'refresh_token') {
        refreshes++
        expect(body.refresh_token).toBe('far_1')
        return json(session(2))
      }
      return json({}, 404)
    })
    const storage = memory()
    storage.setItem('floor-auth:sac', JSON.stringify(session(1, 30)))
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage, fetch: f.fetch })
    const [a, b] = await Promise.all([auth.accessToken(), auth.accessToken()])
    expect([a, b]).toEqual(['access-2', 'access-2'])
    expect(refreshes).toBe(1)
    expect(JSON.parse(storage.getItem('floor-auth:sac')!).refresh_token).toBe('far_2')
  })

  test("two tabs on one session: the second takes the first one's, and neither is signed out", async () => {
    let refreshes = 0
    const f = fake((path, body) => {
      if (path !== '/token') return json({}, 404)
      refreshes++
      return body.refresh_token === 'far_1' && refreshes === 1 ? json(session(2)) : json({ error: { code: 'unauthorized', message: 'unauthorized' } }, 401)
    })
    const storage = memory()
    storage.setItem('floor-auth:sac', JSON.stringify(session(1, 30)))
    const open = () => createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage, fetch: f.fetch })
    const [a, b, c] = [open(), open(), open()]
    // At the same moment: the one Floor refuses finds the other's session stored.
    expect(await Promise.all([a.accessToken(), b.accessToken()])).toEqual(['access-2', 'access-2'])
    // Later, before this tab heard of it: no second refresh.
    const before = refreshes
    expect(await c.accessToken()).toBe('access-2')
    expect(refreshes).toBe(before)
    expect(JSON.parse(storage.getItem('floor-auth:sac')!).refresh_token).toBe('far_2')
  })

  test('a publishable key that was rolled signs nobody out', async () => {
    const f = fake(() => json({ error: { code: 'wrong_key', message: "this isn't the project's publishable key" } }, 401))
    const storage = memory()
    storage.setItem('floor-auth:sac', JSON.stringify(session(1, 30)))
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'old', storage, fetch: f.fetch })
    await expect(auth.accessToken()).rejects.toMatchObject({ status: 401, code: 'wrong_key' })
    expect(JSON.parse(storage.getItem('floor-auth:sac')!).refresh_token).toBe('far_1')
  })

  test('a refused refresh signs out; codes, links and sign-out', async () => {
    const f = fake((path, body) => {
      if (path === '/token') return json({ error: { code: 'unauthorized', message: 'unauthorized' } }, 401)
      if (path === '/code') return json({ sent: true })
      if (path === '/verify' && body.code === '482913') return json(session(3))
      if (path === '/verify' && body.token === 'fal_magic') return json(session(4))
      if (path === '/logout') return new Response(null, { status: 204 })
      return json({}, 404)
    })
    const storage = memory()
    storage.setItem('floor-auth:sac', JSON.stringify(session(1, 10)))
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage, fetch: f.fetch })
    await expect(auth.accessToken()).rejects.toBeInstanceOf(FloorError)
    expect(storage.getItem('floor-auth:sac')).toBeNull()

    await auth.sendCode({ email: 'sana@example.com' }, { createUser: true })
    expect(f.seen.at(-1)!.body).toEqual({ email: 'sana@example.com', create_user: true })
    await auth.verifyCode({ email: 'sana@example.com', code: '482913' })
    expect(await auth.accessToken()).toBe('access-3')

    // A reset link is handed back for the page; a magic link signs in.
    expect(auth.readLink('https://sac.test/auth#type=reset&token=fal_r')).toEqual({ type: 'reset', token: 'fal_r' })
    expect(auth.readLink('https://sac.test/auth')).toBeNull()
    const { session: s } = await auth.handleLink('https://sac.test/auth#type=sign_in&token=fal_magic')
    expect(s?.access_token).toBe('access-4')

    await auth.signOut({ scope: 'all' })
    expect(f.seen.at(-1)).toMatchObject({ path: '/logout', body: { scope: 'all' }, auth: 'Bearer access-4' })
    expect(await auth.session()).toBeNull()
  })

  test('signed in, a code for a phone number says who asks for it', async () => {
    const f = fake((path) => (path === '/code' ? json({ sent: true }) : json(session(3))))
    const storage = memory()
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage, fetch: f.fetch })
    await auth.sendCode({ phone: '+923001234567' })
    expect(f.seen.at(-1)!.auth).toBeFalsy()
    await auth.verifyCode({ phone: '+923001234567', code: '482913' })
    expect(f.seen.at(-1)!.auth).toBeFalsy()
    await auth.sendCode({ phone: '+923001234567' })
    expect(f.seen.at(-1)!.auth).toBe('Bearer access-3')
    await auth.verifyCode({ phone: '+923001234567', code: '482913' })
    expect(f.seen.at(-1)!.auth).toBe('Bearer access-3')
  })
})

describe('Floor Auth links', () => {
  /** A page at `href`: what `handleLink` reads and changes of it. */
  function page(href: string) {
    const g = globalThis as unknown as { location?: unknown; history?: unknown }
    const before = { location: g.location, history: g.history }
    g.location = new URL(href)
    g.history = { state: { from: 'router' }, replaceState: (_: unknown, __: string, to: string) => void (g.location = new URL(to, href)) }
    return { href: () => String(g.location), done: () => void Object.assign(g, before) }
  }

  test('a link signs in once, however often the page asks, and leaves the address bar', async () => {
    const f = fake((_, body) => (body.token === 'fal_1' ? json(session(1)) : json({ error: { code: 'invalid', message: 'used' } }, 422)))
    const at = page('https://desk.test/in?next=%2Ftickets#type=confirm&token=fal_1')
    try {
      const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage: memory(), fetch: f.fetch })
      const [a, b] = await Promise.all([auth.handleLink(), auth.handleLink()])
      expect([a.session?.access_token, b.session?.access_token]).toEqual(['access-1', 'access-1'])
      expect(f.seen.length).toBe(1)
      expect(at.href()).toBe('https://desk.test/in?next=%2Ftickets')
      expect(await auth.handleLink()).toEqual({ link: null, session: null })
    } finally {
      at.done()
    }
  })

  test('a refused link leaves too; one that never reached Floor, or asks for a password, stays', async () => {
    let up = false
    const f = fake(() => {
      if (!up) throw new TypeError('offline')
      return json({ error: { code: 'invalid', message: 'used' } }, 422)
    })
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage: memory(), fetch: f.fetch })
    let at = page('https://desk.test/#type=sign_in&token=fal_2')
    try {
      await expect(auth.handleLink()).rejects.toThrow()
      expect(at.href()).toContain('fal_2')
      up = true
      await expect(auth.handleLink()).rejects.toBeInstanceOf(FloorError)
      expect(at.href()).toBe('https://desk.test/')
    } finally {
      at.done()
    }
    at = page('https://desk.test/#type=reset&token=fal_3')
    try {
      expect((await auth.handleLink()).link?.type).toBe('reset')
      expect(at.href()).toContain('fal_3')
    } finally {
      at.done()
    }
  })
})

describe('Floor Auth organizations', () => {
  const b64 = (v: unknown) => btoa(JSON.stringify(v)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
  const jwt = (claims: unknown) => `h.${b64(claims)}.s`

  test('switching organizations swaps the access token and keeps the refresh token', async () => {
    const membership = { org: { id: 'o1', slug: 'gulberg', name: 'Gulberg', public_metadata: {}, members: 2, created_at: 'now' }, role: 'admin', permissions: ['sys:members:manage', 'gates:open'], public_metadata: {}, created_at: 'now' }
    const token = jwt({ org: 'gulberg', org_id: 'o1', org_role: 'admin', org_permissions: ['sys:members:manage', 'gates:open'] })
    const f = fake((path, body) => {
      if (path === '/user/orgs') return json([membership])
      if (path === '/session/org') {
        expect(body).toEqual({ org: 'gulberg' })
        return json({ access_token: token, token_type: 'bearer', expires_in: 3600, expires_at: Math.floor(Date.now() / 1000) + 3600, org: membership })
      }
      if (path === '/orgs/gulberg/invitations') return json({ invitation: { id: 'i1', email: body.email, role: body.role } }, 201)
      return json({}, 404)
    })
    const storage = memory()
    storage.setItem('floor-auth:sac', JSON.stringify({ ...session(1), access_token: jwt({ org: null, pending: 'choose_org' }) }))
    const auth = createAuth({ url: 'https://floor.test', project: 'sac', key: 'k', storage, fetch: f.fetch })
    expect(auth.activeOrg()).toBeNull()
    expect(auth.needsOrg()).toBe(true)
    expect((await auth.orgs())[0].role).toBe('admin')
    const m = await auth.setActiveOrg('gulberg')
    expect(m?.org.slug).toBe('gulberg')
    expect(auth.activeOrg()).toEqual({ id: 'o1', slug: 'gulberg', role: 'admin', permissions: ['sys:members:manage', 'gates:open'] })
    expect(auth.has({ permission: 'gates:open' })).toBe(true)
    expect(auth.has({ permission: 'gates:close' })).toBe(false)
    expect(auth.has({ role: 'admin' })).toBe(true)
    expect(auth.needsOrg()).toBe(false)
    expect(JSON.parse(storage.getItem('floor-auth:sac')!).refresh_token).toBe('far_1')
    const inv = await auth.invite('gulberg', { email: 'imran@example.com', role: 'guard' })
    expect(inv.id).toBe('i1')
    expect(f.seen.at(-1)).toMatchObject({ body: { email: 'imran@example.com', role: 'guard', send: true }, auth: `Bearer ${token}` })
    expect(auth.readLink('https://sac.test/#type=org_invite&token=fai_x')).toEqual({ type: 'org_invite', token: 'fai_x' })
  })
})
