import type { Claims } from './jwt.js'
import { forbidden, unauthorized } from './errors.js'

/** Who may call a route. Every route says; a route without one fails at startup and at build. */
export type Access =
  | { public: true }
  | { signedIn: true }
  | { role: string }
  | { roles: string[] }
  | { can: string }
  | { device: true }

/** Who is calling: a signed-in user, a service client, or a device. */
export interface Caller {
  kind: 'user' | 'service' | 'device'
  /** The user's id, `client:<id>` for a service, `device:<id>` for a device. */
  sub: string
  roles: string[]
  /** Only what someone typed, until `emailVerified`: give nobody rights by it before. */
  email?: string
  /** Whether they showed that `email` is theirs. */
  emailVerified: boolean
  /** Like `email`: see `phoneVerified`. */
  phone?: string
  phoneVerified: boolean
  name?: string
  /** The active organization's slug (for a device: its registry entry's, filled by the framework). */
  org?: string
  orgId?: string
  orgRole?: string
  orgPermissions: string[]
  /** A device's hardware id. */
  device?: string
}

/** Role lists per permission: `{ "visits:read": ["admin", "guard"] }`. */
export type Permissions = Record<string, string[]>

export function callerOf(c: Claims): Caller {
  const kind = c.token_use === 'device' ? 'device' : c.token_use === 'service' ? 'service' : 'user'
  return {
    kind,
    sub: c.sub,
    roles: Array.isArray(c.roles) ? c.roles.filter((r): r is string => typeof r === 'string') : [],
    email: c.email ?? undefined,
    // Tokens from before Floor said so don't have these.
    emailVerified: c.email_verified === true,
    phone: c.phone ?? undefined,
    phoneVerified: c.phone_number_verified === true,
    name: c.name ?? undefined,
    org: c.org ?? undefined,
    orgId: c.org_id ?? undefined,
    orgRole: c.org_role ?? undefined,
    orgPermissions: Array.isArray(c.org_permissions) ? c.org_permissions : [],
    device: kind === 'device' ? c.hardware_id : undefined,
  }
}

/** Whether `caller` may `perm`: one of their project roles is listed for it, or their role in the active organization allows it. */
export function allows(permissions: Permissions, caller: Caller | undefined, perm: string): boolean {
  if (!caller) return false
  const roles = permissions[perm] ?? []
  return caller.roles.some((r) => roles.includes(r)) || caller.orgPermissions.includes(perm)
}

/** The token kinds a route takes, before roles are looked at. */
export function usesFor(a: Access): string[] {
  if ('device' in a) return ['device']
  return ['access', 'service']
}

export function describe(a: Access): Record<string, unknown> {
  return { ...a }
}

/** Throws 401/403 unless `caller` passes `a`. A device token is refused on every non-device route. */
export function check(a: Access, caller: Caller | undefined, permissions: Permissions): void {
  if ('public' in a) return
  if (!caller) throw unauthorized()
  if ('device' in a) {
    if (caller.kind !== 'device') throw forbidden('only devices may call this')
    return
  }
  if (caller.kind === 'device') throw forbidden('a device token is not accepted here')
  if ('signedIn' in a) return
  if ('role' in a) {
    if (!caller.roles.includes(a.role)) throw forbidden(`needs the ${a.role} role`)
    return
  }
  if ('roles' in a) {
    if (!caller.roles.some((r) => a.roles.includes(r))) throw forbidden(`needs one of the roles ${a.roles.join(', ')}`)
    return
  }
  if ('can' in a) {
    if (!allows(permissions, caller, a.can)) throw forbidden(`you may not ${a.can}`)
    return
  }
}

export function validateAccess(a: unknown, where: string): Access {
  const bad = () =>
    new Error(`${where}: say who may call it: { public: true }, { signedIn: true }, { role }, { roles }, { can } or { device: true }`)
  if (!a || typeof a !== 'object') throw bad()
  const o = a as Record<string, unknown>
  const keys = ['public', 'signedIn', 'role', 'roles', 'can', 'device'].filter((k) => k in o)
  if (keys.length !== 1) throw bad()
  const k = keys[0]!
  if ((k === 'public' || k === 'signedIn' || k === 'device') && o[k] !== true) throw bad()
  if ((k === 'role' || k === 'can') && (typeof o[k] !== 'string' || !o[k])) throw bad()
  if (k === 'roles' && (!Array.isArray(o.roles) || o.roles.length === 0 || o.roles.some((r) => typeof r !== 'string'))) throw bad()
  if (k === 'can' && !/^[a-z0-9_.-]+:[a-z0-9_.*-]+$/i.test(String(o.can))) {
    throw new Error(`${where}: a permission is resource:action, not ${String(o.can)}`)
  }
  return a as Access
}
