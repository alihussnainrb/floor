import { useMemo, useState } from 'react'
import { Link } from 'react-router'

import { projectColor } from '@/components/ProjectAvatar'
import { LoadError } from '@/components/layout/LoadError'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import { api, type AuditEvent, type AuditParams, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAudit, useAuditActors, useProjects } from '@/lib/queries'
import { formatClock } from '@/lib/utils'

const RANGES = [
  { value: '1', label: 'Last 24 hours' },
  { value: '7', label: 'Last 7 days' },
  { value: '30', label: 'Last 30 days' },
  { value: '365', label: 'Last year' },
]

const clientLabel: Record<string, string> = { console: 'Console', cli: 'CLI', api: 'API', floord: 'floord' }

function csv(rows: AuditEvent[]) {
  const cols: (keyof AuditEvent)[] = ['at', 'actor', 'action', 'target', 'project', 'client', 'ip', 'status', 'error', 'route', 'request_id']
  const cell = (v: unknown) => {
    const s = v === null || v === undefined ? '' : String(v)
    return /[",\n]/.test(s) ? `"${s.replaceAll('"', '""')}"` : s
  }
  return [cols.join(','), ...rows.map((r) => cols.map((c) => cell(r[c])).join(','))].join('\n')
}

export function AuditTab() {
  const projects = useProjects()
  const actors = useAuditActors()
  const [draft, setDraft] = useState('')
  const [q, setQ] = useState('')
  const [actor, setActor] = useState('')
  const [project, setProject] = useState('')
  const [result, setResult] = useState('')
  const [days, setDays] = useState('1')
  // Fixed when the range is picked, so refetches page through the same window.
  const [since, setSince] = useState(() => new Date(Date.now() - 86_400_000).toISOString())
  const [older, setOlder] = useState<AuditEvent[]>([])
  const [loadingMore, setLoadingMore] = useState(false)
  const [moreError, setMoreError] = useState<string | null>(null)

  const params: AuditParams = useMemo(
    () => ({
      q: q || undefined,
      actor: actor || undefined,
      project: project || undefined,
      result: (result || undefined) as AuditParams['result'],
      since,
      limit: 200,
    }),
    [q, actor, project, result, since],
  )
  const audit = useAudit(params)
  const rows = [...(audit.data ?? []), ...older.filter((o) => !(audit.data ?? []).some((r) => r.id === o.id))]
  const mayHaveMore = (audit.data?.length ?? 0) === 200 && (older.length === 0 || older.length % 500 === 0)

  const reset = () => setOlder([])

  async function loadMore() {
    const last = rows[rows.length - 1]
    if (!last) return
    setLoadingMore(true)
    setMoreError(null)
    try {
      const more = await api.audit({ ...params, before: last.id, limit: 500 })
      setOlder((o) => [...o, ...more])
    } catch (e) {
      setMoreError(errorMessage(e))
    } finally {
      setLoadingMore(false)
    }
  }

  function exportCsv() {
    const blob = new Blob([csv(rows)], { type: 'text/csv' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = `floor-audit-${new Date().toISOString().slice(0, 10)}.csv`
    a.click()
    URL.revokeObjectURL(url)
  }

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <p className="m-0 text-[14px] text-subtle">
          Every change made in the console, the CLI or the API, kept two years. Reads aren't recorded, and neither are
          passwords or secrets.
        </p>
        <Button variant="secondary" disabled={rows.length === 0} onClick={exportCsv}>
          Export these {rows.length} events (CSV)
        </Button>
      </div>
      <form
        className="flex flex-wrap items-center gap-2.5"
        onSubmit={(e) => {
          e.preventDefault()
          reset()
          setQ(draft.trim())
        }}
      >
        <SearchInput
          aria-label="Search the audit log"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => {
            if (draft.trim() !== q) {
              reset()
              setQ(draft.trim())
            }
          }}
          placeholder="Search actions, targets, errors"
        />
        <Select
          pill
          aria-label="Actor"
          value={actor}
          onValueChange={(v) => {
            reset()
            setActor(v)
          }}
          className="min-w-44"
          options={[{ value: '', label: 'Any actor' }, ...(actors.data ?? []).map((a) => ({ value: a, label: a }))]}
        />
        <Select
          pill
          aria-label="Project"
          value={project}
          onValueChange={(v) => {
            reset()
            setProject(v)
          }}
          className="min-w-40"
          options={[
            { value: '', label: 'All projects' },
            ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
          ]}
        />
        <Select
          pill
          aria-label="Result"
          value={result}
          onValueChange={(v) => {
            reset()
            setResult(v)
          }}
          className="min-w-36"
          options={[
            { value: '', label: 'Any result' },
            { value: 'ok', label: 'OK' },
            { value: 'refused', label: 'Refused' },
          ]}
        />
        <Select
          pill
          aria-label="Time range"
          value={days}
          onValueChange={(v) => {
            reset()
            setDays(v)
            setSince(new Date(Date.now() - Number(v) * 86_400_000).toISOString())
          }}
          className="min-w-40"
          options={RANGES}
        />
      </form>

      <Card aria-label="Audit log" className="overflow-hidden">
        {audit.isLoadingError ? (
          <LoadError error={audit.error} what="the audit log" />
        ) : audit.isPending ? (
          <SkeletonRows />
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-[14px] text-subtle">No changes match in this range.</p>
        ) : (
          <Table stackBelow={960} className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Time</TableHead>
                <TableHead>Actor</TableHead>
                <TableHead>Action</TableHead>
                <TableHead>Target</TableHead>
                <TableHead>From</TableHead>
                <TableHead>Result</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {rows.map((e) => (
                <TableRow key={e.id} className={e.status >= 400 ? 'bg-destructive-bg' : undefined}>
                  <TableCell className="font-mono whitespace-nowrap text-subtle">{formatClock(e.at)}</TableCell>
                  <TableCell className="font-medium break-all text-heading">{e.actor}</TableCell>
                  <TableCell className="font-mono break-all" title={`${e.method} ${e.route}`}>
                    {e.action}
                  </TableCell>
                  <TableCell className="break-all">
                    {e.target || '—'}
                    {e.project ? (
                      <>
                        {' · '}
                        {projects.data?.some((p) => p.slug === e.project) ? (
                          <Link
                            to={paths.project(e.project)}
                            className="font-mono no-underline hover:underline"
                            style={{ color: projectColor(e.project) }}
                          >
                            {e.project}
                          </Link>
                        ) : (
                          <span className="font-mono" style={{ color: projectColor(e.project) }}>
                            {e.project}
                          </span>
                        )}
                      </>
                    ) : null}
                  </TableCell>
                  <TableCell className="text-subtle">
                    {clientLabel[e.client] ?? e.client}
                    {e.ip ? ` · ${e.ip}` : ''}
                  </TableCell>
                  <TableCell>
                    {e.status < 400 ? (
                      <span className="font-medium text-success">OK</span>
                    ) : (
                      <span className="font-medium text-destructive">Refused{e.error ? `: ${e.error}` : ` (${e.status})`}</span>
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
        {rows.length ? (
          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-3 text-[14px] text-muted-foreground">
            <span>
              Showing {rows.length.toLocaleString('en-US')} event{rows.length === 1 ? '' : 's'}
              {moreError ? <span className="text-destructive"> · {moreError}</span> : null}
            </span>
            {mayHaveMore ? (
              <Button size="sm" variant="ghost" disabled={loadingMore} onClick={loadMore}>
                {loadingMore ? 'Loading…' : 'Load older'}
              </Button>
            ) : null}
          </div>
        ) : null}
      </Card>
    </>
  )
}
