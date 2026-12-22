import { BellIcon, CheckIcon, CopyIcon, DownloadIcon, FileIcon, ImageIcon, MailIcon, MessageCircleIcon, SendIcon, SmartphoneIcon } from 'lucide-react'
import type * as React from 'react'
import { Fragment, useState } from 'react'
import { Link } from 'react-router'

import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { LangText, MessageBadge, MessagingHeader, maskRecipient } from '@/components/messaging/shared'
import { projectColor } from '@/components/ProjectAvatar'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { ShowMore, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { api, errorMessage, type Message, type MessageDetail, type MessageStats, type WhatsappInbound } from '@/lib/api'
import { paths } from '@/lib/paths'
import { channelLabel as nameOf } from '@/lib/providers'
import { useMessage, useMessagePages, useMessageStats, useMessaging, useRetryMessage } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatBytes, formatClock, formatWhen } from '@/lib/utils'

const STATUSES: { value: string; label: string; count: (s: MessageStats) => number }[] = [
  { value: 'delivered', label: 'Delivered', count: (s) => s.delivered + s.read },
  { value: 'sent', label: 'Sent', count: (s) => s.sent },
  { value: 'queued', label: 'Waiting', count: (s) => s.queued },
  { value: 'failed', label: 'Failed', count: (s) => s.failed },
  { value: 'received', label: 'Received', count: (s) => s.received },
]

function channelLabel(m: Message) {
  return nameOf(m.channel)
}

/** What an inbound WhatsApp message carried, if the detail says. */
function inbound(m: MessageDetail): WhatsappInbound | null {
  if (m.channel !== 'whatsapp' || m.direction !== 'in' || !m.data || typeof m.data.type !== 'string') return null
  const media = m.data.media as WhatsappInbound['media'] | undefined
  return {
    type: m.data.type,
    caption: typeof m.data.caption === 'string' ? m.data.caption : null,
    media: media && typeof media === 'object' ? media : null,
  }
}

const NOT_KEPT: Record<string, string> = {
  too_large: 'it was over the size limit',
  unavailable: 'WhatsApp no longer had it to download',
  not_kept: 'Floor doesn’t keep voice notes and videos',
}

function kindOf(type: string) {
  return type === 'image' ? 'Image' : type === 'document' ? 'Document' : type === 'text' ? 'Text' : type.charAt(0).toUpperCase() + type.slice(1)
}

/**
 * Fetch the file with the console's token and hand it to the browser as a download. It never
 * gets a URL of its own (it may hold personal data), and nothing of it is logged.
 */
async function saveMedia(slug: string, id: string, name: string) {
  const file = await api.messagingMedia(slug, id)
  const url = URL.createObjectURL(new Blob([file.body], { type: file.contentType }))
  try {
    const a = document.createElement('a')
    a.href = url
    a.download = name
    a.rel = 'noopener'
    a.style.display = 'none'
    document.body.appendChild(a)
    a.click()
    a.remove()
  } finally {
    // Give the browser a moment to start the download before the blob goes.
    setTimeout(() => URL.revokeObjectURL(url), 1_000)
  }
}

function fileName(m: Message, media: NonNullable<WhatsappInbound['media']>) {
  if (media.filename) return media.filename
  const ext = media.mimetype.split('/')[1]?.split(/[;+]/)[0]
  return `whatsapp-${m.id}${ext ? `.${ext}` : ''}`
}

/** An inbound WhatsApp message's image or document: what it was, and the file if Floor kept it. */
function Attachment({ m, data, text }: { m: Message; data: WhatsappInbound; text: string }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const media = data.media
  if (!media && data.type === 'text') return null
  const Icon = data.type === 'image' ? ImageIcon : FileIcon
  return (
    <div>
      <div className="mb-1 text-[14px] font-medium text-heading">Attachment</div>
      <div className="flex flex-col gap-2.5 rounded-lg border border-border bg-background px-3 py-2.5 text-[14px]">
        <div className="flex items-start gap-2.5">
          <Icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <div className="break-all text-heading">{media?.filename ?? kindOf(data.type)}</div>
            <div className="text-muted-foreground">
              {[kindOf(data.type), media?.mimetype, media?.size != null ? formatBytes(media.size) : null].filter(Boolean).join(' · ')}
            </div>
          </div>
        </div>
        {data.caption && data.caption.trim() !== text.trim() ? (
          <div className="break-words whitespace-pre-wrap text-heading">
            <span className="text-muted-foreground">Caption: </span>
            {data.caption}
          </div>
        ) : null}
        {media?.error ? (
          <p className="m-0 text-subtle">The file wasn&apos;t kept: {NOT_KEPT[media.error] ?? 'it couldn’t be saved'}.</p>
        ) : media?.id && m.project ? (
          <div>
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              aria-busy={busy || undefined}
              onClick={async () => {
                setBusy(true)
                setError(null)
                try {
                  await saveMedia(m.project ?? '', media.id ?? '', fileName(m, media))
                } catch (e) {
                  setError(errorMessage(e))
                } finally {
                  setBusy(false)
                }
              }}
            >
              <DownloadIcon className="size-4" />
              {busy ? 'Downloading…' : 'Download'}
            </Button>
          </div>
        ) : media ? (
          <p className="m-0 text-subtle">The file wasn&apos;t kept.</p>
        ) : null}
        {error ? <Alert tone="danger">{error}</Alert> : null}
      </div>
    </div>
  )
}

/** The request a product would make to send this again. */
function requestFor(m: Message) {
  const body: Record<string, unknown> = { channel: m.channel, to: m.to }
  if (m.template) {
    body.template = m.template
    if (m.lang) body.lang = m.lang
    body.vars = {}
  } else {
    body.subject = m.subject
    body.text = m.preview
  }
  return `POST /v1/projects/${m.project ?? '<project>'}/messages\n${JSON.stringify(body, null, 2)}`
}

function MessageDetailPanel({ m, pin }: { m: Message; pin: () => void }) {
  const detail = useMessage(m.id, m.project ?? undefined)
  const retry = useRetryMessage(m.project ?? undefined)
  const [copied, setCopied] = useState(false)
  const full = detail.data
  const got = full ? inbound(full) : null
  return (
    <div aria-labelledby="ml-detail" className="grid min-w-0 gap-x-8 gap-y-4 md:grid-cols-2">
      <div className="flex min-w-0 flex-col gap-3.5">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h2 id="ml-detail" className="m-0 text-base font-medium break-words text-heading">
            {m.template ?? m.subject ?? channelLabel(m)}
          </h2>
          <div className="font-mono text-[13px] break-all text-muted-foreground">{m.id}</div>
        </div>
        <MessageBadge status={m.status} />
      </div>

      <dl className="m-0 grid grid-cols-[80px_1fr] gap-x-3 gap-y-1.5 text-[14px]">
        <dt className="text-muted-foreground">To</dt>
        <dd className="m-0 font-mono break-all">{m.to}</dd>
        <dt className="text-muted-foreground">From</dt>
        <dd className="m-0 break-all">
          {m.from_name ? `${m.from_name} · ` : ''}
          {m.from}
        </dd>
        <dt className="text-muted-foreground">Sent by</dt>
        <dd className="m-0 break-words">{m.sent_by}</dd>
        <dt className="text-muted-foreground">Through</dt>
        <dd className="m-0 break-words">
          {m.provider ?? (m.channel === 'email' ? 'Floor’s built-in email' : m.channel === 'push' ? 'Floor’s Expo access' : '—')}
        </dd>
        {m.template ? (
          <>
            <dt className="text-muted-foreground">Template</dt>
            <dd className="m-0">
              {m.template} v{m.template_version} · {m.lang === 'ur' ? 'Urdu' : 'English'}
            </dd>
          </>
        ) : null}
        {m.subject ? (
          <>
            <dt className="text-muted-foreground">Subject</dt>
            <dd className="m-0 break-words">
              <LangText lang={m.lang}>{m.subject}</LangText>
            </dd>
          </>
        ) : null}
      </dl>

      <ol className="m-0 flex list-none flex-col gap-2.5 border-l-2 border-border py-0 pr-0 pl-3.5 text-[14px]">
        {m.events.map((e, i) => (
          <li key={i}>
            <div
              className={cn(
                'font-medium',
                e.status === 'failed' ? 'text-destructive' : 'text-heading',
              )}
            >
              {e.status === 'sent' ? `Handed to ${m.provider ?? (m.channel === 'email' ? 'the relay' : 'Expo')}` : e.status.charAt(0).toUpperCase() + e.status.slice(1)}
            </div>
            <div className="break-words text-muted-foreground">
              {formatClock(e.at)}
              {e.note ? ` · ${e.note}` : ''}
            </div>
          </li>
        ))}
        {m.status === 'queued' && m.error ? (
          <li>
            <div className="font-medium text-warning">Waiting</div>
            <div className="break-words text-muted-foreground">
              {m.error}
              {m.next_attempt_at ? ` · next try ${formatClock(m.next_attempt_at)}` : ''}
            </div>
          </li>
        ) : null}
      </ol>
      </div>
      <div className="flex min-w-0 flex-col gap-3.5">
      <div>
        <div className="mb-1 text-[14px] font-medium text-heading">Text</div>
        <ScrollArea className="rounded-lg border border-border bg-background [&>[data-slot=scroll-area-viewport]]:max-h-[220px]">
          <div className="px-3 py-2.5 text-[14px] whitespace-pre-wrap break-words text-heading">
            {full ? <LangText lang={m.lang}>{full.text}</LangText> : 'Loading…'}
          </div>
        </ScrollArea>
      </div>

      {got && full ? <Attachment m={m} data={got} text={full.text} /> : null}

      {full?.devices?.length ? (
        <div>
          <div className="mb-1 text-[14px] font-medium text-heading">Devices</div>
          <ul className="m-0 flex list-none flex-col gap-1.5 p-0 text-[14px]">
            {full.devices.map((d) => (
              <li key={d.token} className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="text-heading">
                    {d.device || 'Device'}
                    {d.platform ? <span className="text-muted-foreground"> · {d.platform}</span> : null}
                  </div>
                  {d.error ? <div className="break-words text-muted-foreground">{d.error}</div> : null}
                </div>
                <Badge tone={d.status === 'delivered' ? 'success' : d.status === 'failed' ? 'danger' : 'info'}>
                  {d.status === 'delivered' ? 'Delivered' : d.status === 'failed' ? 'Failed' : 'Sent'}
                </Badge>
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      <div className="rounded-lg bg-background px-3 py-2.5 text-[14px] text-subtle">
        {m.project ? (
          <>
            {m.direction === 'in' ? `The ${m.project} backend got it as a` : `The ${m.project} backend gets every change as a`}{' '}
            <span className="font-mono">{m.direction === 'in' ? 'message.received' : 'message.status'}</span>{' '}
            <Link to={paths.webhooks(m.project)}>webhook</Link>.
          </>
        ) : (
          'Platform mail (invites, password resets) has no product webhook.'
        )}
      </div>

      {retry.error ? <Alert tone="danger">{errorMessage(retry.error)}</Alert> : null}
      <div className="flex flex-wrap gap-2">
        {m.direction === 'in' ? null : (
          <Button
            variant="secondary"
            className="flex-1"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(requestFor(m))
                setCopied(true)
                setTimeout(() => setCopied(false), 2000)
              } catch {
                // clipboard blocked
              }
            }}
          >
            {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
            {copied ? 'Copied' : 'Copy request'}
          </Button>
        )}
        {m.status === 'failed' ? (
          <Button
            className="flex-1"
            disabled={retry.isPending}
            onClick={() => {
              pin()
              retry.mutate(m.id)
            }}
          >
            {retry.isPending ? 'Queueing…' : 'Retry'}
          </Button>
        ) : null}
      </div>
      </div>
    </div>
  )
}

const CHANNEL_ICONS: Record<Message['channel'], React.ComponentType<{ className?: string }>> = {
  email: MailIcon,
  sms: SmartphoneIcon,
  whatsapp: MessageCircleIcon,
  push: BellIcon,
}

/** Messages › Message log: one table; a row opens in place with its timeline and text. */
export function MessageLogTab() {
  // On a project's page, only its own messages (not the platform's mail).
  const scoped = useProjectSlug()
  const [status, setStatus] = useState('')
  const [channel, setChannel] = useState('')
  const [query, setQuery] = useState('')
  const [open, setOpen] = useState<string | null>(null)
  const q = query.trim()
  const stats = useMessageStats(scoped)
  const messages = useMessagePages({ status: status || undefined, channel: channel || undefined, q: q || undefined }, scoped)
  const providers = useMessaging(scoped ?? '')
  const kindOfProvider = (name?: string | null) => providers.data?.providers.find((p) => p.name === name)
  const list = messages.data?.pages.flat() ?? []
  const s = stats.data
  const filtered = !!(status || channel || q)
  const none = messages.isSuccess && list.length === 0 && !filtered && !query
  const arrived = s ? s.delivered + s.read : 0
  const reported = s ? arrived + s.failed : 0
  const num = (n?: number) => (n == null ? '—' : n.toLocaleString('en-GB'))
  // Only a status alone has a count of its own; a search is as long as it turns out to be.
  const total = !s || channel || q ? undefined : status ? STATUSES.find((x) => x.value === status)?.count(s) : s.total

  return (
    <div className="flex flex-col gap-6">
      <MessagingHeader
        title="Message log"
        description={`Every email, SMS, WhatsApp and push message ${scoped ? 'this project' : 'a product'} sent, and the WhatsApp replies. Kept 30 days.`}
      />

      {s?.total ? (
        <Stats label="Message numbers, last 30 days">
          <Stat label="Messages" value={num(s.total)} foot={`${num(s.sent_24h)} sent in the last 24 hours`} />
          <Stat label="Delivered" value={reported ? ((arrived / reported) * 100).toFixed(1) : '—'} unit={reported ? '%' : undefined} foot="Of those that report back" />
          <Stat label="Failed" value={num(s.failed)} foot={s.failed ? 'Retry one from its row' : 'None in 30 days'} footTone={s.failed ? 'danger' : 'muted'} />
          <Stat label="Waiting" value={num(s.queued)} foot={s.queued ? 'Queued for another try' : 'Nothing queued'} footTone={s.queued ? 'warning' : 'muted'} />
        </Stats>
      ) : null}

      {none ? (
        <EmptyState
          icon={SendIcon}
          title="No messages yet"
          action={
            scoped && providers.data ? (
              <Button variant={providers.data.providers.length ? 'secondary' : 'primary'} asChild>
                <Link to={providers.data.providers.length ? paths.templates(scoped) : paths.providers(scoped)} className="no-underline">
                  {providers.data.providers.length ? 'Send a test from a template' : 'Add a provider'}
                </Link>
              </Button>
            ) : null
          }
        >
          {scoped ? 'This project sends' : 'Products send'} them with <span className="font-mono text-[13px]">cx.notify</span>. Sign-in codes, invites, alerts and tests
          show here too.
        </EmptyState>
      ) : (
        <Card className="gap-0 overflow-hidden p-0" aria-label="Messages">
          <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
            <SearchInput aria-label="Search messages" placeholder="Address, template or subject" value={query} onChange={(e) => setQuery(e.target.value)} />
            <Select
              aria-label="Status"
              pill
              value={status}
              onValueChange={(v) => {
                setStatus(v)
                setOpen(null)
              }}
              options={[
                { value: '', label: 'Every status' },
                ...STATUSES.map((f) => ({ value: f.value, label: s && f.count(s) ? `${f.label} · ${num(f.count(s))}` : f.label })),
              ]}
            />
            <Select
              aria-label="Channel"
              pill
              value={channel}
              onValueChange={(v) => {
                setChannel(v)
                setOpen(null)
              }}
              options={[
                { value: '', label: 'Every channel' },
                { value: 'email', label: 'Email' },
                { value: 'sms', label: 'SMS' },
                { value: 'whatsapp', label: 'WhatsApp' },
                { value: 'push', label: 'Push' },
              ]}
            />
          </div>
          {messages.isLoadingError ? (
            <LoadError error={messages.error} what="the messages" />
          ) : messages.isPending ? (
            <SkeletonRows rows={8} />
          ) : list.length === 0 ? (
            <p className="m-0 px-4 py-5 text-muted-foreground">No message matches in the last 30 days.</p>
          ) : (
            <>
              <Table stackBelow={760} stack="lines" className="text-[14px]">
                <TableHeader>
                  <TableRow>
                    <TableHead>Message</TableHead>
                    <TableHead>Who</TableHead>
                    {scoped ? null : <TableHead>Project</TableHead>}
                    <TableHead>Through</TableHead>
                    <TableHead>When</TableHead>
                    <TableHead className="text-right">Status</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {list.map((m) => {
                    const Icon = CHANNEL_ICONS[m.channel]
                    const isOpen = open === m.id
                    const pv = kindOfProvider(m.provider)
                    const about = m.template ?? m.subject ?? (m.preview || channelLabel(m))
                    return (
                      <Fragment key={m.id}>
                        <TableRow onClick={() => setOpen(isOpen ? null : m.id)} className={cn('cursor-pointer', isOpen && 'bg-active')}>
                          <TableCell className="max-w-[280px]">
                            <span className="flex min-w-0 items-center gap-2.5">
                              <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                              <button
                                type="button"
                                aria-expanded={isOpen}
                                aria-label={`${channelLabel(m)}: ${about}`}
                                className={cn('min-w-0 cursor-pointer truncate text-left text-heading', m.template && 'font-mono text-[13px]')}
                              >
                                {about}
                              </button>
                            </span>
                          </TableCell>
                          <TableCell className="max-w-[220px] truncate">
                            {m.direction === 'in' ? <span className="text-muted-foreground">from </span> : null}
                            {m.direction === 'in' ? m.from_name || maskRecipient(m.from) : maskRecipient(m.to)}
                          </TableCell>
                          {scoped ? null : (
                            <TableCell className="font-mono" style={{ color: m.project ? projectColor(m.project) : undefined }}>
                              {m.project ?? 'platform'}
                            </TableCell>
                          )}
                          <TableCell data-minor className="whitespace-nowrap">
                            <span className="flex items-center gap-2">
                              {pv ? <ProviderLogo kind={pv.kind} size="sm" host={String(pv.settings.host ?? '')} name={pv.name} /> : null}
                              {m.provider ?? <span className="text-muted-foreground">{m.channel === 'email' ? 'Built-in email' : m.channel === 'push' ? 'Floor’s Expo' : '—'}</span>}
                            </span>
                          </TableCell>
                          <TableCell className="whitespace-nowrap text-muted-foreground tabular-nums">{formatWhen(m.created_at)}</TableCell>
                          <TableCell className="text-right">
                            <MessageBadge status={m.status} />
                          </TableCell>
                        </TableRow>
                        {isOpen ? (
                          <TableRow className="bg-inner">
                            <TableCell colSpan={scoped ? 5 : 6} className="py-4">
                              <MessageDetailPanel m={m} pin={() => setOpen(m.id)} />
                            </TableCell>
                          </TableRow>
                        ) : null}
                      </Fragment>
                    )
                  })}
                </TableBody>
              </Table>
              {messages.hasNextPage ? (
                <ShowMore
                  shown={list.length}
                  total={total !== undefined && total > list.length ? total : undefined}
                  busy={messages.isFetchingNextPage}
                  onMore={() => void messages.fetchNextPage()}
                />
              ) : null}
            </>
          )}
        </Card>
      )}
    </div>
  )
}
