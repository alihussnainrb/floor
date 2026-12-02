import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { MetricsTab } from '@/pages/observability/MetricsTab'
import { useReady, useSettings } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

const TONE = { ok: 'success', degraded: 'warning', down: 'danger', off: 'neutral' } as const
const LABEL = { ok: 'Running', degraded: 'Struggling', down: 'Down', off: 'Not set up' } as const

/** The machine Floor runs on: its graphs, and every service on it. */
export function Server() {
  const settings = useSettings()
  const ready = useReady()
  const s = settings.data
  return (
    <>
      <PageHeader
        title="Server"
        description={s ? `${s.host} · floord ${s.version}, up since ${formatWhen(s.started_at)} · ${s.timezone}` : undefined}
      />
      <MetricsTab />
      <Card aria-labelledby="sv-runs" className="overflow-hidden">
        <CardHeader>
          <CardTitle id="sv-runs">What it runs</CardTitle>
        </CardHeader>
        <ul className="m-0 flex list-none flex-col p-0 pb-2">
          {(ready.data?.checks ?? []).map((c) => (
            <li key={c.name} className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-5 py-2.5">
              <span className="flex flex-col">
                <span className="font-medium text-heading capitalize">{c.name}</span>
                {c.detail ? <span className="text-[14px] text-muted-foreground">{c.detail}</span> : null}
              </span>
              <Badge tone={c.ok ? 'success' : 'danger'}>{c.ok ? 'Running' : 'Down'}</Badge>
            </li>
          ))}
          {(s?.services ?? []).map((svc) => (
            <li key={svc.name} className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-5 py-2.5">
              <span className="flex flex-col">
                <span className="font-medium text-heading">{svc.name}</span>
                {svc.detail ? <span className="text-[14px] text-muted-foreground">{svc.detail}</span> : null}
                {svc.note ? <span className="text-[14px] text-subtle">{svc.note}</span> : null}
              </span>
              <Badge tone={TONE[svc.status]}>{LABEL[svc.status]}</Badge>
            </li>
          ))}
        </ul>
      </Card>
    </>
  )
}
