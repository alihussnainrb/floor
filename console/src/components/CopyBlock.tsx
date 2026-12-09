import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'

/** Code to copy: a dark block with a Copy button. */
export function CopyBlock({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    // What's copied may hold a key or a token: the assistant doesn't read it.
    <div data-agent-secret="" className="relative">
      <pre className="m-0 rounded-lg bg-navy px-3.5 py-3 pr-20 font-mono text-[12.5px] [overflow-wrap:anywhere] whitespace-pre-wrap text-white">
        {text}
      </pre>
      <button
        type="button"
        aria-label={`Copy: ${label}`}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(text)
            setCopied(true)
            setTimeout(() => setCopied(false), 2000)
          } catch {
            // clipboard blocked: the text is selectable
          }
        }}
        className="absolute top-2 right-2 flex cursor-pointer items-center gap-1 rounded-md bg-white/10 px-2 py-1 text-[13px] font-medium text-white hover:bg-white/20"
      >
        {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  )
}
