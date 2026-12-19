// Event signatures: the same scheme as Floor's webhooks. `floor-signature: t=<unix>,v1=<hex>`,
// where v1 is HMAC-SHA256 over `<t>.<raw body>` with the deployment's event secret. While a
// secret rotates, Floor sends one v1 per secret; any match is enough.

const enc = new TextEncoder()

export class SignatureError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'SignatureError'
  }
}

function hex(bytes: ArrayBuffer): string {
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, '0')).join('')
}

function sameText(a: string, b: string): boolean {
  if (a.length !== b.length) return false
  let diff = 0
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i)
  return diff === 0
}

async function mac(secret: string, t: number, body: string): Promise<string> {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign'])
  return hex(await crypto.subtle.sign('HMAC', key, enc.encode(`${t}.${body}`)))
}

/** The `floor-signature` value Floor sends for `body` at unix time `t`. */
export async function signEvent(secret: string, t: number, body: string): Promise<string> {
  return `t=${t},v1=${await mac(secret, t, body)}`
}

/**
 * Checks a `floor-signature` header against the raw body. Throws [`SignatureError`] when it's
 * missing, malformed, older than `toleranceSecs` (default 300) or signed with another secret.
 */
export async function verifyEvent(
  secret: string,
  header: string | null | undefined,
  rawBody: string,
  o: { toleranceSecs?: number; now?: number } = {},
): Promise<void> {
  if (!secret) throw new SignatureError('FLOOR_EVENT_SECRET is not set: refusing unsigned events')
  if (!header) throw new SignatureError('no floor-signature header')
  let t = NaN
  const sigs: string[] = []
  for (const part of header.split(',')) {
    const i = part.indexOf('=')
    if (i <= 0) continue
    const k = part.slice(0, i).trim()
    const v = part.slice(i + 1).trim()
    if (k === 't') t = Number(v)
    else if (k === 'v1') sigs.push(v)
  }
  if (!Number.isInteger(t)) throw new SignatureError('the signature has no timestamp')
  const now = o.now ?? Math.floor(Date.now() / 1000)
  if (Math.abs(now - t) > (o.toleranceSecs ?? 300)) {
    throw new SignatureError('the signature is too old (or the clocks disagree): refusing a possible replay')
  }
  if (sigs.length === 0) throw new SignatureError('the signature has no v1')
  const want = await mac(secret, t, rawBody)
  if (!sigs.some((s) => sameText(s, want))) throw new SignatureError('the signature does not match')
}
