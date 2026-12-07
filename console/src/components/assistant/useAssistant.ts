import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useRef, useState } from 'react'

import { errorMessage } from '@/lib/api'
import { type AssistantEvent, type AssistantItem, type PageContext, type Proposal, applyEvent, assistantApi } from '@/lib/assistant'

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

export interface AssistantState {
  enabled: boolean | undefined
  /** Why the assistant is off, from floord: which setting to fill in. */
  reason: string | undefined
  project: string | null
  id: string | null
  items: AssistantItem[]
  running: boolean
  ask: (text: string) => void
  decide: (proposal: Proposal, approve: boolean) => void
  fresh: () => void
  open: (id: string) => void
  remove: () => void
}

/**
 * The conversation for the project you're in (or Floor's own pages): the last one comes back
 * when you return. A turn keeps running on Floor if you leave; coming back shows where it got.
 */
export function useAssistant(project: string | null, page: PageContext, enabled = true): AssistantState {
  const queryClient = useQueryClient()
  const status = useQuery({ queryKey: ['assistant', 'status'], queryFn: assistantApi.status, staleTime: 5 * 60_000, enabled })
  const [id, setId] = useState<string | null>(null)
  const [items, setItems] = useState<AssistantItem[]>([])
  const [running, setRunning] = useState(false)
  const openText = useRef(false)
  const reading = useRef<AbortController | null>(null)
  const pageRef = useRef(page)
  useEffect(() => {
    pageRef.current = page
  }, [page])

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
    async (go: (on: (e: AssistantEvent) => void, signal: AbortSignal) => Promise<void>) => {
      const ctl = new AbortController()
      reading.current = ctl
      setRunning(true)
      openText.current = false
      const on = (e: AssistantEvent) => {
        if (ctl.signal.aborted) return
        if (e.type === 'conversation') {
          setId(e.id)
          remember(project, e.id)
          return
        }
        setItems((prev) => {
          const [next, open] = applyEvent(prev, openText.current, e)
          openText.current = open
          return next
        })
      }
      try {
        await go(on, ctl.signal)
      } catch (err) {
        if (!ctl.signal.aborted) setItems((prev) => [...prev, { kind: 'note', text: errorMessage(err) }])
      } finally {
        if (reading.current === ctl) {
          reading.current = null
          setRunning(false)
          void queryClient.invalidateQueries({ queryKey: ['assistant', 'conversations'] })
        }
      }
    },
    [project, queryClient],
  )

  const ask = useCallback(
    (text: string) => {
      const message = text.trim()
      if (!message || running) return
      const page = pageRef.current
      void run((on, signal) =>
        id ? assistantApi.ask(id, { page, message }, on, signal) : assistantApi.start({ project, page, message }, on, signal),
      )
    },
    [id, project, run, running],
  )

  const decide = useCallback(
    (p: Proposal, approve: boolean) => {
      if (!id || running) return
      void run((on, signal) => assistantApi.decide(id, p.id, approve, on, signal))
    },
    [id, run, running],
  )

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

  return { enabled: status.data?.enabled, reason: status.data?.reason, project, id, items, running, ask, decide, fresh, open, remove }
}
