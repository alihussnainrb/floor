import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useRef, useState } from 'react'

import { type UiOutcome, approvalsStore, runUiCall, uiTools } from '@/lib/agent'
import { errorMessage } from '@/lib/api'
import {
  type Action,
  type AssistantEvent,
  type AssistantItem,
  type PageContext,
  type Proposal,
  applyEvent,
  assistantApi,
} from '@/lib/assistant'
import { type PageEntry } from '@/lib/pages'

const KEY = (project: string | null) => `floor.assistant.conversation.${project ?? 'floor'}`

function remembered(project: string | null) {
  try {
    return localStorage.getItem(KEY(project))
  } catch {
    return null
  }
}

function remember(project: string | null, id: string | null) {
  try {
    if (id) localStorage.setItem(KEY(project), id)
    else localStorage.removeItem(KEY(project))
  } catch {
    // private window: forget it
  }
}

/** What the assistant needs from the console to work on its pages. */
export interface UiHost {
  /** The pages of this scope, as the assistant names them. */
  pages: PageEntry[]
  /** Go to a page and say where that ended up. */
  navigate: (to: string) => Promise<UiOutcome>
}

export interface AssistantState {
  enabled: boolean | undefined
  /** Why the assistant is off, from floord: which setting to fill in. */
  reason: string | undefined
  /** The model answering, as floord names it. */
  model: string | undefined
  project: string | null
  id: string | null
  items: AssistantItem[]
  running: boolean
  /** The page action being run here now: others still pending didn't run (the console was left). */
  live: string | null
  ask: (text: string) => void
  /** Stop what the assistant is doing on the page. */
  stop: () => void
  decide: (proposal: Proposal, approve: boolean) => void
  fresh: () => void
  open: (id: string) => void
  remove: () => void
}

/**
 * The conversation for the project you're in (or Floor's own pages): the last one comes back
 * when you return. A turn keeps running on Floor if you leave; coming back shows where it got.
 */
export function useAssistant(project: string | null, page: PageContext, enabled = true, ui?: UiHost): AssistantState {
  const queryClient = useQueryClient()
  const status = useQuery({ queryKey: ['assistant', 'status'], queryFn: assistantApi.status, staleTime: 5 * 60_000, enabled })
  const [id, setId] = useState<string | null>(null)
  const [items, setItems] = useState<AssistantItem[]>([])
  const [running, setRunning] = useState(false)
  const [live, setLive] = useState<string | null>(null)
  const openText = useRef(false)
  const reading = useRef<AbortController | null>(null)
  const pageRef = useRef(page)
  const uiRef = useRef(ui)
  /** Page actions the model asked for and this tab hasn't run yet, in order. */
  const queue = useRef<Action[]>([])
  /** Set by Stop: what the console shows afterwards is what Floor has. */
  const stopping = useRef(false)
  useEffect(() => {
    pageRef.current = page
    uiRef.current = ui
  }, [page, ui])

  /** Show `conv` as Floor has it now; one that's gone is forgotten. */
  const load = useCallback(
    (conv: string, signal?: AbortSignal) =>
      assistantApi.get(conv).then(
        (c) => {
          if (signal?.aborted) return
          setId(c.id)
          setItems(c.items)
          setRunning(c.busy)
        },
        () => {
          if (signal?.aborted) return
          remember(project, null)
          setId(null)
          setItems([])
          setRunning(false)
        },
      ),
    [project],
  )

  // A new scope starts empty; its last conversation comes back below.
  const [scope, setScope] = useState(project)
  if (scope !== project) {
    setScope(project)
    setId(null)
    setItems([])
    setRunning(false)
  }
  // Stop reading the old scope's turn (it goes on on Floor) and bring back this one's.
  useEffect(() => {
    openText.current = false
    const ctl = new AbortController()
    const last = remembered(project)
    if (last) void load(last, ctl.signal)
    return () => {
      ctl.abort()
      reading.current?.abort()
      reading.current = null
    }
  }, [project, load])

  // A turn that runs where we aren't reading it (another tab, or one we left): check back.
  useEffect(() => {
    if (!running || reading.current || !id) return
    const t = window.setTimeout(() => void load(id), 2500)
    return () => window.clearTimeout(t)
  }, [running, id, load, items])

  const run = useCallback(
    async (go: (on: (e: AssistantEvent) => void, signal: AbortSignal) => Promise<void>, known: string | null) => {
      const ctl = new AbortController()
      reading.current = ctl
      setRunning(true)
      openText.current = false
      queue.current = []
      // A new conversation's id arrives in the stream; an old one's is known.
      const conv: { id: string | null } = { id: known }
      const on = (e: AssistantEvent) => {
        if (ctl.signal.aborted) return
        if (e.type === 'conversation') {
          conv.id = e.id
          setId(e.id)
          remember(project, e.id)
          return
        }
        if (e.type === 'item' && e.item.kind === 'action') {
          const { kind: _kind, ...action } = e.item
          const at = queue.current.findIndex((a) => a.id === action.id)
          if (action.status === 'pending') {
            if (at < 0) queue.current.push(action)
          } else if (at >= 0) queue.current.splice(at, 1)
        }
        setItems((prev) => {
          const [next, open] = applyEvent(prev, openText.current, e)
          openText.current = open
          return next
        })
      }
      // The call being run, until Floor has its answer.
      let owing: Action | null = null
      try {
        await go(on, ctl.signal)
        // The model asked for the page: do it here, hand back what happened, and read on.
        while (queue.current.length > 0 && !ctl.signal.aborted && conv.id) {
          const call = queue.current.shift()
          if (!call) break
          owing = call
          setLive(call.id)
          approvalsStore.running(call.id)
          const host = uiRef.current
          const out = await runUiCall(
            call.tool,
            call.input,
            { navigate: host?.navigate ?? (async () => ({ ok: false, result: 'No page to go to.' })) },
            ctl.signal,
          )
          approvalsStore.running(null)
          setLive(null)
          if (ctl.signal.aborted) break
          await assistantApi.uiResult(conv.id, call.id, out, on, ctl.signal)
          owing = null
        }
      } catch (err) {
        if (!ctl.signal.aborted) setItems((prev) => [...prev, { kind: 'note', text: errorMessage(err) }])
      } finally {
        approvalsStore.running(null)
        approvalsStore.cancelAll()
        setLive(null)
        if (ctl.signal.aborted && conv.id) {
          // Stopped or left: Floor is still waiting for an answer to each call it handed over.
          const id = conv.id
          const owed = [...(owing ? [owing] : []), ...queue.current]
          queue.current = []
          const cancelled = Promise.allSettled(owed.map((c) => assistantApi.uiCancel(id, c.id)))
          if (stopping.current) void cancelled.then(() => load(id))
        }
        stopping.current = false
        if (reading.current === ctl) {
          reading.current = null
          setRunning(false)
          void queryClient.invalidateQueries({ queryKey: ['assistant', 'conversations'] })
        }
      }
    },
    [project, queryClient, load],
  )

  const ask = useCallback(
    (text: string) => {
      const message = text.trim()
      if (!message || running) return
      const page = pageRef.current
      const ui_tools = uiRef.current ? uiTools(uiRef.current.pages) : undefined
      approvalsStore.reset()
      void run(
        (on, signal) =>
          id
            ? assistantApi.ask(id, { page, message, ui_tools }, on, signal)
            : assistantApi.start({ project, page, message, ui_tools }, on, signal),
        id,
      )
    },
    [id, project, run, running],
  )

  const decide = useCallback(
    (p: Proposal, approve: boolean) => {
      if (!id || running) return
      void run((on, signal) => assistantApi.decide(id, p.id, approve, on, signal), id)
    },
    [id, run, running],
  )

  const stop = useCallback(() => {
    stopping.current = true
    reading.current?.abort()
  }, [])

  const fresh = useCallback(() => {
    reading.current?.abort()
    reading.current = null
    remember(project, null)
    setId(null)
    setItems([])
    setRunning(false)
  }, [project])

  const open = useCallback(
    (conv: string) => {
      reading.current?.abort()
      reading.current = null
      remember(project, conv)
      void load(conv)
    },
    [project, load],
  )

  const remove = useCallback(() => {
    if (!id) return
    const conv = id
    fresh()
    void assistantApi
      .remove(conv)
      .catch(() => {})
      .finally(() => void queryClient.invalidateQueries({ queryKey: ['assistant', 'conversations'] }))
  }, [id, fresh, queryClient])

  return { enabled: status.data?.enabled, reason: status.data?.reason, model: status.data?.model, project, id, items, running, live, ask, stop, decide, fresh, open, remove }
}
