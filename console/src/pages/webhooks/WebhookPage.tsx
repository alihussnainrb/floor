import { EllipsisIcon, SendIcon } from 'lucide-react'
import { useState } from 'react'
import { useNavigate, useParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { DetailState } from '@/components/layout/DetailState'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { toast } from '@/components/ui/toast'
import { Deliveries } from '@/components/webhooks/Deliveries'
import { EditEndpointDialog, SecretDialog } from '@/components/webhooks/EndpointDialogs'
import { endpointHealth, eventsLabel, formatRate, shortUrl, successRate } from '@/components/webhooks/shared'
import { errorMessage, type WebhookSecret } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useDeleteWebhook, useRotateWebhookSecret, useTestWebhook, useUpdateWebhook, useWebhooks } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatDate, formatWhen, plural } from '@/lib/utils'

/** Messages › Webhooks › one endpoint: what it was sent, which events it takes, and its secret. */
export function WebhookPage() {
  const slug = useProjectSlug() ?? ''
  const { id = '' } = useParams()
  const navigate = useNavigate()
  const confirm = useConfirm()
  const endpoints = useWebhooks(slug)
  const update = useUpdateWebhook()
  const test = useTestWebhook()
  const rotate = useRotateWebhookSecret()
  const remove = useDeleteWebhook()
  const [asking, setAsking] = useState<'rotate' | 'delete' | null>(null)
  const [editing, setEditing] = useState(false)
  const [secret, setSecret] = useState<WebhookSecret | null>(null)
  const [secretOpen, setSecretOpen] = useState(false)
  const list = endpoints.data ?? []
  const e = list.find((x) => x.id === id)
  usePaneCrumb(e ? new URL(e.url).host : undefined)

  if (!e) {
    return (
      <DetailState
        error={endpoints.error ?? (endpoints.data ? new Error('This endpoint is gone.') : null)}
        what="endpoint"
        back={{ to: paths.webhooks(slug), label: 'Back to Webhooks' }}
      />
    )
  }
  const health = endpointHealth(e)
  const rate = successRate(e)
  const toggle = () =>
    e.enabled
      ? void confirm({
          title: `Turn off ${shortUrl(e.url)}?`,
          description: "It stops getting events at once. What happens in the meantime isn't kept for later.",
          confirmLabel: 'Turn off',
          onConfirm: () => update.mutateAsync({ slug, id: e.id, body: { enabled: false } }),
        }).then((done) => (done ? toast.success('Endpoint is off') : null))
      : update.mutate({ slug, id: e.id, body: { enabled: true } }, { onSuccess: () => toast.success('Endpoint is on; events flow again') })

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={shortUrl(e.url)}
        description={
          <span className="flex flex-wrap items-center gap-2">
            <Badge tone={health.tone}>{health.label}</Badge>
            {e.description}
          </span>
        }
        actions={
          <>
            {e.enabled ? (
              <Button
                variant="secondary"
                disabled={test.isPending}
                onClick={() =>
                  void test.mutateAsync({ slug, id: e.id }).then(
                    () => toast.success('Test event queued', 'It shows in Deliveries in a moment.'),
                    (err: unknown) => toast.error('That didn’t work', errorMessage(err)),
                  )
                }
              >
                <SendIcon className="size-4" />
                Send a test
              </Button>
            ) : (
              <Button disabled={update.isPending} onClick={toggle}>
                Turn on
              </Button>
            )}
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon" aria-label="More for this endpoint">
                  <EllipsisIcon className="size-4" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={() => setEditing(true)}>Edit</DropdownMenuItem>
                <DropdownMenuItem onSelect={() => setAsking('rotate')}>Change the signing secret</DropdownMenuItem>
                {e.enabled ? <DropdownMenuItem onSelect={toggle}>Turn off</DropdownMenuItem> : null}
                <DropdownMenuSeparator />
                <DropdownMenuItem tone="danger" onSelect={() => setAsking('delete')}>
                  Delete endpoint
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </>
        }
      />
      {update.error ? <Alert tone="danger">{errorMessage(update.error)}</Alert> : null}

      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {e.enabled && e.failed ? (
            <Alert tone="danger">
              <span className="text-heading">{plural(e.failed, 'event')} never got through.</span>{' '}
              <span className="text-muted-foreground">Each was tried 8 times over a day. Fix the endpoint, then send them again below.</span>
            </Alert>
          ) : null}
          <Deliveries slug={slug} endpoints={list} only={e} />
        </div>

        <aside aria-label="About this endpoint" className="rail">
          <RailSection title="Last 24 hours">
            <dl className="m-0">
              <RailRow label="Delivered">
                {rate === null ? 'Nothing sent' : `${formatRate(rate)} of ${e.deliveries_24h.toLocaleString('en-GB')}`}
              </RailRow>
              <RailRow label="Retrying">{e.retrying.toLocaleString('en-GB')}</RailRow>
              <RailRow label="Last sent">{e.last_delivery_at ? formatWhen(e.last_delivery_at) : 'Never'}</RailRow>
            </dl>
          </RailSection>
          <RailSection title="Events" action={<Change what="which events it gets" onClick={() => setEditing(true)} />}>
            {eventsLabel(e.events) === 'All events' ? (
              <p className="m-0 text-ink">Every event</p>
            ) : (
              <ul className="m-0 flex list-none flex-col gap-1 p-0 font-mono text-[13px] text-heading">
                {e.events.map((x) => (
                  <li key={x}>{x}</li>
                ))}
              </ul>
            )}
          </RailSection>
          <RailSection
            title="Signing secret"
            action={<Change what="the signing secret" onClick={() => setAsking('rotate')} />}
          >
            <code className="block font-mono text-[13px] text-heading">whsec_••••••••{e.secret_hint}</code>
            <p className="m-0 mt-1.5 text-[13px] text-muted-foreground">
              Every request carries <span className="font-mono">Floor-Signature</span>, made with it.
            </p>
          </RailSection>
          <RailSection title="About">
            <dl className="m-0">
              <RailRow label="Added">{formatDate(e.created_at)}</RailRow>
              <RailRow label="By">{e.created_by}</RailRow>
            </dl>
          </RailSection>
        </aside>
      </div>

      <EditEndpointDialog endpoint={editing ? e : null} onOpenChange={(o) => (o ? null : setEditing(false))} />
      <ConfirmDialog
        open={asking === 'rotate'}
        onOpenChange={(o) => (o ? null : setAsking(null))}
        title="Change the signing secret?"
        description="The current one stops working at once: your backend refuses requests until it has the new one."
        confirmLabel="Change it"
        onConfirm={async () => {
          setSecret(await rotate.mutateAsync({ slug, id: e.id }))
          setSecretOpen(true)
        }}
      />
      <ConfirmDialog
        open={asking === 'delete'}
        onOpenChange={(o) => (o ? null : setAsking(null))}
        title="Delete this endpoint?"
        description={
          <>
            Floor stops sending events to <span className="font-mono">{shortUrl(e.url)}</span> and drops its deliveries, including ones still retrying.
          </>
        }
        confirmLabel="Delete endpoint"
        onConfirm={async () => {
          await remove.mutateAsync({ slug, id: e.id })
          navigate(paths.webhooks(slug))
        }}
      />
      <SecretDialog
        open={secretOpen}
        result={secret}
        title="New signing secret"
        description="The old one stopped working. Give your backend this one now."
        onClose={() => setSecretOpen(false)}
      />
    </div>
  )
}

function Change({ what, onClick }: { what: string; onClick: () => void }) {
  return (
    <button type="button" aria-label={`Change ${what}`} onClick={onClick} className="cursor-pointer text-[12.5px] text-muted-foreground hover:text-ink">
      Change
    </button>
  )
}
