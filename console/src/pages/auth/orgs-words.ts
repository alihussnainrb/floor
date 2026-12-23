import type { AuthOrgNoun, AuthOrgSettings, AuthRole, AuthRoleDiff } from '@/lib/api'

/** What the project calls an organization, in the forms a page needs. */
export function nounOf(s: AuthOrgSettings | undefined | null) {
  const n: AuthOrgNoun = s?.noun ?? 'organization'
  const plural = n === 'company' ? 'companies' : `${n}s`
  const cap = (w: string) => w[0].toUpperCase() + w.slice(1)
  const a = n === 'organization' ? 'an organization' : `a ${n}`
  return { one: n, many: plural, One: cap(n), Many: cap(plural), a, A: cap(a) }
}

/** `"read"` from `"devices:read"`, and the feature from it. */
export function splitPermission(key: string) {
  const i = key.lastIndexOf(':')
  return { feature: key.slice(0, i), action: key.slice(i + 1) }
}

/** What each of Floor's own permissions lets a member do. */
export const SYSTEM_PERMISSIONS: { key: string; title: string }[] = [
  { key: 'sys:profile:manage', title: 'Manage the organization' },
  { key: 'sys:profile:delete', title: 'Delete the organization' },
  { key: 'sys:members:read', title: 'See members' },
  { key: 'sys:members:manage', title: 'Manage members and invitations' },
  { key: 'sys:domains:read', title: 'See domains' },
  { key: 'sys:domains:manage', title: 'Manage domains' },
]

/** How someone joined, in words, when it's worth saying. */
export function joinedBy(j: string) {
  if (j === 'domain') return 'via domain'
  if (j === 'invited') return 'invited'
  if (j === 'moved') return 'moved over'
  return null
}

/** What saving `draft` would give and take, before it does. */
export function diffOf(role: AuthRole, draft: string[]): AuthRoleDiff {
  return {
    role: role.key,
    gained: draft.filter((p) => !role.permissions.includes(p)).sort(),
    lost: role.permissions.filter((p) => !draft.includes(p)).sort(),
    people: role.members,
  }
}
