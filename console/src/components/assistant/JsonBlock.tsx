import { CheckIcon, CopyIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'

import { ScrollArea } from '@/components/ui/scroll-area'
import { cn } from '@/lib/utils'

/** A value as the model saw it: parsed and indented when it is JSON, as it is when it isn't. */
export function pretty(text: string): { text: string; json: boolean } {
  const t = text.trim()
  if (t.startsWith('{') || t.startsWith('[')) {
    try {
      return { text: JSON.stringify(JSON.parse(t), null, 2), json: true }
    } catch {
      // cut short: shown as it came
    }
  }
  return { text, json: false }
}

const TOKEN = /("(?:\\.|[^"\\])*")(\s*:)?|\b(true|false|null)\b|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g

/** JSON in quiet colours: keys, strings, numbers and the rest. */
function colour(text: string): ReactNode[] {
  const out: ReactNode[] = []
  let last = 0
  for (const m of text.matchAll(TOKEN)) {
    const at = m.index ?? 0
    if (at > last) out.push(text.slice(last, at))
    const [whole, str, colon, word, num] = m
    if (str) {
      out.push(
        <span key={at} className={colon ? 'text-[#2b6a3f]' : 'text-[#9a4a12]'}>
          {str}
        </span>,
      )
      if (colon) out.push(colon)
    } else if (word) {
      out.push(
        <span key={at} className="text-[#6b3fa0]">
          {whole}
        </span>,
      )
    } else if (num) {
      out.push(
        <span key={at} className="text-[#175cd3]">
          {whole}
        </span>,
      )
    }
    last = at + whole.length
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}

/** A block of code or JSON with a copy button, scrolling when it is tall. */
export function JsonBlock({
  text,
  label,
  className,
  max = 220,
}: {
  text: string
  /** What the block holds, for the copy button's name. */
  label: string
  className?: string
  max?: number
}) {
  const [copied, setCopied] = useState(false)
  const shown = pretty(text)
  return (
    <div className={cn('group/code relative rounded-[10px] border border-border bg-white', className)}>
      <ScrollArea style={{ ['--max' as string]: `${max}px` }} className="[&>[data-slot=scroll-area-viewport]]:max-h-(--max)">
        <pre className="m-0 p-2.5 pr-10 font-mono text-[12px] leading-[1.55] whitespace-pre-wrap break-all text-subtle">
          {shown.json ? colour(shown.text) : shown.text}
        </pre>
      </ScrollArea>
      <button
        type="button"
        aria-label={`Copy ${label}`}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(shown.text)
            setCopied(true)
            setTimeout(() => setCopied(false), 1500)
          } catch {
            // clipboard blocked: the text is selectable
          }
        }}
        className="absolute top-1.5 right-1.5 flex size-6 cursor-pointer items-center justify-center rounded-md border-0 bg-white/80 text-faint opacity-0 transition-opacity group-hover/code:opacity-100 hover:text-ink focus-visible:opacity-100"
      >
        {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
      </button>
    </div>
  )
}
