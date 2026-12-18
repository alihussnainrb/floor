import { Badge } from '@/components/ui/badge'
import type { Deployment } from '@/lib/api'

export const kindLabel = { site: 'site', app: 'app', worker: 'worker' } as const

export function shortSha(sha: string) {
  return sha.slice(0, 7)
}

/** `Production`, `Staging` (an environment's deploys), or an old `Preview #48`. */
export function envLabel(d: Deployment, environment = 'production') {
  if (d.environment !== 'production') return `Preview #${d.pr ?? '?'}`
  return environment.charAt(0).toUpperCase() + environment.slice(1)
}

export function prUrl(d: Deployment) {
  return d.repository && d.pr ? `https://github.com/${d.repository}/pull/${d.pr}` : null
}

export function hostOf(url: string) {
  return url.replace(/^https?:\/\//, '')
}

/** What it shipped, in a few words. */
export function artifactText(d: Deployment) {
  const a = d.artifact as Record<string, unknown>
  if (d.kind === 'site' && typeof a.files === 'number') {
    const kb = Math.ceil(Number(a.bytes ?? 0) / 1024)
    return `${a.files} files · ${kb >= 1024 ? `${(kb / 1024).toFixed(1)} MB` : `${kb} KB`}`
  }
  if (d.kind === 'app' && typeof a.release === 'string') return a.release
  return '—'
}

export function StatusBadge({ d }: { d: Deployment }) {
  if (d.status === 'ready' && d.active) return <Badge tone="success">Live</Badge>
  switch (d.status) {
    case 'ready':
      // A production deploy that isn't live any more was replaced by a newer one.
      return d.environment === 'production' ? <Badge tone="neutral">Replaced</Badge> : <Badge tone="brand">Ready</Badge>
    case 'pending':
    case 'deploying':
      return <Badge tone="info">Deploying</Badge>
    case 'failed':
      return <Badge tone="danger">Failed</Badge>
    default:
      return <Badge tone="neutral">Removed</Badge>
  }
}
