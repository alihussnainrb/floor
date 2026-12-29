// What the Functions page and a call's own page share: a call's kind, its name, how it ended, and
// times to the millisecond.

import { ClockIcon, CpuIcon, GlobeIcon, ListChecksIcon, LoaderCircleIcon, type LucideIcon, RadioIcon, ZapIcon } from 'lucide-react'

import { smooth } from '@/components/charts/AreaChart'
import { Badge } from '@/components/ui/badge'
import type { CallKind, FunctionCall } from '@/lib/api'
import { cn, formatClock, timeZone } from '@/lib/utils'

export const KINDS: Record<CallKind, { label: string; icon: LucideIcon }> = {
  request: { label: 'Request', icon: GlobeIcon },
  mqtt: { label: 'MQTT', icon: RadioIcon },
  device: { label: 'Device', icon: CpuIcon },
  event: { label: 'Event', icon: ZapIcon },
  job: { label: 'Job', icon: ListChecksIcon },
  cron: { label: 'Schedule', icon: ClockIcon },
}

/** `18 ms`, `1.4 s`, `30.0 s`, `4 min 12 s`, `2 h 5 min`. */
export function formatMs(ms: number) {
  if (ms < 1000) return `${Math.round(ms)} ms`
  if (ms < 59_950) return `${(ms / 1000).toFixed(1)} s`
  const s = Math.round(ms / 1000)
  if (s < 3600) return s % 60 ? `${Math.floor(s / 60)} min ${s % 60} s` : `${s / 60} min`
  const min = Math.round(s / 60)
  return min % 60 ? `${Math.floor(min / 60)} h ${min % 60} min` : `${min / 60} h`
}

/** `14:32:08.412` in your time zone; one from yesterday says its day instead of the milliseconds. */
export function callClock(iso: string) {
  const clock = formatClock(iso)
  if (clock.length > 8) return clock
  return new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    fractionalSecondDigits: 3,
    hour12: false,
    timeZone: timeZone(),
  }).format(new Date(iso))
}

/** A call by what it was: `GET /api/zones`, or `outage.check · zone 6`. */
export function CallName({ call: c, title = false }: { call: Pick<FunctionCall, 'method' | 'what' | 'about'>; title?: boolean }) {
  if (c.method)
    return (
      <span className={cn('font-mono', !title && 'text-[13px]')}>
        {c.method} {c.what}
      </span>
    )
  return (
    <>
      <span className={cn(title && 'font-mono')}>{c.what}</span>
      {c.about ? ` · ${c.about}` : ''}
    </>
  )
}

export const callText = (c: Pick<FunctionCall, 'method' | 'what' | 'about'>) =>
  c.method ? `${c.method} ${c.what}` : c.about ? `${c.what} · ${c.about}` : c.what

/** How it ended: a request's status, or what became of the event. */
export function CallOutcome({ call: c, tries = true }: { call: FunctionCall; tries?: boolean }) {
  const nth = tries ? ` · try ${c.attempt}` : ''
  switch (c.result) {
    case 'running':
      return (
        <Badge tone="info">
          <LoaderCircleIcon className="size-3 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          Running
        </Badge>
      )
    case 'left':
      return <Badge>{c.kind === 'request' ? 'Caller left' : 'Cut off'}</Badge>
    case 'retried':
      return <Badge tone="warning">Tried again{nth}</Badge>
    case 'dropped':
      return <Badge tone="danger">Dropped{nth}</Badge>
  }
  if (c.kind === 'request' && c.status !== null)
    return (
      <span
        className={cn(
          'font-mono text-[13px]',
          c.result === 'failed' ? 'text-destructive' : c.result === 'rejected' ? 'text-warning' : 'text-muted-foreground',
        )}
      >
        {c.status}
      </span>
    )
  switch (c.result) {
    case 'ok':
      return <Badge tone="success">Done</Badge>
    case 'rejected':
      return <Badge tone="warning">Refused</Badge>
    default:
      return <Badge tone="danger">{c.kind === 'request' ? 'No answer' : 'Failed'}</Badge>
  }
}

/** The last days as a small line, oldest first. The numbers beside it say how much. */
export function Sparkline({ values, className }: { values: number[]; className?: string }) {
  const [w, h, pad] = [100, 20, 2]
  const top = Math.max(...values, 1)
  const at = values.map((v, i): [number, number] => [(i / Math.max(1, values.length - 1)) * w, h - pad - (v / top) * (h - 2 * pad)])
  return (
    <svg aria-hidden="true" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" className={cn('block h-5 w-full max-w-[120px]', className)}>
      <path
        d={smooth(at)}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  )
}
