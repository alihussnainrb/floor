import { CheckIcon, ChevronRightIcon, ShieldAlertIcon, XIcon } from 'lucide-react'
import { useState } from 'react'

import { JsonBlock } from '@/components/assistant/JsonBlock'
import { Prose } from '@/components/assistant/Prose'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { type Approval, approvalsStore } from '@/lib/agent'
import type { Proposal } from '@/lib/assistant'
import { deepColor } from '@/lib/colors'
import { cn } from '@/lib/utils'

const METHOD_TONE = { POST: 'success', PUT: 'warning', PATCH: 'warning', DELETE: 'danger' } as const

function Outcome({ status, result }: { status: Proposal['status']; result?: string }) {
  if (status === 'approved') {
    return (
      <span className="flex items-center gap-1.5 text-[13px] text-success">
        <CheckIcon className="size-3.5 shrink-0" aria-hidden="true" />
        Done.
      </span>
    )
  }
  if (status === 'failed') {
    return (
      <span className="flex items-start gap-1.5 text-[13px] text-destructive">
        <XIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span className="min-w-0 break-words">It didn't work: {result ?? 'Floor refused it.'}</span>
      </span>
    )
  }
  return <span className="text-[13px] text-faint">Not now. Nothing was changed.</span>
}

/** A change to Floor the assistant suggests: what it does, the request behind it, and your say. */
export function ProposalCard({
  p,
  accent,
  busy,
  onDecide,
}: {
  p: Proposal
  accent: string
  busy: boolean
  onDecide: (approve: boolean) => void
}) {
  const [open, setOpen] = useState(false)
  const pending = p.status === 'pending'
  const tone = METHOD_TONE[p.method.toUpperCase() as keyof typeof METHOD_TONE] ?? 'neutral'
  return (
    <div className={cn('flex flex-col gap-2.5 rounded-[16px] border bg-inner p-4', pending ? 'border-input' : 'border-border')}>
      <div className="flex min-w-0 items-center gap-2">
        <Badge tone={tone} className="px-2 py-0 font-mono text-[11px]">
          {p.method}
        </Badge>
        <span className="min-w-0 truncate font-mono text-[12px] text-faint">{p.path.replace(/^\/v1/, '')}</span>
      </div>
      <strong className="font-medium text-ink">{p.title}</strong>
      <Prose text={p.explain} className="text-[13.5px] text-muted-foreground" />
      {p.body !== undefined ? (
        <>
          <button
            type="button"
            onClick={() => setOpen((o) => !o)}
            aria-expanded={open}
            className="flex cursor-pointer items-center gap-1 self-start border-0 bg-transparent p-0 text-[12.5px] text-faint hover:text-subtle"
          >
            <ChevronRightIcon className={cn('size-3 shrink-0 transition-transform', open && 'rotate-90')} aria-hidden="true" />
            What it sends
          </button>
          {open ? <JsonBlock text={JSON.stringify(p.body)} label="the request body" max={200} /> : null}
        </>
      ) : null}
      {pending ? (
        <span className="flex flex-wrap gap-2 pt-0.5">
          <Button size="sm" disabled={busy} onClick={() => onDecide(true)} style={{ background: deepColor(accent) }}>
            {p.action}
          </Button>
          <Button size="sm" variant="ghost" className="bg-active" disabled={busy} onClick={() => onDecide(false)}>
            Not now
          </Button>
        </span>
      ) : (
        <Outcome status={p.status} result={p.result} />
      )}
    </div>
  )
}

/** A step on the page the assistant is about to take, and has to ask you about first. */
export function ApprovalCard({ a, accent }: { a: Approval; accent: string }) {
  const pending = a.status === 'pending'
  return (
    <div className={cn('flex flex-col gap-2.5 rounded-[16px] border p-4', pending ? 'border-warning-border bg-warning-bg/40' : 'border-border bg-inner')}>
      <div className="flex items-start gap-2">
        <ShieldAlertIcon className={cn('mt-0.5 size-4 shrink-0', pending ? 'text-warning' : 'text-faint')} aria-hidden="true" />
        <div className="flex min-w-0 flex-col gap-0.5">
          <strong className="font-medium text-ink">{a.title}?</strong>
          {a.detail ? <span className="text-[13.5px] break-words text-muted-foreground">{a.detail}</span> : null}
        </div>
      </div>
      {a.changes.length > 0 ? (
        <div className="flex flex-col gap-1 rounded-[10px] border border-border bg-white px-2.5 py-2">
          <span className="text-[11.5px] font-medium tracking-wide text-faint uppercase">{pending ? 'Changed so far' : 'Changed'}</span>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
            {a.changes.map((c, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: changes in the order made
              <li key={i} className="text-[13px] break-words text-subtle">
                {c}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {pending ? (
        <span className="flex flex-wrap gap-2 pt-0.5">
          <Button size="sm" onClick={() => approvalsStore.decide(a.id, true)} style={{ background: deepColor(accent) }}>
            Go ahead
          </Button>
          <Button size="sm" variant="ghost" className="bg-active" onClick={() => approvalsStore.decide(a.id, false)}>
            Not now
          </Button>
        </span>
      ) : (
        <span className={cn('flex items-center gap-1.5 text-[13px]', a.status === 'approved' ? 'text-success' : 'text-faint')}>
          {a.status === 'approved' ? <CheckIcon className="size-3.5 shrink-0" aria-hidden="true" /> : null}
          {a.status === 'approved' ? 'Going ahead.' : a.status === 'declined' ? 'Not now. Nothing was pressed.' : 'Stopped.'}
        </span>
      )}
    </div>
  )
}
