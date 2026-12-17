import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { useConfirm } from '@/components/Confirm'
import { SaveState } from '@/components/SaveState'
import { toast } from '@/components/ui/toast'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { projectColor } from '@/components/ProjectAvatar'
import { AddEndpointDialog, EditEndpointDialog, SecretDialog } from '@/components/webhooks/EndpointDialogs'
import { EventPicker, WebhooksHeader, endpointHealth, eventsLabel, formatRate, shortUrl, successRate } from '@/components/webhooks/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type WebhookEndpoint, type WebhookSecret } from '@/lib/api'
import { useDeleteWebhook, useRotateWebhookSecret, useTestWebhook, useUpdateWebhook, useWebhooks } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatTime, formatWhen } from '@/lib/utils'
import { useForgetGone } from '@/lib/picked'

function EndpointDetail({ endpoint: e, onEdit, onRotated }: { endpoint: WebhookEndpoint; onEdit: () => void; onRotated: (r: WebhookSecret) => void }) {
  const update = useUpdateWebhook()
  const events = useUpdateWebhook()
  const scoped = useProjectSlug()
  const confirm = useConfirm()
  const test = useTestWebhook()
  const rotate = useRotateWebhookSecret()
  const remove = useDeleteWebhook()
  const [asking, setAsking] = useState<'rotate' | 'delete' | null>(null)
  const [tested, setTested] = useState(false)
  const health = endpointHealth(e)
  const error = update.error ?? test.error

  const subtitle =
    e.failed > 0 ? (
      <div className="text-[14px] font-medium text-destructive">
        {e.failed} {e.failed === 1 ? 'delivery' : 'deliveries'} failed after 8 attempts; redeliver them from the delivery log
      </div>
    ) : e.retrying > 0 ? (
      <div className="text-[14px] font-medium text-warning">
        {e.retrying} {e.retrying === 1 ? 'delivery' : 'deliveries'} retrying
      </div>
    ) : (
      <div className="text-[14px] text-subtle">
        {e.description || 'No description'} · added by {e.created_by}
      </div>
    )

  return (
    <aside aria-labelledby="we-detail" className="flex min-w-0 flex-col gap-3.5 rounded-xl border border-border bg-card px-5 py-[18px]">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h2 id="we-detail" className="m-0 text-base font-medium break-all text-heading">
            {shortUrl(e.url)}
          </h2>
          {subtitle}
        </div>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon" aria-label="Endpoint actions">
              <EllipsisIcon className="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={onEdit}>Edit URL and description</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem tone="danger" onSelect={() => setAsking('delete')}>
              Delete endpoint
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>

      <div className="flex flex-col gap-1.5">
        <span className="text-[14px] font-medium text-heading">Signing secret</span>
        <div className="flex gap-2">
          <code className="flex-1 rounded-md border border-border bg-background px-2.5 py-2 font-mono text-[13px]">whsec_••••••••{e.secret_hint}</code>
          <Button variant="secondary" onClick={() => setAsking('rotate')}>
            Rotate
          </Button>
        </div>
        <span className="text-[13px] text-muted-foreground">
          Verify the <span className="font-mono">Floor-Signature</span> header with HMAC-SHA256.
        </span>
      </div>

      {/* Each tick saves at once: the assistant asks first. */}
      <div className="contents" data-agent-confirm="Changes which events this endpoint is sent">
        <EventPicker
          idPrefix={`we-${e.id}`}
          value={e.events}
          disabled={events.isPending}
          onChange={(list) => events.mutate({ slug: e.project, id: e.id, body: { events: list } })}
        />
      </div>
      <div className="-mt-2 min-h-5 text-right">
        <SaveState m={events} />
      </div>

      <div className="rounded-lg bg-background px-3 py-2.5 text-[14px] text-subtle">
        Retries with backoff for 24 hours (8 attempts). After that the delivery is marked failed and can be redelivered by hand.
      </div>

      {error ? <Alert tone="danger">{errorMessage(error)}</Alert> : null}
      {tested && !test.error ? <Alert tone="info">Test event queued. It shows in the delivery log in a moment.</Alert> : null}

      <div className="flex flex-wrap gap-2">
        <Button
          className="flex-1"
          disabled={!e.enabled || test.isPending}
          aria-describedby={e.enabled ? undefined : `we-why-${e.id}`}
          onClick={async () => {
            setTested(false)
            const ok = await test.mutateAsync({ slug: e.project, id: e.id }).catch(() => null)
            if (ok) setTested(true)
          }}
        >
          {test.isPending ? 'Sending…' : 'Send test event'}
        </Button>
        <Button
          className="flex-1"
          variant={e.enabled ? 'danger-outline' : 'secondary'}
          disabled={update.isPending}
          onClick={() =>
            e.enabled
              ? void confirm({
                  title: `Disable ${shortUrl(e.url)}?`,
                  description: `${scoped ? 'The backend' : e.project} stops receiving events here at once. Events in the meantime aren't queued for later; enable it again to resume.`,
                  confirmLabel: 'Disable endpoint',
                  onConfirm: () => update.mutateAsync({ slug: e.project, id: e.id, body: { enabled: false } }),
                }).then((done) => (done ? toast.success('Endpoint disabled') : null))
              : update.mutate({ slug: e.project, id: e.id, body: { enabled: true } }, { onSuccess: () => toast.success('Endpoint enabled; events flow again') })
          }
        >
          {update.isPending ? 'Saving…' : e.enabled ? 'Disable' : 'Enable'}
        </Button>
      </div>
      {e.enabled ? null : (
        <p id={`we-why-${e.id}`} className="-mt-2 m-0 text-[13px] text-muted-foreground">
          Enable the endpoint to send a test event.
        </p>
      )}
      <p className="m-0 text-[13px] text-muted-foreground">
        Status: {health.label}. Created {formatWhen(e.created_at)}.
      </p>

      <ConfirmDialog
        open={asking === 'rotate'}
        onOpenChange={(open) => (open ? null : setAsking(null))}
        title="Rotate the signing secret?"
        description={
          <>
            The current secret stops working at once: requests signed with the new one fail verification until the {scoped ? '' : `${e.project} `}backend has
            it.
          </>
        }
        confirmLabel="Rotate secret"
        onConfirm={async () => {
          const r = await rotate.mutateAsync({ slug: e.project, id: e.id })
          onRotated(r)
        }}
      />
      <ConfirmDialog
        open={asking === 'delete'}
        onOpenChange={(open) => (open ? null : setAsking(null))}
        title="Delete this endpoint?"
        description={
          <>
            Floor stops sending events to <span className="font-mono">{shortUrl(e.url)}</span> and drops its delivery log, including deliveries still retrying.
          </>
        }
        confirmLabel="Delete endpoint"
        onConfirm={() => remove.mutateAsync({ slug: e.project, id: e.id })}
      />
    </aside>
  )
}

export function EndpointsTab() {
  // On a project's page, only its own endpoints.
  const scoped = useProjectSlug()
  const endpoints = useWebhooks(scoped)
  const [picked, setPicked] = useState<string | null>(null)
  const [adding, setAdding] = useState(false)
  const [addKey, setAddKey] = useState(0)
  const [editing, setEditing] = useState<WebhookEndpoint | null>(null)
  const [secret, setSecret] = useState<{ result: WebhookSecret; rotated: boolean } | null>(null)
  const [secretOpen, setSecretOpen] = useState(false)
  const list = (endpoints.data ?? []).filter((e) => !scoped || e.project === scoped)
  useForgetGone(picked, endpoints.data ? list.map((e) => e.id) : undefined, () => setPicked(null))
  const openAdd = () => {
    setAddKey((k) => k + 1)
    setAdding(true)
  }
  // Default to the endpoint that needs attention, else the first.
  const selected = list.find((e) => e.id === picked) ?? list.find((e) => e.enabled && e.failed > 0) ?? list[0]

  return (
    <div className="flex flex-col gap-6">
      <WebhooksHeader
        description={
          scoped
            ? "Floor tells this project's backend what happened: device events now, incoming messages and alerts as they ship. Every request is signed, retried for 24 hours and logged."
            : 'Floor tells products what happened: device events now, incoming messages and alerts as they ship. Every request is signed, retried for 24 hours and logged.'
        }
        actions={
          <Button onClick={openAdd}>
            <PlusIcon className="size-4" />
            Add endpoint
          </Button>
        }
      />

      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {endpoints.error ? <Alert tone="danger">{errorMessage(endpoints.error)}</Alert> : null}

          {endpoints.isSuccess && list.length === 0 ? (
            <Card className="flex flex-col items-start gap-3 px-6 py-8">
              <h2 className="m-0 text-base font-medium">No endpoints yet</h2>
              <p className="m-0 max-w-[560px] text-subtle">
                Add {scoped ? 'the backend' : 'a product backend'}&apos;s URL and Floor will post device events to it, signed and retried. Use{' '}
                <span className="font-mono">floor webhooks receive</span> to try it locally.
              </p>
              <Button onClick={openAdd}>
                <PlusIcon className="size-4" />
                Add endpoint
              </Button>
            </Card>
          ) : null}

          {list.length ? (
            <div className="flex flex-col gap-5">
              <Card aria-label="Endpoints" className="min-w-0 overflow-hidden">
                <Table stackBelow={640}>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Endpoint</TableHead>
                      <TableHead>Events</TableHead>
                      <TableHead>Success, 24 h</TableHead>
                      <TableHead>Status</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {list.map((e) => {
                      const health = endpointHealth(e)
                      const rate = successRate(e)
                      const active = selected?.id === e.id
                      return (
                        <TableRow
                          key={e.id}
                          aria-selected={active}
                          onClick={() => setPicked(e.id)}
                          className={cn('cursor-pointer', active ? 'bg-active' : health.tone === 'danger' ? 'bg-destructive-bg' : '')}
                        >
                          <TableCell>
                            <button
                              type="button"
                              onClick={() => setPicked(e.id)}
                              className={cn(
                                'cursor-pointer border-0 bg-transparent p-0 text-left font-mono break-all',
                                e.enabled ? 'text-heading' : 'text-subtle',
                              )}
                            >
                              {shortUrl(e.url)}
                            </button>
                            <div className="text-muted-foreground">
                              {scoped ? null : (
                                <>
                                  <span className="font-mono" style={{ color: projectColor(e.project) }}>
                                    {e.project}
                                  </span>{' '}
                                  ·{' '}
                                </>
                              )}
                              {e.last_delivery_at ? `last ${formatTime(e.last_delivery_at)}` : 'never delivered'}
                            </div>
                          </TableCell>
                          <TableCell className={e.enabled ? '' : 'text-subtle'}>{eventsLabel(e.events)}</TableCell>
                          <TableCell
                            className={cn(rate !== null && rate < 95 ? 'font-medium text-destructive' : '', rate === null ? 'text-muted-foreground' : '')}
                          >
                            {formatRate(rate)}
                          </TableCell>
                          <TableCell>
                            <Badge tone={health.tone}>{health.label}</Badge>
                          </TableCell>
                        </TableRow>
                      )
                    })}
                  </TableBody>
                </Table>
              </Card>
              {selected ? (
                <EndpointDetail
                  key={selected.id}
                  endpoint={selected}
                  onEdit={() => setEditing(selected)}
                  onRotated={(result) => {
                    setSecret({ result, rotated: true })
                    setSecretOpen(true)
                  }}
                />
              ) : null}
            </div>
          ) : null}
        </div>
        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Check the signature</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`Floor-Signature: t=<time>,
  v1=hex(HMAC-SHA256(secret,
     "<t>.<body>"))`}
            </pre>
            <span className="text-[13px] text-faint">Refuse old timestamps, so a captured request can't be replayed. Each endpoint has its own secret.</span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Retries</h3>
            <span className="text-[13.5px] text-muted-foreground">
              A 2xx within 10 seconds counts as delivered. Otherwise Floor tries 8 times over about 24 hours, from 30 s to 15 h apart, then marks it failed;
              redeliver it from the delivery log.
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Try it locally</h3>
            <code className="font-mono text-[12.5px] text-ink">floor webhooks receive</code>
            <span className="text-[13px] text-faint">Runs an endpoint on your computer that prints each delivery and checks its signature.</span>
          </section>
        </aside>
      </div>

      <AddEndpointDialog
        key={addKey}
        open={adding}
        onOpenChange={setAdding}
        onCreated={(result) => {
          setPicked(result.endpoint.id)
          setSecret({ result, rotated: false })
          setSecretOpen(true)
        }}
      />
      <EditEndpointDialog endpoint={editing} onOpenChange={(open) => (open ? null : setEditing(null))} />
      <SecretDialog
        open={secretOpen}
        result={secret?.result ?? null}
        title={secret?.rotated ? 'New signing secret' : 'Endpoint added'}
        description={
          secret?.rotated
            ? 'The previous secret stopped working. Update the product backend now.'
            : secret
              ? `Floor will post ${eventsLabel(secret.result.endpoint.events).toLowerCase()}${scoped ? '' : ` for ${secret.result.endpoint.project}`} to ${shortUrl(secret.result.endpoint.url)}. Copy the signing secret now.`
              : ''
        }
        onClose={() => setSecretOpen(false)}
      />
    </div>
  )
}
