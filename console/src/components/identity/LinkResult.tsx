import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import type { Link } from '@/lib/api'
import { formatDateTime } from '@/lib/utils'

/** A one-time link to hand over, until Floor can email it (Phase 4). */
export function LinkResult({ link, email }: { link: Link; email: string }) {
  const url = `${window.location.origin}${link.path}`
  const [copied, setCopied] = useState(false)

  async function copy() {
    try {
      await navigator.clipboard.writeText(url)
      setCopied(true)
      setTimeout(() => setCopied(false), 2000)
    } catch {
      // clipboard blocked: the text is selectable
    }
  }

  return (
    <div className="flex flex-col gap-3">
      <p className="m-0 text-subtle">
        {link.kind === 'invite'
          ? `Send this invite link to ${email}. They'll choose a password and their account becomes active.`
          : `Send this password-reset link to ${email}. Their current sessions end when they use it.`}
      </p>
      <div className="flex items-stretch overflow-hidden rounded-md border border-input">
        <code className="min-w-0 flex-1 overflow-x-auto bg-background px-3 py-2.5 font-mono text-[13px] whitespace-nowrap text-heading select-all">
          {url}
        </code>
        <Button
          variant="secondary"
          className="rounded-none border-0 border-l border-input"
          onClick={copy}
        >
          {copied ? (
            <CheckIcon className="size-4" aria-hidden="true" />
          ) : (
            <CopyIcon className="size-4" aria-hidden="true" />
          )}
          {copied ? 'Copied' : 'Copy'}
        </Button>
      </div>
      <p className="m-0 text-[13px] text-muted-foreground">
        Works once, until {formatDateTime(link.expires_at)}. Floor will email links itself once
        Messaging ships (Phase 4).
      </p>
    </div>
  )
}
