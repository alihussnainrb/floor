import { Badge } from '@/components/ui/badge'
import type { Release, Rollout } from '@/lib/api'

export function releaseName(r: Release) {
  return `${r.target} ${r.version}`
}

export const kindLabel = { firmware: 'Firmware', model: 'Edge model' } as const

export function SignatureCell({ release }: { release: Release }) {
  if (release.status === 'verified') {
    return <span className="font-semibold text-success">Verified</span>
  }
  if (release.status === 'rejected') {
    return (
      <span className="font-semibold text-destructive" title={release.problem ?? undefined}>
        Rejected
      </span>
    )
  }
  return <span className="font-semibold text-warning">Waiting for upload</span>
}

/** One line for a rollout: where it is and how far it got. */
export function RolloutSummary({ release }: { release: Release }) {
  const r = release.rollout
  if (!r) {
    if (release.status === 'rejected') return <Badge tone="danger">Blocked</Badge>
    if (release.status === 'pending') return <Badge tone="neutral">Not uploaded</Badge>
    return <Badge tone="neutral">Staged</Badge>
  }
  if (r.state === 'complete') {
    return (
      <Badge tone="success">
        Complete · {r.installed}/{r.total}
      </Badge>
    )
  }
  if (r.state === 'aborted') return <Badge tone="neutral">Aborted · {r.installed}/{r.total}</Badge>
  if (r.state === 'paused') {
    return <Badge tone="warning">Paused{r.failed ? ` · ${r.failed} failed` : ''}</Badge>
  }
  const ring = r.rings.find((x) => x.ring === r.ring)
  const pct = r.total ? Math.round((r.installed / r.total) * 100) : 0
  return (
    <div>
      <div className="font-semibold text-accent-foreground">
        Ring {r.ring} · {ring?.percent ?? 0}%
      </div>
      <div
        className="mt-1 h-1 w-[120px] rounded-sm bg-divider"
        role="progressbar"
        aria-valuenow={pct}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-label="Installed"
      >
        <div className="h-full rounded-sm bg-brand" style={{ width: `${pct}%` }} />
      </div>
    </div>
  )
}

export function rolloutHeadline(r: Rollout | null) {
  if (!r) return { label: 'Not rolled out', tone: 'neutral' as const }
  switch (r.state) {
    case 'rolling':
      return { label: `Rolling out · ring ${r.ring} of ${r.rings.length}`, tone: 'brand' as const }
    case 'paused':
      return { label: 'Paused', tone: 'warning' as const }
    case 'complete':
      return { label: 'Complete', tone: 'success' as const }
    case 'aborted':
      return { label: 'Aborted', tone: 'neutral' as const }
  }
}
