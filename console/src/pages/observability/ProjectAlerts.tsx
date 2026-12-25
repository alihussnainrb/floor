import { useQuery } from '@tanstack/react-query'
import { ChevronDownIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { site } from '@/components/devices/shared'
import { LoadError, LoadErrorCard } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Alert as Banner } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { ShowAll, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type AlertGroup, alertText, groupAlerts, OFFLINE_RULE } from '@/lib/alerts'
import { type Alert, api, type Device } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAlertAction, useAlerts, useDevicesNamed, useWebhooks } from '@/lib/queries'
import { cn, formatDuration, formatTime, listed, secondsSince, together, whenIn } from '@/lib/utils'

const startOf = (a: Alert) => a.fired_at ?? a.started_at
const isSilenced = (a: Alert) => a.silenced_until !== null && secondsSince(a.silenced_until) === 0
const SHORT = 8

function sinceText(iso: string) {
  const held = secondsSince(iso)
  return held > 86_400 ? `For ${formatDuration(held)}` : `Since ${formatTime(iso)}`
}

/** What a group is about: the devices or cameras, named. */
function aboutText(g: AlertGroup) {
  const names = g.alerts.map((a) => a.labels.device ?? a.labels.camera).filter((x): x is string => !!x)
  return g.alerts.length > 1 && names.length === g.alerts.length ? listed(names) : null
}

function GroupRow({ g, slug, byHardware }: { g: AlertGroup; slug: string; byHardware: Map<string, Device> }) {
  const [open, setOpen] = useState(false)
  const [all, setAll] = useState(false)
  const act = useAlertAction()
  const pending = g.alerts[0].state === 'pending'
  const critical = g.severity === 'critical'
  const loud = g.alerts.filter((a) => !isSilenced(a))
  const unanswered = g.alerts.filter((a) => !a.acknowledged_by)
  const takers = [...new Set(g.alerts.map((a) => a.acknowledged_by?.split('@')[0]).filter((x): x is string => !!x))]
  const many = g.alerts.length > 1
  const one = byHardware.get(g.alerts[0].labels.device ?? '')
  const lines = all ? g.alerts : g.alerts.slice(0, SHORT)
  const sub = [
    aboutText(g) ?? (one?.name && one.name !== one.hardware_id ? one.name : null),
    takers.length ? `${listed(takers)} ${takers.length > 1 ? 'have' : 'has'} it` : null,
    loud.length === 0 ? `silenced until ${formatTime(g.alerts[0].silenced_until!)}` : null,
  ].filter(Boolean)
  const when = pending ? `Seen at ${formatTime(g.since)}` : sinceText(g.since)
  const title = <span className="font-medium text-heading">{g.title}</span>

  return (
    <li className="relative border-b border-divider last:border-b-0">
      <span aria-hidden="true" className={cn('absolute top-2.5 left-0 h-10 w-[3px] rounded-r', pending ? 'bg-border' : critical ? 'bg-destructive' : 'bg-warning')} />
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2.5 px-4 py-3 sm:pl-5">
        <div className="min-w-0 flex-[1_1_300px]">
          <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
            {pending ? <Badge tone="neutral">Not yet</Badge> : <Badge tone={critical ? 'danger' : 'warning'}>{critical ? 'Critical' : 'Warning'}</Badge>}
            {!many && one ? (
              <Link to={paths.device(slug, one.id)} className="no-underline hover:underline">
                {title}
              </Link>
            ) : (
              title
            )}
          </div>
          <div className="mt-1 text-[13px] text-muted-foreground">
            {sub.length ? `${sub.join(' · ')} · ` : ''}
            {g.own ? (
              <Link to={paths.rule(slug, g.rule)} className="text-muted-foreground no-underline hover:text-ink">
                rule <span className="font-mono text-[12.5px]">{g.rule}</span>
              </Link>
            ) : (
              "Floor's own rule"
            )}
            <span className="sm:hidden"> · {when}</span>
          </div>
        </div>
        <span className="text-[13px] whitespace-nowrap text-muted-foreground max-sm:hidden">{when}</span>
        <div className="flex items-center gap-1.5 max-sm:w-full">
          {!pending && loud.length ? (
            <Button
              size="sm"
              variant="ghost"
              disabled={act.isPending}
              onClick={() => act.mutate({ id: loud.map((a) => a.id), action: 'silence', minutes: 60, project: slug })}
            >
              Silence 1 h
            </Button>
          ) : null}
          {!pending && unanswered.length ? (
            <Button size="sm" variant="secondary" disabled={act.isPending} onClick={() => act.mutate({ id: unanswered.map((a) => a.id), action: 'acknowledge', project: slug })}>
              Acknowledge
            </Button>
          ) : null}
          {many ? (
            <Button size="icon" variant="ghost" className="max-sm:ml-auto" aria-expanded={open} aria-label={`Each of the ${g.alerts.length}`} onClick={() => setOpen(!open)}>
              <ChevronDownIcon className={cn('size-4 transition-transform', open && 'rotate-180')} aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>
      {open ? (
        <div className="border-t border-divider bg-shell">
          <ul className="m-0 list-none p-0 text-[13.5px]">
            {lines.map((a) => {
              const d = byHardware.get(a.labels.device ?? '')
              const where = d ? site(d) : null
              return (
                <li key={a.id} className="flex min-h-10 items-center gap-3 border-divider px-4 py-2 sm:pl-5 [&:not(:last-child)]:border-b">
                  <span className="min-w-0 flex-1">
                    {d ? (
                      <Link to={paths.device(slug, d.id)} className="text-foreground no-underline hover:text-ink hover:underline">
                        {alertText(a, slug)}
                      </Link>
                    ) : (
                      alertText(a, slug)
                    )}
                    {where ? <span className="text-muted-foreground"> · {where}</span> : null}
                  </span>
                  <span className="shrink-0 text-[13px] text-muted-foreground">{sinceText(startOf(a))}</span>
                </li>
              )
            })}
          </ul>
          {g.alerts.length > SHORT ? <ShowAll n={g.alerts.length} open={all} onToggle={() => setAll(!all)} /> : null}
        </div>
      ) : null}
    </li>
  )
}

/** What can open an alert here: the project's own rules, then the ones Floor keeps for every project. */
function RulesCard({ slug, floors }: { slug: string; floors: { id: string; name: string; description: string; severity: Alert['severity']; enabled: boolean }[] }) {
  const q = useQuery({ queryKey: ['projects', slug, 'rules'], queryFn: () => api.rules(slug) })
  const own = q.data ?? []
  const level = (s: Alert['severity']) => <Badge tone={s === 'critical' ? 'danger' : 'warning'}>{s === 'critical' ? 'Critical' : 'Warning'}</Badge>
  return (
    <Card aria-labelledby="pa-rules" className="gap-0 overflow-hidden p-0">
      <div className="flex items-center justify-between gap-3 border-b border-divider px-4 py-3">
        <h2 id="pa-rules" className="m-0 text-[14px] font-medium text-heading">
          What opens an alert
        </h2>
        <Link to={paths.rules(slug)} className="text-[13px] text-muted-foreground no-underline hover:text-ink">
          Rules
        </Link>
      </div>
      {q.isPending ? (
        <SkeletonRows rows={3} />
      ) : q.isLoadingError ? (
        <LoadError error={q.error} what="the rules" />
      ) : (
        <Table stack="lines" className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Rule</TableHead>
              <TableHead>When</TableHead>
              <TableHead>Severity</TableHead>
              <TableHead className="text-right">Last 30 days</TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {own.map((r) => (
              <TableRow key={r.name}>
                <TableCell>
                  <Link to={paths.rule(slug, r.name)} className="font-mono text-[13px] font-medium text-heading no-underline hover:underline">
                    {r.name}
                  </Link>
                </TableCell>
                <TableCell className="text-muted-foreground">{r.description || `Watches ${r.trigger.geofence ?? r.trigger.telemetry}`}</TableCell>
                <TableCell>{r.enabled ? level(r.severity) : <Badge tone="neutral">Off</Badge>}</TableCell>
                <TableCell className="text-right text-muted-foreground tabular-nums">{r.fired_30d ? `${r.fired_30d.toLocaleString()} times` : 'Quiet'}</TableCell>
              </TableRow>
            ))}
            {floors.map((r) => (
              <TableRow key={r.id}>
                <TableCell className="font-medium text-heading">{r.name}</TableCell>
                <TableCell className="text-muted-foreground">{r.description}</TableCell>
                <TableCell>{r.enabled ? level(r.severity) : <Badge tone="neutral">Off</Badge>}</TableCell>
                <TableCell className="text-right whitespace-nowrap text-muted-foreground">Floor's own</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Card>
  )
}

/** How many ended alerts Floor's answer holds at most. */
const RECENT_LISTED = 50

/** Watch › Alerts in a project: what's wrong now, one row per thing that needs someone. */
export function ProjectAlerts({ slug }: { slug: string }) {
  const alerts = useAlerts(true, slug)
  const byHardware = useDevicesNamed(slug, [...(alerts.data?.active ?? []), ...(alerts.data?.recent ?? [])].map((a) => a.labels.device ?? ''))
  const hooks = useWebhooks(slug)
  const placeOf = (hw: string) => {
    const d = byHardware.get(hw)
    return d ? site(d) : null
  }

  const o = alerts.data
  const firing = groupAlerts(o?.active.filter((a) => a.state === 'firing') ?? [], slug, placeOf)
  const pending = groupAlerts(o?.active.filter((a) => a.state === 'pending') ?? [], slug, placeOf)
  const crit = firing.filter((g) => g.severity === 'critical').length
  const warn = firing.length - crit
  const loud = firing.filter((g) => g.alerts.some((a) => !isSilenced(a)))
  // Alerts of a rule that ended within ten minutes of each other ended together.
  const ended = groupAlerts(o?.recent ?? [], slug)
    .flatMap((g) => together(g.alerts, (a) => a.resolved_at ?? startOf(a)).map((xs) => groupAlerts(xs, slug, placeOf)[0]))
    .map((g) => ({ g, at: g.alerts.map((a) => a.resolved_at ?? startOf(a)).sort().at(-1)! }))
    .sort((a, b) => b.at.localeCompare(a.at))
  const today = ended.filter((e) => new Date(e.at).toDateString() === new Date().toDateString())
  // Floor lists the newest 50 of the last day: when even the oldest of those ended today, there may be more.
  const cut = (o?.recent.length ?? 0) >= RECENT_LISTED && today.length === ended.length
  const longest = Math.max(0, ...today.map((e) => (Date.parse(e.at) - Date.parse(e.g.since)) / 1000))
  const told = (hooks.data ?? []).filter((h) => h.enabled && (h.events.length === 0 || h.events.some((e) => e === '*' || e.startsWith('alert.'))))

  const header = (
    <PageHeader
      title="Alerts"
      description="What's wrong now, and what tells you when something is."
      actions={
        <Button asChild>
          <Link to={`${paths.rules(slug)}?new=1`} className="no-underline">
            <PlusIcon aria-hidden="true" />
            New rule
          </Link>
        </Button>
      }
    />
  )

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        {header}
        {alerts.isLoadingError ? <LoadErrorCard error={alerts.error} what="the alerts" /> : null}
        {o && !o.metrics_ok ? <Banner tone="warning">Floor couldn't read its numbers at the last check, so Floor's own alerts hold still until it can. Your rules still run.</Banner> : null}

        {o ? (
          <Stats label="Alert numbers">
            <Stat
              label="Firing now"
              value={firing.length}
              foot={firing.length ? [crit ? `${crit} critical` : null, warn ? `${warn} warning${warn === 1 ? '' : 's'}` : null].filter(Boolean).join(' · ') : 'All quiet'}
              footTone={crit ? 'danger' : warn ? 'warning' : 'muted'}
            />
            <Stat label="Not firing yet" value={pending.length} foot={pending.length ? 'Fires if it holds' : 'Nothing close'} />
            <Stat label="Resolved today" value={cut ? `${today.length}+` : today.length} foot={today.length ? `Longest ${formatDuration(longest)}` : 'None today'} />
            <Stat label="Silenced" value={firing.length - loud.length} foot={firing.length > loud.length ? 'Muted for now' : 'Nothing muted'} />
          </Stats>
        ) : null}

        {alerts.isLoadingError ? null : (
          <Card aria-labelledby="pa-firing" className="gap-0 overflow-hidden p-0">
            <div className="border-b border-divider px-4 py-3">
              <h2 id="pa-firing" className="m-0 text-[14px] font-medium text-heading">
                Firing now
              </h2>
            </div>
            {!o ? (
              <SkeletonRows rows={3} />
            ) : firing.length + pending.length === 0 ? (
              <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">Nothing is wrong. When a rule holds, it shows here and on Home until it clears.</p>
            ) : (
              <ul className="m-0 list-none p-0">
                {[...firing, ...pending].map((g) => (
                  <GroupRow key={`${g.key}${g.alerts[0].state}`} g={g} slug={slug} byHardware={byHardware} />
                ))}
              </ul>
            )}
          </Card>
        )}

        <RulesCard slug={slug} floors={o?.rules ?? []} />
      </div>

      <aside aria-label="About alerts" className="rail">
        <RailSection title="Who hears about it" link={{ to: paths.webhooks(slug), label: 'Webhooks' }}>
          <dl className="m-0">
            <RailRow label="Webhooks">
              {hooks.isPending ? '…' : hooks.isLoadingError ? '—' : told.length ? `${told.length} get${told.length === 1 ? 's' : ''} alert events` : 'None get alert events'}
            </RailRow>
            <RailRow label="People">
              <Link to={paths.rules(slug)} className="text-foreground no-underline hover:underline">
                Set in each rule
              </Link>
            </RailRow>
          </dl>
        </RailSection>
        <RailSection title="Resolved lately">
          {ended.length ? (
            <ol className="m-0 mt-1.5 flex list-none flex-col gap-3.5 p-0">
              {ended.slice(0, 6).map(({ g, at }) => (
                <li key={`${g.key}${at}`} className="flex gap-3">
                  <span aria-hidden="true" className="mt-[7px] size-2 shrink-0 rounded-full bg-success" />
                  <div className="min-w-0">
                    <div className="text-heading">{g.rule === OFFLINE_RULE ? g.title.replace(/ (is|are) offline/, (_, v: string) => ` ${v === 'is' ? 'was' : 'were'} offline`) : g.title}</div>
                    <div className="text-[13px] text-muted-foreground">
                      Cleared {whenIn(at)} after {formatDuration(Math.max(1, (Date.parse(at) - Date.parse(g.since)) / 1000))}
                    </div>
                  </div>
                </li>
              ))}
            </ol>
          ) : (
            <p className="m-0 text-muted-foreground">{alerts.isPending ? 'Looking…' : alerts.isLoadingError ? '—' : 'Nothing has cleared in the last week.'}</p>
          )}
        </RailSection>
      </aside>
    </div>
  )
}
