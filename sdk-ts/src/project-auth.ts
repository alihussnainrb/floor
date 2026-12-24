import { errorFrom, FloorError } from './http.js'

// --- a product's own users: Floor Auth (docs/auth.md) -----------------------------------------

/** Each method is off until the project turns it on in the console (Auth › Sign-in methods). */
export interface AuthMethods {
  email_password: { on: boolean; confirm_email: boolean; min_length: number }
  username_password: { on: boolean }
  email_code: { on: boolean; send: 'code' | 'link' | 'both' }
  phone_code: { on: boolean; channel: 'whatsapp' | 'sms' }
}

/** What the project calls its organizations; the API always says `orgs`. */
export type AuthOrgNoun = 'organization' | 'team' | 'workspace' | 'company'

export interface PublicAuthSettings {
  methods: AuthMethods
  signup: 'invite' | 'open' | 'domains'
  /** Present when the project has organizations on. */
  orgs?: { noun: AuthOrgNoun; allow_create: boolean; required: boolean } | null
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
  /** They showed the email is theirs, by a code or a link sent there. */
  email_confirmed: boolean
  /** The same for the phone number: one only typed at sign-up doesn't sign anyone in. */
  phone_confirmed: boolean
  has_password: boolean
  created_at: string
  last_sign_in_at?: string | null
  last_method?: string | null
  /** Set by the backend or the console; the app reads it. */
  public_metadata?: Record<string, unknown>
  /** The person writes it themselves (`updateUser`): never trust it. */
  unsafe_metadata?: Record<string, unknown>
}

// --- organizations ----------------------------------------------------------------------------

export interface AuthOrg {
  id: string
  slug: string
  name: string
  image_url?: string | null
  public_metadata: Record<string, unknown>
  max_members?: number | null
  members: number
  created_by?: string | null
  created_at: string
}

/** The person's place in an organization: their role there and what it allows. */
export interface AuthMembership {
  org: AuthOrg
  role: string
  permissions: string[]
  public_metadata: Record<string, unknown>
  created_at: string
}

export interface AuthMember {
  user: { id: string; name: string; email?: string | null; username?: string | null }
  role: string
  public_metadata: Record<string, unknown>
  /** `created`, `invited`, `domain` or `added`. */
  joined_by: string
  created_at: string
  last_sign_in_at?: string | null
}

export interface AuthOrgInvitation {
  id: string
  org_id: string
  org_name: string
  org_slug: string
  email: string
  role: string
  status: 'pending' | 'accepted' | 'revoked' | 'expired'
  /** A person's name, `domain` for an automatic one, or an operator. */
  invited_by: string
  created_at: string
  expires_at: string
}

export interface AuthOrgDomain {
  id: string
  domain: string
  enrollment: 'manual' | 'auto_invite'
  verified: boolean
  verified_at?: string | null
  verified_by?: string | null
}

export interface AuthRoles {
  roles: { key: string; name: string; description: string; permissions: string[] }[]
  permissions: { key: string; name: string; description: string; system: boolean }[]
  creator_role: string
  default_role: string
}

/** The organization active in this session, as its access token says. */
export interface ActiveOrg {
  id: string
  slug: string
  role: string
  permissions: string[]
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
  type: 'sign_in' | 'confirm' | 'reset' | 'invite' | 'org_invite'
  token: string
}

/** An access token's claims (not checked here: the backend checks the signature). */
function claimsOf(token: string): Record<string, unknown> {
  try {
    const part = token.split('.')[1] ?? ''
    const b64 = part.replace(/-/g, '+').replace(/_/g, '/')
    const text = new TextDecoder().decode(Uint8Array.from(atob(b64.padEnd(Math.ceil(b64.length / 4) * 4, '=')), (c) => c.charCodeAt(0)))
    return JSON.parse(text) as Record<string, unknown>
  } catch {
    return {}
  }
}

const org = (o: string) => `/orgs/${encodeURIComponent(o)}`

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
  /**
   * The project's own address (`https://sac.floor.example`), or Floor's: what Auth › Keys and
   * URLs shows, without the path.
   */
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
 * const auth = createAuth({ url: 'https://sac.floor.example', project: 'sac', key: 'pk_sac_…' })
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
  /** A sign-in link being used, shared by calls that overlap. */
  private opening: { token: string; session: Promise<AuthSession> } | null = null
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

  /**
   * Sends a code (or a link, as the project chose) to an email or a phone. Signed in, a code to
   * the phone number given at sign-up confirms it (`verifyCode`), once the email is confirmed.
   */
  async sendCode(
    to: { email: string } | { phone: string },
    o: { createUser?: boolean; redirectTo?: string } = {},
  ): Promise<void> {
    await this.call(
      'POST',
      '/code',
      { ...to, create_user: o.createUser ?? false, redirect_to: o.redirectTo },
      await this.tokenIfSignedIn(),
    )
  }

  async verifyCode(o: ({ email: string } | { phone: string }) & { code: string }): Promise<AuthSession> {
    return this.signedIn(await this.call('POST', '/verify', o, await this.tokenIfSignedIn()))
  }

  /** For the calls that work signed out too: a session that can't be refreshed doesn't stop them. */
  private async tokenIfSignedIn(): Promise<string | undefined> {
    try {
      return (await this.accessToken()) ?? undefined
    } catch {
      return undefined
    }
  }

  /** A link from an email, read from the URL (`#type=…&token=…`); `null` when there's none. */
  readLink(url: string = globalThis.location?.href ?? ''): AuthLink | null {
    const hash = url.split('#')[1]
    if (!hash) return null
    const q = new URLSearchParams(hash)
    const type = q.get('type')
    const token = q.get('token')
    if (!token || !type || !['sign_in', 'confirm', 'reset', 'invite', 'org_invite'].includes(type)) return null
    return { type: type as AuthLink['type'], token }
  }

  /**
   * On the page a link opens: a magic link or a confirm link signs in. A reset, an invite or an
   * organization's invitation link is returned for the page to ask for a password
   * (`setPassword`, `acceptInvite`, `acceptOrgInvitation`).
   *
   * A link signs in once, so it then leaves the address bar: reloading the page doesn't open it
   * again. Calls that overlap (React runs effects twice in development) share one answer.
   */
  async handleLink(url?: string): Promise<{ link: AuthLink | null; session: AuthSession | null }> {
    const link = this.readLink(url ?? globalThis.location?.href ?? '')
    if (!link) return { link: null, session: null }
    if (link.type !== 'sign_in' && link.type !== 'confirm') return { link, session: null }
    if (this.opening?.token !== link.token) {
      this.opening = { token: link.token, session: this.open(link.token, url === undefined) }
    }
    return { link, session: await this.opening.session }
  }

  private async open(token: string, fromPage: boolean): Promise<AuthSession> {
    try {
      const session = this.signedIn(await this.call('POST', '/verify', { token }))
      if (fromPage) this.forgetLink(token)
      return session
    } catch (e) {
      // Floor said no: this link won't work again either. Not reaching Floor leaves it to retry.
      if (fromPage && e instanceof FloorError) this.forgetLink(token)
      this.opening = null
      throw e
    }
  }

  /** Takes a link that's been used out of the address bar, unless the page has moved on. */
  private forgetLink(token: string) {
    const at = globalThis.location
    if (!at || this.readLink(at.href)?.token !== token) return
    globalThis.history?.replaceState(globalThis.history.state, '', at.pathname + at.search)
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

  /**
   * A new access token now. Refreshes running at once share one call, in this tab and (where
   * the browser has Web Locks) in all of them: a tab that waited takes the session another got.
   */
  refresh(): Promise<AuthSession | null> {
    if (this.refreshing) return this.refreshing
    const s = this.current
    if (!s) return Promise.resolve(null)
    type Locks = { request: (name: string, run: () => Promise<AuthSession | null>) => Promise<AuthSession | null> }
    const locks = (globalThis.navigator as { locks?: Locks } | undefined)?.locks
    const run = () => this.refreshFrom(s)
    this.refreshing = (locks ? locks.request(this.storageKey, run) : run()).finally(() => {
      this.refreshing = null
    })
    return this.refreshing
  }

  private async refreshFrom(s: AuthSession): Promise<AuthSession | null> {
    // What another tab stored since, if it did.
    const newer = () => {
      const kept = this.load()
      return kept && kept.refresh_token !== s.refresh_token ? kept : null
    }
    const theirs = newer()
    if (theirs) return this.take(theirs)
    try {
      return this.signedIn(await this.call<AuthSession>('POST', '/token', { grant_type: 'refresh_token', refresh_token: s.refresh_token }))
    } catch (e) {
      // A refused refresh means signed out, unless another tab has the session by now. A
      // network failure leaves it for later, and so does an app still open with a publishable
      // key that was rolled since: loaded again, it has the new one.
      if (e instanceof FloorError && (e.status === 401 || e.status === 403) && e.code !== 'wrong_key') {
        const theirs = newer()
        if (theirs) return this.take(theirs)
        this.save(null)
      }
      throw e
    }
  }

  /** The session another tab stored, for this one. */
  private take(s: AuthSession): AuthSession {
    this.current = s
    this.emit()
    return s
  }

  /** The signed-in person, fresh from Floor. */
  async user(): Promise<AuthUser | null> {
    const t = await this.accessToken()
    return t ? this.call('GET', '/user', undefined, t) : null
  }

  async updateUser(o: { name?: string; password?: string; currentPassword?: string; unsafeMetadata?: Record<string, unknown> }): Promise<AuthUser> {
    const t = await this.accessToken()
    if (!t) throw new FloorError(401, 'signed_out', 'sign in first')
    const u = await this.call<AuthUser>(
      'PATCH',
      '/user',
      { name: o.name, password: o.password, current_password: o.currentPassword, unsafe_metadata: o.unsafeMetadata },
      t,
    )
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

  // --- organizations (when the project has them on) ----------------------------------------

  /** A call as the signed-in person. */
  private async authed<T>(method: string, path: string, body?: unknown): Promise<T> {
    const t = await this.accessToken()
    if (!t) throw new FloorError(401, 'signed_out', 'sign in first')
    return this.call<T>(method, path, body, t)
  }

  /** The organization active in this session, from its access token; `null` when none is. */
  activeOrg(): ActiveOrg | null {
    const s = this.current
    if (!s) return null
    const c = claimsOf(s.access_token)
    if (typeof c.org_id !== 'string') return null
    return {
      id: c.org_id,
      slug: String(c.org ?? ''),
      role: String(c.org_role ?? ''),
      permissions: Array.isArray(c.org_permissions) ? (c.org_permissions as string[]) : [],
    }
  }

  /**
   * Whether the person's role in the active organization allows `permission` (or is `role`):
   * for drawing the page. The backend checks for itself (`cx.can`).
   */
  has(o: { permission: string } | { role: string }): boolean {
    const a = this.activeOrg()
    if (!a) return false
    return 'permission' in o ? a.permissions.includes(o.permission) : a.role === o.role
  }

  /** The project asks the person to choose or make an organization before going on. */
  needsOrg(): boolean {
    const s = this.current
    return !!s && claimsOf(s.access_token).pending === 'choose_org'
  }

  /** The person's organizations, with their role and permissions in each. */
  orgs(): Promise<AuthMembership[]> {
    return this.authed('GET', '/user/orgs')
  }

  /** Makes an organization; the person gets the creator role. `setActiveOrg` to work in it. */
  createOrg(o: { name: string; slug?: string; imageUrl?: string }): Promise<AuthMembership> {
    return this.authed('POST', '/orgs', { name: o.name, slug: o.slug, image_url: o.imageUrl })
  }

  getOrg(idOrSlug: string): Promise<AuthOrg> {
    return this.authed('GET', org(idOrSlug))
  }

  /** Needs `sys:profile:manage`. `imageUrl: null` takes the image away. */
  updateOrg(idOrSlug: string, o: { name?: string; slug?: string; imageUrl?: string | null }): Promise<AuthOrg> {
    return this.authed('PATCH', org(idOrSlug), { name: o.name, slug: o.slug, image_url: o.imageUrl })
  }

  /** Needs `sys:profile:delete`. */
  async deleteOrg(idOrSlug: string): Promise<void> {
    await this.authed('DELETE', org(idOrSlug))
    if (this.activeOrg()?.slug === idOrSlug || this.activeOrg()?.id === idOrSlug) await this.refresh()
  }

  /**
   * Makes `idOrSlug` the session's active organization (`null`: none): a new access token says
   * so, and the next sign-in starts there.
   */
  async setActiveOrg(idOrSlug: string | null): Promise<AuthMembership | null> {
    const r = await this.authed<{ access_token: string; expires_in: number; expires_at: number; org?: AuthMembership | null }>(
      'POST',
      '/session/org',
      { org: idOrSlug },
    )
    if (this.current) {
      this.save({ ...this.current, access_token: r.access_token, expires_in: r.expires_in, expires_at: r.expires_at })
    }
    return r.org ?? null
  }

  /** Needs `sys:members:read`. */
  members(idOrSlug: string): Promise<AuthMember[]> {
    return this.authed('GET', `${org(idOrSlug)}/members`)
  }

  /** Needs `sys:members:manage`; the last member who can manage members can't lose it. */
  updateMember(idOrSlug: string, userId: string, o: { role: string }): Promise<AuthMember> {
    return this.authed('PATCH', `${org(idOrSlug)}/members/${encodeURIComponent(userId)}`, { role: o.role })
  }

  /** Needs `sys:members:manage`. */
  async removeMember(idOrSlug: string, userId: string): Promise<void> {
    await this.authed('DELETE', `${org(idOrSlug)}/members/${encodeURIComponent(userId)}`)
  }

  /** Leaves an organization (not as its last member who can manage members). */
  async leaveOrg(idOrSlug: string): Promise<void> {
    const me = this.current?.user.id
    if (!me) throw new FloorError(401, 'signed_out', 'sign in first')
    await this.removeMember(idOrSlug, me)
    if (this.activeOrg()?.slug === idOrSlug || this.activeOrg()?.id === idOrSlug) await this.refresh()
  }

  /** Pending invitations; needs `sys:members:manage`. */
  invitations(idOrSlug: string): Promise<AuthOrgInvitation[]> {
    return this.authed('GET', `${org(idOrSlug)}/invitations`)
  }

  /** Emails an invitation (unless `send: false`: they accept it signed in, from `myInvitations`). */
  async invite(idOrSlug: string, o: { email: string; role?: string; redirectTo?: string; send?: boolean }): Promise<AuthOrgInvitation> {
    const r = await this.authed<{ invitation: AuthOrgInvitation }>('POST', `${org(idOrSlug)}/invitations`, {
      email: o.email,
      role: o.role,
      redirect_to: o.redirectTo,
      send: o.send ?? true,
    })
    return r.invitation
  }

  async revokeInvitation(idOrSlug: string, id: string): Promise<void> {
    await this.authed('DELETE', `${org(idOrSlug)}/invitations/${encodeURIComponent(id)}`)
  }

  /** Pending invitations to the person's (confirmed) email. */
  myInvitations(): Promise<AuthOrgInvitation[]> {
    return this.authed('GET', '/user/invitations')
  }

  acceptInvitation(id: string): Promise<AuthMembership> {
    return this.authed('POST', `/user/invitations/${encodeURIComponent(id)}/accept`)
  }

  /**
   * From an invitation's emailed link (`type: 'org_invite'`): joins, signed in, in that
   * organization. Someone new gets an account (a password when the project wants one).
   */
  async acceptOrgInvitation(o: { token: string; password?: string; name?: string }): Promise<AuthMembership> {
    const r = await this.call<{ membership: AuthMembership; session: AuthSession }>('POST', '/invitations/accept', o)
    this.signedIn(r.session)
    return r.membership
  }

  /** Needs `sys:domains:read`. */
  domains(idOrSlug: string): Promise<AuthOrgDomain[]> {
    return this.authed('GET', `${org(idOrSlug)}/domains`)
  }

  /** Needs `sys:domains:manage`; then `verifyDomain`. */
  addDomain(idOrSlug: string, o: { domain: string; enrollment?: 'manual' | 'auto_invite' }): Promise<AuthOrgDomain> {
    return this.authed('POST', `${org(idOrSlug)}/domains`, { domain: o.domain, enrollment: o.enrollment ?? 'manual' })
  }

  updateDomain(idOrSlug: string, id: string, o: { enrollment: 'manual' | 'auto_invite' }): Promise<AuthOrgDomain> {
    return this.authed('PATCH', `${org(idOrSlug)}/domains/${encodeURIComponent(id)}`, o)
  }

  async removeDomain(idOrSlug: string, id: string): Promise<void> {
    await this.authed('DELETE', `${org(idOrSlug)}/domains/${encodeURIComponent(id)}`)
  }

  /** Without `code`, emails one to `email` (an address at the domain); with it, verifies. */
  verifyDomain(idOrSlug: string, id: string, o: { email: string; code?: string }): Promise<AuthOrgDomain> {
    return this.authed('POST', `${org(idOrSlug)}/domains/${encodeURIComponent(id)}/verify`, o)
  }

  /** The project's organization roles and the permissions each carries. */
  roles(): Promise<AuthRoles> {
    return this.authed('GET', '/roles')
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
