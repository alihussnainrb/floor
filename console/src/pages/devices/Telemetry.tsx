import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ChartLineIcon, CheckIcon, CopyIcon, InfoIcon, PlusIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'

import { SERIES_COLORS, TimeChart, type TimeSeries } from '@/components/charts/TimeChart'
import { withUnit } from '@/components/devices/typeText'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError, LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { buttonVariants } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { PageSkeleton, Skeleton } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  type Aggregate,
  type TelemetryCatalog,
  type TelemetryQuery,
  type TelemetryResult,
  type TelemetryRetention,
  api,
  errorMessage,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { cn } from '@/lib/utils'

type Range = NonNullable<TelemetryQuery['range']>
const RANGES: { value: Range; label: string; words: string }[] = [
  { value: '1h', label: '1 h', words: 'last hour' },
  { value: '24h', label: '24 h', words: 'last 24 hours' },
  { value: '7d', label: '7 d', words: 'last 7 days' },
  { value: '30d', label: '30 d', words: 'last 30 days' },
]
const AGGS: { value: Aggregate; label: string; words: string }[] = [
  { value: 'avg', label: 'avg', words: 'Average' },
  { value: 'min', label: 'min', words: 'Lowest' },
  { value: 'max', label: 'max', words: 'Highest' },
  { value: 'sum', label: 'sum', words: 'Total' },
  { value: 'count', label: 'count', words: 'Readings of' },
]

function groupWord(g: string) {
  if (g === 'type') return 'type'
  if (g === 'device') return 'device'
  if (g.startsWith('label:')) return g.slice(6)
  return ''
}

function pct(v: number) {
  const n = Math.round(v * 100)
  return `${n > 0 ? '+' : n < 0 ? '−' : ''}${Math.abs(n)}%`
}

/** The query, kept in the address so a view can be shared or turned into a rule. */
function useTelemetryParams(catalog: TelemetryCatalog | undefined) {
  const [params, setParams] = useSearchParams()
  // A switch's average over the fleet says little, so the first number with a unit opens the page.
  const field =
    params.get('field') ?? (catalog?.fields.find((f) => f.unit) ?? catalog?.fields[0])?.name ?? ''
  const agg = (params.get('agg') as Aggregate | null) ?? 'avg'
  const group = params.get('group') ?? ''
  const kind = params.get('type') ?? ''
  const range = (params.get('range') as Range | null) ?? '24h'
  const labels: Record<string, string> = {}
  for (const [k, v] of params) if (k.startsWith('l.')) labels[k.slice(2)] = v
  function set(patch: Record<string, string | null>) {
    const next = new URLSearchParams(params)
    for (const [k, v] of Object.entries(patch)) {
      if (v == null || v === '') next.delete(k)
      else next.set(k, v)
    }
    setParams(next, { replace: true })
  }
  return { field, agg, group, kind, range, labels, set }
}

function SqlCard({ sql }: { sql: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Card aria-labelledby="tl-sql">
      <CardHeader>
        <CardTitle id="tl-sql">The same query as SQL</CardTitle>
        <button
          type="button"
          aria-label="Copy the SQL"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(sql)
              setCopied(true)
              setTimeout(() => setCopied(false), 2000)
            } catch {
              // clipboard blocked
            }
          }}
          className="flex size-7 cursor-pointer items-center justify-center rounded-md bg-card text-muted-foreground hover:text-heading"
        >
          {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
        </button>
      </CardHeader>
      <div className="flex flex-col gap-2 rounded-xl bg-card p-3">
        <ScrollArea className="rounded-lg bg-inner [&>[data-slot=scroll-area-viewport]]:max-h-[320px]">
          <pre className="m-0 p-3 font-mono text-[12.5px] leading-[1.55] [overflow-wrap:anywhere] whitespace-pre-wrap text-heading">
            {sql}
          </pre>
        </ScrollArea>
        <p className="m-0 text-[13px] text-muted-foreground">
          Runs against Floor's telemetry tables, limited to this project's devices.
        </p>
      </div>
    </Card>
  )
}

const RAW = [7, 14, 30, 60, 90]
const ROLLUP = [30, 90, 365, 730, 1825]
const HOURLY = [365, 730, 1825, 3650]
function days(n: number) {
  if (n % 365 === 0) return n === 365 ? '1 year' : `${n / 365} years`
  return `${n} days`
}

function RetentionCard() {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const key = ['projects', slug, 'telemetry', 'retention']
  const r = useQuery({ queryKey: key, queryFn: () => api.telemetryRetention(slug) })
  const save = useMutation({
    mutationFn: (body: TelemetryRetention) => api.setTelemetryRetention(slug, body),
    onSuccess: (d) => qc.setQueryData(key, d),
    meta: { success: 'Saved; applies at tonight’s compaction' },
  })
  const v = r.data
  const rows: { label: string; hint: string; value: string; options: { value: string; label: string }[]; set: (s: string) => TelemetryRetention }[] = v
    ? [
        {
          label: 'Raw readings',
          hint: 'Every report as the device sent it',
          value: String(v.raw_days),
          options: [...new Set([...RAW, v.raw_days])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: days(n) })),
          set: (s) => ({ ...v, raw_days: Number(s) }),
        },
        {
          label: '5-minute rollups',
          hint: 'avg, min, max and count per device',
          value: String(v.rollup_days),
          options: [...new Set([...ROLLUP, v.rollup_days])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: days(n) })),
          set: (s) => ({ ...v, rollup_days: Number(s) }),
        },
        {
          label: 'Hourly rollups',
          hint: 'The same, per hour',
          value: v.hourly_days == null ? '' : String(v.hourly_days),
          options: [
            ...[...new Set([...HOURLY, ...(v.hourly_days ? [v.hourly_days] : [])])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: days(n) })),
            { value: '', label: 'Forever' },
          ],
          set: (s) => ({ ...v, hourly_days: s === '' ? null : Number(s) }),
        },
      ]
    : []
  return (
    <section aria-labelledby="tl-keep" className="flex flex-col">
      <h2 id="tl-keep" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
        How long telemetry is kept
      </h2>
      {r.isLoadingError ? (
        <p className="m-0 text-muted-foreground">Couldn&apos;t load it.</p>
      ) : !v ? (
        <Skeleton className="my-2 h-3 w-40" />
      ) : (
        <>
          {rows.map((row) => (
            <div
              key={row.label}
              className="flex min-h-10 items-center justify-between gap-3"
              // Saves as soon as it is picked, and a shorter time deletes older data: the assistant asks first.
              data-agent-confirm={`Changes how long ${row.label.toLowerCase()} is kept; a shorter time deletes older data`}
            >
              <span className="text-muted-foreground" title={row.hint}>
                {row.label}
              </span>
              <Select
                aria-label={`Keep ${row.label.toLowerCase()} for`}
                value={row.value}
                options={row.options}
                disabled={save.isPending}
                onValueChange={(s) => save.mutate(row.set(s))}
                className="h-8 min-w-[110px]"
              />
            </div>
          ))}
          {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
          <p className="m-0 mt-2 text-[13px] text-muted-foreground">
            Raw readings are every report as the device sent it. Rollups keep avg, min, max and count per device. Changes apply at the nightly compaction, 03:00 UTC; a shorter time deletes older data then.
          </p>
        </>
      )}
    </section>
  )
}

function Headline(result: TelemetryResult | undefined, groupBy: string) {
  if (!result) return null
  const off = result.groups
    .filter((g) => g.vs_usual != null && Math.abs(g.vs_usual) >= 0.03)
    .sort((a, b) => Math.abs(b.vs_usual!) - Math.abs(a.vs_usual!))
  if (off.length === 0) {
    const compared = result.groups.some((g) => g.vs_usual != null)
    return compared ? `${groupBy ? 'Every group is' : 'The fleet is'} within 3% of its usual for this stretch.` : null
  }
  const [g] = off
  const word = groupBy ? '' : 'The fleet '
  const rest = result.groups.length - off.length
  return `${word}${g!.key === 'all' ? '' : g!.key} ran ${pct(Math.abs(g!.vs_usual!)).slice(1)} ${g!.vs_usual! > 0 ? 'above' : 'below'} its usual over this range.${rest > 0 ? ` The other ${rest === 1 ? 'one was' : `${rest} were`} within 3%.` : ''}`
}

/** One field across devices, over time, grouped as you choose. */
export function Telemetry() {
  const slug = useProjectSlug() ?? ''
  const catalog = useQuery({ queryKey: ['projects', slug, 'telemetry', 'catalog'], queryFn: () => api.telemetryCatalog(slug) })
  const p = useTelemetryParams(catalog.data)
  const [addingFilter, setAddingFilter] = useState(false)
  const [filterKey, setFilterKey] = useState('')
  const [filterValue, setFilterValue] = useState('')
  const query: TelemetryQuery = {
    field: p.field,
    agg: p.agg,
    group_by: p.group || undefined,
    type: p.kind || undefined,
    labels: p.labels,
    range: p.range,
    compare_usual: p.range === '1h' || p.range === '24h',
  }
  const result = useQuery({
    queryKey: ['projects', slug, 'telemetry', 'query', query],
    queryFn: () => api.telemetryQuery(slug, query),
    enabled: !!p.field,
    refetchInterval: 60_000,
    placeholderData: (prev) => prev,
  })
  const r = result.data
  const field = catalog.data?.fields.find((f) => f.name === p.field)
  const unit = r?.unit ?? field?.unit
  const rangeWords = RANGES.find((x) => x.value === p.range)?.words ?? p.range
  const aggWords = AGGS.find((a) => a.value === p.agg)?.words ?? p.agg
  const gw = groupWord(p.group)
  const groupHead = gw ? gw[0]!.toUpperCase() + gw.slice(1) : 'Fleet'

  const series: TimeSeries[] = []
  r?.groups.forEach((g, i) => {
    const color = SERIES_COLORS[i % SERIES_COLORS.length]!
    const label = g.key === 'all' ? 'All devices' : g.key
    series.push({ key: g.key, label: `${label} ${g.now.avg != null ? withUnit(g.now.avg, unit) : ''}`.trim(), color, points: g.points })
  })
  // The usual of the group furthest from it, dashed in its colour.
  const furthest = r?.groups
    .map((g, i) => ({ g, i }))
    .filter(({ g }) => g.usual?.length && g.vs_usual != null)
    .sort((a, b) => Math.abs(b.g.vs_usual!) - Math.abs(a.g.vs_usual!))[0]
  if (furthest) {
    series.push({
      key: `${furthest.g.key}-usual`,
      label: `${furthest.g.key === 'all' ? 'All devices' : furthest.g.key}, usual`,
      color: SERIES_COLORS[furthest.i % SERIES_COLORS.length]!,
      points: furthest.g.usual!,
      dashed: true,
    })
  }
  const headline = Headline(r, p.group)
  const ruleLink = `${paths.rules(slug)}?new=1&field=${encodeURIComponent(p.field)}${p.kind ? `&type=${encodeURIComponent(p.kind)}` : ''}`

  if (catalog.isPending) return <PageSkeleton />
  if (catalog.isLoadingError) return <LoadErrorPage title="Telemetry" error={catalog.error} what="the readings" />
  if (catalog.data && catalog.data.fields.length === 0) {
    return (
      <div className="flex flex-col gap-5">
        <PageHeader title="Telemetry" description="What devices report, over time." />
        <EmptyState
          icon={ChartLineIcon}
          title="Nothing to chart yet"
          action={
            <Link to={paths.types(slug)} className={buttonVariants() + ' no-underline'}>
              Go to Types
            </Link>
          }
        >
          Telemetry is read through device types. Write a type with telemetry fields, then devices publish them as JSON on{' '}
          <span className="font-mono text-[13px]">{slug}/&lt;device&gt;/telemetry</span>.
        </EmptyState>
      </div>
    )
  }

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="Telemetry"
        description="What devices report, over time."
        actions={
          p.field ? (
            <Link to={ruleLink} className={buttonVariants({ variant: 'secondary' }) + ' no-underline'}>
              Make a rule
            </Link>
          ) : null
        }
      />

      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
      <Card className="gap-0 p-0">
      <div className="flex flex-wrap items-end gap-3 border-b border-divider p-4">
        <label className="flex flex-col gap-1 text-[13px] text-muted-foreground">
          Metric
          <Select
            aria-label="Metric"
            value={p.field}
            className="min-w-[150px] font-mono"
            options={(catalog.data?.fields ?? []).map((f) => ({ value: f.name, label: f.name }))}
            onValueChange={(v) => p.set({ field: v })}
          />
        </label>
        <label className="flex flex-col gap-1 text-[13px] text-muted-foreground">
          Aggregate
          <Select aria-label="Aggregate" value={p.agg} options={AGGS} onValueChange={(v) => p.set({ agg: v })} />
        </label>
        <label className="flex flex-col gap-1 text-[13px] text-muted-foreground">
          Group by
          <Select
            aria-label="Group by"
            value={p.group}
            options={[
              { value: '', label: 'Nothing' },
              { value: 'type', label: 'Type' },
              { value: 'device', label: 'Device' },
              ...(catalog.data?.label_keys ?? []).map((k) => ({ value: `label:${k}`, label: k[0]!.toUpperCase() + k.slice(1) })),
            ]}
            onValueChange={(v) => p.set({ group: v })}
          />
        </label>
        <div className="flex flex-col gap-1 text-[13px] text-muted-foreground">
          Filter
          <div className="flex flex-wrap items-center gap-2">
            <Select
              aria-label="Type"
              value={p.kind}
              options={[
                { value: '', label: 'Every type' },
                ...(catalog.data?.types ?? [])
                  .filter((t) => !field || field.types.includes(t.slug))
                  .map((t) => ({ value: t.slug, label: t.name })),
              ]}
              onValueChange={(v) => p.set({ type: v })}
            />
            {Object.entries(p.labels).map(([k, v]) => (
              <span key={k} className="flex items-center gap-1 rounded-full border border-border bg-muted py-1 pr-1 pl-3 text-[13px] text-heading">
                {k} = {v}
                <button
                  type="button"
                  aria-label={`Remove the filter ${k} = ${v}`}
                  onClick={() => p.set({ [`l.${k}`]: null })}
                  className="flex size-5 cursor-pointer items-center justify-center rounded-full hover:bg-card"
                >
                  <XIcon className="size-3" aria-hidden="true" />
                </button>
              </span>
            ))}
            {addingFilter ? (
              <form
                className="flex flex-wrap items-center gap-2"
                onSubmit={(e) => {
                  e.preventDefault()
                  if (filterKey && filterValue.trim()) {
                    p.set({ [`l.${filterKey}`]: filterValue.trim() })
                    setAddingFilter(false)
                    setFilterValue('')
                  }
                }}
              >
                <Select
                  aria-label="Label"
                  value={filterKey}
                  placeholder="Label"
                  options={(catalog.data?.label_keys ?? []).map((k) => ({ value: k, label: k }))}
                  onValueChange={setFilterKey}
                />
                <Input
                  aria-label="Value"
                  value={filterValue}
                  onChange={(e) => setFilterValue(e.target.value)}
                  placeholder="Value"
                  className="w-[140px]"
                />
                <button type="submit" className={buttonVariants({ size: 'sm' })}>
                  Add
                </button>
                <button type="button" className={buttonVariants({ size: 'sm', variant: 'secondary' })} onClick={() => setAddingFilter(false)}>
                  Cancel
                </button>
              </form>
            ) : catalog.data?.label_keys.length ? (
              <button
                type="button"
                onClick={() => {
                  setFilterKey(catalog.data!.label_keys[0]!)
                  setAddingFilter(true)
                }}
                className="flex cursor-pointer items-center gap-1 text-[14px] text-heading hover:underline"
              >
                <PlusIcon className="size-3.5" aria-hidden="true" />
                Add filter
              </button>
            ) : null}
          </div>
        </div>
      </div>

      {result.isLoadingError ? <LoadError error={result.error} what="the chart" className="border-b border-divider" /> : null}

        <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-3 px-4 pt-4">
          <div className="flex min-w-0 flex-col gap-0.5">
            <h2 id="tl-chart" className="m-0 text-[15px] font-medium text-heading">
              {aggWords} <span className="font-mono">{p.field}</span>
              {gw ? ` by ${gw}` : ''}, {rangeWords}
            </h2>
            {headline ? <span className="text-[13px] text-muted-foreground">{headline}</span> : null}
          </div>
          <div role="radiogroup" aria-label="Range" className="flex rounded-full bg-muted p-1">
            {RANGES.map((x) => (
              <button
                key={x.value}
                type="button"
                role="radio"
                aria-checked={p.range === x.value}
                onClick={() => p.set({ range: x.value })}
                className={cn(
                  'cursor-pointer rounded-full px-3 py-1 text-[13px]',
                  p.range === x.value ? 'bg-card font-medium text-heading shadow-sm' : 'text-muted-foreground hover:text-heading',
                )}
              >
                {x.label}
              </button>
            ))}
          </div>
        </div>
        <div className="flex flex-col gap-2 p-4 pt-2">
          {r ? (
            <TimeChart
              series={series}
              from={Date.parse(r.from) / 1000}
              to={Date.parse(r.to) / 1000}
              unit={unit}
              label={`${p.field}, ${p.agg} per device${gw ? ` by ${gw}` : ''}, ${rangeWords}`}
            />
          ) : (
            <div className="h-[260px]">{result.isLoadingError ? null : <Skeleton className="h-full w-full rounded-lg" />}</div>
          )}
          {r ? (
            <p className="m-0 flex items-center gap-1.5 text-[13px] text-muted-foreground">
              <InfoIcon className="size-3.5" aria-hidden="true" />
              From {r.tier === 'raw' ? 'raw readings' : r.tier === '5m' ? '5-minute rollups' : 'hourly rollups'}, one point per{' '}
              {r.bucket_secs >= 3600 ? `${r.bucket_secs / 3600} h` : `${r.bucket_secs / 60} min`} · took {r.took_ms} ms
            </p>
          ) : null}
        </div>
      </Card>

      {r && r.groups.length ? (
        <Card aria-labelledby="tl-latest">
          <CardHeader>
            <CardTitle id="tl-latest">Latest values</CardTitle>
            <span className="text-[13px] text-muted-foreground">Last report from each device, averaged</span>
          </CardHeader>
          <div className="rounded-xl bg-card">
            <Table stackBelow={720}>
              <TableHeader>
                <TableRow>
                  <TableHead>{groupHead}</TableHead>
                  <TableHead>Reporting</TableHead>
                  <TableHead>Avg now</TableHead>
                  <TableHead>Lowest</TableHead>
                  <TableHead>Highest</TableHead>
                  {query.compare_usual ? <TableHead>This range vs usual</TableHead> : null}
                </TableRow>
              </TableHeader>
              <TableBody>
                {r.groups.map((g, i) => (
                  <TableRow key={g.key}>
                    <TableCell>
                      <span className="flex items-center gap-2 font-medium text-heading">
                        <span className="size-2.5 rounded-sm" style={{ background: SERIES_COLORS[i % SERIES_COLORS.length] }} aria-hidden="true" />
                        {g.key === 'all' ? 'All devices' : g.key}
                      </span>
                    </TableCell>
                    <TableCell>
                      {g.now.reporting} of {g.now.devices}
                    </TableCell>
                    <TableCell className="font-medium text-heading">{g.now.avg != null ? withUnit(g.now.avg, unit) : '—'}</TableCell>
                    <TableCell>
                      {g.now.min != null ? withUnit(g.now.min, unit) : '—'}
                      {g.now.min_device && g.now.devices > 1 ? <span className="font-mono text-[12.5px] text-muted-foreground"> · {g.now.min_device}</span> : null}
                    </TableCell>
                    <TableCell>
                      {g.now.max != null ? withUnit(g.now.max, unit) : '—'}
                      {g.now.max_device && g.now.devices > 1 ? <span className="font-mono text-[12.5px] text-muted-foreground"> · {g.now.max_device}</span> : null}
                    </TableCell>
                    {query.compare_usual ? (
                      <TableCell className={cn(g.vs_usual != null && Math.abs(g.vs_usual) >= 0.03 && 'font-medium text-warning')}>
                        {g.vs_usual == null ? 'No history yet' : Math.abs(g.vs_usual) < 0.01 ? 'Same as usual' : pct(g.vs_usual)}
                      </TableCell>
                    ) : null}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        </Card>
      ) : null}

      {r ? <SqlCard sql={r.sql} /> : null}
      </div>
      <aside aria-label="About telemetry" className="rail">
        <RetentionCard />
      </aside>
      </div>
    </div>
  )
}
