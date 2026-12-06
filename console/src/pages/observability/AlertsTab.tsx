import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Alert as Banner } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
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

function labelLine(a: Alert) {
  return Object.entries(a.labels)
    .filter(([k]) => !['job', 'instance'].includes(k))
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
  const silenced = alert.silenced_until !== null && secondsSince(alert.silenced_until) === 0
  const since = alert.fired_at ?? alert.started_at
  const border =
    alert.state === 'pending' ? 'border-border' : critical ? 'border-destructive-border' : 'border-warning-border'
  return (
    <div className={`flex flex-wrap items-center gap-3 rounded-xl border bg-white px-4 py-3.5 ${border}`}>
      {alert.state === 'pending' ? (
        <Badge tone="neutral">Pending</Badge>
      ) : (
        <Badge tone={critical ? 'danger' : 'warning'}>{critical ? 'Critical' : 'Warning'}</Badge>
      )}
      <div className="min-w-0 flex-[1_1_360px]">
        <div className="font-medium text-heading">{alert.summary}</div>
        <div className="text-[14px] text-muted-foreground">
          {[
            alert.rule,
            labelLine(alert),
            `${alert.state === 'pending' ? 'matching' : 'since'} ${formatTime(since)} (${formatDuration(secondsSince(since))})`,
            alert.acknowledged_by ? `acknowledged by ${alert.acknowledged_by}` : null,
            silenced ? `silenced until ${formatTime(alert.silenced_until!)}` : null,
          ]
            .filter(Boolean)
            .join(' · ')}
        </div>
        {act.error ? <div className="text-[14px] text-destructive">{errorMessage(act.error)}</div> : null}
      </div>
      <div className={canAnswer ? 'flex gap-2' : 'hidden'}>
        {!silenced ? (
          <Button
            size="sm"
            variant="secondary"
            disabled={act.isPending}
            onClick={() => act.mutate({ id: alert.id, action: 'silence', minutes: 60, project })}
          >
            Silence 1 h
          </Button>
        ) : null}
        {!alert.acknowledged_by ? (
          <Button size="sm" disabled={act.isPending} onClick={() => act.mutate({ id: alert.id, action: 'acknowledge', project })}>
            Acknowledge
          </Button>
        ) : null}
      </div>
    </div>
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
                ['notify_ops', 'Message ops', 'WhatsApp and email to the recipients in floord’s [alerts] config.'],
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
  const parts = [r.notify_ops ? 'Ops' : null, r.notify_webhook ? 'Project webhook' : null].filter(Boolean)
  return parts.length ? parts.join(' · ') : 'Console only'
}

export function AlertsTab() {
  const slug = useProjectSlug()
  const alerts = useAlerts(true, slug)
  const del = useDeleteAlertRule()
  const put = usePutAlertRule()
  const [editing, setEditing] = useState<AlertRule | null>(null)
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<AlertRule | null>(null)

  if (alerts.error) return <p className="m-0 text-destructive">{errorMessage(alerts.error)}</p>
  if (alerts.isPending) return <p className="m-0 text-muted-foreground">Loading alerts…</p>
  // On a project's page: the alerts whose series carry this project. Rules are Floor's, shared by
  // every project, so they show here without the controls to change them.
  const mine = (a: Alert) => !slug || a.labels.project === slug
  const active = alerts.data.active.filter(mine)
  const recent = alerts.data.recent.filter(mine)
  const o = alerts.data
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

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        {slug ? (
          <p className="m-0 max-w-[640px] text-[14px] text-subtle">
            Alerts about {slug}: the ones whose series have project {slug}. They go to the ops recipients and to this
            project's webhooks.
          </p>
        ) : (
          <>
            <p className="m-0 max-w-[640px] text-[14px] text-subtle">
              Alerts go to the ops recipients through Floor's own messaging, and to each product's webhooks.
            </p>
            <Button onClick={() => setCreating(true)}>New alert rule</Button>
          </>
        )}
      </div>

      {!o.metrics_ok ? (
        <Banner tone="warning">floord couldn't read its metrics at the last check, so alerts aren't changing until it can.</Banner>
      ) : null}

      <section aria-labelledby="oa-firing" className="flex flex-col gap-2.5">
        <h2 id="oa-firing" className="m-0 text-base font-medium text-heading">
          Firing now
        </h2>
        {active.length === 0 ? (
          <Card className="px-4 py-3.5 text-[14px] text-subtle">Nothing is firing.</Card>
        ) : (
          active.map((a) => <ActiveAlert key={a.id} alert={a} project={slug || undefined} />)
        )}
      </section>

      <div className="flex flex-wrap items-start gap-4">
        <Card aria-labelledby="oa-rules" className="min-w-0 flex-[999_1_600px] overflow-hidden">
          <CardHeader className="flex-wrap">
            <div>
              <CardTitle id="oa-rules">Rules</CardTitle>
              {slug ? (
                <p className="m-0 mt-0.5 text-[14px] text-muted-foreground">
                  Shared across Floor: each rule watches every project. Change them in{' '}
                  <Link to={paths.watchAlerts} className="font-medium text-primary">
                    Floor's alerts
                  </Link>
                  .
                </p>
              ) : null}
            </div>
          </CardHeader>
          {put.error ? <p className="m-0 px-5 text-[14px] text-destructive">{errorMessage(put.error)}</p> : null}
          <Table stackBelow={760} className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Rule</TableHead>
                <TableHead>Condition</TableHead>
                <TableHead>Severity</TableHead>
                <TableHead>Notify</TableHead>
                <TableHead>On</TableHead>
                {!slug ? (
                  <TableHead>
                    <span className="sr-only">Actions</span>
                  </TableHead>
                ) : null}
              </tr>
            </TableHeader>
            <TableBody>
              {o.rules.map((r) => (
                <TableRow key={r.id}>
                  <TableCell>
                    <div className="font-medium text-heading">{r.name}</div>
                    {r.problem ? <div className="text-destructive">{r.problem}</div> : null}
                  </TableCell>
                  <TableCell className="font-mono break-all">
                    {r.expr}
                    {r.for_minutes ? <span className="font-sans text-muted-foreground"> for {r.for_minutes}m</span> : null}
                  </TableCell>
                  <TableCell>{r.severity === 'critical' ? 'Critical' : 'Warning'}</TableCell>
                  <TableCell>{notifyText(r)}</TableCell>
                  <TableCell>
                    {slug ? (
                      r.enabled ? (
                        'On'
                      ) : (
                        <span className="text-muted-foreground">Off</span>
                      )
                    ) : (
                      <Switch
                        checked={r.enabled}
                        disabled={put.isPending}
                        onCheckedChange={() => toggle(r)}
                        aria-label={`${r.name} on`}
                      />
                    )}
                  </TableCell>
                  {!slug ? (
                    <TableCell>
                      <div className="flex justify-end gap-2">
                        <Button size="sm" variant="secondary" onClick={() => setEditing(r)}>
                          Edit
                        </Button>
                        {!r.builtin ? (
                          <Button size="sm" variant="danger-outline" onClick={() => setDeleting(r)}>
                            Delete
                          </Button>
                        ) : null}
                      </div>
                    </TableCell>
                  ) : null}
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Card>

        <Card aria-labelledby="oa-channels" className="flex flex-[1_1_300px] flex-col gap-2.5 px-5 py-4">
          <h2 id="oa-channels" className="m-0 text-base font-medium text-heading">
            Where alerts go
          </h2>
          {/* Floor's on-call contacts are Floor's: a project's page leaves them out. */}
          {slug ? null : o.recipients.length && o.notify_project ? (
            o.recipients.map((r) => (
              <div key={r} className="rounded-[10px] border border-divider px-3 py-2.5 text-[14px]">
                <div className="font-medium text-heading">{r}</div>
                <div className="text-muted-foreground">sent by the {o.notify_project} project's senders</div>
              </div>
            ))
          ) : (
            <div className="rounded-[10px] border border-warning-border bg-warning-bg px-3 py-2.5 text-[14px] text-warning-ink">
              No ops recipients yet: set <span className="font-mono">[alerts]</span> project, whatsapp_to and email_to in
              floord's config.
            </div>
          )}
          <div className="rounded-[10px] border border-divider px-3 py-2.5 text-[14px]">
            {slug ? (
              <Link to={paths.webhooks(slug)} className="font-medium text-heading no-underline hover:text-primary">
                This project's webhooks
              </Link>
            ) : (
              <div className="font-medium text-heading">Project webhooks</div>
            )}
            <div className="text-muted-foreground">
              alert.fired / alert.resolved {slug ? 'for rules that notify the project webhook' : 'to each product'}
            </div>
          </div>
          {recent.length ? (
            <div className="flex flex-col gap-1 border-t border-divider pt-2.5 text-[14px]">
              <div className="font-medium text-heading">Resolved today</div>
              {recent.slice(0, 6).map((a) => (
                <div key={a.id} className="text-subtle">
                  {a.summary} <span className="text-muted-foreground">· {formatWhen(a.resolved_at!)}</span>
                </div>
              ))}
            </div>
          ) : null}
        </Card>
      </div>

      {creating ? <RuleDialog rule={null} open onOpenChange={setCreating} /> : null}
      {editing ? <RuleDialog key={editing.id} rule={editing} open onOpenChange={(o) => !o && setEditing(null)} /> : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting?.name ?? ''}?`}
        description="Its open alerts end without a resolved message."
        confirmLabel="Delete rule"
        onConfirm={() => (deleting ? del.mutateAsync(deleting.name) : Promise.resolve())}
      />
    </>
  )
}
