// Event signatures: `floor-signature: t=<unix>,v1=<hex>`, where v1 is HMAC-SHA256 with the
// deployment's event secret over the time, the event's id, handler, type and attempt, and the raw
// body, one per line. All of them are signed so that a captured event can't be sent again as a new
// one (another id would pass a handler's "have I seen this" check) or to another handler. While a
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

/** An event as it's signed. */
export interface SignedEvent {
  /** `floor-event-id`. */
  id: string
  /** The handler, `<name>` in `/_floor/events/<name>`. */
  name: string
  /** `floor-event-type`. */
  type: string
  /** `floor-attempt`, as it's sent. */
  attempt: string | number
  /** The raw body. */
  body: string
}

async function mac(secret: string, t: number, e: SignedEvent): Promise<string> {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign'])
  return hex(await crypto.subtle.sign('HMAC', key, enc.encode([t, e.id, e.name, e.type, e.attempt, e.body].join('\n'))))
}

/** The `floor-signature` value Floor sends for `e` at unix time `t`. */
export async function signEvent(secret: string, t: number, e: SignedEvent): Promise<string> {
  return `t=${t},v1=${await mac(secret, t, e)}`
}

/**
 * Checks a `floor-signature` header against the event it came with. Throws [`SignatureError`] when it's
 * missing, malformed, older than `toleranceSecs` (default 300) or signed with another secret.
 */
export async function verifyEvent(
  secret: string,
  header: string | null | undefined,
  e: SignedEvent,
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
  const want = await mac(secret, t, e)
  if (!sigs.some((s) => sameText(s, want))) throw new SignatureError('the signature does not match')
}
