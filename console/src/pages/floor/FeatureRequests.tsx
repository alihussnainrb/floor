import { useState } from 'react'
import { Navigate } from 'react-router'

import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Label, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type FeatureRequestRow, type FeatureStatus, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useEarlyAccessOn, useFeatureRequests, useSetFeatureRequest } from '@/lib/queries'
import { cn, formatWhen } from '@/lib/utils'

const STATUSES: { id: FeatureStatus; label: string }[] = [
  { id: 'new', label: 'New' },
  { id: 'planned', label: 'Planned' },
  { id: 'done', label: 'Done' },
  { id: 'declined', label: 'Declined' },
]

type Filter = FeatureStatus | 'all'

/** What people asked Floor to do, from the landing page's form. Super admins triage here. */
export function FeatureRequests() {
  const on = useEarlyAccessOn()
  // Floor's hosted service only: the landing page is there, and so are the routes.
  if (on === false) return <Navigate to={paths.admin} replace />
  return on ? <Requests /> : null
}

function Requests() {
  const [filter, setFilter] = useState<Filter>('new')
  const list = useFeatureRequests(filter)
  const data = list.data
  return (
    <>
      <PageHeader
        title="Feedback"
        description={
          data
            ? `${data.new} new, ${data.planned} planned, ${data.done} done, ${data.declined} declined.`
            : 'What people asked Floor to do, from the landing page.'
        }
      />
      <div role="group" aria-label="Show" className="flex flex-wrap gap-2">
        {(
          [
            ['new', 'New', data?.new],
            ['planned', 'Planned', data?.planned],
            ['done', 'Done', data?.done],
            ['declined', 'Declined', data?.declined],
            ['all', 'All', data ? data.new + data.planned + data.done + data.declined : undefined],
          ] as const
        ).map(([id, label, n]) => (
          <button
            key={id}
            type="button"
            aria-pressed={filter === id}
            onClick={() => setFilter(id)}
            className={cn(
              'inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-full border px-3.5 text-[14px] font-medium',
              filter === id
                ? 'border-accent-border bg-accent text-accent-foreground'
                : 'border-border bg-card text-subtle hover:text-heading',
            )}
          >
            {label}
            {n !== undefined ? <span className="font-normal text-muted-foreground">{n}</span> : null}
          </button>
        ))}
      </div>
      <Card className="overflow-hidden">
        <div className="border-b border-divider px-4 py-3.5">
          <h2 className="m-0 text-base font-medium">{filter === 'all' ? 'Every request, newest first' : `${filter[0].toUpperCase()}${filter.slice(1)}, newest first`}</h2>
        </div>
        {list.isLoadingError ? (
          <LoadError error={list.error} what="the feedback" />
        ) : list.isPending ? (
          <SkeletonRows />
        ) : (data?.requests ?? []).length === 0 ? (
          <p className="m-0 p-5 text-subtle">{filter === 'new' ? 'Nothing new.' : 'None yet.'}</p>
        ) : (
          <ul className="m-0 list-none p-0">
            {data?.requests.map((r) => <RequestRow key={r.id} r={r} />)}
          </ul>
        )}
      </Card>
    </>
  )
}

function RequestRow({ r }: { r: FeatureRequestRow }) {
  const save = useSetFeatureRequest()
  const [note, setNote] = useState(r.note)
  const saved = (what: string) => toast.success(what, r.title)
  const failed = (e: unknown) => toast.error('Not saved', errorMessage(e))
  return (
    <li className="border-b border-divider px-4 py-4 last:border-b-0">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-[1_1_360px]">
          <div className="text-[15px] font-medium text-heading">{r.title}</div>
          <div className="text-[14px] break-words text-muted-foreground">
            {r.name ? `${r.name} · ` : ''}
            {r.email} · asked {formatWhen(r.created_at)}
          </div>
          {r.detail ? <p className="m-0 mt-1.5 text-[14px] whitespace-pre-wrap text-foreground">{r.detail}</p> : null}
        </div>
        <div className="flex items-center gap-2">
          <Select
            aria-label={`Status of ${r.title}`}
            value={r.status}
            disabled={save.isPending}
            className="w-40"
            onValueChange={(v) =>
              save.mutate(
                { id: r.id, status: v as FeatureStatus, note: r.note },
                { onSuccess: () => saved(`Marked ${v}`), onError: failed },
              )
            }
            options={STATUSES.map((s) => ({ value: s.id, label: s.label }))}
          />
        </div>
      </div>
      <div className="mt-3 flex flex-col gap-2">
        <Label htmlFor={`note-${r.id}`} className="sr-only">
          Note
        </Label>
        <Textarea
          id={`note-${r.id}`}
          rows={2}
          placeholder="A note, kept with the request (what was decided, why)"
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
        {note !== r.note ? (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            disabled={save.isPending}
            onClick={() =>
              save.mutate(
                { id: r.id, status: r.status, note },
                { onSuccess: () => saved('Note saved'), onError: failed },
              )
            }
          >
            Save note
          </Button>
        ) : null}
      </div>
    </li>
  )
}
