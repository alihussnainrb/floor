// Callers' tokens, checked offline: Floor signs them with ES256, and the instance gets the
// project's public keys in FLOOR_JWKS. No call to Floor per request.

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
  email?: string
  name?: string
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

export class TokenVerifier {
  private keys: Promise<Map<string, CryptoKey>>

  constructor(
    jwks: { keys: Jwk[] } | string,
    private o: { issuer?: string; project?: string; leewaySecs?: number } = {},
  ) {
    const set = typeof jwks === 'string' ? (JSON.parse(jwks) as { keys: Jwk[] }) : jwks
    this.keys = (async () => {
      const out = new Map<string, CryptoKey>()
      for (const k of set.keys ?? []) {
        if (k.kty !== 'EC' || k.crv !== 'P-256' || !k.kid) continue
        const { kid, ...jwk } = k
        out.set(kid, await crypto.subtle.importKey('jwk', jwk, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']))
      }
      return out
    })()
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
    const key = (await this.keys).get(header.kid)
    if (!key) throw unauthorized('signed with a key this project does not use')
    const ok = await crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, key, b64url(s), new TextEncoder().encode(`${h}.${p}`))
    if (!ok) throw unauthorized('bad signature')
    const now = Math.floor(Date.now() / 1000)
    if (typeof claims.exp !== 'number' || claims.exp + (this.o.leewaySecs ?? 30) < now) throw unauthorized('expired')
    if (this.o.issuer && claims.iss !== this.o.issuer) throw unauthorized(`issued by ${claims.iss}, not ${this.o.issuer}`)
    if (!uses.includes(String(claims.token_use))) {
      throw unauthorized(`a ${String(claims.token_use ?? 'non-access')} token is not accepted here`)
    }
    if (this.o.project && claims.project !== this.o.project) {
      throw forbidden(`this token is for ${String(claims.project)}, not ${this.o.project}`)
    }
    return claims
  }
}
