import { errorFrom, FloorError } from './http.js'

// --- a product's own users: Floor Auth (docs/auth.md) -----------------------------------------

/** Each method is off until the project turns it on in the console (Auth › Sign-in methods). */
export interface AuthMethods {
  email_password: { on: boolean; confirm_email: boolean; min_length: number }
  username_password: { on: boolean }
  email_code: { on: boolean; send: 'code' | 'link' | 'both' }
  phone_code: { on: boolean; channel: 'whatsapp' | 'sms' }
}

export interface PublicAuthSettings {
  methods: AuthMethods
  signup: 'invite' | 'open' | 'domains'
}

export interface AuthUser {
  id: string
  email?: string | null
  username?: string | null
  phone?: string | null
  name: string
  org?: string | null
  role?: string | null
  status: 'invited' | 'active' | 'disabled'
  email_confirmed: boolean
  has_password: boolean
  created_at: string
  last_sign_in_at?: string | null
  last_method?: string | null
}

export interface AuthSession {
  access_token: string
  token_type: string
  /** Seconds. */
  expires_in: number
  /** Unix seconds. */
  expires_at: number
  refresh_token: string
  user: AuthUser
}

/** What a sign-up did: signed in (`session`), or sent a confirm link (`next: 'email'`) or a code. */
export interface SignedUp {
  user: AuthUser
  session?: AuthSession | null
  next?: 'email' | 'code' | null
}

/** A link from one of Floor's emails, read from the URL's fragment. */
export interface AuthLink {
  type: 'sign_in' | 'confirm' | 'reset' | 'invite'
  token: string
}

export type AuthChange = (session: AuthSession | null) => void

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>

function memoryStore(): Store {
  const m = new Map<string, string>()
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, v),
    removeItem: (k) => void m.delete(k),
  }
}

export interface FloorAuthOptions {
  /** Where floord answers, e.g. `https://floor.inlights.ai`. */
  url: string
  /** The project's slug, e.g. `sac`. */
  project: string
  /** The project's publishable key (`pk_sac_…`), from Auth › Keys and URLs. Safe in an app. */
  key: string
  /** Where the session is kept between visits (default `localStorage`, else memory). */
  storage?: Store
  fetch?: typeof fetch
  /** Refresh this many seconds before the access token runs out (default 60). */
  refreshMargin?: number
}

/**
 * A product's own sign-in, on Floor Auth: the product draws its pages, this does the rest.
 *
 * ```ts
 * const auth = createAuth({ url: 'https://floor.inlights.ai', project: 'sac', key: 'pk_sac_…' })
 * const { methods } = await auth.settings()   // draw only what's on
 * await auth.signInWithPassword({ email, password })
 * await auth.sendCode({ email }); await auth.verifyCode({ email, code })
 * const api = createClient({ token: () => auth.accessToken() })   // the backend's client
 * ```
 */
export class FloorAuth {
  private readonly base: string
  private readonly project: string
  private readonly key: string
  private readonly store: Store
  private readonly doFetch: typeof fetch
  private readonly margin: number
  private current: AuthSession | null
  private refreshing: Promise<AuthSession | null> | null = null
  private readonly listeners = new Set<AuthChange>()

  constructor(o: FloorAuthOptions) {
    this.base = `${o.url.replace(/\/+$/, '')}/auth/v1/${encodeURIComponent(o.project)}`
    this.project = o.project
    this.key = o.key
    this.store = o.storage ?? (typeof globalThis.localStorage !== 'undefined' ? globalThis.localStorage : memoryStore())
    this.doFetch = o.fetch ?? globalThis.fetch.bind(globalThis)
    this.margin = o.refreshMargin ?? 60
    this.current = this.load()
    // Another tab signed in or out.
    if (typeof globalThis.addEventListener === 'function') {
      globalThis.addEventListener('storage', (e: Event) => {
        const se = e as StorageEvent
        if (se.key === this.storageKey) {
          this.current = this.load()
          this.emit()
        }
      })
    }
  }

  private get storageKey() {
    return `floor-auth:${this.project}`
  }

  private load(): AuthSession | null {
    try {
      const raw = this.store.getItem(this.storageKey)
      return raw ? (JSON.parse(raw) as AuthSession) : null
    } catch {
      return null
    }
  }

  private save(s: AuthSession | null) {
    this.current = s
    try {
      if (s) this.store.setItem(this.storageKey, JSON.stringify(s))
      else this.store.removeItem(this.storageKey)
    } catch {
      // storage full or blocked: the session lives in memory for this page
    }
    this.emit()
  }

  private emit() {
    for (const l of this.listeners) l(this.current)
  }

  private async call<T>(method: string, path: string, body?: unknown, bearer?: string): Promise<T> {
    const headers: Record<string, string> = { apikey: this.key }
    if (body !== undefined) headers['content-type'] = 'application/json'
    if (bearer) headers.authorization = `Bearer ${bearer}`
    const res = await this.doFetch(`${this.base}${path}`, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    if (!res.ok) throw await errorFrom(res)
    if (res.status === 204) return undefined as T
    return (await res.json()) as T
  }

  private signedIn(s: AuthSession): AuthSession {
    this.save(s)
    return s
  }

  /** The methods the project turned on and who may sign up: draw only those. */
  settings(): Promise<PublicAuthSettings> {
    return this.call('GET', '/settings')
  }

  /**
   * An account: with a password (signed in, or a confirm link sent: `next: 'email'`), or
   * without one (a code sent: `next: 'code'`, then `verifyCode`).
   */
  async signUp(o: {
    email?: string
    username?: string
    phone?: string
    password?: string
    name?: string
    redirectTo?: string
  }): Promise<SignedUp> {
    const r = await this.call<SignedUp>('POST', '/signup', {
      email: o.email,
      username: o.username,
      phone: o.phone,
      password: o.password,
      name: o.name,
      redirect_to: o.redirectTo,
    })
    if (r.session) this.save(r.session)
    return r
  }

  /** Email and password, or username and password. */
  async signInWithPassword(o: { email: string; password: string } | { username: string; password: string }): Promise<AuthSession> {
    return this.signedIn(await this.call('POST', '/token', { grant_type: 'password', ...o }))
  }

  /** Sends a code (or a link, as the project chose) to an email or a phone. */
  async sendCode(
    to: { email: string } | { phone: string },
    o: { createUser?: boolean; redirectTo?: string } = {},
  ): Promise<void> {
    await this.call('POST', '/code', { ...to, create_user: o.createUser ?? false, redirect_to: o.redirectTo })
  }

  async verifyCode(o: ({ email: string } | { phone: string }) & { code: string }): Promise<AuthSession> {
    return this.signedIn(await this.call('POST', '/verify', o))
  }

  /** A link from an email, read from the URL (`#type=…&token=…`); `null` when there's none. */
  readLink(url: string = globalThis.location?.href ?? ''): AuthLink | null {
    const hash = url.split('#')[1]
    if (!hash) return null
    const q = new URLSearchParams(hash)
    const type = q.get('type')
    const token = q.get('token')
    if (!token || !type || !['sign_in', 'confirm', 'reset', 'invite'].includes(type)) return null
    return { type: type as AuthLink['type'], token }
  }

  /**
   * On the page a link opens: a magic link or a confirm link signs in. A reset or an invite
   * link is returned for the page to ask for a password (`setPassword`, `acceptInvite`).
   */
  async handleLink(url: string = globalThis.location?.href ?? ''): Promise<{ link: AuthLink | null; session: AuthSession | null }> {
    const link = this.readLink(url)
    if (!link) return { link: null, session: null }
    if (link.type === 'sign_in' || link.type === 'confirm') {
      return { link, session: this.signedIn(await this.call('POST', '/verify', { token: link.token })) }
    }
    return { link, session: null }
  }

  /** "Forgot password": emails a reset link (the same answer whether or not there's an account). */
  async resetPassword(o: { email: string; redirectTo?: string }): Promise<void> {
    await this.call('POST', '/recover', { email: o.email, redirect_to: o.redirectTo })
  }

  /** From a reset link: the new password, and signed in. */
  async setPassword(o: { token: string; password: string }): Promise<AuthSession> {
    return this.signedIn(await this.call('POST', '/reset', o))
  }

  async acceptInvite(o: { token: string; password?: string; name?: string }): Promise<AuthSession> {
    return this.signedIn(await this.call('POST', '/invite/accept', o))
  }

  /** The session, refreshed first when it's about to run out; `null` when signed out. */
  async session(): Promise<AuthSession | null> {
    const s = this.current
    if (!s) return null
    if (s.expires_at - this.margin > Date.now() / 1000) return s
    return this.refresh()
  }

  /** The access token for the product's API, refreshed as needed: a `TokenSource`. */
  async accessToken(): Promise<string | null> {
    return (await this.session())?.access_token ?? null
  }

  /** A new access token now. Refreshes running at once share one call. */
  refresh(): Promise<AuthSession | null> {
    if (this.refreshing) return this.refreshing
    const s = this.current
    if (!s) return Promise.resolve(null)
    this.refreshing = (async () => {
      try {
        return this.signedIn(await this.call<AuthSession>('POST', '/token', { grant_type: 'refresh_token', refresh_token: s.refresh_token }))
      } catch (e) {
        // A refused refresh means signed out; a network failure leaves the session for later.
        if (e instanceof FloorError && (e.status === 401 || e.status === 403)) this.save(null)
        throw e
      } finally {
        this.refreshing = null
      }
    })()
    return this.refreshing
  }

  /** The signed-in person, fresh from Floor. */
  async user(): Promise<AuthUser | null> {
    const t = await this.accessToken()
    return t ? this.call('GET', '/user', undefined, t) : null
  }

  async updateUser(o: { name?: string; password?: string; currentPassword?: string }): Promise<AuthUser> {
    const t = await this.accessToken()
    if (!t) throw new FloorError(401, 'signed_out', 'sign in first')
    const u = await this.call<AuthUser>('PATCH', '/user', { name: o.name, password: o.password, current_password: o.currentPassword }, t)
    if (this.current) this.save({ ...this.current, user: u })
    return u
  }

  /** Signs out here, or everywhere (`{ scope: 'all' }`). */
  async signOut(o: { scope?: 'this' | 'all' } = {}): Promise<void> {
    const s = this.current
    this.save(null)
    if (s) {
      await this.call('POST', '/logout', { scope: o.scope ?? 'this' }, s.access_token).catch(() => {
        // Signed out here either way; the session runs out on Floor.
      })
    }
  }

  /** Called with the session on every sign-in, refresh and sign-out; returns a stop function. */
  onChange(f: AuthChange): () => void {
    this.listeners.add(f)
    return () => this.listeners.delete(f)
  }
}

/** `new FloorAuth(o)`. */
export function createAuth(o: FloorAuthOptions): FloorAuth {
  return new FloorAuth(o)
}
