import { ListFilterIcon } from 'lucide-react'
import { useState } from 'react'

import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { Skeleton, SkeletonRows } from '@/components/ui/skeleton'
import { errorMessage, type LogHits, type LogLine, type LogParams } from '@/lib/api'
import { useLogHits, useLogs } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatClock, formatTime } from '@/lib/utils'

const RANGES = [
  { value: '15', label: '15 m', words: '15 minutes' },
  { value: '60', label: '1 h', words: 'hour' },
  { value: '360', label: '6 h', words: '6 hours' },
  { value: '1440', label: '24 h', words: '24 hours' },
  { value: '10080', label: '7 d', words: '7 days' },
]

/** The most lines one look shows. */
const LIMIT = 300

const LEVELS = ['error', 'warn', 'info', 'debug'] as const

const levelStyle: Record<string, { color: string; text: string; label: string }> = {
  error: { color: 'var(--destructive)', text: 'text-destructive', label: 'ERROR' },
  warn: { color: 'var(--warning)', text: 'text-warning', label: 'WARN' },
  info: { color: 'var(--info)', text: 'text-accent-foreground', label: 'INFO' },
  debug: { color: 'var(--faint)', text: 'text-muted-foreground', label: 'DEBUG' },
  '': { color: 'var(--input)', text: 'text-muted-foreground', label: '—' },
}

function Volume({ hits }: { hits: LogHits }) {
  const n = hits.buckets.length
  const totals = hits.buckets.map((_, i) => Object.values(hits.levels).reduce((sum, row) => sum + (row[i] ?? 0), 0))
  const peak = Math.max(1, ...totals)
  const order = ['debug', '', 'info', 'warn', 'error'].filter((l) => hits.levels[l])
  const ticks = [0, 0.25, 0.5, 0.75].map((f) => hits.buckets[Math.floor(f * (n - 1))])
  const label = (t: number | undefined) => (t ? formatTime(new Date(t * 1000).toISOString()) : '')
  const per = hits.step_secs >= 3600 ? `${Math.round(hits.step_secs / 3600)} h` : `${Math.max(1, Math.round(hits.step_secs / 60))} min`
  const errors = hits.level_counts.error ?? 0
  const warns = hits.level_counts.warn ?? 0
  return (
    <section aria-label="Log volume" className="border-b border-divider px-4 pt-4 pb-3">
      <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="m-0 text-[14px] font-medium text-heading">Lines per {per === '1 min' ? 'minute' : per}</h2>
        <span className="text-[13.5px] text-muted-foreground tabular-nums">
          {hits.total.toLocaleString('en-GB')} line{hits.total === 1 ? '' : 's'} · {errors} error{errors === 1 ? '' : 's'} · {warns} warning{warns === 1 ? '' : 's'}
        </span>
      </div>
      <div
        role="img"
        aria-label={`${hits.total} lines over ${n} intervals of ${per}`}
        className="flex h-[76px] items-end gap-[3px]"
      >
        {hits.buckets.map((t, i) => (
          <div key={t} className="flex h-full flex-1 flex-col-reverse">
            {order.map((l) => {
              const v = hits.levels[l]?.[i] ?? 0
              return v ? (
                <div
                  key={l}
                  className="first:rounded-b-[2px] last:rounded-t-[2px]"
                  style={{ height: `${Math.max(2, (v / peak) * 100)}%`, background: l === 'info' || l === '' || l === 'debug' ? 'var(--chart-muted, color-mix(in oklab, var(--ink) 18%, transparent))' : levelStyle[l]?.color }}
                />
              ) : null
            })}
          </div>
        ))}
      </div>
      <div className="mt-1.5 flex justify-between text-[12.5px] text-faint tabular-nums">
        {ticks.map((t, i) => (
          <span key={i}>{label(t)}</span>
        ))}
        <span>Now</span>
      </div>
    </section>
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

function Line({ line, onFilter }: { line: LogLine; onFilter: (q: string) => void }) {
  const [open, setOpen] = useState(false)
  const style = levelStyle[line.level] ?? levelStyle['']!
  const extra = Object.entries(line.fields)
  const request = line.fields.request_id ?? line.fields['x-request-id']
  return (
    <li className={cn('border-b border-divider last:border-b-0', open && 'bg-active')}>
      <button
        type="button"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
        disabled={extra.length === 0}
        className="grid w-full cursor-pointer grid-cols-[96px_56px_minmax(0,128px)_1fr] items-baseline gap-x-4 gap-y-1 border-0 bg-transparent px-4 py-2 text-left font-mono text-[12.5px] hover:bg-active disabled:cursor-default max-sm:grid-cols-[auto_auto_1fr] max-sm:gap-x-3 max-sm:py-2.5"
      >
        <span className="text-muted-foreground tabular-nums">{formatClock(line.time)}</span>
        <span className={cn('font-medium', style.text)}>{style.label}</span>
        <span className="truncate text-subtle max-sm:text-right" title={line.source}>
          {line.source || '—'}
        </span>
        <span className="min-w-0 break-words whitespace-pre-wrap text-heading max-sm:col-span-3">{line.message}</span>
      </button>
      {open ? (
        <div className="flex flex-col gap-3 px-4 pb-3.5 sm:pl-[136px]">
          <dl className="m-0 grid grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-x-6 gap-y-1.5 font-mono text-[12.5px]">
            {extra.map(([k, v]) => (
              <div key={k} className="flex min-w-0 gap-3">
                <dt className="w-[96px] shrink-0 truncate text-faint">{k}</dt>
                <dd className="m-0 min-w-0 break-all text-foreground">{v}</dd>
              </div>
            ))}
          </dl>
          <div className="flex flex-wrap gap-2">
            {request ? (
              <Button size="sm" variant="secondary" onClick={() => onFilter(`request_id:${request}`)}>
                <ListFilterIcon aria-hidden="true" />
                Lines from this request
              </Button>
            ) : null}
            {line.source ? (
              <Button size="sm" variant="ghost" onClick={() => onFilter(`source:${line.source}`)}>
                Only {line.source}
              </Button>
            ) : null}
            <Button size="sm" variant="ghost" onClick={() => void navigator.clipboard.writeText(`${line.time} ${style.label} ${line.source} ${line.message}`)}>
              Copy line
            </Button>
          </div>
        </div>
      ) : null}
    </li>
  )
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
  const base: LogParams = { query, project: slug, minutes: Number(minutes) }
  const [live, setLive] = useState(true)
  const overview = useLogHits(base, true, live)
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
  const hits = useLogHits(params, filtered, live)
  const lines = useLogs({ ...params, limit: LIMIT }, true, live)
  const keys = lineKeys(lines.data ?? [])
  const shownHits = filtered ? hits.data : overview.data
  const error = overview.error ?? lines.error ?? hits.error

  const toggle = (set: Set<string>, update: (s: Set<string>) => void) => (key: string) => {
    const next = new Set(set)
    if (next.has(key)) next.delete(key)
    else next.add(key)
    update(next)
  }

  function filterBy(q: string) {
    setDraft(q)
    setQuery(q)
  }
  const range = RANGES.find((r) => r.value === minutes)
  // An hour with nothing in it offers a day, a day a week.
  const longer = RANGES.find((r) => Number(r.value) >= Math.max(1440, Number(minutes) * 2))
  const narrowed = query !== '' || filtered
  const onlySource = sources.length && hiddenSources.size === sources.length - 1 ? sources.find(([k]) => !hiddenSources.has(k))?.[0] : undefined

  return (
    <Card className="gap-0 overflow-hidden p-0">
      <div className="flex flex-col gap-3 border-b border-divider px-4 py-3.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <form
            className="flex min-w-0 flex-[1_1_360px]"
            onSubmit={(e) => {
              e.preventDefault()
              setQuery(draft.trim())
            }}
          >
            <SearchInput
              mono
              aria-label="Search lines"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onBlur={() => setQuery(draft.trim())}
              placeholder={slug ? 'route:/api/zones level:error' : 'project:sl "timed out"'}
              className="flex-1 sm:max-w-none"
            />
          </form>
          <div role="group" aria-label="Levels" className="flex flex-wrap gap-1.5">
            {LEVELS.map((l) => {
              const on = !hiddenLevels.has(l)
              const n = overview.data?.level_counts[l] ?? 0
              return (
                <button
                  key={l}
                  type="button"
                  aria-pressed={on}
                  onClick={() => toggle(hiddenLevels, setHiddenLevels)(l)}
                  className={cn(
                    'flex h-8 cursor-pointer items-center gap-1.5 rounded-full border px-3 font-mono text-[11.5px] tracking-wide transition-colors',
                    on ? 'border-border bg-inner text-foreground' : 'border-dashed border-border bg-transparent text-faint line-through',
                  )}
                >
                  <span className={on ? levelStyle[l]?.text : ''}>{levelStyle[l]?.label}</span>
                  {n ? <span className="text-muted-foreground tabular-nums">{n.toLocaleString('en-GB')}</span> : null}
                </button>
              )
            })}
          </div>
          <Select
            pill
            aria-label="Source"
            value={onlySource ?? 'all'}
            onValueChange={(v) => setHiddenSources(v === 'all' ? new Set() : new Set(sources.map(([k]) => k).filter((k) => k !== v)))}
            options={[{ value: 'all', label: 'Every source' }, ...sources.map(([k, n]) => ({ value: k, label: `${k || '(no source)'} · ${n.toLocaleString('en-GB')}` }))]}
            className="min-w-36"
          />
        </div>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <ToggleGroup type="single" variant="segment" size="sm" value={minutes} onValueChange={(v) => v && setMinutes(v)} aria-label="Time range">
            {RANGES.map((r) => (
              <ToggleGroupItem key={r.value} value={r.value}>
                {r.label}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
          <label className="flex cursor-pointer items-center gap-2.5 text-[14px] text-foreground">
            <Switch checked={live} onCheckedChange={(v) => setLive(v === true)} aria-label="Live" />
            {live ? 'Live' : 'Paused'}
            <span className="text-[13px] text-muted-foreground max-sm:hidden">{live ? 'New lines every 15 s' : 'The list holds still'}</span>
          </label>
        </div>
      </div>

      {error ? (
        <div className="border-b border-divider px-4 py-3">
          <Alert tone="danger">{errorMessage(error)}</Alert>
        </div>
      ) : null}

      {error && !shownHits ? null : !shownHits || lines.isPending ? (
        <>
          <div className="px-4 pt-4 pb-3">
            <Skeleton className="mb-3 h-4 w-32" />
            <Skeleton className="h-[76px] w-full" />
          </div>
          <SkeletonRows />
        </>
      ) : (lines.data ?? []).length === 0 ? (
        <div className="flex flex-col items-start gap-3 px-4 py-6">
          <p className="m-0 text-[14px] text-foreground">
            {narrowed ? 'No line matches' : 'Nothing was written'} in the last {range?.words ?? 'while'}.
            {hiddenLevels.size ? ' Lines without a level show only when every level is on.' : ''}
          </p>
          <div className="flex flex-wrap gap-2">
            {narrowed ? (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => {
                  filterBy('')
                  setHiddenLevels(new Set())
                  setHiddenSources(new Set())
                }}
              >
                Clear the filters
              </Button>
            ) : null}
            {longer ? (
              <Button size="sm" variant="secondary" onClick={() => setMinutes(longer.value)}>
                Look back {longer.words}
              </Button>
            ) : null}
          </div>
        </div>
      ) : (
        <>
          <Volume hits={shownHits} />
          <div className="grid grid-cols-[96px_56px_minmax(0,128px)_1fr] gap-x-4 border-b border-divider px-4 py-2 text-[12.5px] text-muted-foreground max-sm:hidden">
            <span>Time</span>
            <span>Level</span>
            <span>Source</span>
            <span>Line</span>
          </div>
          <ol className="m-0 list-none p-0">
            {(lines.data ?? []).map((l, i) => (
              <Line key={keys[i]} line={l} onFilter={filterBy} />
            ))}
          </ol>
          {(lines.data ?? []).length >= LIMIT ? (
            <p className="m-0 border-t border-divider px-4 py-3 text-[13px] text-muted-foreground">
              The newest {LIMIT} lines of {shownHits.total.toLocaleString('en-GB')}. Search, or pick a shorter time, to see the others.
            </p>
          ) : null}
        </>
      )}
      <p className="m-0 border-t border-divider px-4 py-3 text-[13px] text-muted-foreground">
        Words and <span className="font-mono">"phrases"</span> match the line; <span className="font-mono">field:value</span> matches a field (
        <span className="font-mono">value*</span> its start); <span className="font-mono">-term</span> leaves lines out.
        {slug ? <> Only this project's lines show: what its backend, apps and devices write, and what Floor writes about them.</> : null}
      </p>
    </Card>
  )
}
