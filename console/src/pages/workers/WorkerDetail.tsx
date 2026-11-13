import { useState } from 'react'
import { Link, useParams } from 'react-router'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  ActivateDialog,
  TestRequestDialog,
  WorkerSettingsDialog,
} from '@/components/workers/WorkerDialogs'
import {
  errorRate,
  formatMs,
  OutcomeBadge,
  p99,
  TriggerChip,
  WorkerStatusBadge,
  workerTriggers,
} from '@/components/workers/shared'
import { errorMessage, type WorkerLog, type WorkerVersion } from '@/lib/api'
import {
  useCronEntries,
  useGatewayRoutes,
  useProjects,
  useWorker,
  useWorkerInvocations,
  useWorkerLogs,
} from '@/lib/queries'
import { formatBytes, formatClock, formatWhen } from '@/lib/utils'

function Stat({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="rounded-xl border border-border bg-white px-4 py-3.5">
      <div className="text-[13px] text-subtle">{label}</div>
      <div className="text-[22px] font-extrabold text-heading">{children}</div>
    </div>
  )
}

function Small({ children }: { children: React.ReactNode }) {
  return <span className="text-[13px] font-semibold text-muted-foreground">{children}</span>
}

const levelColor: Record<WorkerLog['level'], string> = {
  debug: 'text-[#8FA0AC]',
  info: 'text-[#7DD3FC]',
  warn: 'text-[#FCD34D]',
  error: 'text-[#FCA5A5]',
}

export function WorkerDetail() {
  const { slug = '', name = '' } = useParams()
  const worker = useWorker(slug, name)
  const invocations = useWorkerInvocations(slug, name)
  const logs = useWorkerLogs(slug, name)
  const routes = useGatewayRoutes()
  const cron = useCronEntries()
  const projects = useProjects()
  const [testOpen, setTestOpen] = useState(false)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [activate, setActivate] = useState<WorkerVersion | null>(null)

  const crumb = (
    <div className="text-[13px] text-muted-foreground">
      <Link to="/workers" className="text-subtle no-underline">
        Workers
      </Link>{' '}
      / {name}
    </div>
  )

  if (worker.error || worker.isPending) {
    return (
      <>
        {crumb}
        <p className={worker.error ? 'm-0 text-destructive' : 'm-0 text-muted-foreground'}>
          {worker.error ? errorMessage(worker.error) : 'Loading worker…'}
        </p>
      </>
    )
  }

  const w = worker.data
  const runs = invocations.data ?? []
  const slowest = p99(runs)
  const triggers = workerTriggers(w, routes.data ?? [], cron.data?.entries ?? [])
  const previous = w.versions.find((v) => w.active_version !== null && v.number < w.active_version)
  const projectName = projects.data?.find((p) => p.slug === w.project)?.name ?? w.project

  return (
    <>
      {crumb}
      <div className="-mt-2 flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="m-0 font-mono text-[28px] font-extrabold text-heading">{w.name}</h1>
            <WorkerStatusBadge worker={w} />
          </div>
          <div className="mt-0.5 text-subtle">
            {projectName}
            {w.exports.length ? ` · exports ${w.exports.join(' and ')}` : ''}
          </div>
        </div>
        <div className="flex flex-wrap gap-2.5">
          <Button variant="secondary" onClick={() => setSettingsOpen(true)}>
            Settings
          </Button>
          {previous ? (
            <Button variant="secondary" onClick={() => setActivate(previous)}>
              Roll back to v{previous.number}
            </Button>
          ) : null}
          {w.exports.includes('http') && w.enabled && w.active_version !== null ? (
            <Button onClick={() => setTestOpen(true)}>Send a test request</Button>
          ) : null}
        </div>
      </div>

      {w.problem ? (
        <p role="status" className="m-0 rounded-lg border border-warning-border bg-warning-bg px-4 py-3 text-[13px] text-warning-ink">
          {w.problem}
        </p>
      ) : null}

      <section aria-label="Worker numbers" className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
        <Stat label="Runs, 24 h">{w.invocations_24h.toLocaleString('en-US')}</Stat>
        <Stat label="Duration p99">
          {slowest === null ? '—' : formatMs(slowest)} <Small>of {w.timeout_secs} s</Small>
        </Stat>
        <Stat label="Errors, 24 h">
          {w.errors_24h.toLocaleString('en-US')} <Small>{errorRate(w.errors_24h, w.invocations_24h)}</Small>
        </Stat>
        <Stat label="Limits">
          {w.memory_mb} MB <Small>· {w.concurrency} at once</Small>
        </Stat>
      </section>

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(460px,100%),1fr))] gap-4">
        <Card aria-labelledby="wd-triggers">
          <CardHeader>
            <CardTitle id="wd-triggers">Triggers and settings</CardTitle>
          </CardHeader>
          <CardContent className="flex flex-col gap-2.5 text-[13px]">
            {triggers.length ? (
              <div>
                {triggers.map((t) => (
                  <TriggerChip key={`${t.kind}${t.label}`} trigger={t} />
                ))}
              </div>
            ) : (
              <p className="m-0 text-subtle">
                Nothing runs it yet. Add a gateway route of kind worker, or set a queue in Settings.
              </p>
            )}
            <div className="font-semibold text-heading">Variables</div>
            {Object.keys(w.vars).length ? (
              <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
                {Object.entries(w.vars).map(([k, v]) => (
                  <div key={k} className="contents">
                    <dt className="font-mono text-heading">{k}</dt>
                    <dd className="m-0 truncate font-mono text-subtle">{v}</dd>
                  </div>
                ))}
              </dl>
            ) : (
              <p className="m-0 text-subtle">None. Project secrets are readable with config::get.</p>
            )}
          </CardContent>
        </Card>

        <Card aria-labelledby="wd-deploys">
          <CardHeader>
            <CardTitle id="wd-deploys">Deploys</CardTitle>
          </CardHeader>
          <CardContent>
            {w.versions.length === 0 ? (
              <p className="m-0 text-[13px] text-subtle">
                Not deployed yet: <span className="font-mono">floor workers deploy {w.project} {w.name} app.wasm</span>
              </p>
            ) : (
              <ol className="m-0 list-none p-0 text-[13px]">
                {w.versions.map((v) => (
                  <li key={v.number} className="flex items-center justify-between gap-3 border-b border-divider py-2 last:border-b-0">
                    <div className="min-w-0">
                      <span className="font-mono text-heading">v{v.number}</span>
                      {v.message ? ` · ${v.message}` : ''}
                      <div className="text-muted-foreground">
                        {v.deployed_by} · {formatBytes(v.size_bytes)}
                      </div>
                    </div>
                    {v.active ? (
                      <span className="font-semibold whitespace-nowrap text-success">Live · {formatWhen(v.created_at)}</span>
                    ) : (
                      <div className="flex items-center gap-2.5 whitespace-nowrap">
                        <span className="text-subtle">{formatWhen(v.created_at)}</span>
                        <Button size="sm" variant="secondary" onClick={() => setActivate(v)}>
                          Use
                        </Button>
                      </div>
                    )}
                  </li>
                ))}
              </ol>
            )}
          </CardContent>
        </Card>
      </div>

      <Card aria-labelledby="wd-runs" className="overflow-hidden">
        <CardHeader>
          <CardTitle id="wd-runs">Recent runs</CardTitle>
        </CardHeader>
        {runs.length === 0 ? (
          <CardContent>
            <p className="m-0 text-[13px] text-subtle">No runs yet.</p>
          </CardContent>
        ) : (
          <Table stackBelow={760} className="text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>When</TableHead>
                <TableHead>Trigger</TableHead>
                <TableHead>Request or job</TableHead>
                <TableHead>Outcome</TableHead>
                <TableHead>Took</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {runs.slice(0, 25).map((r) => (
                <TableRow key={r.id}>
                  <TableCell className="font-mono whitespace-nowrap text-subtle">{formatClock(r.started_at)}</TableCell>
                  <TableCell>
                    {r.trigger} · v{r.version}
                  </TableCell>
                  <TableCell className="font-mono break-all">
                    {r.detail}
                    {r.error ? <div className="font-sans text-destructive">{r.error}</div> : null}
                  </TableCell>
                  <TableCell>
                    <OutcomeBadge invocation={r} />
                  </TableCell>
                  <TableCell>{formatMs(r.duration_ms)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <Card aria-labelledby="wd-logs">
        <CardHeader>
          <CardTitle id="wd-logs">Live logs</CardTitle>
        </CardHeader>
        <CardContent>
          {logs.error ? (
            <p className="m-0 text-[13px] text-destructive">{errorMessage(logs.error)}</p>
          ) : (logs.data ?? []).length === 0 ? (
            <p className="m-0 text-[13px] text-subtle">
              Nothing logged yet. Lines from log calls, standard output and standard error show here.
            </p>
          ) : (
            <pre className="m-0 max-h-[420px] overflow-y-auto rounded-lg bg-navy px-3.5 py-3 font-mono text-xs leading-[1.8] whitespace-pre-wrap break-words text-[#E5EAEE]">
              {(logs.data ?? []).map((l, i) => (
                <div key={`${l.at}${i}`}>
                  <span className="text-[#8FA0AC]">{formatClock(l.at)}</span>{' '}
                  <span className={levelColor[l.level]}>{l.level.toUpperCase().padEnd(5)}</span> {l.message}
                </div>
              ))}
            </pre>
          )}
        </CardContent>
      </Card>

      <TestRequestDialog worker={w} open={testOpen} onOpenChange={setTestOpen} />
      <WorkerSettingsDialog key={w.updated_at} worker={w} open={settingsOpen} onOpenChange={setSettingsOpen} />
      <ActivateDialog worker={w} version={activate} onOpenChange={(o) => !o && setActivate(null)} />
    </>
  )
}
