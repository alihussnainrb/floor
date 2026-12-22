import { PlusIcon, WebhookIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { CopyBlock } from '@/components/CopyBlock'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Deliveries } from '@/components/webhooks/Deliveries'
import { AddEndpointDialog, SecretDialog } from '@/components/webhooks/EndpointDialogs'
import { endpointHealth, eventsLabel, formatRate, shortUrl, successRate } from '@/components/webhooks/shared'
import { errorMessage, type WebhookSecret } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useWebhooks } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, plural } from '@/lib/utils'

/** Messages › Webhooks: where Floor posts events, and what became of each. */
export function Webhooks() {
  const slug = useProjectSlug() ?? ''
  const navigate = useNavigate()
  const endpoints = useWebhooks(slug)
  const [adding, setAdding] = useState(false)
  const [addKey, setAddKey] = useState(0)
  const [added, setAdded] = useState<WebhookSecret | null>(null)
  const [secretOpen, setSecretOpen] = useState(false)
  const list = endpoints.data ?? []
  const openAdd = () => {
    setAddKey((k) => k + 1)
    setAdding(true)
  }

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Webhooks"
        description="Floor posts events to your endpoints, signed, and retries until they answer 2xx."
        actions={
          list.length ? (
            <Button onClick={openAdd}>
              <PlusIcon className="size-4" />
              Add endpoint
            </Button>
          ) : null
        }
      />

      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {endpoints.error ? (
            <Card className="p-5 text-destructive">{errorMessage(endpoints.error)}</Card>
          ) : endpoints.isPending ? (
            <Card className="gap-0 overflow-hidden p-0">
              <SkeletonRows rows={3} />
            </Card>
          ) : list.length === 0 ? (
            <Card className="items-start gap-3 p-6">
              <span className="grid size-10 place-items-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
                <WebhookIcon className="size-5" />
              </span>
              <h2 className="m-0 text-[17px] font-medium text-heading">No endpoints yet</h2>
              <p className="m-0 max-w-[540px] text-muted-foreground">
                Give Floor a URL on your backend and it posts what happens there: devices going offline, rules firing, alerts, replies.
              </p>
              <Button onClick={openAdd}>
                <PlusIcon className="size-4" />
                Add endpoint
              </Button>
            </Card>
          ) : (
            <>
              <Card aria-labelledby="wh-list" className="gap-0 overflow-hidden p-0">
                <CardHeader className="border-b border-divider">
                  <CardTitle id="wh-list">Endpoints</CardTitle>
                  <span className="text-[13px] text-muted-foreground">{plural(list.length, 'endpoint')}</span>
                </CardHeader>
                <Table stackBelow={620} stack="lines" className="text-[14px]">
                  <TableHeader>
                    <TableRow>
                      <TableHead>Endpoint</TableHead>
                      <TableHead>Events</TableHead>
                      <TableHead className="text-right">Delivered, 24 h</TableHead>
                      <TableHead className="text-right">Status</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {list.map((e) => {
                      const health = endpointHealth(e)
                      const rate = successRate(e)
                      return (
                        <TableRow key={e.id} onClick={() => navigate(paths.webhook(slug, e.id))} className="cursor-pointer">
                          <TableCell className="max-w-[320px]">
                            <Link
                              to={paths.webhook(slug, e.id)}
                              onClick={(ev) => ev.stopPropagation()}
                              className={cn('block truncate font-mono text-[13px] no-underline', e.enabled ? 'text-heading' : 'text-muted-foreground')}
                            >
                              {shortUrl(e.url)}
                            </Link>
                            {e.description ? <span className="block truncate text-[13px] text-muted-foreground">{e.description}</span> : null}
                          </TableCell>
                          <TableCell className="max-w-[240px] text-muted-foreground">{eventsLabel(e.events)}</TableCell>
                          <TableCell data-suffix="delivered" className={cn('text-right tabular-nums', rate !== null && rate < 95 && 'text-warning')}>
                            {formatRate(rate)}
                          </TableCell>
                          <TableCell className="text-right">
                            <Badge tone={health.tone}>{health.label}</Badge>
                          </TableCell>
                        </TableRow>
                      )
                    })}
                  </TableBody>
                </Table>
              </Card>
              <Deliveries slug={slug} endpoints={list} />
            </>
          )}
        </div>
        <aside aria-label="About webhooks" className="rail">
          <RailSection title="Check the signature">
            <pre className="m-0 mb-2 overflow-auto rounded-lg border border-divider bg-inner px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`Floor-Signature: t=<time>,
  v1=hex(HMAC-SHA256(secret,
     "<t>.<body>"))`}
            </pre>
            <p className="m-0 text-[13px] text-muted-foreground">Refuse a request older than 5 minutes. Each endpoint has its own secret.</p>
          </RailSection>
          <RailSection title="Retries">
            <dl className="m-0">
              <RailRow label="Tries">Up to 8</RailRow>
              <RailRow label="Over">About 24 hours</RailRow>
              <RailRow label="Then">Failed, until you send it again</RailRow>
            </dl>
          </RailSection>
          <RailSection title="Try it on your computer">
            <CopyBlock text="floor webhooks receive" label="the receive command" />
            <p className="m-0 mt-2 text-[13px] text-muted-foreground">Prints each delivery and checks its signature.</p>
          </RailSection>
        </aside>
      </div>

      <AddEndpointDialog
        key={addKey}
        open={adding}
        onOpenChange={setAdding}
        onCreated={(result) => {
          setAdded(result)
          setSecretOpen(true)
        }}
      />
      <SecretDialog
        open={secretOpen}
        result={added}
        title="Endpoint added"
        description={added ? `Floor posts ${eventsLabel(added.endpoint.events).replace('All events', 'every event')} to ${shortUrl(added.endpoint.url)}. Copy its signing secret now.` : ''}
        onClose={() => {
          setSecretOpen(false)
          if (added) navigate(paths.webhook(slug, added.endpoint.id))
        }}
      />
    </div>
  )
}
