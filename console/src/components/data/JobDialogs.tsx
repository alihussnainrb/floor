import { RotateCcwIcon, Trash2Icon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { LoadError } from '@/components/layout/LoadError'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { TimeZoneInput } from '@/components/project/TimeZoneInput'
import { Field, Input, Textarea } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { errorMessage, type JobState, type QueueStats } from '@/lib/api'
import { describeCron } from '@/lib/cron'
import { useDeleteJob, useJobs, useProjects, usePutCron, useRetryJob } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

const STATES: { value: JobState; label: string }[] = [
  { value: 'failed', label: 'Failed' },
  { value: 'waiting', label: 'Waiting' },
  { value: 'running', label: 'Running' },
  { value: 'done', label: 'Done' },
]

/** A queue's jobs by state; failed ones can be retried or deleted. */
export function QueueJobsDialog({
  queue,
  onOpenChange,
}: {
  queue: QueueStats | null
  onOpenChange: (open: boolean) => void
}) {
  const [state, setState] = useState<JobState>('failed')
  const jobs = useJobs(queue?.project ?? '', queue?.queue ?? '', state)
  const retry = useRetryJob()
  const remove = useDeleteJob()
  const error = retry.error ?? remove.error

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setState('failed')
      retry.reset()
      remove.reset()
    }
  }

  // Deleting a failed job loses its payload and error for good: the row asks first.
  const [confirmingDelete, setConfirmingDelete] = useState<string | null>(null)

  async function act(kind: 'retry' | 'delete', id: string) {
    if (!queue) return
    setConfirmingDelete(null)
    const m = kind === 'retry' ? retry : remove
    await m.mutateAsync({ slug: queue.project, id }).catch(() => null)
    void jobs.refetch()
  }

  const list = jobs.data ?? []
  return (
    <Dialog open={!!queue} onOpenChange={close}>
      <DialogContent className="max-w-[820px]">
        <DialogHeader>
          <DialogTitle>
            {queue?.project}/{queue?.queue}
          </DialogTitle>
          <DialogDescription>
            Done jobs are kept 7 days and failed ones 30. A retried job starts over with a full set
            of attempts.
          </DialogDescription>
        </DialogHeader>
        <div className="flex items-center gap-3">
          <Select
            aria-label="Job state"
            value={state}
            onValueChange={(v) => setState(v as JobState)}
            className="min-w-36"
            options={STATES}
          />
          <span className="text-[14px] text-subtle">
            {jobs.isPending ? 'Loading…' : `${list.length}${list.length === 100 ? '+' : ''} jobs`}
          </span>
        </div>
        {error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(error)}
          </p>
        ) : null}
        <ScrollArea className="min-h-40 rounded-md border border-border [&>[data-slot=scroll-area-viewport]]:max-h-96">
          {jobs.isLoadingError ? (
            <LoadError error={jobs.error} what="the jobs" />
          ) : list.length === 0 && !jobs.isPending ? (
            <p className="m-0 p-3 text-[14px] text-subtle">No {state} jobs.</p>
          ) : (
            <ul className="m-0 list-none divide-y divide-divider p-0">
              {list.map((j) => (
                <li key={j.id} className="flex items-start gap-3 px-3 py-2.5">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-baseline gap-x-2 text-[14px]">
                      <span className="font-mono text-heading">{j.id.slice(-12)}</span>
                      <span className="text-muted-foreground">
                        attempt {j.attempts} of {j.max_attempts} · {j.source} ·{' '}
                        {formatWhen(j.finished_at ?? j.run_at)}
                      </span>
                    </div>
                    {j.last_error ? (
                      <div className="text-[14px] [overflow-wrap:anywhere] text-destructive">{j.last_error}</div>
                    ) : null}
                    <code className="block truncate font-mono text-[12px] text-subtle">
                      {JSON.stringify(j.payload)}
                    </code>
                  </div>
                  {j.state === 'failed' && confirmingDelete === j.id ? (
                    <div className="flex shrink-0 items-center gap-2" role="group" aria-label={`Delete job ${j.id.slice(-12)}?`}>
                      <span className="text-[14px] font-medium text-destructive">Delete for good?</span>
                      <Button size="sm" variant="danger" disabled={remove.isPending} onClick={() => act('delete', j.id)}>
                        Delete
                      </Button>
                      <Button size="sm" variant="secondary" onClick={() => setConfirmingDelete(null)}>
                        Keep
                      </Button>
                    </div>
                  ) : j.state === 'failed' ? (
                    <div className="flex shrink-0 gap-1">
                      <Button
                        size="icon"
                        variant="ghost"
                        aria-label={`Retry job ${j.id.slice(-12)}`}
                        disabled={retry.isPending}
                        onClick={() => act('retry', j.id)}
                      >
                        <RotateCcwIcon className="size-4" />
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        aria-label={`Delete job ${j.id.slice(-12)}`}
                        disabled={remove.isPending}
                        onClick={() => setConfirmingDelete(j.id)}
                      >
                        <Trash2Icon className="size-4 text-destructive" />
                      </Button>
                    </div>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </ScrollArea>
        <DialogFooter>
          <Button onClick={() => close(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

const NAME = /^[a-z0-9][a-z0-9._-]{0,63}$/

/** Create a schedule that enqueues a job into one of the project's queues. */
export function NewCronDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const projects = useProjects()
  const put = usePutCron()
  // On a project's page the schedule is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [name, setName] = useState('')
  const [schedule, setSchedule] = useState('*/5 * * * *')
  // Until another is typed, the project's.
  const [zone, setZone] = useState<string | null>(null)
  const ours = projects.data?.find((p) => p.slug === project)?.timezone ?? ''
  const timezone = zone ?? ours
  const [queue, setQueue] = useState('')
  const [payload, setPayload] = useState('{}')

  let payloadError: string | null = null
  try {
    JSON.parse(payload)
  } catch {
    payloadError = 'Must be JSON.'
  }
  const nameError = name && !NAME.test(name) ? 'Lowercase letters, digits, . _ -' : null
  const queueError = queue && !NAME.test(queue) ? 'Lowercase letters, digits, . _ -' : null
  const ready = project && NAME.test(name) && NAME.test(queue) && schedule.trim() && !payloadError

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setProject('')
      setName('')
      setSchedule('*/5 * * * *')
      setZone(null)
      setQueue('')
      setPayload('{}')
      put.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!ready) return
    const ok = await put
      .mutateAsync({
        slug: project,
        name,
        body: { schedule: schedule.trim(), timezone: timezone.trim() === ours ? undefined : timezone.trim(), queue, payload: JSON.parse(payload), enabled: true },
      })
      .catch(() => null)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>New schedule</DialogTitle>
          <DialogDescription>
            At each scheduled time Floor puts a job with this payload into the queue; the
            product&apos;s worker picks it up like any other job.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            {scoped ? null : (
              <Field label="Project" htmlFor="cron-project">
                <Select
                  id="cron-project"
                  value={project}
                  onValueChange={setProject}
                  placeholder="Choose…"
                  options={(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name }))}
                />
              </Field>
            )}
            <Field label="Name" htmlFor="cron-name" error={nameError}>
              <Input
                id="cron-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="schedules.sweep"
                className="font-mono"
              />
            </Field>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="When (cron)" htmlFor="cron-schedule" hint={describeCron(schedule)}>
              <Input
                id="cron-schedule"
                value={schedule}
                onChange={(e) => setSchedule(e.target.value)}
                className="font-mono"
              />
            </Field>
            <Field label="Time zone" htmlFor="cron-tz" hint={timezone === ours ? "The project's" : undefined}>
              <TimeZoneInput id="cron-tz" value={timezone} onChange={setZone} />
            </Field>
          </div>
          <Field label="Queue" htmlFor="cron-queue" error={queueError}>
            <Input
              id="cron-queue"
              value={queue}
              onChange={(e) => setQueue(e.target.value)}
              placeholder="schedules"
              className="font-mono"
            />
          </Field>
          <Field label="Payload (JSON)" htmlFor="cron-payload" error={payloadError}>
            <Textarea
              id="cron-payload"
              value={payload}
              onChange={(e) => setPayload(e.target.value)}
              rows={3}
              className="font-mono text-[13px]"
            />
          </Field>
          {put.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={put.isPending || !ready}>
              {put.isPending ? 'Saving…' : 'Create schedule'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
