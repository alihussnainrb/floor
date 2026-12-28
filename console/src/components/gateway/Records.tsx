import { CheckIcon, CopyIcon } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { DomainRecord } from '@/lib/api'
import { cn } from '@/lib/utils'

/** A value with its copy button. */
export function CopyValue({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="ghost"
      size="icon"
      className="size-7 shrink-0 text-muted-foreground"
      aria-label={copied ? 'Copied' : `Copy ${label}`}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 2000)
        } catch {
          // clipboard blocked: the value is selectable
        }
      }}
    >
      {copied ? <CheckIcon className="size-3.5 text-success" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
    </Button>
  )
}

/** DNS records to add or remove at a provider, with copy buttons. */
export function Records({ records, cloudflare, tone }: { records: DomainRecord[]; cloudflare: boolean; tone?: 'remove' }) {
  return (
    <div className={cn('overflow-hidden rounded-xl border bg-card', tone === 'remove' ? 'border-destructive-border' : 'border-border')}>
      <Table stackBelow={cloudflare ? 600 : 480} className="text-[14px]">
        <TableHeader className={tone === 'remove' ? 'bg-destructive-bg' : undefined}>
          <TableRow>
            <TableHead>Type</TableHead>
            <TableHead>Name</TableHead>
            <TableHead>Value</TableHead>
            {cloudflare ? <TableHead>Proxy</TableHead> : null}
          </TableRow>
        </TableHeader>
        <TableBody>
          {records.map((r) => (
            <TableRow key={`${r.kind} ${r.name} ${r.value}`}>
              <TableCell className="font-mono text-heading">{r.kind}</TableCell>
              <TableCell>
                <span className="inline-flex max-w-full items-center gap-1">
                  <span className="font-mono break-all text-heading select-all">{r.name}</span>
                  {tone === 'remove' ? null : <CopyValue text={r.name} label={`name ${r.name}`} />}
                </span>
              </TableCell>
              <TableCell>
                <span className="inline-flex max-w-full items-center gap-1">
                  <span className="font-mono break-all text-heading select-all">{r.value}</span>
                  {tone === 'remove' ? null : <CopyValue text={r.value} label={`value ${r.value}`} />}
                </span>
              </TableCell>
              {cloudflare ? <TableCell className="text-subtle">{tone === 'remove' || r.kind === 'TXT' ? '—' : 'DNS only'}</TableCell> : null}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  )
}
