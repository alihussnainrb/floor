import { CheckIcon, CopyIcon } from 'lucide-react'
import { Fragment, type ReactNode, useState } from 'react'
import { Link } from 'react-router'

import { cn } from '@/lib/utils'

/** A console path in backticks becomes a link to that page. */
const PAGE = /^\/(p|admin|settings|team|new|onboard)(\/|$)/

/** `code`, **bold** and [links](https://…) in a line; everything else as text, never as HTML. */
function inline(text: string): ReactNode[] {
  const out: ReactNode[] = []
  const re = /`([^`\n]+)`|\*\*([^*\n]+)\*\*|\[([^\]\n]+)\]\((https?:\/\/[^)\s]+)\)/g
  let last = 0
  for (const m of text.matchAll(re)) {
    const at = m.index ?? 0
    if (at > last) out.push(text.slice(last, at))
    const [, code, bold, label, href] = m
    if (code !== undefined) {
      out.push(
        PAGE.test(code) ? (
          <Link key={at} to={code} className="font-mono text-[13px]">
            {code}
          </Link>
        ) : (
          <code key={at} className="rounded-[6px] bg-muted px-1 py-px font-mono text-[12.5px] text-foreground">
            {code}
          </code>
        ),
      )
    } else if (bold !== undefined) {
      out.push(
        <strong key={at} className="font-medium text-ink">
          {bold}
        </strong>,
      )
    } else {
      out.push(
        <a key={at} href={href} target="_blank" rel="noreferrer">
          {label}
        </a>,
      )
    }
    last = at + m[0].length
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}

function Fence({ code, lang }: { code: string; lang: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="overflow-hidden rounded-[12px] border border-border bg-navy text-white">
      <div className="flex items-center justify-between border-b border-white/10 px-3 py-1.5 text-[12px] text-white/60">
        <span className="font-mono">{lang || 'text'}</span>
        <button
          type="button"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(code)
              setCopied(true)
              setTimeout(() => setCopied(false), 1500)
            } catch {
              // clipboard blocked
            }
          }}
          className="flex cursor-pointer items-center gap-1 border-0 bg-transparent p-0 text-[12px] text-white/70 hover:text-white"
        >
          {copied ? <CheckIcon className="size-3" aria-hidden="true" /> : <CopyIcon className="size-3" aria-hidden="true" />}
          {copied ? 'Copied' : 'Copy'}
        </button>
      </div>
      <pre className="m-0 max-h-64 overflow-auto p-3 font-mono text-[12.5px] leading-[1.55] whitespace-pre">{code}</pre>
    </div>
  )
}

type Block =
  | { kind: 'p'; text: string }
  | { kind: 'ul'; lines: string[] }
  | { kind: 'ol'; lines: string[] }
  | { kind: 'code'; code: string; lang: string }
  | { kind: 'h'; text: string }

/** Paragraphs, lists, a few headings and fenced code: what the assistant writes. */
function blocks(source: string): Block[] {
  const out: Block[] = []
  const lines = source.replace(/\r/g, '').split('\n')
  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    const fence = /^```(\w*)\s*$/.exec(line)
    if (fence) {
      const body: string[] = []
      i++
      while (i < lines.length && !/^```\s*$/.test(lines[i])) body.push(lines[i++])
      i++
      out.push({ kind: 'code', code: body.join('\n'), lang: fence[1] })
    } else if (/^\s*[-*] /.test(line)) {
      const items: string[] = []
      while (i < lines.length && /^\s*[-*] /.test(lines[i])) items.push(lines[i++].replace(/^\s*[-*] /, ''))
      out.push({ kind: 'ul', lines: items })
    } else if (/^\s*\d+[.)] /.test(line)) {
      const items: string[] = []
      while (i < lines.length && /^\s*\d+[.)] /.test(lines[i])) items.push(lines[i++].replace(/^\s*\d+[.)] /, ''))
      out.push({ kind: 'ol', lines: items })
    } else if (/^#{1,3} /.test(line)) {
      out.push({ kind: 'h', text: line.replace(/^#{1,3} /, '') })
      i++
    } else if (line.trim() === '') {
      i++
    } else {
      const para: string[] = [line]
      i++
      while (
        i < lines.length &&
        lines[i].trim() !== '' &&
        !/^```/.test(lines[i]) &&
        !/^\s*([-*]|\d+[.)]) /.test(lines[i]) &&
        !/^#{1,3} /.test(lines[i])
      ) {
        para.push(lines[i++])
      }
      out.push({ kind: 'p', text: para.join('\n') })
    }
  }
  return out
}

/** The model's answer, as it streams in: unclosed code stays a block until it closes. */
export function Prose({ text, className }: { text: string; className?: string }) {
  return (
    <div className={cn('flex flex-col gap-2.5 text-[14px] leading-[1.6] text-foreground', className)}>
      {blocks(text).map((b, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: blocks of one answer, in order
        <Fragment key={i}>
          {b.kind === 'p' ? (
            <p className="m-0 whitespace-pre-line">{inline(b.text)}</p>
          ) : b.kind === 'h' ? (
            <p className="m-0 font-medium text-ink">{inline(b.text)}</p>
          ) : b.kind === 'code' ? (
            <Fence code={b.code} lang={b.lang} />
          ) : b.kind === 'ul' ? (
            <ul className="m-0 flex list-disc flex-col gap-1 pl-5 marker:text-faint">
              {b.lines.map((l, k) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: lines of one block, in order
                <li key={k}>{inline(l)}</li>
              ))}
            </ul>
          ) : (
            <ol className="m-0 flex list-decimal flex-col gap-1 pl-5 marker:text-faint">
              {b.lines.map((l, k) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: lines of one block, in order
                <li key={k}>{inline(l)}</li>
              ))}
            </ol>
          )}
        </Fragment>
      ))}
    </div>
  )
}
