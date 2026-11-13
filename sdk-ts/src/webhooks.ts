import type { WebhookEvent } from './types.js'

/** Why a webhook was refused. */
export class WebhookError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'WebhookError'
  }
}

const enc = new TextEncoder()

function hex(bytes: ArrayBuffer): string {
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, '0')).join('')
}

/** Equal strings, compared without stopping at the first difference. */
function sameText(a: string, b: string): boolean {
  if (a.length !== b.length) return false
  let diff = 0
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i)
  return diff === 0
}

/** `Floor-Signature`'s value for `body` at time `t` (what Floor sends). */
export async function signWebhook(secret: string, t: number, body: string): Promise<string> {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign'])
  const mac = await crypto.subtle.sign('HMAC', key, enc.encode(`${t}.${body}`))
  return `t=${t},v1=${hex(mac)}`
}

/**
 * Check a webhook from Floor and return its event. Pass the endpoint's secret (`whsec_…`), the
 * `Floor-Signature` header and the raw body exactly as received (before any JSON parsing).
 * Throws [`WebhookError`] for a wrong or stale signature.
 *
 * ```ts
 * const event = await verifyWebhook(process.env.FLOOR_WEBHOOK_SECRET!, req.headers.get('floor-signature'), await req.text())
 * ```
 */
export async function verifyWebhook<D = Record<string, unknown>>(
  secret: string,
  header: string | null | undefined,
  rawBody: string,
  o: { toleranceSecs?: number; now?: number } = {},
): Promise<WebhookEvent<D>> {
  if (!header) throw new WebhookError('no Floor-Signature header')
  const parts = new Map<string, string[]>()
  for (const p of header.split(',')) {
    const i = p.indexOf('=')
    if (i > 0) {
      const k = p.slice(0, i).trim()
      parts.set(k, [...(parts.get(k) ?? []), p.slice(i + 1).trim()])
    }
  }
  const t = Number(parts.get('t')?.[0])
  if (!Number.isInteger(t)) throw new WebhookError('the signature has no timestamp')
  const now = o.now ?? Math.floor(Date.now() / 1000)
  if (Math.abs(now - t) > (o.toleranceSecs ?? 300)) {
    throw new WebhookError('the signature is too old (or the clocks disagree): refusing a possible replay')
  }
  const expected = (await signWebhook(secret, t, rawBody)).split('v1=')[1]
  // During a secret rotation Floor may send more than one v1.
  if (!(parts.get('v1') ?? []).some((v) => sameText(v, expected))) {
    throw new WebhookError("the signature doesn't match: wrong secret, or the body was changed")
  }
  return JSON.parse(rawBody) as WebhookEvent<D>
}
