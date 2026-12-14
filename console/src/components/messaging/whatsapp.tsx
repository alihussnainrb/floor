import { useQueryClient } from '@tanstack/react-query'
import { CheckIcon, SmartphoneIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage, type MessageProvider, type WhatsappNumber } from '@/lib/api'
import { paths } from '@/lib/paths'
import { formatPhone } from '@/lib/providers'
import { keys, useWhatsappAction, useWhatsappLink, useWhatsappPairingCode, type WhatsappAction } from '@/lib/queries'
import { cn, formatDateTime, formatTime, formatWhen } from '@/lib/utils'

/** The daily cap on each warm-up day (the same as floor-notify's). */
const WARMUP = [20, 30, 45, 60, 80, 100, 130, 160, 200, 240, 280, 320, 360, 400]

const tones = {
  pending_link: 'neutral',
  connected: 'info',
  warming: 'warning',
  active: 'success',
  paused: 'neutral',
  reconnecting: 'warning',
  disconnected: 'danger',
  logged_out: 'danger',
  banned: 'danger',
} as const

/** Linked to a phone, so it can send (or could, once resumed or reconnected). */
const LINKED = ['connected', 'warming', 'active', 'paused', 'reconnecting', 'disconnected']

function statusLabel(n: WhatsappNumber) {
  switch (n.status) {
    case 'pending_link':
      return 'Waiting to link'
    case 'connected':
      return 'Connected'
    case 'warming':
      return `Warming up · day ${n.warmup_day ?? 1} of ${n.warmup_days}`
    case 'active':
      return 'Active'
    case 'paused':
      return 'Paused'
    case 'reconnecting':
      return `Reconnecting · ${n.reconnect_attempts} of 5`
    case 'disconnected':
      return 'Disconnected'
    case 'logged_out':
      return 'Logged out'
    case 'banned':
      return 'Banned'
  }
}

function scheduled(n: WhatsappNumber) {
  return !!n.warmup_starts_at && new Date(n.warmup_starts_at) > new Date()
}

/** The line under the badge: what it means and what to do. */
function statusNote(n: WhatsappNumber) {
  switch (n.status) {
    case 'pending_link':
      return 'Scan the QR code or use a pairing code'
    case 'connected':
      return scheduled(n) ? 'Warm-up starts at midnight' : `Warm-up not set up: ${WARMUP[0]} a day until it is`
    case 'paused':
      return n.paused_reason ?? 'Paused by hand'
    case 'reconnecting':
      return n.disconnected_at ? `Phone offline since ${formatTime(n.disconnected_at)}` : 'Phone offline'
    case 'disconnected':
      return 'Check the phone, then reconnect'
    case 'logged_out':
      return 'Unlinked by WhatsApp: link it again'
    case 'banned':
      return 'Restricted by WhatsApp: use another number'
    default:
      return null
  }
}

export function NumberBadge({ n, withNote = false }: { n: WhatsappNumber; withNote?: boolean }) {
  const note = withNote ? statusNote(n) : null
  return (
    <span className="inline-flex flex-col items-start gap-1">
      <Badge tone={tones[n.status]}>{statusLabel(n)}</Badge>
      {note ? <span className="text-[13px] text-muted-foreground">{note}</span> : null}
    </span>
  )
}

/** Today's sends against today's cap, as a bar. */
export function SentToday({ n, compact = false }: { n: WhatsappNumber; compact?: boolean }) {
  const used = n.cap_today > 0 ? Math.min(100, (n.sent_today / n.cap_today) * 100) : 0
  const full = n.sent_today >= n.cap_today && n.cap_today > 0
  const bar = (
    <div className={cn('h-1.5 overflow-hidden rounded-full bg-muted', compact ? 'w-24' : 'w-full')} aria-hidden="true">
      <div
        className={cn('h-full rounded-full', full ? 'bg-destructive' : n.status === 'warming' || n.status === 'connected' ? 'bg-warning' : 'bg-brand')}
        style={{ width: `${used}%` }}
      />
    </div>
  )
  const text = `${n.sent_today.toLocaleString('en-US')} of ${n.cap_today.toLocaleString('en-US')} today`
  if (compact) {
    return (
      <span className="inline-flex items-center gap-2 text-[14px] whitespace-nowrap text-subtle">
        {bar}
        {text}
      </span>
    )
  }
  const next = n.status === 'warming' && n.warmup_day && n.warmup_day < WARMUP.length ? WARMUP[n.warmup_day] : null
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex justify-between gap-3 text-[14px]">
        <span className="font-medium text-heading">Sent today</span>
        <span className="text-subtle">
          <strong className="font-medium text-heading">{n.sent_today.toLocaleString('en-US')}</strong> of{' '}
          {n.cap_today.toLocaleString('en-US')}
        </span>
      </div>
      {bar}
      <span className="text-[13px] text-muted-foreground">
        {next ? `Extra sends wait in the queue until tomorrow (cap ${next.toLocaleString('en-US')})` : 'Extra sends wait in the queue until midnight'}
        {n.quiet_hours ? ' · sends 08:00–22:00 Pakistan time' : ''}
      </span>
    </div>
  )
}

function WarmupChart({ day }: { day?: number | null }) {
  const max = WARMUP[WARMUP.length - 1]
  return (
    <div role="img" aria-label={`The daily cap rises from ${WARMUP[0]} on day 1 to ${max} on day ${WARMUP.length}`} className="flex flex-col gap-1.5">
      <div className="flex h-28 items-end gap-1 border-b border-border">
        {WARMUP.map((cap, i) => (
          <div
            key={i}
            className={cn('flex-1 rounded-t-[3px]', day && i < day ? 'bg-brand' : 'bg-brand-light')}
            style={{ height: `${(cap / max) * 100}%` }}
          />
        ))}
      </div>
      <div className="flex justify-between text-[13px] text-muted-foreground">
        <span>Day 1 · {WARMUP[0]}</span>
        <span>Day 7 · {WARMUP[6]}</span>
        <span>
          Day {WARMUP.length} · {max} a day
        </span>
      </div>
    </div>
  )
}

function Check({ id, checked, onChange, children }: { id: string; checked: boolean; onChange: (v: boolean) => void; children: React.ReactNode }) {
  return (
    <div className="flex items-start gap-2.5">
      <Checkbox id={id} className="mt-0.5" checked={checked} onCheckedChange={(v) => onChange(v === true)} />
      <label htmlFor={id} className="cursor-pointer text-[14px] text-foreground">
        {children}
      </label>
    </div>
  )
}

const QUIET = 'Send only between 08:00 and 22:00 Pakistan time'
const GUARD = 'Pause if more than 2% of a day’s sends fail'

/** QR code (polled) or a pairing code, until the phone is linked. */
function LinkCard({ slug, p }: { slug: string; p: MessageProvider }) {
  const qc = useQueryClient()
  const link = useWhatsappLink(slug, p.id, true)
  const pairing = useWhatsappPairingCode()
  const [method, setMethod] = useState<'qr' | 'code'>('qr')
  const [phone, setPhone] = useState('')
  const status = link.data?.status
  const linked = !!status && status !== 'pending_link'
  // Linked (or turned away): the number's own state says what's next.
  useEffect(() => {
    if (linked) void qc.invalidateQueries({ queryKey: keys.messaging })
  }, [linked, qc])
  const code = pairing.data?.code
  const phoneOk = phone.replace(/\D/g, '').length >= 8

  return (
    <Card aria-labelledby="wa-link">
      <CardHeader>
        <div className="flex min-w-0 flex-col">
          <CardTitle id="wa-link">Link the phone</CardTitle>
          <CardDescription>Floor sends and receives through the phone&apos;s WhatsApp, as a linked device.</CardDescription>
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 px-5 py-5">
        {method === 'qr' ? (
          <div className="flex flex-wrap items-start gap-5">
            <div className="flex flex-col items-center gap-2.5">
              {link.data?.qr ? (
                <img
                  src={link.data.qr}
                  alt="QR code to link the phone"
                  data-agent-secret=""
                  className="size-[220px] rounded-lg border border-border bg-white p-2 [image-rendering:pixelated]"
                />
              ) : (
                <div className="flex size-[220px] items-center justify-center rounded-lg border border-border bg-background px-4 text-center text-[14px] text-subtle">
                  {link.error ? errorMessage(link.error) : linked ? 'Linked' : 'Getting a code from OpenWA…'}
                </div>
              )}
              <span className="inline-flex items-center gap-2 text-[13px] text-subtle">
                <span aria-hidden="true" className="size-2 animate-pulse rounded-full bg-brand" />
                {link.data?.link_status === 'authenticating' ? 'Linking…' : 'Waiting for a scan · the code refreshes on its own'}
              </span>
            </div>
            <div className="flex min-w-[220px] flex-1 flex-col gap-3">
              <ol className="m-0 flex list-none flex-col gap-3 p-0 text-[14px] text-foreground">
                {[
                  'Open WhatsApp on the phone that has this number.',
                  'Go to Settings, then Linked devices, then Link a device.',
                  'Point the phone’s camera at the code.',
                ].map((s, i) => (
                  <li key={i} className="flex gap-3">
                    <span className="inline-flex size-[22px] shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-heading">
                      {i + 1}
                    </span>
                    <span>{s}</span>
                  </li>
                ))}
              </ol>
              <button
                type="button"
                onClick={() => setMethod('code')}
                className="cursor-pointer self-start border-0 bg-transparent p-0 text-[14px] font-medium text-brand hover:text-primary-hover"
              >
                Use a pairing code instead
              </button>
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-4">
            <form
              className="flex flex-wrap items-end gap-2"
              noValidate
              onSubmit={(e) => {
                e.preventDefault()
                if (phoneOk) pairing.mutate({ slug, id: p.id, phone: phone.trim() })
              }}
            >
              <Field label="Number on the SIM" htmlFor="wa-phone" hint="With its country code." className="min-w-[220px] flex-1">
                <Input
                  id="wa-phone"
                  value={phone}
                  onChange={(e) => setPhone(e.target.value)}
                  placeholder="+92 345 555 0977"
                  className="font-mono"
                  inputMode="tel"
                  autoComplete="off"
                />
              </Field>
              <Button type="submit" variant="secondary" disabled={pairing.isPending || !phoneOk} className="mb-[26px]">
                {pairing.isPending ? 'Asking…' : code ? 'New code' : 'Get code'}
              </Button>
            </form>
            {pairing.error ? <Alert tone="danger">{errorMessage(pairing.error)}</Alert> : null}
            {code ? (
              <div className="flex flex-col items-center gap-2.5 rounded-xl border border-accent-border bg-accent px-3 py-5">
                <span className="text-[14px] text-subtle">Type this code on the phone</span>
                <div className="flex gap-1.5 font-mono text-[26px] font-medium text-heading" aria-label={`Pairing code ${code}`} data-agent-secret="">
                  <span className="rounded-md border border-accent-border bg-card px-2">{code.slice(0, 4)}</span>
                  <span className="self-center text-muted-foreground" aria-hidden="true">
                    –
                  </span>
                  <span className="rounded-md border border-accent-border bg-card px-2">{code.slice(4)}</span>
                </div>
                <span className="text-[14px] font-medium text-accent-foreground">Waiting for the phone</span>
              </div>
            ) : null}
            <ol className="m-0 flex flex-col gap-1.5 pl-5 text-[14px] text-foreground">
              <li>Open WhatsApp on that phone.</li>
              <li>Settings, then Linked devices, then Link a device.</li>
              <li>Tap &ldquo;Link with phone number instead&rdquo; and type the code.</li>
            </ol>
            <button
              type="button"
              onClick={() => setMethod('qr')}
              className="cursor-pointer self-start border-0 bg-transparent p-0 text-[14px] font-medium text-brand hover:text-primary-hover"
            >
              Scan a QR code instead
            </button>
          </div>
        )}
        {link.data?.last_error ? <Alert tone="warning">OpenWA: {link.data.last_error}</Alert> : null}
        <p className="m-0 text-[14px] text-subtle">
          After linking, the number warms up for {WARMUP.length} days: {WARMUP[0]} messages on day 1, rising to its full cap, so
          WhatsApp is less likely to flag it.
        </p>
      </CardContent>
    </Card>
  )
}

/** Linked, warm-up not started: how fast it starts sending. */
function WarmupCard({ slug, p, n, act }: { slug: string; p: MessageProvider; n: WhatsappNumber; act: Act }) {
  const start = useWhatsappAction()
  const later = scheduled(n)
  const [when, setWhen] = useState<'midnight' | 'now'>(later ? 'now' : 'midnight')
  const [quiet, setQuiet] = useState(n.quiet_hours)
  const [guard, setGuard] = useState(n.pause_on_failures)
  return (
    <Card aria-labelledby="wa-warmup">
      <CardHeader>
        <div className="flex min-w-0 flex-col">
          <CardTitle id="wa-warmup">{later ? 'Warm-up starts tonight' : 'Set up the warm-up'}</CardTitle>
          <CardDescription>
            {later
              ? `It starts at 00:00 Pakistan time; until then the number sends up to ${WARMUP[0]} a day.`
              : `New numbers that send a lot straight away get flagged. Until the warm-up starts it sends up to ${WARMUP[0]} a day.`}
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent className="px-5 py-5">
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            start.mutate({ slug, id: p.id, action: 'warmup', body: { start: when, quiet_hours: quiet, pause_on_failures: guard } })
          }}
        >
          <p className="m-0 text-[14px] text-subtle">
            Floor raises the daily cap slowly over {WARMUP.length} days, then lets the number send up to its full cap (
            {n.full_cap.toLocaleString('en-US')} a day).
          </p>
          <WarmupChart />
          <Field label="Start" htmlFor="wa-start" className="max-w-[320px]">
            <Select
              id="wa-start"
              value={when}
              onValueChange={(v) => setWhen(v as 'midnight' | 'now')}
              options={[
                { value: 'midnight', label: 'Tonight at 00:00 Pakistan time' },
                { value: 'now', label: 'Now' },
              ]}
            />
          </Field>
          <Check id="wa-w-quiet" checked={quiet} onChange={setQuiet}>
            {QUIET}
          </Check>
          <Check id="wa-w-guard" checked={guard} onChange={setGuard}>
            {GUARD}
          </Check>
          {start.error ? <Alert tone="danger">{errorMessage(start.error)}</Alert> : null}
          <div className="flex flex-wrap justify-end gap-2.5">
            <Button variant="danger-outline" onClick={() => act.ask('skip')}>
              Skip warm-up
            </Button>
            <Button type="submit" disabled={start.isPending}>
              {start.isPending ? 'Starting…' : later && when === 'now' ? 'Start now instead' : 'Start warm-up'}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  )
}

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="flex flex-col gap-0.5 rounded-[10px] bg-inner px-3 py-2.5">
      <span className="text-[13px] text-muted-foreground">{label}</span>
      <span className="text-[20px] font-medium text-heading tabular-nums">{value}</span>
      {sub ? <span className="text-[12px] text-muted-foreground">{sub}</span> : null}
    </div>
  )
}

function pct(part: number, whole: number) {
  return whole > 0 ? `${Math.round((part / whole) * 100)}%` : '—'
}

/** How a linked number is doing, and what can be done about it. */
function StatusCard({ p, n, act }: { p: MessageProvider; n: WhatsappNumber; act: Act }) {
  const busy = act.pending
  return (
    <Card aria-labelledby="wa-status">
      <CardHeader className="items-start">
        <div className="flex min-w-0 flex-col gap-1">
          <CardTitle id="wa-status">Sending</CardTitle>
          <NumberBadge n={n} withNote />
        </div>
        <div className="flex flex-wrap justify-end gap-2">
          {n.status === 'paused' ? (
            <Button size="sm" disabled={busy} onClick={() => act.run({ action: 'resume' })}>
              Resume sending
            </Button>
          ) : null}
          {n.status === 'reconnecting' || n.status === 'disconnected' ? (
            <Button size="sm" disabled={busy} onClick={() => act.run({ action: 'reconnect' })}>
              Reconnect now
            </Button>
          ) : null}
          {n.status === 'disconnected' ? (
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => act.ask('relink')}>
              Link again
            </Button>
          ) : null}
          {n.status === 'warming' || n.status === 'active' || n.status === 'connected' ? (
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => act.run({ action: 'pause' })}>
              {n.status === 'warming' ? 'Pause warm-up' : 'Pause sending'}
            </Button>
          ) : null}
          {n.status === 'warming' ? (
            <Button size="sm" variant="danger-outline" disabled={busy} onClick={() => act.ask('skip')}>
              Skip warm-up
            </Button>
          ) : null}
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 px-5 py-5">
        {n.status === 'warming' ? <WarmupChart day={n.warmup_day} /> : null}
        <SentToday n={n} />
        <div className="grid grid-cols-[repeat(auto-fit,minmax(120px,1fr))] gap-2">
          <Stat label="Sent, 7 days" value={n.sent_7d.toLocaleString('en-US')} />
          <Stat label="Delivered" value={pct(n.delivered_7d, n.sent_7d)} sub={`${n.delivered_7d.toLocaleString('en-US')} of them`} />
          <Stat label="Replies" value={pct(n.replies_7d, n.sent_7d)} sub={`${n.replies_7d.toLocaleString('en-US')} received`} />
          <Stat label="Failed" value={n.failed_7d.toLocaleString('en-US')} />
        </div>
        <p className="m-0 text-[14px] text-subtle">
          Replies help: people answering the number&apos;s messages tells WhatsApp it is wanted. Keep the phone charged and
          online; after 14 days offline WhatsApp unlinks Floor.
        </p>
        {n.last_error ? <Alert tone={n.status === 'active' || n.status === 'warming' ? 'info' : 'warning'}>Last error from OpenWA: {n.last_error}</Alert> : null}
        <dl className="m-0 grid grid-cols-[130px_1fr] gap-x-3 gap-y-1.5 text-[14px]">
          <dt className="text-muted-foreground">Phone</dt>
          <dd className="m-0 font-mono">{formatPhone(n.phone) ?? '—'}</dd>
          {n.push_name ? (
            <>
              <dt className="text-muted-foreground">WhatsApp name</dt>
              <dd className="m-0 break-words">{n.push_name}</dd>
            </>
          ) : null}
          <dt className="text-muted-foreground">OpenWA session</dt>
          <dd className="m-0 font-mono break-all">{n.session}</dd>
          {n.linked_at ? (
            <>
              <dt className="text-muted-foreground">Linked</dt>
              <dd className="m-0">{formatDateTime(n.linked_at)}</dd>
            </>
          ) : null}
          {n.last_activity_at ? (
            <>
              <dt className="text-muted-foreground">Last activity</dt>
              <dd className="m-0">{formatWhen(n.last_activity_at)}</dd>
            </>
          ) : null}
        </dl>
        {p.check_error ? <Alert tone="danger">Last test failed: {p.check_error}</Alert> : null}
      </CardContent>
    </Card>
  )
}

/** The full daily cap, quiet hours and the failure guard. */
function LimitsCard({ slug, p, n }: { slug: string; p: MessageProvider; n: WhatsappNumber }) {
  const save = useWhatsappAction()
  const [cap, setCap] = useState(String(n.full_cap))
  const [quiet, setQuiet] = useState(n.quiet_hours)
  const [guard, setGuard] = useState(n.pause_on_failures)
  const [saved, setSaved] = useState(false)
  const capOk = /^\d+$/.test(cap) && Number(cap) >= 1 && Number(cap) <= 100000
  const changed = Number(cap) !== n.full_cap || quiet !== n.quiet_hours || guard !== n.pause_on_failures
  return (
    <Card aria-labelledby="wa-limits">
      <CardHeader>
        <div className="flex min-w-0 flex-col">
          <CardTitle id="wa-limits">Limits</CardTitle>
          <CardDescription>What the number may send once it&apos;s warmed up. Sends over a limit wait in the queue.</CardDescription>
        </div>
      </CardHeader>
      <CardContent className="px-5 py-5">
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={async (e) => {
            e.preventDefault()
            if (!capOk || !changed) return
            setSaved(false)
            const ok = await save
              .mutateAsync({ slug, id: p.id, action: 'limits', body: { full_cap: Number(cap), quiet_hours: quiet, pause_on_failures: guard } })
              .then(() => true)
              .catch(() => false)
            setSaved(ok)
          }}
        >
          <Field
            label="Daily cap once warmed up"
            htmlFor="wa-cap"
            className="max-w-[320px]"
            error={cap && !capOk ? 'A whole number from 1 to 100,000' : null}
            hint="During the warm-up the day’s cap is the lower of this and the warm-up’s."
          >
            <Input
              id="wa-cap"
              value={cap}
              inputMode="numeric"
              onChange={(e) => {
                setCap(e.target.value.trim())
                setSaved(false)
              }}
            />
          </Field>
          <Check id="wa-l-quiet" checked={quiet} onChange={(v) => {
              setQuiet(v)
              setSaved(false)
            }}>
            {QUIET}
          </Check>
          <Check id="wa-l-guard" checked={guard} onChange={(v) => {
              setGuard(v)
              setSaved(false)
            }}>
            {GUARD}
          </Check>
          {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
          <div className="flex flex-wrap items-center justify-end gap-2.5">
            {saved && !changed ? (
              <span className="inline-flex items-center gap-1.5 text-[14px] text-success">
                <CheckIcon className="size-4" aria-hidden="true" />
                Saved
              </span>
            ) : null}
            <Button type="submit" variant="secondary" disabled={!capOk || !changed || save.isPending}>
              {save.isPending ? 'Saving…' : 'Save limits'}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  )
}

/** Unlinked by WhatsApp, or restricted: what's left to do. */
function GoneCard({ slug, n, act }: { slug: string; n: WhatsappNumber; act: Act }) {
  const banned = n.status === 'banned'
  return (
    <Card aria-labelledby="wa-gone">
      <CardHeader className="items-start">
        <div className="flex min-w-0 flex-col gap-1">
          <CardTitle id="wa-gone">{banned ? 'WhatsApp restricted this number' : 'WhatsApp unlinked Floor'}</CardTitle>
          <NumberBadge n={n} />
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 px-5 py-5">
        <p className="m-0 text-[14px] text-subtle">
          {banned
            ? 'Messages for this number now go to the backup, if there is one. Linking it again won’t help: add another number on a new SIM, and remove this one.'
            : 'The phone was offline for 14 days, or the linked device was removed in WhatsApp. Link the phone again: its settings and history stay.'}
        </p>
        {n.last_error ? <Alert tone="warning">OpenWA: {n.last_error}</Alert> : null}
        <div className="flex flex-wrap gap-2">
          {banned ? (
            <Button asChild>
              <Link to={paths.providerAdd(slug, 'openwa')}>Add another number</Link>
            </Button>
          ) : (
            <Button disabled={act.pending} onClick={() => act.run({ action: 'relink' })}>
              <SmartphoneIcon className="size-4" />
              Link again
            </Button>
          )}
        </div>
      </CardContent>
    </Card>
  )
}

/** This Floor doesn't run OpenWA: there's no WhatsApp to add. */
export function WhatsappOff() {
  return (
    <p className="m-0 rounded-2xl border border-dashed border-border px-4 py-3.5 text-[14px] text-subtle">
      WhatsApp isn&apos;t set up on this Floor. The operator turns it on by adding{' '}
      <span className="font-mono text-heading">[notify.whatsapp]</span> to floord&apos;s config, which runs OpenWA.
    </p>
  )
}

type Ask = 'skip' | 'relink'
interface Act {
  run: (a: WhatsappAction) => void
  ask: (what: Ask) => void
  pending: boolean
}

/**
 * A WhatsApp number's own page, above its name and role: linking the phone, then its warm-up,
 * how it's sending and its limits.
 */
export function WhatsappPanel({ slug, p, n }: { slug: string; p: MessageProvider; n: WhatsappNumber }) {
  const action = useWhatsappAction()
  const [asking, setAsking] = useState<Ask | null>(null)
  const [askOpen, setAskOpen] = useState(false)
  const act: Act = {
    run: (a) => action.mutate({ slug, id: p.id, ...a }),
    ask: (what) => {
      setAsking(what)
      setAskOpen(true)
    },
    pending: action.isPending,
  }
  const linked = LINKED.includes(n.status)
  return (
    <>
      {action.error ? <Alert tone="danger">{errorMessage(action.error)}</Alert> : null}
      {n.status === 'pending_link' ? <LinkCard key={n.session} slug={slug} p={p} /> : null}
      {n.status === 'logged_out' || n.status === 'banned' ? <GoneCard slug={slug} n={n} act={act} /> : null}
      {n.status === 'connected' ? <WarmupCard key={n.warmup_starts_at ?? ''} slug={slug} p={p} n={n} act={act} /> : null}
      {linked ? <StatusCard p={p} n={n} act={act} /> : null}
      {linked ? <LimitsCard key={`${n.full_cap}-${n.quiet_hours}-${n.pause_on_failures}`} slug={slug} p={p} n={n} /> : null}
      <ConfirmDialog
        open={askOpen}
        onOpenChange={setAskOpen}
        title={asking === 'skip' ? 'Skip the warm-up?' : 'Link the phone again?'}
        description={
          asking === 'skip' ? (
            <>
              The number may send up to {n.full_cap.toLocaleString('en-US')} messages today. New numbers that send a lot at once are
              far more likely to be restricted by WhatsApp.
            </>
          ) : (
            <>Floor drops the phone&apos;s current link and shows a new QR code. Until it&apos;s scanned, nothing goes out from this number.</>
          )
        }
        confirmLabel={asking === 'skip' ? 'Skip warm-up' : 'Link again'}
        onConfirm={() => action.mutateAsync({ slug, id: p.id, action: asking === 'skip' ? 'skip' : 'relink' })}
      />
    </>
  )
}
