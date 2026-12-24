import type { AuthOrgNoun, AuthOrgSettings, AuthPermission, AuthRole, AuthRoleChange, AuthRoleDiff, AuthRoles, AuthRolesRelease } from '@/lib/api'
import { shortSha } from '@/components/deploys/shared'
import { formatTime, formatWhen, plural } from '@/lib/utils'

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
    orgs: role.orgs,
  }
}

/** `12 people`. */
export const people = (n: number) => plural(n, 'person', 'people')

/** `Technician and Contractor`, `A, B and C`. */
export function listed(names: string[]) {
  return names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** What a permission lets someone do, in words; null when the project gave it none. */
export function permissionTitle(p: AuthPermission) {
  return SYSTEM_PERMISSIONS.find((s) => s.key === p.key)?.title ?? (p.name || null)
}

/** The project's permissions by feature, then Floor's own. */
export function permissionGroups(permissions: AuthPermission[]) {
  const features = new Map<string, AuthPermission[]>()
  for (const p of permissions) {
    if (p.system) continue
    const { feature } = splitPermission(p.key)
    features.set(feature, [...(features.get(feature) ?? []), p])
  }
  const groups = [...features].map(([feature, list]) => ({ feature: feature as string | null, permissions: list }))
  const system = SYSTEM_PERMISSIONS.flatMap((s) => permissions.find((p) => p.key === s.key) ?? [])
  return system.length > 0 ? [...groups, { feature: null, permissions: system }] : groups
}

/** The permissions the creator role always keeps, so someone can run each organization. */
export const CREATOR_KEEPS = ['sys:members:manage', 'sys:members:read', 'sys:profile:delete']

/** Whether a permission matches what's typed in a search field. */
export function matches(p: AuthPermission, q: string) {
  const w = q.trim().toLowerCase()
  return !w || p.key.includes(w) || (permissionTitle(p) ?? '').toLowerCase().includes(w)
}

/** Who made a change, and from where, out of the actor floord records. */
export function actorOf(actor: string): { name: string; from: string } {
  if (actor === 'admin token') return { name: 'Admin token', from: 'API' }
  const token = / \(token [0-9a-f]+\)$/
  const name = actor.replace(/^superuser:/, '').replace(token, '')
  if (token.test(actor)) return { name, from: 'API token' }
  if (actor.startsWith('service ')) return { name: actor.slice(8), from: 'Server key' }
  if (actor.startsWith('github ')) return { name: actor.slice(7), from: 'GitHub' }
  return { name, from: 'Console' }
}

/** `Today 14:10`, `19 Dec 11:20`. */
export function changedAt(iso: string) {
  const w = formatWhen(iso)
  return w.includes(':') ? w : `${w} ${formatTime(iso)}`
}

/** A change in a few words: `Technician and Contractor changed`. */
export function changeTitle(c: AuthRoleChange, nameOf: (key: string) => string) {
  if (c.roles.length === 0 && c.release) return 'Permissions are set in code'
  if (c.permission) return `${c.undo_of ? 'Brought back' : 'Deleted'} ${c.permission}`
  return `${listed(c.roles.map((r) => nameOf(r.role)))} changed`
}

/** How many people a change reached. */
export const reached = (diffs: AuthRoleDiff[]) => diffs.reduce((n, d) => n + d.people, 0)

/** What names a release: its commit, or the release when it came with none. */
export const releaseName = (r: AuthRolesRelease) => shortSha(r.commit) || r.release || r.deployment.slice(0, 8)

/** Who says what organization roles may do, and the release that said it last. */
export function sourceOf(roles: AuthRoles | undefined) {
  const code = roles?.code
  const last = code?.releases.reduce<AuthRolesRelease | undefined>((a, b) => (a && a.at > b.at ? a : b), undefined)
  return { code, last, decides: !!code?.decides, file: last?.file ?? 'permissions.rs' }
}

/** Floor's own permission, which code never says. */
export const isSystem = (key: string) => key.startsWith('sys:')

/** `Billing admin` → `billing-admin`. */
export function keyOf(name: string) {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^[^a-z]+/, '')
    .replace(/-+$/, '')
    .slice(0, 32)
}

/** A permission for a code sample: the shortest, so the line fits beside the page. */
export function samplePermission(keys: string[]) {
  const own = keys.filter((k) => !k.startsWith('sys:'))
  return own.length ? own.reduce((a, b) => (b.length < a.length ? b : a)) : 'devices:read'
}
