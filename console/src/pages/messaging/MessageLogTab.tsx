import { BellIcon, CheckIcon, CopyIcon, DownloadIcon, FileIcon, ImageIcon, MailIcon, MessageCircleIcon, SearchIcon, SmartphoneIcon } from 'lucide-react'
import type * as React from 'react'
import { Fragment, useState } from 'react'
import { Link } from 'react-router'

import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { LangText, MessageBadge, MessagingHeader, maskRecipient } from '@/components/messaging/shared'
import { projectColor } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { api, errorMessage, type Message, type MessageDetail, type MessageStats, type WhatsappInbound } from '@/lib/api'
import { paths } from '@/lib/paths'
import { channelLabel as nameOf } from '@/lib/providers'
import { useMessage, useMessageStats, useMessages, useMessaging, useRetryMessage } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatBytes, formatClock } from '@/lib/utils'

const FILTERS: { value: string; label: string; count: (s: MessageStats) => number }[] = [
  { value: '', label: 'All', count: (s) => s.total },
  { value: 'queued', label: 'Queued', count: (s) => s.queued },
  { value: 'sent', label: 'Sent', count: (s) => s.sent },
  { value: 'delivered', label: 'Delivered', count: (s) => s.delivered },
  { value: 'failed', label: 'Failed', count: (s) => s.failed },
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
  const stats = useMessageStats(scoped)
  const messages = useMessages(status, scoped)
  const providers = useMessaging(scoped ?? '')
  const kindOfProvider = (name?: string | null) => providers.data?.providers.find((p) => p.name === name)
  const all = (messages.data ?? []).filter((m) => !scoped || m.project === scoped)
  const q = query.trim().toLowerCase()
  const list = all.filter(
    (m) =>
      (!channel || m.channel === channel) &&
      (!q || [m.to, m.from, m.template ?? '', m.subject ?? '', m.preview].some((x) => x.toLowerCase().includes(q))),
  )
  const failed = all.filter((m) => m.status === 'failed').length
  const waiting = all.filter((m) => m.status === 'queued').length
  const reported = all.filter((m) => m.status === 'delivered' || m.status === 'read' || m.status === 'failed').length
  const delivered = all.filter((m) => m.status === 'delivered' || m.status === 'read').length
  const tiles = [
    { label: 'Shown', value: all.length.toLocaleString(), note: status ? `${status} in the last 30 days` : 'In the last 30 days' },
    { label: 'Delivered', value: reported ? `${((delivered / reported) * 100).toFixed(1)}%` : '–', note: 'Of those that report back' },
    { label: 'Failed', value: failed.toLocaleString(), note: failed ? 'Retry one from its row' : 'None' },
    { label: 'Waiting', value: waiting.toLocaleString(), note: waiting ? 'Queued for another try' : 'Nothing queued' },
  ]

  return (
    <div className="flex flex-col gap-6">
      <MessagingHeader
        title="Message log"
        description={
          scoped
            ? 'Every email, SMS, WhatsApp and push message Floor queued or sent for this project, and the WhatsApp replies. Kept 30 days.'
            : 'Every email, SMS, WhatsApp and push message Floor queued or sent for a product, and the WhatsApp replies. Kept 30 days.'
        }
      />

      {all.length || status ? (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border bg-card">
          {tiles.map((t) => (
            <div key={t.label} className="flex flex-col gap-1 border-divider px-4 py-4 [&:not(:last-child)]:border-r">
              <span className="text-[12.5px] text-muted-foreground">{t.label}</span>
              <span className="text-[22px] font-semibold text-heading tabular-nums">{t.value}</span>
              <span className="text-[12.5px] text-faint">{t.note}</span>
            </div>
          ))}
        </div>
      ) : null}

      {messages.error ? <Alert tone="danger">{errorMessage(messages.error)}</Alert> : null}
      <Card className="gap-0 overflow-hidden p-0" aria-label="Messages">
        <div className="flex flex-wrap items-center gap-3 border-b border-divider px-4 py-3">
          <div className="relative min-w-[200px] flex-1">
            <SearchIcon className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden="true" />
            <Input aria-label="Search messages" className="pl-9" placeholder="Search by address or template" value={query} onChange={(e) => setQuery(e.target.value)} />
          </div>
          <ToggleGroup type="single" variant="segment" size="sm" value={status || 'all'} onValueChange={(v) => v && (setStatus(v === 'all' ? '' : v), setOpen(null))} aria-label="Status">
            {FILTERS.map((f) => {
              const n = stats.data && !scoped ? f.count(stats.data) : undefined
              return (
                <ToggleGroupItem key={f.value || 'all'} value={f.value || 'all'}>
                  {f.label}
                  {n !== undefined ? ` ${n.toLocaleString('en-US')}` : ''}
                </ToggleGroupItem>
              )
            })}
          </ToggleGroup>
          <Select
            aria-label="Channel"
            className="w-[150px]"
            value={channel}
            onValueChange={setChannel}
            options={[
              { value: '', label: 'Every channel' },
              { value: 'email', label: 'Email' },
              { value: 'sms', label: 'SMS' },
              { value: 'whatsapp', label: 'WhatsApp' },
              { value: 'push', label: 'Push' },
            ]}
          />
        </div>
        {messages.isSuccess && list.length === 0 ? (
          <p className="m-0 px-4 py-5 text-[13.5px] text-subtle">
            {status || channel || q
              ? 'No message matches in the last 30 days.'
              : `No messages yet. ${scoped ? 'This project sends' : 'Products send'} with cx.notify or POST /v1/projects/${scoped ?? '<project>'}/messages; a template test shows here too.`}
          </p>
        ) : null}
        {list.length ? (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-[14px]">
              <thead>
                <tr className="border-b border-divider text-left text-[12.5px] text-muted-foreground">
                  <th className="px-4 py-2.5 font-normal">Time</th>
                  <th className="px-3 py-2.5 font-normal">Channel</th>
                  <th className="px-3 py-2.5 font-normal">To</th>
                  <th className="px-3 py-2.5 font-normal">Template</th>
                  {scoped ? null : <th className="px-3 py-2.5 font-normal">Project</th>}
                  <th className="px-3 py-2.5 font-normal">Through</th>
                  <th className="px-4 py-2.5 font-normal">Status</th>
                </tr>
              </thead>
              <tbody>
                {list.map((m) => {
                  const Icon = CHANNEL_ICONS[m.channel]
                  const isOpen = open === m.id
                  const pv = kindOfProvider(m.provider)
                  return (
                    <Fragment key={m.id}>
                      <tr
                        aria-expanded={isOpen}
                        onClick={() => setOpen(isOpen ? null : m.id)}
                        className={cn('cursor-pointer border-b border-divider hover:bg-active', isOpen && 'bg-active')}
                      >
                        <td className="px-4 py-3 font-mono text-[13px] whitespace-nowrap text-ink tabular-nums">{formatClock(m.created_at)}</td>
                        <td className="px-3 py-3 whitespace-nowrap">
                          <span className="flex items-center gap-2 text-ink">
                            <Icon className="size-4 text-muted-foreground" aria-hidden="true" />
                            {channelLabel(m)}
                            {m.direction === 'in' ? <span className="text-[12px] text-faint">in</span> : null}
                          </span>
                        </td>
                        <td className="max-w-[260px] truncate px-3 py-3 text-ink">{m.direction === 'in' ? maskRecipient(m.from) : maskRecipient(m.to)}</td>
                        <td className="px-3 py-3 font-mono text-[13px] text-ink">{m.template ?? <span className="font-sans text-muted-foreground">{m.subject ?? 'No template'}</span>}</td>
                        {scoped ? null : (
                          <td className="px-3 py-3 font-mono" style={{ color: m.project ? projectColor(m.project) : undefined }}>
                            {m.project ?? 'platform'}
                          </td>
                        )}
                        <td className="px-3 py-3 whitespace-nowrap">
                          <span className="flex items-center gap-2 text-ink">
                            {pv ? <ProviderLogo kind={pv.kind} size="sm" host={String(pv.settings.host ?? '')} name={pv.name} /> : null}
                            {m.provider ?? <span className="text-muted-foreground">{m.channel === 'email' ? 'Built-in email' : m.channel === 'push' ? 'Floor’s Expo' : '–'}</span>}
                          </span>
                        </td>
                        <td className="px-4 py-3">
                          <MessageBadge status={m.status} />
                        </td>
                      </tr>
                      {isOpen ? (
                        <tr className="border-b border-divider bg-[color-mix(in_oklab,var(--primary)_4%,var(--card))]">
                          <td colSpan={scoped ? 6 : 7} className="px-4 py-4">
                            <MessageDetailPanel m={m} pin={() => setOpen(m.id)} />
                          </td>
                        </tr>
                      ) : null}
                    </Fragment>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : null}
        {list.length ? (
          <div className="border-t border-divider px-4 py-2.5 text-[13px] text-faint">
            {list.length.toLocaleString()} of {all.length.toLocaleString()}, newest first
          </div>
        ) : null}
      </Card>
    </div>
  )
}
