// The console's assistant (`/v1/assistant`, floor_mcp::assistant): conversations about Floor
// with Claude, whose changes are proposals the operator approves or declines. A question or a
// decision answers with server-sent events while the turn runs; they're read here with fetch,
// since EventSource can't send the Authorization header.

import { ApiError, currentToken } from '@/lib/api'
import type { UiOutcome, UiTool } from '@/lib/agent'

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

/** A read the assistant made in Floor (docs, the API, logs…), with what came back. */
export interface Looked {
  id?: string
  tool?: string
  label: string
  input?: unknown
  /** Whether Floor answered it; unknown while it runs. */
  ok?: boolean
  /** What Floor answered, as the model read it (cut short). */
  result?: string
}

/** Something the assistant does on the page itself (navigate, fill a field, press a button). */
export interface Action {
  /** The model's tool call id. */
  id: string
  tool: string
  /** The line shown for it, e.g. `Set “Project name” to “Atlas”`. */
  label: string
  input: unknown
  status: 'pending' | 'done' | 'failed' | 'cancelled'
  result?: string
}

export type AssistantItem =
  | { kind: 'question'; text: string }
  | ({ kind: 'looked' } & Looked)
  | { kind: 'answer'; text: string }
  | ({ kind: 'proposal' } & Proposal)
  | ({ kind: 'action' } & Action)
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

const OFF = 'floor.assistant.off'

/** Whether Floor said last time that it has no assistant, until it answers again. */
export function assistantWasOff(): boolean {
  try {
    return localStorage.getItem(OFF) === '1'
  } catch {
    return false
  }
}

export function rememberAssistant(enabled: boolean) {
  try {
    if (enabled) localStorage.removeItem(OFF)
    else localStorage.setItem(OFF, '1')
  } catch {
    // private window: asked again next time
  }
}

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
    body: { project: string | null; page: PageContext; message: string; ui_tools?: UiTool[] },
    on: (e: AssistantEvent) => void,
    signal?: AbortSignal,
  ) => stream('/v1/assistant/conversations', body, on, signal),
  ask: (
    id: string,
    body: { page: PageContext; message: string; ui_tools?: UiTool[] },
    on: (e: AssistantEvent) => void,
    signal?: AbortSignal,
  ) => stream(`/v1/assistant/conversations/${enc(id)}/messages`, body, on, signal),
  /** What a page tool did here: the turn goes on with it. */
  uiResult: (id: string, call: string, out: UiOutcome, on: (e: AssistantEvent) => void, signal?: AbortSignal) =>
    stream(`/v1/assistant/conversations/${enc(id)}/ui-calls/${enc(call)}`, out, on, signal),
  /** Tell Floor a page tool won't run (the operator stopped it), without waiting for the rest of the turn. */
  uiCancel: async (id: string, call: string) => {
    const res = await send('POST', `/v1/assistant/conversations/${enc(id)}/ui-calls/${enc(call)}`, {
      ok: false,
      cancelled: true,
      result: 'The operator stopped this before it ran.',
    })
    await res.body?.cancel()
  },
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
      if (item.kind === 'proposal' || item.kind === 'action') {
        const at = items.findIndex((i) => i.kind === item.kind && i.id === item.id)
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
