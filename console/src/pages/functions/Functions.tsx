import { BookOpenIcon, CheckIcon, CirclePauseIcon, CodeIcon, CopyIcon, ListChecksIcon, RocketIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'

import { Callout } from '@/components/billing/parts'
import { shortSha } from '@/components/deploys/shared'
import { callClock, CallName, CallOutcome, formatMs, KINDS, Sparkline } from '@/components/functions/parts'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError, LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { FunctionCall, FunctionCalls, FunctionsDay, FunctionsStatus } from '@/lib/api'
import { useDebounced } from '@/lib/debounce'
import { FLOOR_DOCS } from '@/lib/floor'
import { paths } from '@/lib/paths'
import { useFunctionCalls, useFunctions } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatDuration, plural, whenIn } from '@/lib/utils'

const PAGE = 25
const DOCS = `${FLOOR_DOCS}/build/functions`

const count = (n: number) => n.toLocaleString('en-GB')
/** Megabyte-seconds as gigabyte-hours. */
const gbHours = (mbS: number) => {
  const v = mbS / 1024 / 3600
  return v === 0 ? '0' : v < 0.1 ? '< 0.1' : v < 100 ? v.toFixed(1) : count(Math.round(v))
}

/** The last seven UTC days, oldest first, with the ones nothing ran on. */
function week(usage: FunctionsDay[]): FunctionsDay[] {
  const now = Date.now()
  return Array.from({ length: 7 }, (_, i) => {
    const day = new Date(now - (6 - i) * 86_400_000).toISOString().slice(0, 10)
    return usage.find((u) => u.day === day) ?? { day, calls: 0, starts: 0, cpu_ms: 0, memory_mb_s: 0 }
  })
}

function Today({ days }: { days: FunctionsDay[] }) {
  const today = days[days.length - 1]
  return (
    <Stats label="Today" className="@max-[600px]/pane:hidden">
      <Stat
        label="Calls today"
        value={count(today.calls)}
        chart={<Sparkline values={days.map((d) => d.calls)} className="text-chart-1" />}
        foot="requests and events"
      />
      <Stat
        label="Starts today"
        value={count(today.starts)}
        chart={<Sparkline values={days.map((d) => d.starts)} className="text-chart-2" />}
        foot="instances started"
      />
      <Stat
        label="Processor time"
        value={formatMs(today.cpu_ms)}
        chart={<Sparkline values={days.map((d) => d.cpu_ms)} className="text-chart-3" />}
        foot="starts included"
      />
      <Stat
        label="Memory"
        value={gbHours(today.memory_mb_s)}
        unit="GB-hours"
        chart={<Sparkline values={days.map((d) => d.memory_mb_s)} className="text-chart-4" />}
        foot="held by instances"
      />
    </Stats>
  )
}

/** Why calls don't get through, when they don't. */
function HeldBack({ s, slug }: { s: FunctionsStatus; slug: string }) {
  if (s.held_back === 'stopped')
    return (
      <Callout
        tone="warning"
        icon={CirclePauseIcon}
        title="Calls are paused"
        action={
          <Button size="sm" variant="secondary" asChild>
            <Link to={paths.usage} className="no-underline">
              Usage
            </Link>
          </Button>
        }
      >
        The team is at the most calls its plan allows. Requests get 503, jobs wait, and messages from devices aren't handled.
      </Callout>
    )
  if (s.held_back === 'slowed')
    return (
      <Callout
        tone="warning"
        icon={CirclePauseIcon}
        title="Calls are slowed"
        action={
          <Button size="sm" variant="secondary" asChild>
            <Link to={paths.usage} className="no-underline">
              Spend limit
            </Link>
          </Button>
        }
      >
        The team is past its spend limit, so a few calls a second go through. Requests over that get 429, and events wait. Raise the limit
        to go on.
      </Callout>
    )
  if (s.events?.not_running && s.live)
    return (
      <Callout
        tone="danger"
        title="No instance starts"
        action={
          <Button size="sm" variant="secondary" asChild>
            <Link to={paths.deploy(slug, s.live.deployment)} className="no-underline">
              Its deploy
            </Link>
          </Button>
        }
      >
        {s.events.not_running}
      </Callout>
    )
  return null
}

/** A request someone can make right away: one that needs no sign-in if there is one. */
function firstCurl(live: NonNullable<FunctionsStatus['live']>) {
  if (!live.url) return null
  const under = new URL(live.url).pathname.replace(/\/$/, '')
  const plain = live.routes.filter((r) => r.method === 'GET' && !/[{:*]/.test(r.path) && r.path.startsWith(under))
  const open = plain.find((r) => r.access.public)
  const route = open ?? plain[0]
  if (!route) return null
  const url = new URL(route.path, live.url).href
  return { path: route.path, text: open ? `curl ${url}` : `curl -H "Authorization: Bearer $TOKEN" ${url}` }
}

function CopyCurl({ path, text }: { path: string; text: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="secondary"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 2000)
        } catch {
          // clipboard blocked
        }
      }}
    >
      {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
      {copied ? 'Copied' : `Copy curl for ${path}`}
    </Button>
  )
}

function NoCalls({ live }: { live: NonNullable<FunctionsStatus['live']> }) {
  const curl = firstCurl(live)
  return (
    <EmptyState icon={ListChecksIcon} title="No calls yet" action={curl ? <CopyCurl {...curl} /> : null}>
      <span className="font-mono text-[13px]">{shortSha(live.commit_sha) || live.target}</span> is live.{' '}
      {live.url && live.routes.length ? (
        <>
          Each request to <span className="[overflow-wrap:anywhere]">{live.url.replace(/^https?:\/\//, '')}</span> and each event it handles shows
          here as it happens.
        </>
      ) : (
        'Each event it handles shows here as it happens.'
      )}
    </EmptyState>
  )
}

/** The table's rows while they load, in their places. */
function LoadingRows() {
  return (
    <div role="status">
      <span className="sr-only">Loading</span>
      {Array.from({ length: 8 }, (_, i) => (
        <div key={i} aria-hidden="true" className="flex h-[45px] items-center gap-5 border-divider px-4 [&:not(:last-child)]:border-b">
          <Skeleton className="h-3 w-22 @max-[600px]/pane:hidden" />
          <Skeleton className="h-3 w-18 @max-[600px]/pane:hidden" />
          <Skeleton className={cn('h-3', ['w-[34%]', 'w-[26%]', 'w-[40%]'][i % 3])} />
          <Skeleton className="ml-auto h-3 w-14" />
        </div>
      ))}
    </div>
  )
}

function CallRow({ call: c, slug }: { call: FunctionCall; slug: string }) {
  const navigate = useNavigate()
  const kind = KINDS[c.kind]
  const to = paths.functionCall(slug, c.id)
  return (
    <TableRow
      className="cursor-pointer hover:bg-inner stacked:flex-nowrap! stacked:after:hidden!"
      onClick={(e) => {
        // Text someone is selecting isn't a press.
        if ((e.target as HTMLElement).closest('a') || window.getSelection()?.toString()) return
        navigate(to)
      }}
    >
      <TableCell data-minor className="whitespace-nowrap text-muted-foreground tabular-nums">
        {callClock(c.at)}
      </TableCell>
      <TableCell data-minor className="whitespace-nowrap">
        <span className="flex items-center gap-1.5">
          <kind.icon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
          {kind.label}
        </span>
      </TableCell>
      <TableCell className="min-w-0 stacked:order-0! stacked:flex-[1_1_0%]! stacked:text-[14px]!">
        <Link to={to} title={c.why ?? undefined} className="line-clamp-1 font-medium break-all text-heading no-underline">
          <CallName call={c} />
        </Link>
        <span className="mt-0.5 hidden items-center gap-1.5 text-[13px] text-muted-foreground tabular-nums stacked:flex">
          <kind.icon className="size-3.5 shrink-0" aria-hidden="true" />
          <span className="truncate">
            {[kind.label, callClock(c.at).replace(/\.\d+$/, ''), formatMs(c.took_ms), c.start_ms !== null && 'cold start'].filter(Boolean).join(' · ')}
          </span>
        </span>
      </TableCell>
      <TableCell data-top className="whitespace-nowrap">
        <CallOutcome call={c} />
      </TableCell>
      <TableCell data-minor className="text-right whitespace-nowrap tabular-nums">
        {formatMs(c.took_ms)}
      </TableCell>
      <TableCell data-minor className="w-0 text-right">
        {c.start_ms !== null ? <Badge tone="info">Cold start</Badge> : null}
      </TableCell>
    </TableRow>
  )
}

const RESULTS = [
  { value: '', label: 'Any result' },
  { value: 'running', label: 'Running' },
  { value: 'ok', label: 'Done' },
  { value: 'rejected', label: 'Refused (4xx)' },
  { value: 'failed', label: 'Failed' },
  { value: 'dropped', label: 'Dropped' },
]

function Calls({ slug, s, today }: { slug: string; s: FunctionsStatus; today: number }) {
  const [params, setParams] = useSearchParams()
  const [search, setSearch] = useState(params.get('q') ?? '')
  const q = useDebounced(search.trim())
  const [kind, result, cold] = [params.get('kind') ?? '', params.get('result') ?? '', params.get('start') === 'cold']
  const [live, setLive] = useState(true)
  /** The pages passed on the way here: each is where it started. */
  const [before, setBefore] = useState<string[]>([])
  const filtered = !!(q || kind || result || cold)

  // A filter starts from the newest again, and stays in the address for the way back.
  const set = (name: string, value: string) => {
    setBefore([])
    setParams(
      (p) => {
        if (value) p.set(name, value)
        else p.delete(name)
        return p
      },
      { replace: true },
    )
  }
  const inAddress = params.get('q') ?? ''
  useEffect(() => {
    if (q !== inAddress) set('q', q)
    // Only what's typed changes it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q])

  const first = before.length === 0
  const calls = useFunctionCalls(
    slug,
    { limit: PAGE, before: before.at(-1), kind, result, cold: cold || undefined, q: q || undefined },
    live && first,
  )
  const page: FunctionCalls | undefined = calls.data

  if (page && page.calls.length === 0 && !filtered && first && !page.left_out) {
    return s.live ? <NoCalls live={s.live} /> : <NothingRuns />
  }
  const more = page?.left_out ? ` · ${count(page.left_out)} more weren't kept` : ''
  return (
    <Card aria-label="Calls" className="overflow-hidden">
      <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-3">
        <SearchInput
          aria-label="Search calls"
          placeholder="Path, handler, device or id"
          className="@max-[600px]/pane:flex-[1_1_140px]"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Select
          pill
          aria-label="Kind"
          className={cn(!kind && '@max-[600px]/pane:hidden')}
          value={kind}
          onValueChange={(v) => set('kind', v)}
          options={[{ value: '', label: 'Every kind' }, ...Object.entries(KINDS).map(([value, k]) => ({ value, label: k.label }))]}
        />
        <Select pill aria-label="Result" value={result} onValueChange={(v) => set('result', v)} options={RESULTS} />
        <Select
          pill
          aria-label="Start"
          className={cn(!cold && '@max-[600px]/pane:hidden')}
          value={cold ? 'cold' : ''}
          onValueChange={(v) => set('start', v)}
          options={[
            { value: '', label: 'Any start' },
            { value: 'cold', label: 'Cold start' },
          ]}
        />
        <label className="ml-auto flex cursor-pointer items-center gap-2 text-[13.5px] text-heading @max-[600px]/pane:hidden">
          <Switch
            checked={live && first}
            onCheckedChange={(on) => {
              setLive(on)
              if (on) setBefore([])
            }}
          />
          Live
        </label>
      </div>
      {calls.isLoadingError ? (
        <LoadError error={calls.error} what="the calls" />
      ) : !page ? (
        <LoadingRows />
      ) : page.calls.length === 0 ? (
        <p className="m-0 p-5 text-[14px] text-subtle">{filtered ? 'No calls of the last 24 hours match.' : 'No calls here.'}</p>
      ) : (
        <Table stackBelow={680} stack="lines" className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>When</TableHead>
              <TableHead>Kind</TableHead>
              <TableHead className="w-full">What</TableHead>
              <TableHead>Result</TableHead>
              <TableHead className="text-right">Took</TableHead>
              <TableHead>
                <span className="sr-only">Start</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {page.calls.map((c) => (
              <CallRow key={c.id} call={c} slug={slug} />
            ))}
          </TableBody>
        </Table>
      )}
      {page && (page.calls.length > 0 || !first) ? (
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
          <span className="text-[13px] text-muted-foreground tabular-nums">
            {filtered ? `Those that match in the last 24 hours, newest first` : `${plural(today, 'call')} today, newest first. Each is kept 24 hours`}
            {more}
          </span>
          {page.next || !first ? (
            <span className="flex gap-2">
              <Button size="sm" variant="secondary" disabled={first} onClick={() => setBefore((b) => b.slice(0, -1))}>
                Previous
              </Button>
              <Button
                size="sm"
                variant="secondary"
                disabled={!page.next || calls.isPlaceholderData}
                onClick={() => setBefore((b) => (page.next ? [...b, page.next] : b))}
              >
                Next
              </Button>
            </span>
          ) : null}
        </div>
      ) : null}
    </Card>
  )
}

function NothingRuns() {
  return (
    <EmptyState
      icon={CodeIcon}
      title="Nothing runs as functions yet"
      action={
        <Button variant="secondary" asChild>
          <a href={DOCS} target="_blank" rel="noreferrer" className="no-underline">
            <BookOpenIcon />
            Functions in the docs
          </a>
        </Button>
      }
    >
      Add <span className="font-mono text-[13px]">[functions]</span> to floor.toml and run <span className="font-mono text-[13px]">floor deploy</span>
      . Or start with <span className="font-mono text-[13px]">floor new --ts</span>.
    </EmptyState>
  )
}

function Rail({ s, slug, days }: { s: FunctionsStatus; slug: string; days: FunctionsDay[] }) {
  const { live, events } = s
  const sum = (f: (d: FunctionsDay) => number) => days.reduce((n, d) => n + f(d), 0)
  const working = s.instances.reduce((n, i) => n + i.in_use, 0)
  const handlers = events?.handlers ?? []
  return (
    <aside aria-label="About the functions" className="rail">
      <RailSection title="Running now">
        <dl className="m-0">
          <RailRow label="Instances">
            {s.instances.length || 'None, nothing to do'}
            {s.instances.map((i) => (
              <span key={`${i.deployment}${i.since}`} className="block text-[13px] text-muted-foreground">
                {i.state === 'running' ? `since ${whenIn(i.since).replace('today ', '')}` : i.state}
                {i.memory_used_mb !== null ? ` · ${i.memory_used_mb} MB` : ''}
              </span>
            ))}
          </RailRow>
          <RailRow label="Working on">{plural(working, 'call')}</RailRow>
          <RailRow label="Waiting">{plural(events?.waiting ?? 0, 'event')}</RailRow>
          {events?.dev ? (
            <RailRow label="Events go to">
              <span className="font-mono text-[13px]">floor dev</span> on {events.dev}
            </RailRow>
          ) : null}
        </dl>
      </RailSection>
      {live ? (
        <>
          <RailSection title="Handlers and routes" link={{ to: paths.deploy(slug, live.deployment), label: "What's deployed" }}>
            {handlers.length ? (
              <ul className="m-0 list-none p-0">
                {handlers.map((h) => (
                  <li key={h.name} className="flex min-h-8 items-baseline justify-between gap-3 py-1">
                    <Link to={paths.functionCalls(slug, h.name)} className="min-w-0 truncate font-mono text-[13px] text-foreground no-underline hover:text-ink">
                      {h.name}
                    </Link>
                    <span
                      className={cn('shrink-0 text-[13px] tabular-nums', h.dropped ? 'text-destructive' : 'text-muted-foreground')}
                      title={`${count(h.ok)} done, ${count(h.retried)} tried again, ${count(h.dropped)} dropped, ${count(h.rejected)} refused`}
                    >
                      {h.dropped ? `${count(h.dropped)} dropped` : `${count(h.ok)} done`}
                    </span>
                  </li>
                ))}
              </ul>
            ) : null}
            <p className="m-0 mt-1 text-[13px] text-muted-foreground">
              {plural(handlers.length, 'event handler')} and {plural(live.routes.length, 'route')}
              {events && handlers.length ? `, counted since ${whenIn(events.counted_since)}` : ''}.
            </p>
          </RailSection>
          <RailSection title="From floor.toml">
            <dl className="m-0">
              <RailRow label="Runtime">{live.runtime === 'bun' ? 'Bun' : 'Rust'}</RailRow>
              <RailRow label="Memory">{live.memory_mb} MB each</RailRow>
              <RailRow label="Processor">{live.cpu}</RailRow>
              <RailRow label="Stops after">{formatDuration(live.idle_secs)} idle</RailRow>
              <RailRow label="At once">{plural(live.concurrency, 'event')}</RailRow>
              <RailRow label="Reaches">
                {live.outbound === null ? (
                  'Any host'
                ) : live.outbound.length ? (
                  <>
                    <span className="font-mono text-[13px]">{live.outbound.join(', ')}</span> only
                  </>
                ) : (
                  'No other host'
                )}
              </RailRow>
            </dl>
            <p className="m-0 mt-1 text-[13px] text-muted-foreground">Change them in floor.toml and deploy.</p>
          </RailSection>
        </>
      ) : null}
      <RailSection title="Last 7 days" link={{ to: paths.usage, label: 'Usage' }}>
        <dl className="m-0">
          <RailRow label="Calls">{count(sum((d) => d.calls))}</RailRow>
          <RailRow label="Starts">{count(sum((d) => d.starts))}</RailRow>
          <RailRow label="Processor">{formatMs(sum((d) => d.cpu_ms))}</RailRow>
          <RailRow label="Memory">{gbHours(sum((d) => d.memory_mb_s))} GB-hours</RailRow>
        </dl>
      </RailSection>
    </aside>
  )
}

/** A project's functions: every call of the last 24 hours, one by one, and what runs them. */
export function FunctionsPage() {
  const { slug = '' } = useScopedProject()
  const status = useFunctions(slug)
  const s = status.data
  const live = s?.live
  const days = week(s?.usage ?? [])
  const today = days[days.length - 1].calls

  if (status.isLoadingError) return <LoadErrorPage title="Functions" error={status.error} what="the functions" />

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <PageHeader
          title="Functions"
          description={
            live ? (
              <>
                <span className="@max-[600px]/pane:hidden">
                  <span className="font-mono text-[13px]">{live.target}</span> runs as functions: {live.runtime === 'bun' ? 'Bun' : 'a Rust program'},
                  started when a request or event comes, stopped after {formatDuration(live.idle_secs)} with nothing to do. Live:{' '}
                  <Link to={paths.deploy(slug, live.deployment)} className="font-mono text-[13px] text-inherit no-underline hover:text-ink">
                    {shortSha(live.commit_sha) || 'this version'}
                  </Link>
                  , {whenIn(live.since)}.
                </span>
                <span className="@min-[600px]/pane:hidden">{plural(today, 'call')} today</span>
              </>
            ) : s ? (
              'Backend code that Floor starts when a request or event comes, and stops when there is nothing to do.'
            ) : (
              <Skeleton className="mt-1 h-3.5 w-[min(420px,60cqw)]" />
            )
          }
          actions={
            <span className="flex gap-2 @max-[600px]/pane:hidden">
              <Button variant="secondary" asChild>
                <Link to={paths.deploys(slug)} className="no-underline">
                  <RocketIcon />
                  Deploys
                </Link>
              </Button>
              <Button variant="ghost" asChild>
                <a href={DOCS} target="_blank" rel="noreferrer" className="no-underline">
                  <BookOpenIcon />
                  Docs
                </a>
              </Button>
            </span>
          }
        />
        {s ? (
          <>
            <HeldBack s={s} slug={slug} />
            {live || s.usage.length ? <Today days={days} /> : null}
            <Calls slug={slug} s={s} today={today} />
          </>
        ) : (
          <Card className="overflow-hidden p-0">
            <LoadingRows />
          </Card>
        )}
      </div>
      {s && (live || s.usage.length) ? <Rail s={s} slug={slug} days={days} /> : null}
    </div>
  )
}
