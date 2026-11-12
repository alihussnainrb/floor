// Typed client for the floord admin API. Types mirror crates/api/src/lib.rs.

export interface Project {
  id: string
  slug: string
  name: string
  hostnames: string[]
  created_at: string
  updated_at: string
}

export interface CreateProject {
  slug: string
  name: string
  hostnames: string[]
}

export interface UpdateProject {
  name?: string
  hostnames?: string[]
}

export interface SecretInfo {
  name: string
  version: number
  updated_at: string
}

export interface HealthCheck {
  name: string
  ok: boolean
  detail?: string
}

export interface Health {
  status: 'ok' | 'degraded'
  version: string
  checks?: HealthCheck[]
}

// Identity ------------------------------------------------------------------------------------

export interface Org {
  id: string
  slug: string
  name: string
  users: number
  projects: string[]
  created_at: string
}

export interface OrgRef {
  slug: string
  name: string
}

export type UserStatus = 'invited' | 'active' | 'disabled'

export interface ProjectRole {
  project: string
  role: string
}

export interface User {
  id: string
  email: string
  name: string
  org: OrgRef | null
  operator: boolean
  status: UserStatus
  roles: ProjectRole[]
  has_password: boolean
  created_at: string
  last_sign_in_at: string | null
  invite_expires_at: string | null
}

export interface UpdateUser {
  name?: string
  org?: string | null
  operator?: boolean
  status?: 'active' | 'disabled'
}

export interface RoleDef {
  role: string
  description: string
}

export interface CreateInvite {
  email: string
  name: string
  org: string | null
  operator: boolean
  roles: ProjectRole[]
}

export interface Link {
  kind: 'invite' | 'reset'
  path: string
  expires_at: string
}

export interface LinkInfo {
  kind: 'invite' | 'reset'
  email: string
  name: string
  org: string | null
  operator: boolean
  expires_at: string
}

export interface LoginResponse {
  token: string
  expires_at: string
  user: User
}

export type Me = { kind: 'admin_token' } | { kind: 'user'; user: User }

export interface SessionInfo {
  id: string
  kind: 'console' | 'sso'
  user_agent: string | null
  created_at: string
  last_seen_at: string
  expires_at: string
}

export interface UserEvent {
  at: string
  kind: string
  detail: string
  actor: string
}

// Sign-in clients (OIDC) ---------------------------------------------------------------------

export type ClientKind = 'web' | 'native' | 'service'

export interface OidcClient {
  id: string
  client_id: string
  name: string
  kind: ClientKind
  redirect_uris: string[]
  post_logout_redirect_uris: string[]
  has_secret: boolean
  created_at: string
  secret_rotated_at: string | null
}

export interface CreateClient {
  client_id: string
  name: string
  kind: ClientKind
  redirect_uris: string[]
  post_logout_redirect_uris: string[]
}

export interface AuthRequestInfo {
  client_name: string
  project_slug: string
  project_name: string
  return_host: string
  expires_at: string
}

// Data ----------------------------------------------------------------------------------------

export interface Database {
  project: string
  name: string
  role: string
  host: string
  extensions: string[]
  connection_limit: number
  size_bytes: number | null
  connections: number | null
  /** false: Floor has a record but the database is gone from the server. null: unknown. */
  present: boolean | null
  created_at: string
  created_by: string
  password_rotated_at: string | null
}

export interface CreateDatabase {
  extensions: string[]
  connection_limit?: number
}

export interface UpdateDatabase {
  add_extensions?: string[]
  connection_limit?: number
}

export interface Extension {
  name: string
  label: string
  /** null when the server can't install it. */
  version: string | null
}

export interface DatabaseServer {
  host: string
  reachable: boolean
  error: string | null
  version: string | null
  connections: number | null
  max_connections: number | null
  extensions: Extension[]
  databases: Database[]
  platform: { name: string; size_bytes: number; connections: number } | null
}

export interface Cache {
  project: string
  username: string
  key_prefix: string
  host: string
  clients: number | null
  present: boolean | null
  created_at: string
  created_by: string
  password_rotated_at: string | null
}

export interface CacheServer {
  configured: boolean
  host: string
  reachable: boolean
  error: string | null
  version: string | null
  used_memory_bytes: number | null
  max_memory_bytes: number | null
  clients: number | null
  caches: Cache[]
}

export interface Connection {
  url: string
  host: string
  username: string
  password: string
  /** The database name, or the Valkey key prefix. */
  namespace: string
}

export interface KvKey {
  key: string
  size: number
  content_type: string
  expires_at: string | null
  updated_at: string
}

export interface KvPage {
  keys: KvKey[]
  next: string | null
}

export interface KvNamespace {
  project: string
  keys: number
  bytes: number
  reads_per_minute: number
  cached_keys: number | null
}

export interface KvValue {
  body: ArrayBuffer
  contentType: string
}

export interface BlobObject {
  key: string
  size: number
  last_modified: string | null
  etag: string | null
}

export interface BlobPage {
  objects: BlobObject[]
  next: string | null
}

export interface SignedUrl {
  url: string
  method: string
  headers: Record<string, string>
  expires_at: string
}

export interface BlobRule {
  prefix: string
  delete_after_days: number
}

export interface BlobPrefix {
  project: string
  bytes: number | null
  objects: number | null
  rules: BlobRule[]
}

export interface BlobStore {
  configured: boolean
  provider: string
  bucket: string
  endpoint: string
  reachable: boolean
  error: string | null
  total_bytes: number | null
  total_objects: number | null
  scanned_at: string | null
  prefixes: BlobPrefix[]
}

export type JobState = 'waiting' | 'running' | 'done' | 'failed'

export interface Job {
  id: string
  project: string
  queue: string
  state: JobState
  payload: unknown
  attempts: number
  max_attempts: number
  run_at: string
  lease_until: string | null
  last_error: string | null
  dedupe_key: string | null
  source: string
  created_at: string
  finished_at: string | null
}

export interface QueueStats {
  project: string
  queue: string
  waiting: number
  scheduled: number
  running: number
  oldest_waiting_secs: number | null
  done_24h: number
  failed: number
}

export interface CronEntry {
  project: string
  name: string
  schedule: string
  timezone: string
  queue: string
  payload: unknown
  enabled: boolean
  next_run_at: string | null
  last_run_at: string | null
  last_job_state: JobState | null
  last_job_error: string | null
}

export interface PutCron {
  schedule: string
  timezone?: string
  queue: string
  payload: unknown
  enabled: boolean
}

export interface PlatformTask {
  name: string
  every: string
  last_finished_at: string | null
  last_duration_ms: number | null
  ok: boolean | null
  note: string | null
}

export interface CronOverview {
  entries: CronEntry[]
  platform: PlatformTask[]
}

export interface Backup {
  label: string
  kind: string
  started_at: string
  finished_at: string
  database_bytes: number
  stored_bytes: number
}

export interface BackupRun {
  kind: string
  started_at: string
  finished_at: string | null
  ok: boolean | null
  message: string | null
}

export interface RestoreDrill {
  at: string
  ok: boolean
  duration_secs: number
  backup_label: string | null
  target: string
  notes: string | null
  recorded_by: string
}

export interface BackupStatus {
  configured: boolean
  repository: string
  ok: boolean
  error: string | null
  backups: Backup[]
  restore_from: string | null
  archiving: {
    enabled: boolean
    last_archived_wal: string | null
    last_archived_at: string | null
    failed_count: number
    last_failed_wal: string | null
    last_failed_at: string | null
  } | null
  running: BackupRun | null
  last_run: BackupRun | null
  next_run_at: string | null
  drills: RestoreDrill[]
}

export interface IngestColumn {
  name: string
  type: string
  field?: string | null
}

export interface IngestRule {
  project: string
  name: string
  topic: string
  table: string
  columns: IngestColumn[]
  time_field: string | null
  retention_days: number | null
  enabled: boolean
  rows: number
  last_row_at: string | null
  rejected: number
  last_error: string | null
  last_error_at: string | null
}

export interface PutIngestRule {
  topic: string
  table: string
  columns: IngestColumn[]
  time_field?: string
  retention_days?: number
  enabled: boolean
}

// Devices -------------------------------------------------------------------------------------

export type DeviceStatus = 'pending' | 'active' | 'revoked'

export interface Device {
  id: string
  project: string
  hardware_id: string
  name: string
  kind: string
  status: DeviceStatus
  key_fingerprint: string
  labels: Record<string, unknown>
  claim_code_hint: string | null
  claim_code_registered: boolean
  firmware_version: string | null
  claimed_at: string
  approved_at: string | null
  approved_by: string | null
  last_token_at: string | null
  token_count: number
  mqtt_topics: string
  online: boolean
  connected_at: string | null
  last_seen_at: string | null
  client_ip: string | null
  health: Record<string, unknown> | null
  health_at: string | null
}

export interface ConfigSetting {
  key: string
  desired: unknown
  reported: unknown
  in_sync: boolean
}

export interface DeviceConfig {
  device: string
  version: number
  desired: Record<string, unknown>
  reported: Record<string, unknown> | null
  desired_at: string | null
  desired_by: string | null
  reported_at: string | null
  settings: ConfigSetting[]
  pending_since: string | null
}

export interface PatchConfig {
  set?: Record<string, unknown>
  remove?: string[]
}

export type CommandStatus = 'sent' | 'acked' | 'failed' | 'timed_out'

export interface DeviceCommand {
  id: string
  device: string
  name: string
  args: unknown
  status: CommandStatus
  timeout_secs: number
  sent_at: string
  sent_by: string
  answered_at: string | null
  result: unknown
  error: string | null
}

export interface SendCommand {
  name: string
  args?: unknown
  timeout_secs?: number
}

export interface ConnectionHistory {
  from: string
  to: string
  segments: { from: string; to: string; online: boolean; reason: string | null }[]
  connected_ratio: number
  drops: number
}

export interface UpdateDevice {
  name?: string
  kind?: string
  labels?: Record<string, unknown>
}

export interface ClaimCode {
  id: string
  hint: string
  label: string
  auto_approve: boolean
  max_uses: number | null
  uses: number
  created_by: string
  created_at: string
  expires_at: string | null
}

export interface CreateClaimCodes {
  count: number
  label: string
  auto_approve: boolean
  expires_in_days?: number
}

interface ErrorBody {
  error: { code: string; message: string }
}

// Webhooks ------------------------------------------------------------------------------------

export interface WebhookEndpoint {
  id: string
  project: string
  url: string
  description: string
  /** Event types or patterns (`device.*`); empty means every event. */
  events: string[]
  enabled: boolean
  secret_hint: string
  created_at: string
  created_by: string
  last_delivery_at?: string | null
  deliveries_24h: number
  delivered_24h: number
  failed: number
  retrying: number
}

export interface CreateWebhook {
  url: string
  description?: string
  events: string[]
}

export interface UpdateWebhook {
  url?: string
  description?: string
  events?: string[]
  enabled?: boolean
}

export interface WebhookSecret {
  endpoint: WebhookEndpoint
  secret: string
}

export type DeliveryStatus = 'pending' | 'delivered' | 'retrying' | 'failed'

export interface WebhookDelivery {
  id: string
  event_id: string
  event: string
  project: string
  endpoint_id: string
  url: string
  status: DeliveryStatus
  attempts: number
  created_at: string
  next_attempt_at?: string | null
  last_status_code?: number | null
  last_error?: string | null
  last_latency_ms?: number | null
  delivered_at?: string | null
}

export interface WebhookDeliveryDetail extends WebhookDelivery {
  body: unknown
  last_response?: string | null
}

// Messaging -----------------------------------------------------------------------------------

export type Channel = 'email' | 'whatsapp' | 'push'
export type MessageStatus = 'queued' | 'sending' | 'sent' | 'delivered' | 'read' | 'failed' | 'received'

export interface MessageEvent {
  status: MessageStatus
  at: string
  note?: string | null
}

export interface Message {
  id: string
  project?: string | null
  channel: Channel
  direction: 'out' | 'in'
  status: MessageStatus
  to: string
  from: string
  from_name: string
  template?: string | null
  template_version?: number | null
  lang?: string | null
  subject?: string | null
  preview: string
  attempts: number
  error?: string | null
  next_attempt_at?: string | null
  sent_by: string
  idempotency_key?: string | null
  number_id?: string | null
  created_at: string
  updated_at: string
  events: MessageEvent[]
}

export interface MessageDetail extends Message {
  text: string
  html?: string | null
  provider_ref?: string | null
  data?: Record<string, unknown> | null
  /** Push: each device it went to. */
  devices?: { token: string; device: string; platform?: string | null; status: 'sent' | 'delivered' | 'failed'; error?: string | null }[]
}

export interface MessageStats {
  total: number
  queued: number
  sent: number
  delivered: number
  read: number
  failed: number
  received: number
}

export interface TemplateVariable {
  name: string
  required: boolean
  sample: string
}

export interface TemplateContent {
  subject?: string | null
  text: string
  html?: string | null
}

export interface MessageTemplate {
  id: string
  project: string
  name: string
  channel: Channel
  description: string
  content: Record<string, TemplateContent>
  variables: TemplateVariable[]
  version: number
  updated_at: string
  updated_by: string
  sent_today: number
}

export interface PutTemplate {
  channel: Channel
  description: string
  content: Record<string, TemplateContent>
  variables: TemplateVariable[]
}

export interface DnsRecord {
  purpose: 'SPF' | 'DKIM' | 'DMARC'
  kind: string
  name: string
  value: string
  ok: boolean
}

export interface EmailDomain {
  id: string
  project?: string | null
  domain: string
  spf: 'pass' | 'missing' | 'mismatch'
  dkim: 'pass' | 'missing' | 'mismatch'
  dmarc?: string | null
  checked_at?: string | null
  check_error?: string | null
  can_send: boolean
  records: DnsRecord[]
  senders: string[]
}

export interface EmailSender {
  id: string
  project?: string | null
  address: string
  name: string
  domain: string
  can_send: boolean
}

export interface Suppression {
  address: string
  reason: 'bounce' | 'complaint' | 'manual'
  detail: string
  created_at: string
  created_by: string
}

export interface EmailOverview {
  configured: boolean
  relay: string
  enforce_dns: boolean
  sent_today: number
  bounce_rate_30d: number
  suppressed: number
  domains: EmailDomain[]
  senders: EmailSender[]
}

export type NumberStatus =
  | 'pending_link'
  | 'connected'
  | 'warming'
  | 'active'
  | 'paused'
  | 'reconnecting'
  | 'disconnected'
  | 'logged_out'
  | 'banned'

export interface WhatsappNumber {
  id: string
  project?: string | null
  label: string
  purpose: string
  role: 'primary' | 'backup'
  phone?: string | null
  push_name?: string | null
  status: NumberStatus
  link_status: string
  session: string
  last_error?: string | null
  paused_reason?: string | null
  linked_at?: string | null
  disconnected_at?: string | null
  reconnect_attempts: number
  warmup_starts_at?: string | null
  warmup_day?: number | null
  warmup_days: number
  cap_today: number
  sent_today: number
  full_cap: number
  quiet_hours: boolean
  pause_on_failures: boolean
  sent_7d: number
  delivered_7d: number
  replies_7d: number
  failed_7d: number
  last_activity_at?: string | null
  created_at: string
}

export interface NumberLink {
  status: NumberStatus
  link_status: string
  qr?: string | null
  phone?: string | null
  last_error?: string | null
}

export interface StartWarmup {
  start: 'midnight' | 'now'
  quiet_hours: boolean
  pause_on_failures: boolean
  role: 'primary' | 'backup'
}

export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.status = status
    this.code = code
  }
}

let token: string | null = null
let onUnauthorized: () => void = () => {}

export function configureApi(opts: { token: string | null; onUnauthorized: () => void }) {
  token = opts.token
  onUnauthorized = opts.onUnauthorized
}

async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  opts: { tokenOverride?: string; anonymous?: boolean; acceptStatus?: number[]; raw?: boolean } = {},
): Promise<T> {
  const auth = opts.anonymous ? null : (opts.tokenOverride ?? token)
  const res = await fetch(path, {
    method,
    headers: {
      ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
      ...(auth ? { authorization: `Bearer ${auth}` } : {}),
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  if (!res.ok && !opts.acceptStatus?.includes(res.status)) {
    const text = await res.text()
    let parsed: ErrorBody | null = null
    try {
      parsed = JSON.parse(text) as ErrorBody
    } catch {
      // not JSON (e.g. a proxy error page)
    }
    if (res.status === 401 && !opts.tokenOverride && !opts.anonymous) onUnauthorized()
    throw new ApiError(
      res.status,
      parsed?.error.code ?? 'http_error',
      parsed?.error.message ?? `floord returned ${res.status}`,
    )
  }
  if (res.status === 204) return undefined as T
  if (opts.raw) {
    const value: KvValue = {
      body: await res.arrayBuffer(),
      contentType: res.headers.get('content-type') ?? 'application/octet-stream',
    }
    return value as T
  }
  return (await res.json()) as T
}

const enc = encodeURIComponent
/** A key in a URL path: each segment escaped, slashes kept. */
const encKey = (key: string) => key.split('/').map(enc).join('/')
const qs = (params: Record<string, string | number | undefined>) => {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== '') q.set(k, String(v))
  return q.size ? `?${q}` : ''
}

export const api = {
  ready: () => request<Health>('GET', '/readyz', undefined, { acceptStatus: [503] }),

  /** Checks an admin token without storing it; used by the sign-in form. */
  verifyToken: (candidate: string) =>
    request<Project[]>('GET', '/v1/projects', undefined, { tokenOverride: candidate }),
  login: (email: string, password: string, remember: boolean) =>
    request<LoginResponse>(
      'POST',
      '/v1/auth/login',
      { email, password, remember },
      { anonymous: true },
    ),
  me: () => request<Me>('GET', '/v1/auth/me'),
  logout: () => request<void>('POST', '/v1/auth/logout'),
  linkInfo: (linkToken: string) =>
    request<LinkInfo>('GET', `/v1/auth/links/${enc(linkToken)}`, undefined, { anonymous: true }),
  redeemLink: (linkToken: string, password: string, name?: string) =>
    request<User>(
      'POST',
      `/v1/auth/links/${enc(linkToken)}`,
      { password, name },
      { anonymous: true },
    ),

  listProjects: () => request<Project[]>('GET', '/v1/projects'),
  getProject: (slug: string) => request<Project>('GET', `/v1/projects/${enc(slug)}`),
  createProject: (body: CreateProject) => request<Project>('POST', '/v1/projects', body),
  updateProject: (slug: string, body: UpdateProject) =>
    request<Project>('PATCH', `/v1/projects/${enc(slug)}`, body),
  deleteProject: (slug: string) => request<void>('DELETE', `/v1/projects/${enc(slug)}`),

  listSecrets: (slug: string) => request<SecretInfo[]>('GET', `/v1/projects/${enc(slug)}/secrets`),
  putSecret: (slug: string, name: string, value: string) =>
    request<SecretInfo>('PUT', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`, { value }),
  deleteSecret: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`),

  listRoleDefs: (slug: string) => request<RoleDef[]>('GET', `/v1/projects/${enc(slug)}/roles`),
  setRoleDefs: (slug: string, roles: RoleDef[]) =>
    request<RoleDef[]>('PUT', `/v1/projects/${enc(slug)}/roles`, { roles }),

  listOrgs: () => request<Org[]>('GET', '/v1/orgs'),
  createOrg: (slug: string, name: string) => request<Org>('POST', '/v1/orgs', { slug, name }),
  updateOrg: (slug: string, name: string) =>
    request<Org>('PATCH', `/v1/orgs/${enc(slug)}`, { name }),
  deleteOrg: (slug: string) => request<void>('DELETE', `/v1/orgs/${enc(slug)}`),

  listUsers: () => request<User[]>('GET', '/v1/users'),
  getUser: (id: string) => request<User>('GET', `/v1/users/${enc(id)}`),
  updateUser: (id: string, body: UpdateUser) =>
    request<User>('PATCH', `/v1/users/${enc(id)}`, body),
  deleteUser: (id: string) => request<void>('DELETE', `/v1/users/${enc(id)}`),
  setUserRoles: (id: string, roles: ProjectRole[]) =>
    request<User>('PUT', `/v1/users/${enc(id)}/roles`, { roles }),
  issueLink: (id: string) => request<Link>('POST', `/v1/users/${enc(id)}/link`),
  listSessions: (id: string) => request<SessionInfo[]>('GET', `/v1/users/${enc(id)}/sessions`),
  revokeSessions: (id: string) => request<void>('DELETE', `/v1/users/${enc(id)}/sessions`),
  listEvents: (id: string) => request<UserEvent[]>('GET', `/v1/users/${enc(id)}/events`),
  invite: (body: CreateInvite) =>
    request<{ user: User; link: Link }>('POST', '/v1/invites', body),

  listClients: (slug: string) => request<OidcClient[]>('GET', `/v1/projects/${enc(slug)}/clients`),
  createClient: (slug: string, body: CreateClient) =>
    request<{ client: OidcClient; secret?: string }>(
      'POST',
      `/v1/projects/${enc(slug)}/clients`,
      body,
    ),
  deleteClient: (slug: string, clientId: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/clients/${enc(clientId)}`),
  rotateClientSecret: (slug: string, clientId: string) =>
    request<{ secret: string }>(
      'POST',
      `/v1/projects/${enc(slug)}/clients/${enc(clientId)}/secret`,
    ),

  /** Hosted product sign-in (public). */
  authRequest: (id: string) =>
    request<AuthRequestInfo>('GET', `/v1/oidc/requests/${enc(id)}`, undefined, {
      anonymous: true,
    }),
  authRequestLogin: (id: string, email: string, password: string, remember: boolean) =>
    request<{ redirect: string }>(
      'POST',
      `/v1/oidc/requests/${enc(id)}/login`,
      { email, password, remember },
      { anonymous: true },
    ),
  listDevices: (params: { project?: string; status?: DeviceStatus } = {}) => {
    const q = new URLSearchParams()
    if (params.project) q.set('project', params.project)
    if (params.status) q.set('status', params.status)
    return request<Device[]>('GET', `/v1/devices${q.size ? `?${q}` : ''}`)
  },
  getDevice: (id: string) => request<Device>('GET', `/v1/devices/${enc(id)}`),
  deviceConfig: (slug: string, hw: string) =>
    request<DeviceConfig>('GET', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/config`),
  patchDeviceConfig: (slug: string, hw: string, body: PatchConfig) =>
    request<DeviceConfig>('PATCH', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/config`, body),
  deviceCommands: (slug: string, hw: string) =>
    request<DeviceCommand[]>('GET', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/commands`),
  sendCommand: (slug: string, hw: string, body: SendCommand) =>
    request<DeviceCommand>('POST', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/commands`, body),
  deviceConnection: (id: string, hours = 24) =>
    request<ConnectionHistory>('GET', `/v1/devices/${enc(id)}/connection?hours=${hours}`),
  updateDevice: (id: string, body: UpdateDevice) =>
    request<Device>('PATCH', `/v1/devices/${enc(id)}`, body),
  approveDevice: (id: string) => request<Device>('POST', `/v1/devices/${enc(id)}/approve`),
  revokeDevice: (id: string) => request<Device>('POST', `/v1/devices/${enc(id)}/revoke`),
  deleteDevice: (id: string) => request<void>('DELETE', `/v1/devices/${enc(id)}`),
  listClaimCodes: (slug: string) =>
    request<ClaimCode[]>('GET', `/v1/projects/${enc(slug)}/claim-codes`),
  createClaimCodes: (slug: string, body: CreateClaimCodes) =>
    request<{ codes: string[]; claim_codes: ClaimCode[] }>(
      'POST',
      `/v1/projects/${enc(slug)}/claim-codes`,
      body,
    ),
  deleteClaimCode: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/claim-codes/${enc(id)}`),
  databaseServer: () => request<DatabaseServer>('GET', '/v1/databases'),
  createDatabase: (slug: string, body: CreateDatabase) =>
    request<Database>('POST', `/v1/projects/${enc(slug)}/database`, body),
  updateDatabase: (slug: string, body: UpdateDatabase) =>
    request<Database>('PATCH', `/v1/projects/${enc(slug)}/database`, body),
  deleteDatabase: (slug: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/database?confirm=${enc(slug)}`),
  databaseConnection: (slug: string) =>
    request<Connection>('GET', `/v1/projects/${enc(slug)}/database/connection`),
  rotateDatabasePassword: (slug: string) =>
    request<Connection>('POST', `/v1/projects/${enc(slug)}/database/rotate-password`),
  cacheServer: () => request<CacheServer>('GET', '/v1/caches'),
  createCache: (slug: string) => request<Cache>('POST', `/v1/projects/${enc(slug)}/cache`),
  deleteCache: (slug: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/cache?confirm=${enc(slug)}`),
  cacheConnection: (slug: string) =>
    request<Connection>('GET', `/v1/projects/${enc(slug)}/cache/connection`),
  rotateCachePassword: (slug: string) =>
    request<Connection>('POST', `/v1/projects/${enc(slug)}/cache/rotate-password`),

  kvNamespaces: () => request<KvNamespace[]>('GET', '/v1/kv'),
  listKv: (slug: string, params: { prefix?: string; after?: string; limit?: number } = {}) =>
    request<KvPage>('GET', `/v1/projects/${enc(slug)}/kv${qs(params)}`),
  getKv: (slug: string, key: string) =>
    request<KvValue>('GET', `/v1/projects/${enc(slug)}/kv/${encKey(key)}`, undefined, {
      raw: true,
    }),
  deleteKv: (slug: string, key: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/kv/${encKey(key)}`),

  blobStore: () => request<BlobStore>('GET', '/v1/blobs'),
  scanBlobs: () => request<BlobStore>('POST', '/v1/blobs/scan'),
  listBlobs: (slug: string, params: { prefix?: string; after?: string; limit?: number } = {}) =>
    request<BlobPage>('GET', `/v1/projects/${enc(slug)}/blobs${qs(params)}`),
  blobDownloadUrl: (slug: string, key: string) =>
    request<SignedUrl>('POST', `/v1/projects/${enc(slug)}/blobs/download-url`, { key }),
  deleteBlob: (slug: string, key: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/blobs/objects/${encKey(key)}`),
  setBlobRules: (slug: string, rules: BlobRule[]) =>
    request<BlobRule[]>('PUT', `/v1/projects/${enc(slug)}/blob-rules`, rules),

  webhooks: () => request<WebhookEndpoint[]>('GET', '/v1/webhooks'),
  createWebhook: (slug: string, body: CreateWebhook) =>
    request<WebhookSecret>('POST', `/v1/projects/${enc(slug)}/webhooks`, body),
  updateWebhook: (slug: string, id: string, body: UpdateWebhook) =>
    request<WebhookEndpoint>('PATCH', `/v1/projects/${enc(slug)}/webhooks/${enc(id)}`, body),
  deleteWebhook: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/webhooks/${enc(id)}`),
  rotateWebhookSecret: (slug: string, id: string) =>
    request<WebhookSecret>('POST', `/v1/projects/${enc(slug)}/webhooks/${enc(id)}/secret`),
  testWebhook: (slug: string, id: string) =>
    request<{ delivery: string }>('POST', `/v1/projects/${enc(slug)}/webhooks/${enc(id)}/test`),
  deliveries: (params: { status?: DeliveryStatus; project?: string; limit?: number } = {}) =>
    request<WebhookDelivery[]>('GET', `/v1/webhooks/deliveries${qs(params)}`),
  delivery: (slug: string, id: string) =>
    request<WebhookDeliveryDetail>('GET', `/v1/projects/${enc(slug)}/webhook-deliveries/${enc(id)}`),
  redeliver: (slug: string, id: string) =>
    request<{ requeued: number }>(
      'POST',
      `/v1/projects/${enc(slug)}/webhook-deliveries/${enc(id)}/redeliver`,
    ),
  redeliverFailed: () =>
    request<{ requeued: number }>('POST', '/v1/webhooks/deliveries/redeliver-failed'),
  messages: (params: { status?: string; project?: string; limit?: number } = {}) =>
    request<Message[]>('GET', `/v1/messages${qs(params)}`),
  messageStats: () => request<MessageStats>('GET', '/v1/messages/stats'),
  message: (id: string) => request<MessageDetail>('GET', `/v1/messages/${enc(id)}`),
  retryMessage: (id: string) => request<Message>('POST', `/v1/messages/${enc(id)}/retry`),
  templates: () => request<MessageTemplate[]>('GET', '/v1/templates'),
  putTemplate: (slug: string, name: string, body: PutTemplate) =>
    request<MessageTemplate>('PUT', `/v1/projects/${enc(slug)}/templates/${enc(name)}`, body),
  deleteTemplate: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/templates/${enc(name)}`),
  testTemplate: (slug: string, name: string, body: { to: string; lang?: string }) =>
    request<Message>('POST', `/v1/projects/${enc(slug)}/templates/${enc(name)}/test`, body),
  email: () => request<EmailOverview>('GET', '/v1/email'),
  addEmailDomain: (body: { domain: string; project?: string }) =>
    request<EmailDomain>('POST', '/v1/email/domains', body),
  checkEmailDomain: (id: string) => request<EmailDomain>('POST', `/v1/email/domains/${enc(id)}/check`),
  removeEmailDomain: (id: string) => request<void>('DELETE', `/v1/email/domains/${enc(id)}`),
  addEmailSender: (body: { address: string; name: string; project?: string }) =>
    request<EmailSender>('POST', '/v1/email/senders', body),
  removeEmailSender: (id: string) => request<void>('DELETE', `/v1/email/senders/${enc(id)}`),
  suppressions: () => request<Suppression[]>('GET', '/v1/email/suppressions'),
  addSuppression: (body: { address: string; detail: string }) =>
    request<void>('POST', '/v1/email/suppressions', body),
  removeSuppression: (address: string) =>
    request<void>('DELETE', `/v1/email/suppressions/${enc(address)}`),
  numbers: () => request<WhatsappNumber[]>('GET', '/v1/whatsapp/numbers'),
  addNumber: (body: { label: string; project?: string; purpose: string; role: 'primary' | 'backup' }) =>
    request<WhatsappNumber>('POST', '/v1/whatsapp/numbers', body),
  updateNumber: (
    id: string,
    body: Partial<{ label: string; purpose: string; project: string; role: string; quiet_hours: boolean; pause_on_failures: boolean; full_cap: number }>,
  ) => request<WhatsappNumber>('PATCH', `/v1/whatsapp/numbers/${enc(id)}`, body),
  removeNumber: (id: string) => request<void>('DELETE', `/v1/whatsapp/numbers/${enc(id)}`),
  numberLink: (id: string) => request<NumberLink>('GET', `/v1/whatsapp/numbers/${enc(id)}/link`),
  pairingCode: (id: string, phone: string) =>
    request<{ code: string }>('POST', `/v1/whatsapp/numbers/${enc(id)}/pairing-code`, { phone }),
  startWarmup: (id: string, body: StartWarmup) =>
    request<WhatsappNumber>('POST', `/v1/whatsapp/numbers/${enc(id)}/warmup`, body),
  skipWarmup: (id: string) => request<WhatsappNumber>('POST', `/v1/whatsapp/numbers/${enc(id)}/skip-warmup`),
  pauseNumber: (id: string, paused: boolean) =>
    request<WhatsappNumber>('POST', `/v1/whatsapp/numbers/${enc(id)}/pause`, { paused }),
  reconnectNumber: (id: string) => request<WhatsappNumber>('POST', `/v1/whatsapp/numbers/${enc(id)}/reconnect`),
  relinkNumber: (id: string) => request<WhatsappNumber>('POST', `/v1/whatsapp/numbers/${enc(id)}/relink`),
  ingestRules: () => request<IngestRule[]>('GET', '/v1/ingest'),
  putIngestRule: (slug: string, name: string, body: PutIngestRule) =>
    request<IngestRule>('PUT', `/v1/projects/${enc(slug)}/ingest/${enc(name)}`, body),
  deleteIngestRule: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/ingest/${enc(name)}`),
  backups: () => request<BackupStatus>('GET', '/v1/backups'),
  startBackup: (kind?: 'full' | 'diff') => request<BackupRun>('POST', '/v1/backups', { kind }),
  queues: () => request<QueueStats[]>('GET', '/v1/queues'),
  listJobs: (slug: string, queue: string, params: { state?: JobState; limit?: number } = {}) =>
    request<Job[]>('GET', `/v1/projects/${enc(slug)}/queues/${enc(queue)}/jobs${qs(params)}`),
  retryJob: (slug: string, id: string) =>
    request<Job>('POST', `/v1/projects/${enc(slug)}/jobs/${enc(id)}/retry`),
  deleteJob: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/jobs/${enc(id)}`),
  cron: () => request<CronOverview>('GET', '/v1/cron'),
  putCron: (slug: string, name: string, body: PutCron) =>
    request<CronEntry>('PUT', `/v1/projects/${enc(slug)}/cron/${enc(name)}`, body),
  runCron: (slug: string, name: string) =>
    request<unknown>('POST', `/v1/projects/${enc(slug)}/cron/${enc(name)}/run`),
  deleteCron: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/cron/${enc(name)}`),
}

export function errorMessage(err: unknown) {
  if (err instanceof ApiError) return err.message
  if (err instanceof TypeError) return 'Cannot reach floord. Is it running?'
  return err instanceof Error ? err.message : String(err)
}
