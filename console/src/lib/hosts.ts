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

/** The address Floor gives the project `slug`, when this Floor has a domain for projects. */
export function projectAddress(slug: string): string | null {
  return config.projects_domain ? `${slug}.${config.projects_domain}` : null
}

/** The addresses a new environment `name` of a project starts with: one for each of the project's, and Floor's. */
export function environmentAddresses(project: { slug: string; hostnames: string[] }, name: string): string[] {
  const floors = projectAddress(project.slug)
  const own = projectAddress(`${project.slug}-${name}`)
  return [...(own ? [own] : []), ...project.hostnames.filter((h) => h !== floors).map((h) => `${name}.${h}`)]
}

function originOf(url: string): string | null {
  try {
    return new URL(url).origin
  } catch {
    return null
  }
}
