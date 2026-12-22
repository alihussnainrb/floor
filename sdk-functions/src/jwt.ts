// Callers' tokens, checked offline: Floor signs them with ES256, and the instance starts with the
// public keys in FLOOR_JWKS. No call to Floor per request; the keys are read again when a token
// names one that isn't known (they were rotated) and every ten minutes (one was withdrawn).

import { forbidden, unauthorized } from './errors.js'

export interface Claims {
  iss?: string
  sub: string
  aud?: string
  exp: number
  iat?: number
  project?: string
  token_use?: string
  roles?: string[]
  email?: string | null
  email_verified?: boolean
  phone?: string | null
  phone_number_verified?: boolean
  name?: string | null
  org?: string | null
  org_id?: string | null
  org_role?: string | null
  org_permissions?: string[]
  hardware_id?: string
  [k: string]: unknown
}

interface Jwk extends JsonWebKey {
  kid?: string
}

function b64url(s: string): Uint8Array<ArrayBuffer> {
  const b = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4))
  return Uint8Array.from(b, (c) => c.charCodeAt(0))
}

function part<T>(s: string): T {
  return JSON.parse(new TextDecoder().decode(b64url(s))) as T
}

type KeySet = { keys: Jwk[] }

async function importKeys(set: KeySet): Promise<Map<string, CryptoKey>> {
  const out = new Map<string, CryptoKey>()
  for (const k of set.keys ?? []) {
    if (k.kty !== 'EC' || k.crv !== 'P-256' || !k.kid) continue
    const { kid, ...jwk } = k
    out.set(kid, await crypto.subtle.importKey('jwk', jwk, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']))
  }
  return out
}

/** At most one read per this long for unknown keys: anyone can send a token that names one. */
const REREAD_EVERY = 10_000
const REFRESH_EVERY = 10 * 60_000

export interface TokenVerifierOptions {
  /** `iss` tokens must carry. */
  issuer: string
  /** The project tokens must be for. Floor signs every project's tokens with the same keys, so this is what tells them apart. */
  project: string
  leewaySecs?: number
  /** Reads the current keys from Floor. */
  refresh?: () => Promise<KeySet | null>
}

export class TokenVerifier {
  private keys: Promise<Map<string, CryptoKey>>
  private readAt = Date.now()
  private askedAt = 0
  private reading: Promise<void> | undefined

  constructor(
    jwks: KeySet | string,
    private o: TokenVerifierOptions,
  ) {
    if (!o.project || !o.issuer) throw new Error('checking tokens needs the project and the issuer')
    this.keys = importKeys(typeof jwks === 'string' ? (JSON.parse(jwks) as KeySet) : jwks)
  }

  /** Reads the keys again; if that fails, those it has stay. */
  private reread(): Promise<void> {
    const refresh = this.o.refresh
    if (!refresh) return Promise.resolve()
    this.reading ??= (async () => {
      this.askedAt = Date.now()
      try {
        const set = await refresh()
        if (set?.keys?.length) {
          const keys = await importKeys(set)
          this.keys = Promise.resolve(keys)
          this.readAt = Date.now()
        }
      } catch (e) {
        console.error(`[floor] reading Floor's token keys failed: ${(e as Error).message}`)
      } finally {
        this.reading = undefined
      }
    })()
    return this.reading
  }

  private async key(kid: string): Promise<CryptoKey | undefined> {
    const now = Date.now()
    if (now - this.readAt > REFRESH_EVERY && now - this.askedAt > REREAD_EVERY) void this.reread()
    const known = (await this.keys).get(kid)
    if (known) return known
    if (this.reading || now - this.askedAt > REREAD_EVERY) await this.reread()
    return (await this.keys).get(kid)
  }

  /** The token's claims, or a 401 (bad, expired, not a kind in `uses`) or 403 (another project). */
  async verify(token: string, uses: string[]): Promise<Claims> {
    const [h, p, s] = token.split('.')
    if (!h || !p || !s) throw unauthorized('not a JWT')
    let header: { alg?: string; kid?: string }
    let claims: Claims
    try {
      header = part(h)
      claims = part(p)
    } catch {
      throw unauthorized('not a JWT')
    }
    if (header.alg !== 'ES256' || !header.kid) throw unauthorized('not a Floor token (ES256)')
    const key = await this.key(header.kid)
    if (!key) throw unauthorized('signed with a key this project does not use')
    const ok = await crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, key, b64url(s), new TextEncoder().encode(`${h}.${p}`))
    if (!ok) throw unauthorized('bad signature')
    const now = Math.floor(Date.now() / 1000)
    if (typeof claims.exp !== 'number' || claims.exp + (this.o.leewaySecs ?? 30) < now) throw unauthorized('expired')
    if (claims.iss !== this.o.issuer) throw unauthorized(`issued by ${claims.iss}, not ${this.o.issuer}`)
    if (!uses.includes(String(claims.token_use))) {
      throw unauthorized(`a ${String(claims.token_use ?? 'non-access')} token is not accepted here`)
    }
    if (claims.project !== this.o.project) {
      throw forbidden(`this token is for ${String(claims.project)}, not ${this.o.project}`)
    }
    return claims
  }
}
