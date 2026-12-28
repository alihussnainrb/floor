import { useInfiniteQuery, useMutation, useQueries, useQuery, useQueryClient } from '@tanstack/react-query'
import { useLocation, useMatch } from 'react-router'

import { inAdmin } from '@/lib/nav'

import {
  type Approved,
  type TeamRole,
  type RequestStatus,
  type AccountsMode,
  type FeatureStatus,
  type FunctionCallQuery,
  authApi,
  type AuthDomainEnrollment,
  type AuthSettings,
  type CreateAuthOrg,
  type AuthUserFilter,
  type CreateAuthUser,
  type SaveAuthRole,
  type UpdateAuthOrg,
  type PutProvider,
  type RedirectUrl,
  type UpdateAuthUser,
  api,
  type PackageRegistry,
  type CreateEnvironment,
  type CreateRoute,
  type UpdateRoute,
  type Device,
  type DeviceFilter,
  type DevicePageQuery,
  type CreateClaimCodes,
  type CreateClient,
  type BlobRule,
  type CreateDatabase,
  type JobState,
  type PatchConfig,
  type PutIngestRule,
  type SendCommand,
  type PutCron,
  type UpdateDatabase,
  type UpdateDevice,
  type CreateInvite,
  type CreateProject,
  type CreateWebhook,
  type PutTemplate,
  type StartRollout,
  type AuditParams,
  type LogParams,
  type PutAlertRule,
  type CreateCamera,
  type MessageFilter,
  type UpdateCamera,
  type DeliveryStatus,
  type UpdateWebhook,
  type ProjectRole,
  type RoleDef,
  type SetRoleDefs,
  type UpdateProject,
  type UpdateUser,
} from '@/lib/api'

export const keys = {
  ready: ['ready'] as const,
  me: ['me'] as const,
  team: ['team'] as const,
  projects: ['projects'] as const,
  project: (slug: string) => ['projects', slug] as const,
  secrets: (slug: string) => ['projects', slug, 'secrets'] as const,
  roleDefs: (slug: string) => ['projects', slug, 'roles'] as const,
  orgs: ['orgs'] as const,
  accessRequests: (status: string) => ['access-requests', status] as const,
  users: ['users'] as const,
  user: (id: string) => ['users', id] as const,
  sessions: (id: string) => ['users', id, 'sessions'] as const,
  events: (id: string) => ['users', id, 'events'] as const,
  clients: (slug: string) => ['projects', slug, 'clients'] as const,
  devices: ['devices'] as const,
  device: (id: string) => ['devices', id] as const,
  claimCodes: (slug: string) => ['projects', slug, 'claim-codes'] as const,
  databases: ['databases'] as const,
  caches: ['caches'] as const,
  kv: ['kv'] as const,
  kvKeys: (slug: string, prefix: string) => ['kv', slug, prefix] as const,
  blobs: ['blobs'] as const,
  blobObjects: (slug: string, prefix: string) => ['blobs', slug, prefix] as const,
  queues: ['queues'] as const,
  jobs: (slug: string, queue: string, state: string) => ['queues', slug, queue, state] as const,
  cron: ['cron'] as const,
  backups: ['backups'] as const,
  ingest: ['ingest'] as const,
  webhooks: ['webhooks'] as const,
  messaging: ['messaging'] as const,
  messages: (status: string, project = '') => ['messaging', 'messages', status, project] as const,
  message: (id: string) => ['messaging', 'message', id] as const,
  messageStats: ['messaging', 'stats'] as const,
  templates: ['messaging', 'templates'] as const,
  email: ['messaging', 'email'] as const,
  suppressions: ['messaging', 'suppressions'] as const,
  providers: (slug: string) => ['messaging', 'providers', slug] as const,
  whatsapp: (slug: string, id: string) => ['messaging', 'whatsapp', slug, id] as const,
  deliveries: (status: string, project = '') => ['webhooks', 'deliveries', status, project] as const,
  delivery: (id: string) => ['webhooks', 'delivery', id] as const,
}

export function useReady() {
  return useQuery({ queryKey: keys.ready, queryFn: api.ready, refetchInterval: 15_000 })
}

export function useMe() {
  return useQuery({ queryKey: keys.me, queryFn: api.me, staleTime: 60_000 })
}

/**
 * Floor's super admins (an operator, or the admin token) see everything; customers only their team.
 * `undefined` until we know.
 */
export function useSuperAdmin(): boolean | undefined {
  const me = useMe()
  if (!me.data) return undefined
  return me.data.kind === 'admin_token' || me.data.user.operator
}

/**
 * May link any repository Floor's GitHub App reads, and manage Floor's email relay: super admins,
 * and Floor's own team (the people who run this Floor), for its projects.
 */
export function useFloorTeam(): boolean {
  const me = useMe()
  const superAdmin = useSuperAdmin() === true
  return superAdmin || (me.data?.kind === 'user' && me.data.user.org?.slug === 'floor')
}

/** What the console calls the place outside a project: a customer's team; for super admins,
 * Admin in the admin panel and Projects elsewhere. */
export function useHomeName(): string {
  const me = useMe()
  const { pathname } = useLocation()
  const user = me.data?.kind === 'user' ? me.data.user : null
  if (user && !user.operator && user.customer) return user.org?.name ?? 'Your team'
  return inAdmin(pathname) ? 'Admin' : 'Projects'
}

/** Early access is on Floor's own hosted service only; a self-hosted Floor never shows it.
 * `undefined` until floord has said. */
export function useEarlyAccessOn(enabled = true): boolean | undefined {
  // Only Floor's hosted service takes early-access requests: a self-hosted Floor says so in its
  // console config, and the status call (a 404 there) isn't made at all.
  const config = useConsoleConfig()
  const hosted = config.data?.hosted === true
  const q = useQuery({ queryKey: ['early-access-on'], queryFn: api.earlyAccessOn, enabled: enabled && hosted, staleTime: Infinity, retry: false })
  if (config.data && !hosted) return false
  if (config.isError) return false
  return q.isError ? false : q.data
}

/** Where the console and the admin panel live: read once, before sign-in. */
export function useConsoleConfig() {
  return useQuery({ queryKey: ['console-config'], queryFn: api.consoleConfig, staleTime: Infinity, retry: false })
}

export function useAccessRequests(status: RequestStatus | 'all') {
  return useQuery({ queryKey: keys.accessRequests(status), queryFn: () => api.accessRequests(status) })
}

/** Feature requests from the landing page, by status (`all` for every one). */
export function useFeatureRequests(status: FeatureStatus | 'all', enabled = true) {
  return useQuery({ queryKey: ['feature-requests', status], queryFn: () => api.featureRequests(status), enabled })
}

/** A request's status or note changed: every list of them is stale. */
export function useSetFeatureRequest() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: string; status: FeatureStatus; note: string }) =>
      api.setFeatureRequest(v.id, { status: v.status, note: v.note }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['feature-requests'] }),
  })
}

/** The throttles counted now (sign-in, asks), and resetting one or all. */
export function useRateLimits() {
  return useQuery({ queryKey: ['rate-limits'], queryFn: api.rateLimits })
}

export function useResetLimits() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (key?: string) => api.resetLimits(key),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['rate-limits'] }),
  })
}

export function useDecideRequest() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: string; approve: boolean; note?: string }) =>
      v.approve ? api.approveRequest(v.id, v.note ?? '') : api.declineRequest(v.id).then((request) => ({ request }) as Approved),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['access-requests'] })
      void qc.invalidateQueries({ queryKey: keys.users })
    },
  })
}

export function useResendOnboardLink() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api.resendOnboardLink(id),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['access-requests'] }),
  })
}

export function useSetSignupMode() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (mode: AccountsMode) => api.setSignupMode(mode),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['access-requests'] }),
  })
}

export function useUpdateOrg() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { slug: string; name?: string; status?: 'active' | 'suspended' }) =>
      api.updateOrg(v.slug, { name: v.name, status: v.status }),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: keys.orgs })
      void qc.invalidateQueries({ queryKey: ['admin-summary'] })
    },
  })
}

export function useProjects() {
  return useQuery({ queryKey: keys.projects, queryFn: api.listProjects })
}

export function useProject(slug: string) {
  return useQuery({ queryKey: keys.project(slug), queryFn: () => api.getProject(slug) })
}

export function useSecrets(slug: string) {
  return useQuery({ queryKey: keys.secrets(slug), queryFn: () => api.listSecrets(slug) })
}

export function useCreateProject() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateProject) => api.createProject(body),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.projects }),
  })
}

export function useUpdateProject(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: UpdateProject) => api.updateProject(slug, body),
    onSuccess: (project) => {
      qc.setQueryData(keys.project(slug), project)
      return qc.invalidateQueries({ queryKey: keys.projects, exact: true })
    },
  })
}

export function useCreateEnvironment(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateEnvironment) => api.createEnvironment(slug, body),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.projects, exact: true }),
  })
}

/** A project's hostnames; asked again often while one waits for DNS or its certificate. */
export function useProjectDomains(slug: string) {
  return useQuery({
    queryKey: ['project-domains', slug],
    queryFn: () => api.projectDomains(slug),
    enabled: !!slug,
    refetchInterval: (q) =>
      q.state.data?.domains.some((d) => d.checking && !['live', 'ready'].includes(d.state)) ? 10_000 : 60_000,
  })
}

/** Adding, checking or removing a domain can change the project's hostnames too. */
function useDomainMutation<R>(slug: string, fn: (hostname: string) => Promise<R>) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () =>
      Promise.all([
        qc.invalidateQueries({ queryKey: ['project-domains', slug] }),
        qc.invalidateQueries({ queryKey: keys.project(slug) }),
        qc.invalidateQueries({ queryKey: keys.projects, exact: true }),
      ]),
  })
}

export function useAddProjectDomain(slug: string) {
  return useDomainMutation(slug, (hostname) => api.addProjectDomain(slug, hostname))
}

export function useCheckProjectDomain(slug: string) {
  return useDomainMutation(slug, (hostname) => api.checkProjectDomain(slug, hostname))
}

export function useRemoveProjectDomain(slug: string) {
  return useDomainMutation(slug, (hostname) => api.removeProjectDomain(slug, hostname))
}

export function useDeleteProject() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (slug: string) => api.deleteProject(slug),
    onSuccess: (_, slug) => {
      qc.removeQueries({ queryKey: keys.project(slug) })
      return qc.invalidateQueries({ queryKey: keys.projects, exact: true })
    },
  })
}

export function usePutSecret(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ name, value, secret }: { name: string; value: string; secret: boolean }) =>
      api.putSecret(slug, name, { value, secret }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.secrets(slug) }),
  })
}

export function useDeleteSecret(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (name: string) => api.deleteSecret(slug, name),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.secrets(slug) }),
  })
}

// Identity ------------------------------------------------------------------------------------

/** Every project's role set, keyed by project slug. */
export function useAllRoleDefs() {
  const projects = useProjects()
  const slugs = projects.data?.map((p) => p.slug) ?? []
  const results = useQueries({
    queries: slugs.map((slug) => ({
      queryKey: keys.roleDefs(slug),
      queryFn: () => api.listRoleDefs(slug),
    })),
  })
  const bySlug: Record<string, RoleDef[]> = {}
  slugs.forEach((slug, i) => {
    bySlug[slug] = results[i]?.data ?? []
  })
  return {
    projects: projects.data ?? [],
    roleDefs: bySlug,
    isPending: projects.isPending || results.some((r) => r.isPending),
    error: projects.error ?? results.find((r) => r.error)?.error ?? null,
  }
}

export function useSetRoleDefs(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: SetRoleDefs) => api.setRoleDefs(slug, body),
    onSuccess: (roles) => {
      qc.setQueryData(keys.roleDefs(slug), roles)
      // A removed role's people hold another now, and so may new sign-ups.
      void qc.invalidateQueries({ queryKey: authKey(slug) })
      return qc.invalidateQueries({ queryKey: keys.users })
    },
  })
}

/** The admin panel's summary: teams with their totals, people, early access. */
export function useAdminSummary(enabled = true) {
  return useQuery({ queryKey: ['admin-summary'], queryFn: api.adminSummary, enabled, refetchInterval: 60_000 })
}

export function useTeamUsage(enabled = true) {
  return useQuery({ queryKey: ['team-usage'], queryFn: api.teamUsage, enabled, refetchInterval: 60_000 })
}

export function useTeamBilling(enabled = true) {
  return useQuery({ queryKey: ['team-billing'], queryFn: api.teamBilling, enabled, retry: false })
}

function useBillingMutation<V, R>(fn: (vars: V) => Promise<R>) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['team-billing'] })
      qc.invalidateQueries({ queryKey: ['team-usage'] })
    },
  })
}

export const useSetSpendLimit = () => useBillingMutation(api.setSpendLimit)
export const useMoveToFree = () => useBillingMutation(() => api.moveToFree())
export const useKeepPaid = () => useBillingMutation(() => api.keepPaid())
/** Opened once a visit; floord answers with the same transaction until it's paid. */
export function useCheckout(enabled: boolean) {
  return useQuery({ queryKey: ['team-checkout'], queryFn: api.checkout, enabled, retry: false, staleTime: Infinity, gcTime: 0, refetchOnWindowFocus: false })
}

export const useChangeCard = () => useMutation({ mutationFn: () => api.changeCard() })

export function useAdminBilling(enabled = true) {
  return useQuery({ queryKey: ['admin-billing'], queryFn: api.adminBilling, enabled, refetchInterval: 60_000 })
}

export function useAdminTeamBilling(slug: string) {
  return useQuery({ queryKey: ['admin-billing', slug], queryFn: () => api.adminTeamBilling(slug), retry: false })
}

export function useOrgs(enabled = true) {
  return useQuery({ queryKey: keys.orgs, queryFn: api.listOrgs, enabled })
}

export function useCreateOrg() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ slug, name }: { slug: string; name: string }) => api.createOrg(slug, name),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.orgs }),
  })
}

export function useTeamAppLimits(slug: string) {
  return useQuery({ queryKey: ['app-limits', slug], queryFn: () => api.teamAppLimits(slug) })
}

export function usePutTeamAppLimits(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: { apps?: number | null; memory_mb?: number | null; cpu?: number | null }) => api.putTeamAppLimits(slug, body),
    onSuccess: (data) => qc.setQueryData(['app-limits', slug], data),
  })
}

export function useDeleteOrg() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (slug: string) => api.deleteOrg(slug),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.orgs }),
  })
}

export function useUsers(enabled = true) {
  return useQuery({ queryKey: keys.users, queryFn: api.listUsers, enabled })
}

export function useUser(id: string) {
  return useQuery({ queryKey: keys.user(id), queryFn: () => api.getUser(id) })
}

export function useSessions(id: string) {
  return useQuery({ queryKey: keys.sessions(id), queryFn: () => api.listSessions(id) })
}

export function useEvents(id: string) {
  return useQuery({ queryKey: keys.events(id), queryFn: () => api.listEvents(id) })
}

function useUserMutation<V, R>(id: string, fn: (vars: V) => Promise<R>) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () =>
      Promise.all([
        qc.invalidateQueries({ queryKey: keys.user(id) }),
        qc.invalidateQueries({ queryKey: keys.users, exact: true }),
        qc.invalidateQueries({ queryKey: keys.orgs }),
      ]),
  })
}

export function useUpdateUser(id: string) {
  return useUserMutation(id, (body: UpdateUser) => api.updateUser(id, body))
}

export function useSetUserRoles(id: string) {
  return useUserMutation(id, (roles: ProjectRole[]) => api.setUserRoles(id, roles))
}

export function useIssueLink(id: string) {
  return useUserMutation(id, () => api.issueLink(id))
}

export function useRevokeSessions(id: string) {
  return useUserMutation(id, () => api.revokeSessions(id))
}

export function useDeleteUser() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api.deleteUser(id),
    onSuccess: () =>
      Promise.all([
        qc.invalidateQueries({ queryKey: keys.users }),
        qc.invalidateQueries({ queryKey: keys.orgs }),
      ]),
  })
}

export function useInvite() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateInvite) => api.invite(body),
    onSuccess: () =>
      Promise.all([
        qc.invalidateQueries({ queryKey: keys.users }),
        qc.invalidateQueries({ queryKey: keys.orgs }),
      ]),
  })
}

// A customer's team ------------------------------------------------------------------------------

export function useTeam(enabled = true) {
  return useQuery({ queryKey: keys.team, queryFn: api.team, enabled })
}

function useTeamMutation<V, R>(fn: (vars: V) => Promise<R>) {
  const qc = useQueryClient()
  return useMutation({ mutationFn: fn, onSuccess: () => qc.invalidateQueries({ queryKey: keys.team }) })
}

export function useInviteToTeam() {
  return useTeamMutation(api.inviteToTeam)
}

export function useSetTeamRole() {
  return useTeamMutation(({ id, role }: { id: string; role: TeamRole }) => api.setTeamRole(id, role))
}

export function useRemoveFromTeam() {
  return useTeamMutation(api.removeFromTeam)
}

export function useResendTeamInvite() {
  return useTeamMutation(api.resendTeamInvite)
}

// Sign-in clients -----------------------------------------------------------------------------

export function useClients(slug: string) {
  return useQuery({ queryKey: keys.clients(slug), queryFn: () => api.listClients(slug) })
}

export function useCreateClient(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateClient) => api.createClient(slug, body),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.clients(slug) }),
  })
}

export function useDeleteClient(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (clientId: string) => api.deleteClient(slug, clientId),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.clients(slug) }),
  })
}

export function useRotateClientSecret(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (clientId: string) => api.rotateClientSecret(slug, clientId),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.clients(slug) }),
  })
}

// Devices -------------------------------------------------------------------------------------

/** One page of a project's devices, or (without one) of every project's, for super admins. */
export function useDevicePage(project: string | undefined, query: DevicePageQuery, enabled = true) {
  return useQuery({
    queryKey: [...keys.devices, 'page', project ?? '', query],
    queryFn: () => api.devicePage(project, query),
    refetchInterval: 10_000,
    // The rows stay while the next page or a filter's answer comes; another project's don't.
    placeholderData: (before, q) => (q?.queryKey[2] === (project ?? '') ? before : undefined),
    enabled,
  })
}

/** How many of a project's devices match, by state, type, firmware and organization. */
export function useFleetCounts(slug: string | undefined, filter: DeviceFilter = {}, enabled = true) {
  return useQuery({
    queryKey: [...keys.devices, 'counts', slug, filter],
    queryFn: () => api.fleetCounts(slug!, filter),
    refetchInterval: 10_000,
    placeholderData: (before, q) => (q?.queryKey[2] === slug ? before : undefined),
    enabled: enabled && !!slug,
  })
}

/**
 * The devices a page mentions, by hardware id, for their site, name and state. Past the first
 * `most` they're left out, and the page says nothing about those.
 */
export function useDevicesNamed(slug: string, hardwareIds: string[], most = 300) {
  const ids = [...new Set(hardwareIds)].filter(Boolean).sort().slice(0, most)
  const chunks = Array.from({ length: Math.ceil(ids.length / 100) }, (_, i) => ids.slice(i * 100, i * 100 + 100))
  return useQueries({
    queries: chunks.map((chunk) => ({
      queryKey: [...keys.devices, 'named', slug, chunk],
      queryFn: () => api.devicesNamed(slug, chunk),
      refetchInterval: 30_000,
      enabled: !!slug,
    })),
    combine: byHardwareId,
  })
}

function byHardwareId(results: { data?: Device[] }[]) {
  return new Map(results.flatMap((r) => r.data ?? []).map((d) => [d.hardware_id, d]))
}

/** The devices before and after one in the list. */
export function useDeviceNeighbors(slug: string, id: string) {
  return useQuery({
    queryKey: [...keys.device(id), 'neighbors'],
    queryFn: () => api.deviceNeighbors(slug, id),
    refetchInterval: 30_000,
    enabled: !!slug && !!id,
  })
}

export function useDevice(slug: string, id: string) {
  // Presence and health change while the page is open.
  return useQuery({ queryKey: keys.device(id), queryFn: () => api.getDevice(slug, id), refetchInterval: 5_000 })
}

/** The releases whose rollouts covered this device, newest first. */
export function useDeviceUpdates(slug: string, id: string) {
  return useQuery({ queryKey: [...keys.device(id), 'updates'], queryFn: () => api.deviceUpdates(slug, id), refetchInterval: 30_000 })
}

export function useDeviceConnection(slug: string, id: string) {
  return useQuery({
    queryKey: [...keys.device(id), 'connection'],
    queryFn: () => api.deviceConnection(slug, id),
    refetchInterval: 30_000,
  })
}

function useDeviceMutation<V, R>(
  fn: (vars: V) => Promise<R>,
  meta?: { success?: (data: unknown, vars: unknown) => string; error?: string },
) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.devices }),
    meta,
  })
}

export function useApproveDevice() {
  return useDeviceMutation(
    (d: { id: string; project: string; key_fingerprint: string }) =>
      api.approveDevice(d.project, d.id, d.key_fingerprint),
    { success: (d) => `${(d as Device).hardware_id} approved; it can connect now` },
  )
}

/** Revoke a device, or reject a pending one. Its confirm dialog shows a failure (no toast). */
export function useRevokeDevice() {
  return useDeviceMutation((v: { id: string; project: string; reject?: boolean }) => api.revokeDevice(v.project, v.id), {
    success: (d, v) =>
      `${(d as Device).hardware_id} ${(v as { reject?: boolean }).reject ? 'rejected' : 'revoked'}`,
  })
}

export function useDeleteDevice() {
  return useDeviceMutation((d: { id: string; project: string }) => api.deleteDevice(d.project, d.id))
}

export function useUpdateDevice(slug: string, id: string) {
  return useDeviceMutation((body: UpdateDevice) => api.updateDevice(slug, id, body))
}

export function useCreateClaimCodes() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ slug, body }: { slug: string; body: CreateClaimCodes }) =>
      api.createClaimCodes(slug, body),
    onSuccess: (_, { slug }) => {
      void qc.invalidateQueries({ queryKey: keys.claimCodes(slug) })
      void qc.invalidateQueries({ queryKey: ['projects', slug, 'provisioning'] })
    },
  })
}

/**
 * Customers see Data on a project's pages only, and get that project's view of each server; super
 * admins get the whole server and the page filters it. Undefined until we know who's signed in.
 */
function useDataScope(): { ready: boolean; project: string | null } {
  const superAdmin = useSuperAdmin()
  const slug = useMatch({ path: '/p/:slug', end: false })?.params.slug
  return { ready: superAdmin !== undefined, project: superAdmin === false ? (slug ?? null) : null }
}

/** One data view: Floor-wide for super admins, the project's own for customers. */
function useScopedQuery<T>(key: readonly string[], all: () => Promise<T>, one: (slug: string) => Promise<T>, every: number) {
  const { ready, project } = useDataScope()
  return useQuery({
    queryKey: project ? [...key, 'scoped', project] : key,
    queryFn: () => (project ? one(project) : all()),
    enabled: ready,
    refetchInterval: every,
  })
}

export function useDatabaseServer() {
  return useScopedQuery(keys.databases, api.databaseServer, api.projectDatabaseServer, 15_000)
}

/** One project's database and cache (null when it has none), for its settings. */
export function useProjectData(slug: string) {
  const db = useQuery({ queryKey: [...keys.databases, 'project', slug], queryFn: () => api.database(slug) })
  const cache = useQuery({ queryKey: [...keys.caches, 'project', slug], queryFn: () => api.cache(slug) })
  return { db, cache }
}

export function useCacheServer() {
  return useScopedQuery(keys.caches, api.cacheServer, api.projectCacheServer, 15_000)
}

function useDataMutation<V, R>(key: readonly string[], fn: (vars: V) => Promise<R>) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () => qc.invalidateQueries({ queryKey: key }),
  })
}

export function useCreateDatabase() {
  return useDataMutation(keys.databases, (v: { slug: string; body: CreateDatabase }) =>
    api.createDatabase(v.slug, v.body),
  )
}

export function useUpdateDatabase() {
  return useDataMutation(keys.databases, (v: { slug: string; body: UpdateDatabase }) =>
    api.updateDatabase(v.slug, v.body),
  )
}

export function useDeleteDatabase() {
  return useDataMutation(keys.databases, (slug: string) => api.deleteDatabase(slug))
}

export function useRotateDatabasePassword() {
  return useDataMutation(keys.databases, (slug: string) => api.rotateDatabasePassword(slug))
}

export function useCreateCache() {
  return useDataMutation(keys.caches, (slug: string) => api.createCache(slug))
}

export function useDeleteCache() {
  return useDataMutation(keys.caches, (slug: string) => api.deleteCache(slug))
}

export function useRotateCachePassword() {
  return useDataMutation(keys.caches, (slug: string) => api.rotateCachePassword(slug))
}

export function useKvNamespaces() {
  return useScopedQuery(keys.kv, api.kvNamespaces, api.projectKvNamespaces, 15_000)
}

export function useKvPrefixes(slug: string) {
  return useQuery({ queryKey: [...keys.kv, 'prefixes', slug], queryFn: () => api.kvPrefixes(slug), enabled: !!slug, refetchInterval: 15_000 })
}

export function useKvKeys(slug: string, prefix: string) {
  return useQuery({
    queryKey: keys.kvKeys(slug, prefix),
    queryFn: () => api.listKv(slug, { prefix, limit: 200 }),
    enabled: !!slug,
  })
}

export function useDeleteKv(slug: string) {
  return useDataMutation(keys.kv, (key: string) => api.deleteKv(slug, key))
}

export function useBlobStore() {
  return useScopedQuery(keys.blobs, api.blobStore, api.projectBlobStore, 30_000)
}

export function useScanBlobs() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: api.scanBlobs,
    onSuccess: (store) => qc.setQueryData(keys.blobs, store),
  })
}

export function useBlobObjects(slug: string, prefix: string) {
  return useQuery({
    queryKey: keys.blobObjects(slug, prefix),
    queryFn: () => api.listBlobs(slug, { prefix, limit: 200 }),
    enabled: !!slug,
  })
}

export function useDeleteBlob(slug: string) {
  return useDataMutation(keys.blobs, (key: string) => api.deleteBlob(slug, key))
}

export function useSetBlobRules() {
  return useDataMutation(keys.blobs, (v: { slug: string; rules: BlobRule[] }) =>
    api.setBlobRules(v.slug, v.rules),
  )
}

export function useQueues() {
  return useScopedQuery(keys.queues, api.queues, api.projectQueues, 10_000)
}

export function useJobs(slug: string, queue: string, state: JobState) {
  return useQuery({
    queryKey: keys.jobs(slug, queue, state),
    queryFn: () => api.listJobs(slug, queue, { state, limit: 100 }),
    enabled: !!slug && !!queue,
  })
}

export function useRetryJob() {
  return useDataMutation(keys.queues, (v: { slug: string; id: string }) => api.retryJob(v.slug, v.id))
}

export function useDeleteJob() {
  return useDataMutation(keys.queues, (v: { slug: string; id: string }) => api.deleteJob(v.slug, v.id))
}

export function useCron() {
  return useScopedQuery(keys.cron, api.cron, api.projectCron, 15_000)
}

export function usePutCron() {
  return useDataMutation(keys.cron, (v: { slug: string; name: string; body: PutCron }) =>
    api.putCron(v.slug, v.name, v.body),
  )
}

export function useRunCron() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { slug: string; name: string }) => api.runCron(v.slug, v.name),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: keys.cron })
      void qc.invalidateQueries({ queryKey: keys.queues })
    },
  })
}

export function useDeleteCron() {
  return useDataMutation(keys.cron, (v: { slug: string; name: string }) => api.deleteCron(v.slug, v.name))
}

export function useBackups() {
  return useQuery({
    queryKey: keys.backups,
    queryFn: api.backups,
    // Follow a running backup closely, otherwise check now and then.
    refetchInterval: (q) => (q.state.data?.running ? 3_000 : 30_000),
  })
}

export function useStartBackup() {
  return useDataMutation(keys.backups, (kind?: 'full' | 'diff') => api.startBackup(kind))
}

export function useDeviceConfig(slug: string, hw: string) {
  return useQuery({
    queryKey: ['device-config', slug, hw],
    queryFn: () => api.deviceConfig(slug, hw),
    refetchInterval: 5_000,
  })
}

export function useDeviceCommands(slug: string, hw: string) {
  return useQuery({
    queryKey: ['device-commands', slug, hw],
    queryFn: () => api.deviceCommands(slug, hw),
    // Follow waiting commands closely.
    refetchInterval: (q) => (q.state.data?.some((c) => c.status === 'sent') ? 1_000 : 10_000),
  })
}

export function usePatchDeviceConfig(slug: string, hw: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: PatchConfig) => api.patchDeviceConfig(slug, hw, body),
    onSuccess: (c) => qc.setQueryData(['device-config', slug, hw], c),
  })
}

export function useSendCommand(slug: string, hw: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: SendCommand) => api.sendCommand(slug, hw, body),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['device-commands', slug, hw] }),
  })
}

export function useIngestRules() {
  return useScopedQuery(keys.ingest, api.ingestRules, api.projectIngestRules, 10_000)
}

export function usePutIngestRule() {
  return useDataMutation(keys.ingest, (v: { slug: string; name: string; body: PutIngestRule }) =>
    api.putIngestRule(v.slug, v.name, v.body),
  )
}

export function useDeleteIngestRule() {
  return useDataMutation(keys.ingest, (v: { slug: string; name: string }) => api.deleteIngestRule(v.slug, v.name))
}

export function useWebhooks(project?: string) {
  return useQuery({
    queryKey: project ? [...keys.webhooks, 'project', project] : keys.webhooks,
    queryFn: () => api.webhooks(project),
    refetchInterval: 10_000,
  })
}

/** The delivery log of a project, or of one of its endpoints: 50 at a time, newest first. */
export function useDeliveryPages(filter: { status?: DeliveryStatus; endpoint?: string }, project: string) {
  const size = 50
  return useInfiniteQuery({
    queryKey: [...keys.deliveries(filter.status ?? '', project), filter.endpoint ?? ''],
    queryFn: ({ pageParam }) => api.deliveries({ ...filter, project, limit: size, before: pageParam || undefined }),
    initialPageParam: '',
    getNextPageParam: (last) => (last.length < size ? undefined : last.at(-1)?.id),
    placeholderData: (prev) => prev,
    refetchInterval: 5_000,
  })
}

export function useDelivery(slug: string | undefined, id: string | undefined) {
  return useQuery({
    queryKey: keys.delivery(id ?? ''),
    queryFn: () => api.delivery(slug ?? '', id ?? ''),
    enabled: !!slug && !!id,
    refetchInterval: 5_000,
  })
}

// Webhook mutations refresh endpoints, the log and open details (all keyed under 'webhooks').
export function useCreateWebhook() {
  return useDataMutation(keys.webhooks, (v: { slug: string; body: CreateWebhook }) =>
    api.createWebhook(v.slug, v.body),
  )
}

export function useUpdateWebhook() {
  return useDataMutation(keys.webhooks, (v: { slug: string; id: string; body: UpdateWebhook }) =>
    api.updateWebhook(v.slug, v.id, v.body),
  )
}

export function useDeleteWebhook() {
  return useDataMutation(keys.webhooks, (v: { slug: string; id: string }) => api.deleteWebhook(v.slug, v.id))
}

export function useRotateWebhookSecret() {
  return useDataMutation(keys.webhooks, (v: { slug: string; id: string }) =>
    api.rotateWebhookSecret(v.slug, v.id),
  )
}

export function useTestWebhook() {
  return useDataMutation(keys.webhooks, (v: { slug: string; id: string }) => api.testWebhook(v.slug, v.id))
}

export function useRedeliver() {
  return useDataMutation(keys.webhooks, (v: { slug: string; id: string }) => api.redeliver(v.slug, v.id))
}

export function useRedeliverFailed(project?: string) {
  return useDataMutation(keys.webhooks, () => api.redeliverFailed(project))
}

/** The latest messages, every project's or (with `project`) one project's. */
export function useMessages(status: string, project?: string, enabled = true) {
  return useQuery({
    queryKey: keys.messages(status, project),
    queryFn: () => api.messages({ status: status || undefined, project, limit: 200 }),
    enabled,
    refetchInterval: 5_000,
  })
}

/** The message log: 50 at a time, newest first, each page asked for when it's wanted. */
export function useMessagePages(filter: MessageFilter, project?: string) {
  const size = 50
  return useInfiniteQuery({
    queryKey: [...keys.messages(filter.status ?? '', project), 'pages', filter.channel ?? '', filter.q ?? ''],
    queryFn: ({ pageParam }) => api.messages({ ...filter, project, limit: size, before: pageParam || undefined }),
    initialPageParam: '',
    getNextPageParam: (last) => (last.length < size ? undefined : last.at(-1)?.id),
    placeholderData: (prev) => prev,
    refetchInterval: 10_000,
  })
}

export function useMessageStats(project?: string) {
  return useQuery({
    queryKey: [...keys.messageStats, project ?? ''],
    queryFn: () => api.messageStats(project),
    refetchInterval: 10_000,
  })
}

export function useMessage(id: string | undefined, project?: string) {
  return useQuery({
    queryKey: keys.message(id ?? ''),
    queryFn: () => api.message(id ?? '', project),
    enabled: !!id,
    refetchInterval: 5_000,
  })
}

export function useTemplates(project?: string) {
  return useQuery({ queryKey: [...keys.templates, project ?? ''], queryFn: () => api.templates(project) })
}

export function useEmail() {
  return useQuery({ queryKey: keys.email, queryFn: api.email, refetchInterval: 15_000 })
}

export function useSuppressions(enabled: boolean) {
  return useQuery({ queryKey: keys.suppressions, queryFn: api.suppressions, enabled })
}

// Messaging mutations refresh everything under 'messaging'.
export function useRetryMessage(project?: string) {
  return useDataMutation(keys.messaging, (id: string) => api.retryMessage(id, project))
}

export function usePutTemplate() {
  return useDataMutation(keys.messaging, (v: { slug: string; name: string; body: PutTemplate }) =>
    api.putTemplate(v.slug, v.name, v.body),
  )
}

export function useDeleteTemplate() {
  return useDataMutation(keys.messaging, (v: { slug: string; name: string }) => api.deleteTemplate(v.slug, v.name))
}

export function useTestTemplate() {
  return useDataMutation(keys.messaging, (v: { slug: string; name: string; to: string; lang?: string }) =>
    api.testTemplate(v.slug, v.name, { to: v.to, lang: v.lang }),
  )
}

export function useAddEmailDomain() {
  return useDataMutation(keys.messaging, (v: { domain: string; project?: string }) => api.addEmailDomain(v))
}

export function useCheckEmailDomain() {
  return useDataMutation(keys.messaging, (id: string) => api.checkEmailDomain(id))
}

export function useRemoveEmailDomain() {
  return useDataMutation(keys.messaging, (id: string) => api.removeEmailDomain(id))
}

export function useAddEmailSender() {
  return useDataMutation(keys.messaging, (v: { address: string; name: string }) => api.addEmailSender(v))
}

export function useRemoveEmailSender() {
  return useDataMutation(keys.messaging, (id: string) => api.removeEmailSender(id))
}

export function useAddSuppression() {
  return useDataMutation(keys.messaging, (v: { address: string; detail: string }) => api.addSuppression(v))
}

export function useRemoveSuppression() {
  return useDataMutation(keys.messaging, (address: string) => api.removeSuppression(address))
}

export function useMessaging(slug: string) {
  return useQuery({
    queryKey: keys.providers(slug),
    queryFn: () => api.messaging(slug),
    refetchInterval: 30_000,
    enabled: !!slug,
  })
}

export function useAddProvider() {
  return useDataMutation(keys.messaging, (v: { slug: string; body: PutProvider }) => api.addProvider(v.slug, v.body))
}

export function useUpdateProvider() {
  return useDataMutation(keys.messaging, (v: { slug: string; id: string; body: PutProvider }) =>
    api.updateProvider(v.slug, v.id, v.body),
  )
}

export function useRemoveProvider() {
  return useDataMutation(keys.messaging, (v: { slug: string; id: string }) => api.removeProvider(v.slug, v.id))
}

/** A test send: its result shows in the dialog, and the provider's check refreshes. */
export function useTestProvider() {
  return useDataMutation(keys.messaging, (v: { slug: string; id: string; to: string }) =>
    api.testProvider(v.slug, v.id, v.to),
  )
}

/** A WhatsApp number's state, fresher than the providers list while its page is open. */
export function useWhatsappNumber(slug: string, id: string, enabled = true) {
  return useQuery({
    queryKey: keys.whatsapp(slug, id),
    queryFn: () => api.whatsappNumber(slug, id),
    enabled: !!slug && !!id && enabled,
    refetchInterval: 30_000,
  })
}

/** Ask Meta about a number now: answers with its new state, and the providers list refreshes. */
export function useCheckWhatsapp() {
  return useDataMutation(keys.messaging, (v: { slug: string; id: string }) => api.checkWhatsapp(v.slug, v.id))
}

export function useGatewayRoutes() {
  return useQuery({ queryKey: ['gateway', 'routes'], queryFn: api.gatewayRoutes, staleTime: 30_000 })
}

export function useGatewayOverview() {
  return useQuery({ queryKey: ['gateway', 'overview'], queryFn: api.gatewayOverview, refetchInterval: 30_000 })
}

export function useCertificates() {
  return useQuery({ queryKey: ['gateway', 'certificates'], queryFn: api.gatewayCertificates, refetchInterval: 30_000 })
}

function useGatewayMutation<V>(fn: (v: V) => Promise<unknown>) {
  const qc = useQueryClient()
  return useMutation({ mutationFn: fn, onSuccess: () => qc.invalidateQueries({ queryKey: ['gateway'] }) })
}

export function useCreateRoute() {
  return useGatewayMutation((body: CreateRoute) => api.createRoute(body))
}

export function useUpdateRoute() {
  return useGatewayMutation(({ id, body }: { id: string; body: UpdateRoute }) => api.updateRoute(id, body))
}

export function useDeleteRoute() {
  return useGatewayMutation((id: string) => api.deleteRoute(id))
}

export function useRenewCertificate() {
  return useGatewayMutation((hostname: string) => api.renewCertificate(hostname))
}

export function useGatewayDomains() {
  return useQuery({ queryKey: ['gateway', 'domains'], queryFn: api.gatewayDomains, refetchInterval: 30_000 })
}

/** Look an address up in DNS again now. */
export function useCheckDomain() {
  return useGatewayMutation((hostname: string) => api.checkDomain(hostname))
}

export function useCronEntries() {
  return useQuery({ queryKey: keys.cron, queryFn: api.cron, staleTime: 30_000 })
}

// Media ------------------------------------------------------------------------------------

export function useMediaOverview(enabled = true) {
  return useQuery({ queryKey: ['media', 'overview'], queryFn: api.mediaOverview, refetchInterval: 5_000, enabled })
}

export function useCameras(enabled = true, project?: string) {
  return useQuery({
    queryKey: ['media', 'cameras', project ?? ''],
    queryFn: () => api.cameras(project),
    refetchInterval: 5_000,
    enabled,
  })
}

export function useViewerLeases(project?: string) {
  return useQuery({
    queryKey: ['media', 'leases', project ?? ''],
    queryFn: () => api.viewerLeases(project),
    refetchInterval: 5_000,
  })
}

export function useCreateCamera() {
  return useDataMutation(['media'], (v: { slug: string; body: CreateCamera }) => api.createCamera(v.slug, v.body))
}

export function useUpdateCamera() {
  return useDataMutation(['media'], (v: { slug: string; name: string; body: UpdateCamera }) =>
    api.updateCamera(v.slug, v.name, v.body),
  )
}

// Releases ---------------------------------------------------------------------------------

/** How many of the project's devices were online over the last `hours`. */
export function useFleetOnline(slug: string, hours: number, enabled = true) {
  return useQuery({
    queryKey: ['devices', 'fleet-online', slug, hours],
    queryFn: () => api.fleetOnline(slug, hours),
    refetchInterval: 60_000,
    enabled: enabled && !!slug,
  })
}

export function useReleases(enabled = true, project?: string) {
  return useQuery({
    queryKey: ['releases', 'list', project ?? ''],
    queryFn: () => api.releases(project),
    refetchInterval: 10_000,
    enabled,
  })
}

export function useRelease(slug: string, id: string) {
  return useQuery({
    queryKey: ['releases', slug, id],
    queryFn: () => api.release(slug, id),
    refetchInterval: 5_000,
  })
}

export function useSigningKeys(slugs: string[]) {
  return useQueries({
    queries: slugs.map((slug) => ({
      queryKey: ['releases', 'keys', slug],
      queryFn: () => api.signingKeys(slug),
    })),
  })
}

export function useStartRollout() {
  return useDataMutation(['releases'], (v: { slug: string; id: string; body: StartRollout }) =>
    api.startRollout(v.slug, v.id, v.body),
  )
}

export function useRolloutAction() {
  return useDataMutation(
    ['releases'],
    (v: { slug: string; id: string; action: 'pause' | 'resume' | 'abort' | 'advance'; reason?: string }) =>
      api.rolloutAction(v.slug, v.id, v.action, v.reason),
  )
}

export function useDeleteRelease() {
  return useDataMutation(['releases'], (v: { slug: string; id: string }) => api.deleteRelease(v.slug, v.id))
}

export function useAddSigningKey() {
  return useDataMutation(['releases'], (v: { slug: string; name: string; public_key: string }) =>
    api.addSigningKey(v.slug, { name: v.name, public_key: v.public_key }),
  )
}

export function useRevokeSigningKey() {
  return useDataMutation(['releases'], (v: { slug: string; name: string }) =>
    api.revokeSigningKey(v.slug, v.name),
  )
}

// Observability and settings ---------------------------------------------------------------

export function useAudit(params: AuditParams) {
  return useQuery({ queryKey: ['audit', params], queryFn: () => api.audit(params), refetchInterval: 15_000 })
}

export function useAuditActors() {
  return useQuery({ queryKey: ['audit', 'actors'], queryFn: api.auditActors, staleTime: 60_000 })
}

export function useLogs(params: LogParams, enabled = true, live = true) {
  return useQuery({
    queryKey: ['logs', 'lines', params],
    queryFn: () => api.logs(params),
    enabled,
    refetchInterval: live ? 15_000 : false,
    // Paused means paused: not even a refetch when the window regains focus or reconnects.
    refetchOnWindowFocus: live,
    refetchOnReconnect: live,
  })
}

export function useLogHits(params: LogParams, enabled = true, live = true) {
  return useQuery({
    queryKey: ['logs', 'hits', params],
    queryFn: () => api.logHits(params),
    enabled,
    // Counting reads every line in the range from the journal: a long range is counted less
    // often (an hour every 15 s, a day every 6 minutes).
    refetchInterval: live ? Math.max(15_000, (params.minutes ?? 60) * 250) : false,
    refetchOnWindowFocus: live,
    refetchOnReconnect: live,
  })
}

export function useMetricRange(query: string, minutes: number) {
  return useQuery({
    queryKey: ['metrics', 'range', query, minutes],
    queryFn: () => api.metricsRange(query, minutes),
    refetchInterval: 30_000,
  })
}

export function useMetricInstant(query: string) {
  return useQuery({
    queryKey: ['metrics', 'instant', query],
    queryFn: () => api.metricsInstant(query),
    refetchInterval: 30_000,
  })
}

export function useAlerts(enabled = true, project?: string) {
  return useQuery({
    queryKey: ['alerts', project ?? ''],
    queryFn: () => api.alerts(project),
    refetchInterval: 10_000,
    enabled,
  })
}

export function usePutAlertRule() {
  return useDataMutation(['alerts'], (v: { name: string; body: PutAlertRule }) =>
    api.putAlertRule(v.name, v.body),
  )
}

export function useDeleteAlertRule() {
  return useDataMutation(['alerts'], (name: string) => api.deleteAlertRule(name))
}

export function useAlertAction() {
  const qc = useQueryClient()
  return useMutation({
    // One alert, or several that go off together: answering those is one act.
    mutationFn: (v: { id: string | string[]; action: 'acknowledge' | 'silence'; minutes?: number; project?: string }) =>
      Promise.all(
        [v.id].flat().map((id) => (v.action === 'acknowledge' ? api.acknowledgeAlert(id, v.project) : api.silenceAlert(id, v.minutes ?? 60, v.project))),
      ),
    onSettled: () => qc.invalidateQueries({ queryKey: ['alerts'] }),
    meta: {
      success: (_d, v) => {
        const { action, minutes } = v as { action: string; minutes?: number }
        return action === 'acknowledge' ? 'Acknowledged; others see you have it' : `Silenced for ${(minutes ?? 60) / 60} h`
      },
      error: "Couldn't update the alert",
    },
  })
}

export function useAccessTokens(mine: boolean) {
  return useQuery({ queryKey: ['access-tokens', mine], queryFn: () => api.accessTokens(mine) })
}

export function useCreateAccessToken() {
  return useDataMutation(['access-tokens'], api.createAccessToken)
}

export function useRevokeAccessToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: api.revokeAccessToken,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['access-tokens'] }),
    // Its confirm dialog shows a failure: no toast as well.
    meta: { success: (t) => `Revoked ${(t as { name: string }).name}` },
  })
}

export function useSettings(enabled = true) {
  return useQuery({ queryKey: ['settings'], queryFn: api.settings, refetchInterval: 30_000, enabled })
}

export function useSetAdminToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (enabled: boolean) => api.setAdminToken(enabled),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['settings'] }),
    meta: {
      success: (_d, on) => (on ? 'The admin token works again' : 'The admin token is off'),
      error: "Couldn't change the admin token",
    },
  })
}

// Deploys --------------------------------------------------------------------------------------

export function useDeployments(enabled = true, project?: string) {
  return useQuery({
    queryKey: ['deploys', 'list', project ?? ''],
    queryFn: () => api.deployments({ limit: 300, project }),
    refetchInterval: 5_000,
    enabled,
  })
}

export function useDeployment(slug: string, id: string) {
  return useQuery({
    queryKey: ['deploys', 'detail', slug, id],
    queryFn: () => api.deployment(slug, id),
    // Follow it closely while it builds; a finished one changes only when promoted or removed.
    refetchInterval: (q) =>
      q.state.data && !['pending', 'deploying'].includes(q.state.data.status) ? 30_000 : 3_000,
  })
}

/** A project's functions: the live version, its instances and handlers, and the last days. */
export function useFunctions(slug: string) {
  return useQuery({ queryKey: ['functions', slug, 'status'], queryFn: () => api.functions(slug), refetchInterval: 10_000 })
}

/** A page of the last day's calls, newest first. `live` keeps asking for new ones. */
export function useFunctionCalls(slug: string, query: FunctionCallQuery, live: boolean) {
  return useQuery({
    queryKey: ['functions', slug, 'calls', query],
    queryFn: () => api.functionCalls(slug, query),
    refetchInterval: live ? 2_000 : false,
    placeholderData: (before, q) => (q?.queryKey[1] === slug ? before : undefined),
  })
}

/** One call. `follow` keeps looking after it's over: its job was put back in the queue. */
export function useFunctionCall(slug: string, id: string, follow = false) {
  return useQuery({
    queryKey: ['functions', slug, 'call', id],
    queryFn: () => api.functionCall(slug, id),
    refetchInterval: (q) => {
      const c = q.state.data
      if (c?.result === 'running') return 1_000
      // The event's last try isn't over, or there's another to come.
      return follow || ['running', 'retried'].includes(c?.tries[0]?.result ?? '') ? 3_000 : false
    },
  })
}

/** The engine's backends for a project: triggers in flight, waiting, dropped. */
export function useBackends(slug: string, enabled = true) {
  return useQuery({
    queryKey: ['deploys', 'backends', slug],
    queryFn: () => api.backends(slug),
    refetchInterval: 5_000,
    enabled,
  })
}

/** One target's deployments (its history on the detail page), not the whole list. */
export function useTargetDeployments(target: string | undefined, project?: string) {
  return useQuery({
    queryKey: ['deploys', 'target', target, project ?? ''],
    queryFn: () => api.deployments({ target, limit: 100, project }),
    enabled: !!target,
    refetchInterval: 30_000,
  })
}

export function useRepos(enabled = true, project?: string) {
  return useQuery({ queryKey: ['deploys', 'repos', project ?? ''], queryFn: () => api.repos(project), enabled })
}

/** Several projects' repos and deployments (a project's environments), a request each. */
export function useEnvironmentDeploys(slugs: string[]) {
  const repos = useQueries({
    queries: slugs.map((slug) => ({ queryKey: ['deploys', 'repos', slug], queryFn: () => api.repos(slug) })),
    combine: (rs) => ({ data: rs.flatMap((r) => r.data ?? []), pending: rs.some((r) => r.isPending), error: rs.find((r) => r.isLoadingError)?.error ?? null }),
  })
  const deploys = useQueries({
    queries: slugs.map((slug) => ({
      queryKey: ['deploys', 'list', slug],
      queryFn: () => api.deployments({ limit: 300, project: slug }),
      refetchInterval: 5_000,
    })),
    combine: (rs) => ({ data: rs.flatMap((r) => r.data ?? []), pending: rs.some((r) => r.isPending), error: rs.find((r) => r.isLoadingError)?.error ?? null }),
  })
  return { repos: repos.data, deploys: deploys.data, pending: repos.pending || deploys.pending, error: repos.error ?? deploys.error }
}

export function useGithubBranches(repo: string, enabled: boolean) {
  return useQuery({
    queryKey: ['deploys', 'github', 'branches', repo.toLowerCase()],
    queryFn: () => api.githubBranches(repo),
    enabled,
    retry: false,
  })
}

/** What a branch's floor.toml says; asked again only when the page is opened again. */
export function useGithubFloorToml(repo: string, branch: string, enabled: boolean) {
  return useQuery({
    queryKey: ['deploys', 'github', 'floor-toml', repo.toLowerCase(), branch],
    queryFn: () => api.githubFloorToml(repo, branch),
    enabled: enabled && branch !== '',
    retry: false,
  })
}

/** The repositories the Floor GitHub App can read, for New project. */
export function useGithubRepositories(enabled = true) {
  return useQuery({ queryKey: ['deploys', 'github', 'repositories'], queryFn: api.githubRepositories, enabled })
}

export function useDeployVariables(slug: string) {
  return useQuery({
    queryKey: ['deploys', 'vars', slug],
    queryFn: () => api.deployVariables(slug),
    enabled: !!slug,
  })
}

export function useDeployAction() {
  return useDataMutation(
    ['deploys'],
    (v: { slug: string; id: string; action: 'promote' | 'activate' }) =>
      v.action === 'promote' ? api.promoteDeployment(v.slug, v.id) : api.activateDeployment(v.slug, v.id),
  )
}

export function useRemovePreviews() {
  return useDataMutation(['deploys'], (v: { slug: string; pr: number }) => api.removePreviews(v.slug, v.pr))
}

export function useLinkRepo() {
  return useDataMutation(['deploys'], (v: { slug: string; repository: string; production_branch: string }) =>
    api.linkRepo(v.slug, { repository: v.repository, production_branch: v.production_branch }),
  )
}

export function useUnlinkRepo() {
  return useDataMutation(['deploys'], (v: { slug: string; repository: string }) => api.unlinkRepo(v.slug, v.repository))
}

export function usePutDeployVariable() {
  return useDataMutation(
    ['deploys'],
    (v: { slug: string; environment: string; name: string; value: string; secret: boolean }) =>
      api.putDeployVariable(v.slug, v.environment, v.name, { value: v.value, secret: v.secret }),
  )
}

export function useDeleteDeployVariable() {
  return useDataMutation(['deploys'], (v: { slug: string; environment: string; name: string }) =>
    api.deleteDeployVariable(v.slug, v.environment, v.name),
  )
}

export function usePackages() {
  return useQuery({ queryKey: ['packages'], queryFn: api.packages })
}

export function usePackage(registry: PackageRegistry, name: string) {
  return useQuery({ queryKey: ['packages', registry, name], queryFn: () => api.package(registry, name) })
}

export function useDeletePackage(registry: PackageRegistry, name: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: () => api.deletePackage(registry, name),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['packages'] }),
  })
}

export function useSetYanked(registry: PackageRegistry, name: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ version, yanked }: { version: string; yanked: boolean }) =>
      api.setYanked(registry, name, version, yanked),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['packages'] }),
  })
}

// Auth: a project's own users -------------------------------------------------------------------

const authKey = (slug: string) => ['auth', slug] as const

export function useAuthSettings(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'settings'], queryFn: () => authApi.settings(slug), enabled: !!slug })
}

export function usePutAuthSettings(slug: string) {
  return useDataMutation(authKey(slug), (body: AuthSettings) => authApi.putSettings(slug, body))
}

const userFilterKey = (o: AuthUserFilter) => [o.status ?? '', o.q ?? '', o.role ?? '', o.org_role ?? '']

export function useAuthUsers(slug: string, o: AuthUserFilter, enabled = true) {
  return useQuery({
    queryKey: [...authKey(slug), 'users', ...userFilterKey(o)],
    queryFn: () => authApi.users(slug, o),
    enabled: !!slug && enabled,
    placeholderData: (prev) => prev,
  })
}

/** The Users page's list: a page of 50 at a time, each asked for when it's wanted. */
export function useAuthUserPages(slug: string, o: AuthUserFilter) {
  return useInfiniteQuery({
    queryKey: [...authKey(slug), 'user-pages', ...userFilterKey(o)],
    queryFn: ({ pageParam }) => authApi.users(slug, { ...o, before: pageParam || undefined }),
    initialPageParam: '',
    getNextPageParam: (last) => last.next || undefined,
    enabled: !!slug,
    placeholderData: (prev) => prev,
  })
}

export function useAuthStats(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'stats'], queryFn: () => authApi.stats(slug), enabled: !!slug, refetchInterval: 30_000 })
}

export function useCreateAuthUser(slug: string) {
  return useDataMutation(authKey(slug), (body: CreateAuthUser) => authApi.createUser(slug, body))
}

export function useUpdateAuthUser(slug: string) {
  return useDataMutation(authKey(slug), (v: { id: string; body: UpdateAuthUser }) => authApi.updateUser(slug, v.id, v.body))
}

export function useDeleteAuthUser(slug: string) {
  return useDataMutation(authKey(slug), (id: string) => authApi.deleteUser(slug, id))
}

export function useEndAuthSessions(slug: string) {
  return useDataMutation(authKey(slug), (id: string) => authApi.endSessions(slug, id))
}

export function useSendAuthReset(slug: string) {
  return useDataMutation(authKey(slug), (id: string) => authApi.sendReset(slug, id))
}

export function useAuthKeys(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'keys'], queryFn: () => authApi.keys(slug), enabled: !!slug })
}

export function useRollAuthKey(slug: string) {
  return useDataMutation(authKey(slug), () => authApi.rollKey(slug))
}

export function useSetRedirectUrls(slug: string) {
  return useDataMutation(authKey(slug), (urls: RedirectUrl[]) => authApi.setRedirectUrls(slug, urls))
}

// Auth organizations, roles and permissions: all under the project's auth key, so any change
// refreshes the pages that show them.

export function useAuthOrgs(slug: string, o: { q?: string; before?: string }) {
  return useQuery({
    queryKey: [...authKey(slug), 'orgs', o.q ?? '', o.before ?? ''],
    queryFn: () => authApi.orgs(slug, o),
    enabled: !!slug,
    placeholderData: (prev) => prev,
  })
}

export function useAuthOrgStats(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'org-stats'], queryFn: () => authApi.orgStats(slug), enabled: !!slug })
}

export function useAuthOrg(slug: string, org: string) {
  return useQuery({ queryKey: [...authKey(slug), 'org', org], queryFn: () => authApi.org(slug, org), enabled: !!slug && !!org })
}

export function useAuthMembers(slug: string, org: string) {
  return useQuery({
    queryKey: [...authKey(slug), 'org', org, 'members'],
    queryFn: () => authApi.members(slug, org),
    enabled: !!slug && !!org,
  })
}

export function useAuthInvitations(slug: string, org: string, all = false) {
  return useQuery({
    queryKey: [...authKey(slug), 'org', org, 'invitations', all],
    queryFn: () => authApi.invitations(slug, org, all),
    enabled: !!slug && !!org,
  })
}

export function useAuthDomains(slug: string, org: string) {
  return useQuery({
    queryKey: [...authKey(slug), 'org', org, 'domains'],
    queryFn: () => authApi.domains(slug, org),
    enabled: !!slug && !!org,
  })
}

export function useAuthRoles(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'roles'], queryFn: () => authApi.roles(slug), enabled: !!slug })
}

export function useAuthEvents(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'events'], queryFn: () => authApi.events(slug), enabled: !!slug })
}

export function useAuthMemberships(slug: string, user: string) {
  return useQuery({
    queryKey: [...authKey(slug), 'memberships', user],
    queryFn: () => authApi.memberships(slug, user),
    enabled: !!slug && !!user,
  })
}

export function useCreateAuthOrg(slug: string) {
  return useDataMutation(authKey(slug), (body: CreateAuthOrg) => authApi.createOrg(slug, body))
}

export function useUpdateAuthOrg(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; body: UpdateAuthOrg }) => authApi.updateOrg(slug, v.org, v.body))
}

export function useDeleteAuthOrg(slug: string) {
  return useDataMutation(authKey(slug), (org: string) => authApi.deleteOrg(slug, org))
}

export function useAddAuthMember(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; user_id: string; role?: string }) =>
    authApi.addMember(slug, v.org, { user_id: v.user_id, role: v.role }),
  )
}

export function useUpdateAuthMember(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; user: string; body: { role?: string; public_metadata?: Record<string, unknown>; private_metadata?: Record<string, unknown> } }) =>
    authApi.updateMember(slug, v.org, v.user, v.body),
  )
}

export function useRemoveAuthMember(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; user: string }) => authApi.removeMember(slug, v.org, v.user))
}

export function useInviteAuthMember(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; email: string; role?: string; send?: boolean }) =>
    authApi.invite(slug, v.org, { email: v.email, role: v.role, send: v.send }),
  )
}

export function useRevokeAuthInvitation(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; id: string }) => authApi.revokeInvitation(slug, v.org, v.id))
}

export function useAddAuthDomain(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; domain: string; enrollment: AuthDomainEnrollment; verified: boolean }) =>
    authApi.addDomain(slug, v.org, { domain: v.domain, enrollment: v.enrollment, verified: v.verified }),
  )
}

export function useUpdateAuthDomain(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; id: string; enrollment?: AuthDomainEnrollment; verified?: boolean }) =>
    authApi.updateDomain(slug, v.org, v.id, { enrollment: v.enrollment, verified: v.verified }),
  )
}

export function useDeleteAuthDomain(slug: string) {
  return useDataMutation(authKey(slug), (v: { org: string; id: string }) => authApi.deleteDomain(slug, v.org, v.id))
}

export function useCreateAuthRole(slug: string) {
  return useDataMutation(authKey(slug), (body: SaveAuthRole) => authApi.createRole(slug, body))
}

export function useUpdateAuthRole(slug: string) {
  return useDataMutation(authKey(slug), (v: { key: string; body: SaveAuthRole }) => authApi.updateRole(slug, v.key, v.body))
}

export function useAuthRoleChanges(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'role-changes'], queryFn: () => authApi.roleChanges(slug), enabled: !!slug })
}

/** What organization roles would get and lose if the live code decided. */
export function useAuthRoleChangesFromCode(slug: string) {
  return useQuery({ queryKey: [...authKey(slug), 'role-changes', 'from-code'], queryFn: () => authApi.roleChangesFromCode(slug), enabled: !!slug })
}

export function useUndoAuthRoleChange(slug: string) {
  return useDataMutation(authKey(slug), (id: string) => authApi.undoRoleChange(slug, id))
}

export function useDeleteAuthRole(slug: string) {
  return useDataMutation(authKey(slug), (v: { key: string; moveTo?: string }) => authApi.deleteRole(slug, v.key, v.moveTo))
}

export function useSaveAuthRolePermissions(slug: string) {
  return useDataMutation(authKey(slug), (roles: Record<string, string[]>) => authApi.saveRolePermissions(slug, roles))
}

export function useCreateAuthPermission(slug: string) {
  return useDataMutation(authKey(slug), (body: { key: string; name?: string; description?: string }) => authApi.createPermission(slug, body))
}

export function useDeleteAuthPermission(slug: string) {
  return useDataMutation(authKey(slug), (key: string) => authApi.deletePermission(slug, key))
}

/** One project's roles. */
export function useProjectRoles(slug: string) {
  return useQuery({ queryKey: keys.roleDefs(slug), queryFn: () => api.listRoleDefs(slug), enabled: !!slug })
}
