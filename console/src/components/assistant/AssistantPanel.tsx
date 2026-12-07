import { useQuery } from '@tanstack/react-query'
import { ArrowUpIcon, CheckIcon, ChevronRightIcon, HistoryIcon, PlusIcon, Trash2Icon } from 'lucide-react'
import { type FormEvent, Fragment, type ReactNode, useEffect, useRef, useState } from 'react'

import { Sparkle } from '@/components/assistant/Sparkle'
import type { AssistantState } from '@/components/assistant/useAssistant'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { ScrollArea } from '@/components/ui/scroll-area'
import { type AssistantItem, type Proposal, assistantApi } from '@/lib/assistant'
import { deepColor } from '@/lib/colors'
import { cn } from '@/lib/utils'

// The assistant (design canvas, Main and the pages beside it, 2 Dec): a white column at the
// right. Your question in a tinted bubble; what it looked at in faint lines; the answer in plain
// sentences; a change it suggests as a card that waits for you. Suggested questions and the
// field sit at the bottom.

/** Inline code in backticks, as mono; everything else as text (never as HTML). */
function inline(text: string) {
  return text.split(/(`[^`\n]+`)/g).map((part, i) =>
    part.length > 2 && part.startsWith('`') && part.endsWith('`') ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed string
      <code key={i} className="font-mono text-[13px] text-foreground">
        {part.slice(1, -1)}
      </code>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed string
      <Fragment key={i}>{part}</Fragment>
    ),
  )
}

/** The model's answer: paragraphs, and `- ` lines as a list. */
function Prose({ text }: { text: string }) {
  const blocks = text.trim().split(/\n\s*\n/)
  return (
    <div className="flex flex-col gap-2">
      {blocks.map((block, i) => {
        const lines = block.split('\n')
        if (lines.every((l) => /^\s*[-*] /.test(l))) {
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: blocks of one answer, in order
            <ul key={i} className="m-0 flex list-disc flex-col gap-1 pl-5">
              {lines.map((l, k) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: lines of one block, in order
                <li key={k}>{inline(l.replace(/^\s*[-*] /, ''))}</li>
              ))}
            </ul>
          )
        }
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks of one answer, in order
          <p key={i} className="m-0 whitespace-pre-line">
            {inline(block)}
          </p>
        )
      })}
    </div>
  )
}

function ProposalCard({
  p,
  accent,
  busy,
  onDecide,
}: {
  p: Proposal
  accent: string
  busy: boolean
  onDecide: (approve: boolean) => void
}) {
  const [details, setDetails] = useState(false)
  const pending = p.status === 'pending'
  return (
    <div className="flex flex-col gap-2 rounded-[16px] border border-input bg-inner p-4">
      <strong className="font-medium text-ink">{p.title}</strong>
      <span className="text-[14px] break-words text-muted-foreground">{inline(p.explain)}</span>
      <button
        type="button"
        onClick={() => setDetails((d) => !d)}
        aria-expanded={details}
        className="flex max-w-full min-w-0 cursor-pointer items-start gap-1 self-start border-0 bg-transparent p-0 text-left font-mono text-[12px] text-faint hover:text-subtle"
      >
        <ChevronRightIcon className={cn('mt-[3px] size-3 shrink-0 transition-transform', details && 'rotate-90')} aria-hidden="true" />
        <span className="min-w-0 break-all">
          {p.method} {p.path.replace(/^\/v1/, '')}
        </span>
      </button>
      {details && p.body !== undefined ? (
        <ScrollArea className="rounded-[10px] border border-border bg-white [&>[data-slot=scroll-area-viewport]]:max-h-48">
          <pre className="m-0 p-2.5 font-mono text-[12px] whitespace-pre-wrap break-all text-subtle">
            {JSON.stringify(p.body, null, 2)}
          </pre>
        </ScrollArea>
      ) : null}
      {pending ? (
        <span className="flex flex-wrap gap-2 pt-0.5">
          <button
            type="button"
            disabled={busy}
            onClick={() => onDecide(true)}
            className="cursor-pointer rounded-full border-0 px-3.5 py-[7px] font-medium text-white disabled:cursor-default disabled:opacity-60"
            style={{ background: deepColor(accent) }}
          >
            {p.action}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => onDecide(false)}
            className="cursor-pointer rounded-full border-0 bg-active px-3.5 py-[7px] text-foreground hover:bg-[#e2e8e2] disabled:cursor-default disabled:opacity-60"
          >
            Not now
          </button>
        </span>
      ) : (
        <span
          className={cn(
            'flex items-start gap-1.5 text-[13px]',
            p.status === 'approved' ? 'text-primary' : p.status === 'failed' ? 'text-destructive' : 'text-faint',
          )}
        >
          {p.status === 'approved' ? <CheckIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" /> : null}
          {p.status === 'approved'
            ? 'Done.'
            : p.status === 'failed'
              ? `It didn't work: ${p.result ?? 'Floor refused it.'}`
              : 'Not now. Nothing was changed.'}
        </span>
      )}
    </div>
  )
}

/** Questions to start from, by where you are (the console's paths, lib/paths.ts). */
function suggestions(project: string | null, name: string, path: string): string[] {
  const area = project ? (path.split('/')[3] ?? '') : (path.split('/')[1] ?? '')
  if (!project) {
    if (area === 'watch') return ['Any errors in the last hour?', 'Which alerts fired today?', 'Is floord healthy right now?']
    if (area === 'audit') return ['Who changed what today?', 'Were any changes refused this week?', 'What did the assistant change?']
    if (area === 'server') return ['How full is the disk?', 'Which daemons restarted today?', 'Is the server busy right now?']
    return ['What changed on Floor today?', 'Are any alerts firing?', 'Which deployments failed this week?']
  }
  switch (area) {
    case 'fleet':
      return ['Which devices are offline, and since when?', 'Which firmware are the devices on?', 'Is a rollout paused?']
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
      return [`How is ${name} doing?`, 'Which devices are offline?', 'What changed here this week?']
  }
}

/** Consecutive "looked at" lines sit together, as one quiet block. */
function grouped(items: AssistantItem[]) {
  const out: (AssistantItem | { kind: 'looks'; labels: string[] })[] = []
  for (const it of items) {
    const last = out[out.length - 1]
    if (it.kind === 'looked') {
      if (last?.kind === 'looks') last.labels.push(it.label)
      else out.push({ kind: 'looks', labels: [it.label] })
    } else out.push(it)
  }
  return out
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
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          title="Conversations"
          className="flex size-8 cursor-pointer items-center justify-center rounded-[12px] border-0 bg-transparent text-muted-foreground hover:bg-active hover:text-ink"
        >
          <HistoryIcon className="size-4" aria-hidden="true" />
          <span className="sr-only">Conversations</span>
        </button>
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

export function AssistantPanel({
  state,
  name,
  accent,
  path,
  sheet = false,
  onFold,
}: {
  state: AssistantState
  /** The project's name, or "Floor". */
  name: string
  accent: string
  path: string
  /** In a sheet (narrow screens), which has its own close button. */
  sheet?: boolean
  onFold?: () => void
}) {
  const [draft, setDraft] = useState('')
  const scroller = useRef<HTMLDivElement>(null)
  const field = useRef<HTMLInputElement>(null)
  const { items, running } = state

  // Follow the conversation as it grows.
  const count = items.length
  const tail = items[count - 1]
  const tailText = tail?.kind === 'answer' ? tail.text.length : 0
  useEffect(() => {
    // The ScrollArea's viewport is what scrolls, not the list inside it.
    const el = scroller.current?.closest('[data-slot=scroll-area-viewport]')
    if (el) el.scrollTop = el.scrollHeight
  }, [count, tailText, running])

  const submit = (e?: FormEvent, text = draft) => {
    e?.preventDefault()
    if (!text.trim() || running) return
    state.ask(text)
    setDraft('')
    field.current?.focus()
  }

  let body: ReactNode
  if (state.enabled === false) {
    body = (
      <p className="m-0 text-[14px] text-muted-foreground">
        The assistant needs an Anthropic API key. Set <code className="font-mono text-[13px] text-foreground">ai.anthropic_api_key</code> in floord's
        config (or <code className="font-mono text-[13px] text-foreground">FLOORD_AI__ANTHROPIC_API_KEY</code>) and restart it.
      </p>
    )
  } else if (items.length === 0) {
    body = (
      <p className="m-0 text-[14px] text-muted-foreground">
        Ask about {name}. I look things up in Floor as you, and suggest changes as cards: nothing changes until you say so.
      </p>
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
                <div key={key} className="max-w-[85%] self-end rounded-[14px_14px_4px_14px] bg-active px-3 py-2 break-words whitespace-pre-line">
                  {it.text}
                </div>
              )
            case 'looks':
              return (
                <div key={key} className="flex flex-col gap-1 text-[13px] text-faint">
                  {it.labels.map((l, k) => (
                    // biome-ignore lint/suspicious/noArrayIndexKey: lines of one block, in order
                    <span key={k}>{l}</span>
                  ))}
                </div>
              )
            case 'answer':
              return <Prose key={key} text={it.text} />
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
        {running && last?.kind !== 'answer' ? (
          <span className="flex items-center gap-2 text-[13px] text-faint" role="status">
            <span aria-hidden="true" className="size-1.5 animate-pulse rounded-full" style={{ background: accent }} />
            Working…
          </span>
        ) : null}
      </>
    )
  }

  return (
    <div className={cn('flex min-h-0 flex-1 flex-col gap-[18px]', sheet && 'pt-1')}>
      <div className={cn('flex items-center justify-between gap-2', sheet && 'pr-10')}>
        <span className="flex items-center gap-2 font-medium text-ink">
          <Sparkle className="size-[18px]" color={accent} />
          Assistant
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

      <ScrollArea className="-mr-2 min-h-0 flex-1">
        <div ref={scroller} aria-live="polite" className="flex flex-col gap-3 pr-2">
          {body}
        </div>
      </ScrollArea>

      {state.enabled ? (
        <>
          {!running ? (
            <div className="flex flex-col gap-1.5 text-[14px]">
              {suggestions(state.project, name, path).map((s) => (
                <button
                  key={s}
                  type="button"
                  onClick={() => submit(undefined, s)}
                  className="cursor-pointer border-0 bg-transparent px-0 py-1 text-left text-muted-foreground hover:text-ink"
                >
                  → {s}
                </button>
              ))}
            </div>
          ) : null}
          <form
            onSubmit={submit}
            className="flex items-center gap-2 rounded-[20px] border border-input bg-inner py-1.5 pr-1.5 pl-3 focus-within:border-ring"
          >
            <label htmlFor="assistant-ask" className="sr-only">
              Ask about {name}
            </label>
            <input
              ref={field}
              id="assistant-ask"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder={`Ask about ${name}`}
              autoComplete="off"
              maxLength={8000}
              className="min-w-0 flex-1 border-0 bg-transparent py-2.5 text-foreground outline-none placeholder:text-faint"
            />
            <button
              type="submit"
              disabled={!draft.trim() || running}
              className="flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-[12px] border-0 bg-active text-ink hover:bg-[#e2e8e2] disabled:cursor-default disabled:text-faint disabled:hover:bg-active"
            >
              <ArrowUpIcon className="size-4" aria-hidden="true" />
              <span className="sr-only">Send</span>
            </button>
          </form>
        </>
      ) : null}
    </div>
  )
}
