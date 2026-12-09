import {
  ActivityIcon,
  ArrowRightIcon,
  BellIcon,
  BookOpenIcon,
  CheckIcon,
  CodeIcon,
  EyeIcon,
  FolderIcon,
  MessageSquareIcon,
  MousePointerClickIcon,
  PackageIcon,
  RocketIcon,
  ScrollTextIcon,
  SearchIcon,
  UserIcon,
  XIcon,
} from 'lucide-react'
import { type ReactNode } from 'react'

import { JsonBlock, pretty } from '@/components/assistant/JsonBlock'
import { Badge } from '@/components/ui/badge'
import { Trace, TraceCollapsible, TraceCollapsibleContent, TraceCollapsibleTrigger, TraceIcon, TraceLine, TraceTitle } from '@/components/ui/trace'
import type { Action, Looked } from '@/lib/assistant'
import { cn } from '@/lib/utils'

export type Step = ({ kind: 'looked' } & Looked) | ({ kind: 'action' } & Action)

const ICONS: Record<string, ReactNode> = {
  search_docs: <SearchIcon />,
  read_doc: <BookOpenIcon />,
  whoami: <UserIcon />,
  list_projects: <FolderIcon />,
  get_project: <FolderIcon />,
  list_deployments: <RocketIcon />,
  get_deployment: <RocketIcon />,
  search_logs: <ScrollTextIcon />,
  audit_log: <ScrollTextIcon />,
  query_metrics: <ActivityIcon />,
  alerts: <BellIcon />,
  project_alerts: <BellIcon />,
  list_releases: <PackageIcon />,
  queues: <PackageIcon />,
  read_api: <CodeIcon />,
  navigate: <ArrowRightIcon />,
  act: <MousePointerClickIcon />,
  snapshot: <EyeIcon />,
  query: <SearchIcon />,
  ask_questions: <MessageSquareIcon />,
}

/** What each tool is called, as a quiet label beside its line. */
const NAMES: Record<string, string> = {
  search_docs: 'docs',
  read_doc: 'docs',
  whoami: 'account',
  list_projects: 'projects',
  get_project: 'project',
  list_deployments: 'deploys',
  get_deployment: 'deploy',
  search_logs: 'logs',
  audit_log: 'audit',
  query_metrics: 'metrics',
  alerts: 'alerts',
  project_alerts: 'alerts',
  list_releases: 'releases',
  queues: 'queues',
  read_api: 'API',
  navigate: 'go to',
  act: 'page',
  snapshot: 'page',
  query: 'page',
  ask_questions: 'ask',
}

function parse(text: string | undefined): unknown {
  if (!text) return undefined
  try {
    return JSON.parse(text)
  } catch {
    return undefined
  }
}

const show = (v: unknown) => (typeof v === 'string' ? `“${v}”` : JSON.stringify(v))

/** The result in words where we know its shape (a page step's changes, a question's answers); else as JSON. */
function Result({ tool, text, ok }: { tool: string; text: string; ok: boolean }) {
  const v = parse(text) as Record<string, unknown> | unknown[] | undefined
  if (tool === 'act' && v && !Array.isArray(v)) {
    const steps = (v.steps as { changes?: { label?: string; component?: string; value?: unknown }[]; ref?: string }[] | undefined) ?? []
    const changes = steps.flatMap((s) => s.changes ?? [])
    const err = (v.error as { message?: string } | undefined)?.message
    return (
      <div className="flex flex-col gap-1.5">
        {changes.length > 0 ? (
          <ul className="m-0 flex list-none flex-col gap-1 p-0">
            {changes.map((c, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: changes of one step, in order
              <li key={i} className="flex min-w-0 items-baseline gap-1.5 text-[13px]">
                <CheckIcon className="size-3 shrink-0 translate-y-0.5 text-success" aria-hidden="true" />
                <span className="min-w-0 break-words text-subtle">
                  {c.label ?? c.component}: <span className="font-mono text-[12.5px] text-ink">{show(c.value)}</span>
                </span>
              </li>
            ))}
          </ul>
        ) : null}
        {err ? <p className="m-0 text-[13px] break-words text-destructive">{err}</p> : null}
        <JsonBlock text={text} label="the page step's result" max={160} />
      </div>
    )
  }
  if (tool === 'snapshot' && Array.isArray(v)) {
    return (
      <div className="flex flex-col gap-1.5">
        <p className="m-0 text-[13px] text-subtle">{v.length} controls on the page.</p>
        <JsonBlock text={text} label="the page's controls" max={180} />
      </div>
    )
  }
  if (tool === 'ask_questions' && v && !Array.isArray(v) && Array.isArray(v.answers)) {
    return <Answers answers={v.answers as { question: string; answer: string | string[] }[]} />
  }
  // "Floor answered 404 Not Found: {…}": the words, then the body as JSON.
  const lead = /^([^{[]{3,120}?):\s*([{[][\s\S]*)$/.exec(text)
  if (lead && pretty(lead[2]).json) {
    return (
      <div className="flex flex-col gap-1.5">
        <p className={cn('m-0 text-[13px] break-words', ok ? 'text-subtle' : 'text-destructive')}>{lead[1]}</p>
        <JsonBlock text={lead[2]} label="the result" max={160} />
      </div>
    )
  }
  if (!pretty(text).json) {
    return <p className={cn('m-0 text-[13px] break-words', ok ? 'text-subtle' : 'text-destructive')}>{text}</p>
  }
  return <JsonBlock text={text} label="the result" />
}

/** A small request as rows (`path  /v1/projects`); a bigger one as JSON. */
function Request({ input }: { input: unknown }) {
  if (input && typeof input === 'object' && !Array.isArray(input)) {
    const rows = Object.entries(input as Record<string, unknown>)
    if (rows.length <= 3 && rows.every(([, v]) => ['string', 'number', 'boolean'].includes(typeof v))) {
      return (
        <dl className="m-0 flex flex-col gap-1 rounded-[10px] border border-border bg-white px-2.5 py-2">
          {rows.map(([k, v]) => (
            <div key={k} className="flex min-w-0 gap-2 text-[12.5px]">
              <dt className="shrink-0 text-faint">{k}</dt>
              <dd className="m-0 min-w-0 font-mono break-all text-subtle">{String(v)}</dd>
            </div>
          ))}
        </dl>
      )
    }
  }
  return <JsonBlock text={JSON.stringify(input)} label="the request" max={140} />
}

/** What the operator answered, question by question. */
export function Answers({ answers }: { answers: { question: string; answer: string | string[] }[] }) {
  return (
    <dl className="m-0 flex flex-col gap-1.5">
      {answers.map((a, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: answers in the order asked
        <div key={i} className="flex flex-col">
          <dt className="text-[12.5px] text-faint">{a.question}</dt>
          <dd className="m-0 text-[13.5px] break-words text-ink">{Array.isArray(a.answer) ? a.answer.join(', ') || '—' : a.answer || '—'}</dd>
        </div>
      ))}
    </dl>
  )
}

function Detail({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <span className="text-[11.5px] font-medium tracking-wide text-faint uppercase">{title}</span>
      {children}
    </div>
  )
}

/** One step: a line with its tool and outcome, opening to what was asked and what came back. */
function StepRow({ s, live }: { s: Step; live: boolean }) {
  const tool = s.tool ?? 'tool'
  const running = s.kind === 'action' && s.status === 'pending' && live
  const waiting = s.kind === 'action' && s.status === 'pending' && !live
  const failed = s.kind === 'looked' ? s.ok === false : s.status === 'failed' || s.status === 'cancelled'
  const finished = s.kind === 'looked' ? s.ok === true : s.status === 'done'
  const result = s.result
  const hasInput = s.input !== undefined && s.input !== null && !(typeof s.input === 'object' && Object.keys(s.input).length === 0)
  const detail = hasInput || !!result
  const line = (
    <TraceLine status={running ? 'running' : waiting ? 'pending' : failed ? 'error' : undefined} className="w-full text-[13px]">
      <TraceIcon>{ICONS[tool] ?? <CodeIcon />}</TraceIcon>
      <TraceTitle className="flex-1 text-left">{s.label}</TraceTitle>
      <span className="shrink-0 rounded-full bg-white px-1.5 py-px text-[11px] text-faint ring-1 ring-border">{NAMES[tool] ?? tool}</span>
      {finished ? <CheckIcon className="size-3.5 shrink-0 text-success" aria-hidden="true" /> : null}
      {failed ? <XIcon className="size-3.5 shrink-0 text-destructive" aria-hidden="true" /> : null}
    </TraceLine>
  )
  if (!detail) {
    return (
      <div className="flex flex-col gap-0.5">
        {line}
        {waiting ? <span className="pl-6 text-[12px] text-faint">Didn't run: the console was closed first.</span> : null}
      </div>
    )
  }
  return (
    <TraceCollapsible>
      <TraceCollapsibleTrigger className="w-full max-w-full">{line}</TraceCollapsibleTrigger>
      <TraceCollapsibleContent>
        <div className="flex flex-col gap-2.5 pt-0.5 pb-1">
          {hasInput ? (
            <Detail title="Asked">
              <Request input={s.input} />
            </Detail>
          ) : null}
          {result ? (
            <Detail title={failed ? 'Failed' : 'Answer'}>
              <Result tool={tool} text={result} ok={!failed} />
            </Detail>
          ) : null}
        </div>
      </TraceCollapsibleContent>
    </TraceCollapsible>
  )
}

/** The steps of a turn together: what the assistant looked up and did, each one opening to its details. */
export function ToolSteps({ steps, live }: { steps: Step[]; live: string | null }) {
  const failed = steps.filter((s) => (s.kind === 'looked' ? s.ok === false : s.status === 'failed' || s.status === 'cancelled')).length
  return (
    <div className="flex flex-col gap-1 rounded-[14px] border border-border bg-inner px-3 py-2.5">
      <div className="flex items-center justify-between text-[11.5px] font-medium tracking-wide text-faint uppercase">
        <span>
          {steps.length} {steps.length === 1 ? 'step' : 'steps'}
        </span>
        {failed > 0 ? <Badge tone="danger">{failed} failed</Badge> : null}
      </div>
      <Trace className="gap-1.5">
        {steps.map((s, i) => (
          <StepRow key={s.id ?? `${i}-${s.label}`} s={s} live={s.kind === 'action' && live === s.id} />
        ))}
      </Trace>
    </div>
  )
}
