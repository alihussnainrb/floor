import { EllipsisIcon, RefreshCwIcon } from 'lucide-react'
import { useState } from 'react'

import { BlobBrowserDialog, LifecycleDialog } from '@/components/data/BlobDialogs'
import { projectColor } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { type BlobPrefix, errorMessage } from '@/lib/api'
import { useBlobStore, useScanBlobs } from '@/lib/queries'
import { formatBytes, formatWhen } from '@/lib/utils'

/** R2 charges $0.015 per GB-month after the first 10 GB. */
function r2Cost(bytes: number) {
  const gb = bytes / 1e9
  return Math.max(0, gb - 10) * 0.015
}

function lifecycle(p: BlobPrefix) {
  if (!p.rules.length) return <span className="text-muted-foreground">Keep forever</span>
  return p.rules
    .map((r) => `${r.prefix || 'everything'} after ${r.delete_after_days} days`)
    .join(' · ')
}

function BlobCard() {
  const store = useBlobStore()
  const scan = useScanBlobs()
  const [browsing, setBrowsing] = useState<string | null>(null)
  const [rules, setRules] = useState<BlobPrefix | null>(null)
  const s = store.data
  const used = s?.prefixes.filter((p) => (p.bytes ?? 0) > 0) ?? []

  return (
    <Card aria-labelledby="ds-blob" className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 px-5 pt-4 pb-1.5">
        <div>
          <h2 id="ds-blob" className="m-0 text-base font-bold text-heading">
            Blob storage
          </h2>
          {s?.configured ? (
            <div className="text-[13px] text-muted-foreground">
              {s.provider} · bucket <span className="font-mono">{s.bucket}</span>
              {s.total_bytes !== null ? ` · ${formatBytes(s.total_bytes)} in ${s.total_objects} files` : ''}
              {s.total_bytes !== null && s.provider.toLowerCase().includes('r2')
                ? ` · about $${r2Cost(s.total_bytes).toFixed(2)} a month`
                : ''}
            </div>
          ) : null}
        </div>
        {s?.configured ? (
          <div className="flex items-center gap-3">
            {s.scanned_at ? (
              <span className="text-[12px] text-muted-foreground">Counted {formatWhen(s.scanned_at)}</span>
            ) : null}
            <Button size="sm" variant="secondary" disabled={scan.isPending || !s.reachable} onClick={() => scan.mutate()}>
              <RefreshCwIcon className={`size-4 ${scan.isPending ? 'animate-spin' : ''}`} aria-hidden="true" />
              Count now
            </Button>
          </div>
        ) : null}
      </div>
      {store.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(store.error)}</p>
      ) : !s ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading storage…</p>
      ) : !s.configured ? (
        <p className="m-0 px-5 pb-5 text-[13px] text-subtle">
          Blob storage is off: add a <span className="font-mono">[data.blob]</span> section to
          floord&apos;s config (R2, Garage or any S3-compatible store).
        </p>
      ) : (
        <>
          {!s.reachable || scan.error ? (
            <div className="px-5 pb-2">
              <Alert tone="danger">
                {scan.error
                  ? errorMessage(scan.error)
                  : `Floor can't reach the bucket at ${s.endpoint}${s.error ? `: ${s.error}` : '.'}`}
              </Alert>
            </div>
          ) : null}
          {used.length ? (
            <div className="px-5 pt-1.5 pb-2.5">
              <div
                role="img"
                aria-label={`Storage split: ${used.map((p) => `${p.project} ${formatBytes(p.bytes ?? 0)}`).join(', ')}`}
                className="flex h-2.5 gap-0.5 overflow-hidden rounded-full"
              >
                {used.map((p) => (
                  <div key={p.project} style={{ flex: p.bytes ?? 0, background: projectColor(p.project) }} />
                ))}
              </div>
            </div>
          ) : null}
          <Table className="min-w-[640px] text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>Prefix</TableHead>
                <TableHead>Size</TableHead>
                <TableHead>Files</TableHead>
                <TableHead>Lifecycle</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {s.prefixes.map((p) => (
                <TableRow key={p.project}>
                  <TableCell className="font-mono font-semibold" style={{ color: projectColor(p.project) }}>
                    {p.project}/
                  </TableCell>
                  <TableCell>{p.bytes === null ? '—' : formatBytes(p.bytes)}</TableCell>
                  <TableCell>{p.objects === null ? '—' : p.objects.toLocaleString()}</TableCell>
                  <TableCell>{lifecycle(p)}</TableCell>
                  <TableCell className="w-12 py-1.5 text-right">
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button variant="ghost" size="icon" aria-label={`Actions for ${p.project}/`}>
                          <EllipsisIcon className="size-[18px]" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent>
                        <DropdownMenuItem onSelect={() => setBrowsing(p.project)}>Browse files</DropdownMenuItem>
                        <DropdownMenuItem onSelect={() => setRules(p)}>Lifecycle rules…</DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
          {s.total_bytes === null ? (
            <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-subtle">
              Floor counts usage every 15 minutes; it hasn&apos;t counted yet.
            </p>
          ) : null}
        </>
      )}
      <BlobBrowserDialog slug={browsing} onOpenChange={(o) => !o && setBrowsing(null)} />
      <LifecycleDialog prefix={rules} onOpenChange={(o) => !o && setRules(null)} />
    </Card>
  )
}

function Coming({ title, body }: { title: string; body: string }) {
  return (
    <Card className="gap-1.5 px-5 py-4">
      <div className="flex items-center justify-between gap-2">
        <h2 className="m-0 text-base font-bold text-heading">{title}</h2>
        <span className="text-[12px] font-semibold text-subtle">Phase 2c</span>
      </div>
      <p className="m-0 text-[13px] text-subtle">{body}</p>
    </Card>
  )
}

export function StorageTab() {
  return (
    <>
      <BlobCard />
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(480px,100%),1fr))] gap-4">
        <Coming
          title="Queues"
          body="Job queues in Postgres with retries and a dead-letter list: WhatsApp and email sends, webhook deliveries, OTA rollouts."
        />
        <Coming
          title="Cron"
          body="Schedules for workers and platform jobs, replacing per-product scheduler sidecars like street-lights' scheduler."
        />
      </div>
    </>
  )
}
