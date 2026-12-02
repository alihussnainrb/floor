import { CheckIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  SheetContent,
} from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage, type WhatsappNumber } from '@/lib/api'
import {
  useAddNumber,
  useNumberAction,
  useNumberLink,
  useNumbers,
  usePairingCode,
  useProjects,
  useRemoveNumber,
  useStartWarmup,
  useUpdateNumber,
} from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatTime, formatWhen } from '@/lib/utils'

/** The daily cap on each warm-up day (same as floor-notify). */
export const WARMUP = [20, 30, 45, 60, 80, 100, 130, 160, 200, 240, 280, 320, 360, 400]

const tones = {
  pending_link: 'neutral',
  connected: 'info',
  warming: 'warning',
  active: 'success',
  paused: 'neutral',
  reconnecting: 'danger',
  disconnected: 'danger',
  logged_out: 'neutral',
  banned: 'neutral',
} as const

export function statusLabel(n: WhatsappNumber) {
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

/** The line under the badge: what it means and what to do. */
export function statusNote(n: WhatsappNumber) {
  switch (n.status) {
    case 'connected':
      return n.warmup_starts_at && new Date(n.warmup_starts_at) > new Date()
        ? 'Warm-up starts at midnight'
        : 'Warm-up not set up'
    case 'paused':
      return n.paused_reason ?? null
    case 'reconnecting':
      return n.disconnected_at ? `Phone offline since ${formatTime(n.disconnected_at)}` : 'Phone offline'
    case 'disconnected':
      return 'Check the phone, then reconnect'
    case 'logged_out':
      return 'Unlinked by WhatsApp; link it again'
    case 'banned':
      return 'Restricted by WhatsApp'
    case 'pending_link':
      return 'Scan the QR code or use a pairing code'
    default:
      return null
  }
}

export function NumberBadge({ n, withNote = false }: { n: WhatsappNumber; withNote?: boolean }) {
  const note = withNote ? statusNote(n) : null
  return (
    <div>
      <Badge tone={tones[n.status]}>{statusLabel(n)}</Badge>
      {n.status === 'warming' ? (
        <div className="mt-2 h-1 w-40 max-w-full rounded-sm bg-divider" aria-hidden="true">
          <div
            className="h-full rounded-sm bg-[#F79009]"
            style={{ width: `${Math.round(((n.warmup_day ?? 1) / n.warmup_days) * 100)}%` }}
          />
        </div>
      ) : null}
      {note ? <div className="mt-1 text-[14px] text-muted-foreground">{note}</div> : null}
    </div>
  )
}

export function capLabel(n: WhatsappNumber) {
  const capped = n.status === 'warming' || n.status === 'connected'
  return `${n.cap_today.toLocaleString('en-US')}${capped ? ' cap' : ''}`
}

/** `+923455550977` → `+92 345 555 0977`. */
export function formatPhone(phone?: string | null) {
  if (!phone) return null
  const d = phone.replace(/\D/g, '')
  if (d.startsWith('92') && d.length === 12) return `+92 ${d.slice(2, 5)} ${d.slice(5, 8)} ${d.slice(8)}`
  return `+${d}`
}

function Steps({ current }: { current: 0 | 1 | 2 }) {
  const steps = ['Details', 'Link phone', 'Warm-up']
  return (
    <ol className="m-0 grid list-none grid-cols-3 gap-2 p-0 text-[14px]">
      {steps.map((s, i) => (
        <li key={s} className="flex flex-col gap-1.5" aria-current={i === current ? 'step' : undefined}>
          <div className={cn('h-1 rounded-sm', i <= current ? 'bg-brand' : 'bg-border')} />
          <span className={i === current ? 'font-medium text-heading' : 'text-subtle'}>{s}</span>
        </li>
      ))}
    </ol>
  )
}

function SegmentTabs<T extends string>({
  value,
  onChange,
  options,
  label,
}: {
  value: T
  onChange: (v: T) => void
  options: { value: T; label: string }[]
  label: string
}) {
  return (
    <div role="tablist" aria-label={label} className="grid grid-cols-2 rounded-lg bg-divider p-1">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="tab"
          aria-selected={value === o.value}
          onClick={() => onChange(o.value)}
          className={cn(
            'min-h-10 cursor-pointer rounded-md border-0 font-[inherit]',
            value === o.value ? 'bg-white font-medium text-heading shadow-[0_0_0_1px_var(--border)]' : 'bg-transparent text-subtle',
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

function LinkStep({ n, onLinked }: { n: WhatsappNumber; onLinked: () => void }) {
  const [method, setMethod] = useState<'qr' | 'code'>('qr')
  const link = useNumberLink(n.id, true)
  const pairing = usePairingCode()
  const [phone, setPhone] = useState('')
  const status = link.data?.status
  const linked = status && !['pending_link', 'logged_out', 'banned'].includes(status)

  useEffect(() => {
    if (linked) onLinked()
  }, [linked, onLinked])

  const code = pairing.data?.code
  return (
    <div className="flex flex-col gap-4">
      <SegmentTabs
        label="Link method"
        value={method}
        onChange={setMethod}
        options={[
          { value: 'qr', label: 'Scan QR code' },
          { value: 'code', label: 'Use pairing code' },
        ]}
      />
      {method === 'qr' ? (
        <>
          <div className="flex flex-col items-center gap-3 rounded-xl border border-divider p-5">
            {link.data?.qr ? (
              <img src={link.data.qr} alt="QR code to link the phone" className="size-[200px] [image-rendering:pixelated]" />
            ) : (
              <div className="flex size-[200px] items-center justify-center rounded-lg bg-background text-center text-[14px] text-subtle">
                {link.error ? errorMessage(link.error) : 'Getting a code from OpenWA…'}
              </div>
            )}
            <div className="flex items-center gap-2 text-[14px] text-subtle">
              <span className="size-2 rounded-full bg-brand" aria-hidden="true" />
              {link.data?.link_status === 'authenticating' ? 'Linking…' : 'Waiting for scan · the code refreshes on its own'}
            </div>
          </div>
          <ol className="m-0 flex flex-col gap-1.5 pl-5 text-foreground">
            <li>Open WhatsApp on the phone that has this number.</li>
            <li>Go to Settings, then Linked devices, then Link a device.</li>
            <li>Point the phone&apos;s camera at the code above.</li>
          </ol>
        </>
      ) : (
        <>
          <form
            className="flex flex-wrap items-end gap-2"
            onSubmit={(e) => {
              e.preventDefault()
              if (phone.replace(/\D/g, '').length >= 8) pairing.mutate({ id: n.id, phone })
            }}
          >
            <div className="min-w-[200px] flex-1">
              <Field label="Number on the SIM" htmlFor="wa-phone">
                <Input id="wa-phone" value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="+92 345 555 0977" className="font-mono" inputMode="tel" />
              </Field>
            </div>
            <Button type="submit" variant="secondary" disabled={pairing.isPending || phone.replace(/\D/g, '').length < 8}>
              {code ? 'New code' : 'Get code'}
            </Button>
          </form>
          {pairing.error ? <Alert tone="danger">{errorMessage(pairing.error)}</Alert> : null}
          {code ? (
            <div className="flex flex-col items-center gap-2.5 rounded-xl border border-accent-border bg-[#F3FAFC] px-3 py-5">
              <span className="text-[14px] text-subtle">Type this code on the phone</span>
              <div className="flex gap-1.5 font-mono text-[26px] font-medium text-navy" aria-label={`Pairing code ${code}`}>
                <span className="rounded-md border border-accent-border bg-white px-1.5">{code.slice(0, 4)}</span>
                <span className="self-center text-muted-foreground">–</span>
                <span className="rounded-md border border-accent-border bg-white px-1.5">{code.slice(4)}</span>
              </div>
              <span className="text-[14px] font-medium text-accent-foreground">Waiting for the phone</span>
            </div>
          ) : null}
          <ol className="m-0 flex flex-col gap-1.5 pl-5 text-[14px] text-foreground">
            <li>Open WhatsApp on that phone.</li>
            <li>Settings, then Linked devices, then Link a device.</li>
            <li>Tap &ldquo;Link with phone number instead&rdquo; and type the code.</li>
          </ol>
        </>
      )}
      <p className="m-0 text-[14px] text-subtle">
        After linking, the number warms up for 14 days: 20 messages on day 1, rising to its full cap,
        so WhatsApp is less likely to flag it.
      </p>
    </div>
  )
}

function WarmupChart({ day }: { day?: number | null }) {
  const max = WARMUP[WARMUP.length - 1]
  return (
    <div role="img" aria-label={`Daily cap rises from ${WARMUP[0]} on day 1 to ${max} on day 14`} className="flex flex-col gap-1.5">
      <div className="flex h-40 items-end gap-1 border-b border-border">
        {WARMUP.map((cap, i) => (
          <div
            key={i}
            className={cn('flex-1 rounded-t-[3px]', i < (day ?? 1) ? 'bg-brand' : 'bg-[#7FC9D9]')}
            style={{ height: `${(cap / max) * 100}%` }}
          />
        ))}
      </div>
      <div className="flex justify-between text-[13px] text-muted-foreground">
        <span>Day 1 · {WARMUP[0]}</span>
        <span>Day 7 · {WARMUP[6]}</span>
        <span>Day 14 · {max} a day</span>
      </div>
    </div>
  )
}

function WarmupStep({ n, onDone }: { n: WhatsappNumber; onDone: () => void }) {
  const projects = useProjects()
  const projectName = projects.data?.find((p) => p.slug === n.project)?.name ?? n.project
  const start = useStartWarmup()
  const [when, setWhen] = useState<'midnight' | 'now'>('midnight')
  const [quiet, setQuiet] = useState(n.quiet_hours)
  const [pauseOnFailures, setPauseOnFailures] = useState(n.pause_on_failures)
  const [backup, setBackup] = useState(n.role === 'backup')
  return (
    <form
      className="flex flex-1 flex-col gap-4"
      onSubmit={async (e) => {
        e.preventDefault()
        const ok = await start
          .mutateAsync({ id: n.id, body: { start: when, quiet_hours: quiet, pause_on_failures: pauseOnFailures, role: backup ? 'backup' : 'primary' } })
          .then(() => true)
          .catch(() => false)
        if (ok) onDone()
      }}
    >
      <p className="m-0 text-subtle">
        New numbers that send a lot straight away get flagged. Floor raises the daily cap slowly over 14
        days, then lets the number send up to its full cap ({n.full_cap.toLocaleString('en-US')} a day).
      </p>
      <WarmupChart />
      <Field label="Start" htmlFor="wa-start">
        <Select
          id="wa-start"
          value={when}
          onValueChange={(v) => setWhen(v as 'midnight' | 'now')}
          options={[
            { value: 'midnight', label: 'Tonight at 00:00 PKT' },
            { value: 'now', label: 'Now' },
          ]}
        />
      </Field>
      <div className="flex items-start gap-2.5">
        <Checkbox id="wa-quiet" className="mt-0.5" checked={quiet} onCheckedChange={(v) => setQuiet(v === true)} />
        <label htmlFor="wa-quiet" className="cursor-pointer">Send only between 08:00 and 22:00 PKT</label>
      </div>
      <div className="flex items-start gap-2.5">
        <Checkbox id="wa-pause" className="mt-0.5" checked={pauseOnFailures} onCheckedChange={(v) => setPauseOnFailures(v === true)} />
        <label htmlFor="wa-pause" className="cursor-pointer">Pause if more than 2% of a day&apos;s sends fail</label>
      </div>
      {n.project ? (
        <div className="flex items-start gap-2.5">
          <Checkbox id="wa-backup" className="mt-0.5" checked={backup} onCheckedChange={(v) => setBackup(v === true)} />
          <label htmlFor="wa-backup" className="cursor-pointer">
            Use as backup for {projectName}&apos;s primary number
          </label>
        </div>
      ) : null}
      {start.error ? <Alert tone="danger">{errorMessage(start.error)}</Alert> : null}
      <div className="mt-auto flex justify-end gap-2.5 border-t border-divider pt-3">
        <Button type="submit" disabled={start.isPending}>{start.isPending ? 'Starting…' : 'Start warm-up'}</Button>
      </div>
    </form>
  )
}

type Step = 'details' | 'link' | 'linked' | 'warmup'

/**
 * Add a number (details → link phone → warm-up). With `existing`, it opens at `start` to link
 * an existing number again or set up its warm-up.
 */
export function AddNumberSheet({
  open,
  onOpenChange,
  existing,
  start = 'details',
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  existing?: WhatsappNumber
  start?: Step
}) {
  const projects = useProjects()
  const numbers = useNumbers()
  const add = useAddNumber()
  const [step, setStep] = useState<Step>(start)
  const [id, setId] = useState<string | undefined>(existing?.id)
  const [label, setLabel] = useState('')
  // On a project's page the number is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [purpose, setPurpose] = useState('')
  const n = numbers.data?.find((x) => x.id === id) ?? existing
  const projectName = (slug?: string | null) => projects.data?.find((p) => p.slug === slug)?.name ?? slug

  async function create(e: React.FormEvent) {
    e.preventDefault()
    if (!label.trim()) return
    const made = await add
      .mutateAsync({ label: label.trim(), project: project || undefined, purpose: purpose.trim(), role: 'primary' })
      .catch(() => null)
    if (made) {
      setId(made.id)
      setStep('link')
    }
  }

  const stepIndex = step === 'details' ? 0 : step === 'warmup' ? 2 : 1
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <SheetContent aria-describedby="wa-sheet-desc">
        <DialogHeader>
          <DialogTitle>{existing ? (step === 'warmup' ? 'Warm-up plan' : 'Link the phone') : 'Add a WhatsApp number'}</DialogTitle>
          <DialogDescription id="wa-sheet-desc">
            {step === 'warmup'
              ? `How fast ${formatPhone(n?.phone) ?? n?.label ?? 'the number'} starts sending.`
              : step === 'linked'
                ? 'The phone is linked; next, its warm-up.'
                : 'Link a phone through OpenWA. Use a dedicated SIM: unofficial clients can get a number banned.'}
          </DialogDescription>
        </DialogHeader>
        <Steps current={stepIndex as 0 | 1 | 2} />

        {step === 'details' ? (
          <form onSubmit={create} className="flex flex-1 flex-col gap-4" noValidate>
            <Field label="Label" htmlFor="wa-label" hint="What the number is for, as people will recognise it.">
              <Input id="wa-label" value={label} maxLength={80} onChange={(e) => setLabel(e.target.value)} placeholder="Lahore field crew" />
            </Field>
            {scoped ? null : (
              <Field label="Project" htmlFor="wa-project">
                <Select
                  id="wa-project"
                  value={project}
                  onValueChange={setProject}
                  options={[
                    { value: '', label: 'Not assigned yet' },
                    ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
                  ]}
                />
              </Field>
            )}
            <Field label="Purpose" htmlFor="wa-purpose">
              <Input id="wa-purpose" value={purpose} maxLength={200} onChange={(e) => setPurpose(e.target.value)} placeholder="Fault alerts and crew replies" />
            </Field>
            {add.error ? <Alert tone="danger">{errorMessage(add.error)}</Alert> : null}
            <div className="mt-auto flex justify-end gap-2.5 border-t border-divider pt-3">
              <Button variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
              <Button type="submit" disabled={!label.trim() || add.isPending}>{add.isPending ? 'Creating…' : 'Continue'}</Button>
            </div>
          </form>
        ) : null}

        {n && step === 'link' ? (
          <>
            <div className="rounded-[10px] border border-divider bg-background px-3.5 py-3 text-[14px] leading-relaxed">
              <div><span className="text-muted-foreground">Label</span> {n.label}</div>
              {scoped ? null : (
                <div><span className="text-muted-foreground">Project</span> {projectName(n.project) ?? 'Not assigned yet'}</div>
              )}
              {n.purpose ? <div><span className="text-muted-foreground">Purpose</span> {n.purpose}</div> : null}
            </div>
            <LinkStep n={n} onLinked={() => setStep('linked')} />
          </>
        ) : null}

        {n && step === 'linked' ? (
          <div className="flex flex-1 flex-col gap-4">
            <div className="flex flex-col items-center gap-2.5 px-3 pt-4 text-center">
              <span className="flex size-16 items-center justify-center rounded-full bg-accent">
                <CheckIcon className="size-8 text-primary" strokeWidth={2.4} aria-hidden="true" />
              </span>
              <h3 className="m-0 text-xl font-medium">Phone linked</h3>
              <p className="m-0 text-subtle">
                <span className="font-mono text-heading">{formatPhone(n.phone)}</span> is connected to Floor
                {n.project && !scoped ? <> and assigned to {projectName(n.project)}</> : null}.
              </p>
            </div>
            <dl className="m-0 grid grid-cols-[110px_1fr] gap-x-3 gap-y-2 rounded-[10px] bg-background p-3.5 text-[14px]">
              <dt className="text-muted-foreground">Label</dt><dd className="m-0">{n.label}</dd>
              {n.push_name ? (<><dt className="text-muted-foreground">WhatsApp name</dt><dd className="m-0">{n.push_name}</dd></>) : null}
              <dt className="text-muted-foreground">Session</dt><dd className="m-0 font-mono">{n.session}</dd>
              <dt className="text-muted-foreground">Engine</dt><dd className="m-0">OpenWA · Baileys</dd>
              {n.linked_at ? (<><dt className="text-muted-foreground">Linked at</dt><dd className="m-0">{formatWhen(n.linked_at)} PKT</dd></>) : null}
            </dl>
            <p className="m-0 text-[14px] text-subtle">
              Keep the phone charged and online. If it stays offline for 14 days WhatsApp unlinks Floor,
              and you&apos;ll need to link it again.
            </p>
            <div className="mt-auto flex justify-end gap-2.5 border-t border-divider pt-3">
              <Button onClick={() => setStep('warmup')}>Set up warm-up</Button>
            </div>
          </div>
        ) : null}

        {n && step === 'warmup' ? <WarmupStep n={n} onDone={() => onOpenChange(false)} /> : null}
      </SheetContent>
    </Dialog>
  )
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-[10px] bg-background p-2.5">
      <div className="text-[13px] text-muted-foreground">{label}</div>
      <div className="text-xl font-medium text-heading">{value}</div>
    </div>
  )
}

function pct(part: number, whole: number) {
  return whole > 0 ? `${Math.round((part / whole) * 100)}%` : '—'
}

function EditNumberDialog({ n, open, onOpenChange }: { n: WhatsappNumber; open: boolean; onOpenChange: (o: boolean) => void }) {
  const projects = useProjects()
  const update = useUpdateNumber()
  // On a project's page the number stays that project's.
  const scoped = useProjectSlug()
  const [label, setLabel] = useState(n.label)
  const [purpose, setPurpose] = useState(n.purpose)
  const [project, setProject] = useState(n.project ?? '')
  const [role, setRole] = useState(n.role)
  const [cap, setCap] = useState(String(n.full_cap))
  const [quiet, setQuiet] = useState(n.quiet_hours)
  const [guard, setGuard] = useState(n.pause_on_failures)
  const capOk = Number.isInteger(Number(cap)) && Number(cap) >= 1 && Number(cap) <= 100000
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[520px]">
        <DialogHeader>
          <DialogTitle>Edit {formatPhone(n.phone) ?? n.label}</DialogTitle>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={async (e) => {
            e.preventDefault()
            if (!label.trim() || !capOk) return
            const ok = await update
              .mutateAsync({ id: n.id, body: { label: label.trim(), purpose, project, role, full_cap: Number(cap), quiet_hours: quiet, pause_on_failures: guard } })
              .then(() => true)
              .catch(() => false)
            if (ok) onOpenChange(false)
          }}
        >
          <Field label="Label" htmlFor="wa-e-label"><Input id="wa-e-label" value={label} maxLength={80} onChange={(e) => setLabel(e.target.value)} /></Field>
          <Field label="Purpose" htmlFor="wa-e-purpose"><Input id="wa-e-purpose" value={purpose} maxLength={200} onChange={(e) => setPurpose(e.target.value)} /></Field>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
            {scoped ? null : (
              <Field label="Project" htmlFor="wa-e-project">
                <Select id="wa-e-project" value={project} onValueChange={setProject} options={[{ value: '', label: 'Not assigned' }, ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name }))]} />
              </Field>
            )}
            <Field label="Role" htmlFor="wa-e-role">
              <Select id="wa-e-role" value={role} onValueChange={(v) => setRole(v as 'primary' | 'backup')} options={[{ value: 'primary', label: 'Primary' }, { value: 'backup', label: 'Backup' }]} />
            </Field>
          </div>
          <Field label="Daily cap once warmed up" htmlFor="wa-e-cap" error={cap && !capOk ? 'A whole number from 1 to 100,000' : null}>
            <Input id="wa-e-cap" value={cap} inputMode="numeric" onChange={(e) => setCap(e.target.value.trim())} />
          </Field>
          <div className="flex items-start gap-2.5">
            <Checkbox id="wa-e-quiet" className="mt-0.5" checked={quiet} onCheckedChange={(v) => setQuiet(v === true)} />
            <label htmlFor="wa-e-quiet" className="cursor-pointer">Send only between 08:00 and 22:00 PKT</label>
          </div>
          <div className="flex items-start gap-2.5">
            <Checkbox id="wa-e-guard" className="mt-0.5" checked={guard} onCheckedChange={(v) => setGuard(v === true)} />
            <label htmlFor="wa-e-guard" className="cursor-pointer">Pause if more than 2% of a day&apos;s sends fail</label>
          </div>
          {update.error ? <Alert tone="danger">{errorMessage(update.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
            <Button type="submit" disabled={!label.trim() || !capOk || update.isPending}>{update.isPending ? 'Saving…' : 'Save'}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** One number: today's sends against the cap, how it's doing, and what can be done. */
export function NumberSheet({ n, open, onOpenChange }: { n: WhatsappNumber | undefined; open: boolean; onOpenChange: (o: boolean) => void }) {
  const projects = useProjects()
  const scoped = useProjectSlug()
  const action = useNumberAction()
  const remove = useRemoveNumber()
  const [asking, setAsking] = useState<'skip' | 'remove' | null>(null)
  const [askOpen, setAskOpen] = useState(false)
  const [editing, setEditing] = useState(false)
  const [linking, setLinking] = useState<'link' | 'warmup' | null>(null)
  if (!n) return null
  const projectName = projects.data?.find((p) => p.slug === n.project)?.name ?? n.project
  const used = n.cap_today > 0 ? Math.min(100, Math.round((n.sent_today / n.cap_today) * 100)) : 0
  const ask = (what: 'skip' | 'remove') => {
    setAsking(what)
    setAskOpen(true)
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <SheetContent aria-describedby="wa-n-desc">
        <DialogHeader>
          <DialogTitle className="font-mono text-lg">{formatPhone(n.phone) ?? n.label}</DialogTitle>
          <DialogDescription id="wa-n-desc">
            {n.label} · {scoped ? n.role : projectName ? `${projectName} ${n.role}` : 'not assigned'}
          </DialogDescription>
        </DialogHeader>
        <NumberBadge n={n} withNote />

        {['connected', 'warming', 'active', 'paused'].includes(n.status) ? (
          <div>
            <div className="flex justify-between text-[14px]">
              <span className="font-medium text-heading">Sent today</span>
              <span>
                <strong className="text-heading">{n.sent_today}</strong> of {n.cap_today.toLocaleString('en-US')}
              </span>
            </div>
            <div className="mt-1.5 h-2 rounded bg-divider">
              <div className={cn('h-full rounded', n.status === 'warming' ? 'bg-[#F79009]' : 'bg-brand')} style={{ width: `${used}%` }} />
            </div>
            <div className="mt-1 text-[13px] text-muted-foreground">
              {n.status === 'warming' && n.warmup_day && n.warmup_day < WARMUP.length
                ? `Extra sends wait in the queue until tomorrow (cap ${WARMUP[n.warmup_day].toLocaleString('en-US')})`
                : 'Extra sends wait in the queue until midnight'}
              {n.quiet_hours ? ' · sends 08:00–22:00 PKT' : ''}
            </div>
          </div>
        ) : null}

        <div className="grid grid-cols-3 gap-2">
          <Stat label="Delivered, 7 days" value={pct(n.delivered_7d, n.sent_7d)} />
          <Stat label="Replies, 7 days" value={pct(n.replies_7d, n.sent_7d)} />
          <Stat label="Failed, 7 days" value={String(n.failed_7d)} />
        </div>
        <div className="rounded-[10px] border border-accent-border bg-[#F3FAFC] p-3 text-[14px] text-subtle">
          Replies help: people answering the number&apos;s messages tells WhatsApp it is wanted.
        </div>
        {n.last_error && ['reconnecting', 'disconnected', 'logged_out', 'banned'].includes(n.status) ? (
          <Alert tone="warning">OpenWA: {n.last_error}</Alert>
        ) : null}
        {action.error ? <Alert tone="danger">{errorMessage(action.error)}</Alert> : null}

        <div className="mt-auto flex flex-col gap-2 border-t border-divider pt-3">
          {n.status === 'pending_link' ? <Button onClick={() => setLinking('link')}>Link the phone</Button> : null}
          {n.status === 'logged_out' || n.status === 'banned' ? (
            <Button
              disabled={action.isPending}
              onClick={async () => {
                const ok = await action.mutateAsync({ id: n.id, action: 'relink' }).then(() => true).catch(() => false)
                if (ok) setLinking('link')
              }}
            >
              Link the phone again
            </Button>
          ) : null}
          {n.status === 'connected' ? <Button onClick={() => setLinking('warmup')}>Set up warm-up</Button> : null}
          {n.status === 'reconnecting' || n.status === 'disconnected' ? (
            <Button disabled={action.isPending} onClick={() => action.mutate({ id: n.id, action: 'reconnect' })}>Reconnect now</Button>
          ) : null}
          {n.status === 'paused' ? (
            <Button disabled={action.isPending} onClick={() => action.mutate({ id: n.id, action: 'resume' })}>Resume sending</Button>
          ) : null}
          {n.status === 'warming' || n.status === 'active' || n.status === 'connected' ? (
            <Button variant="secondary" disabled={action.isPending} onClick={() => action.mutate({ id: n.id, action: 'pause' })}>
              {n.status === 'warming' ? 'Pause warm-up' : 'Pause sending'}
            </Button>
          ) : null}
          {n.status === 'warming' || n.status === 'connected' ? (
            <Button variant="danger-outline" onClick={() => ask('skip')}>Skip to full cap (risky)</Button>
          ) : null}
          <div className="flex gap-2">
            <Button variant="secondary" className="flex-1" onClick={() => setEditing(true)}>Edit</Button>
            <Button variant="danger-outline" className="flex-1" onClick={() => ask('remove')}>Remove number</Button>
          </div>
        </div>

        {editing ? <EditNumberDialog n={n} open onOpenChange={setEditing} /> : null}
        {linking ? (
          <AddNumberSheet key={`${n.id}-${linking}`} open existing={n} start={linking} onOpenChange={(o) => (o ? null : setLinking(null))} />
        ) : null}
        <ConfirmDialog
          open={askOpen}
          onOpenChange={setAskOpen}
          title={asking === 'skip' ? 'Skip the warm-up?' : 'Remove this number?'}
          description={
            asking === 'skip' ? (
              <>The number may send up to {n.full_cap.toLocaleString('en-US')} messages today. New numbers that send a lot at once are more likely to be banned.</>
            ) : (
              <>Floor logs the phone out of WhatsApp and stops using it. Its messages stay in the log.</>
            )
          }
          confirmLabel={asking === 'skip' ? 'Skip warm-up' : 'Remove number'}
          onConfirm={async () => {
            if (asking === 'skip') await action.mutateAsync({ id: n.id, action: 'skip' })
            else {
              await remove.mutateAsync(n.id)
              onOpenChange(false)
            }
          }}
        />
      </SheetContent>
    </Dialog>
  )
}
