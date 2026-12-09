import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'

/** A secret shown exactly once, with a copy button and a note on why it won't come back. */
export function SecretOnce({ secret, note }: { secret: string; note: string }) {
  const [copied, setCopied] = useState(false)
  return (
    // The assistant never reads a secret shown once.
    <div data-agent-secret="" className="flex flex-col gap-2">
      <div className="flex items-stretch overflow-hidden rounded-md border border-input">
        <code className="min-w-0 flex-1 bg-background px-3 py-2.5 font-mono text-[13px] break-all text-heading select-all">
          {secret}
        </code>
        <Button
          variant="secondary"
          className="rounded-none border-0 border-l border-input"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(secret)
              setCopied(true)
              setTimeout(() => setCopied(false), 2000)
            } catch {
              // clipboard blocked: the text is selectable
            }
          }}
        >
          {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
          {copied ? 'Copied' : 'Copy'}
        </Button>
      </div>
      <p className="m-0 text-[14px] text-warning-ink">{note}</p>
    </div>
  )
}
