import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { SkeletonRows } from '@/components/ui/skeleton'
import { errorMessage } from '@/lib/api'
import { useBackends } from '@/lib/queries'
import { cn, whenIn } from '@/lib/utils'

function Count({ label, value, foot, tone }: { label: string; value: number; foot?: string; tone?: 'danger' | 'warning' }) {
  return (
    <div className="min-w-[116px] flex-1">
      <dt className="text-[13px] text-muted-foreground">{label}</dt>
      <dd className={cn('m-0 mt-0.5 text-[20px] font-semibold tracking-[-0.02em] tabular-nums', tone === 'danger' ? 'text-destructive' : tone === 'warning' ? 'text-warning' : 'text-heading')}>
        {value.toLocaleString()}
      </dd>
      {foot ? <dd className="m-0 text-[12.5px] text-muted-foreground">{foot}</dd> : null}
    </div>
  )
}

/** How the project's triggers (MQTT, device events, jobs, cron, batches) reach its backend. */
export function EnginePanel({ slug }: { slug: string }) {
  const q = useBackends(slug)
  const e = q.data
  const quiet = !!e && e.backends.length === 0 && e.waiting + e.dropped + e.redelivered + e.batches_sent === 0
  return (
    <Card aria-labelledby="dd-engine" className="gap-0 p-0">
      <div className="flex items-center justify-between gap-3 border-b border-divider px-4 py-3">
        <h2 id="dd-engine" className="m-0 text-[14px] font-medium text-heading">
          Triggers
        </h2>
        <span className="text-[13.5px] text-muted-foreground">Device events, jobs and cron it runs</span>
      </div>
      {q.error ? (
        <div className="p-4">
          <Alert tone="danger">{errorMessage(q.error)}</Alert>
        </div>
      ) : !e ? (
        <SkeletonRows rows={2} />
      ) : quiet ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">
          This version hasn't linked to Floor, so nothing triggers it. Backends built with the <span className="font-mono text-[13px]">floor</span> crate link as they
          start; up to {e.max_waiting.toLocaleString()} triggers wait for one.
        </p>
      ) : (
        <div className="flex flex-col gap-4 px-4 py-4">
          {e.dropped > 0 ? (
            <Alert tone="danger">
              {e.dropped.toLocaleString()} triggers were dropped: more than {e.max_waiting.toLocaleString()} waited for the backend, so the oldest went. Check that it
              keeps up (ack faster, batch MQTT, raise concurrency).
            </Alert>
          ) : null}
          <dl className="m-0 flex flex-wrap gap-x-6 gap-y-4">
            <Count label="In flight" value={e.backends.reduce((n, b) => n + b.in_flight, 0)} />
            <Count label="Waiting" value={e.waiting} foot={`of ${e.max_waiting.toLocaleString()}`} tone={e.waiting > e.max_waiting / 2 ? 'warning' : undefined} />
            <Count label="Sent again" value={e.redelivered} />
            <Count
              label="Batches"
              value={e.batches_sent}
              foot={e.batches_sent > 0 ? `${Math.round(e.batched_messages / e.batches_sent).toLocaleString()} in each` : undefined}
            />
            {e.skipped_ticks > 0 ? <Count label="Cron runs skipped" value={e.skipped_ticks} tone="warning" /> : null}
          </dl>
          {e.backends.length > 0 ? (
            <ul className="m-0 list-none border-t border-divider p-0 text-[14px]">
              {e.backends.map((b) => (
                <li key={b.connection} className="border-b border-divider py-3 last:border-b-0 last:pb-0">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <span className="font-mono text-[13px] text-heading">{b.name}</span>
                      <Badge tone={b.state === 'live' ? 'success' : b.state === 'draining' ? 'warning' : 'neutral'}>{b.state[0].toUpperCase() + b.state.slice(1)}</Badge>
                    </div>
                    <span className="text-[13px] text-muted-foreground">
                      {b.delivered.toLocaleString()} sent · {b.failed.toLocaleString()} failed · linked {whenIn(b.connected_at)}
                    </span>
                  </div>
                  {b.triggers.length > 0 ? <div className="mt-1 font-mono text-[12px] break-words text-muted-foreground">{b.triggers.join(' · ')}</div> : null}
                </li>
              ))}
            </ul>
          ) : (
            <p className="m-0 text-[14px] text-muted-foreground">No backend is linked now; triggers wait until one is.</p>
          )}
        </div>
      )}
    </Card>
  )
}
