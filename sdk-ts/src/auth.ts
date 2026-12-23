import { errorFrom, FloorError } from './http.js'

// --- service tokens (product backends) -------------------------------------------------------

/**
 * A token source for a product's backend: signs in with its service client
 * (`client_credentials`), caches the token, and gets a new one a minute before it expires.
 *
 * ```ts
 * const floor = new Floor({ url, project: 'sl', token: serviceToken({ url, clientId, clientSecret }) })
 * ```
 */
export function serviceToken(o: {
  url: string
  clientId: string
  clientSecret: string
  fetch?: typeof fetch
}): () => Promise<string> {
  const doFetch = o.fetch ?? globalThis.fetch.bind(globalThis)
  let cached: { token: string; until: number } | null = null
  let inflight: Promise<string> | null = null
  return async () => {
    if (cached && Date.now() < cached.until) return cached.token
    inflight ??= (async () => {
      try {
        const res = await doFetch(`${o.url.replace(/\/+$/, '')}/oauth/token`, {
          method: 'POST',
          headers: {
            'content-type': 'application/x-www-form-urlencoded',
            authorization: `Basic ${btoa(`${o.clientId}:${o.clientSecret}`)}`,
          },
          body: 'grant_type=client_credentials',
        })
        if (!res.ok) throw await errorFrom(res)
        const t = (await res.json()) as { access_token: string; expires_in: number }
        cached = { token: t.access_token, until: Date.now() + (t.expires_in - 60) * 1000 }
        return t.access_token
      } finally {
        inflight = null
      }
    })()
    return inflight
  }
}

// --- browser sign-in (product dashboards and apps) -------------------------------------------

export interface Tokens {
  access_token: string
  id_token?: string
  refresh_token?: string
  token_type: string
  /** Seconds. */
  expires_in: number
  scope?: string
  /** When the access token expires (milliseconds since the epoch), worked out on receipt. */
  expires_at: number
}

function b64url(bytes: Uint8Array): string {
  let s = ''
  for (const b of bytes) s += String.fromCharCode(b)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

function random(n = 32): string {
  return b64url(crypto.getRandomValues(new Uint8Array(n)))
}

async function challengeOf(verifier: string): Promise<string> {
  return b64url(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier))))
}

/** The claims of a JWT, unchecked (check tokens on the server with `verifyToken`). */
export function decodeJwt<T = Record<string, unknown>>(jwt: string): T {
  const part = jwt.split('.')[1]
  if (!part) throw new Error('not a JWT')
  const b64 = part.replace(/-/g, '+').replace(/_/g, '/')
  const bin = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4))
  return JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)))) as T
}

/**
 * Sign users in to a product with Floor (OpenID Connect, authorization code with PKCE): one
 * Floor account across products.
 *
 * ```ts
 * const auth = new FloorSignIn({ issuer: 'https://app.usefloor.dev', clientId: 'sl-dashboard', redirectUri: location.origin + '/callback' })
 * await auth.signIn()                     // on the sign-in button
 * const tokens = await auth.handleRedirect() // on /callback
 * ```
 */
export class FloorSignIn {
  private readonly issuer: string
  private readonly clientId: string
  private readonly redirectUri: string
  private readonly scope: string
  private readonly storage: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>
  private readonly doFetch: typeof fetch

  constructor(o: {
    issuer: string
    clientId: string
    redirectUri: string
    /** Default `openid profile email offline_access`. */
    scope?: string
    /** Where the pending request waits during the redirect (default sessionStorage). */
    storage?: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>
    fetch?: typeof fetch
  }) {
    this.issuer = o.issuer.replace(/\/+$/, '')
    this.clientId = o.clientId
    this.redirectUri = o.redirectUri
    this.scope = o.scope ?? 'openid profile email offline_access'
    this.storage = o.storage ?? globalThis.sessionStorage
    this.doFetch = o.fetch ?? globalThis.fetch.bind(globalThis)
  }

  private get key() {
    return `floor-signin:${this.clientId}`
  }

  /** The URL to send the browser to; `signIn()` goes there. */
  async authorizeUrl(o: { prompt?: 'login' | 'none'; returnTo?: string } = {}): Promise<string> {
    const verifier = random(48)
    const state = random(16)
    const nonce = random(16)
    this.storage.setItem(this.key, JSON.stringify({ verifier, state, nonce, returnTo: o.returnTo ?? null }))
    const u = new URL(`${this.issuer}/oauth/authorize`)
    u.search = new URLSearchParams({
      client_id: this.clientId,
      redirect_uri: this.redirectUri,
      response_type: 'code',
      scope: this.scope,
      state,
      nonce,
      code_challenge: await challengeOf(verifier),
      code_challenge_method: 'S256',
      ...(o.prompt ? { prompt: o.prompt } : {}),
    }).toString()
    return u.toString()
  }

  async signIn(o: { prompt?: 'login' | 'none'; returnTo?: string } = {}): Promise<void> {
    globalThis.location.assign(await this.authorizeUrl(o))
  }

  /** On the redirect URI: check the answer and swap the code for tokens. */
  async handleRedirect(url: string = globalThis.location.href): Promise<Tokens & { returnTo: string | null }> {
    const q = new URL(url).searchParams
    const saved = this.storage.getItem(this.key)
    this.storage.removeItem(this.key)
    if (q.get('error')) throw new FloorError(400, q.get('error')!, q.get('error_description') ?? q.get('error')!)
    if (!saved) throw new FloorError(400, 'no_request', 'no sign-in was started in this tab')
    const { verifier, state, nonce, returnTo } = JSON.parse(saved) as {
      verifier: string
      state: string
      nonce: string
      returnTo: string | null
    }
    if (q.get('state') !== state) throw new FloorError(400, 'state_mismatch', "the answer doesn't belong to this sign-in")
    const tokens = await this.token({
      grant_type: 'authorization_code',
      code: q.get('code') ?? '',
      redirect_uri: this.redirectUri,
      code_verifier: verifier,
    })
    if (tokens.id_token && decodeJwt<{ nonce?: string }>(tokens.id_token).nonce !== nonce) {
      throw new FloorError(400, 'nonce_mismatch', "the ID token doesn't belong to this sign-in")
    }
    return { ...tokens, returnTo }
  }

  /** A new access token from a refresh token (which is replaced: keep the new one). */
  refresh(refreshToken: string): Promise<Tokens> {
    return this.token({ grant_type: 'refresh_token', refresh_token: refreshToken })
  }

  /**
   * A token source for `new Floor({ token })` that refreshes the access token a minute before
   * it expires (one refresh at a time). `onChange` gets the new tokens to store: the refresh
   * token changes with every refresh.
   *
   * With tokens shared between browser tabs, pass `load` (read what's stored now): a refresh
   * then waits for any other tab's (a Web Lock, where the browser has them) and uses the
   * tokens that tab stored rather than refreshing again, since a refresh token used twice ends
   * the sign-in. When a refresh fails while the access token still works, that token is used.
   */
  tokenSource(
    tokens: Tokens,
    onChange?: (t: Tokens) => void,
    o: { load?: () => Tokens | null | undefined } = {},
  ): () => Promise<string> {
    let current = tokens
    let pending: Promise<Tokens> | null = null
    const due = (t: Tokens) => t.expires_at - Date.now() <= 60_000 && !!t.refresh_token
    const newer = () => {
      const stored = o.load?.()
      if (stored && stored.expires_at > current.expires_at) current = stored
    }
    const refreshOnce = async (): Promise<Tokens> => {
      newer()
      if (!due(current)) return current
      const t = await this.refresh(current.refresh_token!)
      current = t
      onChange?.(t)
      return t
    }
    const locks = (globalThis.navigator as { locks?: { request: (n: string, f: () => Promise<Tokens>) => Promise<Tokens> } } | undefined)?.locks
    return async () => {
      newer()
      if (!due(current)) return current.access_token
      pending ??= (locks && o.load ? locks.request(`floor-refresh:${this.clientId}`, refreshOnce) : refreshOnce()).finally(
        () => {
          pending = null
        },
      )
      try {
        return (await pending).access_token
      } catch (e) {
        // Floor unreachable for a moment: the token in hand still has its last minute.
        if (current.expires_at > Date.now()) return current.access_token
        throw e
      }
    }
  }

  /** End Floor's session in this browser too: send the browser here. */
  logoutUrl(o: { returnTo?: string } = {}): string {
    const u = new URL(`${this.issuer}/oauth/logout`)
    if (o.returnTo) u.searchParams.set('post_logout_redirect_uri', o.returnTo)
    u.searchParams.set('client_id', this.clientId)
    return u.toString()
  }

  private async token(fields: Record<string, string>): Promise<Tokens> {
    const res = await this.doFetch(`${this.issuer}/oauth/token`, {
      method: 'POST',
      headers: { 'content-type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({ ...fields, client_id: this.clientId }).toString(),
    })
    if (!res.ok) throw await errorFrom(res)
    const t = (await res.json()) as Omit<Tokens, 'expires_at'>
    return { ...t, expires_at: Date.now() + t.expires_in * 1000 }
  }
}

// --- checking tokens (product backends) ------------------------------------------------------

export interface AccessClaims {
  iss: string
  /** The user's id (a UUID), or `client:<id>` for a service token. */
  sub: string
  aud: string
  exp: number
  iat: number
  /** The project (product) the token is for. */
  project: string
  token_use: 'access' | 'service' | string
  roles?: string[]
  email?: string
  /** They showed that the email is theirs, by a code or a link sent there. */
  email_verified?: boolean
  phone?: string | null
  phone_number_verified?: boolean
  name?: string
  /** The active organization's slug (with organizations off, the person's `org`). */
  org?: string | null
  /** The active organization's id: what a multi-tenant backend keeps its rows under. */
  org_id?: string
  /** The person's role in the active organization, and everything it allows there. */
  org_role?: string
  org_permissions?: string[]
  /** `choose_org`: the project requires an organization and the person has none active. */
  pending?: 'choose_org' | string
  scope?: string
  client_id?: string
  [k: string]: unknown
}

interface Jwk extends JsonWebKey {
  kid?: string
}

const keyCache = new Map<string, { at: number; keys: Map<string, CryptoKey> }>()

/** A forced refetch (an unknown `kid`) at most this often, so made-up kids can't hammer Floor. */
const REFETCH_EVERY_MS = 60_000

async function keysOf(issuer: string, doFetch: typeof fetch, force = false): Promise<Map<string, CryptoKey>> {
  const hit = keyCache.get(issuer)
  if (hit && Date.now() - hit.at < (force ? REFETCH_EVERY_MS : 3600_000)) return hit.keys
  const res = await doFetch(`${issuer}/.well-known/jwks.json`)
  if (!res.ok) throw await errorFrom(res)
  const { keys } = (await res.json()) as { keys: Jwk[] }
  const out = new Map<string, CryptoKey>()
  for (const k of keys) {
    if (k.kty !== 'EC' || k.crv !== 'P-256' || !k.kid) continue
    out.set(k.kid, await crypto.subtle.importKey('jwk', k, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']))
  }
  keyCache.set(issuer, { at: Date.now(), keys: out })
  return out
}

/**
 * Check a Floor access token on a product's server (ES256, against Floor's JWKS, cached for an
 * hour) and return its claims. Checks the issuer, expiry, what the token is for (`uses`, by
 * default user access tokens only) and, if given, the project and audience.
 */
export async function verifyToken(
  token: string,
  o: {
    issuer: string
    project?: string
    audience?: string
    /** Which `token_use` to accept: `['access']` by default; add `'service'` for backends. */
    uses?: string[]
    fetch?: typeof fetch
    leewaySecs?: number
  },
): Promise<AccessClaims> {
  const issuer = o.issuer.replace(/\/+$/, '')
  const doFetch = o.fetch ?? globalThis.fetch.bind(globalThis)
  const [h, p, s] = token.split('.')
  if (!h || !p || !s) throw new FloorError(401, 'invalid_token', 'not a JWT')
  const header = decodeJwt<{ alg?: string; kid?: string }>(`x.${h}.x`)
  if (header.alg !== 'ES256' || !header.kid) throw new FloorError(401, 'invalid_token', 'not a Floor token (ES256)')
  let keys = await keysOf(issuer, doFetch)
  // A key rotated in since the cache filled: look again once.
  if (!keys.has(header.kid)) keys = await keysOf(issuer, doFetch, true)
  const key = keys.get(header.kid)
  if (!key) throw new FloorError(401, 'invalid_token', 'signed with a key Floor no longer publishes')
  const sig = Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4)), (c) =>
    c.charCodeAt(0),
  )
  const ok = await crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, key, sig, new TextEncoder().encode(`${h}.${p}`))
  if (!ok) throw new FloorError(401, 'invalid_token', 'bad signature')
  const claims = decodeJwt<AccessClaims>(token)
  const now = Math.floor(Date.now() / 1000)
  const leeway = o.leewaySecs ?? 30
  if (claims.iss !== issuer) throw new FloorError(401, 'invalid_token', `issued by ${claims.iss}, not ${issuer}`)
  if (typeof claims.exp !== 'number' || claims.exp + leeway < now) throw new FloorError(401, 'invalid_token', 'expired')
  // Floor signs other tokens with the same keys (ID tokens, deploy tokens): only these count.
  const uses = o.uses ?? ['access']
  if (!uses.includes(claims.token_use)) {
    throw new FloorError(401, 'invalid_token', `a ${String(claims.token_use ?? 'non-access')} token, not ${uses.join(' or ')}`)
  }
  if (o.project && claims.project !== o.project) {
    throw new FloorError(403, 'wrong_project', `this token is for ${claims.project}, not ${o.project}`)
  }
  if (o.audience && claims.aud !== o.audience) throw new FloorError(401, 'invalid_token', 'issued to another client')
  return claims
}
