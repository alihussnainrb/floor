import { useState } from 'react'

import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage, type LogHits, type LogLine, type LogParams } from '@/lib/api'
import { useLogHits, useLogs } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatClock, formatTime } from '@/lib/utils'

const RANGES = [
  { value: '15', label: 'Last 15 minutes' },
  { value: '60', label: 'Last 1 hour' },
  { value: '360', label: 'Last 6 hours' },
  { value: '1440', label: 'Last 24 hours' },
  { value: '10080', label: 'Last 7 days' },
]

const LEVELS = ['error', 'warn', 'info', 'debug'] as const

const levelStyle: Record<string, { color: string; text: string; label: string }> = {
  error: { color: '#D92D20', text: 'text-destructive', label: 'ERROR' },
  warn: { color: '#F79009', text: 'text-warning', label: 'WARN' },
  info: { color: '#7FC9D9', text: 'text-accent-foreground', label: 'INFO' },
  debug: { color: '#A7B0B7', text: 'text-muted-foreground', label: 'DEBUG' },
  '': { color: '#D5DCE1', text: 'text-muted-foreground', label: '—' },
}

function Volume({ hits }: { hits: LogHits }) {
  const n = hits.buckets.length
  const totals = hits.buckets.map((_, i) =>
    Object.values(hits.levels).reduce((sum, row) => sum + (row[i] ?? 0), 0),
  )
  const peak = Math.max(1, ...totals)
  const order = ['debug', '', 'info', 'warn', 'error'].filter((l) => hits.levels[l])
  const first = hits.buckets[0]
  const last = hits.buckets[n - 1]
  const mid = hits.buckets[Math.floor(n / 2)]
  const label = (t: number | undefined) => (t ? formatTime(new Date(t * 1000).toISOString()) : '')
  return (
    <Card aria-label="Log volume" className="px-5 py-3.5">
      <div className="mb-2 flex flex-wrap justify-between gap-2 text-[13px]">
        <span className="font-semibold text-heading">
          {hits.total.toLocaleString('en-US')} match{hits.total === 1 ? '' : 'es'}
        </span>
        <span className="flex flex-wrap gap-3 text-muted-foreground">
          {[...order].reverse().map((l) => (
            <span key={l} className="flex items-center gap-1.5">
              <span className="inline-block size-2.5 rounded-[2px]" style={{ background: levelStyle[l]?.color }} />
              {l || 'no level'}
            </span>
          ))}
        </span>
      </div>
      <div
        role="img"
        aria-label={`${hits.total} matching lines over ${n} intervals of ${Math.round(hits.step_secs / 60)} minutes`}
        className="flex h-[70px] items-end gap-1 border-b border-border"
      >
        {hits.buckets.map((t, i) => (
          <div key={t} className="flex h-full flex-1 flex-col-reverse gap-px">
            {order.map((l) => {
              const v = hits.levels[l]?.[i] ?? 0
              return v ? (
                <div key={l} style={{ height: `${(v / peak) * 100}%`, background: levelStyle[l]?.color }} />
              ) : null
            })}
          </div>
        ))}
      </div>
      <div className="mt-1 flex justify-between text-xs text-muted-foreground">
        <span>{label(first)}</span>
        <span>{label(mid)}</span>
        <span>{label(last)}</span>
      </div>
    </Card>
  )
}

function FilterList({
  legend,
  counts,
  hidden,
  onToggle,
  idPrefix,
  emptyLabel,
}: {
  emptyLabel: string
  legend: string
  counts: [string, number][]
  hidden: Set<string>
  onToggle: (key: string) => void
  idPrefix: string
}) {
  return (
    <fieldset className="m-0 flex flex-col gap-1.5 border-0 p-0">
      <legend className="mb-1 font-bold text-heading">{legend}</legend>
      {counts.length === 0 ? <p className="m-0 text-muted-foreground">Nothing in this range.</p> : null}
      {counts.map(([key, n], i) => (
        <div key={key} className="flex items-center gap-2">
          <Checkbox id={`${idPrefix}-${i}`} checked={!hidden.has(key)} onCheckedChange={() => onToggle(key)} />
          <label htmlFor={`${idPrefix}-${i}`} className="min-w-0 flex-1 cursor-pointer truncate">
            {key || emptyLabel}
          </label>
          <span className="text-muted-foreground">{n.toLocaleString('en-US')}</span>
        </div>
      ))}
    </fieldset>
  )
}

/**
 * A key that stays with its line when newer lines arrive above it, so an expanded line stays
 * expanded (an index would move the expansion to whatever line takes its place).
 */
function lineKeys(lines: LogLine[]): string[] {
  const seen = new Map<string, number>()
  return lines.map((l) => {
    let h = 0
    for (let i = 0; i < l.message.length; i++) h = (h * 31 + l.message.charCodeAt(i)) | 0
    const base = `${l.time}|${l.source}|${h}`
    const n = seen.get(base) ?? 0
    seen.set(base, n + 1)
    return n ? `${base}|${n}` : base
  })
}

function Line({ line }: { line: LogLine }) {
  const [open, setOpen] = useState(false)
  const style = levelStyle[line.level] ?? levelStyle['']!
  const extra = Object.entries(line.fields)
  return (
    <li className={cn('border-b border-divider last:border-b-0', open && 'bg-[#F3FAFC]')}>
      <button
        type="button"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
        disabled={extra.length === 0}
        className="flex w-full cursor-pointer flex-wrap gap-x-2.5 gap-y-0.5 border-0 bg-transparent px-4 py-2 text-left font-mono text-xs disabled:cursor-default"
      >
        <span className="w-[86px] shrink-0 text-muted-foreground">{formatClock(line.time)}</span>
        <span className={cn('w-12 shrink-0 font-semibold', style.text)}>{style.label}</span>
        <span className="w-[150px] shrink-0 truncate text-subtle" title={line.source}>
          {line.source || '—'}
        </span>
        <span className="min-w-[200px] flex-1 break-words whitespace-pre-wrap text-heading">{line.message}</span>
      </button>
      {open ? (
        <dl className="m-0 mx-4 mb-2.5 grid grid-cols-[auto_1fr] gap-x-4 rounded-lg border border-border bg-white px-3 py-2.5 font-mono text-xs sm:ml-[106px]">
          {extra.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-subtle">{k}</dt>
              <dd className="m-0 break-all text-foreground">{v}</dd>
            </div>
          ))}
        </dl>
      ) : null}
    </li>
  )
}

/** LogsQL that keeps a project's lines only; the user's query goes inside it. */
function scopedQuery(slug: string | undefined, query: string): string {
  if (!slug) return query
  const only = `project:"${slug.replaceAll('\\', '\\\\').replaceAll('"', '\\"')}"`
  return query ? `${only} AND (${query})` : only
}

export function LogsTab() {
  const slug = useProjectSlug()
  const [draft, setDraft] = useState('')
  const [query, setQuery] = useState('')
  const [minutes, setMinutes] = useState('60')
  const [hiddenSources, setHiddenSources] = useState<Set<string>>(new Set())
  const [hiddenLevels, setHiddenLevels] = useState<Set<string>>(new Set())

  // The filter lists come from an unfiltered count; unticking leaves the rest in the query.
  // On a project's page every query keeps to that project; the user can't type it away.
  const base: LogParams = { query: scopedQuery(slug, query), minutes: Number(minutes) }
  const overview = useLogHits(base)
  const sources = Object.entries(overview.data?.sources ?? {}).sort((a, b) => b[1] - a[1])
  const levels = LEVELS.map((l) => [l, overview.data?.level_counts[l] ?? 0] as [string, number]).filter(
    ([l, n]) => n > 0 || hiddenLevels.has(l),
  )
  const keep = (all: [string, number][], hidden: Set<string>) =>
    hidden.size ? all.map(([k]) => k).filter((k) => !hidden.has(k)).join(',') || '-' : undefined
  const params: LogParams = {
    ...base,
    sources: keep(sources, hiddenSources),
    levels: keep(levels, hiddenLevels),
  }
  const filtered = hiddenSources.size > 0 || hiddenLevels.size > 0
  const hits = useLogHits(params, filtered)
  const [live, setLive] = useState(true)
  const lines = useLogs({ ...params, limit: 300 }, true, live)
  const keys = lineKeys(lines.data ?? [])
  const shownHits = filtered ? hits.data : overview.data
  const error = overview.error ?? lines.error ?? hits.error

  const toggle = (set: Set<string>, update: (s: Set<string>) => void) => (key: string) => {
    const next = new Set(set)
    if (next.has(key)) next.delete(key)
    else next.add(key)
    update(next)
  }

  return (
    <>
      <form
        className="flex flex-wrap gap-2.5"
        onSubmit={(e) => {
          e.preventDefault()
          setQuery(draft.trim())
        }}
      >
        <label htmlFor="ol-q" className="sr-only">
          Log query (LogsQL)
        </label>
        {slug ? (
          <div className="flex min-w-0 flex-[1_1_420px]">
            <span
              title="Only this project's lines"
              className="flex shrink-0 items-center rounded-l-sm border border-r-0 border-input bg-muted px-3 font-mono text-[13px] text-subtle"
            >
              project:{slug} AND
            </span>
            <Input
              id="ol-q"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder='"timeout"'
              className="min-h-[42px] rounded-l-none font-mono text-[13px]"
            />
          </div>
        ) : (
          <Input
            id="ol-q"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder='project:sl AND "timeout"'
            className="min-h-[42px] flex-[1_1_420px] font-mono text-[13px]"
          />
        )}
        <Select aria-label="Time range" value={minutes} onValueChange={setMinutes} options={RANGES} className="min-w-44" />
        <Button type="submit" className="min-h-[42px]">
          Run
        </Button>
        <Button
          type="button"
          variant="secondary"
          className="min-h-[42px]"
          onClick={() => setLive(!live)}
        >
          {live ? 'Pause' : 'Resume live'}
        </Button>
      </form>
      <p role="status" className="-mt-2 m-0 text-[13px] text-muted-foreground">
        {live ? 'Live: new lines every 15 s.' : 'Paused: the list stays as it is while you read. Resume to see new lines.'}
      </p>

      {error ? (
        <Alert tone="danger">{errorMessage(error)}</Alert>
      ) : null}

      {shownHits ? <Volume hits={shownHits} /> : null}

      <div className="flex flex-wrap items-start gap-4">
        <Card aria-label="Filters" className="flex flex-[1_1_220px] flex-col gap-3.5 px-4 py-3.5 text-[13px]">
          <FilterList
            legend="Source"
            emptyLabel="(no source)"
            idPrefix="ol-src"
            counts={sources}
            hidden={hiddenSources}
            onToggle={toggle(hiddenSources, setHiddenSources)}
          />
          <FilterList
            legend="Level"
            emptyLabel="no level"
            idPrefix="ol-lvl"
            counts={levels}
            hidden={hiddenLevels}
            onToggle={toggle(hiddenLevels, setHiddenLevels)}
          />
          {hiddenLevels.size ? (
            <p className="m-0 text-xs text-muted-foreground">Lines without a level show only when every level is ticked.</p>
          ) : null}
          <p className="m-0 border-t border-divider pt-3 text-xs text-muted-foreground">
            Queries are LogsQL: words match the message, <span className="font-mono">field:value</span> matches a
            field, joined with AND, OR and NOT.
            {slug ? (
              <>
                {' '}
                Only this project's lines show: Floor adds <span className="font-mono">project:{slug}</span> to every
                query.
              </>
            ) : null}
          </p>
        </Card>

        <Card aria-label="Results" className="min-w-0 flex-[999_1_600px] overflow-hidden">
          {lines.isPending ? (
            <p className="m-0 p-5 text-muted-foreground">Loading logs…</p>
          ) : (lines.data ?? []).length === 0 ? (
            <p className="m-0 p-5 text-[13px] text-subtle">No lines match in this range.</p>
          ) : (
            <ol className="m-0 list-none p-0">
              {(lines.data ?? []).map((l, i) => (
                <Line key={keys[i]} line={l} />
              ))}
            </ol>
          )}
        </Card>
      </div>
    </>
  )
}
