// Shapes of Floor's v1 API (crates/api in the Floor repo). Times are RFC 3339 strings.

// --- KV --------------------------------------------------------------------------------------

export interface KvKey {
  key: string
  size: number
  content_type: string
  expires_at: string | null
  updated_at: string
}

export interface KvPage {
  keys: KvKey[]
  /** Pass as `after` for the next page; `null` on the last one. */
  next: string | null
}

/** A value read from KV, with what Floor stored alongside it. */
export interface KvValue {
  bytes: Uint8Array
  contentType: string
  /** When the key expires, if it has a TTL. */
  expiresAt: string | null
  text(): string
  json<T = unknown>(): T
}

// --- Blob storage ----------------------------------------------------------------------------

export interface BlobObject {
  /** Relative to the project's prefix. */
  key: string
  size: number
  last_modified: string | null
  etag: string | null
}

export interface BlobPage {
  objects: BlobObject[]
  next: string | null
}

/** A presigned request: send `method` to `url` with `headers`, before `expires_at`. */
export interface SignedUrl {
  url: string
  method: string
  headers: Record<string, string>
  expires_at: string
}

// --- Jobs ------------------------------------------------------------------------------------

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
  /** `api`, or `cron:<name>` for scheduled jobs. */
  source: string
  created_at: string
  finished_at: string | null
}

export interface EnqueueOptions {
  /** Run no earlier than this many seconds from now. */
  delaySecs?: number
  /** Attempts before the job counts as failed (default 5, at most 50). */
  maxAttempts?: number
  /** While a job with this key is waiting or running, enqueueing again returns that job. */
  dedupeKey?: string
}

export interface Enqueued {
  job: Job
  /** `false` when `dedupeKey` matched a job already queued. */
  created: boolean
}

/** A job handed to a worker. Complete, fail or extend it with its `lease_token`. */
export interface ClaimedJob<P = unknown> {
  id: string
  queue: string
  payload: P
  /** This attempt's number, from 1. */
  attempt: number
  max_attempts: number
  lease_token: string
  lease_until: string
}

export interface ClaimOptions {
  /** 1-100, default 1. */
  limit?: number
  /** Seconds before the job goes back to the queue: 5-3600, default 60. */
  leaseSecs?: number
  /** Wait up to this long (0-20 s) for a job when the queue is empty. */
  waitSecs?: number
  /** Stops waiting. */
  signal?: AbortSignal
}

// --- Realtime --------------------------------------------------------------------------------

/** One message on a channel: `devices`, `app:<name>`, `mqtt:<topic>`, or `_ready` / `_lagged`. */
export interface RealtimeMessage<D = unknown> {
  channel: string
  data: D
  at?: string
}

// --- Messages and push -----------------------------------------------------------------------

export type Channel = 'email' | 'whatsapp' | 'push'
export type MessageStatus = 'queued' | 'sending' | 'sent' | 'delivered' | 'read' | 'failed' | 'received'

export interface SendMessage {
  /** Inferred from `to` when left out: an address is email, a number WhatsApp, `user:` push. */
  channel?: Channel
  to: string
  from?: string
  template?: string
  /** `en` or `ur`. */
  lang?: string
  vars?: Record<string, unknown>
  subject?: string
  text?: string
  html?: string
  /** The same key again within 30 days returns the first message instead of sending again. */
  idempotency_key?: string
  /** Push only: JSON handed to the app with the notification. */
  data?: Record<string, unknown>
}

export interface MessageEvent {
  status: MessageStatus
  at: string
  note?: string | null
}

export interface Message {
  id: string
  project: string | null
  channel: Channel
  direction: 'out' | 'in'
  status: MessageStatus
  to: string
  from: string
  from_name: string
  template: string | null
  template_version: number | null
  lang: string | null
  subject: string | null
  preview: string
  attempts: number
  error: string | null
  next_attempt_at: string | null
  sent_by: string
  idempotency_key: string | null
  created_at: string
  updated_at: string
  events?: MessageEvent[]
}

/** One message with its full body, as `messages.get` answers. */
export interface MessageDetail extends Message {
  text: string
  html: string | null
  provider_ref: string | null
  /** Push: the JSON data sent with it. */
  data?: unknown
  /** Push: each device it went to. */
  devices?: { token: string; device: string; platform: string | null; status: 'sent' | 'delivered' | 'failed' | string; error: string | null }[]
}

export interface PushToken {
  token: string
  user: string
  platform: string | null
  device: string
  [k: string]: unknown
}

// --- Devices ---------------------------------------------------------------------------------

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

// --- AI --------------------------------------------------------------------------------------

export interface ChatMessage {
  role: 'user' | 'assistant'
  content: string
}

export interface ChatRequest {
  /** `claude-opus-5-5` (the default), another Claude model, or `openai/<model>`. */
  model?: string
  system?: string
  messages: ChatMessage[]
  /** Default 4096, at most 32000. */
  max_tokens?: number
  /** Claude: `low`, `medium`, `high`, `xhigh` or `max`. */
  effort?: string
}

export interface ChatResponse {
  text: string
  model: string
  provider: string
  stop_reason: string | null
  usage: { input_tokens: number; output_tokens: number }
  ms: number
}

export interface OcrLine {
  text: string
  confidence: number
  /** `[x0, y0, x1, y1]` in the image's pixels. */
  box: [number, number, number, number]
}

export interface OcrResult {
  width: number
  height: number
  lines: OcrLine[]
  text: string
  ms: number
}

// --- Media -----------------------------------------------------------------------------------

export interface LeaseCamera {
  name: string
  label: string
  path: string
  /** POST an SDP offer here with the lease's `token` (WHEP) to watch. */
  whep_url: string
}

export interface ViewerLease {
  id: string
  project: string
  viewer: string
  held_by: string
  pinned: boolean
  cameras: LeaseCamera[]
  /** Bearer token for MediaMTX: read (WHEP) on these cameras only. */
  token: string
  token_expires_at: string
  /** Renew before this; `null` when pinned. */
  expires_at: string | null
  renew_every_secs: number
  created_at: string
}

// --- Webhooks --------------------------------------------------------------------------------

/** What Floor posts to a product's webhook endpoint. */
export interface WebhookEvent<D = Record<string, unknown>> {
  id: string
  /** e.g. `device.offline`, `message.received`. */
  type: string
  project: string
  created_at: string
  data: D
}
