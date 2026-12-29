// Typed client for the floord admin API. Types mirror crates/floor/src/api.rs (floor::api).

import { rememberColors } from '@/lib/colors'

export interface Project {
  id: string
  slug: string
  name: string
  hostnames: string[]
  /** `#rrggbb`, or null: the console picks one from the slug. */
  color: string | null
  /** For an environment (`sac-staging`), the project it belongs to (`sac`). */
  parent: string | null
  /** `production` for a project itself, else the environment's name (`staging`). */
  environment: string
  /** The team (organization slug) it belongs to. */
  org?: string | null
  /** IANA zone its schedules and its days are read in. */
  timezone: string
  created_at: string
  updated_at: string
}

export interface CreateProject {
  slug: string
  name: string
  hostnames: string[]
}

export interface CreateEnvironment {
  /** Lowercase, e.g. `staging`. */
  name: string
  /** Left out, each of the project's addresses becomes `<name>.<address>`. */
  hostnames?: string[]
}

export interface UpdateProject {
  name?: string
  hostnames?: string[]
  /** `#rrggbb`, or "" to go back to the colour picked from the slug. */
  color?: string
  timezone?: string
}

/** A value apps read while they run. Only a plain one (`secret` false) carries its value. */
export interface SecretInfo {
  name: string
  version: number
  updated_at: string
  secret: boolean
  value?: string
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
  /** The projects it owns. */
  projects: string[]
  status: 'active' | 'suspended'
  created_by: string
  approved_by: string | null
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
  /** Floor's super admins: everything in the console. */
  operator: boolean
  /** A customer: their own team's projects. */
  customer: boolean
  team_role: 'owner' | 'developer' | null
  passkeys: number
  github: string | null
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
  /** Their role in their team, which lets them use the console; null takes the console away. */
  team_role?: 'owner' | 'developer' | null
  status?: 'active' | 'disabled'
}

export interface RoleDef {
  role: string
  description: string
}

/** One of a project's roles, and how many of its users hold it. */
export interface RoleInUse extends RoleDef {
  users: number
}

/** `replace`: for a role the list leaves out, the one its people get instead. */
export interface SetRoleDefs {
  roles: RoleDef[]
  replace?: Record<string, string>
}

export interface CreateInvite {
  email: string
  name: string
  org: string | null
  /** With a team: they use the console for its projects. Without: products only. */
  team_role?: 'owner' | 'developer'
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
  /** The account uses the console, not only products. */
  customer?: boolean
  expires_at: string
}

export interface SignInMethods {
  password: boolean
  passkey: boolean
  email_link: boolean
  github: boolean
}

/** A passkey on the signed-in operator's account. */
export interface Passkey {
  id: string
  name: string
  /** Synced across their devices (iCloud Keychain, Google Password Manager, …). */
  synced: boolean
  created_at: string
  last_used_at: string | null
}

/** `PublicKeyCredentialRequestOptions` as floord sends it: binary fields in base64url. */
export interface PasskeyRequestOptions {
  challenge: string
  rpId: string
  timeout: number
  userVerification: UserVerificationRequirement
  allowCredentials: { type: 'public-key'; id: string }[]
}

/** `PublicKeyCredentialCreationOptions` as floord sends it: binary fields in base64url. */
export interface PasskeyCreationOptions {
  challenge: string
  rp: { id: string; name: string }
  user: { id: string; name: string; displayName: string }
  pubKeyCredParams: { type: 'public-key'; alg: number }[]
  timeout: number
  attestation: AttestationConveyancePreference
  authenticatorSelection: AuthenticatorSelectionCriteria
  excludeCredentials: { type: 'public-key'; id: string; transports?: string[] }[]
}

export interface PasskeyAssertion {
  id: string
  client_data_json: string
  authenticator_data: string
  signature: string
  user_handle: string | null
}

export interface PasskeyAttestation {
  client_data_json: string
  attestation_object: string
  transports: string[]
}

export interface LoginResponse {
  token: string
  expires_at: string
  user: User
}

export type Me = { kind: 'admin_token' } | { kind: 'user'; user: User }

/** Someone in a customer's team. */
export interface TeamMember {
  id: string
  name: string
  email: string
  role: TeamRole
  /** `invited` until they use their link. */
  status: 'invited' | 'active'
  last_sign_in_at: string | null
  created_at: string
}

export type TeamRole = 'owner' | 'developer'

/** A `floor login` waiting for someone to approve it. */
export interface CliLogin {
  user_code: string
  /** The machine's name, as the CLI told it. */
  host: string
  created_at: string
  expires_at: string
}

/** A customer's team, as its people see it. */
export interface Team {
  slug: string
  name: string
  /** The caller's own role. */
  role: TeamRole
  you: string
  members: TeamMember[]
}

/** An invite: the link comes back only when Floor couldn't email it. */
export interface TeamInvited {
  member: TeamMember
  emailed: boolean
  link?: string
}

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
  /** An AI tool (MCP client) signing in to Floor itself; only operators can finish it. */
  platform: boolean
  /** For an AI tool: floor:read or floor:write. */
  scope: string
  /** For an AI tool: exactly where the browser goes back to. */
  return_to: string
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

/** Keys that start the same way, up to the first `:` or `/`; an empty prefix has neither. */
export interface KvPrefix {
  prefix: string
  keys: number
  bytes: number
  expiring: number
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

export type CallKind = 'request' | 'mqtt' | 'device' | 'event' | 'job' | 'cron'
export type CallResult = 'running' | 'ok' | 'rejected' | 'failed' | 'retried' | 'dropped' | 'left'

/** One call of a project's functions, as in a list. Floor keeps each for 24 hours. */
export interface FunctionCall {
  id: string
  /** The same, short: `req_…`, `evt_…` or `job_…`. An event's tries have one name. */
  name: string
  at: string
  kind: CallKind
  /** A request's path, or the handler. */
  what: string
  /** What an event was about: a device, `zone 6`. */
  about: string | null
  method: string | null
  result: CallResult
  /** What it answered with. */
  status: number | null
  /** What went wrong. */
  why: string | null
  /** The event's id, the same for all its tries; a job's own. */
  event: string | null
  attempt: number
  max_attempts: number
  took_ms: number
  queue_ms: number
  /** How long it waited for an instance to start; null when one ran already. */
  start_ms: number | null
  ran_ms: number | null
}

export interface FunctionCallDetail extends FunctionCall {
  /** Every try of the event, newest first, this one among them. */
  tries: FunctionCall[]
  instance_since: string | null
  /** Others that waited for the same start. */
  waited_with: number | null
  deployment: string
  commit_sha: string | null
  caller: { kind: 'user' | 'service' | 'device'; id: string; name: string | null } | null
  /** The start of the caller's `User-Agent`. */
  agent: string | null
  /** The start of an event, as the handler got it. A request's isn't kept. */
  body: string | null
  body_bytes: number | null
  lines: { at: string; level?: 'debug' | 'info' | 'warn' | 'error'; text: string }[]
  /** Lines before those that weren't kept. */
  lines_lost: number
}

export interface FunctionCalls {
  /** Newest first. */
  calls: FunctionCall[]
  /** `before` for the next page. */
  next: string | null
  /** Calls of the last day that weren't kept: the project had more than its share. */
  left_out: number
}

export interface FunctionCallQuery {
  limit?: number
  before?: string
  kind?: string
  result?: string
  cold?: boolean
  q?: string
}

/** What a project's functions used on one UTC day. */
export interface FunctionsDay {
  /** `2026-12-24`. */
  day: string
  calls: number
  starts: number
  cpu_ms: number
  /** Memory times how long: 256 MB for a minute is 15,360. */
  memory_mb_s: number
}

export interface FunctionHandler {
  name: string
  kind: CallKind
  waiting: number
  ok: number
  retried: number
  dropped: number
  rejected: number
}

export interface FunctionsStatus {
  /** The version that's live; null when nothing runs as functions. */
  live: {
    deployment: string
    target: string
    commit_sha: string
    since: string
    /** Where its requests come from, with the path they start with. */
    url: string | null
    runtime: 'bun' | 'native'
    routes: { method: string; path: string; access: { public?: true } }[]
    memory_mb: number
    cpu: number
    /** The hosts it may reach; null means any. */
    outbound: string[] | null
    concurrency: number
    idle_secs: number
  } | null
  /** Set while the team's plan holds calls back: none runs, or a few a second do. */
  held_back: 'stopped' | 'slowed' | null
  events: {
    /** The machine whose `floor dev` gets the events for now. */
    dev?: string
    in_flight: number
    waiting: number
    /** Why no instance runs, while events wait for one that doesn't start. */
    not_running: string | null
    /** Since when the handlers' counts count. */
    counted_since: string
    handlers: FunctionHandler[]
  } | null
  instances: { deployment: string; state: 'starting' | 'running' | 'stopping'; since: string; in_use: number; memory_mb: number; memory_used_mb: number | null }[]
  /** The last days that they ran, today first. */
  usage: FunctionsDay[]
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
  /** That is the project's zone, and changes with it. */
  follows_project: boolean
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
  /** Left out, the project's. */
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
  /** false: on the server's own disk, with the data. null until floord has asked pgBackRest. */
  off_server: boolean | null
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

/** One thing done on a device through Floor Connect: who did it, and how it ended. */
export interface ConnectSession {
  id: string
  hardware_id: string
  /** `check` is the health check; `read` and `write` are files; `screen` is live. */
  kind: 'shell' | 'command' | 'logs' | 'check' | 'read' | 'write' | 'screen' | 'screenshot'
  /** The command, the file's path, or the service whose logs were read. */
  what: string | null
  actor: string
  /** The AI tool that did it for them, by the name it gives. */
  ai_tool: string | null
  started_at: string
  connected_at: string | null
  ended_at: string | null
  end_reason: string | null
  exit_code: number | null
  /** Bytes sent to the device: typed, or a file's. */
  bytes_in: number
  /** Bytes the device sent back. */
  bytes_out: number
}

/** Whether a device answers Floor Connect now. */
export interface ConnectInfo {
  online: boolean
  answers: boolean
  /** It shows its screen. */
  screen: boolean
  /** The project lets AI tools run commands, change files, open shells and see the screen. */
  ai_tools: boolean
  open: number
}

/** A project's switch for AI tools on its devices. */
export interface ConnectSettings {
  ai_tools: boolean
  changed_at: string | null
  /** Their email. */
  changed_by: string | null
  can_change: boolean
}

export interface ConnectStarted {
  session: string
  /** The WebSocket path (same origin) with its single-use ticket. */
  path: string
  expires_at: string
}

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
  /** The version of its type's definition the device says it speaks. */
  type_version: number | null
  /** The URL it last signed in at: its project's address, or Floor's. */
  address?: string | null
  /** The hostname it last connected to MQTT at. */
  mqtt_host?: string | null
  /** When it last sent faster than Floor takes messages, and was made to wait. */
  slowed_at?: string | null
  /** When Floor last dropped a QoS 0 message of its for that reason. */
  dropped_at?: string | null
  /** How many it has dropped in all. */
  dropped_messages?: number
}

/** Which devices a list or its counts are about; what's left out matches any. */
export interface DeviceFilter {
  status?: DeviceStatus
  /** Approved devices that are connected, or that aren't. */
  online?: boolean
  /** Part of the hardware id, name, type, firmware version or a label. */
  search?: string
  /** An organization's slug. */
  org?: string
  firmware?: string
  kind?: string
}

export interface DevicePageQuery extends DeviceFilter {
  /** `attention`: waiting, offline (the longest gone first), online, revoked. `recent`: the last heard from first. */
  sort?: 'id' | 'attention' | 'recent'
  /** At most 500. */
  limit: number
  cursor?: string
}

export interface DevicePage {
  devices: Device[]
  /** The next page's cursor. */
  next: string | null
}

export interface FleetCount {
  name: string
  devices: number
}

/** How many devices match, without the devices. */
export interface FleetCounts {
  total: number
  online: number
  offline: number
  pending: number
  revoked: number
  kinds: FleetCount[]
  firmware: FleetCount[]
  orgs: FleetCount[]
}

/** Where a device is in its project's list, and the ones beside it. */
export interface DeviceNeighbors {
  at: number
  total: number
  prev: { id: string; hardware_id: string } | null
  next: { id: string; hardware_id: string } | null
}

// --- device types and telemetry ---

export type FieldKind = 'float' | 'int' | 'counter' | 'bool'

export interface TelemetryField {
  name: string
  unit?: string
  type: FieldKind
  expect?: [number, number]
  expect_on?: [number, number]
  expect_off?: [number, number]
  alert_over?: number
  alert_under?: number
  alert_for_secs?: number
  from?: string
  mul?: number
  div?: number
  renamed_from?: string
  note?: string
}

export type SettingKind = 'bool' | 'int' | 'float' | 'string' | 'duration' | 'schedule' | 'enum'

export interface SettingDef {
  name: string
  type: SettingKind
  default?: unknown
  range?: [unknown, unknown]
  values?: string[]
  note?: string
}

export interface CommandArg {
  name: string
  type: 'int' | 'float' | 'bool' | 'string' | 'duration'
  min?: number
  max?: number
}

export interface CommandDef {
  name: string
  args: CommandArg[]
  timeout_secs?: number
  retries?: number
  confirm: boolean
  note?: string
}

export interface TypeDefinition {
  name: string
  version: number
  description: string
  telemetry: TelemetryField[]
  settings: SettingDef[]
  commands: CommandDef[]
}

export type TypeChange = 'first' | 'compatible' | 'breaking'

export interface DeviceType {
  slug: string
  name: string
  description: string
  version: number
  fields: number
  settings: number
  commands: number
  devices: number
  published_at: string
  published_by: string
}

export interface TypeVersion {
  version: number
  change: TypeChange
  changes: string[]
  published_by: string
  published_at: string
  devices: number
}

export interface DeviceTypeDetail {
  slug: string
  definition: TypeDefinition
  source: string
  versions: TypeVersion[]
  devices: number
  devices_unversioned: number
  now: { field: string; median: number; devices: number }[]
}

export interface TypeCheck {
  definition: TypeDefinition
  change: TypeChange
  changes: string[]
  devices_behind: number
}

export type Aggregate = 'avg' | 'min' | 'max' | 'sum' | 'count'

export interface TelemetryQuery {
  field: string
  agg?: Aggregate
  /** `type`, `device` or `label:<key>`. */
  group_by?: string
  type?: string
  labels?: Record<string, string>
  devices?: string[]
  range?: '1h' | '6h' | '24h' | '7d' | '30d'
  compare_usual?: boolean
}

export interface GroupNow {
  devices: number
  reporting: number
  avg: number | null
  min: number | null
  min_device: string | null
  max: number | null
  max_device: string | null
}

export interface TelemetryGroup {
  key: string
  points: [number, number][]
  usual?: [number, number][]
  vs_usual?: number
  now: GroupNow
}

export interface TelemetryResult {
  field: string
  unit: string | null
  agg: Aggregate
  tier: 'raw' | '5m' | '1h'
  bucket_secs: number
  from: string
  to: string
  groups: TelemetryGroup[]
  sql: string
  took_ms: number
}

export interface TelemetryCatalog {
  fields: { name: string; unit: string | null; type: FieldKind; types: string[] }[]
  types: { slug: string; name: string }[]
  label_keys: string[]
}

// --- device positions and geofences ---

export type PositionSource = 'reported' | 'set' | 'none'

/** How a device type's devices get a position. */
export interface TypePosition {
  source: PositionSource
  /** Telemetry fields, for `reported`. */
  lat?: string
  lon?: string
  accuracy?: string
  heading?: string
  speed?: string
  keep_days: number
  min_move_m: number
}

export interface TypePositionDetail {
  position: TypePosition
  /** Never saved: `position` is what Floor suggests. */
  saved: boolean
  devices: number
  placed: number
  reported_1h: number
  /** The device whose position is oldest, and when (unix seconds). */
  stalest?: [string, number]
}

export interface MapDevice {
  id: string
  hardware_id: string
  name: string
  kind: string
  online: boolean
  alerting: boolean
  lat: number
  lon: number
  accuracy_m: number | null
  heading: number | null
  speed_kmh: number | null
  source: PositionSource
  ts: string
  geofences: string[]
  alerts: string[]
  last_seen_at?: string | null
  site?: string | null
}

export interface MapType {
  slug: string
  name: string
  source: PositionSource
  devices: number
  placed: number
  /** Telemetry fields that look like a latitude and longitude. */
  suggested?: [string, string]
}

export type GeofenceShape = 'polygon' | 'circle'

export interface GeofenceInput {
  title: string
  shape: GeofenceShape
  /** A polygon's corners or a circle's centre, as [lon, lat]. */
  points: [number, number][]
  radius_m?: number
  device_type?: string
  dwell_secs: number
  name?: string
}

export interface GeofenceRule {
  name: string
  inside: boolean
  for_secs: number
  enabled: boolean
}

export interface Geofence {
  name: string
  title: string
  shape: GeofenceShape
  points: [number, number][]
  radius_m: number | null
  device_type: string | null
  dwell_secs: number
  area_m2: number
  inside: number
  crossings_today: number
  rules: GeofenceRule[]
  updated_by: string
  updated_at: string
}

export interface Crossing {
  geofence: string
  geofence_title: string
  device: string
  arrived: boolean
  at: string
}

export interface TrailPoint {
  lat: number
  lon: number
  speed_kmh: number | null
  ts: string
}

export interface MapView {
  lat: number
  lon: number
  zoom: number
}

export interface MapSettings {
  basemap: 'openfreemap' | 'style'
  style_url?: string
  style_key?: string
  theme: 'light' | 'dark' | 'auto'
  start_view?: MapView
  units: 'km' | 'mi'
}

export interface ProjectMap {
  devices: MapDevice[]
  geofences: Geofence[]
  types: MapType[]
  settings: MapSettings
}

export interface TelemetryRetention {
  raw_days: number
  rollup_days: number
  hourly_days: number | null
  updated_by?: string
}

export type CompareOp = 'lt' | 'le' | 'gt' | 'ge' | 'eq' | 'ne' | 'outside' | 'inside'

export type RuleAction =
  | { type: 'open_alert'; severity?: AlertSeverity; title: string }
  | { type: 'notify'; channel: Channel; to: string; template?: string }
  | { type: 'webhook'; event: string }

/** A device rule: when a field of a device type holds a condition long enough, act per device. */
export interface RuleDefinition {
  name: string
  enabled: boolean
  severity: AlertSeverity
  description: string
  /** A telemetry field, or (with `telemetry` empty) devices' side of a geofence: the condition is then `eq` 1 (inside) or 0 (outside). */
  trigger: { telemetry: string; geofence?: string; device_type?: string }
  condition: {
    op: CompareOp
    value: number
    value2?: number
    for_secs: number
    only_if?: string
    gap_secs?: number
  }
  group: { clear_after_secs: number }
  actions: RuleAction[]
}

/** The rule as TOML or as fields; Floor answers with both. */
export interface RuleInput {
  source?: string
  definition?: RuleDefinition
  layout?: unknown
}

export interface RuleChecked {
  definition: RuleDefinition
  source: string
  devices: number
}

export interface RuleFiring {
  device: string
  title: string
  value: number | null
  since: string
  fired_at: string
  cleared_at: string | null
  actions: string[]
  labels: Record<string, unknown>
}

export interface RuleSummary {
  name: string
  enabled: boolean
  severity: AlertSeverity
  description: string
  trigger: { telemetry: string; geofence?: string; device_type?: string }
  version: number
  firing: number
  fired_30d: number
  updated_by: string
  updated_at: string
}

export interface RuleDetail {
  definition: RuleDefinition
  source: string
  layout: unknown
  version: number
  updated_by: string
  updated_at: string
  devices: number
  readings_24h: number
  firing: RuleFiring[]
  recent: RuleFiring[]
  fired_30d: number
  versions: { version: number; changed_by: string; changed_at: string }[]
}

export interface RuleTestResult {
  hours: number
  devices: number
  readings: number
  truncated: boolean
  took_ms: number
  fires: RuleFiring[]
  /** [unix seconds, devices firing] per slice. */
  timeline: [number, number][]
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

/** How many of a project's devices were online over a window (the home's chart). */
export interface FleetOnline {
  from: string
  to: string
  /** Seconds between points. */
  step: number
  points: { at: string; online: number }[]
  /** Approved devices now. */
  joined: number
  lowest: { at: string; online: number } | null
}

/** The SQL editor (Data › SQL editor): what one statement gave back. Values are Postgres's text. */
export interface SqlResult {
  columns: { name: string; type: string }[]
  rows: (string | null)[][]
  row_count: number
  truncated: boolean
  more?: boolean
  rows_affected: number
  ms: number
  error: { message: string; code: string | null; line: number | null; column: number | null } | null
  /** A write held for a commit, until expires_at. */
  pending: { id: string; expires_at: string } | null
}

export interface SqlTable {
  schema: string
  name: string
  kind: string
  rows_estimate: number | null
  /** On disk, indexes included; null for a view. */
  size_bytes: number | null
  columns: { name: string; type: string; nullable: boolean; primary_key: boolean }[]
}

export interface SavedQuery {
  id: string
  name: string
  sql: string
  created_by: string
  updated_by: string
  created_at: string
  updated_at: string
}

export interface SqlRunRecord {
  id: number
  actor: string
  sql: string
  mode: 'read' | 'write' | 'explain'
  outcome: 'ok' | 'error' | 'pending' | 'committed' | 'rolled_back' | 'expired'
  rows: number
  ms: number
  error: string | null
  at: string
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
  group_id: string | null
}

export interface CreateClaimCodes {
  count: number
  label: string
  auto_approve: boolean
  expires_in_days?: number
  /** A claim-code enrollment group the codes admit into. */
  group_id?: string
}

// Provisioning --------------------------------------------------------------------------------

export type CaState = 'trusted' | 'retiring' | 'blocked'

export interface CertificateAuthority {
  id: string
  name: string
  fingerprint: string
  subject: string
  not_after: string
  state: CaState
  devices: number
  created_by: string
  created_at: string
}

export type EnrollmentMethod = 'certificate' | 'claim_code'

export interface EnrollmentGroup {
  id: string
  name: string
  description: string
  method: EnrollmentMethod
  ca_id: string | null
  ca_name: string | null
  hardware_prefix: string
  device_type: string | null
  slots: number | null
  used: number
  codes_unused: number
  enabled: boolean
  last_enrolled_at: string | null
  created_by: string
  created_at: string
}

export interface CreateEnrollmentGroup {
  name: string
  description?: string
  method: EnrollmentMethod
  ca_id?: string
  hardware_prefix?: string
  device_type?: string
  slots?: number
}

export interface UpdateEnrollmentGroup {
  name?: string
  description?: string
  hardware_prefix?: string
  device_type?: string | null
  slots?: number | null
  enabled?: boolean
}

export interface QuarantinedDevice {
  id: string
  hardware_id: string
  kind: string
  reason: string
  key_fingerprint: string
  claim_code_hint: string | null
  cert_subject: string | null
  cert_issuer: string | null
  ca_name: string | null
  attempts: number
  client_ip: string | null
  first_seen_at: string
  last_attempt_at: string | null
}

export type EnrollmentOutcome = 'enrolled' | 'quarantined' | 'approved' | 'rejected' | 'refused'

export interface EnrollmentEvent {
  id: string
  at: string
  hardware_id: string
  device_id: string | null
  group: string | null
  outcome: EnrollmentOutcome
  detail: string
  actor: string | null
  count: number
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

export type Channel = 'email' | 'sms' | 'push' | 'whatsapp'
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
  /** The provider it went out through; none for Floor's built-in email and push. */
  provider?: string | null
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
  devices?: { token: string; kind: PushKind; device: string; platform?: string | null; status: 'sent' | 'delivered' | 'failed'; error?: string | null }[]
}

export interface MessageFilter {
  status?: string
  channel?: string
  /** Looked for in the addresses, the template and the subject. */
  q?: string
}

export interface MessageStats {
  total: number
  queued: number
  sent: number
  delivered: number
  read: number
  failed: number
  received: number
  /** Messages the project sent in the last 24 hours, whatever became of them. */
  sent_24h: number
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

export type PushKind = 'expo' | 'fcm' | 'apns'
export type ProviderKind =
  | 'smtp'
  | 'resend'
  | 'ses'
  | 'postmark'
  | 'twilio'
  | 'vonage'
  | 'webhook'
  | 'expo'
  | 'fcm'
  | 'apns'
  | 'whatsapp_cloud'
export type ProviderRole = 'main' | 'backup' | 'off'

/** One of a project's providers. Secrets are never returned: `secrets` names the ones set. */
export interface MessageProvider {
  id: string
  project: string
  channel: Channel
  kind: ProviderKind
  name: string
  role: ProviderRole
  settings: Record<string, string | number>
  secrets: string[]
  checked_at?: string | null
  check_error?: string | null
  /** A WhatsApp number's state at Meta and its webhook, for `whatsapp_cloud` providers. */
  whatsapp?: WhatsappNumber | null
  created_at: string
  updated_at: string
}

/** A number's state, from Meta's view of it. */
export type WhatsappStatus = 'connected' | 'pending' | 'flagged' | 'restricted' | 'unreachable'

/** A WhatsApp number (a `whatsapp_cloud` provider) as Meta describes it, and where Meta sends its webhooks. */
export interface WhatsappNumber {
  phone_number_id: string
  waba_id: string
  /** `+92 345 5550977`, as Meta shows it. */
  display_phone_number: string | null
  verified_name: string | null
  /** `GREEN`, `YELLOW`, `RED` or `UNKNOWN`. */
  quality_rating: string | null
  status: WhatsappStatus
  /** Meta's own word for the number's state. */
  meta_status: string | null
  /** Meta's review of the display name. */
  name_status: string | null
  last_error: string | null
  checked_at: string | null
  /** The callback URL to paste into the Meta app. */
  webhook_url: string
  verify_token: string
  webhook_verified_at: string | null
  subscribed_at: string | null
  last_event_at: string | null
  sent_7d: number
  delivered_7d: number
  replies_7d: number
  failed_7d: number
}

/** What an inbound WhatsApp message carried (`MessageDetail.data`). */
export interface WhatsappInbound {
  type: 'text' | 'image' | 'document' | (string & {})
  caption: string | null
  media: null | {
    id: string | null
    mimetype: string
    filename: string | null
    size: number | null
    /** Why the file wasn't kept. */
    error?: 'too_large' | 'unavailable' | 'not_kept' | (string & {})
  }
}

/** Add a provider (`kind` set) or change one. Secrets left out stay; settings replace the old. */
export interface PutProvider {
  kind?: ProviderKind
  name?: string
  role?: ProviderRole
  settings?: Record<string, string | number>
  secrets?: Record<string, string>
}

export interface MessagingOverview {
  providers: MessageProvider[]
  builtin_email: { available: boolean; from?: string | null; used_this_month: number; monthly_limit: number }
  /** Expo push without a provider of the project's own. */
  builtin_push: boolean
  /** Whether a project can add WhatsApp numbers (always, with Meta's Cloud API). */
  whatsapp?: boolean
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


/** What an admin panel session needs before it opens: a code, a passkey, setting an app up, or nothing. */
export type AdminNext = 'totp' | 'passkey' | 'setup_totp' | 'done'

export interface AdminSignedIn {
  token: string
  expires_at: string
  next: AdminNext
}

export interface AdminMe {
  id: string
  email: string
  name: string
  totp: boolean
  passkeys: number
  github: string | null
  next: AdminNext
}

export interface SuperUser {
  id: string
  email: string
  name: string
  status: 'invited' | 'active' | 'disabled'
  totp: boolean
  passkeys: number
  created_at: string
  last_sign_in_at: string | null
}

export interface SuperUserToken {
  id: string
  name: string
  prefix: string
  scope: 'read' | 'write'
  areas: Record<string, 'read' | 'write'> | null
  created_at: string
  last_used_at: string | null
  expires_at: string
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
const waBase = (slug: string, id: string) => `/v1/projects/${enc(slug)}/messaging/providers/${enc(id)}/whatsapp`
/** A key in a URL path: each segment escaped, slashes kept. */
const encKey = (key: string) => key.split('/').map(enc).join('/')
const qs = (params: Record<string, string | number | undefined>) => {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== '') q.set(k, String(v))
  return q.size ? `?${q}` : ''
}

// Early access -----------------------------------------------------------------------------

export type AccountsMode = 'closed' | 'early_access' | 'open'
export type RequestStatus = 'waiting' | 'approved' | 'declined'

export interface AccessRequest {
  id: string
  email: string
  name: string
  company: string
  devices: 'unknown' | 'under_100' | '100_500' | '500_2000' | 'over_2000'
  building: string
  heard: string
  status: RequestStatus
  note: string
  decided_by: string | null
  decided_at: string | null
  user_id: string | null
  /** The team the approved person made, once they have. */
  team: string | null
  /** Whether they used the link from the approval email. */
  onboarded: boolean
  created_at: string
}

/** One project of a team in the admin summary: its name and totals only. */
export interface AdminProject {
  slug: string
  name: string
  devices: number
  database_bytes: number
  file_bytes: number
  last_deploy_at: string | null
}

/** What one team's apps may take of the server together, and what they take now. */
export interface TeamAppLimits {
  team: string
  /** `null` for Floor's own team: no limits. */
  limits: { apps: number; memory_mb: number; cpu: number } | null
  /** Whether the team has limits of its own, rather than floord's defaults. */
  custom: boolean
  usage: { apps: number; memory_mb: number; cpu: number }
}

/** One team in the admin summary, added up from its projects. */
export interface AdminTeam {
  slug: string
  name: string
  status: 'active' | 'suspended'
  created_at: string | null
  people: number
  owner: string | null
  projects: AdminProject[]
  devices: number
  devices_online: number
  database_bytes: number
  file_bytes: number
  last_active_at: string | null
}

/** The admin panel's summary (`/v1/admin/summary`): teams, people and early access. */
export interface AdminSummary {
  teams: AdminTeam[]
  /** Projects in no team. */
  unowned: AdminTeam
  people: { total: number; active_7d: number; new_30d: number; super_admins: number }
  early_access: {
    waiting: number
    oldest_waiting_at: string | null
    approved: number
    declined: number
    asked_30d: number
    approved_30d: number
  }
  latest: { kind: 'asked' | 'approved' | 'declined' | 'team'; text: string; detail: string | null; at: string }[]
  files_counted_at: string | null
}

export interface AccessRequests {
  mode: AccountsMode
  waiting: number
  approved: number
  declined: number
  requests: AccessRequest[]
}

export interface Approved {
  request: AccessRequest
  emailed: boolean
  /** When it couldn't be emailed: send it yourself. */
  link?: string
}

export interface OnboardInfo {
  email: string
  name: string
  company: string
  expires_at: string
}

/** Where this Floor's console runs (`/v1/console`, public). */
export interface ConsoleConfig {
  /** The console for customers and products. */
  public_url: string
  /** The admin panel's own host, when it has one; null: the admin panel is on public_url. */
  admin_url: string | null
  /** Floor's own hosted service: early access is shown only there. */
  hosted: boolean
  /** Where projects get addresses of their own, `<project>.<domain>`; none: they start without one. */
  projects_domain?: string | null
}

/** A feature request from the landing page, as the admin panel triages it. */
export type FeatureStatus = 'new' | 'planned' | 'done' | 'declined'

export interface FeatureRequestRow {
  id: string
  title: string
  detail: string
  email: string
  name: string
  status: FeatureStatus
  note: string
  created_at: string
  updated_at: string
}

export interface FeatureRequestList {
  new: number
  planned: number
  done: number
  declined: number
  requests: FeatureRequestRow[]
}

/** One throttled key, from `/v1/admin/limits`. */
export interface RateLimit {
  /** `ip:…`, an email, `ask:…`, `feature:…`, `link:…` or `cli-code:…`. */
  key: string
  count: number
  window_start: string
  /** Until the window ends (0: it has). */
  seconds_left: number
}

export interface RateLimits {
  limits: RateLimit[]
}

/** An AI tool's sign-in waiting on the allow page. */
export type AiToolRequest = {
  client_name: string
  client_id: string
  /** `Claude` or `ChatGPT` for a hosted tool Floor knows; none for one on this computer. */
  hosted: 'Claude' | 'ChatGPT' | null
  return_to: string
  return_host: string
  asked: 'read' | 'write'
  expires_at: string
  projects: { slug: string; name: string }[]
  team: string | null
  look_only_rule: boolean
  signed_in_as: string
  max_days: number
}

/** A connected AI tool (its token). */
export type AiTool = {
  id: string
  name: string
  client_id: string
  redirect_uri: string
  hosted: 'Claude' | 'ChatGPT' | null
  user_id: string
  email: string
  person: string
  scope: 'read' | 'write'
  projects: string[] | null
  created_at: string
  last_used_at: string | null
  expires_at: string | null
  calls_today: number
  refused_today: number
  can_disconnect: boolean
}

export type AiToolCall = { at: string; tool: string; method: string; path: string; status: number }
export type AiToolRules = { look_only: boolean; notify: boolean }

// --- Billing (Paddle; prices from floord's prices file) ------------------------------------

export interface BillLine {
  meter: string
  label: string
  used: number
  included: number
  price: number
  per: number
  unit: string
  cost_cents: number
  /** Whether Floor counts this yet: lines it doesn't cost nothing. */
  counted: boolean
}

export interface Bill {
  base_cents: number
  /** Usage past the allowances: what counts toward the spend limit. */
  usage_cents: number
  /** What the team pays: the base, and usage up to its spend limit. */
  total_cents: number
  lines: BillLine[]
}

export interface CapUse {
  meter: string
  label: string
  used: number
  limit: number
}

export type BillingState = 'free' | 'ok' | 'near' | 'reached' | 'slowed' | 'past_due'

export interface Standing {
  plan: 'free' | 'paid'
  period_start: string
  period_end: string
  bill: Bill
  spend_limit_cents: number | null
  percent: number
  state: BillingState
  grace_ends_at: string | null
  past_due_since: string | null
  cancel_at: string | null
  caps: CapUse[]
  /** `deleted`: gone since, but its usage this period is still on the bill. */
  projects: { slug: string; name: string; used: Record<string, number>; deleted: boolean }[]
}

export interface TeamUsage extends Standing {
  days: { day: string; usage_cents: number }[]
  currency: string
}

export interface Prices {
  currency: string
  free: { projects: number; caps: { meter: string; limit: number }[] }
  paid: {
    base: number
    default_spend_limit: number
    grace_days: number
    past_due_days: number
    notify_at: number[]
    lines: { meter: string; label: string; included: number; price: number; per: number; unit: string; level?: boolean }[]
  }
}

export interface Receipt {
  id: string
  status: string
  amount_cents: number
  currency: string
  invoice_number: string | null
  billed_at: string | null
  period_start: string | null
  period_end: string | null
}

export interface PaddleSetup {
  environment: 'sandbox' | 'production'
  client_token: string
}

export interface TeamBilling extends Standing {
  currency: string
  base_cents: number
  default_limit_cents: number
  paid_since: string | null
  card: { brand: string | null; last4: string; expires: string | null } | null
  receipts: Receipt[]
  /** Whether a Paddle subscription pays for it: Floor can give a team Paid, with no bill. */
  billed: boolean
  /** What Paddle.js loads with; null while Paddle isn't set up. */
  checkout: (PaddleSetup & { email: string }) | null
  owners: string[]
  prices: Prices
}

export interface AdminBillingTeam {
  slug: string
  name: string
  plan: 'free' | 'paid'
  state: BillingState
  usage_cents: number
  total_cents: number
  spend_limit_cents: number | null
  percent: number
  past_due_since: string | null
  period_end: string
}

export interface AdminBilling {
  paddle: 'sandbox' | 'production' | null
  currency: string
  teams: AdminBillingTeam[]
  paid_teams: number
  bases_cents: number
  usage_cents: number
  receipts: (Omit<Receipt, 'period_start' | 'period_end'> & { team: string; slug: string })[]
  prices: Prices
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
  // The token goes in the body, never the URL: URLs end up in access logs.
  linkInfo: (linkToken: string) =>
    request<LinkInfo>('POST', '/v1/auth/links/info', { token: linkToken }, { anonymous: true }),
  redeemLink: (linkToken: string, password: string, name?: string) =>
    request<User>('POST', '/v1/auth/links/redeem', { token: linkToken, password, name }, { anonymous: true }),
  /** Which ways in this floord offers on the sign-in page. */
  signInMethods: () => request<SignInMethods>('GET', '/v1/auth/methods', undefined, { anonymous: true }),
  emailSignInLink: (email: string) =>
    request<{ sent: boolean }>('POST', '/v1/auth/email-link', { email }, { anonymous: true }),
  redeemSignInLink: (linkToken: string, remember: boolean) =>
    request<LoginResponse>('POST', '/v1/auth/email-link/redeem', { token: linkToken, remember }, { anonymous: true }),
  finishGithub: (code: string) =>
    request<LoginResponse>('POST', '/v1/auth/github/finish', { code }, { anonymous: true }),
  passkeyOptions: () => request<PasskeyRequestOptions>('POST', '/v1/auth/passkey/options', undefined, { anonymous: true }),
  passkeyLogin: (body: PasskeyAssertion & { remember: boolean }) =>
    request<LoginResponse>('POST', '/v1/auth/passkey/login', body, { anonymous: true }),
  passkeys: () => request<Passkey[]>('GET', '/v1/auth/passkeys'),
  // The admin panel's own sign-in: super users (floor_identity::superusers).
  adminSignIn: (email: string, password: string) =>
    request<AdminSignedIn>('POST', '/v1/admin/sign-in', { email, password }, { anonymous: true }),
  adminPasskeySignIn: (body: PasskeyAssertion) => request<AdminSignedIn>('POST', '/v1/admin/sign-in/passkey', body, { anonymous: true }),
  adminMe: (tokenOverride?: string) => request<AdminMe>('GET', '/v1/admin/me', undefined, { tokenOverride }),
  adminSignOut: () => request<void>('POST', '/v1/admin/sign-out'),
  adminTotp: (code: string, tokenOverride?: string) => request<AdminMe>('POST', '/v1/admin/mfa/totp', { code }, { tokenOverride }),
  adminTotpSetup: (tokenOverride?: string) => request<{ secret: string; uri: string }>('POST', '/v1/admin/mfa/totp/setup', undefined, { tokenOverride }),
  adminTotpConfirm: (code: string, tokenOverride?: string) => request<AdminMe>('POST', '/v1/admin/mfa/totp/confirm', { code }, { tokenOverride }),
  adminLinkInfo: (linkToken: string) =>
    request<{ email: string; name: string; kind: 'invite' | 'reset' }>('POST', '/v1/admin/links/info', { token: linkToken }, { anonymous: true }),
  adminRedeemLink: (linkToken: string, password: string) =>
    request<AdminSignedIn>('POST', '/v1/admin/links/redeem', { token: linkToken, password }, { anonymous: true }),
  superUsers: () => request<SuperUser[]>('GET', '/v1/admin/superusers'),
  addSuperUser: (email: string, name: string) =>
    request<{ superuser: SuperUser; link: string; expires_at: string }>('POST', '/v1/admin/superusers', { email, name }),
  setSuperUserStatus: (id: string, status: 'active' | 'disabled') => request<SuperUser>('PATCH', `/v1/admin/superusers/${enc(id)}`, { status }),
  /** `forgetAuthenticator`: they lost their phone, so their authenticator app and passkeys go too. */
  superUserLink: (id: string, forgetAuthenticator = false) =>
    request<{ link: string; expires_at: string }>('POST', `/v1/admin/superusers/${enc(id)}/reset`, { forget_authenticator: forgetAuthenticator }),
  superUserTokens: () => request<SuperUserToken[]>('GET', '/v1/admin/tokens'),
  addSuperUserToken: (name: string, scope: 'read' | 'write', expires_in_days: number) =>
    request<SuperUserToken & { token: string }>('POST', '/v1/admin/tokens', { name, scope, expires_in_days }),
  revokeSuperUserToken: (id: string) => request<void>('DELETE', `/v1/admin/tokens/${enc(id)}`),

  passkeyCreationOptions: () => request<PasskeyCreationOptions>('POST', '/v1/auth/passkeys/options'),
  addPasskey: (body: PasskeyAttestation & { name: string }) => request<Passkey>('POST', '/v1/auth/passkeys', body),
  removePasskey: (id: string) => request<void>('DELETE', `/v1/auth/passkeys/${enc(id)}`),

  listProjects: () =>
    request<Project[]>('GET', '/v1/projects').then((ps) => {
      rememberColors(ps)
      return ps
    }),
  getProject: (slug: string) => request<Project>('GET', `/v1/projects/${enc(slug)}`),
  createProject: (body: CreateProject) => request<Project>('POST', '/v1/projects', body),
  updateProject: (slug: string, body: UpdateProject) =>
    request<Project>('PATCH', `/v1/projects/${enc(slug)}`, body),
  deleteProject: (slug: string) => request<void>('DELETE', `/v1/projects/${enc(slug)}`),
  createEnvironment: (slug: string, body: CreateEnvironment) =>
    request<Project>('POST', `/v1/projects/${enc(slug)}/environments`, body),

  listSecrets: (slug: string) => request<SecretInfo[]>('GET', `/v1/projects/${enc(slug)}/secrets`),
  putSecret: (slug: string, name: string, body: { value: string; secret: boolean }) =>
    request<SecretInfo>('PUT', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`, body),
  deleteSecret: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`),

  listRoleDefs: (slug: string) => request<RoleInUse[]>('GET', `/v1/projects/${enc(slug)}/roles`),
  setRoleDefs: (slug: string, body: SetRoleDefs) => request<RoleInUse[]>('PUT', `/v1/projects/${enc(slug)}/roles`, body),

  listOrgs: () => request<Org[]>('GET', '/v1/admin/orgs'),
  createOrg: (slug: string, name: string) => request<Org>('POST', '/v1/admin/orgs', { slug, name }),
  updateOrg: (slug: string, body: { name?: string; status?: 'active' | 'suspended' }) =>
    request<Org>('PATCH', `/v1/admin/orgs/${enc(slug)}`, body),
  getOrg: (slug: string) => request<Org>('GET', `/v1/admin/orgs/${enc(slug)}`),
  teamAppLimits: (slug: string) => request<TeamAppLimits>('GET', `/v1/admin/orgs/${enc(slug)}/app-limits`),
  /** A field left out keeps the team's own value; `null` goes back to floord's default. */
  putTeamAppLimits: (slug: string, body: { apps?: number | null; memory_mb?: number | null; cpu?: number | null }) =>
    request<TeamAppLimits>('PUT', `/v1/admin/orgs/${enc(slug)}/app-limits`, body),

  /** Where the console and the admin panel live (the same console on two hosts). */
  consoleConfig: () => request<ConsoleConfig>('GET', '/v1/console', undefined, { anonymous: true }),

  /** Whether this Floor takes early-access requests: only Floor's own hosted service does (404 elsewhere). */
  adminSummary: () => request<AdminSummary>('GET', '/v1/admin/summary'),
  teamUsage: () => request<TeamUsage>('GET', '/v1/team/usage'),
  teamBilling: () => request<TeamBilling>('GET', '/v1/team/billing'),
  setSpendLimit: (limit_cents: number | null) => request<{ limit_cents: number | null }>('PUT', '/v1/team/billing/spend-limit', { limit_cents }),
  /** The transaction to go Paid with: the same one until it's paid. */
  checkout: () => request<PaddleSetup & { transaction_id: string }>('POST', '/v1/team/billing/checkout'),
  changeCard: () => request<PaddleSetup & { transaction_id: string }>('POST', '/v1/team/billing/card'),
  moveToFree: () => request<{ cancel_at: number | null }>('POST', '/v1/team/billing/move-to-free'),
  receiptUrl: (id: string) => request<{ url: string }>('GET', `/v1/team/billing/receipts/${enc(id)}`),
  keepPaid: () => request<{ ok: boolean }>('POST', '/v1/team/billing/keep-paid'),
  adminBilling: () => request<AdminBilling>('GET', '/v1/admin/billing'),
  adminTeamBilling: (slug: string) => request<TeamBilling>('GET', `/v1/admin/teams/${enc(slug)}/billing`),
  earlyAccessOn: async () => {
    const r = await request<{ mode?: AccountsMode }>('GET', '/v1/early-access/status', undefined, {
      anonymous: true,
      acceptStatus: [404],
    })
    return typeof r?.mode === 'string'
  },
  accessRequests: (status?: RequestStatus | 'all') =>
    request<AccessRequests>('GET', `/v1/admin/early-access/requests${status ? `?status=${enc(status)}` : ''}`),
  approveRequest: (id: string, note: string) =>
    request<Approved>('POST', `/v1/admin/early-access/requests/${enc(id)}/approve`, { note }),
  /** A new onboarding link for someone approved who hasn't used theirs. */
  resendOnboardLink: (id: string) => request<Approved>('POST', `/v1/admin/early-access/requests/${enc(id)}/resend`, {}),
  declineRequest: (id: string) => request<AccessRequest>('POST', `/v1/admin/early-access/requests/${enc(id)}/decline`, {}),
  setSignupMode: (mode: AccountsMode) => request<{ mode: AccountsMode }>('PUT', '/v1/admin/early-access/mode', { mode }),
  /** What people asked Floor to do, from the landing page (admin panel). */
  featureRequests: (status?: FeatureStatus | 'all') =>
    request<FeatureRequestList>('GET', `/v1/admin/feature-requests${status ? `?status=${enc(status)}` : ''}`),
  setFeatureRequest: (id: string, body: { status: FeatureStatus; note: string }) =>
    request<FeatureRequestRow>('PATCH', `/v1/admin/feature-requests/${enc(id)}`, body),
  /** The throttles counted now, and resetting one (or all). */
  rateLimits: () => request<RateLimits>('GET', '/v1/admin/limits'),
  resetLimits: (key?: string) => request<{ cleared: number }>('POST', '/v1/admin/limits/reset', key ? { key } : {}),
  // The token goes in the body, never the URL.
  onboardInfo: (linkToken: string) =>
    request<OnboardInfo>('POST', '/v1/auth/onboard/info', { token: linkToken }, { anonymous: true }),
  onboardRedeem: (linkToken: string, remember: boolean) =>
    request<LoginResponse>('POST', '/v1/auth/onboard/redeem', { token: linkToken, remember }, { anonymous: true }),
  createTeam: (body: { name: string; slug: string; your_name?: string }) => request<Org>('POST', '/v1/team', body),
  team: () => request<Team>('GET', '/v1/team'),
  cliLoginInfo: (code: string) => request<CliLogin>('POST', '/v1/auth/cli/info', { code }),
  startConnect: (slug: string, hw: string, size: { cols: number; rows: number }) =>
    request<ConnectStarted>('POST', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/connect`, { kind: 'shell', ...size }),
  startScreen: (slug: string, hw: string) =>
    request<ConnectStarted>('POST', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/connect`, { kind: 'screen' }),
  connectSessions: (slug: string, hw: string, limit: number) =>
    request<ConnectSession[]>('GET', `/v1/projects/${enc(slug)}/connect/sessions?device=${enc(hw)}&limit=${limit}`),
  connectInfo: (slug: string, hw: string) => request<ConnectInfo>('GET', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/connect`),
  connectSettings: (slug: string) => request<ConnectSettings>('GET', `/v1/projects/${enc(slug)}/connect/settings`),
  setConnectSettings: (slug: string, body: { ai_tools: boolean }) =>
    request<ConnectSettings>('PUT', `/v1/projects/${enc(slug)}/connect/settings`, body),
  aiToolRequest: (id: string) => request<AiToolRequest>('GET', `/v1/ai-tools/requests/${enc(id)}`),
  allowAiTool: (id: string, body: { projects: string[] | null; access: 'read' | 'write'; days: number }) =>
    request<{ redirect: string }>('POST', `/v1/ai-tools/requests/${enc(id)}/allow`, body),
  cancelAiTool: (id: string) => request<void>('POST', `/v1/ai-tools/requests/${enc(id)}/cancel`),
  aiTools: (everyone: boolean) =>
    request<{ tools: AiTool[]; team: string | null; owner: boolean }>('GET', `/v1/ai-tools${everyone ? '?everyone=true' : ''}`),
  aiTool: (id: string) => request<AiTool & { calls: AiToolCall[] }>('GET', `/v1/ai-tools/${enc(id)}`),
  disconnectAiTool: (id: string) => request<void>('DELETE', `/v1/ai-tools/${enc(id)}`),
  aiToolRules: () => request<AiToolRules>('GET', '/v1/ai-tools/rules'),
  setAiToolRules: (body: AiToolRules) => request<AiToolRules>('PUT', '/v1/ai-tools/rules', body),
  cliLoginAnswer: (code: string, approve: boolean) =>
    request<void>('POST', '/v1/auth/cli/approve', { code, approve }),
  inviteToTeam: (body: { email: string; name?: string; role: TeamRole }) =>
    request<TeamInvited>('POST', '/v1/team/members', body),
  setTeamRole: (id: string, role: TeamRole) =>
    request<TeamMember>('PATCH', `/v1/team/members/${enc(id)}`, { role }),
  removeFromTeam: (id: string) => request<void>('DELETE', `/v1/team/members/${enc(id)}`),
  resendTeamInvite: (id: string) => request<TeamInvited>('POST', `/v1/team/members/${enc(id)}/resend`),
  deleteOrg: (slug: string) => request<void>('DELETE', `/v1/admin/orgs/${enc(slug)}`),

  listUsers: () => request<User[]>('GET', '/v1/admin/users'),
  getUser: (id: string) => request<User>('GET', `/v1/admin/users/${enc(id)}`),
  updateUser: (id: string, body: UpdateUser) =>
    request<User>('PATCH', `/v1/admin/users/${enc(id)}`, body),
  deleteUser: (id: string) => request<void>('DELETE', `/v1/admin/users/${enc(id)}`),
  setUserRoles: (id: string, roles: ProjectRole[]) =>
    request<User>('PUT', `/v1/admin/users/${enc(id)}/roles`, { roles }),
  issueLink: (id: string) => request<Link>('POST', `/v1/admin/users/${enc(id)}/link`),
  listSessions: (id: string) => request<SessionInfo[]>('GET', `/v1/admin/users/${enc(id)}/sessions`),
  revokeSessions: (id: string) => request<void>('DELETE', `/v1/admin/users/${enc(id)}/sessions`),
  listEvents: (id: string) => request<UserEvent[]>('GET', `/v1/admin/users/${enc(id)}/events`),
  invite: (body: CreateInvite) =>
    request<{ user: User; link: Link }>('POST', '/v1/admin/invites', body),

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
  /** One page of a project's devices, or of every project's (super admins). */
  devicePage: (project: string | undefined, query: DevicePageQuery) =>
    request<DevicePage>('GET', `${project ? `/v1/projects/${enc(project)}/devices` : '/v1/admin/devices'}${deviceQuery(query)}`),
  /** These devices of a project, by hardware id: at most 100. */
  devicesNamed: (slug: string, ids: string[]) => request<Device[]>('GET', `/v1/projects/${enc(slug)}/devices?ids=${enc(ids.join(','))}`),
  fleetCounts: (slug: string, filter: DeviceFilter = {}) => request<FleetCounts>('GET', `/v1/projects/${enc(slug)}/fleet/counts${deviceQuery(filter)}`),
  deviceNeighbors: (slug: string, id: string) => request<DeviceNeighbors | null>('GET', `${deviceUrl(slug, id)}/neighbors`),
  // A device's own calls go through its project, which its team may use.
  getDevice: (slug: string, id: string) => request<Device>('GET', deviceUrl(slug, id)),
  deviceConfig: (slug: string, hw: string) =>
    request<DeviceConfig>('GET', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/config`),
  patchDeviceConfig: (slug: string, hw: string, body: PatchConfig) =>
    request<DeviceConfig>('PATCH', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/config`, body),
  deviceCommands: (slug: string, hw: string) =>
    request<DeviceCommand[]>('GET', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/commands`),
  sendCommand: (slug: string, hw: string, body: SendCommand) =>
    request<DeviceCommand>('POST', `/v1/projects/${enc(slug)}/devices/${enc(hw)}/commands`, body),
  sqlRun: (slug: string, sql: string, write: boolean) => request<SqlResult>('POST', `/v1/projects/${enc(slug)}/sql/run`, { sql, write }),
  sqlExplain: (slug: string, sql: string) => request<SqlResult>('POST', `/v1/projects/${enc(slug)}/sql/explain`, { sql }),
  sqlFinish: (slug: string, id: string, commit: boolean) =>
    request<{ outcome: string; rows_affected: number }>('POST', `/v1/projects/${enc(slug)}/sql/pending/${enc(id)}/${commit ? 'commit' : 'rollback'}`),
  sqlSchema: (slug: string) => request<SqlTable[]>('GET', `/v1/projects/${enc(slug)}/sql/schema`),
  sqlHistory: (slug: string) => request<SqlRunRecord[]>('GET', `/v1/projects/${enc(slug)}/sql/history?limit=100`),
  savedQueries: (slug: string) => request<SavedQuery[]>('GET', `/v1/projects/${enc(slug)}/sql/queries`),
  createSavedQuery: (slug: string, name: string, sql: string) => request<SavedQuery>('POST', `/v1/projects/${enc(slug)}/sql/queries`, { name, sql }),
  updateSavedQuery: (slug: string, id: string, name: string, sql: string) =>
    request<SavedQuery>('PUT', `/v1/projects/${enc(slug)}/sql/queries/${enc(id)}`, { name, sql }),
  deleteSavedQuery: (slug: string, id: string) => request<void>('DELETE', `/v1/projects/${enc(slug)}/sql/queries/${enc(id)}`),
  fleetOnline: (slug: string, hours = 24) => request<FleetOnline>('GET', `/v1/projects/${enc(slug)}/fleet/online?hours=${hours}`),
  deviceUpdates: (slug: string, id: string) =>
    request<DeviceUpdate[]>('GET', `/v1/projects/${enc(slug)}/devices/${enc(id)}/updates`),
  deviceConnection: (slug: string, id: string, hours = 24) =>
    request<ConnectionHistory>('GET', `${deviceUrl(slug, id)}/connection?hours=${hours}`),
  updateDevice: (slug: string, id: string, body: UpdateDevice) =>
    request<Device>('PATCH', deviceUrl(slug, id), body),
  /** Approve with the key fingerprint you saw: refused if the device's key changed since. */
  approveDevice: (slug: string, id: string, fingerprint: string) =>
    request<Device>('POST', `${deviceUrl(slug, id)}/approve`, { fingerprint }),
  revokeDevice: (slug: string, id: string) => request<Device>('POST', `${deviceUrl(slug, id)}/revoke`),
  deleteDevice: (slug: string, id: string) => request<void>('DELETE', deviceUrl(slug, id)),
  listClaimCodes: (slug: string) =>
    request<ClaimCode[]>('GET', `/v1/projects/${enc(slug)}/claim-codes`),
  createClaimCodes: (slug: string, body: CreateClaimCodes) =>
    request<{ codes: string[]; claim_codes: ClaimCode[] }>(
      'POST',
      `/v1/projects/${enc(slug)}/claim-codes`,
      body,
    ),
  quarantine: (slug: string) =>
    request<QuarantinedDevice[]>('GET', `/v1/projects/${enc(slug)}/quarantine`),
  enrollments: (slug: string, limit = 50) =>
    request<EnrollmentEvent[]>('GET', `/v1/projects/${enc(slug)}/enrollments?limit=${limit}`),
  admitDevice: (slug: string, id: string, groupId: string | null) =>
    request<Device>('POST', `${deviceUrl(slug, id)}/admit`, { group_id: groupId }),
  rejectDevice: (slug: string, id: string, reason: string) =>
    request<Device>('POST', `${deviceUrl(slug, id)}/reject`, { reason }),
  certificateAuthorities: (slug: string) =>
    request<CertificateAuthority[]>('GET', `/v1/projects/${enc(slug)}/certificate-authorities`),
  createCertificateAuthority: (slug: string, body: { name: string; certificate: string; state?: CaState }) =>
    request<CertificateAuthority>('POST', `/v1/projects/${enc(slug)}/certificate-authorities`, body),
  updateCertificateAuthority: (slug: string, id: string, body: { name?: string; state?: CaState }) =>
    request<CertificateAuthority>(
      'PATCH',
      `/v1/projects/${enc(slug)}/certificate-authorities/${enc(id)}`,
      body,
    ),
  deleteCertificateAuthority: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/certificate-authorities/${enc(id)}`),
  enrollmentGroups: (slug: string) =>
    request<EnrollmentGroup[]>('GET', `/v1/projects/${enc(slug)}/enrollment-groups`),
  createEnrollmentGroup: (slug: string, body: CreateEnrollmentGroup) =>
    request<EnrollmentGroup>('POST', `/v1/projects/${enc(slug)}/enrollment-groups`, body),
  updateEnrollmentGroup: (slug: string, id: string, body: UpdateEnrollmentGroup) =>
    request<EnrollmentGroup>('PATCH', `/v1/projects/${enc(slug)}/enrollment-groups/${enc(id)}`, body),
  deleteEnrollmentGroup: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/enrollment-groups/${enc(id)}`),
  deleteClaimCode: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/claim-codes/${enc(id)}`),
  deviceTypes: (slug: string) =>
    request<DeviceType[]>('GET', `/v1/projects/${enc(slug)}/device-types`),
  deviceType: (slug: string, kind: string) =>
    request<DeviceTypeDetail>('GET', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}`),
  checkDeviceType: (slug: string, kind: string, source: string) =>
    request<TypeCheck>('POST', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}/check`, { source }),
  publishDeviceType: (slug: string, kind: string, source: string) =>
    request<DeviceTypeDetail>('PUT', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}`, { source }),
  deleteDeviceType: (slug: string, kind: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}`),
  deviceTypeSource: (slug: string, kind: string, version: number) =>
    request<{ source: string }>(
      'GET',
      `/v1/projects/${enc(slug)}/device-types/${enc(kind)}/versions/${version}`,
    ),
  telemetryCatalog: (slug: string) =>
    request<TelemetryCatalog>('GET', `/v1/projects/${enc(slug)}/telemetry/catalog`),
  telemetryQuery: (slug: string, q: TelemetryQuery) =>
    request<TelemetryResult>('POST', `/v1/projects/${enc(slug)}/telemetry/query`, q),
  telemetryRetention: (slug: string) =>
    request<TelemetryRetention>('GET', `/v1/projects/${enc(slug)}/telemetry/retention`),
  setTelemetryRetention: (slug: string, body: TelemetryRetention) =>
    request<TelemetryRetention>('PUT', `/v1/projects/${enc(slug)}/telemetry/retention`, body),
  projectMap: (slug: string) => request<ProjectMap>('GET', `/v1/projects/${enc(slug)}/map`),
  mapSettings: (slug: string) => request<MapSettings>('GET', `/v1/projects/${enc(slug)}/map/settings`),
  setMapSettings: (slug: string, body: MapSettings) =>
    request<MapSettings>('PUT', `/v1/projects/${enc(slug)}/map/settings`, body),
  typePosition: (slug: string, kind: string) =>
    request<TypePositionDetail>('GET', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}/position`),
  setTypePosition: (slug: string, kind: string, body: TypePosition) =>
    request<TypePositionDetail>('PUT', `/v1/projects/${enc(slug)}/device-types/${enc(kind)}/position`, body),
  /** `device` is the device's id or hardware id. */
  setDevicePosition: (slug: string, device: string, at: { lat: number; lon: number }) =>
    request<void>('PUT', `/v1/projects/${enc(slug)}/devices/${enc(device)}/position`, at),
  clearDevicePosition: (slug: string, device: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/devices/${enc(device)}/position`),
  deviceTrail: (slug: string, device: string, hours: number) =>
    request<TrailPoint[]>('GET', `/v1/projects/${enc(slug)}/devices/${enc(device)}/trail?hours=${hours}`),
  geofences: (slug: string) => request<Geofence[]>('GET', `/v1/projects/${enc(slug)}/geofences`),
  createGeofence: (slug: string, body: GeofenceInput) =>
    request<Geofence>('POST', `/v1/projects/${enc(slug)}/geofences`, body),
  putGeofence: (slug: string, name: string, body: GeofenceInput) =>
    request<Geofence>('PUT', `/v1/projects/${enc(slug)}/geofences/${enc(name)}`, body),
  deleteGeofence: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/geofences/${enc(name)}`),
  crossings: (slug: string, geofence?: string, limit = 50) =>
    request<Crossing[]>(
      'GET',
      `/v1/projects/${enc(slug)}/geofences/crossings?limit=${limit}${geofence ? `&geofence=${enc(geofence)}` : ''}`,
    ),
  rules: (slug: string) => request<RuleSummary[]>('GET', `/v1/projects/${enc(slug)}/rules`),
  rule: (slug: string, name: string) =>
    request<RuleDetail>('GET', `/v1/projects/${enc(slug)}/rules/${enc(name)}`),
  checkRule: (slug: string, body: RuleInput) =>
    request<RuleChecked>('POST', `/v1/projects/${enc(slug)}/rules/check`, body),
  testRule: (slug: string, body: RuleInput & { hours: number }) =>
    request<RuleTestResult>('POST', `/v1/projects/${enc(slug)}/rules/test`, body),
  putRule: (slug: string, name: string, body: RuleInput) =>
    request<RuleDetail>('PUT', `/v1/projects/${enc(slug)}/rules/${enc(name)}`, body),
  enableRule: (slug: string, name: string, enabled: boolean) =>
    request<RuleDetail>('PATCH', `/v1/projects/${enc(slug)}/rules/${enc(name)}`, { enabled }),
  deleteRule: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/rules/${enc(name)}`),
  ruleVersion: (slug: string, name: string, version: number) =>
    request<{ version: number; source: string }>(
      'GET',
      `/v1/projects/${enc(slug)}/rules/${enc(name)}/versions/${version}`,
    ),
  databaseServer: () => request<DatabaseServer>('GET', '/v1/admin/databases'),
  /** A customer's view: only that project's database, without Floor's server-wide figures. */
  projectDatabaseServer: (slug: string) => request<DatabaseServer>('GET', `/v1/projects/${slug}/databases`),
  /** The project's database, or null when it has none. */
  database: (slug: string) => orNone(request<Database>('GET', `/v1/projects/${enc(slug)}/database`)),
  cache: (slug: string) => orNone(request<Cache>('GET', `/v1/projects/${enc(slug)}/cache`)),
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
  cacheServer: () => request<CacheServer>('GET', '/v1/admin/caches'),
  projectCacheServer: (slug: string) => request<CacheServer>('GET', `/v1/projects/${slug}/caches`),
  createCache: (slug: string) => request<Cache>('POST', `/v1/projects/${enc(slug)}/cache`),
  deleteCache: (slug: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/cache?confirm=${enc(slug)}`),
  cacheConnection: (slug: string) =>
    request<Connection>('GET', `/v1/projects/${enc(slug)}/cache/connection`),
  rotateCachePassword: (slug: string) =>
    request<Connection>('POST', `/v1/projects/${enc(slug)}/cache/rotate-password`),

  kvNamespaces: () => request<KvNamespace[]>('GET', '/v1/admin/kv'),
  kvPrefixes: (slug: string) => request<KvPrefix[]>('GET', `/v1/projects/${enc(slug)}/kv-prefixes`),
  projectKvNamespaces: (slug: string) => request<KvNamespace[]>('GET', `/v1/projects/${slug}/kv-usage`),
  listKv: (slug: string, params: { prefix?: string; after?: string; limit?: number } = {}) =>
    request<KvPage>('GET', `/v1/projects/${enc(slug)}/kv${qs(params)}`),
  getKv: (slug: string, key: string) =>
    request<KvValue>('GET', `/v1/projects/${enc(slug)}/kv/${encKey(key)}`, undefined, {
      raw: true,
    }),
  deleteKv: (slug: string, key: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/kv/${encKey(key)}`),

  blobStore: () => request<BlobStore>('GET', '/v1/admin/blobs'),
  projectBlobStore: (slug: string) => request<BlobStore>('GET', `/v1/projects/${slug}/blob-store`),
  scanBlobs: () => request<BlobStore>('POST', '/v1/admin/blobs/scan'),
  listBlobs: (slug: string, params: { prefix?: string; after?: string; limit?: number } = {}) =>
    request<BlobPage>('GET', `/v1/projects/${enc(slug)}/blobs${qs(params)}`),
  blobUploadUrl: (slug: string, body: { key: string; size: number; content_type?: string }) =>
    request<SignedUrl>('POST', `/v1/projects/${enc(slug)}/blobs/upload-url`, body),
  blobDownloadUrl: (slug: string, key: string) =>
    request<SignedUrl>('POST', `/v1/projects/${enc(slug)}/blobs/download-url`, { key }),
  deleteBlob: (slug: string, key: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/blobs/objects/${encKey(key)}`),
  setBlobRules: (slug: string, rules: BlobRule[]) =>
    request<BlobRule[]>('PUT', `/v1/projects/${enc(slug)}/blob-rules`, rules),

  webhooks: (project?: string) =>
    request<WebhookEndpoint[]>('GET', project ? `/v1/projects/${enc(project)}/webhooks` : '/v1/admin/webhooks'),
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
  deliveries: ({ project, ...params }: { status?: DeliveryStatus; endpoint?: string; before?: string; project?: string; limit?: number } = {}) =>
    request<WebhookDelivery[]>(
      'GET',
      project ? `/v1/projects/${enc(project)}/webhook-deliveries${qs(params)}` : `/v1/admin/webhooks/deliveries${qs(params)}`,
    ),
  delivery: (slug: string, id: string) =>
    request<WebhookDeliveryDetail>('GET', `/v1/projects/${enc(slug)}/webhook-deliveries/${enc(id)}`),
  redeliver: (slug: string, id: string) =>
    request<{ requeued: number }>(
      'POST',
      `/v1/projects/${enc(slug)}/webhook-deliveries/${enc(id)}/redeliver`,
    ),
  /** Every failed delivery, or only one project's. */
  redeliverFailed: (slug?: string) =>
    request<{ requeued: number }>(
      'POST',
      slug ? `/v1/projects/${enc(slug)}/webhook-deliveries/redeliver-failed` : '/v1/admin/webhooks/deliveries/redeliver-failed',
    ),
  messages: ({ project, ...params }: MessageFilter & { project?: string; before?: string; limit?: number } = {}) =>
    request<Message[]>('GET', `${messagesBase(project)}${qs(params)}`),
  messageStats: (project?: string) => request<MessageStats>('GET', `${messagesBase(project)}/stats`),
  message: (id: string, project?: string) => request<MessageDetail>('GET', `${messagesBase(project)}/${enc(id)}`),
  retryMessage: (id: string, project?: string) =>
    request<Message>('POST', `${messagesBase(project)}/${enc(id)}/retry`),
  templates: (project?: string) =>
    request<MessageTemplate[]>('GET', project ? `/v1/projects/${enc(project)}/templates` : '/v1/admin/templates'),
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
  messaging: (slug: string) => request<MessagingOverview>('GET', `/v1/projects/${enc(slug)}/messaging`),
  addProvider: (slug: string, body: PutProvider) =>
    request<MessageProvider>('POST', `/v1/projects/${enc(slug)}/messaging/providers`, body),
  updateProvider: (slug: string, id: string, body: PutProvider) =>
    request<MessageProvider>('PATCH', `/v1/projects/${enc(slug)}/messaging/providers/${enc(id)}`, body),
  removeProvider: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/messaging/providers/${enc(id)}`),
  testProvider: (slug: string, id: string, to: string) =>
    request<Message>('POST', `/v1/projects/${enc(slug)}/messaging/providers/${enc(id)}/test`, { to }),
  whatsappNumber: (slug: string, id: string) => request<WhatsappNumber>('GET', waBase(slug, id)),
  /** Ask Meta about the number now, and subscribe the app to its webhooks again. */
  checkWhatsapp: (slug: string, id: string) => request<WhatsappNumber>('POST', `${waBase(slug, id)}/check`),
  /** A file an inbound WhatsApp message carried, fetched with the console's token (never a public link). */
  messagingMedia: (slug: string, id: string) =>
    request<KvValue>('GET', `/v1/projects/${enc(slug)}/messaging/media/${enc(id)}`, undefined, { raw: true }),
  ingestRules: () => request<IngestRule[]>('GET', '/v1/admin/ingest'),
  projectIngestRules: (slug: string) => request<IngestRule[]>('GET', `/v1/projects/${slug}/ingest`),
  putIngestRule: (slug: string, name: string, body: PutIngestRule) =>
    request<IngestRule>('PUT', `/v1/projects/${enc(slug)}/ingest/${enc(name)}`, body),
  deleteIngestRule: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/ingest/${enc(name)}`),
  functions: (slug: string) => request<FunctionsStatus>('GET', `/v1/projects/${enc(slug)}/functions?lines=false`),
  functionCalls: (slug: string, { cold, ...query }: FunctionCallQuery) =>
    request<FunctionCalls>('GET', `/v1/projects/${enc(slug)}/functions/calls${qs({ ...query, cold: cold ? 'true' : undefined })}`),
  functionCall: (slug: string, id: string) =>
    request<FunctionCallDetail>('GET', `/v1/projects/${enc(slug)}/functions/calls/${enc(id)}`),
  backups: () => request<BackupStatus>('GET', '/v1/admin/backups'),
  startBackup: (kind?: 'full' | 'diff') => request<BackupRun>('POST', '/v1/admin/backups', { kind }),
  queues: () => request<QueueStats[]>('GET', '/v1/admin/queues'),
  projectQueues: (slug: string) => request<QueueStats[]>('GET', `/v1/projects/${slug}/queues`),
  listJobs: (slug: string, queue: string, params: { state?: JobState; limit?: number } = {}) =>
    request<Job[]>('GET', `/v1/projects/${enc(slug)}/queues/${enc(queue)}/jobs${qs(params)}`),
  retryJob: (slug: string, id: string) =>
    request<Job>('POST', `/v1/projects/${enc(slug)}/jobs/${enc(id)}/retry`),
  deleteJob: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/jobs/${enc(id)}`),
  cron: () => request<CronOverview>('GET', '/v1/admin/cron'),
  projectCron: (slug: string) =>
    request<CronEntry[]>('GET', `/v1/projects/${slug}/cron`).then((entries): CronOverview => ({ entries, platform: [] })),
  putCron: (slug: string, name: string, body: PutCron) =>
    request<CronEntry>('PUT', `/v1/projects/${enc(slug)}/cron/${enc(name)}`, body),
  runCron: (slug: string, name: string) =>
    request<unknown>('POST', `/v1/projects/${enc(slug)}/cron/${enc(name)}/run`),
  deleteCron: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/cron/${enc(name)}`),

  projectDomains: (slug: string) => request<ProjectDomains>('GET', `/v1/projects/${enc(slug)}/domains`),
  addProjectDomain: (slug: string, hostname: string) =>
    request<ProjectDomain>('POST', `/v1/projects/${enc(slug)}/domains`, { hostname }),
  checkProjectDomain: (slug: string, hostname: string) =>
    request<ProjectDomain>('POST', `/v1/projects/${enc(slug)}/domains/${enc(hostname)}/check`),
  removeProjectDomain: (slug: string, hostname: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/domains/${enc(hostname)}`),
  gatewayRoutes: () => request<GatewayRoute[]>('GET', '/v1/admin/domains/routes'),
  gatewayOverview: () => request<GatewayOverview>('GET', '/v1/admin/domains'),
  gatewayCertificates: () => request<Certificate[]>('GET', '/v1/admin/domains/certificates'),
  createRoute: (body: CreateRoute) => request<GatewayRoute>('POST', '/v1/admin/domains/routes', body),
  updateRoute: (id: string, body: UpdateRoute) => request<GatewayRoute>('PATCH', `/v1/admin/domains/routes/${enc(id)}`, body),
  deleteRoute: (id: string) => request<void>('DELETE', `/v1/admin/domains/routes/${enc(id)}`),
  renewCertificate: (hostname: string) =>
    request<Certificate>('POST', `/v1/admin/domains/certificates/${enc(hostname)}/renew`),
  gatewayDomains: () => request<GatewayDomains>('GET', '/v1/admin/domains/addresses'),
  checkDomain: (hostname: string) => request<DomainCheck>('POST', `/v1/admin/domains/addresses/${enc(hostname)}/check`),

  mediaOverview: () => request<MediaOverview>('GET', '/v1/admin/media'),
  cameras: (project?: string) =>
    request<Camera[]>('GET', project ? `/v1/projects/${enc(project)}/media/cameras` : '/v1/admin/media/cameras'),
  viewerLeases: (project?: string) =>
    request<ViewerLease[]>('GET', project ? `/v1/projects/${enc(project)}/media/leases` : '/v1/admin/media/leases'),
  createCamera: (slug: string, body: CreateCamera) =>
    request<Camera>('POST', `/v1/projects/${enc(slug)}/media/cameras`, body),
  updateCamera: (slug: string, name: string, body: UpdateCamera) =>
    request<Camera>('PATCH', `/v1/projects/${enc(slug)}/media/cameras/${enc(name)}`, body),
  createLease: (slug: string, body: CreateLease) =>
    request<ViewerLease>('POST', `/v1/projects/${enc(slug)}/media/leases`, body),
  renewLease: (slug: string, id: string) =>
    request<ViewerLease>('POST', `/v1/projects/${enc(slug)}/media/leases/${enc(id)}/renew`),
  endLease: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/media/leases/${enc(id)}`),

  releases: (project?: string) =>
    request<Release[]>('GET', project ? `/v1/projects/${enc(project)}/releases` : '/v1/admin/releases'),
  release: (slug: string, id: string) =>
    request<ReleaseDetail>('GET', `/v1/projects/${enc(slug)}/releases/${enc(id)}`),
  deleteRelease: (slug: string, id: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/releases/${enc(id)}`),
  startRollout: (slug: string, id: string, body: StartRollout) =>
    request<Rollout>('POST', `/v1/projects/${enc(slug)}/releases/${enc(id)}/rollout`, body),
  rolloutAction: (slug: string, id: string, action: 'pause' | 'resume' | 'abort' | 'advance', reason?: string) =>
    request<Rollout>(
      'POST',
      `/v1/projects/${enc(slug)}/releases/${enc(id)}/rollout/${action}`,
      action === 'pause' ? { reason: reason ?? '' } : undefined,
    ),
  signingKeys: (slug: string) => request<SigningKey[]>('GET', `/v1/projects/${enc(slug)}/signing-keys`),
  addSigningKey: (slug: string, body: { name: string; public_key: string }) =>
    request<SigningKey>('POST', `/v1/projects/${enc(slug)}/signing-keys`, body),
  revokeSigningKey: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/signing-keys/${enc(name)}`),

  audit: (params: AuditParams = {}) => request<AuditEvent[]>('GET', `/v1/admin/audit${qs({ ...params })}`),
  auditActors: () => request<string[]>('GET', '/v1/admin/audit/actors'),
  logs: ({ project, ...params }: LogParams) =>
    request<LogLine[]>('GET', `${logsBase(project)}${qs({ ...params })}`),
  logHits: ({ project, ...params }: LogParams) =>
    request<LogHits>('GET', `${logsBase(project)}/hits${qs({ ...params })}`),
  metricsRange: (query: string, minutes: number) =>
    request<PromData>('GET', `/v1/admin/metrics/query_range${qs({ query, minutes })}`),
  metricsInstant: (query: string) => request<PromData>('GET', `/v1/admin/metrics/query${qs({ query })}`),
  /** Floor's alerts, or the ones about one project (with Floor's rules, read-only). */
  alerts: (project?: string) =>
    request<AlertsOverview>('GET', project ? `/v1/projects/${enc(project)}/alerts` : '/v1/admin/alerts'),
  putAlertRule: (name: string, body: PutAlertRule) =>
    request<AlertRule>('PUT', `/v1/admin/alerts/rules/${enc(name)}`, body),
  deleteAlertRule: (name: string) => request<void>('DELETE', `/v1/admin/alerts/rules/${enc(name)}`),
  /** From a project's page, through the project (its team may answer its own alerts). */
  acknowledgeAlert: (id: string, project?: string) =>
    request<Alert>('POST', `${project ? `/v1/projects/${enc(project)}` : '/v1/admin'}/alerts/${enc(id)}/acknowledge`),
  silenceAlert: (id: string, minutes: number, project?: string) =>
    request<Alert>('POST', `${project ? `/v1/projects/${enc(project)}` : '/v1/admin'}/alerts/${enc(id)}/silence`, { minutes }),
  deployments: ({ project, ...params }: { limit?: number; target?: string; project?: string } = {}) =>
    request<Deployment[]>(
      'GET',
      project ? `/v1/projects/${enc(project)}/deployments${qs(params)}` : `/v1/admin/deployments${qs(params)}`,
    ),
  deployment: (slug: string, id: string) =>
    request<DeploymentDetail>('GET', `/v1/projects/${enc(slug)}/deployments/${enc(id)}`),
  backends: (slug: string) => request<ProjectBackends>('GET', `/v1/projects/${enc(slug)}/backends`),
  promoteDeployment: (slug: string, id: string) =>
    request<Deployment>('POST', `/v1/projects/${enc(slug)}/deployments/${enc(id)}/promote`),
  activateDeployment: (slug: string, id: string) =>
    request<Deployment>('POST', `/v1/projects/${enc(slug)}/deployments/${enc(id)}/activate`),
  removePreviews: (slug: string, pr: number) =>
    request<{ removed: number }>('DELETE', `/v1/projects/${enc(slug)}/previews/${pr}`),
  repos: (project?: string) =>
    request<LinkedRepo[]>('GET', project ? `/v1/projects/${enc(project)}/repos` : '/v1/admin/repos'),
  githubRepositories: () => request<GithubRepositories>('GET', '/v1/github/repositories'),
  githubBranches: (repo: string) => {
    const [owner, name] = repo.split('/')
    return request<GithubBranches>('GET', `/v1/github/repositories/${enc(owner ?? '')}/${enc(name ?? '')}/branches`)
  },
  githubFloorToml: (repo: string, branch: string) => {
    const [owner, name] = repo.split('/')
    return request<GithubFloorToml>('GET', `/v1/github/repositories/${enc(owner ?? '')}/${enc(name ?? '')}/floor-toml?branch=${enc(branch)}`)
  },
  linkRepo: (slug: string, body: { repository: string; production_branch: string }) =>
    request<LinkedRepo>('POST', `/v1/projects/${enc(slug)}/repos`, body),
  unlinkRepo: (slug: string, repository: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/repos/${repository.split('/').map(enc).join('/')}`),
  deployVariables: (slug: string) =>
    request<DeployVariable[]>('GET', `/v1/projects/${enc(slug)}/deploy-variables`),
  putDeployVariable: (slug: string, environment: string, name: string, body: { value: string; secret: boolean }) =>
    request<DeployVariable>(
      'PUT',
      `/v1/projects/${enc(slug)}/deploy-variables/${enc(environment)}/${enc(name)}`,
      body,
    ),
  deleteDeployVariable: (slug: string, environment: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/deploy-variables/${enc(environment)}/${enc(name)}`),
  settings: () => request<PlatformSettings>('GET', '/v1/admin/settings'),
  accessTokens: (mine: boolean) =>
    request<AccessToken[]>('GET', `/v1/access-tokens${mine ? '?mine=true' : ''}`),
  createAccessToken: (body: {
    name: string
    scope: TokenLevel
    areas: Partial<Record<TokenArea, TokenLevel>> | null
    projects: string[] | null
    expires_in_days: number | null
  }) =>
    request<NewAccessToken>('POST', '/v1/access-tokens', body),
  revokeAccessToken: (id: string) => request<AccessToken>('DELETE', `/v1/access-tokens/${enc(id)}`),
  packages: () => request<Package[]>('GET', '/v1/admin/packages'),
  package: (registry: PackageRegistry, name: string) =>
    request<PackageDetail>('GET', `/v1/admin/packages/${registry}/${enc(name)}`),
  /** Removes the package, every version and file: lockfiles that name it stop building. */
  deletePackage: (registry: PackageRegistry, name: string) =>
    request<void>('DELETE', `/v1/admin/packages/${registry}/${enc(name)}`),
  setYanked: (registry: PackageRegistry, name: string, version: string, yanked: boolean) =>
    request<void>('POST', `/v1/admin/packages/${registry}/${enc(name)}/versions/${enc(version)}/yank`, { yanked }),
  setAdminToken: (enabled: boolean) =>
    request<PlatformSettings>('PUT', '/v1/admin/settings/admin-token', { enabled }),
}

// Gateway, media and releases -------------------------------------------------------

export type RouteKind = 'upstream' | 'floor' | 'media' | 'mqtt' | 'redirect' | 'functions'

export interface CreateRoute {
  hostname: string
  path_prefix?: string
  project?: string
  kind: RouteKind
  upstreams?: string[]
  redirect_to?: string
  strip_prefix?: boolean
  rate_limit?: number
  note?: string
}

/** Partial; `rate_limit: 0` removes the limit. */
export interface UpdateRoute {
  upstreams?: string[]
  redirect_to?: string
  strip_prefix?: boolean
  rate_limit?: number
  enabled?: boolean
  note?: string
}

export type CertificateStatus = 'pending' | 'issuing' | 'active' | 'failed' | 'expired'

export interface Certificate {
  hostname: string
  status: CertificateStatus
  issuer: string | null
  not_before: string | null
  not_after: string | null
  next_attempt_at: string | null
  attempts: number
  last_error: string | null
  /** `last_error` in plain words, with what to do. */
  error_summary?: string | null
  routes: number
}

export type DomainState = 'valid' | 'pending_dns' | 'wrong_records' | 'proxied' | 'unknown'

export interface DomainRecord {
  /** `A`, `AAAA`, `CNAME` or `TXT`. */
  kind: string
  /** Relative to the zone: `@` for the zone itself. */
  name: string
  value: string
}

/** What public DNS says about one address, and what to change. */
export interface DomainCheck {
  hostname: string
  state: DomainState
  zone: string | null
  apex: boolean
  /** Who hosts the zone's DNS, e.g. `Cloudflare`. */
  provider: string | null
  nameservers: string[]
  found: DomainRecord[]
  records: DomainRecord[]
  alternative: DomainRecord[]
  remove: DomainRecord[]
  message: string
  error: string | null
  checked_at: string
}

/** How far a project's hostname is; `message` says what to do about it. */
export type ProjectDomainState =
  | 'needs_proof'
  | 'needs_dns'
  | 'ready'
  | 'getting_certificate'
  | 'certificate_failed'
  | 'live'
  | 'away'
  | 'let_go'

export interface ProjectDomain {
  hostname: string
  state: ProjectDomainState
  message: string
  /** Its address on Floor's own domain, which needs no records. */
  from_floor: boolean
  /** The TXT record that proves it, until it's proven. */
  proof: DomainRecord | null
  proof_name: string | null
  dns: DomainCheck | null
  certificate_error: string | null
  certificate_expires_at: string | null
  /** For one that points elsewhere now: when Floor lets it go. */
  lets_go_at: string | null
  /** Floor looks again on its own. */
  checking: boolean
  checked_at: string | null
  added_by: string | null
  added_at: string | null
}

export interface ProjectDomains {
  domains: ProjectDomain[]
  limit: number
  /** The caller may add and remove them (a team's owners). */
  may_change: boolean
}

export interface GatewayDomains {
  /** floord's own hostname: subdomains can CNAME to it. */
  hostname: string | null
  addresses: string[]
  checks_dns: boolean
  domains: DomainCheck[]
}

export interface GatewayOverview {
  enabled: boolean
  http: string | null
  https: string | null
  mqtts: string | null
  /** `acme` or `self_signed`. */
  certificates: string
  acme_directory: string | null
  redirect_http: boolean
  routes: number
  hostnames: number
  certificates_active: number
  certificates_failing: number
  certificates_expiring: number
  requests_24h: number
  errors_24h: number
  mqtt_connections: number
}

export interface GatewayRoute {
  id: string
  hostname: string
  path_prefix: string
  project: string | null
  kind: RouteKind
  upstreams: string[]
  redirect_to: string | null
  strip_prefix: boolean
  rate_limit: number | null
  enabled: boolean
  note: string
  problem: string | null
  healthy: string[]
  created_at: string
  updated_at: string
  requests_24h: number
  errors_24h: number
}

export type CameraStatus = 'live' | 'weak' | 'starting' | 'offline' | 'idle'

export interface Camera {
  id: string
  project: string
  name: string
  label: string
  device: string
  stream: string
  path: string
  on_demand: boolean
  record: boolean
  record_days: number
  status: CameraStatus
  bitrate_kbps: number | null
  readers: number
  leases: number
  tracks: string[]
  live_since: string | null
  created_at: string
}

export interface CreateCamera {
  name: string
  label: string
  /** Hardware id of the device it's plugged into. */
  device: string
  stream: string
  on_demand: boolean
  record: boolean
  record_days?: number
}

export interface UpdateCamera {
  label?: string
  on_demand?: boolean
  record?: boolean
  record_days?: number
}

export interface CreateLease {
  cameras: string[]
  viewer?: string
  pinned?: boolean
}

export interface LeaseCamera {
  name: string
  label: string
  path: string
  whep_url: string
}

export interface ViewerLease {
  id: string
  project: string
  viewer: string
  held_by: string
  pinned: boolean
  cameras: LeaseCamera[]
  token: string
  token_expires_at: string
  expires_at: string | null
  renew_every_secs: number
  created_at: string
}

export interface MediaOverview {
  mediamtx: boolean
  /** False while no project has a camera: Floor keeps the video server stopped until one does. */
  needed: boolean
  cameras: number
  live: number
  weak: number
  idle: number
  offline: number
  readers: number
  leases: number
  in_kbps: number
  recording: number
  recordings_bytes: number
}

export interface SigningKey {
  id: string
  project: string
  name: string
  fingerprint: string
  public_key: string
  created_at: string
  revoked_at: string | null
}

export type ReleaseKind = 'firmware' | 'model'
export type ReleaseStatus = 'pending' | 'verified' | 'rejected'
export type RolloutState = 'rolling' | 'paused' | 'complete' | 'aborted'

export interface RolloutRing {
  ring: number
  percent: number
  devices: number
  installed: number
  failed: number
  in_progress: number
}

export interface Rollout {
  state: RolloutState
  ring: number
  rings: RolloutRing[]
  soak_minutes: number
  fail_percent: number
  install_minutes: number
  failure_rate: number
  attempted: number
  failed: number
  installed: number
  total: number
  paused_reason: string | null
  started_by: string
  started_at: string
  soak_until: string | null
  finished_at: string | null
}

export interface Release {
  id: string
  project: string
  target: string
  kind: ReleaseKind
  version: string
  channel: string
  notes: string
  size_bytes: number
  sha256: string
  status: ReleaseStatus
  problem: string | null
  signed_by: string | null
  uploaded_by: string
  created_at: string
  rollout: Rollout | null
}

export interface StartRollout {
  rings?: number[]
  soak_minutes?: number
  fail_percent?: number
  install_minutes?: number
  devices?: string[]
}

export interface RolloutDevice {
  device: string
  name: string
  ring: number
  /** `waiting`, `offered`, `downloading`, `installing`, `installed`, `failed` */
  state: string
  progress: number | null
  from_version: string | null
  error: string | null
  updated_at: string
}

/** One release as one device met it: whether its rollout reached it, and how that went. */
export interface DeviceUpdate {
  release: string
  version: string
  kind: string
  state: RolloutDevice['state']
  progress: number | null
  from_version: string | null
  error: string | null
  updated_at: string
}

export interface ReleaseEvent {
  at: string
  message: string
  actor: string | null
}

export interface ReleaseDetail extends Release {
  devices: RolloutDevice[]
  timeline: ReleaseEvent[]
}

export function errorMessage(err: unknown) {
  if (err instanceof ApiError) return err.message
  if (err instanceof TypeError) return "Can't reach Floor. Check your connection, or try again in a minute."
  return err instanceof Error ? err.message : String(err)
}

// Ops: audit log, logs, metrics, alerts, settings -------------------------------------------

export interface AuditEvent {
  id: number
  at: string
  actor: string
  action: string
  method: string
  route: string
  target: string
  project: string | null
  /** `console`, `cli`, `api`, `floord` or a user agent */
  client: string
  ip: string | null
  status: number
  error: string | null
  request_id: string | null
}

export interface AuditParams {
  q?: string
  actor?: string
  project?: string
  result?: 'ok' | 'refused'
  since?: string
  before?: number
  limit?: number
}

export interface LogParams {
  query?: string
  /** Only this project's lines. */
  project?: string
  levels?: string
  sources?: string
  minutes?: number
  limit?: number
}

export interface LogLine {
  time: string
  level: string
  source: string
  message: string
  fields: Record<string, string>
}

export interface LogHits {
  total: number
  step_secs: number
  buckets: number[]
  levels: Record<string, number[]>
  sources: Record<string, number>
  level_counts: Record<string, number>
}

export interface PromSeries {
  metric: Record<string, string>
  /** instant: [unix, "value"] */
  value?: [number, string]
  /** range: [[unix, "value"], …] */
  values?: [number, string][]
}

export interface PromData {
  resultType: 'vector' | 'matrix' | 'scalar' | 'string'
  result: PromSeries[]
}

export type AlertSeverity = 'critical' | 'warning'

export interface AlertRule {
  id: string
  name: string
  description: string
  expr: string
  for_minutes: number
  severity: AlertSeverity
  summary: string
  notify_ops: boolean
  notify_webhook: boolean
  enabled: boolean
  builtin: boolean
  problem: string | null
  updated_at: string
}

export interface PutAlertRule {
  description?: string
  expr: string
  for_minutes?: number
  severity: AlertSeverity
  summary?: string
  notify_ops?: boolean
  notify_webhook?: boolean
  enabled?: boolean
}

export interface Alert {
  id: string
  rule: string
  severity: AlertSeverity
  summary: string
  labels: Record<string, string>
  value: number | null
  state: 'pending' | 'firing' | 'resolved'
  started_at: string
  fired_at: string | null
  resolved_at: string | null
  acknowledged_by: string | null
  silenced_until: string | null
}

export interface AlertsOverview {
  active: Alert[]
  recent: Alert[]
  rules: AlertRule[]
  recipients: string[]
  notify_project: string | null
  metrics_ok: boolean
}

export interface ServiceStatus {
  name: string
  detail: string
  status: 'ok' | 'degraded' | 'down' | 'off'
  note: string | null
}

// Access tokens ------------------------------------------------------------------------------

export type TokenLevel = 'read' | 'write'

/** A part of Floor's API an access token may be limited to. */
export type TokenArea = 'packages' | 'deploys' | 'data' | 'devices' | 'messages' | 'maps' | 'watch' | 'platform'

export interface AccessToken {
  id: string
  user_id: string
  email: string
  name: string
  /** The first characters, to tell tokens apart: `flp_AbCd…`. */
  prefix: string
  /** With no `areas`: how far it goes everywhere. With areas: the most any of them allows. */
  scope: TokenLevel
  /** The only areas it reaches; null for every area. */
  areas: Partial<Record<TokenArea, TokenLevel>> | null
  /** The only projects it touches; null for every project. */
  projects: string[] | null
  created_at: string
  last_used_at: string | null
  expires_at: string | null
  revoked_at: string | null
}

export interface NewAccessToken {
  token: AccessToken
  /** Shown once. */
  secret: string
}

export interface PlatformSettings {
  version: string
  started_at: string
  public_url: string
  timezone: string
  host: string
  database: string
  admin_token_enabled: boolean
  admin_token_last_used_at: string | null
  operators: { email: string; name: string; last_sign_in_at: string | null }[]
  services: ServiceStatus[]
  signing_keys: number
  signing_key_since: string | null
}

// Deploys --------------------------------------------------------------------------------------

export type DeployKind = 'site' | 'app'
export type DeployStatus = 'pending' | 'deploying' | 'ready' | 'failed' | 'removed'

/** The engine's view of a project's backends: who's linked and how triggers flow. */
export interface ProjectBackends {
  project: string
  backends: {
    connection: number
    name: string
    pid: number
    deployment: string | null
    state: 'starting' | 'ready' | 'live' | 'draining'
    connected_at: string
    in_flight: number
    delivered: number
    acked: number
    failed: number
    triggers: string[]
  }[]
  waiting: number
  redelivered: number
  dropped: number
  skipped_ticks: number
  batches_sent: number
  batched_messages: number
  gathering: number
  max_waiting: number
}

export interface Deployment {
  id: string
  project: string
  target: string
  kind: DeployKind
  environment: 'production' | 'preview'
  pr: number | null
  branch: string
  commit: string
  message: string
  author: string
  ci_url: string | null
  repository: string | null
  status: DeployStatus
  error: string | null
  url: string | null
  /** `{prefix, files, bytes}` for sites, `{release, unit, port}` for apps */
  artifact: Record<string, unknown>
  /** Serving its environment (and pull request) now. */
  active: boolean
  created_by: string
  created_at: string
  ready_at: string | null
}

export interface DeployEvent {
  at: string
  level: 'info' | 'warn' | 'error'
  message: string
}

export interface DeploymentDetail extends Deployment {
  events: DeployEvent[]
  /** What it changed in who may do what; absent until it's live, or when its code doesn't say. */
  permissions?: DeployPermissions
}

export interface DeployPermissions {
  /** Project roles. A permission with a limit says so: `vehicles:edit (own)`. */
  roles: AuthRoleDiff[]
  org_roles: AuthRoleDiff[]
  unknown_roles: UnknownRole[]
  unknown_org_roles: UnknownRole[]
  /** The console decides, so organization roles stayed as they were: `org_roles` is what the code would change. */
  console: boolean
  /** In an environment such as staging: what this would change in production. */
  production?: DeployPermissions
}

/** A role the code names and the project doesn't have. */
export interface UnknownRole {
  role: string
  permissions: string[]
  /** A role the project has with nearly the same name. */
  meant?: string | null
}

export interface LinkedRepo {
  project: string
  repository: string
  production_branch: string
  /** `null` when the GitHub App isn't set up on this Floor. */
  app_installed: boolean | null
  created_at: string
}

/** A branch of a repository and the environment it deploys to. */
export interface GithubRepoLink {
  branch: string
  /** The project it deploys to: a project itself, or one of its environments (`sac-staging`). */
  project: string
  /** `production`, or the environment's name (`staging`). */
  environment: string
  /** The project the environment belongs to (`sac`); `project` itself for production. */
  root: string
}

/** What the Floor GitHub App can read (`GET /v1/github/repositories`). */
export interface GithubRepositories {
  /** The App is set up on this Floor; `false` lists nothing. */
  configured: boolean
  /** Where to add the App to another GitHub account. */
  install_url: string | null
  accounts: GithubAccount[]
}

/** A GitHub organization or user the App is installed on. */
export interface GithubAccount {
  installation_id: number
  login: string
  kind: 'Organization' | 'User' | string
  /** The installation's settings on GitHub, where it's given more repositories. */
  settings_url: string | null
  /** Newest push first. */
  repositories: GithubRepository[]
  /** Why its repositories couldn't be listed. */
  error: string | null
}

/** A repository's branches and whether each has a floor.toml: only one built for Floor can be linked. */
export interface GithubBranches {
  repository: string
  default_branch: string
  /** The default branch first, then the rest by name; at most 100. */
  branches: { name: string; floor_toml: boolean | null }[]
  more: boolean
}

/** A branch's `floor.toml` and what it deploys, for New project to fill itself in from. */
export interface GithubFloorToml {
  repository: string
  branch: string
  /** `floor.toml`, or in a folder (`backend/floor.toml`). */
  path: string
  text: string
  /** The short name of the project it deploys to. */
  project: string | null
  targets: FloorTomlTarget[]
  /** Why it couldn't be understood; a deploy would refuse it too. */
  problem: string | null
}

export interface FloorTomlTarget {
  name: string
  kind: 'backend' | 'site' | 'app' | string
  hostname: string | null
  dir: string | null
  memory_mb: number | null
}

export interface GithubRepository {
  /** `owner/name`, as GitHub writes it. */
  full_name: string
  private: boolean
  pushed_at: string | null
  default_branch: string
  /** The branches of it that already deploy somewhere, by branch. */
  links: GithubRepoLink[]
  /** `null` when GitHub didn't say. */
  floor_toml: boolean | null
}

export interface DeployVariable {
  environment: 'production' | 'preview' | 'all'
  name: string
  secret: boolean
  value: string | null
  updated_at: string
}

/** The signed-in person's token, for requests made outside `request` (the assistant's stream). */
export function currentToken() {
  return token
}

// Packages: the floor CLI's releases ---------------------------------------------------------

/** `binaries`: programs built for each platform (the floor CLI), which anyone may download. */
export type PackageRegistry = 'binaries'

export interface Package {
  registry: PackageRegistry
  name: string
  description: string
  latest: string | null
  versions: number
  updated_at: string
}

export interface PackageVersion {
  version: string
  size: number
  sha256: string
  yanked: boolean
  published_by: string
  published_at: string
  /** Binaries: the version's files, one per platform. */
  files?: PackageFile[]
}

/** One of a binaries version's files, at `/packages/binaries/{name}/{version}/{file}`. */
export interface PackageFile {
  name: string
  size: number
  sha256: string
}

export interface PackageDetail {
  package: Package
  versions: PackageVersion[]
  install: string
}

// Auth: a project's own users (crates/auth, floor::api "auth") ----------------------------------

export interface AuthMethods {
  email_password: { on: boolean; confirm_email: boolean; min_length: number }
  username_password: { on: boolean }
  email_code: { on: boolean; send: 'code' | 'link' | 'both' }
  phone_code: { on: boolean; channel: 'sms' }
}

export type SignupMode = 'invite' | 'open' | 'domains'

export interface AuthSettings {
  methods: AuthMethods
  signup: SignupMode
  signup_domains: string[]
  signup_role: string | null
  session_days: number
  idle_minutes: number | null
  access_minutes: number
  single_session: boolean
  invite_days: number
  orgs: AuthOrgSettings
}

/** What the project calls its organizations; the API always says `orgs`. */
export type AuthOrgNoun = 'organization' | 'team' | 'workspace' | 'company'

export interface AuthOrgSettings {
  on: boolean
  noun: AuthOrgNoun
  allow_create: boolean
  /** `null`: no limit. */
  max_created: number | null
  max_members: number | null
  creator_role: string
  default_role: string
  required: boolean
  domains: boolean
  /** Who says what organization roles may do; absent until a deploy's code first names one. */
  permissions_from?: 'code' | 'console' | null
}

export interface AuthOrg {
  id: string
  slug: string
  name: string
  image_url?: string | null
  public_metadata: Record<string, unknown>
  private_metadata?: Record<string, unknown> | null
  max_members?: number | null
  members: number
  created_by?: string | null
  created_at: string
}

export interface AuthMemberUser {
  id: string
  name: string
  email?: string | null
  username?: string | null
}

export type AuthDomainEnrollment = 'manual' | 'auto_invite'

export interface AuthOrgDomain {
  id: string
  domain: string
  enrollment: AuthDomainEnrollment
  verified: boolean
  verified_at?: string | null
  verified_by?: string | null
}

export interface AuthOrgSummary extends AuthOrg {
  admins: AuthMemberUser[]
  domains: AuthOrgDomain[]
  pending_invitations: number
}

export interface AuthOrgs {
  orgs: AuthOrgSummary[]
  next?: string | null
  total: number
}

export interface AuthOrgStats {
  orgs: number
  made_this_week: number
  memberships: number
  in_several: number
  pending_invitations: number
  verified_domains: number
  roles: { role: string; members: number }[]
}

export interface AuthMember {
  user: AuthMemberUser
  role: string
  public_metadata: Record<string, unknown>
  private_metadata?: Record<string, unknown> | null
  /** `created`, `invited`, `domain`, `added` or `moved`. */
  joined_by: string
  created_at: string
  last_sign_in_at?: string | null
  other_orgs?: string[]
}

export interface AuthMembership {
  org: AuthOrg
  role: string
  permissions: string[]
  public_metadata: Record<string, unknown>
  private_metadata?: Record<string, unknown> | null
  created_at: string
}

export interface AuthOrgInvitation {
  id: string
  org_id: string
  org_name: string
  org_slug: string
  email: string
  role: string
  status: 'pending' | 'accepted' | 'revoked' | 'expired'
  invited_by: string
  created_at: string
  expires_at: string
}

export interface AuthRole {
  key: string
  name: string
  description: string
  permissions: string[]
  /** People who have it, in any organization. */
  members: number
  orgs: number
}

/** What a change gave one role and took from it, and how many held it then. */
export interface AuthRoleDiff {
  role: string
  gained: string[]
  lost: string[]
  people: number
  orgs?: number
}

/** A release whose code says what organization roles may do. */
export interface AuthRolesRelease {
  deployment: string
  target: string
  release: string
  commit: string
  /** `permissions.rs` or `permissions.ts`. */
  file: string
  at: string
}

/** What the app's code in production says about organization roles. */
export interface AuthRolesCode {
  /** It decides; otherwise the console does. */
  decides: boolean
  permissions: string[]
  unknown: UnknownRole[]
  releases: AuthRolesRelease[]
}

export interface AuthRoleChange {
  id: string
  at: string
  actor: string
  roles: AuthRoleDiff[]
  /** The permission it deleted, or brought back. */
  permission: string | null
  undo_of: string | null
  undone: boolean
  /** The release whose code made it. */
  release?: AuthRolesRelease
}

export interface AuthPermission {
  key: string
  name: string
  description: string
  system: boolean
}

export interface AuthRoles {
  roles: AuthRole[]
  permissions: AuthPermission[]
  creator_role: string
  default_role: string
  /** Absent when the live code names no organization role. */
  code?: AuthRolesCode
  /** Routes and channels by the permission they ask for; absent when no live app says. */
  checks?: Record<string, string[]>
}

export interface CreateAuthOrg {
  name: string
  slug?: string
  image_url?: string
  owner?: string
  public_metadata?: Record<string, unknown>
  private_metadata?: Record<string, unknown>
  max_members?: number
}

export interface UpdateAuthOrg {
  name?: string
  slug?: string
  image_url?: string | null
  public_metadata?: Record<string, unknown>
  private_metadata?: Record<string, unknown>
  max_members?: number | null
}

export interface SaveAuthRole {
  key?: string
  name?: string
  description?: string
  permissions?: string[]
}

export type AuthUserStatus = 'invited' | 'active' | 'disabled'

export interface AuthUser {
  id: string
  email?: string | null
  username?: string | null
  phone?: string | null
  name: string
  org?: string | null
  role?: string | null
  status: AuthUserStatus
  email_confirmed: boolean
  phone_confirmed: boolean
  has_password: boolean
  created_at: string
  last_sign_in_at?: string | null
  last_method?: string | null
  public_metadata?: Record<string, unknown>
  private_metadata?: Record<string, unknown> | null
  unsafe_metadata?: Record<string, unknown>
  /** In the list of users: the organizations they belong to, with their role in each. */
  orgs?: { id: string; slug: string; name: string; role: string }[]
}

/** Which users a list has: all of what's set must match. */
export interface AuthUserFilter {
  status?: string
  q?: string
  /** The project role they have. */
  role?: string
  /** A role they have in some organization. */
  org_role?: string
}

export interface AuthUsers {
  users: AuthUser[]
  next?: string | null
  /** Everyone the filters match. */
  total: number
}

export interface AuthStats {
  users: number
  signed_in_week: number
  invited: number
  failed_today: number
}

export interface CreateAuthUser {
  email?: string
  username?: string
  phone?: string
  name: string
  org?: string
  role?: string
  password?: string
  send_invite?: boolean
}

export interface CreatedAuthUser {
  user: AuthUser
  invite_url?: string | null
}

export interface UpdateAuthUser {
  name?: string
  role?: string | null
  org?: string | null
  status?: 'active' | 'disabled'
  password?: string
  public_metadata?: Record<string, unknown>
  private_metadata?: Record<string, unknown>
  unsafe_metadata?: Record<string, unknown>
}

export interface RedirectUrl {
  url: string
  note: string
}

export interface AuthKeys {
  auth_url: string
  publishable_key: string
  redirect_urls: RedirectUrl[]
}

export interface AuthEvent {
  id: string
  user_id?: string | null
  kind: string
  detail: string
  ip?: string | null
  at: string
}

/** A 404 as null: "there's none", not a failure. */
const orNone = <T,>(p: Promise<T>): Promise<T | null> =>
  p.catch((e: unknown) => {
    if (e instanceof ApiError && e.status === 404) return null
    throw e
  })

const logsBase = (project?: string) => (project ? `/v1/projects/${enc(project)}/logs` : '/v1/admin/logs')

const messagesBase = (project?: string) => (project ? `/v1/projects/${enc(project)}/messages` : '/v1/admin/messages')

/** A device list's filters as a query string, or nothing. */
function deviceQuery(query: DeviceFilter | DevicePageQuery) {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(query)) if (v !== undefined && v !== '') q.set(k, String(v))
  return q.size ? `?${q}` : ''
}

const deviceUrl = (slug: string, id: string) => `/v1/projects/${enc(slug)}/devices/${enc(id)}`

const authBase = (slug: string) => `/v1/projects/${enc(slug)}/auth`

export const authApi = {
  settings: (slug: string) => request<AuthSettings>('GET', `${authBase(slug)}/settings`),
  putSettings: (slug: string, body: AuthSettings) => request<AuthSettings>('PUT', `${authBase(slug)}/settings`, body),
  users: (slug: string, o: AuthUserFilter & { before?: string } = {}) =>
    request<AuthUsers>('GET', `${authBase(slug)}/users${qs({ status: o.status, q: o.q, role: o.role, org_role: o.org_role, before: o.before })}`),
  createUser: (slug: string, body: CreateAuthUser) => request<CreatedAuthUser>('POST', `${authBase(slug)}/users`, body),
  updateUser: (slug: string, id: string, body: UpdateAuthUser) =>
    request<AuthUser>('PATCH', `${authBase(slug)}/users/${enc(id)}`, body),
  deleteUser: (slug: string, id: string) => request<void>('DELETE', `${authBase(slug)}/users/${enc(id)}`),
  endSessions: (slug: string, id: string) => request<void>('POST', `${authBase(slug)}/users/${enc(id)}/sessions/end`),
  sendReset: (slug: string, id: string) => request<void>('POST', `${authBase(slug)}/users/${enc(id)}/reset`),
  stats: (slug: string) => request<AuthStats>('GET', `${authBase(slug)}/stats`),
  keys: (slug: string) => request<AuthKeys>('GET', `${authBase(slug)}/keys`),
  rollKey: (slug: string) => request<AuthKeys>('POST', `${authBase(slug)}/keys/roll`),
  setRedirectUrls: (slug: string, urls: RedirectUrl[]) =>
    request<AuthKeys>('PUT', `${authBase(slug)}/redirect-urls`, { urls }),
  events: (slug: string, user?: string) => request<AuthEvent[]>('GET', `${authBase(slug)}/events${qs({ user })}`),

  orgs: (slug: string, o: { q?: string; before?: string } = {}) =>
    request<AuthOrgs>('GET', `${authBase(slug)}/orgs${qs({ q: o.q, before: o.before })}`),
  orgStats: (slug: string) => request<AuthOrgStats>('GET', `${authBase(slug)}/org-stats`),
  createOrg: (slug: string, body: CreateAuthOrg) => request<AuthOrg>('POST', `${authBase(slug)}/orgs`, body),
  org: (slug: string, org: string) => request<AuthOrg>('GET', `${authBase(slug)}/orgs/${enc(org)}`),
  updateOrg: (slug: string, org: string, body: UpdateAuthOrg) =>
    request<AuthOrg>('PATCH', `${authBase(slug)}/orgs/${enc(org)}`, body),
  deleteOrg: (slug: string, org: string) => request<void>('DELETE', `${authBase(slug)}/orgs/${enc(org)}`),
  members: (slug: string, org: string) => request<AuthMember[]>('GET', `${authBase(slug)}/orgs/${enc(org)}/members`),
  addMember: (slug: string, org: string, body: { user_id: string; role?: string }) =>
    request<AuthMember>('POST', `${authBase(slug)}/orgs/${enc(org)}/members`, body),
  updateMember: (slug: string, org: string, user: string, body: { role?: string; public_metadata?: Record<string, unknown>; private_metadata?: Record<string, unknown> }) =>
    request<AuthMember>('PATCH', `${authBase(slug)}/orgs/${enc(org)}/members/${enc(user)}`, body),
  removeMember: (slug: string, org: string, user: string) =>
    request<void>('DELETE', `${authBase(slug)}/orgs/${enc(org)}/members/${enc(user)}`),
  invitations: (slug: string, org: string, all = false) =>
    request<AuthOrgInvitation[]>('GET', `${authBase(slug)}/orgs/${enc(org)}/invitations${all ? '?all=true' : ''}`),
  invite: (slug: string, org: string, body: { email: string; role?: string; send?: boolean; redirect_to?: string }) =>
    request<{ invitation: AuthOrgInvitation; url?: string | null }>('POST', `${authBase(slug)}/orgs/${enc(org)}/invitations`, body),
  revokeInvitation: (slug: string, org: string, id: string) =>
    request<void>('DELETE', `${authBase(slug)}/orgs/${enc(org)}/invitations/${enc(id)}`),
  domains: (slug: string, org: string) => request<AuthOrgDomain[]>('GET', `${authBase(slug)}/orgs/${enc(org)}/domains`),
  addDomain: (slug: string, org: string, body: { domain: string; enrollment: AuthDomainEnrollment; verified: boolean }) =>
    request<AuthOrgDomain>('POST', `${authBase(slug)}/orgs/${enc(org)}/domains`, body),
  updateDomain: (slug: string, org: string, id: string, body: { enrollment?: AuthDomainEnrollment; verified?: boolean }) =>
    request<AuthOrgDomain>('PATCH', `${authBase(slug)}/orgs/${enc(org)}/domains/${enc(id)}`, body),
  deleteDomain: (slug: string, org: string, id: string) =>
    request<void>('DELETE', `${authBase(slug)}/orgs/${enc(org)}/domains/${enc(id)}`),
  roles: (slug: string) => request<AuthRoles>('GET', `${authBase(slug)}/roles`),
  createRole: (slug: string, body: SaveAuthRole) => request<AuthRole>('POST', `${authBase(slug)}/roles`, body),
  updateRole: (slug: string, key: string, body: SaveAuthRole) =>
    request<AuthRole>('PATCH', `${authBase(slug)}/roles/${enc(key)}`, body),
  roleChanges: (slug: string) => request<AuthRoleChange[]>('GET', `${authBase(slug)}/role-changes`),
  /** What the live code would change if it decided. */
  roleChangesFromCode: (slug: string) => request<AuthRoleDiff[]>('GET', `${authBase(slug)}/role-changes/from-code`),
  undoRoleChange: (slug: string, id: string) => request<AuthRoles>('POST', `${authBase(slug)}/role-changes/${enc(id)}/undo`),
  /** `moveTo`: the role its members and open invitations get. */
  deleteRole: (slug: string, key: string, moveTo?: string) =>
    request<void>('DELETE', `${authBase(slug)}/roles/${enc(key)}${qs({ move_to: moveTo })}`),
  /** Saves what several roles may do as one change; null when nothing changed. */
  saveRolePermissions: (slug: string, roles: Record<string, string[]>) =>
    request<AuthRoleChange | null>('POST', `${authBase(slug)}/role-changes`, { roles }),
  createPermission: (slug: string, body: { key: string; name?: string; description?: string }) =>
    request<AuthPermission>('POST', `${authBase(slug)}/permissions`, body),
  deletePermission: (slug: string, key: string) => request<void>('DELETE', `${authBase(slug)}/permissions/${enc(key)}`),
  memberships: (slug: string, user: string) =>
    request<AuthMembership[]>('GET', `${authBase(slug)}/users/${enc(user)}/memberships`),
}
