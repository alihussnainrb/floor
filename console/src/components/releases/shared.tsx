import { CircleCheckIcon, CircleXIcon } from 'lucide-react'

import type { Release, Rollout } from '@/lib/api'

export function releaseName(r: Release) {
  return `${r.target} ${r.version}`
}

export const kindLabel = { firmware: 'Firmware', model: 'Edge model' } as const

export function SignatureCell({ release }: { release: Release }) {
  if (release.status === 'verified') {
    return (
      <span className="inline-flex items-center gap-1.5" title="Signature checked">
        <CircleCheckIcon className="size-4 text-success" aria-label="Verified" />
        <span className="font-mono text-[13px] text-foreground">{release.signed_by ?? 'Verified'}</span>
      </span>
    )
  }
  if (release.status === 'rejected') {
    return (
      <span className="inline-flex items-center gap-1.5 font-medium text-destructive" title={release.problem ?? undefined}>
        <CircleXIcon className="size-4" aria-hidden="true" />
        Rejected
      </span>
    )
  }
  return <span className="text-warning">Waiting for upload</span>
}

/** A rollout as a bar and one line: how far it got, or what replaced it. */
export function RolloutSummary({ release, replacedBy }: { release: Release; replacedBy?: string }) {
  const r = release.rollout
  if (!r) {
    if (release.status === 'rejected') return <span className="text-destructive">Blocked: signature didn't match</span>
    if (release.status === 'pending') return <span className="text-muted-foreground">Not uploaded yet</span>
    return <span className="text-muted-foreground">Not rolled out</span>
  }
  const pct = r.total ? Math.round((r.installed / r.total) * 100) : 0
  const tone = r.state === 'paused' ? 'bg-warning' : r.state === 'aborted' ? 'bg-faint' : 'bg-brand'
  const line =
    r.state === 'complete'
      ? replacedBy
        ? `Done, replaced by ${replacedBy}`
        : `Done · ${r.installed} of ${r.total}`
      : r.state === 'aborted'
        ? `Stopped · ${r.installed} of ${r.total} installed`
        : r.state === 'paused'
          ? `Paused at ring ${r.ring}${r.failed ? ` · ${r.failed} failed` : ''}`
          : `Ring ${r.ring} of ${r.rings.length} · ${r.installed} of ${r.total} installed`
  return (
    <div className="flex w-full max-w-[260px] flex-col gap-1.5">
      <div className="h-1.5 w-full rounded-full bg-divider" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label="Installed">
        <div className={`h-full rounded-full ${tone}`} style={{ width: `${r.state === 'complete' ? 100 : pct}%` }} />
      </div>
      <span className={r.state === 'paused' ? 'text-warning' : 'text-muted-foreground'}>{line}</span>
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
