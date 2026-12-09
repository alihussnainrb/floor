import type { ConsoleConfig } from '@/lib/api'

/**
 * Where this Floor's console runs: the customer console at `public_url` and, on Floor's
 * hosted service, the admin panel on a host of its own (`admin_url`). Read once at boot from
 * `/v1/console` and kept here, so the host gate and the pages can ask synchronously.
 */
let config: ConsoleConfig = { public_url: window.location.origin, admin_url: null, hosted: false }

/** Remembers what floord said. Called by the host gate; the same answer changes nothing. */
export function setConsoleConfig(c: ConsoleConfig) {
  config = c
}

/** The origin customers and products use. */
export function appOrigin(): string {
  return originOf(config.public_url) ?? window.location.origin
}

/** The admin panel's origin, when it has one: null on a self-hosted Floor. */
export function adminOrigin(): string | null {
  return config.admin_url ? originOf(config.admin_url) : null
}

/** Whether this page is on the admin panel's host. */
export function onAdminHost(): boolean {
  const a = adminOrigin()
  return a !== null && window.location.origin === a
}

function originOf(url: string): string | null {
  try {
    return new URL(url).origin
  } catch {
    return null
  }
}
