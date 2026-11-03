import { useQuery } from '@tanstack/react-query'
import { CheckIcon, CopyIcon, EyeIcon, EyeOffIcon } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { api, type Connection, errorMessage } from '@/lib/api'

function CopyButton({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="secondary"
      size="sm"
      aria-label={`Copy ${label}`}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 1500)
        } catch {
          // clipboard blocked: the value is selectable
        }
      }}
    >
      {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
      {copied ? 'Copied' : 'Copy'}
    </Button>
  )
}

/**
 * Connection details, password included. Fetched only while open and never cached; pass
 * `connection` to show one the caller already has (after a password rotation).
 */
export function ConnectionDialog({
  open,
  onOpenChange,
  kind,
  slug,
  connection,
  rotated,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  kind: 'database' | 'cache'
  slug: string
  connection?: Connection | null
  rotated?: boolean
}) {
  const [shown, setShown] = useState(false)
  const fetched = useQuery({
    queryKey: ['connection', kind, slug],
    queryFn: () => (kind === 'database' ? api.databaseConnection(slug) : api.cacheConnection(slug)),
    enabled: open && !connection,
    gcTime: 0,
    staleTime: 0,
    retry: false,
  })
  const c = connection ?? fetched.data
  const masked = c ? c.url.replace(`:${c.password}@`, ':••••••••@') : ''
  const service = `GET /v1/projects/${slug}/${kind}/connection`

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) setShown(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[620px]">
        <DialogHeader>
          <DialogTitle>
            {rotated
              ? 'New password'
              : kind === 'database'
                ? `Connect to the ${slug} database`
                : `Connect to the ${slug} cache`}
          </DialogTitle>
          <DialogDescription>
            {rotated
              ? 'The old password no longer works for new connections. Update the product, then restart it.'
              : kind === 'database'
                ? 'The product connects as its own role, which owns this database and can reach nothing else.'
                : `The product's user can use only keys and channels that start with ${slug}:.`}
          </DialogDescription>
        </DialogHeader>
        {fetched.error && !connection ? (
          <p className="m-0 text-[13px] text-destructive" role="alert">
            {errorMessage(fetched.error)}
          </p>
        ) : !c ? (
          <p className="m-0 text-muted-foreground">Loading…</p>
        ) : (
          <div className="flex flex-col gap-4">
            <div className="flex flex-col gap-1.5">
              <span className="text-[13px] font-semibold text-heading">Connection URL</span>
              <div className="flex items-start gap-2">
                <code className="min-w-0 flex-1 rounded-md border border-border bg-background px-3 py-2 font-mono text-[13px] break-all text-heading select-all">
                  {shown ? c.url : masked}
                </code>
                <Button
                  variant="secondary"
                  size="icon"
                  aria-label={shown ? 'Hide password' : 'Show password'}
                  onClick={() => setShown((s) => !s)}
                >
                  {shown ? <EyeOffIcon className="size-4" /> : <EyeIcon className="size-4" />}
                </Button>
                <CopyButton text={c.url} label="connection URL" />
              </div>
            </div>
            <dl className="m-0 grid grid-cols-[130px_1fr] gap-x-3 gap-y-2 text-[13px]">
              <dt className="text-muted-foreground">Host</dt>
              <dd className="m-0 font-mono">{c.host}</dd>
              <dt className="text-muted-foreground">User</dt>
              <dd className="m-0 font-mono">{c.username}</dd>
              <dt className="text-muted-foreground">
                {kind === 'database' ? 'Database' : 'Key prefix'}
              </dt>
              <dd className="m-0 font-mono">{c.namespace}</dd>
            </dl>
            <p className="m-0 rounded-md bg-accent px-3 py-2.5 text-[13px] text-accent-foreground">
              A backend with one of this project&apos;s service clients can fetch these at startup
              instead of keeping them in its env: <span className="font-mono">{service}</span>{' '}
              with its service token.
            </p>
          </div>
        )}
        <DialogFooter>
          <Button onClick={() => close(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
