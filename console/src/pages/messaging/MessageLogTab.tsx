import { CheckIcon, CopyIcon, DownloadIcon, FileIcon, ImageIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { MasterDetail } from '@/components/layout/MasterDetail'
import { LangText, MessageBadge, MessagingHeader, maskRecipient } from '@/components/messaging/shared'
import { projectColor } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { api, errorMessage, type Message, type MessageDetail, type MessageStats, type WhatsappInbound } from '@/lib/api'
import { paths } from '@/lib/paths'
import { channelLabel as nameOf } from '@/lib/providers'
import { useMessage, useMessageStats, useMessages, useRetryMessage } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatBytes, formatClock } from '@/lib/utils'
import { useForgetGone } from '@/lib/picked'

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

/** "↑ sl_fault_alert · Urdu → crew@…" */
function headline(m: Message) {
  const arrow = m.direction === 'in' ? '↓' : '↑'
  const what = m.template
    ? `${m.channel === 'email' ? 'Email · ' : ''}${m.template}${m.lang ? ` · ${m.lang === 'ur' ? 'Urdu' : 'English'}` : ''}`
    : `${channelLabel(m)} · ${m.subject ?? 'message'}`
  return m.direction === 'in' ? `${arrow} ${what} from ${maskRecipient(m.from)}` : `${arrow} ${what} → ${maskRecipient(m.to)}`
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
    <aside
      aria-labelledby="ml-detail"
      className="flex min-w-0 flex-[1_1_340px] flex-col gap-3.5 rounded-xl border border-border bg-card px-5 py-[18px]"
    >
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
    </aside>
  )
}

export function MessageLogTab() {
  // On a project's page, only its own messages (not the platform's mail).
  const scoped = useProjectSlug()
  const [status, setStatus] = useState('')
  const [picked, setPicked] = useState<string | null>(null)
  const stats = useMessageStats(scoped)
  const messages = useMessages(status, scoped)
  const list = (messages.data ?? []).filter((m) => !scoped || m.project === scoped)
  // A picked message that leaves the list (retried out of the filter) closes the detail rather
  // than handing it to another row, where a second tap would act on the wrong message.
  const pickedRow = picked !== null ? list.find((m) => m.id === picked) : undefined
  // Forgotten as '' (nothing), not null (the default row): the detail stays closed.
  useForgetGone(picked || null, messages.data ? list.map((m) => m.id) : undefined, () => setPicked(''))
  const selected =
    picked !== null ? pickedRow : (list.find((m) => m.status === 'failed') ?? list[0])

  return (
    <>
      <MessagingHeader
        title="Message log"
        description={
          scoped
            ? 'Every email, SMS, WhatsApp and push message Floor queued or sent for this project, and the WhatsApp replies. Kept 30 days.'
            : 'Every email, SMS, WhatsApp and push message Floor queued or sent for a product, and the WhatsApp replies. Kept 30 days.'
        }
      />

      <div role="group" aria-label="Status filter" className="flex flex-wrap gap-2">
        {FILTERS.map((f) => {
          const on = status === f.value
          // The counts are every project's, so a project's page leaves them out.
          const n = stats.data && !scoped ? f.count(stats.data) : undefined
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
                  : 'border-input bg-card text-foreground hover:bg-muted',
              )}
            >
              {f.label}
              {n !== undefined ? ` · ${n.toLocaleString('en-US')}` : ''}
            </button>
          )
        })}
      </div>

      {messages.error ? <Alert tone="danger">{errorMessage(messages.error)}</Alert> : null}
      {messages.isSuccess && list.length === 0 ? (
        <Card className="px-6 py-8 text-subtle">
          {status
            ? `No ${status} messages in the last 30 days.`
            : `No messages yet. ${scoped ? 'This project sends' : 'Products send'} with POST /v1/projects/${scoped ?? '<project>'}/messages; a template test shows here too.`}
        </Card>
      ) : null}

      {list.length ? (
        <MasterDetail
          title="Message"
          open={!!selected}
          sheetOpen={!!pickedRow}
          onClose={() => setPicked(null)}
          detail={
            selected ? <MessageDetailPanel key={selected.id} m={selected} pin={() => setPicked(selected.id)} /> : null
          }
          list={
          <Card aria-label="Messages" className="min-w-0 flex-[999_1_580px] overflow-hidden">
            <Table stackBelow={600} className="text-[14px]">
              <TableHeader>
                <TableRow>
                  <TableHead>Time</TableHead>
                  <TableHead>Message</TableHead>
                  {scoped ? null : <TableHead>Project</TableHead>}
                  <TableHead>Status</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {list.map((m) => (
                  <TableRow
                    key={m.id}
                    aria-selected={selected?.id === m.id}
                    onClick={() => setPicked(m.id)}
                    className={cn('cursor-pointer', selected?.id === m.id ? 'bg-active' : '')}
                  >
                    <TableCell className="font-mono">{formatClock(m.created_at)}</TableCell>
                    <TableCell data-span="full" className="min-w-0">
                      <button
                        type="button"
                        onClick={() => setPicked(m.id)}
                        className="cursor-pointer border-0 bg-transparent p-0 text-left text-heading"
                      >
                        {headline(m)}
                      </button>
                      <LangText lang={m.lang} className="block text-muted-foreground">
                        {m.status === 'queued' && m.error ? m.error : m.preview || m.subject}
                      </LangText>
                    </TableCell>
                    {scoped ? null : (
                      <TableCell className="font-mono" style={{ color: m.project ? projectColor(m.project) : undefined }}>
                        {m.project ?? 'platform'}
                      </TableCell>
                    )}
                    <TableCell>
                      <MessageBadge status={m.status} />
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
