// The console's assistant (`/v1/assistant`, floor_mcp::assistant): conversations about Floor
// with Claude, whose changes are proposals the operator approves or declines. A question or a
// decision answers with server-sent events while the turn runs; they're read here with fetch,
// since EventSource can't send the Authorization header.

import { ApiError, currentToken } from '@/lib/api'

export interface Proposal {
  /** The model's tool call id: what is approved or declined. */
  id: string
  title: string
  explain: string
  action: string
  method: string
  path: string
  body?: unknown
  status: 'pending' | 'approved' | 'failed' | 'declined'
  result?: string
}

export type AssistantItem =
  | { kind: 'question'; text: string }
  | { kind: 'looked'; label: string }
  | { kind: 'answer'; text: string }
  | ({ kind: 'proposal' } & Proposal)
  | { kind: 'note'; text: string }

export interface AssistantStatus {
  enabled: boolean
  /** ai.default_model: `claude-…`, `anthropic/<model>` or `openai/<model>`. */
  model: string
  provider: 'anthropic' | 'openai' | null
  /** Why the assistant is off: which setting to fill in. */
  reason?: string
}

export interface ConversationSummary {
  id: string
  title: string
  project: string | null
  updated_at: string
}

export interface Conversation {
  id: string
  title: string
  project: string | null
  items: AssistantItem[]
  busy: boolean
}

export type AssistantEvent =
  | { type: 'conversation'; id: string; title: string; project: string | null }
  | { type: 'item'; item: AssistantItem }
  | { type: 'text'; text: string }
  | { type: 'text_end' }
  | { type: 'error'; message: string }
  | { type: 'done'; waiting: boolean }

/** Where the operator is when they ask: it goes to the model as context. */
export interface PageContext {
  path: string
  title?: string
}

async function send(method: string, path: string, body?: unknown): Promise<Response> {
  const token = currentToken()
  const res = await fetch(path, {
    method,
    headers: {
      ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
      ...(token ? { authorization: `Bearer ${token}` } : {}),
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  if (!res.ok) {
    let message = `floord returned ${res.status}`
    let code = 'http_error'
    try {
      const e = (await res.json()) as { error?: { code: string; message: string } }
      if (e.error) {
        message = e.error.message
        code = e.error.code
      }
    } catch {
      // not JSON
    }
    throw new ApiError(res.status, code, message)
  }
  return res
}

async function json<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await send(method, path, body)
  return res.status === 204 ? (undefined as T) : ((await res.json()) as T)
}

/** POST, then hand each event to `on` until the turn is done (or `signal` stops reading). */
async function stream(path: string, body: unknown, on: (e: AssistantEvent) => void, signal?: AbortSignal) {
  const token = currentToken()
  const res = await fetch(path, {
    method: 'POST',
    signal,
    headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: JSON.stringify(body),
  })
  if (!res.ok || !res.body) {
    let message = `floord returned ${res.status}`
    let code = 'http_error'
    try {
      const e = (await res.json()) as { error?: { code: string; message: string } }
      if (e.error) {
        message = e.error.message
        code = e.error.code
      }
    } catch {
      // not JSON
    }
    throw new ApiError(res.status, code, message)
  }
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
  let buffer = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) break
    buffer += value
    let end = buffer.indexOf('\n\n')
    while (end >= 0) {
      const frame = buffer.slice(0, end)
      buffer = buffer.slice(end + 2)
      const data = frame
        .split('\n')
        .filter((l) => l.startsWith('data:'))
        .map((l) => l.slice(5).trimStart())
        .join('\n')
      if (data) on(JSON.parse(data) as AssistantEvent)
      end = buffer.indexOf('\n\n')
    }
  }
}

const enc = encodeURIComponent

export const assistantApi = {
  status: () => json<AssistantStatus>('GET', '/v1/assistant'),
  list: (project: string | null) =>
    json<{ conversations: ConversationSummary[] }>(
      'GET',
      `/v1/assistant/conversations?project=${enc(project ?? '')}`,
    ).then((r) => r.conversations),
  get: (id: string) => json<Conversation>('GET', `/v1/assistant/conversations/${enc(id)}`),
  remove: (id: string) => json<void>('DELETE', `/v1/assistant/conversations/${enc(id)}`),
  start: (
    body: { project: string | null; page: PageContext; message: string },
    on: (e: AssistantEvent) => void,
    signal?: AbortSignal,
  ) => stream('/v1/assistant/conversations', body, on, signal),
  ask: (id: string, body: { page: PageContext; message: string }, on: (e: AssistantEvent) => void, signal?: AbortSignal) =>
    stream(`/v1/assistant/conversations/${enc(id)}/messages`, body, on, signal),
  decide: (id: string, call: string, approve: boolean, on: (e: AssistantEvent) => void, signal?: AbortSignal) =>
    stream(`/v1/assistant/conversations/${enc(id)}/proposals/${enc(call)}`, { approve }, on, signal),
}

/**
 * The conversation with one event applied: items are added (a proposal replaces the one with its
 * id), and streamed text grows the answer it belongs to.
 */
export function applyEvent(items: AssistantItem[], open: boolean, e: AssistantEvent): [AssistantItem[], boolean] {
  switch (e.type) {
    case 'item': {
      const item = e.item
      if (item.kind === 'proposal') {
        const at = items.findIndex((i) => i.kind === 'proposal' && i.id === item.id)
        if (at >= 0) return [items.map((i, k) => (k === at ? item : i)), open]
      }
      return [[...items, item], false]
    }
    case 'text': {
      const last = items[items.length - 1]
      if (open && last?.kind === 'answer') {
        return [[...items.slice(0, -1), { kind: 'answer', text: last.text + e.text }], true]
      }
      return [[...items, { kind: 'answer', text: e.text }], true]
    }
    case 'text_end':
      return [items, false]
    case 'error':
      return [[...items, { kind: 'note', text: e.message }], false]
    default:
      return [items, open]
  }
}
