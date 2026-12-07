import { useState } from 'react'

import { useConfirm } from '@/components/Confirm'
import { ScrollArea } from '@/components/ui/scroll-area'
import { toast } from '@/components/ui/toast'
import { MasterDetail } from '@/components/layout/MasterDetail'
import { DeliveryBadge, WebhooksHeader, shortUrl } from '@/components/webhooks/shared'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import {
  type DeliveryStatus,
  errorMessage,
  type WebhookDelivery,
  type WebhookEndpoint,
} from '@/lib/api'
import { useDeliveries, useDelivery, useRedeliver, useRedeliverFailed, useWebhooks } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatClock, formatTime } from '@/lib/utils'
import { useForgetGone } from '@/lib/picked'

const MAX_ATTEMPTS = 8

/**
 * "sl · street-lights backend": the project and the endpoint's description, else its host. On a
 * project's page, without the project.
 */
function endpointName(d: WebhookDelivery, endpoints: WebhookEndpoint[], scoped: boolean) {
  const e = endpoints.find((x) => x.id === d.endpoint_id)
  const label = e?.description || new URL(d.url).host
  return scoped ? label : `${d.project} · ${label}`
}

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
      : d.status === 'failed'
        ? `${d.attempts} of ${MAX_ATTEMPTS} attempts`
        : d.next_attempt_at
          ? `retry ${d.attempts} at ${formatTime(d.next_attempt_at)}`
          : 'retrying'
  return (
    <>
      <span className={cn('font-medium', codeTone(d))}>{what}</span>
      {after ? ` · ${after}` : null}
    </>
  )
}

/** `pin` keeps this delivery selected while its status changes. */
function DeliveryDetail({ d, pin }: { d: WebhookDelivery; pin: () => void }) {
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
    <aside
      aria-labelledby="wd-detail"
      className="flex min-w-0 flex-[1_1_360px] flex-col gap-3 rounded-xl border border-border bg-white px-5 py-[18px]"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h2 id="wd-detail" className="m-0 font-mono text-base font-medium break-all text-heading">
            {d.event}
          </h2>
          <div className="text-[14px] break-all text-muted-foreground">
            {d.event_id} · {formatClock(d.created_at)}
          </div>
        </div>
        <DeliveryBadge status={d.status} />
      </div>

      <div>
        <div className="mb-1 text-[14px] font-medium text-heading">Request headers</div>
        <pre className="m-0 rounded-lg border border-border bg-background px-3 py-2.5 font-mono text-[12px] break-all whitespace-pre-wrap text-heading">
          {`POST ${path}\nHost: ${new URL(d.url).host}\nFloor-Event: ${d.event}\nFloor-Delivery: ${d.id}\nFloor-Signature: t=<sent at>,v1=<HMAC-SHA256, signed per attempt>`}
        </pre>
      </div>

      <div>
        <div className="mb-1 text-[14px] font-medium text-heading">Payload</div>
        <ScrollArea className="rounded-lg bg-[#1E2621] [&>[data-slot=scroll-area-viewport]]:max-h-[320px]">
          <pre className="m-0 px-3 py-2.5 font-mono text-[12px] break-all whitespace-pre-wrap text-[#E4E8E4]">
            {full ? JSON.stringify(full.body, null, 2) : detail.error ? errorMessage(detail.error) : 'Loading…'}
          </pre>
        </ScrollArea>
      </div>

      <div>
        <div className="mb-1 text-[14px] font-medium text-heading">
          {answered ? `Last response · attempt ${d.attempts} of ${MAX_ATTEMPTS}` : 'Last response'}
        </div>
        {answered ? (
          <ScrollArea
            className={cn(
              'rounded-lg border [&>[data-slot=scroll-area-viewport]]:max-h-[200px]',
              ok ? 'border-success-border bg-success-bg text-heading' : 'border-destructive-border bg-[#FFFBFA] text-[#7A271A]',
            )}
          >
            <pre className="m-0 px-3 py-2.5 font-mono text-[12px] break-all whitespace-pre-wrap">
              {[
                [
                  d.last_status_code ? `HTTP ${d.last_status_code}` : d.last_error,
                  d.last_latency_ms !== null && d.last_latency_ms !== undefined
                    ? `${d.last_latency_ms} ms`
                    : null,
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
        {d.status === 'retrying' && d.next_attempt_at ? (
          <p className="m-0 mt-1 text-[13px] text-muted-foreground">
            Next attempt at {formatClock(d.next_attempt_at)}.
          </p>
        ) : null}
      </div>

      {redeliver.error ? <Alert tone="danger">{errorMessage(redeliver.error)}</Alert> : null}
      {d.status !== 'pending' ? (
        <Button
          disabled={redeliver.isPending}
          onClick={() => {
            pin()
            redeliver.mutate({ slug: d.project, id: d.id })
          }}
        >
          {redeliver.isPending ? 'Queueing…' : ok ? 'Send again' : 'Redeliver now'}
        </Button>
      ) : null}
    </aside>
  )
}

const FILTERS: { value: DeliveryStatus | ''; label: string }[] = [
  { value: '', label: 'All' },
  { value: 'failed', label: 'Failed' },
  { value: 'retrying', label: 'Retrying' },
  { value: 'delivered', label: 'Delivered' },
]

export function DeliveriesTab() {
  // On a project's page, only its own endpoints and deliveries.
  const scoped = useProjectSlug()
  const [status, setStatus] = useState<DeliveryStatus | ''>('')
  const [picked, setPicked] = useState<string | null>(null)
  const endpoints = useWebhooks(scoped)
  const deliveries = useDeliveries(status, scoped)
  const redeliverFailed = useRedeliverFailed(scoped)
  const confirm = useConfirm()
  const redeliver = useRedeliver()
  const eps = (endpoints.data ?? []).filter((e) => !scoped || e.project === scoped)
  const list = (deliveries.data ?? []).filter((d) => !scoped || d.project === scoped)
  const total = eps.reduce((n, e) => n + e.deliveries_24h, 0)
  const failed = eps.reduce((n, e) => n + e.failed, 0)
  const retrying = eps.reduce((n, e) => n + e.retrying, 0)
  // A picked delivery that leaves the list (redelivered out of the filter) closes the detail
  // rather than handing it to another row, where a second tap would act on the wrong one.
  const pickedRow = picked !== null ? list.find((d) => d.id === picked) : undefined
  // Forgotten as '' (nothing), not null (the default row): the detail stays closed.
  useForgetGone(picked || null, deliveries.data ? list.map((d) => d.id) : undefined, () => setPicked(''))
  const selected = picked !== null ? pickedRow : (list.find((d) => d.status === 'failed') ?? list[0])
  const counts: Partial<Record<DeliveryStatus, number>> = { failed, retrying }

  return (
    <>
      <WebhooksHeader
        description={
          <>
            {total.toLocaleString('en-US')} {total === 1 ? 'delivery' : 'deliveries'} finished in the
            last 24 hours · {failed} failed · {retrying} retrying
          </>
        }
        actions={
          // It requeues every project's failed deliveries, so not on a project's page.
          failed > 0 ? (
            <Button
              variant="secondary"
              disabled={redeliverFailed.isPending}
              onClick={() =>
                void confirm({
                  title: `Redeliver ${failed} failed ${failed === 1 ? 'event' : 'events'}?`,
                  description:
                    'Each goes to its endpoint again. A product that already acted on one will see it twice; check it handles duplicates (the delivery id stays the same).',
                  confirmLabel: `Redeliver ${failed}`,
                  destructive: false,
                  onConfirm: () => redeliverFailed.mutateAsync(),
                }).then((done) => (done ? toast.success(`${failed} queued for redelivery`) : null))
              }
            >
              {redeliverFailed.isPending ? 'Queueing…' : `Redeliver ${failed} failed`}
            </Button>
          ) : null
        }
      />

      <div role="group" aria-label="Status filter" className="flex flex-wrap gap-2">
        {FILTERS.map((f) => {
          const on = status === f.value
          const n = f.value ? counts[f.value] : undefined
          return (
            <button
              key={f.value || 'all'}
              type="button"
              aria-pressed={on}
              onClick={() => {
                setStatus(f.value)
                setPicked(null)
              }}
              className={cn(
                'min-h-9 cursor-pointer rounded-full border px-3.5 font-[inherit]',
                on
                  ? 'border-accent-border bg-accent font-medium text-accent-foreground'
                  : 'border-input bg-white text-foreground hover:bg-muted',
              )}
            >
              {f.label}
              {n ? ` · ${n}` : ''}
            </button>
          )
        })}
      </div>

      {deliveries.error ? <Alert tone="danger">{errorMessage(deliveries.error)}</Alert> : null}
      {redeliverFailed.error ? (
        <Alert tone="danger">{errorMessage(redeliverFailed.error)}</Alert>
      ) : null}

      {deliveries.isSuccess && list.length === 0 ? (
        <Card className="px-6 py-8 text-subtle">
          {status
            ? `No ${status} deliveries.`
            : scoped
              ? "Nothing delivered yet. Events show here as soon as one of this project's endpoints gets one."
              : 'Nothing delivered yet. Events show here as soon as a project with an endpoint has one.'}
        </Card>
      ) : null}

      {list.length ? (
        <MasterDetail
          title="Delivery"
          open={!!selected}
          sheetOpen={!!pickedRow}
          onClose={() => setPicked(null)}
          detail={selected ? <DeliveryDetail key={selected.id} d={selected} pin={() => setPicked(selected.id)} /> : null}
          list={
          <Card aria-label="Deliveries" className="min-w-0 flex-[999_1_560px] overflow-hidden">
            <Table stackBelow={620}>
              <TableHeader>
                <TableRow>
                  <TableHead>Time</TableHead>
                  <TableHead>Event</TableHead>
                  <TableHead>Endpoint</TableHead>
                  <TableHead>Result</TableHead>
                  <TableHead>
                    <span className="sr-only">Action</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {list.map((d) => (
                  <TableRow
                    key={d.id}
                    aria-selected={selected?.id === d.id}
                    onClick={() => setPicked(d.id)}
                    className={cn('cursor-pointer', selected?.id === d.id ? 'bg-[#F3FAFC]' : '')}
                  >
                    <TableCell className="py-2.5 font-mono">{formatClock(d.created_at)}</TableCell>
                    <TableCell className="py-2.5 font-mono">
                      <button
                        type="button"
                        onClick={() => setPicked(d.id)}
                        className="cursor-pointer border-0 bg-transparent p-0 text-left font-mono text-heading"
                      >
                        {d.event}
                      </button>
                    </TableCell>
                    <TableCell className="py-2.5" title={shortUrl(d.url)}>
                      {endpointName(d, eps, !!scoped)}
                    </TableCell>
                    <TableCell className="py-2.5">
                      <Result d={d} />
                    </TableCell>
                    <TableCell className="py-2.5">
                      {d.status === 'failed' ? (
                        <Button
                          variant="secondary"
                          size="sm"
                          className="min-h-8 px-2.5"
                          disabled={redeliver.isPending}
                          onClick={(ev) => {
                            ev.stopPropagation()
                            setPicked(d.id)
                            redeliver.mutate({ slug: d.project, id: d.id })
                          }}
                        >
                          Redeliver
                        </Button>
                      ) : d.status === 'retrying' ? (
                        <DeliveryBadge status="retrying" />
                      ) : null}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </Card>
          }
        />
      ) : null}
    </>
  )
}
