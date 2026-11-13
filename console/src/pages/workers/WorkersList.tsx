import { useState } from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { projectColor } from '@/components/ProjectAvatar'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  errorRate,
  TriggerChip,
  WorkerStatusBadge,
  workerTriggers,
} from '@/components/workers/shared'
import { errorMessage } from '@/lib/api'
import { useCronEntries, useGatewayRoutes, useProjects, useWorkers } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

function Stat({ label, value, hint }: { label: string; value: React.ReactNode; hint: string }) {
  return (
    <div className="rounded-xl border border-border bg-white px-4 py-3.5">
      <div className="text-[13px] text-subtle">{label}</div>
      <div className="font-bold text-heading">{value}</div>
      <div className="text-xs text-muted-foreground">{hint}</div>
    </div>
  )
}

export function WorkersList() {
  const workers = useWorkers()
  const routes = useGatewayRoutes()
  const cron = useCronEntries()
  const projects = useProjects()
  const [project, setProject] = useState('')

  const all = workers.data ?? []
  const rows = all.filter((w) => !project || w.project === project)
  const runs = all.reduce((n, w) => n + w.invocations_24h, 0)
  const errors = all.reduce((n, w) => n + w.errors_24h, 0)

  return (
    <>
      <PageHeader
        title="Workers"
        description="Small Rust functions compiled to WebAssembly. They answer HTTP routes and take queue jobs (cron puts jobs on a queue), with Floor's KV, SQL, messaging and secrets built in."
        actions={
          <code className="rounded-lg bg-navy px-3.5 py-2.5 font-mono text-[13px] text-[#E5EAEE]">
            floor workers deploy &lt;project&gt; &lt;name&gt; app.wasm
          </code>
        }
      />

      <div className="flex flex-wrap gap-2.5">
        <Select
          aria-label="Project"
          value={project}
          onValueChange={setProject}
          className="min-w-40"
          options={[
            { value: '', label: 'All projects' },
            ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
          ]}
        />
      </div>

      <Card aria-label="Workers" className="overflow-hidden">
        {workers.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(workers.error)}</p>
        ) : workers.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading workers…</p>
        ) : all.length === 0 ? (
          <p className="m-0 p-5 text-subtle">
            No workers yet. Build one with <span className="font-mono">cargo build --target wasm32-wasip2</span>{' '}
            and deploy it with <span className="font-mono">floor workers deploy</span>; see docs/workers.md.
          </p>
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-subtle">No workers in this project.</p>
        ) : (
          <Table stackBelow={900} className="text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>Worker</TableHead>
                <TableHead>Triggers</TableHead>
                <TableHead>Runs, 24 h</TableHead>
                <TableHead>Errors</TableHead>
                <TableHead>Last run</TableHead>
                <TableHead>Status</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {rows.map((w) => {
                const triggers = workerTriggers(w, routes.data ?? [], cron.data?.entries ?? [])
                const rate = w.invocations_24h ? w.errors_24h / w.invocations_24h : 0
                return (
                  <TableRow key={w.id} className="hover:bg-[#FBFCFC]">
                    <TableCell className="py-3">
                      <Link
                        to={`/workers/${w.project}/${w.name}`}
                        className="font-mono font-medium no-underline"
                      >
                        {w.name}
                      </Link>
                      <div className="text-muted-foreground">
                        <span className="font-mono" style={{ color: projectColor(w.project) }}>
                          {w.project}
                        </span>
                        {w.active_version !== null ? ` · v${w.active_version}` : ''}
                      </div>
                    </TableCell>
                    <TableCell>
                      {triggers.length ? (
                        triggers.map((t) => <TriggerChip key={`${t.kind}${t.label}`} trigger={t} />)
                      ) : (
                        <span className="text-muted-foreground">None yet</span>
                      )}
                    </TableCell>
                    <TableCell>{w.invocations_24h.toLocaleString('en-US')}</TableCell>
                    <TableCell className={rate >= 0.01 ? 'font-semibold text-warning' : ''}>
                      {errorRate(w.errors_24h, w.invocations_24h)}
                    </TableCell>
                    <TableCell className="text-subtle">
                      {w.last_invocation_at ? formatWhen(w.last_invocation_at) : 'Never'}
                    </TableCell>
                    <TableCell>
                      <WorkerStatusBadge worker={w} />
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Card>

      <section aria-label="Runtime" className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3">
        <Stat label="Runtime" value="Wasmtime · WASI 0.2" hint="one process for all workers" />
        <Stat label="Default limits" value="30 s · 128 MB · 16 at once" hint="per run, set per worker" />
        <Stat label="Runs, 24 h" value={runs.toLocaleString('en-US')} hint={`${all.length} worker${all.length === 1 ? '' : 's'}`} />
        <Stat label="Errors, 24 h" value={errors.toLocaleString('en-US')} hint={`${errorRate(errors, runs)} of runs`} />
      </section>
    </>
  )
}
