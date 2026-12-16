import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage } from '@/lib/api'
import { useBackends } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

function Stat({ label, value, tone }: { label: string; value: number | string; tone?: 'danger' | 'warning' }) {
  const color = tone === 'danger' ? 'text-destructive' : tone === 'warning' ? 'text-warning' : 'text-heading'
  return (
    <div className="min-w-[110px]">
      <div className="text-[13px] text-muted-foreground">{label}</div>
      <div className={`font-mono text-[22px] font-medium ${color}`}>{value}</div>
    </div>
  )
}

/** How the project's triggers (MQTT, device events, jobs, cron, batches) reach its backend. */
export function EnginePanel({ slug }: { slug: string }) {
  const q = useBackends(slug)
  const e = q.data
  return (
    <Card aria-labelledby="dd-engine">
      <CardHeader>
        <CardTitle id="dd-engine">Triggers</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {q.error ? <Alert tone="danger">{errorMessage(q.error)}</Alert> : null}
        {e ? (
          <>
            {e.dropped > 0 ? (
              <Alert tone="danger">
                {e.dropped.toLocaleString()} triggers were dropped: more than {e.max_waiting.toLocaleString()} waited for the backend,
                so the oldest went. Check that it keeps up (ack faster, batch MQTT, raise concurrency).
              </Alert>
            ) : null}
            <div className="flex flex-wrap gap-x-8 gap-y-3">
              <Stat label="In flight" value={e.backends.reduce((n, b) => n + b.in_flight, 0)} />
              <Stat label="Waiting" value={e.waiting.toLocaleString()} tone={e.waiting > e.max_waiting / 2 ? 'warning' : undefined} />
              <Stat label="Dropped" value={e.dropped.toLocaleString()} tone={e.dropped > 0 ? 'danger' : undefined} />
              <Stat label="Redelivered" value={e.redelivered.toLocaleString()} />
              <Stat label="Batches" value={e.batches_sent.toLocaleString()} />
              <Stat
                label="Per batch"
                value={e.batches_sent > 0 ? Math.round(e.batched_messages / e.batches_sent).toLocaleString() : '—'}
              />
              <Stat label="Skipped ticks" value={e.skipped_ticks.toLocaleString()} />
            </div>
            {e.backends.length === 0 ? (
              <p className="m-0 text-[14px] text-subtle">
                No backend is linked; triggers wait (up to {e.max_waiting.toLocaleString()}) until one is.
              </p>
            ) : (
              <ul className="m-0 list-none p-0 text-[14px]">
                {e.backends.map((b) => (
                  <li key={b.connection} className="border-b border-divider py-2 last:border-b-0">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-heading">{b.name}</span>
                        <Badge tone={b.state === 'live' ? 'success' : b.state === 'draining' ? 'warning' : 'neutral'}>{b.state}</Badge>
                      </div>
                      <span className="text-subtle">
                        {b.delivered.toLocaleString()} sent · {b.failed.toLocaleString()} failed · linked {formatWhen(b.connected_at)}
                      </span>
                    </div>
                    {b.triggers.length > 0 ? (
                      <div className="mt-1 font-mono text-[12px] break-words text-muted-foreground">{b.triggers.join(' · ')}</div>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </>
        ) : q.isLoading ? (
          <p className="m-0 text-[14px] text-subtle">Loading…</p>
        ) : null}
      </CardContent>
    </Card>
  )
}
