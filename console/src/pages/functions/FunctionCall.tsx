import { CircleAlertIcon, HistoryIcon, RefreshCwIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { Sparkle } from '@/components/assistant/Sparkle'
import { JsonBlock } from '@/components/assistant/JsonBlock'
import { CopyButton } from '@/components/CopyButton'
import { shortSha } from '@/components/deploys/shared'
import { callClock, CallName, CallOutcome, callText, formatMs, KINDS } from '@/components/functions/parts'
import { DetailState } from '@/components/layout/DetailState'
import { EmptyState } from '@/components/layout/EmptyState'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { ApiError, errorMessage, type FunctionCall, type FunctionCallDetail as Detail } from '@/lib/api'
import { useAskFloor } from '@/lib/ask'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useFunctionCall, useFunctions, useRetryJob } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatBytes, formatClock, plural, whenIn } from '@/lib/utils'

const DAY = 86_400_000

/** When a call with this id began: a version 7 UUID starts with its time. */
function beganAt(id: string): number | null {
  const m = /^([0-9a-f]{8})-([0-9a-f]{4})-7/i.exec(id)
  return m ? parseInt(m[1] + m[2], 16) : null
}

// (Its time in the queue counts as taken, and was before Floor began with it.)
const endedAt = (c: FunctionCall) => new Date(Date.parse(c.at) + c.took_ms - c.queue_ms).toISOString()
const went = (c: FunctionCall) => c.result !== 'ok' && c.result !== 'running'

/** How it ended, as a sentence's first half: "Dropped after 5 tries". */
function ended(c: FunctionCall): string {
  const request = c.kind === 'request'
  switch (c.result) {
    case 'running':
      return 'Still running, since'
    case 'ok':
      return request ? `Answered ${c.status}` : 'Done'
    case 'rejected':
      return request ? `Answered ${c.status}` : `Refused with ${c.status}, so it isn't tried again`
    case 'failed':
      return c.status !== null ? `Answered ${c.status}` : 'No answer came'
    case 'retried':
      return 'Failed, and tried again after that'
    case 'dropped':
      return `Dropped after ${plural(c.attempt, 'try', 'tries')}`
    case 'left':
      return request ? 'The caller left before the answer' : 'Cut off before it was over'
  }
}

const NOUN = { request: 'Request', mqtt: 'Message', device: 'Device event', event: 'Event', job: 'Job', cron: 'Scheduled run' }

/** What the caller said it is: the first word of its User-Agent that means something. */
function agentName(agent: string) {
  const known = /(Edg|OPR|Firefox|Chrome|CriOS|FxiOS|Safari)\/(\d+)/.exec(agent)
  const names: Record<string, string> = { Edg: 'Edge', OPR: 'Opera', CriOS: 'Chrome', FxiOS: 'Firefox' }
  if (agent.startsWith('Mozilla/') && known) return `${names[known[1]] ?? known[1]} ${known[2]}`
  return agent.split(' ')[0].replace('/', ' ')
}

/** The queue a job came from: its handler has a name of its own. */
function queueOf(c: Detail): string | null {
  try {
    const got = JSON.parse(c.body ?? '') as { queue?: unknown }
    return typeof got.queue === 'string' ? got.queue : null
  } catch {
    return null // cut short
  }
}

/** Where the time went. */
function Timing({ c }: { c: Detail }) {
  const running = c.result === 'running'
  const took = running ? `Running for ${formatMs(c.took_ms)}` : `Took ${formatMs(c.took_ms)}`
  const others = c.waited_with ? ` ${plural(c.waited_with, 'other')} waited with it.` : ''
  const where =
    c.start_ms !== null
      ? `No instance was running, so one started for it.${others}`
      : c.instance_since
        ? `On the instance since ${whenIn(c.instance_since)}, no start needed.`
        : running
          ? 'Waiting for an instance.'
          : 'It never reached an instance.'
  const parts = [
    { label: 'Waited in the queue', ms: c.queue_ms, tone: 'bg-muted-foreground' },
    { label: 'Waited for a start', ms: c.start_ms, tone: 'bg-chart-2' },
    {
      label: running ? 'Running' : 'Ran',
      ms: running && c.instance_since ? c.took_ms - c.queue_ms - (c.start_ms ?? 0) : c.ran_ms,
      tone: 'bg-chart-1',
    },
  ].filter((p, i): p is typeof p & { ms: number } => p.ms !== null && (p.ms > 0 || i === 2))
  return (
    <Card aria-labelledby="fc-time" className="gap-0 p-0">
      <div className="border-b border-divider px-4 py-3">
        <h2 id="fc-time" className="m-0 text-[14px] font-medium text-heading">
          {c.max_attempts > 1 ? `Try ${c.attempt} of ${c.max_attempts}` : took}
        </h2>
        <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">
          {c.max_attempts > 1 ? `${took}. ` : ''}
          {where}
        </p>
      </div>
      <dl className="m-0 flex flex-col gap-2.5 px-4 py-4 text-[14px]">
        {parts.map((p) => (
          <div key={p.label} className="grid grid-cols-[minmax(112px,168px)_minmax(40px,1fr)_72px] items-center gap-3">
            <dt className="text-muted-foreground">{p.label}</dt>
            <dd aria-hidden="true" className="m-0 h-2 overflow-hidden rounded-full bg-muted">
              <span className={cn('block h-full min-w-1 rounded-full', p.tone)} style={{ width: `${Math.min(1, p.ms / Math.max(1, c.took_ms)) * 100}%` }} />
            </dd>
            <dd className="m-0 text-right text-heading tabular-nums">{formatMs(p.ms)}</dd>
          </div>
        ))}
      </dl>
    </Card>
  )
}

/** What a try answered; the reason once, where it repeats. */
function answer(t: FunctionCall, later: FunctionCall | undefined) {
  if (t.result === 'running') return 'Running'
  const why = t.why && t.why === later?.why && t.status === later.status ? 'same' : t.why
  return [t.status, why].filter(Boolean).join(' · ') || (t.result === 'ok' ? 'Done' : 'No answer')
}

function Tries({ c, slug }: { c: Detail; slug: string }) {
  const navigate = useNavigate()
  return (
    <Card aria-labelledby="fc-tries" className="gap-0 overflow-hidden p-0">
      <h2 id="fc-tries" className="m-0 border-b border-divider px-4 py-3 text-[14px] font-medium text-heading">
        Every try
      </h2>
      <Table stackBelow={560} stack="lines" className="text-[14px]">
        <TableHeader>
          <tr>
            <TableHead>Try</TableHead>
            <TableHead>When</TableHead>
            <TableHead className="w-full">Answer</TableHead>
            <TableHead className="text-right">Took</TableHead>
            <TableHead>
              <span className="sr-only">Start</span>
            </TableHead>
          </tr>
        </TableHeader>
        <TableBody>
          {c.tries.map((t, i) => {
            const to = paths.functionCall(slug, t.id)
            const here = t.id === c.id
            return (
              <TableRow
                key={t.id}
                aria-current={here ? 'true' : undefined}
                className={cn(here ? 'bg-inner' : 'cursor-pointer hover:bg-inner')}
                onClick={(e) => {
                  if (here || (e.target as HTMLElement).closest('a')) return
                  navigate(to)
                }}
              >
                <TableCell className="tabular-nums">
                  {here ? (
                    <span className="font-medium text-heading">{t.attempt}</span>
                  ) : (
                    <Link to={to} aria-label={`Try ${t.attempt}`} className="font-medium text-heading no-underline">
                      {t.attempt}
                    </Link>
                  )}
                </TableCell>
                <TableCell className="whitespace-nowrap text-muted-foreground tabular-nums">{formatClock(t.at)}</TableCell>
                <TableCell data-line className="[overflow-wrap:anywhere] text-muted-foreground">
                  {answer(t, c.tries[i - 1])}
                </TableCell>
                <TableCell data-top className="text-right whitespace-nowrap tabular-nums">
                  {formatMs(t.took_ms)}
                </TableCell>
                <TableCell data-minor className="w-0 text-right">
                  {t.start_ms !== null ? <Badge tone="info">Cold start</Badge> : null}
                </TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
    </Card>
  )
}

/** Where an error was thrown, under what it says: its stack, and the code around it. */
const TRACE = /^\s+(at |\^)|^\s*\d+ \|/

/** What Floor did with it in the end, as the last of its lines. */
function lastWord(c: Detail): string | null {
  switch (c.result) {
    case 'dropped':
      return `${c.name} dropped after ${plural(c.attempt, 'try', 'tries')}`
    case 'retried':
      return `${c.name} failed on try ${c.attempt}, tried again`
    case 'rejected':
      return c.kind === 'request' ? null : `${c.name} refused with ${c.status}`
    case 'failed':
      return c.status === null ? `${c.name} got no answer` : null
    default:
      return null
  }
}

function Printed({ c, from }: { c: Detail; from: string }) {
  const running = c.result === 'running'
  const word = c.lines.length ? lastWord(c) : null
  const text = c.lines.map((l) => `${l.at} ${l.text}`).join('\n')
  const during = c.max_attempts > 1 ? `during try ${c.attempt}` : c.kind === 'request' ? 'this request' : null
  return (
    <Card id="lines" aria-labelledby="fc-lines" className="scroll-mt-6 gap-0 overflow-hidden p-0">
      <div className="flex min-h-11 items-center gap-2.5 border-b border-divider py-1.5 pr-2 pl-4">
        <span
          aria-hidden="true"
          className={cn('size-2 rounded-full', running ? 'animate-pulse bg-success motion-reduce:animate-none' : 'bg-faint')}
        />
        <h2 id="fc-lines" className="m-0 text-[14px] font-medium text-heading">
          What it printed
        </h2>
        <span className="flex-1 text-[13.5px] text-muted-foreground">{during}</span>
        {c.lines.length ? <CopyButton text={text} label="the lines" /> : null}
      </div>
      <ScrollArea className="bg-background [&>[data-slot=scroll-area-viewport]]:max-h-[420px]">
        <ol className="m-0 list-none px-4 py-3 font-mono text-[12.5px] leading-[1.75]">
          {c.lines_lost ? <li className="text-faint">{plural(c.lines_lost, 'line')} before these weren't kept.</li> : null}
          {c.lines.map((l, i) => (
            <li key={`${l.at}${i}`} className="@min-[600px]/pane:flex @min-[600px]/pane:gap-4">
              <time dateTime={l.at} className="mr-2 shrink-0 text-faint @min-[600px]/pane:mr-0">
                {formatClock(l.at).slice(-8)}
              </time>
              <span className="mr-2 shrink-0 text-heading @min-[600px]/pane:mr-0 @min-[600px]/pane:w-14 @min-[600px]/pane:truncate">{from}</span>
              <span
                className={cn(
                  'min-w-0 [overflow-wrap:anywhere] whitespace-pre-wrap',
                  l.level === 'debug' || TRACE.test(l.text)
                    ? 'text-muted-foreground'
                    : l.level === 'error'
                      ? 'text-destructive'
                      : l.level === 'warn'
                        ? 'text-warning'
                        : 'text-foreground',
                )}
              >
                {l.text}
              </span>
            </li>
          ))}
          {word ? (
            <li className="text-faint @min-[600px]/pane:flex @min-[600px]/pane:gap-4">
              <span className="mr-2 shrink-0 @min-[600px]/pane:mr-0">{formatClock(endedAt(c)).slice(-8)}</span>
              <span className="mr-2 shrink-0 @min-[600px]/pane:mr-0 @min-[600px]/pane:w-14">floor</span>
              <span className="min-w-0 [overflow-wrap:anywhere]">{word}</span>
            </li>
          ) : null}
          {c.lines.length === 0 ? (
            <li className="font-sans text-[13.5px] text-muted-foreground">
              {running ? 'Nothing yet.' : 'It printed nothing, or nothing that Floor can tell was from this call.'}
            </li>
          ) : null}
        </ol>
      </ScrollArea>
    </Card>
  )
}

function Got({ c }: { c: Detail }) {
  if (c.body === null) return null
  const cut = c.body_bytes !== null && c.body_bytes > new TextEncoder().encode(c.body).length
  return (
    <Card aria-labelledby="fc-got" className="gap-0 p-0">
      <div className="flex items-baseline gap-2.5 border-b border-divider px-4 py-3">
        <h2 id="fc-got" className="m-0 text-[14px] font-medium text-heading">
          What it got
        </h2>
        {cut ? <span className="text-[13.5px] text-muted-foreground">the start of {formatBytes(c.body_bytes ?? 0)}</span> : null}
      </div>
      <div className="p-4">
        <JsonBlock text={c.body} label="what it got" max={360} className="bg-background" />
      </div>
    </Card>
  )
}

/** A request that didn't go well: its answer, who called, and where to look next. */
function Failed({ c, onAsk }: { c: Detail; onAsk?: () => void }) {
  const who = c.caller ? (c.caller.name ?? c.caller.id) : 'someone not signed in'
  return (
    <Card role="status" className="flex-row items-start gap-3 px-4 py-3.5">
      <span
        aria-hidden="true"
        className={cn(
          'flex size-8 shrink-0 items-center justify-center rounded-lg',
          c.result === 'failed' ? 'bg-destructive-bg text-destructive' : 'bg-warning-bg text-warning',
        )}
      >
        <CircleAlertIcon className="size-4" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="font-medium text-heading">
          {ended(c)} {c.result === 'left' ? `(${formatMs(c.took_ms)})` : `after ${formatMs(c.took_ms)}`}
        </div>
        <div className="mt-0.5 text-[13.5px] [overflow-wrap:anywhere] text-muted-foreground">
          <span className="font-mono text-[13px]">
            {c.method} {c.what}
          </span>{' '}
          for {who}
          {c.agent ? `, with ${agentName(c.agent)}` : ''}.
        </div>
        {c.why ? <div className="mt-1 text-[13.5px] [overflow-wrap:anywhere] text-foreground">{c.why}</div> : null}
        {c.lines.length || onAsk ? (
          <div className="mt-2.5 flex flex-wrap gap-2">
            {c.lines.length ? (
              <Button size="sm" variant="secondary" onClick={() => document.getElementById('lines')?.scrollIntoView({ behavior: 'smooth' })}>
                Lines from it
              </Button>
            ) : null}
            {onAsk ? (
              <Button size="sm" variant="ghost" onClick={onAsk}>
                <Sparkle className="size-3.5" />
                Ask Floor why
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>
    </Card>
  )
}

function About({ c, slug }: { c: Detail; slug: string }) {
  const status = useFunctions(slug).data
  const handler = c.kind === 'request' ? undefined : status?.events?.handlers.find((h) => h.name === c.what && h.kind === c.kind)
  const since = status?.events?.counted_since
  const over = c.result !== 'running'
  return (
    <aside aria-label="About this call" className="rail">
      <RailSection title="This call">
        <dl className="m-0">
          <RailRow label="Kind">{KINDS[c.kind].label}</RailRow>
          {c.kind === 'request' ? (
            <RailRow label="Called by">
              {c.caller?.kind === 'device' ? (
                <Link to={paths.device(slug, c.caller.id)}>{c.caller.name ?? c.caller.id}</Link>
              ) : c.caller ? (
                (c.caller.name ?? c.caller.id)
              ) : (
                'Someone not signed in'
              )}
              {c.caller && c.caller.kind !== 'user' ? <span className="text-muted-foreground"> · {c.caller.kind}</span> : null}
            </RailRow>
          ) : (
            <RailRow label="Handler" mono>
              {c.what}
            </RailRow>
          )}
          {c.agent ? (
            <RailRow label="With">
              <span title={c.agent}>{agentName(c.agent)}</span>
            </RailRow>
          ) : null}
          <RailRow label="Version">
            {c.commit_sha === null ? (
              c.deployment === 'dev' ? (
                <span className="font-mono text-[13px]">floor dev</span>
              ) : (
                'Gone'
              )
            ) : (
              <Link to={paths.deploy(slug, c.deployment)} className="font-mono text-[13px]">
                {shortSha(c.commit_sha) || c.deployment.slice(0, 8)}
              </Link>
            )}
          </RailRow>
          {c.instance_since ? <RailRow label="Instance">since {whenIn(c.instance_since)}</RailRow> : null}
          <RailRow label="Started">{callClock(c.at)}</RailRow>
          {over ? <RailRow label={c.result === 'dropped' ? 'Gave up' : 'Ended'}>{callClock(endedAt(c))}</RailRow> : null}
        </dl>
      </RailSection>
      {handler && since ? (
        <RailSection title={`The handler since ${whenIn(since)}`} link={{ to: paths.functionCalls(slug, handler.name), label: 'Its calls' }}>
          <dl className="m-0">
            <RailRow label="Done">{handler.ok.toLocaleString('en-GB')}</RailRow>
            <RailRow label="Tried again">{handler.retried.toLocaleString('en-GB')}</RailRow>
            <RailRow label="Dropped">{handler.dropped.toLocaleString('en-GB')}</RailRow>
            {handler.rejected ? <RailRow label="Refused">{handler.rejected.toLocaleString('en-GB')}</RailRow> : null}
            {handler.waiting ? <RailRow label="Waiting">{handler.waiting.toLocaleString('en-GB')}</RailRow> : null}
          </dl>
        </RailSection>
      ) : null}
    </aside>
  )
}

/** One call of a project's functions: how it went, where the time went, and what it printed. */
export function FunctionCallPage() {
  const { slug = '' } = useScopedProject()
  const { id = '' } = useParams()
  // The call whose job was put back: its next try shows here when it starts.
  const [retried, setRetried] = useState<string>()
  const call = useFunctionCall(slug, id, retried === id)
  const target = useFunctions(slug).data?.live?.target
  const retry = useRetryJob()
  const ask = useAskFloor()
  const c = call.data
  usePaneCrumb(c?.name)
  useDocumentTitle(c ? callText(c) : 'Call')

  if (call.error || !c) {
    const began = beganAt(id)
    if (call.error instanceof ApiError && call.error.status === 404 && began !== null && Date.now() - began > DAY)
      return (
        <EmptyState
          icon={HistoryIcon}
          title="This call is older than 24 hours"
          action={
            <Button variant="secondary" asChild>
              <Link to={paths.functions(slug)} className="no-underline">
                Back to calls
              </Link>
            </Button>
          }
        >
          Floor keeps each call for a day. This one was {whenIn(new Date(began).toISOString())}.
        </EmptyState>
      )
    return <DetailState error={call.error} what="call" back={{ to: paths.functions(slug), label: 'Back to calls' }} />
  }

  const request = c.kind === 'request'
  const bad = went(c)
  const queue = c.kind === 'job' ? queueOf(c) : null
  // The job itself has failed only when its last try did.
  const job = c.kind === 'job' && c.event && ['dropped', 'rejected'].includes(c.tries[0]?.result ?? '') && retried !== id ? c.event : null
  const onAsk =
    ask && bad && c.result !== 'left'
      ? () => ask(`Why did ${callText(c)} ${request && c.status ? `answer ${c.status}` : 'fail'}? It's ${c.name}, on this page.`)
      : undefined

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <div className="flex flex-col gap-4 @min-[600px]/pane:flex-row @min-[600px]/pane:items-start @min-[600px]/pane:justify-between">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="m-0 min-w-0 text-[24px] font-semibold tracking-[-0.022em] [overflow-wrap:anywhere] text-heading @max-[600px]/pane:text-[20px]">
                <CallName call={c} title />
              </h1>
              <CallOutcome call={c} tries={false} />
            </div>
            <div className="mt-1 text-muted-foreground">
              {NOUN[c.kind]} <span className="font-mono text-[13px]">{c.name}</span>
              {queue ? (
                <>
                  {' '}
                  on queue <span className="font-mono text-[13px]">{queue}</span>
                </>
              ) : null}
              . {ended(c)}
              {c.result === 'running' ? ' ' : ', '}
              {whenIn(c.at)}.
            </div>
          </div>
          {job || (onAsk && !request) ? (
            <div className="flex shrink-0 flex-wrap gap-2">
              {job ? (
                <Button
                  disabled={retry.isPending}
                  onClick={() =>
                    retry.mutate(
                      { slug, id: job },
                      {
                        onSuccess: () => {
                          setRetried(id)
                          toast.success('The job is back in its queue')
                        },
                        onError: (e) => toast.error('Not retried', errorMessage(e)),
                      },
                    )
                  }
                >
                  <RefreshCwIcon />
                  Retry the job
                </Button>
              ) : null}
              {onAsk && !request ? (
                <Button variant="secondary" onClick={onAsk}>
                  <Sparkle className="size-4" />
                  Ask Floor why
                </Button>
              ) : null}
            </div>
          ) : null}
        </div>

        {request && bad ? <Failed c={c} onAsk={onAsk} /> : null}
        <Timing c={c} />
        {c.tries.length > 1 || (!request && bad) ? <Tries c={c} slug={slug} /> : null}
        <Printed c={c} from={target ?? 'api'} />
        <Got c={c} />
      </div>
      <About c={c} slug={slug} />
    </div>
  )
}
