import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { NewCronDialog, QueueJobsDialog } from '@/components/data/JobDialogs'
import { projectColor } from '@/components/ProjectAvatar'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { type CronEntry, errorMessage, type QueueStats } from '@/lib/api'
import { describeCron } from '@/lib/cron'
import { ProjectFiles } from '@/pages/data/FilesPage'
import { ProjectQueues } from '@/pages/data/QueuesPage'
import {
  useCron,
  useDeleteCron,
  usePutCron,
  useQueues,
  useRunCron,
} from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen, timeZoneName } from '@/lib/utils'

function QueuesCard() {
  const queues = useQueues()
  const scoped = useProjectSlug()
  const [open, setOpen] = useState<QueueStats | null>(null)
  const list = (queues.data ?? []).filter((q) => !scoped || q.project === scoped)

  return (
    <Card aria-labelledby="ds-queues" className="min-w-0 overflow-hidden">
      <div className="px-5 pt-4 pb-1.5">
        <h2 id="ds-queues" className="m-0 text-base font-medium text-heading">
          Queues
        </h2>
      </div>
      {queues.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(queues.error)}</p>
      ) : queues.isPending ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading queues…</p>
      ) : list.length === 0 ? (
        <p className="m-0 px-5 pb-5 text-[14px] text-subtle">
          No jobs yet. Products add them with{' '}
          <span className="font-mono break-all">POST /v1/projects/{scoped ?? '<project>'}/queues/&lt;queue&gt;/jobs</span>{' '}
          and their workers claim them; schedules below add them on time.
        </p>
      ) : (
        <Table stackBelow={460} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Queue</TableHead>
              <TableHead>Waiting</TableHead>
              <TableHead>Done 24 h</TableHead>
              <TableHead>Failed</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {list.map((q) => (
              <TableRow key={`${q.project}/${q.queue}`}>
                <TableCell className="font-mono">
                  {scoped ? null : <span style={{ color: projectColor(q.project) }}>{q.project}/</span>}
                  <span className="text-heading">{q.queue}</span>
                </TableCell>
                <TableCell>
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
                <TableCell>{q.done_24h.toLocaleString()}</TableCell>
                <TableCell className={q.failed > 0 ? 'font-medium text-destructive' : ''}>{q.failed}</TableCell>
                <TableCell data-actions className="w-12 py-1.5 text-right">
                  <Button variant="ghost" size="sm" onClick={() => setOpen(q)}>
                    Jobs
                  </Button>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <QueueJobsDialog queue={open} onOpenChange={(o) => !o && setOpen(null)} />
    </Card>
  )
}

function formatAge(secs: number) {
  if (secs < 60) return `${secs} s`
  if (secs < 3600) return `${Math.round(secs / 60)} min`
  return `${Math.round(secs / 3600)} h`
}

function lastRunTone(state: CronEntry['last_job_state']) {
  if (state === 'failed') return 'text-destructive'
  if (state === 'done') return 'text-success'
  return 'text-heading'
}

/**
 * Schedules. On a project's page, the project's own; on Floor's Jobs page, Floor's built-in
 * jobs (projects' schedules are on their own pages).
 */
function CronCard() {
  const scoped = useProjectSlug()
  const cron = useCron()
  const put = usePutCron()
  const run = useRunCron()
  const remove = useDeleteCron()
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<CronEntry | null>(null)
  const error = put.error ?? run.error
  const data = cron.data
  const entries = scoped ? (data?.entries ?? []).filter((c) => c.project === scoped) : []
  const platform = scoped ? [] : (data?.platform ?? [])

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
    <Card aria-labelledby="ds-cron" className="min-w-0 overflow-hidden">
      <div className="flex items-center justify-between gap-3 px-5 pt-4 pb-1.5">
        <h2 id="ds-cron" className="m-0 text-base font-medium text-heading">
          {scoped ? 'Schedules' : "Floor's own jobs"}
        </h2>
        {scoped ? (
          <Button size="sm" variant="secondary" onClick={() => setCreating(true)}>
            <PlusIcon className="size-4" aria-hidden="true" />
            New schedule
          </Button>
        ) : null}
      </div>
      {error ? (
        <p className="m-0 px-5 pb-2 text-[14px] text-destructive" role="alert">
          {errorMessage(error)}
        </p>
      ) : null}
      {cron.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(cron.error)}</p>
      ) : !data ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading schedules…</p>
      ) : scoped && entries.length === 0 ? (
        <p className="m-0 px-5 pb-5 text-[14px] text-subtle">
          No schedules yet. A schedule puts a job on one of this project&apos;s queues at set times.
        </p>
      ) : (
        <Table stackBelow={460} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Job</TableHead>
              <TableHead>When</TableHead>
              <TableHead>Last run</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {entries.map((c) => (
              <TableRow key={`${c.project}/${c.name}`} className={c.enabled ? '' : 'opacity-60'}>
                <TableCell>
                  <div className="font-mono text-heading">{c.name}</div>
                  <div className="text-muted-foreground">Puts a job on {c.queue}</div>
                </TableCell>
                <TableCell>
                  {c.enabled ? describeCron(c.schedule) : 'Paused'}
                  {c.enabled && c.timezone !== timeZoneName() ? (
                    <div className="text-muted-foreground">{c.timezone}</div>
                  ) : null}
                </TableCell>
                <TableCell>
                  {c.last_run_at ? (
                    <>
                      <span className={`font-medium ${lastRunTone(c.last_job_state)}`}>
                        {formatWhen(c.last_run_at)}
                      </span>
                      {c.last_job_state ? <span className="text-muted-foreground"> · {c.last_job_state}</span> : null}
                      {c.last_job_error ? <div className="text-destructive">{c.last_job_error}</div> : null}
                    </>
                  ) : (
                    <span className="text-muted-foreground">Not yet</span>
                  )}
                </TableCell>
                <TableCell data-actions className="w-12 py-1.5 text-right">
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button variant="ghost" size="icon" aria-label={`Actions for ${c.project}/${c.name}`}>
                        <EllipsisIcon className="size-[18px]" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent>
                      <DropdownMenuItem onSelect={() => run.mutate({ slug: c.project, name: c.name })}>
                        Run now
                      </DropdownMenuItem>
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
            {platform.map((t) => (
              <TableRow key={t.name}>
                <TableCell>
                  <div className="font-mono text-heading">{t.name}</div>
                </TableCell>
                <TableCell>{t.every.charAt(0).toUpperCase() + t.every.slice(1)}</TableCell>
                <TableCell>
                  {t.last_finished_at ? (
                    <>
                      <span className={`font-medium ${t.ok === false ? 'text-destructive' : 'text-success'}`}>
                        {formatWhen(t.last_finished_at)}
                      </span>
                      {t.last_duration_ms !== null ? (
                        <span className="text-muted-foreground"> · {t.last_duration_ms} ms</span>
                      ) : null}
                      {t.note ? (
                        <div className={t.ok === false ? 'text-destructive' : 'text-muted-foreground'}>{t.note}</div>
                      ) : null}
                    </>
                  ) : (
                    <span className="text-muted-foreground">Not yet</span>
                  )}
                </TableCell>
                <TableCell />
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <NewCronDialog open={creating} onOpenChange={setCreating} />
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete the schedule ${deleting?.name}?`}
        description={<p className="m-0">It stops adding jobs. Jobs it already queued stay in the queue.</p>}
        confirmLabel="Delete schedule"
        onConfirm={async () => {
          if (deleting) await remove.mutateAsync({ slug: deleting.project, name: deleting.name })
        }}
      />
    </Card>
  )
}

/** A project's files. */
export function FilesTab() {
  return <ProjectFiles />
}

/** A project's queues and schedules. */
export function QueuesTab() {
  return <ProjectQueues />
}

/** Floor's Jobs: its own jobs, and every project's queues. */
export function JobsTab() {
  return (
    <>
      <CronCard />
      <QueuesCard />
    </>
  )
}
