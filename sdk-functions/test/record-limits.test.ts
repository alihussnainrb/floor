// Limits on records: `{ user: 'own' }` in permissions.ts. The same cases as the Rust framework's
// (crates/floor/tests/record_limits.rs).
import { describe, expect, test } from 'bun:test'
import { channel, createApp, permissions, route, type AppParts, type PermissionMap, type RouteDef } from '../src/index'
import { testApp, type TokenClaims } from '../src/testing'

const VEHICLES = [
  { id: 1, owner: 'imran', group: 'north' },
  { id: 2, owner: 'hira', group: 'south' },
  { id: 3, owner: 'sana', group: 'south' },
  { id: 4, owner: 'hira', group: null },
]
const keys = (v: (typeof VEHICLES)[number]) => ({ own: v.owner, group: v.group ?? '' })

/** Who the app's own limit was worked out for. */
const asked: string[] = []
const who = permissions(
  {
    'vehicles:read': ['admin', 'guard', { user: 'own', 'group-admin': ['own', 'group'] }],
    'vehicles:edit': ['admin', { user: 'own' }, { 'group-admin': 'group' }],
    'gates:open': ['admin', 'guard'],
  },
  {
    group: async (cx) => {
      asked.push(cx.user().sub)
      // An empty key never matches, not even a record without a group.
      return cx.user().sub === 'sana' ? ['north', ''] : []
    },
  },
)

const list = route({ can: 'vehicles:read' }, (c, _cx, limit) => c.json(VEHICLES.filter((v) => limit.allows(keys(v))).map((v) => v.id)))
const edit = route({ can: 'vehicles:edit' }, (c, _cx, limit) => {
  limit.check(keys(VEHICLES[Number(c.req.param('id')) - 1]!))
  return c.body(null, 204)
})
/** What a signedIn route asks for itself. */
const mine = route({ signedIn: true }, async (c, cx) => {
  const l = await cx.limit('vehicles:edit')
  let required = true
  try {
    cx.require('vehicles:edit')
  } catch {
    required = false
  }
  return c.json({ all: l.all(), own: l.keys('own'), group: l.keys('group'), can: cx.can('vehicles:edit'), require: required })
})
const open = route({ can: 'gates:open' }, (c) => c.body(null, 204))

const parts = (more: { method: string; path: string; def: RouteDef }[] = []): AppParts => ({
  permissions: who,
  routes: [
    { method: 'GET', path: '/api/vehicles', def: list },
    { method: 'PATCH', path: '/api/vehicles/{id}', def: edit },
    { method: 'GET', path: '/api/mine', def: mine },
    { method: 'POST', path: '/api/open', def: open },
    ...more,
  ],
})

describe('a role with a limit', () => {
  const callers: [string, TokenClaims, number[], number[]][] = [
    ['admin', { sub: 'ayesha', roles: ['admin'] }, [1, 2, 3, 4], [1, 2, 3, 4]],
    ['guard', { sub: 'bilal', roles: ['guard'] }, [1, 2, 3, 4], []],
    ['user', { sub: 'imran', roles: ['user'] }, [1], [1]],
    // Their own and their group's; editing, only their group's.
    ['group-admin', { sub: 'sana', roles: ['group-admin'] }, [1, 3], [1]],
    ['groupless', { sub: 'omar', roles: ['group-admin'] }, [], []],
    // The wider role wins.
    ['both', { sub: 'imran', roles: ['user', 'admin'] }, [1, 2, 3, 4], [1, 2, 3, 4]],
    // Two limits: inside either.
    ['two limits', { sub: 'sana', roles: ['user', 'group-admin'] }, [1, 3], [1, 3]],
  ]
  test.each(callers)('%s reaches only its records', async (_name, claims, reads, edits) => {
    const as = (await testApp(createApp(parts()))).as(claims)
    const res = await as.get('/api/vehicles')
    expect(res.status).toBe(200)
    expect(await res.json()).toEqual(reads)
    const statuses = await Promise.all(VEHICLES.map(async (v) => (await as.patch(`/api/vehicles/${v.id}`, {})).status))
    expect(statuses).toEqual(VEHICLES.map((v) => (edits.includes(v.id) ? 204 : 403)))
  })

  test('never counts as having it in full, and says which keys it has', async () => {
    const t = await testApp(createApp(parts()))
    asked.length = 0
    const res = await t.as({ sub: 'imran', roles: ['user'] }).get('/api/mine')
    expect(await res.json()).toEqual({ all: false, own: ['imran'], group: [], can: false, require: false })
    // The app's function runs only for a role that has that limit.
    expect(asked).toEqual([])
    expect(await (await t.as({ sub: 'sana', roles: ['group-admin'] }).get('/api/mine')).json()).toMatchObject({ own: [], group: ['north'] })
    expect(asked).toEqual(['sana'])
  })

  test("an organization's role that has it has it in full; nobody is 401, a role without it 403", async () => {
    const t = await testApp(createApp(parts()))
    const org = t.as({ sub: 'm', org: 'acme', orgPermissions: ['vehicles:edit'] })
    expect(await (await org.get('/api/mine')).json()).toMatchObject({ all: true, can: true })
    expect((await t.get('/api/vehicles')).status).toBe(401)
    const visitor = t.as({ roles: ['visitor'] })
    expect((await visitor.get('/api/vehicles')).status).toBe(403)
    expect((await visitor.get('/api/mine')).status).toBe(403)
    // Another limit's record key, or none, lets nobody in.
    const numbers = createApp({
      permissions: who,
      routes: [{ method: 'GET', path: '/x', def: route({ can: 'vehicles:edit' }, (c, _cx, l) => c.json([l.allows({}), l.allows({ group: 'imran' }), l.allows({ own: null })])) }],
    })
    expect(await (await (await testApp(numbers)).as({ sub: 'imran', roles: ['user'] }).get('/x')).json()).toEqual([false, false, false])
  })
})

describe('an app that forgets the limit does not start', () => {
  test('a handler that does not take it', () => {
    const def = route({ can: 'vehicles:edit' }, (c) => c.body(null, 204))
    expect(() => createApp(parts([{ method: 'DELETE', path: '/api/vehicles/{id}', def }]))).toThrow(
      '/api/vehicles/{id}: DELETE needs "vehicles:edit", which some roles have only on certain records: take the limit',
    )
  })

  test('a limit with nothing to limit', () => {
    const def = route({ signedIn: true }, (c, _cx, limit) => c.json(limit.all()))
    expect(() => createApp(parts([{ method: 'GET', path: '/api/all', def }]))).toThrow("takes a limit, which needs { can: '...' }")
  })

  test('a channel, where everyone hears everything', () => {
    expect(() => createApp({ ...parts(), channels: [channel('vehicles', { permission: 'vehicles:read' })] })).toThrow("a channel can't be limited")
  })

  test('a limit nobody defined, or a map that says nothing', () => {
    expect(() => permissions({ 'vehicles:read': [{ user: 'site' }] })).toThrow('limits user to "site", but nothing says what that is')
    expect(() => permissions({ 'vehicles:read': [{ user: [] }] })).toThrow('say which limit user has')
    expect(() => permissions({ 'vehicles:read': 'admin' } as unknown as PermissionMap)).toThrow('a list of roles')
    // A plain map is checked the same way.
    expect(() => createApp({ permissions: { 'vehicles:read': [{ user: 'site' }] } })).toThrow('nothing says what that is')
  })
})

test('the manifest says who is limited, and only then', () => {
  expect(createApp(parts()).manifest('dist/server.js').permissions).toEqual({
    'vehicles:read': { roles: ['admin', 'guard'], limited: { user: ['own'], 'group-admin': ['own', 'group'] } },
    'vehicles:edit': { roles: ['admin'], limited: { user: ['own'], 'group-admin': ['group'] } },
    'gates:open': { roles: ['admin', 'guard'] },
  })
})

test('an organization role is named in the manifest', () => {
  const app = createApp({ permissions: { 'gates:open': ['admin', 'org:guard'], 'gates:read': ['org:guard'] } })
  expect(app.manifest('dist/server.js').permissions).toEqual({
    'gates:open': { roles: ['admin'], org_roles: ['guard'] },
    'gates:read': { roles: [], org_roles: ['guard'] },
  })
  expect(() => permissions({ 'gates:open': [{ 'org:guard': 'own' }] })).toThrow("org:guard is an organization role, which can't have a limit")
})
