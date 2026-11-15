import type { CronEntry, GatewayRoute, Worker, WorkerInvocation } from '@/lib/api'
import { Badge } from '@/components/ui/badge'

export interface Trigger {
  kind: 'HTTP' | 'Queue' | 'Cron' | 'API'
  label: string
}

/** What runs a worker: its gateway routes, its queue and the cron entries feeding that queue. */
export function workerTriggers(w: Worker, routes: GatewayRoute[], cron: CronEntry[]): Trigger[] {
  const out: Trigger[] = []
  for (const r of routes) {
    if (r.kind === 'worker' && r.worker === w.name && r.project === w.project) {
      out.push({ kind: 'HTTP', label: `${r.hostname}${r.path_prefix === '/' ? '' : r.path_prefix}` })
    }
  }
  if (w.queue) {
    out.push({ kind: 'Queue', label: w.queue })
    for (const c of cron) {
      if (c.project === w.project && c.queue === w.queue) {
        out.push({ kind: 'Cron', label: `${c.schedule} (${c.name})` })
      }
    }
  }
  if (w.exports.includes('http') && !out.some((t) => t.kind === 'HTTP')) {
    out.push({ kind: 'API', label: 'invoke only, no route' })
  }
  return out
}

export function TriggerChip({ trigger }: { trigger: Trigger }) {
  return (
    <span className="mr-1 mb-1 inline-flex max-w-full items-baseline gap-1.5 rounded-full border border-border bg-muted px-2.5 py-0.5 text-[13px]">
      <span className="font-semibold text-subtle">{trigger.kind}</span>
      <span className="truncate font-mono">{trigger.label}</span>
    </span>
  )
}

/** `0.3%`, or `0%` when nothing ran. */
export function errorRate(errors: number, runs: number) {
  if (!runs) return '0%'
  const pct = (errors / runs) * 100
  return `${pct < 1 && pct > 0 ? pct.toFixed(1) : Math.round(pct)}%`
}

/** The 99th percentile of run durations, in ms. */
export function p99(invocations: WorkerInvocation[]) {
  if (!invocations.length) return null
  const sorted = invocations.map((i) => i.duration_ms).sort((a, b) => a - b)
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.99) - 1)] ?? null
}

export function formatMs(ms: number) {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1)} s`
  return `${ms} ms`
}

export function WorkerStatusBadge({ worker }: { worker: Worker }) {
  if (!worker.enabled) return <Badge tone="neutral">Disabled</Badge>
  if (worker.active_version === null) return <Badge tone="neutral">Not deployed</Badge>
  if (worker.problem) return <Badge tone="warning">Needs attention</Badge>
  return <Badge tone="success">Running v{worker.active_version}</Badge>
}

const outcomeTone = {
  ok: 'success',
  error: 'danger',
  timeout: 'danger',
  memory: 'danger',
  busy: 'warning',
} as const

const outcomeLabel = {
  ok: 'OK',
  error: 'Error',
  timeout: 'Timed out',
  memory: 'Out of memory',
  busy: 'Busy',
} as const

export function OutcomeBadge({ invocation }: { invocation: WorkerInvocation }) {
  return (
    <Badge tone={outcomeTone[invocation.outcome]}>
      {outcomeLabel[invocation.outcome]}
      {invocation.status ? ` · ${invocation.status}` : ''}
    </Badge>
  )
}
