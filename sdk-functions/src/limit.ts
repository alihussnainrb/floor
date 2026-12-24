// Limits on records: `{ user: 'own' }` in permissions.ts lets a role do something only to its own
// records. A route's handler takes the caller's Limit and applies it to what it reads and writes.

import type { Caller } from './access.js'
import type { Cx } from './cx.js'
import { forbidden } from './errors.js'

/** The keys the caller has in one limit: the ids of their groups, say. An empty one never matches. */
export type LimitKeys = (cx: Cx) => string[] | Promise<string[]>

/** Who may do what: `permissions({ ... })` makes it. */
export interface Permissions {
  readonly kind: 'permissions'
  readonly grants: ReadonlyMap<string, Grants>
  readonly limits: ReadonlyMap<string, LimitKeys>
}

/** Who has one permission. */
export interface Grants {
  /** On every record. */
  roles: string[]
  /** By role: only on records inside one of these limits. */
  limited: Map<string, string[]>
  /** Organization roles (`'org:technician'`). Floor gives it to them when this goes live. */
  orgRoles: string[]
}

/** Who or what a record belongs to, by limit: `{ own: vehicle.owner_id, group: vehicle.group_id }`. */
export type RecordKeys = Record<string, string | number | bigint | null | undefined>

/**
 * Which records the caller may use a permission on: all of them, or those inside the limits
 * permissions.ts gives their role. A route with `can` gets it as its handler's third argument;
 * elsewhere it's `cx.limit(permission)`.
 */
export class Limit {
  constructor(
    private readonly permission: string,
    /** Undefined: every record. */
    private readonly mine: ReadonlyMap<string, string[]> | undefined,
  ) {}

  /** Whether the caller may use it on every record. */
  all(): boolean {
    return this.mine === undefined
  }

  /**
   * The caller's keys in one limit, for a query; none when it isn't one of theirs. Every limit
   * goes beside `all()`, so nobody sees more than they may:
   *
   * ```ts
   * cx.db`select * from vehicles where ${limit.all()}
   *   or owner_id::text in (select jsonb_array_elements_text(${limit.keys('own')}::jsonb))`
   * ```
   */
  keys(limit: string): string[] {
    return [...(this.mine?.get(limit) ?? [])]
  }

  /** Whether the caller may use it on the record with these keys: it's inside any of their limits. */
  allows(record: RecordKeys): boolean {
    if (!this.mine) return true
    for (const [limit, mine] of this.mine) {
      const key = Object.hasOwn(record, limit) ? record[limit] : undefined
      if (key !== undefined && key !== null && key !== '' && mine.includes(String(key))) return true
    }
    return false
  }

  /** A 403 unless the caller may use it on the record with these keys. */
  check(record: RecordKeys): void {
    if (!this.allows(record)) throw forbidden(`this one is outside your ${this.permission} permission`)
  }
}

/** Whether `caller` may `perm` on every record: a project role of theirs has it in full, or their role in the active organization has it. */
export function allows(p: Permissions, caller: Caller | undefined, perm: string): boolean {
  if (!caller) return false
  const roles = p.grants.get(perm)?.roles ?? []
  return caller.roles.some((r) => roles.includes(r)) || caller.orgPermissions.includes(perm)
}

/** The limits `caller` has `perm` inside of: none when they don't have it, or have it in full. */
export function limitsOf(p: Permissions, caller: Caller | undefined, perm: string): string[] {
  if (!caller || allows(p, caller, perm)) return []
  const limited = p.grants.get(perm)?.limited
  return [...new Set(caller.roles.flatMap((r) => limited?.get(r) ?? []))]
}

/** Whether some role has `perm` only inside a limit. */
export function isLimited(p: Permissions, perm: string): boolean {
  return (p.grants.get(perm)?.limited.size ?? 0) > 0
}

export async function limitFor(p: Permissions, caller: Caller, perm: string, cx: Cx): Promise<Limit> {
  if (allows(p, caller, perm)) return new Limit(perm, undefined)
  const names = limitsOf(p, caller, perm)
  if (names.length === 0) throw forbidden(`you may not ${perm}`)
  const mine = new Map<string, string[]>()
  for (const name of names) {
    const keys = p.limits.get(name)
    if (!keys && name !== 'own') throw new Error(`permissions.ts doesn't say what the limit "${name}" is`)
    const all = keys ? await keys(cx) : [caller.sub]
    mine.set(name, all.map(String).filter((k) => k !== ''))
  }
  return new Limit(perm, mine)
}
