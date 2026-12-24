import { CheckIcon, CircleAlertIcon, XIcon } from 'lucide-react'
import { useEffect, useRef, useSyncExternalStore } from 'react'
import { Link } from 'react-router'

import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

type Tone = 'success' | 'error' | 'pending'

export interface Toast {
  id: number
  tone: Tone
  title: string
  body?: string
  link?: { label: string; to: string }
  /** A button on a success, to take it back while it shows. */
  action?: { label: string; onClick: () => void }
}

let toasts: Toast[] = []
let nextId = 1
const listeners = new Set<() => void>()

function emit() {
  for (const l of listeners) l()
}

function add(t: Omit<Toast, 'id'>): number {
  const id = nextId++
  // At most four on screen: the oldest go first.
  toasts = [...toasts, { ...t, id }].slice(-4)
  emit()
  return id
}

function dismiss(id: number) {
  toasts = toasts.filter((t) => t.id !== id)
  emit()
}

/**
 * Feedback for something the operator did: pending while it runs, then done or failed. Success
 * fades after 4 s (10 s with a button on it); errors stay until closed.
 */
export const toast = {
  success: (title: string, body?: string, link?: Toast['link'], action?: Toast['action']) =>
    add({ tone: 'success', title, body, link, action }),
  error: (title: string, body?: string) => add({ tone: 'error', title, body }),
  pending: (title: string) => add({ tone: 'pending', title }),
  /** Replace a pending toast with its outcome. */
  settle: (id: number, t: Omit<Toast, 'id'>) => {
    toasts = toasts.map((x) => (x.id === id ? { ...t, id } : x))
    emit()
  },
  dismiss,
}

function useToasts() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => toasts,
    () => toasts,
  )
}

function ToastItem({ t }: { t: Toast }) {
  useEffect(() => {
    if (t.tone !== 'success') return
    const timer = setTimeout(() => dismiss(t.id), t.action ? 10_000 : 4000)
    return () => clearTimeout(timer)
  }, [t.id, t.tone, t.action])

  return (
    <div
      className={cn(
        'pointer-events-auto flex items-start gap-2.5 rounded-xl border bg-popover px-3.5 py-3 shadow-float',
        t.tone === 'error' ? 'border-destructive-border' : 'border-border',
      )}
    >
      {t.tone === 'success' ? (
        <span className="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full bg-success-bg text-success">
          <CheckIcon className="size-3.5" aria-hidden="true" />
        </span>
      ) : t.tone === 'error' ? (
        <span className="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full bg-destructive-bg text-destructive">
          <CircleAlertIcon className="size-3.5" aria-hidden="true" />
        </span>
      ) : (
        <span
          className="mt-1 size-4 shrink-0 animate-spin rounded-full border-2 border-accent-border border-t-primary"
          aria-hidden="true"
        />
      )}
      <div className="min-w-0 flex-1">
        <div className="font-medium text-heading">{t.title}</div>
        {t.body || t.link ? (
          <div className="text-[14px] break-words text-subtle">
            {t.body}
            {t.link ? (
              <>
                {t.body ? ' ' : null}
                <Link to={t.link.to} onClick={() => dismiss(t.id)}>
                  {t.link.label}
                </Link>
              </>
            ) : null}
          </div>
        ) : null}
        {t.action ? (
          <Button
            variant="secondary"
            size="sm"
            className="mt-2"
            onClick={() => {
              dismiss(t.id)
              t.action?.onClick()
            }}
          >
            {t.action.label}
          </Button>
        ) : null}
      </div>
      {t.tone !== 'pending' ? (
        <button
          type="button"
          onClick={() => dismiss(t.id)}
          className="cursor-pointer rounded-sm p-0.5 text-muted-foreground hover:bg-muted hover:text-heading"
        >
          <XIcon className="size-4" aria-hidden="true" />
          <span className="sr-only">Dismiss</span>
        </button>
      ) : null}
    </div>
  )
}

/**
 * Where toasts show: bottom right, or along the bottom on a phone. It lives in the browser's top
 * layer, like the UI SDK's dialogs, and is shown again with each change so it stays above one
 * that opened since.
 */
export function Toaster() {
  const all = useToasts()
  const errors = all.filter((t) => t.tone === 'error')
  const others = all.filter((t) => t.tone !== 'error')
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const el = box.current
    if (!el) return
    if (el.matches(':popover-open')) el.hidePopover()
    if (all.length > 0) el.showPopover()
  }, [all])
  return (
    <div
      ref={box}
      popover="manual"
      data-toaster=""
      className="pointer-events-none fixed top-auto bottom-3 left-3 m-0 flex w-[calc(100%-1.5rem)] flex-col gap-2 overflow-visible border-0 bg-transparent p-0 sm:right-5 sm:bottom-5 sm:left-auto sm:w-[380px]"
    >
      {/* Errors are announced at once, the rest politely. The explicit aria-live keeps them
          announced while a dialog hides the rest of the page from screen readers. */}
      <div role="alert" aria-live="assertive" className="flex flex-col gap-2">
        {errors.map((t) => (
          <ToastItem key={t.id} t={t} />
        ))}
      </div>
      <div role="status" aria-live="polite" className="flex flex-col gap-2">
        {others.map((t) => (
          <ToastItem key={t.id} t={t} />
        ))}
      </div>
    </div>
  )
}
