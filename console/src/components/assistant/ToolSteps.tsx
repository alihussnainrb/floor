import {
  ActivityIcon,
  ArchiveIcon,
  ArrowRightIcon,
  BellIcon,
  BookOpenIcon,
  CheckIcon,
  CodeIcon,
  EyeIcon,
  FolderIcon,
  GlobeIcon,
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

import { Trace, TraceCollapsible, TraceCollapsibleContent, TraceCollapsibleTrigger, TraceIcon, TraceLine, TraceTitle } from '@/components/ui/trace'
import type { Action, Looked } from '@/lib/assistant'

export type Step = ({ kind: 'looked' } & Looked) | ({ kind: 'action' } & Action)

const ICONS: Record<string, ReactNode> = {
  search_docs: <SearchIcon />,
  read_doc: <BookOpenIcon />,
  whoami: <UserIcon />,
  list_projects: <FolderIcon />,
  get_project: <FolderIcon />,
  list_deployments: <RocketIcon />,
  get_deployment: <RocketIcon />,
  get_functions: <RocketIcon />,
  list_function_calls: <RocketIcon />,
  get_function_call: <RocketIcon />,
  list_roles: <UserIcon />,
  list_domains: <GlobeIcon />,
  search_logs: <ScrollTextIcon />,
  audit_log: <ScrollTextIcon />,
  query_metrics: <ActivityIcon />,
  alerts: <BellIcon />,
  project_alerts: <BellIcon />,
  list_releases: <PackageIcon />,
  queues: <PackageIcon />,
  backup_status: <ArchiveIcon />,
  read_api: <CodeIcon />,
  navigate: <ArrowRightIcon />,
  act: <MousePointerClickIcon />,
  snapshot: <EyeIcon />,
  query: <SearchIcon />,
  ask_questions: <MessageSquareIcon />,
}

/** What each tool is called, as a quiet label beside its line. */
/** Why a step failed, in words: the answer may be JSON with an error message in it. */
function reason(result: string | undefined) {
  if (!result) return 'It did not work.'
  const lead = /^([^{[]{3,120}?):\s*([{[][\s\S]*)$/.exec(result)
  const body = lead ? lead[2] : result
  try {
    const v = JSON.parse(body) as { error?: { message?: string } | string; message?: string }
    const e = typeof v.error === 'string' ? v.error : (v.error?.message ?? v.message)
    if (e) return e
  } catch {
    const m = /"message":\s*"((?:[^"\\]|\\.)*)/.exec(body)
    if (m) return m[1].replace(/\\"/g, '"')
  }
  return lead ? lead[1] : result.replace(/^[{[][\s\S]*$/, 'It did not work.')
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

/** One step: what it did, and only if it went wrong, why. */
function StepRow({ s, live }: { s: Step; live: boolean }) {
  const tool = s.tool ?? 'tool'
  const running = s.kind === 'action' && s.status === 'pending' && live
  const waiting = s.kind === 'action' && s.status === 'pending' && !live
  const failed = s.kind === 'looked' ? s.ok === false : s.status === 'failed' || s.status === 'cancelled'
  return (
    <div className="flex flex-col gap-0.5">
      <TraceLine status={running ? 'running' : waiting ? 'pending' : failed ? 'error' : undefined} className="w-full text-[13px]">
        <TraceIcon>{ICONS[tool] ?? <CodeIcon />}</TraceIcon>
        <TraceTitle className="flex-1 text-left">{s.label}</TraceTitle>
        {s.kind === 'looked' && s.ok === true ? <CheckIcon className="size-3.5 shrink-0 text-success" aria-hidden="true" /> : null}
        {s.kind === 'action' && s.status === 'done' ? <CheckIcon className="size-3.5 shrink-0 text-success" aria-hidden="true" /> : null}
        {failed ? <XIcon className="size-3.5 shrink-0 text-destructive" aria-hidden="true" /> : null}
      </TraceLine>
      {failed ? <span className="line-clamp-3 pl-6 text-[12.5px] break-words text-destructive">{reason(s.result)}</span> : null}
      {waiting ? <span className="pl-6 text-[12px] text-faint">Didn't run: the console was closed first.</span> : null}
    </div>
  )
}

/** The steps of a turn: a quiet line each. Many finished ones fold into one line. */
export function ToolSteps({ steps, live }: { steps: Step[]; live: string | null }) {
  const settled = steps.every((s) => (s.kind === 'looked' ? s.ok === true : s.status === 'done'))
  const rows = (
    <Trace className="gap-1.5">
      {steps.map((s, i) => (
        <StepRow key={s.id ?? `${i}-${s.label}`} s={s} live={s.kind === 'action' && live === s.id} />
      ))}
    </Trace>
  )
  if (steps.length > 3 && settled) {
    return (
      <TraceCollapsible>
        <TraceCollapsibleTrigger>
          <TraceLine className="text-[13px]">
            <TraceIcon>
              <CheckIcon aria-hidden="true" />
            </TraceIcon>
            <TraceTitle>{steps.length} steps done</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>{rows}</TraceCollapsibleContent>
      </TraceCollapsible>
    )
  }
  return rows
}
