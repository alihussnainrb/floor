import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Alert as Banner } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { PageHeader } from '@/components/layout/PageHeader'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type Alert, type AlertRule, type AlertSeverity, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAlertAction, useAlerts, useDeleteAlertRule, usePutAlertRule, useSuperAdmin } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatDuration, formatTime, formatWhen, secondsSince } from '@/lib/utils'

function labelLine(a: Alert, project?: string) {
  return Object.entries(a.labels)
    .filter(([k, v]) => !['job', 'instance'].includes(k) && !(k === 'project' && v === project))
    .map(([k, v]) => `${k} ${v}`)
    .join(' · ')
}

function ActiveAlert({ alert, project }: { alert: Alert; project?: string }) {
  const act = useAlertAction()
  // Floor-wide, answering an alert is super admins' (it changes what Floor's on-call sees); on a
  // project's page its team answers its own alerts.
  const superAdmin = useSuperAdmin() === true
  const canAnswer = superAdmin || !!project
  const critical = alert.severity === 'critical'
  const pending = alert.state === 'pending'
  const silenced = alert.silenced_until !== null && secondsSince(alert.silenced_until) === 0
  const since = alert.fired_at ?? alert.started_at
  const held = secondsSince(since)
  const bar = pending ? 'bg-border' : critical ? 'bg-destructive' : 'bg-warning'
  const labels = labelLine(alert, project)
  return (
    <li className="relative flex flex-wrap items-center gap-x-5 gap-y-2 border-b border-divider py-3.5 pr-5 pl-6 last:border-b-0">
      <span aria-hidden="true" className={`absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-r ${bar}`} />
      <div className="min-w-0 flex-[1_1_360px]">
        <div className="flex flex-wrap items-center gap-2.5">
          {pending ? <Badge tone="neutral">Pending</Badge> : <Badge tone={critical ? 'danger' : 'warning'}>{critical ? 'Critical' : 'Warning'}</Badge>}
          <span className="font-medium text-heading">{alert.summary}</span>
        </div>
        <div className="mt-1 text-[13.5px] text-muted-foreground">
          Rule <span className="font-mono text-[13px]">{alert.rule}</span>
          {labels ? ` · ${labels}` : ''}
          {alert.acknowledged_by ? ` · acknowledged by ${alert.acknowledged_by}` : ''}
          {silenced ? ` · silenced until ${formatTime(alert.silenced_until!)}` : ''}
        </div>
        {act.error ? <div className="text-[13.5px] text-destructive">{errorMessage(act.error)}</div> : null}
      </div>
      <span className="text-[13.5px] whitespace-nowrap text-muted-foreground">
        {pending ? `Matching since ${formatTime(since)}` : held > 86400 ? `For ${formatDuration(held)}` : `Since ${formatTime(since)}`}
      </span>
      {canAnswer && !pending ? (
        <div className="flex gap-2">
          {!silenced ? (
            <Button size="sm" variant="ghost" disabled={act.isPending} onClick={() => act.mutate({ id: alert.id, action: 'silence', minutes: 60, project })}>
              Silence 1 h
            </Button>
          ) : null}
          {!alert.acknowledged_by ? (
            <Button size="sm" variant="secondary" disabled={act.isPending} onClick={() => act.mutate({ id: alert.id, action: 'acknowledge', project })}>
              Acknowledge
            </Button>
          ) : null}
        </div>
      ) : null}
    </li>
  )
}

const EMPTY_RULE = {
  name: '',
  description: '',
  expr: '',
  for_minutes: '0',
  severity: 'warning' as AlertSeverity,
  summary: '',
  notify_ops: true,
  notify_webhook: false,
  enabled: true,
}

function RuleDialog({
  rule,
  open,
  onOpenChange,
}: {
  rule: AlertRule | null
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const put = usePutAlertRule()
  const [f, setF] = useState(() =>
    rule
      ? {
          name: rule.name,
          description: rule.description,
          expr: rule.expr,
          for_minutes: String(rule.for_minutes),
          severity: rule.severity,
          summary: rule.summary,
          notify_ops: rule.notify_ops,
          notify_webhook: rule.notify_webhook,
          enabled: rule.enabled,
        }
      : EMPTY_RULE,
  )
  const set = <K extends keyof typeof f>(k: K, v: (typeof f)[K]) => setF({ ...f, [k]: v })
  const forN = Number.parseInt(f.for_minutes, 10)
  const valid = f.name.trim() && f.expr.trim() && Number.isFinite(forN) && forN >= 0 && forN <= 1440

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await put.mutateAsync({
        name: f.name.trim(),
        body: {
          description: f.description,
          expr: f.expr,
          for_minutes: forN,
          severity: f.severity,
          summary: f.summary,
          notify_ops: f.notify_ops,
          notify_webhook: f.notify_webhook,
          enabled: f.enabled,
        },
      })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{rule ? `Edit ${rule.name}` : 'New alert rule'}</DialogTitle>
          <DialogDescription>
            A PromQL query over Floor's metrics. Every series it returns is an alert; it resolves when the series stops
            matching.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={save} className="flex flex-col gap-4">
          {!rule ? (
            <Field label="Name" htmlFor="ar-name">
              <Input id="ar-name" value={f.name} onChange={(e) => set('name', e.target.value)} placeholder="Queue backing up" />
            </Field>
          ) : null}
          <Field label="Query (PromQL)" htmlFor="ar-expr" hint="e.g. floor_devices{state=&quot;offline&quot;} > 10">
            <Textarea
              id="ar-expr"
              value={f.expr}
              onChange={(e) => set('expr', e.target.value)}
              rows={3}
              className="font-mono text-[13px]"
            />
          </Field>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-3">
            <Field label="Matching for (min)" htmlFor="ar-for" hint="Before it fires">
              <Input id="ar-for" inputMode="numeric" value={f.for_minutes} onChange={(e) => set('for_minutes', e.target.value)} />
            </Field>
            <Field label="Severity" htmlFor="ar-sev">
              <Select
                id="ar-sev"
                value={f.severity}
                onValueChange={(v) => set('severity', v as AlertSeverity)}
                options={[
                  { value: 'critical', label: 'Critical' },
                  { value: 'warning', label: 'Warning' },
                ]}
              />
            </Field>
          </div>
          <Field label="Message" htmlFor="ar-sum" hint="{{label}} fills in a label of the series; {{value}} its value.">
            <Input id="ar-sum" value={f.summary} onChange={(e) => set('summary', e.target.value)} placeholder="{{device}} in {{project}} is offline" />
          </Field>
          <Field label="Description" htmlFor="ar-desc">
            <Input id="ar-desc" value={f.description} onChange={(e) => set('description', e.target.value)} />
          </Field>
          <div className="flex flex-col gap-3 text-[14px]">
            {(
              [
                ['notify_ops', 'Message ops', 'SMS and email to the recipients in floord’s [alerts] config.'],
                ['notify_webhook', 'Project webhook', 'alert.fired and alert.resolved to the project in the series’ project label.'],
                ['enabled', 'On', 'Off ends its alerts quietly.'],
              ] as const
            ).map(([k, label, hint]) => (
              <label key={k} className="flex items-center gap-3">
                <Switch checked={f[k]} onCheckedChange={(v) => set(k, v)} />
                <span>
                  <span className="font-medium text-heading">{label}</span>
                  <span className="block text-muted-foreground">{hint}</span>
                </span>
              </label>
            ))}
          </div>
          {put.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || put.isPending}>
              {put.isPending ? 'Checking the query…' : 'Save rule'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function notifyText(r: AlertRule) {
  const parts = [r.notify_ops ? 'Ops' : null, r.notify_webhook ? 'webhook' : null].filter(Boolean)
  return parts.length ? parts.join(', ').replace(/^webhook/, 'Webhook') : 'Console only'
}

function Panel({ id, title, sub, right, children }: { id: string; title: string; sub?: React.ReactNode; right?: React.ReactNode; children: React.ReactNode }) {
  return (
    <Card aria-labelledby={id} className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3.5">
        <div className="min-w-0">
          <h2 id={id} className="m-0 text-[15px] font-medium text-heading">
            {title}
          </h2>
          {sub ? <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">{sub}</p> : null}
        </div>
        {right}
      </div>
      {children}
    </Card>
  )
}

export function AlertsTab() {
  const slug = useProjectSlug()
  const alerts = useAlerts(true, slug)
  const del = useDeleteAlertRule()
  const put = usePutAlertRule()
  const [editing, setEditing] = useState<AlertRule | null>(null)
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<AlertRule | null>(null)
  const [showAll, setShowAll] = useState(false)
  const header = (
    <PageHeader
      title="Alerts"
      description={
        slug
          ? "What is firing now about this project, and the rules that watch Floor's numbers. Device rules live in Rules."
          : 'What is firing across Floor, and the rules that watch its numbers.'
      }
      actions={
        slug ? null : (
          <Button onClick={() => setCreating(true)}>
            <PlusIcon aria-hidden="true" />
            New alert rule
          </Button>
        )
      }
    />
  )

  if (alerts.error)
    return (
      <div className="flex flex-col gap-5">
        {header}
        <Banner tone="danger">{errorMessage(alerts.error)}</Banner>
      </div>
    )
  if (alerts.isPending)
    return (
      <div className="flex flex-col gap-5">
        {header}
        <div className="h-24 animate-pulse rounded-xl bg-muted" />
      </div>
    )
  // On a project's page: the alerts whose series carry this project. Rules are Floor's, shared by
  // every project, so they show here without the controls to change them.
  const mine = (a: Alert) => !slug || a.labels.project === slug
  const active = alerts.data.active.filter(mine)
  const recent = alerts.data.recent.filter(mine)
  const today = recent.filter((a) => a.resolved_at && new Date(a.resolved_at).toDateString() === new Date().toDateString())
  const o = alerts.data
  const firing = active.filter((a) => a.state === 'firing')
  const pendingN = active.length - firing.length
  const crit = firing.filter((a) => a.severity === 'critical').length
  const silencedN = active.filter((a) => a.silenced_until !== null && secondsSince(a.silenced_until) === 0).length
  const longest = Math.max(0, ...today.map((a) => (new Date(a.resolved_at!).getTime() - new Date(a.fired_at ?? a.started_at).getTime()) / 1000))
  const toggle = (r: AlertRule) =>
    put.mutate({
      name: r.name,
      body: {
        description: r.description,
        expr: r.expr,
        for_minutes: r.for_minutes,
        severity: r.severity,
        summary: r.summary,
        notify_ops: r.notify_ops,
        notify_webhook: r.notify_webhook,
        enabled: !r.enabled,
      },
    })
  const tiles = [
    {
      label: 'Firing now',
      value: firing.length,
      note: firing.length ? (
        <span className={crit ? 'text-destructive' : 'text-warning'}>
          {[crit ? `${crit} critical` : null, firing.length - crit ? `${firing.length - crit} warning` : null].filter(Boolean).join(' · ')}
        </span>
      ) : (
        'All quiet'
      ),
    },
    { label: 'Pending', value: pendingN, note: pendingN ? 'Fires if it keeps matching' : 'Nothing close to firing' },
    { label: 'Resolved today', value: today.length, note: today.length ? `Longest ${formatDuration(Math.round(longest))}` : 'None today' },
    { label: 'Silenced', value: silencedN, note: silencedN ? 'Muted for now' : 'Nothing muted' },
  ]

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        {header}
        {!o.metrics_ok ? (
          <Banner tone="warning">floord couldn't read its metrics at the last check, so alerts aren't changing until it can.</Banner>
        ) : null}

        <section aria-label="Alert numbers" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
          {tiles.map((t) => (
            <div key={t.label} className="flex flex-col gap-1.5 border-divider px-5 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
              <div className="text-[12.5px] text-muted-foreground">{t.label}</div>
              <div className="text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">{t.value}</div>
              <div className="text-[12.5px] text-faint">{t.note}</div>
            </div>
          ))}
        </section>

        <Panel id="oa-firing" title="Firing now">
          {active.length === 0 ? (
            <p className="m-0 px-5 py-4 text-[14px] text-subtle">Nothing is firing.</p>
          ) : (
            <ul className="m-0 list-none p-0">
              {(showAll ? active : active.slice(0, 6)).map((a) => (
                <ActiveAlert key={a.id} alert={a} project={slug || undefined} />
              ))}
            </ul>
          )}
          {active.length > 6 ? (
            <div className="border-t border-divider px-5 py-2.5">
              <Button size="sm" variant="ghost" onClick={() => setShowAll(!showAll)}>
                {showAll ? 'Show fewer' : `Show all ${active.length}`}
              </Button>
            </div>
          ) : null}
        </Panel>

        <Panel
          id="oa-rules"
          title="Alert rules"
          sub={
            slug ? (
              <>
                PromQL over Floor's metrics, shared by every project. Change them in{' '}
                <Link to={paths.watchAlerts} className="text-foreground underline-offset-2 hover:underline">
                  Floor's alerts
                </Link>
                .
              </>
            ) : (
              "PromQL over Floor's metrics. Each rule watches every project."
            )
          }
          right={<span className="text-[13.5px] text-muted-foreground">{o.rules.length} rule{o.rules.length === 1 ? '' : 's'}</span>}
        >
          {put.error ? <p className="m-0 px-5 pt-3 text-[14px] text-destructive">{errorMessage(put.error)}</p> : null}
          <Table stackBelow={760} className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead className="pl-5">Rule</TableHead>
                <TableHead>Condition</TableHead>
                <TableHead>Severity</TableHead>
                <TableHead>Notify</TableHead>
                <TableHead className={slug ? 'pr-5 text-right' : 'text-right'}>On</TableHead>
                {!slug ? (
                  <TableHead className="pr-5">
                    <span className="sr-only">Actions</span>
                  </TableHead>
                ) : null}
              </tr>
            </TableHeader>
            <TableBody>
              {o.rules.map((r) => (
                <TableRow key={r.id}>
                  <TableCell className="pl-5">
                    <div className="font-medium text-heading">{r.name}</div>
                    <div className="text-[13px] text-muted-foreground">{r.for_minutes ? `for ${r.for_minutes} min` : 'at once'}</div>
                    {r.problem ? <div className="text-[13px] text-destructive">{r.problem}</div> : null}
                  </TableCell>
                  <TableCell className="max-w-[320px]">
                    <div className="truncate font-mono text-[13px]" title={r.expr}>
                      {r.expr}
                    </div>
                  </TableCell>
                  <TableCell>
                    <Badge tone={r.severity === 'critical' ? 'danger' : 'warning'}>{r.severity === 'critical' ? 'Critical' : 'Warning'}</Badge>
                  </TableCell>
                  <TableCell className="whitespace-nowrap">{notifyText(r)}</TableCell>
                  <TableCell className={slug ? 'pr-5 text-right' : 'text-right'}>
                    {slug ? (
                      r.enabled ? (
                        'On'
                      ) : (
                        <span className="text-muted-foreground">Off</span>
                      )
                    ) : (
                      <Switch checked={r.enabled} disabled={put.isPending} onCheckedChange={() => toggle(r)} aria-label={`${r.name} on`} />
                    )}
                  </TableCell>
                  {!slug ? (
                    <TableCell data-actions className="w-12 py-1.5 pr-4 text-right">
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button variant="ghost" size="icon" aria-label={`Actions for ${r.name}`}>
                            <EllipsisIcon className="size-[18px]" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          <DropdownMenuItem onSelect={() => setEditing(r)}>Edit rule…</DropdownMenuItem>
                          {!r.builtin ? (
                            <>
                              <DropdownMenuSeparator />
                              <DropdownMenuItem tone="danger" onSelect={() => setDeleting(r)}>
                                Delete rule…
                              </DropdownMenuItem>
                            </>
                          ) : null}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </TableCell>
                  ) : null}
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Panel>
      </div>

      <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        {/* Floor's on-call contacts are Floor's: a project's page leaves them out. */}
        {slug ? null : (
          <section className="flex flex-col gap-3">
            <h2 className="m-0 text-[12px] font-medium text-faint">Who gets alerts</h2>
            {o.recipients.length && o.notify_project ? (
              <ul className="m-0 flex list-none flex-col gap-3 p-0">
                {o.recipients.map((r) => (
                  <li key={r} className="flex items-start gap-3">
                    <span className="grid size-7 shrink-0 place-items-center rounded-full border border-border bg-inner text-[11px] font-medium text-muted-foreground">
                      {r.includes('@') ? '@' : '#'}
                    </span>
                    <div className="min-w-0">
                      <div className="truncate text-heading">{r}</div>
                      <div className="text-[13px] text-muted-foreground">
                        {r.includes('@') ? 'Email' : 'SMS'} through {o.notify_project}&apos;s providers
                      </div>
                    </div>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="m-0 text-muted-foreground">
                No one yet. Set <span className="font-mono text-[13px]">[alerts]</span> project, sms_to and email_to in floord&apos;s config.
              </p>
            )}
          </section>
        )}
        <section className="flex flex-col gap-1">
          <h2 className="m-0 mb-1 text-[12px] font-medium text-faint">Project webhooks</h2>
          <dl className="m-0">
            <RailRow label="Endpoints">
              {slug ? (
                <Link to={paths.webhooks(slug)} className="text-foreground no-underline hover:text-ink hover:underline">
                  This project&apos;s webhooks
                </Link>
              ) : (
                "Each project's own"
              )}
            </RailRow>
            <RailRow label="When it fires">
              <span className="font-mono text-[13px]">alert.fired</span>
            </RailRow>
            <RailRow label="When it ends">
              <span className="font-mono text-[13px]">alert.resolved</span>
            </RailRow>
          </dl>
        </section>
        <section className="flex flex-col gap-3">
          <h2 className="m-0 text-[12px] font-medium text-faint">Resolved lately</h2>
          {recent.length ? (
            <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
              {recent.slice(0, 6).map((a) => (
                <li key={a.id} className="flex gap-3">
                  <span aria-hidden="true" className="mt-[7px] size-2 shrink-0 rounded-full bg-success" />
                  <div className="min-w-0">
                    <div className="text-heading">{a.summary}</div>
                    <div className="text-[13px] text-muted-foreground">
                      {formatTime(a.fired_at ?? a.started_at)} to {formatWhen(a.resolved_at!)}
                    </div>
                  </div>
                </li>
              ))}
            </ol>
          ) : (
            <p className="m-0 text-muted-foreground">Nothing resolved lately.</p>
          )}
        </section>
      </aside>

      {creating ? <RuleDialog rule={null} open onOpenChange={setCreating} /> : null}
      {editing ? <RuleDialog key={editing.id} rule={editing} open onOpenChange={(o) => !o && setEditing(null)} /> : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting?.name ?? ''}?`}
        description="Its open alerts end without a resolved message."
        confirmLabel="Delete rule"
        destructive
        onConfirm={() => (deleting ? del.mutateAsync(deleting.name) : Promise.resolve())}
      />
    </div>
  )
}

function RailRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[112px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className="m-0 min-w-0 text-foreground">{children}</dd>
    </div>
  )
}
