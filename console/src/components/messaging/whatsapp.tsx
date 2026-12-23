import { CheckIcon } from 'lucide-react'

import { CopyBlock } from '@/components/CopyBlock'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Stat, Stats } from '@/components/ui/stats'
import { errorMessage, type MessageProvider, type WhatsappNumber } from '@/lib/api'
import { useCheckWhatsapp } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

const tones = {
  connected: 'success',
  pending: 'warning',
  flagged: 'warning',
  restricted: 'danger',
  unreachable: 'danger',
} as const

const labels = {
  connected: 'Connected',
  pending: 'Setup not finished',
  flagged: 'Flagged by Meta',
  restricted: 'Restricted',
  unreachable: 'Can’t reach Meta',
} as const

/** The number as Meta shows it, or its ID until Meta has said. */
export function numberLabel(n: WhatsappNumber) {
  return n.display_phone_number ?? `Number ${n.phone_number_id}`
}

/** What it means and what to do. */
function statusNote(n: WhatsappNumber) {
  switch (n.status) {
    case 'pending':
      return 'Register the number in WhatsApp Manager, then check again'
    case 'flagged':
      return 'Low quality: send less, and only to people who expect it'
    case 'restricted':
      return 'Meta stopped this number sending: see WhatsApp Manager'
    case 'unreachable':
      return n.last_error ?? 'Check the token and IDs'
    default:
      return null
  }
}

export function NumberBadge({ n }: { n: WhatsappNumber }) {
  return <Badge tone={tones[n.status]}>{labels[n.status]}</Badge>
}

/** Sends over the last 7 days, for the providers list. */
export function SentThisWeek({ n }: { n: WhatsappNumber }) {
  return (
    <span className="text-[14px] whitespace-nowrap text-subtle tabular-nums">
      {n.sent_7d.toLocaleString('en-US')} sent · {n.replies_7d.toLocaleString('en-US')} {n.replies_7d === 1 ? 'reply' : 'replies'}, 7 days
    </span>
  )
}

function pct(part: number, whole: number) {
  return whole > 0 ? `${Math.round((part / whole) * 100)}%` : '—'
}

function Done({ at, done, todo }: { at: string | null; done: string; todo: string }) {
  return at ? (
    <span className="inline-flex items-center gap-1.5 text-[14px] text-success">
      <CheckIcon className="size-4" aria-hidden="true" />
      {done} {formatWhen(at)}
    </span>
  ) : (
    <span className="text-[14px] text-warning-ink">{todo}</span>
  )
}

/** Where Meta sends the number's messages: the callback URL and verify token for the Meta app. */
function WebhookCard({ n }: { n: WhatsappNumber }) {
  return (
    <Card aria-labelledby="wa-webhook">
      <CardHeader>
        <div className="flex min-w-0 flex-col gap-1">
          <CardTitle id="wa-webhook">Webhook</CardTitle>
          <CardDescription>
            In the Meta app, open WhatsApp › Configuration, choose Edit under Webhook, and paste these two. Then, under Webhook fields,
            subscribe to <span className="font-mono">messages</span>.
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 p-4">
        <div className="flex flex-col gap-1.5">
          <span className="text-[14px] font-medium text-heading">Callback URL</span>
          <CopyBlock text={n.webhook_url} label="callback URL" />
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="text-[14px] font-medium text-heading">Verify token</span>
          <CopyBlock text={n.verify_token} label="verify token" />
        </div>
        <dl className="m-0 grid grid-cols-[150px_1fr] gap-x-3 gap-y-1.5 text-[14px]">
          <dt className="text-muted-foreground">Callback URL</dt>
          <dd className="m-0">
            <Done at={n.webhook_verified_at} done="Verified by Meta" todo="Meta hasn’t verified it yet" />
          </dd>
          <dt className="text-muted-foreground">App subscribed</dt>
          <dd className="m-0">
            <Done at={n.subscribed_at} done="Subscribed" todo="Not yet: check the number again" />
          </dd>
          <dt className="text-muted-foreground">Last webhook</dt>
          <dd className="m-0">{n.last_event_at ? formatWhen(n.last_event_at) : <span className="text-subtle">None yet</span>}</dd>
        </dl>
        <p className="m-0 text-[14px] text-subtle">
          Floor checks every webhook&apos;s <span className="font-mono">X-Hub-Signature-256</span> with the app secret and drops any that
          don&apos;t match.
        </p>
      </CardContent>
    </Card>
  )
}

/** The number at Meta, how it's sending, and a button to ask Meta again. */
function StatusCard({ slug, p, n }: { slug: string; p: MessageProvider; n: WhatsappNumber }) {
  const check = useCheckWhatsapp()
  const note = statusNote(n)
  return (
    <Card aria-labelledby="wa-status">
      <CardHeader className="border-b border-divider">
        <div className="min-w-0">
          <CardTitle id="wa-status">The number at Meta</CardTitle>
          {note ? <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">{note}</p> : null}
        </div>
        <Button size="sm" variant="secondary" disabled={check.isPending} onClick={() => check.mutate({ slug, id: p.id })}>
          {check.isPending ? 'Checking…' : 'Check with Meta'}
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 p-4">
        {check.error ? <Alert tone="danger">{errorMessage(check.error)}</Alert> : null}
        <Stats label="The last 7 days">
          <Stat label="Sent, 7 days" value={n.sent_7d.toLocaleString('en-GB')} />
          <Stat label="Delivered" value={pct(n.delivered_7d, n.sent_7d)} foot={n.sent_7d ? `${n.delivered_7d.toLocaleString('en-GB')} of them` : undefined} />
          <Stat label="Replies" value={n.replies_7d.toLocaleString('en-GB')} />
          <Stat label="Failed" value={n.failed_7d.toLocaleString('en-GB')} />
        </Stats>
        {n.last_error && n.status !== 'unreachable' ? <Alert tone="warning">Last error from Meta: {n.last_error}</Alert> : null}
        <dl className="m-0 grid grid-cols-[150px_1fr] gap-x-3 gap-y-1.5 text-[14px]">
          <dt className="text-muted-foreground">Phone</dt>
          <dd className="m-0 font-mono">{n.display_phone_number ?? '—'}</dd>
          {n.verified_name ? (
            <>
              <dt className="text-muted-foreground">Display name</dt>
              <dd className="m-0 break-words">
                {n.verified_name}
                {n.name_status ? <span className="text-muted-foreground"> · {n.name_status.toLowerCase().replace(/_/g, ' ')}</span> : null}
              </dd>
            </>
          ) : null}
          {n.quality_rating ? (
            <>
              <dt className="text-muted-foreground">Quality</dt>
              <dd className="m-0">{n.quality_rating.toLowerCase()}</dd>
            </>
          ) : null}
          <dt className="text-muted-foreground">Phone number ID</dt>
          <dd className="m-0 font-mono break-all">{n.phone_number_id}</dd>
          <dt className="text-muted-foreground">Business account</dt>
          <dd className="m-0 font-mono break-all">{n.waba_id}</dd>
          {n.checked_at ? (
            <>
              <dt className="text-muted-foreground">Checked</dt>
              <dd className="m-0">{formatWhen(n.checked_at)}</dd>
            </>
          ) : null}
        </dl>
        <p className="m-0 text-[14px] text-subtle">
          Free text reaches only people who messaged the number in the last 24 hours. Outside that, send a template Meta has approved:
          Floor says so when Meta refuses a message.
        </p>
        {p.check_error && p.check_error !== n.last_error ? <Alert tone="danger">Last test failed: {p.check_error}</Alert> : null}
      </CardContent>
    </Card>
  )
}

/** A WhatsApp number's own page, above its name and role: its state at Meta and its webhook. */
export function WhatsappPanel({ slug, p, n }: { slug: string; p: MessageProvider; n: WhatsappNumber }) {
  return (
    <>
      <StatusCard slug={slug} p={p} n={n} />
      <WebhookCard n={n} />
    </>
  )
}
