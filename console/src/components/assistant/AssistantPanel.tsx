import { useQuery } from '@tanstack/react-query'
import {
  ArrowRightIcon,
  ArrowUpIcon,
  CheckIcon,
  ChevronRightIcon,
  CopyIcon,
  HistoryIcon,
  MousePointerClickIcon,
  PlusIcon,
  SearchIcon,
  ShieldCheckIcon,
  SquareIcon,
  Trash2Icon,
} from 'lucide-react'
import { createScrollAreaController } from '@ui-sdk/react/scroll-area'
import { type FormEvent, type KeyboardEvent, type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from 'react'

import { ApprovalCard, ProposalCard } from '@/components/assistant/Cards'
import { Prose } from '@/components/assistant/Prose'
import { AnsweredCard, QuestionCard } from '@/components/assistant/QuestionCard'
import { Sparkle } from '@/components/assistant/Sparkle'
import { type Step, ToolSteps } from '@/components/assistant/ToolSteps'
import type { AssistantState } from '@/components/assistant/useAssistant'
import { Bubble, BubbleContent } from '@/components/ui/bubble'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Textarea } from '@/components/ui/input'
import { Message, MessageContent } from '@/components/ui/message'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Trace, TraceLine, TraceTitle } from '@/components/ui/trace'
import { approvalsStore } from '@/lib/agent'
import { type Action, type AssistantItem, assistantApi } from '@/lib/assistant'
import { type Answer, normalizeQuestions, questionsStore } from '@/lib/questions'
import { cn } from '@/lib/utils'

// The assistant (design canvas, Main and the pages beside it, 2 Dec): a white column at the
// right. Your question in a tinted bubble; what it looked up and did in a box of steps that open
// to their details; the answer in plain sentences, with code and lists when it has them; a
// question for you, a change it suggests, or a step on the page that needs your OK, as a card
// that waits. Suggested questions and the field sit at the bottom.

type Shown =
  | Exclude<AssistantItem, { kind: 'looked' } | { kind: 'action' }>
  | { kind: 'steps'; steps: Step[] }
  | ({ kind: 'ask' } & Action)

/** Reads and page actions of one stretch sit together as one box of steps; a question stands alone. */
function grouped(items: AssistantItem[]) {
  const out: Shown[] = []
  for (const it of items) {
    const last = out[out.length - 1]
    if (it.kind === 'action' && it.tool === 'ask_questions') out.push({ ...it, kind: 'ask' })
    else if (it.kind === 'looked' || it.kind === 'action') {
      if (last?.kind === 'steps') last.steps.push(it)
      else out.push({ kind: 'steps', steps: [it] })
    } else out.push(it)
  }
  return out
}

/** Questions to start from, by where you are (the console's paths, lib/paths.ts). */
function suggestions(project: string | null, name: string, path: string): string[] {
  const area = project ? (path.split('/')[3] ?? '') : (path.split('/')[2] ?? path.split('/')[1] ?? '')
  if (!project) {
    if (area === 'watch') return ['Any errors in the last hour?', 'Which alerts fired today?', 'Is floord healthy right now?']
    if (area === 'audit') return ['Who changed what today?', 'Were any changes refused this week?', 'What did the assistant change?']
    if (area === 'server') return ['How full is the disk?', 'Which daemons restarted today?', 'Is the server busy right now?']
    return ['What changed on Floor today?', 'Are any alerts firing?', 'Which deployments failed this week?']
  }
  switch (area) {
    case 'fleet':
      return ['Which devices are offline, and since when?', 'Which firmware are the devices on?', 'Take me to the releases']
    case 'code':
      return ['Why did the last deploy fail?', 'What is live in production?', 'Which previews are open?']
    case 'watch':
      return ['Any errors in the last hour?', 'What happened just before the last alert?', 'Which alerts fire most?']
    case 'auth':
      return ['How many people signed up this week?', 'Which sign-in methods are on?', 'Did any sign-ins fail today?']
    case 'data':
      return ['Are any jobs failing?', 'How much storage is used?', 'Which queues are backed up?']
    case 'messages':
      return ['Did any messages fail today?', 'Which templates are approved?', 'Are webhooks delivering?']
    default:
      return [`How is ${name} doing?`, 'Which devices are offline?', 'Take me to the alerts']
  }
}

/** What it can do, as things to try: each sends its question. */
function abilities(project: string | null, name: string, path: string): { icon: ReactNode; title: string; hint: string; ask: string }[] {
  return [
    { icon: <SearchIcon />, title: 'Look it up', hint: 'Logs, alerts, devices, deploys', ask: suggestions(project, name, path)[0] },
    { icon: <ArrowRightIcon />, title: 'Take you there', hint: 'Opens any page', ask: 'Take me to the alerts' },
    {
      icon: <MousePointerClickIcon />,
      title: 'Do it for you',
      hint: 'Fills forms, asks before saving',
      ask: project ? `Help me add an address to ${name}` : 'Help me create a new project',
    },
  ]
}

/** An answer with a copy button that shows on hover. */
function Answer({ text }: { text: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="group/answer relative">
      <Prose text={text} />
      <button
        type="button"
        aria-label="Copy the answer"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(text)
            setCopied(true)
            setTimeout(() => setCopied(false), 1500)
          } catch {
            // clipboard blocked
          }
        }}
        className="absolute -bottom-1 -left-1 flex size-6 translate-y-full cursor-pointer items-center justify-center rounded-md border-0 bg-transparent text-faint opacity-0 transition-opacity group-hover/answer:opacity-100 hover:bg-active hover:text-ink focus-visible:opacity-100"
      >
        {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
      </button>
    </div>
  )
}

function History({ state }: { state: AssistantState }) {
  const [open, setOpen] = useState(false)
  const list = useQuery({
    queryKey: ['assistant', 'conversations', state.project],
    queryFn: () => assistantApi.list(state.project),
    enabled: open,
  })
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger
        title="Conversations"
        className="flex size-8 cursor-pointer items-center justify-center rounded-[12px] border-0 bg-transparent text-muted-foreground hover:bg-active hover:text-ink"
      >
        <HistoryIcon className="size-4" aria-hidden="true" />
        <span className="sr-only">Conversations</span>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-72">
        <DropdownMenuItem onSelect={state.fresh} disabled={!state.id && state.items.length === 0}>
          <PlusIcon className="size-4" aria-hidden="true" />
          New conversation
        </DropdownMenuItem>
        {list.data?.length ? <DropdownMenuSeparator /> : null}
        {list.data?.slice(0, 12).map((c) => (
          <DropdownMenuItem key={c.id} onSelect={() => state.open(c.id)} className={cn(c.id === state.id && 'bg-active')}>
            <span className="truncate">{c.title}</span>
          </DropdownMenuItem>
        ))}
        {state.id ? (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={state.remove} tone="danger">
              <Trash2Icon className="size-4" aria-hidden="true" />
              Delete this conversation
            </DropdownMenuItem>
          </>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The answers in the result Floor kept, for a question asked in another visit. */
function keptAnswers(result?: string): Answer[] | undefined {
  try {
    const v = JSON.parse(result ?? '') as { answers?: Answer[] }
    return Array.isArray(v.answers) ? v.answers : undefined
  } catch {
    return undefined
  }
}

export function AssistantPanel({
  state,
  name,
  accent,
  path,
  title,
  sheet = false,
  onFold,
}: {
  state: AssistantState
  /** The project's name, or "Floor". */
  name: string
  accent: string
  path: string
  /** The page you're on, as the nav calls it. */
  title?: string
  /** In a sheet (narrow screens), which has its own close button. */
  sheet?: boolean
  onFold?: () => void
}) {
  const [draft, setDraft] = useState('')
  const field = useRef<HTMLTextAreaElement>(null)
  const { items, running } = state
  const approvals = useSyncExternalStore(approvalsStore.subscribe, approvalsStore.snapshot, approvalsStore.snapshot)
  const asking = useSyncExternalStore(questionsStore.subscribe, questionsStore.snapshot, questionsStore.snapshot)
  // New lines of the conversation are brought into view, even after you scrolled away.
  const [scroller] = useState(() => createScrollAreaController())
  const count = items.length
  useEffect(() => {
    if (count === 0) return
    // After the new lines have been laid out.
    const frame = requestAnimationFrame(() => requestAnimationFrame(() => scroller.scrollToEnd({ behavior: 'instant' })))
    return () => cancelAnimationFrame(frame)
  }, [count, scroller])
  const waitingOnYou = approvals.some((a) => a.status === 'pending') || asking.length > 0

  const submit = (e?: FormEvent, text = draft) => {
    e?.preventDefault()
    if (!text.trim() || running) return
    state.ask(text)
    setDraft('')
    field.current?.focus()
  }
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) submit(e)
  }

  let body: ReactNode
  if (state.enabled === false) {
    // Not set up on this server: say so plainly, and keep floord's own words (which name the
    // setting to change) folded under it for whoever runs the server.
    body = (
      <div className="flex flex-col gap-3">
        <div className="flex flex-col gap-1">
          <p className="m-0 text-[15px] font-medium text-ink">The assistant isn&apos;t set up on this server</p>
          <p className="m-0 text-[13.5px] text-muted-foreground">
            It needs a model key. Whoever runs this Floor adds one to floord&apos;s settings and restarts it.
          </p>
        </div>
        <details className="group rounded-lg border border-border bg-inner px-3 py-2 text-[12.5px] text-muted-foreground">
          <summary className="cursor-pointer list-none font-medium text-subtle select-none group-open:mb-2">How to set it up</summary>
          <p className="m-0 font-mono text-[12px] leading-relaxed [overflow-wrap:anywhere]">
            {state.reason ??
              'Set FLOORD_AI__ANTHROPIC_API_KEY (or FLOORD_AI__OPENAI_API_KEY with an openai/<model> default model) in /etc/floor/floord.env and restart floord.'}
          </p>
        </details>
      </div>
    )
  } else if (items.length === 0) {
    body = (
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1">
          <p className="m-0 text-[16px] font-medium text-ink">How can I help with {name}?</p>
          <p className="m-0 text-[13.5px] text-muted-foreground">I look things up as you, open pages, and fill things in.</p>
        </div>
        <div className="flex flex-col gap-2">
          {abilities(state.project, name, path).map((a) => (
            <button
              key={a.title}
              type="button"
              onClick={() => submit(undefined, a.ask)}
              className="group/ability flex cursor-pointer items-center gap-3 rounded-[10px] border border-border bg-card px-3 py-2.5 text-left transition-colors hover:border-input hover:bg-inner"
            >
              <span className="flex size-8 shrink-0 items-center justify-center rounded-[10px] bg-accent text-accent-foreground [&_svg]:size-4">{a.icon}</span>
              <span className="flex min-w-0 flex-col leading-snug">
                <span className="font-medium text-ink">{a.title}</span>
                <span className="text-[13px] text-muted-foreground">{a.hint}</span>
              </span>
              <ChevronRightIcon className="ml-auto size-4 shrink-0 text-faint transition-transform group-hover/ability:translate-x-0.5" aria-hidden="true" />
            </button>
          ))}
        </div>
        <p className="m-0 flex items-start gap-2 rounded-[12px] bg-inner px-3 py-2.5 text-[13px] text-muted-foreground">
          <ShieldCheckIcon className="mt-0.5 size-4 shrink-0 text-primary" aria-hidden="true" />
          Anything that saves, creates, deletes or sends waits for your OK first.
        </p>
      </div>
    )
  } else {
    const shown = grouped(items)
    const last = items[items.length - 1]
    body = (
      <>
        {shown.map((it, i) => {
          const key = `${i}-${it.kind}`
          switch (it.kind) {
            case 'question':
              return (
                <Message key={key} align="end">
                  <MessageContent>
                    <Bubble align="end" variant="floor" className="max-w-[85%]">
                      <BubbleContent className="rounded-[14px_14px_4px_14px] px-3 py-2 text-[14px] leading-normal whitespace-pre-line">
                        {it.text}
                      </BubbleContent>
                    </Bubble>
                  </MessageContent>
                </Message>
              )
            case 'steps': {
              const ids = new Set(it.steps.flatMap((s) => (s.kind === 'action' ? [s.id] : [])))
              const asked = approvals.filter((a) => a.call && ids.has(a.call))
              return (
                <div key={key} className="flex flex-col gap-2">
                  <ToolSteps steps={it.steps} live={state.live} />
                  {asked.map((a) => (
                    <ApprovalCard key={a.id} a={a} accent={accent} />
                  ))}
                </div>
              )
            }
            case 'ask': {
              const live = asking.find((q) => q.call === it.id)
              if (live) return <QuestionCard key={it.id} call={it.id} questions={live.questions} />
              if (it.status === 'pending') {
                const qs = normalizeQuestions(it.input)
                return state.live === it.id || qs.length === 0 ? null : (
                  <p key={it.id} className="m-0 text-[13px] text-faint">
                    Asked you {qs.length === 1 ? 'a question' : `${qs.length} questions`}, but the console was closed first.
                  </p>
                )
              }
              const mine = questionsStore.answered(it.id)
              const answers = mine ?? keptAnswers(it.result)
              return <AnsweredCard key={it.id} answers={answers ?? undefined} skipped={mine === null || it.status === 'cancelled' || it.status === 'failed' || (!answers && it.status === 'done')} />
            }
            case 'answer':
              return <Answer key={key} text={it.text} />
            case 'proposal':
              return <ProposalCard key={it.id} p={it} accent={accent} busy={running} onDecide={(ok) => state.decide(it, ok)} />
            case 'note':
              return (
                <p key={key} className="m-0 text-[13px] text-destructive">
                  {it.text}
                </p>
              )
            default:
              return null
          }
        })}
        {running && last?.kind !== 'answer' && !waitingOnYou ? (
          <Trace>
            <TraceLine status="running" role="status" className="text-[13px]">
              <span aria-hidden="true" className="size-1.5 animate-pulse rounded-full" style={{ background: accent }} />
              <TraceTitle>{last?.kind === 'action' && state.live === last.id ? last.label : 'Working…'}</TraceTitle>
            </TraceLine>
          </Trace>
        ) : null}
      </>
    )
  }

  return (
    // The agent works the page; this panel is not part of it.
    <div data-agent-hidden="" className={cn('flex min-h-0 flex-1 flex-col gap-3.5', sheet && 'pt-1')}>
      <div className={cn('flex items-center justify-between gap-2', sheet && 'pr-10')}>
        <span className="flex min-w-0 flex-col leading-tight">
          <span className="flex items-center gap-2 font-medium text-ink">
            <Sparkle className="size-[18px]" color={accent} />
            Assistant
          </span>
          {state.enabled && state.model ? (
            <span className="flex items-center gap-1.5 pl-[26px] text-[12px] text-faint">
              <span aria-hidden="true" className="size-1.5 rounded-full bg-success" />
              <span className="truncate">{state.model.replace(/^(anthropic|openai)\//, '')}</span>
            </span>
          ) : null}
        </span>
        <span className="flex min-w-0 items-center gap-1.5">
          <span className="truncate rounded-full bg-muted px-2.5 py-1 text-[13px] text-subtle">{name}</span>
          {state.enabled ? <History state={state} /> : null}
          {onFold && !sheet ? (
            <button
              type="button"
              onClick={onFold}
              title="Fold the assistant"
              className="flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[12px] border-0 bg-transparent text-muted-foreground hover:bg-active hover:text-ink"
            >
              <ChevronRightIcon className="size-4" aria-hidden="true" />
              <span className="sr-only">Fold the assistant</span>
            </button>
          ) : null}
        </span>
      </div>

      <ScrollArea stickToEnd toEnd controller={scroller} className="-mr-2 min-h-0 flex-1">
        <div aria-live="polite" className="flex flex-col gap-3.5 pr-2 pb-3">
          {body}
        </div>
      </ScrollArea>

      {state.enabled ? (
        <>
          {!running && items.length > 0 ? (
            <div className="flex flex-wrap gap-1.5">
              {suggestions(state.project, name, path).map((s) => (
                <button
                  key={s}
                  type="button"
                  onClick={() => submit(undefined, s)}
                  className="max-w-full cursor-pointer truncate rounded-full border border-border bg-card px-3 py-1 text-left text-[13px] text-muted-foreground transition-colors hover:border-input hover:text-ink"
                >
                  {s}
                </button>
              ))}
            </div>
          ) : null}
          <form
            onSubmit={submit}
            className="flex flex-col gap-1 rounded-xl border border-input bg-inner p-1.5 pl-3 focus-within:border-ring"
          >
            <label htmlFor="assistant-ask" className="sr-only">
              Ask about {name}
            </label>
            <div className="flex items-end gap-2">
              <Textarea
                ref={field}
                id="assistant-ask"
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={onKey}
                rows={1}
                autoResize
                placeholder={items.length ? 'Reply, or ask for something else' : `Ask about ${name}`}
                autoComplete="off"
                maxLength={8000}
                className="max-h-36 min-h-0 min-w-0 flex-1 resize-none border-0 bg-transparent px-0 py-2 font-sans text-[14px] text-foreground outline-none placeholder:text-faint"
              />
              {running ? (
                <Button type="button" variant="ghost" className="size-9 min-h-0 shrink-0 bg-active p-0 text-ink" onClick={state.stop}>
                  <SquareIcon className="size-3.5 fill-current" aria-hidden="true" />
                  <span className="sr-only">Stop</span>
                </Button>
              ) : (
                <Button
                  type="submit"
                  variant="ghost"
                  disabled={!draft.trim()}
                  className="size-9 min-h-0 shrink-0 bg-active p-0 text-ink hover:bg-active disabled:text-faint"
                >
                  <ArrowUpIcon className="size-4" aria-hidden="true" />
                  <span className="sr-only">Send</span>
                </Button>
              )}
            </div>
            <div className="flex items-center justify-between gap-2 pr-2 pb-0.5 text-[11.5px] text-faint">
              <span className="min-w-0 truncate">{title ? `On ${title}` : 'On this page'}</span>
              <span className="shrink-0">Enter sends · Shift+Enter adds a line</span>
            </div>
          </form>
        </>
      ) : null}
    </div>
  )
}
