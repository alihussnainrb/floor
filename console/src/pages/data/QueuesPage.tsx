import { useQueries } from '@tanstack/react-query'
import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { NewCronDialog, QueueJobsDialog } from '@/components/data/JobDialogs'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { api, type CronEntry, errorMessage, type Job, type QueueStats } from '@/lib/api'
import { describeCron } from '@/lib/cron'
import { useCron, useDeleteCron, useDeleteJob, usePutCron, useQueues, useRetryJob, useRunCron } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen, timeZoneName } from '@/lib/utils'

function formatAge(secs: number) {
  if (secs < 60) return `${secs} s`
  if (secs < 3600) return `${Math.round(secs / 60)} min`
  return `${Math.round(secs / 3600)} h`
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

/** A project's queues, the jobs that failed for good, and its schedules. */
export function ProjectQueues() {
  const slug = useProjectSlug() ?? ''
  const queues = useQueues()
  const [creating, setCreating] = useState(false)
  const [open, setOpen] = useState<QueueStats | null>(null)
  const list = (queues.data ?? []).filter((q) => q.project === slug)
  const failing = list.filter((q) => q.failed > 0)

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Queues and schedules"
          description={
            <>
              Jobs your backend queues with <span className="font-mono text-[13px]">cx.enqueue</span>, and schedules that queue them on time.
            </>
          }
          actions={
            <Button variant="secondary" onClick={() => setCreating(true)}>
              <PlusIcon aria-hidden="true" />
              New schedule
            </Button>
          }
        />

        <Panel id="q-queues" title="Queues" right={list.length ? <span className="text-[13.5px] text-muted-foreground">{list.length} queue{list.length === 1 ? '' : 's'}</span> : null}>
          {queues.error ? (
            <p className="m-0 px-5 py-4 text-destructive">{errorMessage(queues.error)}</p>
          ) : queues.isPending ? (
            <div className="m-5 h-16 animate-pulse rounded-md bg-muted" />
          ) : list.length === 0 ? (
            <p className="m-0 px-5 py-4 text-[14px] text-subtle">
              No jobs yet. A queue shows up here the first time your backend calls <span className="font-mono text-[13px]">cx.enqueue</span> or a schedule runs.
            </p>
          ) : (
            <Table stackBelow={560} className="text-[14px]">
              <TableHeader>
                <tr>
                  <TableHead className="pl-5">Queue</TableHead>
                  <TableHead>Waiting</TableHead>
                  <TableHead className="text-right">Done 24 h</TableHead>
                  <TableHead className="text-right">Failed</TableHead>
                  <TableHead className="pr-5">
                    <span className="sr-only">Jobs</span>
                  </TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {list.map((q) => (
                  <TableRow key={q.queue} className="cursor-pointer" onClick={() => setOpen(q)}>
                    <TableCell className="pl-5 font-mono text-heading">{q.queue}</TableCell>
                    <TableCell className="tabular-nums">
                      {q.waiting}
                      <span className="text-muted-foreground">
                        {q.oldest_waiting_secs !== null && q.waiting > 0
                          ? ` · oldest ${formatAge(q.oldest_waiting_secs)}`
                          : q.running > 0
                            ? ` · ${q.running} in flight`
                            : q.scheduled > 0
                              ? ` · ${q.scheduled} later`
                              : ''}
                      </span>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{q.done_24h.toLocaleString('en-GB')}</TableCell>
                    <TableCell className={`text-right tabular-nums ${q.failed > 0 ? 'font-medium text-destructive' : ''}`}>{q.failed}</TableCell>
                    <TableCell className="w-16 py-1.5 pr-5 text-right">
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={(e) => {
                          e.stopPropagation()
                          setOpen(q)
                        }}
                      >
                        Jobs
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Panel>

        <Failed slug={slug} queues={failing} />
        <Schedules slug={slug} />
      </div>

      <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        <section className="flex flex-col gap-3">
          <h2 className="m-0 text-[12px] font-medium text-faint">From your code</h2>
          <pre className="m-0 overflow-x-auto rounded-lg border border-border bg-inner px-3.5 py-3 font-mono text-[12px] leading-relaxed text-heading">
            {`#[job(queue = "outage.check")]
async fn check(cx: Cx,
               job: Job<Zone>)

#[cron("0 6 * * *")]
async fn daily_report(cx: Cx)`}
          </pre>
          <p className="m-0 text-muted-foreground">Queues and schedules in your backend show up here on the next deploy. Schedules made on this page work the same way.</p>
        </section>
        <section className="flex flex-col gap-1">
          <h2 className="m-0 mb-1 text-[12px] font-medium text-faint">Retries</h2>
          <dl className="m-0">
            <RailRow label="Tries">5, then failed</RailRow>
            <RailRow label="Between tries">10 s, doubling, at most 1 h</RailRow>
            <RailRow label="Worker stops">The job goes back on the queue</RailRow>
          </dl>
        </section>
      </aside>

      <NewCronDialog open={creating} onOpenChange={setCreating} />
      <QueueJobsDialog queue={open} onOpenChange={(o) => !o && setOpen(null)} />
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

/** Jobs that ran out of tries, one card per queue, with retry and discard. */
function Failed({ slug, queues }: { slug: string; queues: QueueStats[] }) {
  const results = useQueries({
    queries: queues.map((q) => ({
      queryKey: ['queues', 'jobs', slug, q.queue, 'failed'],
      queryFn: () => api.listJobs(slug, q.queue, { state: 'failed', limit: 20 }),
    })),
  })
  return (
    <>
      {queues.map((q, i) => (
        <FailedCard key={q.queue} slug={slug} queue={q} jobs={results[i]?.data ?? []} pending={!!results[i]?.isPending} />
      ))}
    </>
  )
}

function FailedCard({ slug, queue, jobs, pending }: { slug: string; queue: QueueStats; jobs: Job[]; pending: boolean }) {
  const retry = useRetryJob()
  const remove = useDeleteJob()
  const [discarding, setDiscarding] = useState(false)
  const [busy, setBusy] = useState(false)
  const all = jobs.length === 2 ? 'both' : 'all'
  const tries = jobs[0]?.max_attempts

  async function retryAll() {
    setBusy(true)
    try {
      for (const j of jobs) await retry.mutateAsync({ slug, id: j.id })
    } finally {
      setBusy(false)
    }
  }

  return (
    <Panel
      id={`q-failed-${queue.queue}`}
      title={`Failed in ${queue.queue}`}
      sub={tries ? `Each job tried ${tries} times, waiting longer each time, then stopped.` : 'These jobs ran out of tries.'}
      right={
        jobs.length ? (
          <div className="flex gap-2">
            <Button size="sm" variant="ghost" onClick={() => setDiscarding(true)}>
              Discard
            </Button>
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => void retryAll()}>
              {jobs.length === 1 ? 'Retry' : `Retry ${all}`}
            </Button>
          </div>
        ) : null
      }
    >
      {retry.error ? (
        <div className="px-5 pt-3">
          <Alert tone="danger">{errorMessage(retry.error)}</Alert>
        </div>
      ) : null}
      {pending ? (
        <div className="m-5 h-12 animate-pulse rounded-md bg-muted" />
      ) : (
        <Table stackBelow={560} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead className="pl-5">Job</TableHead>
              <TableHead>Error</TableHead>
              <TableHead>Tries</TableHead>
              <TableHead>Failed at</TableHead>
              <TableHead className="pr-5">
                <span className="sr-only">Retry</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {jobs.map((j) => (
              <TableRow key={j.id}>
                <TableCell className="pl-5 font-mono text-heading" title={j.id}>
                  {j.id.slice(0, 8)}
                </TableCell>
                <TableCell className="[overflow-wrap:anywhere]">{j.last_error ?? <span className="text-muted-foreground">No error recorded</span>}</TableCell>
                <TableCell className="whitespace-nowrap tabular-nums">
                  {j.attempts} of {j.max_attempts}
                </TableCell>
                <TableCell className="whitespace-nowrap text-muted-foreground">{j.finished_at ? formatWhen(j.finished_at) : '—'}</TableCell>
                <TableCell className="w-20 py-1.5 pr-5 text-right">
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => retry.mutate({ slug, id: j.id })}>
                    Retry
                  </Button>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      {queue.failed > jobs.length && jobs.length ? (
        <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-subtle">
          Showing the newest {jobs.length} of {queue.failed}.
        </p>
      ) : null}
      <ConfirmDialog
        open={discarding}
        onOpenChange={setDiscarding}
        title={`Discard ${jobs.length === 1 ? 'this failed job' : `these ${jobs.length} failed jobs`}?`}
        description={<p className="m-0">They're deleted and won't run again. Their payloads are gone too.</p>}
        confirmLabel="Discard"
        destructive
        onConfirm={async () => {
          for (const j of jobs) await remove.mutateAsync({ slug, id: j.id })
        }}
      />
    </Panel>
  )
}

function lastRunTone(state: CronEntry['last_job_state']) {
  if (state === 'failed') return 'text-destructive'
  if (state === 'done') return 'text-success'
  return 'text-heading'
}

function Schedules({ slug }: { slug: string }) {
  const cron = useCron()
  const put = usePutCron()
  const run = useRunCron()
  const remove = useDeleteCron()
  const [deleting, setDeleting] = useState<CronEntry | null>(null)
  const entries = (cron.data?.entries ?? []).filter((c) => c.project === slug)
  const error = put.error ?? run.error
  const zones = [...new Set(entries.map((c) => c.timezone))]

  function toggle(c: CronEntry) {
    put.mutate({
      slug: c.project,
      name: c.name,
      body: {
        schedule: c.schedule,
        timezone: c.follows_project ? undefined : c.timezone,
        queue: c.queue,
        payload: c.payload,
        enabled: !c.enabled,
      },
    })
  }

  return (
    <Panel
      id="q-schedules"
      title="Schedules"
      right={zones.length === 1 ? <span className="text-[13.5px] text-muted-foreground">Times in {zones[0]}</span> : null}
    >
      {error ? (
        <div className="px-5 pt-3">
          <Alert tone="danger">{errorMessage(error)}</Alert>
        </div>
      ) : null}
      {cron.error ? (
        <p className="m-0 px-5 py-4 text-destructive">{errorMessage(cron.error)}</p>
      ) : !cron.data ? (
        <div className="m-5 h-16 animate-pulse rounded-md bg-muted" />
      ) : entries.length === 0 ? (
        <p className="m-0 px-5 py-4 text-[14px] text-subtle">No schedules yet. A schedule puts a job on one of this project&apos;s queues at set times.</p>
      ) : (
        <Table stackBelow={560} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead className="pl-5">Schedule</TableHead>
              <TableHead>When</TableHead>
              <TableHead>Queues into</TableHead>
              <TableHead>Last run</TableHead>
              <TableHead className="pr-5">
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {entries.map((c) => (
              <TableRow key={c.name}>
                <TableCell className="pl-5 font-mono text-heading">{c.name}</TableCell>
                <TableCell>
                  {c.enabled ? (
                    <>
                      {describeCron(c.schedule)}
                      {zones.length > 1 && c.timezone !== timeZoneName() ? <div className="text-muted-foreground">{c.timezone}</div> : null}
                    </>
                  ) : (
                    <Badge>Paused</Badge>
                  )}
                </TableCell>
                <TableCell className="font-mono">{c.queue}</TableCell>
                <TableCell>
                  {c.last_run_at ? (
                    <>
                      <span className={c.enabled ? lastRunTone(c.last_job_state) : 'text-muted-foreground'}>{formatWhen(c.last_run_at)}</span>
                      {c.last_job_state && c.enabled ? <span className="text-muted-foreground"> · {c.last_job_state}</span> : null}
                      {c.last_job_error ? <div className="text-[13px] text-destructive">{c.last_job_error}</div> : null}
                    </>
                  ) : (
                    <span className="text-muted-foreground">Not yet</span>
                  )}
                </TableCell>
                <TableCell data-actions className="w-12 py-1.5 pr-4 text-right">
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button variant="ghost" size="icon" aria-label={`Actions for ${c.name}`}>
                        <EllipsisIcon className="size-[18px]" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem onSelect={() => run.mutate({ slug: c.project, name: c.name })}>Run now</DropdownMenuItem>
                      <DropdownMenuItem onSelect={() => toggle(c)}>{c.enabled ? 'Pause' : 'Resume'}</DropdownMenuItem>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem tone="danger" onSelect={() => setDeleting(c)}>
                        Delete schedule…
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete the schedule ${deleting?.name}?`}
        description={<p className="m-0">It stops adding jobs. Jobs it already queued stay in the queue.</p>}
        confirmLabel="Delete schedule"
        destructive
        onConfirm={async () => {
          if (deleting) await remove.mutateAsync({ slug: deleting.project, name: deleting.name })
        }}
      />
    </Panel>
  )
}
