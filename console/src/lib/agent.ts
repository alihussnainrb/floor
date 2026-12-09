// The assistant's hands in the console: the UI SDK's agent bridge reads the page's components and
// works them (fills a field, picks an option, presses a button) the way the operator would, and
// `navigate` takes them to another page. floord's model asks for these through the assistant
// (see lib/assistant.ts); they run here, in the page, as the signed-in operator.
//
// Anything that saves, creates, deletes or sends waits for the operator: `allow` turns it into an
// approval card in the assistant's panel, and the step goes on only when they say so.

import { agentTools } from '@ui-sdk/core/agent'
import { createAgent } from '@ui-sdk/react/agent'
import type { AgentAction } from '@ui-sdk/react/agent'

import type { PageEntry } from '@/lib/pages'
import { normalizeQuestions, questionsStore } from '@/lib/questions'

/** One thing the assistant is about to do that needs the operator's say-so. */
export interface Approval {
  id: number
  /** The action (tool call) it belongs to. */
  call: string | null
  /** What will happen, in a line. */
  title: string
  /** What the page says about it, when it marks the control (`data-agent-confirm`). */
  detail?: string
  /** The field changes it made first, in words. */
  changes: string[]
  status: 'pending' | 'approved' | 'declined' | 'cancelled'
}

let approvals: Approval[] = []
let nextId = 1
const resolvers = new Map<number, (ok: boolean) => void>()
const listeners = new Set<() => void>()
/** The action running now: approvals made meanwhile belong to it. */
let running: string | null = null
/** What the assistant has changed on the page since the operator last asked. */
let changes: string[] = []

function emit() {
  for (const l of listeners) l()
}

function shown(v: unknown) {
  if (v === '[redacted]') return 'hidden'
  if (typeof v === 'string') return v.length > 40 ? `“${v.slice(0, 40)}…”` : `“${v}”`
  return JSON.stringify(v) ?? String(v)
}

/** Press-like actions that only move around the page. */
const FREE_ACTIONS = new Set([
  'expect',
  'open',
  'close',
  'setValue',
  'setChecked',
  'setPressed',
  'toggle',
  'clear',
  'select',
  'next',
  'previous',
  'first',
  'last',
  'show',
  'hide',
  'expand',
  'collapse',
])
/** Components whose press only changes what the page shows. */
const FREE_PRESS = new Set(['tabs', 'accordion', 'collapsible', 'toggle-group', 'segmented-control', 'pagination'])
const SAFE_BUTTON = /^(cancel|close|dismiss|back|next|previous|prev|more|show|hide|reveal|filter|search|clear|expand|collapse|open|view|details|menu|skip)\b/i

function pressed(step: AgentAction) {
  const text = step.args[0]
  return typeof text === 'string' && text ? text : (step.label ?? step.ref)
}

/** Whether a step must wait for the operator. */
export function needsPerson(step: AgentAction) {
  if (step.confirm) return true
  if (step.action === 'press') {
    if (FREE_PRESS.has(step.component)) return false
    return !SAFE_BUTTON.test(pressed(step).trim())
  }
  // A switch applies as soon as it's flipped.
  if ((step.action === 'setChecked' || step.action === 'toggle') && step.component === 'switch') return true
  return !FREE_ACTIONS.has(step.action)
}

function describe(step: AgentAction) {
  if (step.action === 'press') return `Press “${pressed(step)}”`
  if (step.action === 'setChecked' || step.action === 'toggle') {
    const to = step.action === 'setChecked' ? (step.args[0] === false ? 'off' : 'on') : 'the other way'
    return `Turn “${step.label ?? step.ref}” ${to}`
  }
  return `${step.action} “${step.label ?? step.ref}”`
}

function settle(id: number, status: Approval['status']) {
  const resolve = resolvers.get(id)
  if (!resolve) return
  resolvers.delete(id)
  approvals = approvals.map((a) => (a.id === id ? { ...a, status } : a))
  if (status === 'approved') changes = []
  emit()
  resolve(status === 'approved')
}

function allow(step: AgentAction, { signal }: { signal: AbortSignal }): Promise<boolean> | boolean {
  if (!needsPerson(step)) return true
  return new Promise<boolean>((resolve) => {
    const id = nextId++
    resolvers.set(id, resolve)
    approvals = [
      ...approvals.slice(-19),
      { id, call: running, title: describe(step), detail: step.confirm, changes: [...changes], status: 'pending' },
    ]
    signal.addEventListener('abort', () => settle(id, 'cancelled'), { once: true })
    emit()
  })
}

export const agent = createAgent({ allow })

// In development, `window.agent.snapshot()` shows what the assistant sees.
if (import.meta.env.DEV) Object.assign(window, { agent })

agent.subscribe((c) => {
  if (c.source !== 'agent' || c.key === 'open') return
  changes = [...changes.slice(-9), `${c.label ?? c.component}: ${shown(c.value)}`]
})

export const approvalsStore = {
  subscribe(l: () => void) {
    listeners.add(l)
    return () => {
      listeners.delete(l)
    }
  },
  snapshot: () => approvals,
  decide: (id: number, ok: boolean) => settle(id, ok ? 'approved' : 'declined'),
  /** A new question: what the assistant did before isn't what the next card is about. */
  reset() {
    changes = []
  },
  /** The action whose approvals are shown with it. */
  running(call: string | null) {
    running = call
  },
  current: () => running,
  /** Decline everything waiting (the operator stopped the assistant). */
  cancelAll() {
    for (const id of [...resolvers.keys()]) settle(id, 'cancelled')
  },
}

// --- the tools the model is given -------------------------------------------------------------

export interface UiTool {
  name: string
  description: string
  input_schema: unknown
}

/** `navigate`: this scope's pages are listed so the model picks by name; any console path works too. */
export function navigateTool(pages: PageEntry[]): UiTool {
  const list = pages.map((p) => `${p.label}: ${p.path}`).join('; ')
  return {
    name: 'navigate',
    description:
      'Goes to a page of the console, and returns once it has opened. Name a page from the list, or give a path. ' +
      `Pages here: ${list}. ` +
      'Another project\'s pages have the same shape with its slug: /p/<slug>/fleet/devices, /p/<slug>/watch/alerts, /p/<slug>/settings, and so on. ' +
      'After it opens, use snapshot or query to see what is on the page.',
    input_schema: {
      type: 'object',
      properties: { to: { type: 'string', description: 'A page name from the list, or a console path starting with /' } },
      required: ['to'],
      additionalProperties: false,
    },
  }
}

/** `ask_questions`: the operator picks from options the model gives, or writes their own answer. */
const askTool: UiTool = {
  name: 'ask_questions',
  description:
    'Asks the operator one to four questions in the panel, each with two to five options to pick (or several, if multiple). ' +
    'They may write their own answer instead. Returns their answers, in order. Use it when a decision or a missing detail ' +
    'stands between you and the work; never for something you can look up.',
  input_schema: {
    type: 'object',
    properties: {
      questions: {
        type: 'array',
        minItems: 1,
        maxItems: 4,
        items: {
          type: 'object',
          properties: {
            question: { type: 'string', description: 'The question, short, ending in a question mark.' },
            description: { type: 'string', description: 'One line of why you ask, optional.' },
            options: {
              type: 'array',
              minItems: 2,
              maxItems: 5,
              items: {
                type: 'object',
                properties: {
                  label: { type: 'string', description: 'The answer, a few words.' },
                  description: { type: 'string', description: 'What it means, optional.' },
                },
                required: ['label'],
                additionalProperties: false,
              },
            },
            multiple: { type: 'boolean', description: 'True when several options may be picked.' },
            allow_other: { type: 'boolean', description: 'False to forbid a written answer. True by default.' },
          },
          required: ['question', 'options'],
          additionalProperties: false,
        },
      },
    },
    required: ['questions'],
    additionalProperties: false,
  },
}

/** The page tools sent with each question: the bridge's own, `navigate` and `ask_questions`. */
export function uiTools(pages: PageEntry[]): UiTool[] {
  return [
    ...agentTools.map((t) => ({ name: t.name, description: t.description, input_schema: t.inputSchema })),
    navigateTool(pages),
    askTool,
  ]
}

export interface UiOutcome {
  ok: boolean
  result: unknown
  cancelled?: boolean
}

/** Run one of the model's page tools here. Never throws: a failure is the result. */
export async function runUiCall(
  tool: string,
  input: unknown,
  host: { navigate: (to: string) => Promise<UiOutcome> },
  signal: AbortSignal,
): Promise<UiOutcome> {
  try {
    if (signal.aborted) return { ok: false, result: 'Stopped before it ran.', cancelled: true }
    switch (tool) {
      case 'snapshot':
        return { ok: true, result: agent.snapshot() }
      case 'query': {
        const found = await agent.query((input ?? {}) as Parameters<typeof agent.query>[0])
        return { ok: !('error' in found), result: found }
      }
      case 'act': {
        const done = await agent.act((input ?? {}) as Parameters<typeof agent.act>[0], { signal })
        if (signal.aborted) return { ok: false, result: done, cancelled: true }
        return { ok: done.ok, result: done }
      }
      case 'navigate': {
        const to = (input as { to?: unknown } | null)?.to
        if (typeof to !== 'string' || !to.trim()) return { ok: false, result: 'Say where to go: { "to": "<page name or path>" }.' }
        return await host.navigate(to.trim())
      }
      case 'ask_questions': {
        const questions = normalizeQuestions(input)
        if (questions.length === 0) {
          return { ok: false, result: 'Ask with { "questions": [{ "question": "…", "options": [{ "label": "…" }] }] }.' }
        }
        const call = running ?? ''
        const answers = await questionsStore.ask(call, questions, signal)
        if (signal.aborted) return { ok: false, result: 'Stopped before it was answered.', cancelled: true }
        if (!answers) {
          return { ok: true, result: 'The operator skipped the questions. Go on with your best judgement, or ask in words.' }
        }
        return { ok: true, result: { answers } }
      }
      default:
        return { ok: false, result: `The console has no tool ${tool}.` }
    }
  } catch (e) {
    return { ok: false, result: e instanceof Error ? e.message : String(e) }
  }
}
