import { Fragment, useState } from 'react'

import { useConfirm } from '@/components/Confirm'
import { LoadError } from '@/components/layout/LoadError'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { SkeletonRows } from '@/components/ui/skeleton'
import { ShowMore, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { DeliveryBadge, shortUrl } from '@/components/webhooks/shared'
import { type DeliveryStatus, errorMessage, type WebhookDelivery, type WebhookEndpoint } from '@/lib/api'
import { useDelivery, useDeliveryPages, useRedeliver, useRedeliverFailed } from '@/lib/queries'
import { cn, formatWhen, plural, whenIn } from '@/lib/utils'

const MAX_ATTEMPTS = 8

function codeTone(d: WebhookDelivery) {
  if (d.status === 'delivered') return 'text-success'
  if (d.status === 'failed') return 'text-destructive'
  return 'text-warning'
}

function Result({ d }: { d: WebhookDelivery }) {
  if (d.attempts === 0) return <span className="text-muted-foreground">queued</span>
  const what = d.last_status_code ?? (d.last_error === 'timeout' ? 'timeout' : 'no answer')
  const after =
    d.status === 'delivered'
      ? d.last_latency_ms !== null && d.last_latency_ms !== undefined
        ? `${d.last_latency_ms} ms`
        : ''
      : `try ${d.attempts} of ${MAX_ATTEMPTS}`
  return (
    <>
      <span className={cn('font-medium', codeTone(d))}>{what}</span>
      {after ? ` · ${after}` : null}
    </>
  )
}

/** What Floor sent, what came back, and sending it again. */
function DeliveryDetail({ d }: { d: WebhookDelivery }) {
  const detail = useDelivery(d.project, d.id)
  const redeliver = useRedeliver()
  const full = detail.data
  const path = (() => {
    try {
      const u = new URL(d.url)
      return u.pathname + u.search
    } catch {
      return d.url
    }
  })()
  const ok = d.status === 'delivered'
  const answered = d.attempts > 0

  return (
    <div className="grid min-w-0 gap-x-8 gap-y-4 @min-[700px]/pane:grid-cols-2">
      <div className="flex min-w-0 flex-col gap-3.5">
        <div>
          <div className="mb-1.5 text-[13px] text-muted-foreground">Sent</div>
          <pre className="m-0 rounded-lg border border-divider bg-card px-3 py-2.5 font-mono text-[12px] leading-relaxed break-all whitespace-pre-wrap text-heading">
            {`POST ${path}\nHost: ${new URL(d.url).host}\nFloor-Event: ${d.event}\nFloor-Delivery: ${d.id}`}
          </pre>
        </div>
        <div>
          <div className="mb-1.5 text-[13px] text-muted-foreground">
            {answered ? `Answer to try ${d.attempts} of ${MAX_ATTEMPTS}` : 'Answer'}
          </div>
          {answered ? (
            <ScrollArea className="rounded-lg border border-divider bg-card [&>[data-slot=scroll-area-viewport]]:max-h-[200px]">
              <pre className={cn('m-0 px-3 py-2.5 font-mono text-[12px] leading-relaxed break-all whitespace-pre-wrap', ok ? 'text-heading' : 'text-destructive')}>
                {[
                  [
                    d.last_status_code ? `HTTP ${d.last_status_code}` : d.last_error,
                    d.last_latency_ms !== null && d.last_latency_ms !== undefined ? `${d.last_latency_ms} ms` : null,
                  ]
                    .filter(Boolean)
                    .join(' · '),
                  full?.last_response || null,
                ]
                  .filter(Boolean)
                  .join('\n')}
              </pre>
            </ScrollArea>
          ) : (
            <p className="m-0 text-[14px] text-muted-foreground">Not sent yet.</p>
          )}
        </div>
        {redeliver.error ? <Alert tone="danger">{errorMessage(redeliver.error)}</Alert> : null}
        {d.status !== 'pending' ? (
          <div className="flex flex-wrap items-center gap-3">
            <Button variant="secondary" size="sm" disabled={redeliver.isPending} onClick={() => redeliver.mutate({ slug: d.project, id: d.id })}>
              {redeliver.isPending ? 'Queueing…' : d.status === 'retrying' ? 'Send now' : 'Send again'}
            </Button>
            {d.status === 'retrying' && d.next_attempt_at ? (
              <span className="text-[13px] text-muted-foreground">Next try {whenIn(d.next_attempt_at)}</span>
            ) : null}
          </div>
        ) : null}
      </div>
      <div className="min-w-0">
        <div className="mb-1.5 text-[13px] text-muted-foreground">Body</div>
        <ScrollArea className="rounded-lg border border-divider bg-card [&>[data-slot=scroll-area-viewport]]:max-h-[320px]">
          <pre className="m-0 px-3 py-2.5 font-mono text-[12px] leading-relaxed break-all whitespace-pre-wrap text-heading">
            {full ? JSON.stringify(full.body, null, 2) : detail.error ? errorMessage(detail.error) : 'Loading…'}
          </pre>
        </ScrollArea>
      </div>
    </div>
  )
}

const FILTERS: { value: DeliveryStatus | ''; label: string }[] = [
  { value: '', label: 'All' },
  { value: 'failed', label: 'Failed' },
  { value: 'retrying', label: 'Retrying' },
  { value: 'delivered', label: 'Delivered' },
]

/** The delivery log: every endpoint's, or one's. A row opens in place with what was sent and answered. */
export function Deliveries({ slug, endpoints, only }: { slug: string; endpoints: WebhookEndpoint[]; only?: WebhookEndpoint }) {
  const [status, setStatus] = useState<DeliveryStatus | ''>('')
  const [open, setOpen] = useState<string | null>(null)
  const deliveries = useDeliveryPages({ status: status || undefined, endpoint: only?.id }, slug)
  const redeliverFailed = useRedeliverFailed(slug)
  const confirm = useConfirm()
  const list = deliveries.data?.pages.flat() ?? []
  const of = only ? [only] : endpoints
  const failed = endpoints.reduce((n, e) => n + e.failed, 0)
  const counts: Partial<Record<DeliveryStatus | '', number>> = {
    failed: of.reduce((n, e) => n + e.failed, 0),
    retrying: of.reduce((n, e) => n + e.retrying, 0),
  }

  return (
    <Card className="gap-0 overflow-hidden p-0" aria-labelledby="wd-title">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-divider px-4 py-3">
        <h2 id="wd-title" className="m-0 mr-auto text-[14px] font-medium text-heading">
          Deliveries
        </h2>
        {failed ? (
          <Button
            variant="secondary"
            size="sm"
            disabled={redeliverFailed.isPending}
            onClick={() =>
              void confirm({
                title: `Send ${plural(failed, 'failed event')} again?`,
                description: `Each goes to its endpoint again${only && endpoints.length > 1 ? ', whichever endpoint that is' : ''}. A backend that already acted on one sees it twice; the delivery ID stays the same, so it can tell.`,
                confirmLabel: `Send ${failed}`,
                destructive: false,
                onConfirm: () => redeliverFailed.mutateAsync(),
              }).then((done) => (done ? toast.success(`${plural(failed, 'event')} queued again`) : null))
            }
          >
            {redeliverFailed.isPending ? 'Queueing…' : `Send ${failed} failed again`}
          </Button>
        ) : null}
        <ToggleGroup
          type="single"
          variant="segment"
          size="sm"
          aria-label="Which deliveries"
          value={status || 'all'}
          onValueChange={(v) => {
            if (!v) return
            setStatus(v === 'all' ? '' : (v as DeliveryStatus))
            setOpen(null)
          }}
        >
          {FILTERS.map((f) => (
            <ToggleGroupItem key={f.value || 'all'} value={f.value || 'all'}>
              {f.label}
              {counts[f.value] ? <span className="text-muted-foreground tabular-nums">{counts[f.value]!.toLocaleString('en-GB')}</span> : null}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      </div>

      {deliveries.isLoadingError ? (
        <LoadError error={deliveries.error} what="the deliveries" />
      ) : deliveries.isPending ? (
        <SkeletonRows rows={6} />
      ) : list.length === 0 ? (
        <p className="m-0 px-4 py-5 text-muted-foreground">
          {status ? `Nothing ${status}.` : 'Nothing sent yet. An event shows here as soon as an endpoint gets one.'}
        </p>
      ) : (
        <>
          <Table stackBelow={620} stack="lines" className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead>Event</TableHead>
                {only ? null : <TableHead>Endpoint</TableHead>}
                <TableHead>Answer</TableHead>
                <TableHead>When</TableHead>
                <TableHead className="text-right">Status</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((d) => {
                const isOpen = open === d.id
                const e = endpoints.find((x) => x.id === d.endpoint_id)
                return (
                  <Fragment key={d.id}>
                    <TableRow onClick={() => setOpen(isOpen ? null : d.id)} className={cn('cursor-pointer', isOpen && 'bg-active')}>
                      <TableCell>
                        <button type="button" aria-expanded={isOpen} className="cursor-pointer text-left font-mono text-[13px] text-heading">
                          {d.event}
                        </button>
                      </TableCell>
                      {only ? null : (
                        <TableCell className="max-w-[220px] truncate" title={shortUrl(d.url)}>
                          {e?.description || new URL(d.url).host}
                        </TableCell>
                      )}
                      <TableCell className="whitespace-nowrap">
                        <Result d={d} />
                      </TableCell>
                      <TableCell className="whitespace-nowrap text-muted-foreground tabular-nums">{formatWhen(d.created_at)}</TableCell>
                      <TableCell className="text-right">
                        <DeliveryBadge status={d.status} />
                      </TableCell>
                    </TableRow>
                    {isOpen ? (
                      <TableRow className="bg-inner">
                        <TableCell colSpan={only ? 4 : 5} className="py-4">
                          <DeliveryDetail d={d} />
                        </TableCell>
                      </TableRow>
                    ) : null}
                  </Fragment>
                )
              })}
            </TableBody>
          </Table>
          {deliveries.hasNextPage ? <ShowMore shown={list.length} busy={deliveries.isFetchingNextPage} onMore={() => void deliveries.fetchNextPage()} /> : null}
        </>
      )}
    </Card>
  )
}
