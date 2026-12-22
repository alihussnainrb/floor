// Passkeys in the browser: WebAuthn's navigator.credentials, with floord's options and answers
// in base64url (floor_identity::signin).

import { type AdminSignedIn, type LoginResponse, type Passkey, type PasskeyAssertion, api } from '@/lib/api'

const USED = 'floor.passkey.used'

export function passkeysSupported(): boolean {
  return typeof window !== 'undefined' && typeof window.PublicKeyCredential === 'function' && !!navigator.credentials
}

/** Whether this browser signed in with a passkey before (the hint under the button). */
export function usedPasskeyHere(): boolean {
  try {
    return localStorage.getItem(USED) === '1'
  } catch {
    return false
  }
}

function rememberPasskey() {
  try {
    localStorage.setItem(USED, '1')
  } catch {
    // private window: no hint next time
  }
}

function toBytes(b64url: string): ArrayBuffer {
  const b64 = b64url.replace(/-/g, '+').replace(/_/g, '/')
  const raw = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4))
  const out = new Uint8Array(raw.length)
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i)
  return out.buffer
}

function toB64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf)
  let s = ''
  for (const b of bytes) s += String.fromCharCode(b)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/** A browser's refusal, in words: the prompt closed, timed out, or the passkey is there already. */
export function passkeyError(err: unknown): string | null {
  if (!(err instanceof DOMException)) return null
  switch (err.name) {
    case 'NotAllowedError':
    case 'AbortError':
      return 'The passkey prompt was closed or timed out.'
    case 'InvalidStateError':
      return 'This device already has a passkey for your account.'
    case 'SecurityError':
      return "This page's address can't use passkeys (they need a hostname, not an IP address)."
    case 'NotSupportedError':
      return "This device can't make a passkey Floor accepts."
    default:
      return err.message
  }
}

/** Ask the device for any Floor passkey: the signed answer, for floord to check. */
async function assertion(): Promise<PasskeyAssertion> {
  const o = await api.passkeyOptions()
  const cred = (await navigator.credentials.get({
    publicKey: {
      challenge: toBytes(o.challenge),
      rpId: o.rpId,
      timeout: o.timeout,
      userVerification: o.userVerification,
      allowCredentials: o.allowCredentials.map((c) => ({ type: c.type, id: toBytes(c.id) })),
    },
  })) as PublicKeyCredential | null
  if (!cred) throw new DOMException('no passkey', 'NotAllowedError')
  const r = cred.response as AuthenticatorAssertionResponse
  return {
    id: toB64(cred.rawId),
    client_data_json: toB64(r.clientDataJSON),
    authenticator_data: toB64(r.authenticatorData),
    signature: toB64(r.signature),
    user_handle: r.userHandle ? toB64(r.userHandle) : null,
  }
}

/** Ask the device for any Floor passkey, then sign in with it. */
export async function signInWithPasskey(remember: boolean): Promise<LoginResponse> {
  const res = await api.passkeyLogin({ ...(await assertion()), remember })
  rememberPasskey()
  return res
}

/** The admin panel's passkey sign-in, for super users: a passkey is both factors. */
export async function adminSignInWithPasskey(): Promise<AdminSignedIn> {
  const res = await api.adminPasskeySignIn(await assertion())
  rememberPasskey()
  return res
}

/** Make a passkey on this device for the signed-in operator. */
export async function addPasskey(name: string): Promise<Passkey> {
  const o = await api.passkeyCreationOptions()
  const cred = (await navigator.credentials.create({
    publicKey: {
      challenge: toBytes(o.challenge),
      rp: o.rp,
      user: { id: toBytes(o.user.id), name: o.user.name, displayName: o.user.displayName },
      pubKeyCredParams: o.pubKeyCredParams,
      timeout: o.timeout,
      attestation: o.attestation,
      authenticatorSelection: o.authenticatorSelection,
      excludeCredentials: o.excludeCredentials.map((c) => ({
        type: c.type,
        id: toBytes(c.id),
        transports: c.transports as AuthenticatorTransport[] | undefined,
      })),
    },
  })) as PublicKeyCredential | null
  if (!cred) throw new DOMException('no passkey', 'NotAllowedError')
  const r = cred.response as AuthenticatorAttestationResponse
  const made = await api.addPasskey({
    name,
    client_data_json: toB64(r.clientDataJSON),
    attestation_object: toB64(r.attestationObject),
    transports: typeof r.getTransports === 'function' ? r.getTransports() : [],
  })
  rememberPasskey()
  return made
}

/** A name for a passkey made here: the browser and system, e.g. "Chrome on Linux". */
export function deviceName(): string {
  const ua = navigator.userAgent
  const browser = /Edg\//.test(ua)
    ? 'Edge'
    : /Firefox\//.test(ua)
      ? 'Firefox'
      : /Chrome\//.test(ua)
        ? 'Chrome'
        : /Safari\//.test(ua)
          ? 'Safari'
          : 'Browser'
  const system = /iPhone|iPad/.test(ua)
    ? 'iOS'
    : /Android/.test(ua)
      ? 'Android'
      : /Mac OS X/.test(ua)
        ? 'macOS'
        : /Windows/.test(ua)
          ? 'Windows'
          : /Linux/.test(ua)
            ? 'Linux'
            : ''
  return system ? `${browser} on ${system}` : browser
}
