import { EllipsisIcon, PlusIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { projectColor } from '@/components/ProjectAvatar'
import { LoadError } from '@/components/layout/LoadError'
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type IngestRule } from '@/lib/api'
import { useDatabaseServer, useDeleteIngestRule, useIngestRules, usePutIngestRule } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

const TYPES = ['double', 'bigint', 'integer', 'boolean', 'text', 'jsonb', 'timestamptz'].map((t) => ({
  value: t,
  label: t,
}))
const NAME = /^[a-z0-9][a-z0-9._-]{0,63}$/
const IDENT = /^[a-z_][a-z0-9_]{0,62}$/

type Col = { name: string; type: string; field: string }

function RuleDialog({
  rule,
  open,
  onOpenChange,
}: {
  /** Edit this rule, or create one when null. */
  rule: IngestRule | null
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const dbs = useDatabaseServer()
  const put = usePutIngestRule()
  // On a project's page the rule is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState(rule?.project ?? '')
  const project = scoped ?? chosen
  const [name, setName] = useState(rule?.name ?? '')
  const [topic, setTopic] = useState(rule?.topic ?? (scoped ? `${scoped}/+/telemetry` : ''))
  const [table, setTable] = useState(rule?.table ?? '')
  const [cols, setCols] = useState<Col[]>(
    rule?.columns.map((c) => ({ name: c.name, type: c.type, field: c.field ?? '' })) ?? [
      { name: '', type: 'double', field: '' },
    ],
  )
  const [timeField, setTimeField] = useState(rule?.time_field ?? '')
  const [retention, setRetention] = useState(rule?.retention_days ? String(rule.retention_days) : '')
  const withDb = (dbs.data?.databases ?? []).map((d) => d.project)

  const problems = {
    name: name && !NAME.test(name) ? 'Lowercase letters, digits, . _ -' : null,
    topic: topic && project && !topic.startsWith(`${project}/`) ? `Starts with ${project}/` : null,
    table: table && !IDENT.test(table) ? 'Lowercase letters, digits and _' : null,
    retention:
      retention && !(Number.isInteger(Number(retention)) && Number(retention) >= 1) ? 'Whole days, 1 or more.' : null,
  }
  const colsOk = cols.length > 0 && cols.every((c) => IDENT.test(c.name) && c.name !== 'time' && c.name !== 'device')
  const ready =
    project && NAME.test(name) && topic && table && colsOk && !Object.values(problems).some(Boolean)

  function update(i: number, patch: Partial<Col>) {
    setCols(cols.map((c, j) => (j === i ? { ...c, ...patch } : c)))
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!ready) return
    const ok = await put
      .mutateAsync({
        slug: project,
        name,
        body: {
          topic,
          table,
          columns: cols.map((c) => ({ name: c.name, type: c.type, field: c.field || undefined })),
          time_field: timeField || undefined,
          retention_days: retention ? Number(retention) : undefined,
          enabled: rule?.enabled ?? true,
        },
      })
      .catch(() => null)
    if (ok) onOpenChange(false)
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[680px]">
        <DialogHeader>
          <DialogTitle>{rule ? `Edit ${scoped ? rule.name : `${rule.project}/${rule.name}`}` : 'New ingest rule'}</DialogTitle>
          <DialogDescription>
            Matching device messages become rows in a table of the project&apos;s database, with{' '}
            <span className="font-mono">time</span> and <span className="font-mono">device</span> added.
            Floor creates the table (a TimescaleDB hypertable when the database has it) or adds
            missing columns.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            {scoped ? null : (
              <Field label="Project" htmlFor="ing-project">
                <Select
                  id="ing-project"
                  value={project}
                  onValueChange={(p) => {
                    setProject(p)
                    if (!topic) setTopic(`${p}/+/telemetry`)
                  }}
                  disabled={!!rule}
                  placeholder={withDb.length ? 'Choose…' : 'No project has a database yet'}
                  options={withDb.map((p) => ({ value: p, label: p }))}
                />
              </Field>
            )}
            <Field label="Rule name" htmlFor="ing-name" error={problems.name}>
              <Input
                id="ing-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                disabled={!!rule}
                placeholder="telemetry"
                className="font-mono"
              />
            </Field>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="Topic filter" htmlFor="ing-topic" error={problems.topic}>
              <Input
                id="ing-topic"
                value={topic}
                onChange={(e) => setTopic(e.target.value)}
                placeholder="sl/+/telemetry"
                className="font-mono"
              />
            </Field>
            <Field label="Table" htmlFor="ing-table" error={problems.table}>
              <Input
                id="ing-table"
                value={table}
                onChange={(e) => setTable(e.target.value)}
                placeholder="readings"
                className="font-mono"
              />
            </Field>
          </div>
          <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
            <legend className="mb-1 text-[14px] font-medium text-heading">Columns</legend>
            {cols.map((c, i) => (
              <div key={i} className="flex items-center gap-2">
                <Input
                  aria-label="Column name"
                  value={c.name}
                  onChange={(e) => update(i, { name: e.target.value })}
                  placeholder="lux"
                  className="min-w-0 flex-1 font-mono"
                />
                <Select
                  aria-label="Column type"
                  value={c.type}
                  onValueChange={(t) => update(i, { type: t })}
                  className="w-36"
                  options={TYPES}
                />
                <Input
                  aria-label="Payload field"
                  value={c.field}
                  onChange={(e) => update(i, { field: e.target.value })}
                  placeholder="field (default: name)"
                  className="min-w-0 flex-1 font-mono"
                />
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label="Remove column"
                  disabled={cols.length === 1}
                  onClick={() => setCols(cols.filter((_, j) => j !== i))}
                >
                  <XIcon className="size-4" />
                </Button>
              </div>
            ))}
            <div>
              <Button size="sm" variant="secondary" onClick={() => setCols([...cols, { name: '', type: 'double', field: '' }])}>
                <PlusIcon className="size-4" aria-hidden="true" />
                Add column
              </Button>
            </div>
            {!colsOk && cols.some((c) => c.name) ? (
              <p className="m-0 text-[13px] text-destructive">
                Column names are lowercase letters, digits and _ (time and device are added for you).
              </p>
            ) : null}
          </fieldset>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="Time field (optional)" htmlFor="ing-time" hint="Epoch seconds/ms or RFC 3339; default: when Floor got it.">
              <Input id="ing-time" value={timeField} onChange={(e) => setTimeField(e.target.value)} placeholder="ts" className="font-mono" />
            </Field>
            <Field label="Keep (days, optional)" htmlFor="ing-retention" error={problems.retention} hint="Needs TimescaleDB.">
              <Input
                id="ing-retention"
                inputMode="numeric"
                value={retention}
                onChange={(e) => setRetention(e.target.value.replace(/\D/g, ''))}
                placeholder="400"
              />
            </Field>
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
            <Button type="submit" disabled={!ready || put.isPending}>
              {put.isPending ? 'Saving…' : rule ? 'Save rule' : 'Create rule'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function IngestCard() {
  const rules = useIngestRules()
  const dbs = useDatabaseServer()
  const remove = useDeleteIngestRule()
  const scoped = useProjectSlug()
  const [editing, setEditing] = useState<IngestRule | null>(null)
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<IngestRule | null>(null)
  // On a project's page, only its own rules; they need its database.
  const list = (rules.data ?? []).filter((r) => !scoped || r.project === scoped)
  const noDatabase = !!scoped && !!dbs.data && !dbs.data.databases.some((d) => d.project === scoped)
  const label = (r: IngestRule) => (scoped ? r.name : `${r.project}/${r.name}`)

  return (
    <Card aria-labelledby="db-ingest" className="overflow-hidden">
      <CardHeader className="flex-wrap pb-1.5">
        <div>
          <CardTitle id="db-ingest">Telemetry ingest</CardTitle>
          <p className="m-0 text-[14px] text-muted-foreground">
            {scoped
              ? "Device messages written into this project's database, in batches every second."
              : 'Device messages written into project databases, in batches every second.'}
          </p>
        </div>
        <Button size="sm" variant="secondary" onClick={() => setCreating(true)} disabled={noDatabase}>
          <PlusIcon className="size-4" aria-hidden="true" />
          New rule
        </Button>
      </CardHeader>
      {rules.isLoadingError ? (
        <LoadError error={rules.error} what="the ingest rules" />
      ) : rules.isPending ? (
        <p className="m-0 px-4 pb-5 text-muted-foreground">Loading rules…</p>
      ) : list.length === 0 && noDatabase ? (
        <p className="m-0 px-4 pb-5 text-[14px] text-subtle">
          Rules write into this project&apos;s database: create it first.
        </p>
      ) : list.length === 0 ? (
        <p className="m-0 px-4 pb-5 text-[14px] text-subtle">
          No rules yet. A rule like <span className="font-mono">sl/+/telemetry → readings</span> replaces a
          product&apos;s own MQTT-to-database worker.
        </p>
      ) : (
        <Table stackBelow={760} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Rule</TableHead>
              <TableHead>From → table</TableHead>
              <TableHead>Rows</TableHead>
              <TableHead>Status</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {list.map((r) => (
              <TableRow key={`${r.project}/${r.name}`} className={r.enabled ? '' : 'opacity-60'}>
                <TableCell>
                  {scoped ? null : (
                    <span className="font-mono font-medium" style={{ color: projectColor(r.project) }}>
                      {r.project}/
                    </span>
                  )}
                  <span className="font-mono text-heading">{r.name}</span>
                  <div className="text-muted-foreground">
                    {r.columns.map((c) => c.name).join(', ')}
                    {r.retention_days ? ` · keep ${r.retention_days} days` : ''}
                  </div>
                </TableCell>
                <TableCell className="font-mono">
                  {r.topic} → {r.table}
                </TableCell>
                <TableCell>
                  {r.rows.toLocaleString()}
                  {r.last_row_at ? <div className="text-muted-foreground">last {formatWhen(r.last_row_at)}</div> : null}
                </TableCell>
                <TableCell>
                  {!r.enabled ? (
                    <Badge tone="neutral">Off</Badge>
                  ) : r.rejected > 0 && r.last_error ? (
                    <>
                      <Badge tone="warning">{r.rejected.toLocaleString()} rejected</Badge>
                      <div className="mt-0.5 max-w-64 truncate text-[13px] text-subtle" title={r.last_error}>
                        {r.last_error}
                      </div>
                    </>
                  ) : (
                    <Badge tone="success">Writing</Badge>
                  )}
                </TableCell>
                <TableCell data-actions className="w-12 py-1.5 text-right">
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button variant="ghost" size="icon" aria-label={`Actions for ${label(r)}`}>
                        <EllipsisIcon className="size-[18px]" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent>
                      <DropdownMenuItem onSelect={() => setEditing(r)}>Edit…</DropdownMenuItem>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem tone="danger" onSelect={() => setDeleting(r)}>
                        Delete rule…
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      {creating ? <RuleDialog rule={null} open onOpenChange={setCreating} /> : null}
      {editing ? <RuleDialog key={editing.name} rule={editing} open onOpenChange={(o) => !o && setEditing(null)} /> : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting ? label(deleting) : ''}?`}
        description={
          <p className="m-0">
            Floor stops writing these messages. The <span className="font-mono">{deleting?.table}</span> table
            and its rows stay in the project&apos;s database.
          </p>
        }
        confirmLabel="Delete rule"
        onConfirm={async () => {
          if (deleting) await remove.mutateAsync({ slug: deleting.project, name: deleting.name })
        }}
      />
    </Card>
  )
}
