// Billing's shared parts (design: "Round 10 · Billing and payments"): money, amounts in each
// line's own unit, the bill's lines, the spend limit dialog and the neutral callout pages show
// when a team nears or reaches its limit.

import { initializePaddle, type Paddle, type PaddleEventData } from '@paddle/paddle-js'
import { CircleAlertIcon, type LucideIcon, TriangleAlertIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input, Label } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { type PaddleSetup, type BillLine, type Standing, errorMessage } from '@/lib/api'
import { useSetSpendLimit } from '@/lib/queries'
import { cn, formatBytes } from '@/lib/utils'

/** Cents as dollars: $50.96, or $50 for whole amounts when `whole`. */
export function money(cents: number, whole = false) {
  const d = cents / 100
  if (whole && Number.isInteger(d)) return `$${d.toLocaleString('en-US')}`
  return `$${d.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`
}

const BYTES = new Set(['data_out_bytes', 'database_bytes', 'file_bytes'])

/** An amount of a meter in its own unit: 22.4M calls, 1.2 GB, 214 devices. */
export function amount(meter: string, n: number) {
  if (BYTES.has(meter)) return formatBytes(n)
  if (meter === 'function_cpu_ms') return `${compact(n)} ms`
  return compact(n)
}

function compact(n: number) {
  if (n >= 1e9) return `${+(n / 1e9).toFixed(1)}B`
  if (n >= 1e6) return `${+(n / 1e6).toFixed(1)}M`
  if (n >= 1e4) return `${+(n / 1e3).toFixed(1)}k`
  return Math.round(n).toLocaleString('en-US')
}

/** A line's rate: $0.30 per 1M, $0.03 each, $0.12 a GB. */
export function rate(l: { price: number; unit: string }) {
  const p = l.price < 0.1 ? l.price.toFixed(3).replace(/0$/, '') : l.price.toFixed(2)
  return `$${p} ${l.unit}`
}

/** "18 Dec" for a period's ends. */
export function day(iso: string) {
  return new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' }).format(new Date(iso))
}

/** The period: "1 Dec – 1 Jan". */
export function periodText(s: Pick<Standing, 'period_start' | 'period_end'>) {
  // The end is exclusive: a period to 1 Jan ends with 31 Dec.
  return `${day(s.period_start)} – ${day(new Date(new Date(s.period_end).getTime() - 864e5).toISOString())}`
}

/** A bar of how much of an allowance, cap or limit is used. */
export function Meter({ used, of, label, allowance }: { used: number; of: number; label: string; allowance?: boolean }) {
  const pct = of > 0 ? Math.min(100, (used / of) * 100) : 0
  return (
    <span
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={of}
      aria-valuenow={Math.min(used, of)}
      className="relative block h-1.5 w-full overflow-hidden rounded-full bg-muted"
    >
      <span
        // Past an allowance is billed, not a problem: only caps and limits turn amber and red.
        className={cn('absolute inset-y-0 left-0 rounded-full', allowance ? 'bg-brand' : pct >= 100 ? 'bg-destructive' : pct >= 80 ? 'bg-warning' : 'bg-brand')}
        style={{ width: `${pct}%` }}
      />
    </span>
  )
}

/**
 * Each line of the bill: what was used, what's included, the rate, and what past the allowance
 * costs. Lines Floor doesn't count yet say so and cost nothing.
 */
export function BillLines({ lines, paid, costs = true }: { lines: BillLine[]; paid: boolean; costs?: boolean }) {
  return (
    <Table stackBelow={640}>
      <TableHeader>
        <TableRow>
          <TableHead>What</TableHead>
          <TableHead className="w-[28%]">Used of what's included</TableHead>
          <TableHead className="text-right">Rate past it</TableHead>
          {costs ? <TableHead className="text-right">Cost</TableHead> : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {lines.map((l) => (
          <TableRow key={l.meter}>
            <TableCell>
              <span className="flex flex-col">
                <span className="text-heading">{l.label}</span>
                {!l.counted ? <span className="text-[12.5px] text-faint">Not counted yet</span> : null}
              </span>
            </TableCell>
            <TableCell>
              <span className="flex flex-col gap-1.5">
                <span className="text-[13px] whitespace-nowrap tabular-nums">
                  {l.counted ? amount(l.meter, l.used) : '—'} <span className="text-faint">of {amount(l.meter, l.included)}</span>
                </span>
                <Meter allowance used={l.counted ? l.used : 0} of={l.included} label={`${l.label} used of what's included`} />
              </span>
            </TableCell>
            <TableCell className="text-right whitespace-nowrap text-muted-foreground tabular-nums">{rate(l)}</TableCell>
            {costs ? (
              <TableCell className={cn('text-right whitespace-nowrap tabular-nums', l.cost_cents ? 'text-heading' : 'text-faint')}>
                {paid ? money(l.cost_cents) : '—'}
              </TableCell>
            ) : null}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

/** A neutral callout: a toned icon chip, its words, and an action on the right. */
export function Callout({
  tone,
  icon,
  title,
  children,
  action,
}: {
  tone: 'warning' | 'danger'
  icon?: LucideIcon
  title: React.ReactNode
  children?: React.ReactNode
  action?: React.ReactNode
}) {
  const Icon: LucideIcon = icon ?? (tone === 'danger' ? CircleAlertIcon : TriangleAlertIcon)
  return (
    <Card role={tone === 'danger' ? 'alert' : 'status'} className="flex-row flex-wrap items-center gap-3 px-4 py-3.5">
      <span
        aria-hidden="true"
        className={cn(
          'flex size-8 shrink-0 items-center justify-center rounded-lg',
          tone === 'danger' ? 'bg-destructive-bg text-destructive' : 'bg-warning-bg text-warning',
        )}
      >
        <Icon className="size-4" />
      </span>
      <span className="flex min-w-0 flex-[1_1_320px] flex-col">
        <span className="font-medium text-heading">{title}</span>
        {children ? <span className="text-[13px] text-muted-foreground">{children}</span> : null}
      </span>
      {action}
    </Card>
  )
}

/** What a team's standing needs said, as a callout: near, reached, slowed, or a failed payment. */
export function StandingCallout({ s, owner, onLimit }: { s: Standing; owner: boolean; onLimit?: () => void }) {
  const limit = s.spend_limit_cents
  const change =
    owner && onLimit ? (
      <Button size="sm" variant="secondary" onClick={onLimit}>
        Change the limit
      </Button>
    ) : null
  const askOwner = owner ? '' : ' An owner can raise it.'
  const full = s.caps.filter((c) => c.used >= c.limit)
  if (full.length)
    return (
      <Callout tone="danger" title={`${list(full.map((c) => c.label))} reached Free's ${full.length === 1 ? 'cap' : 'caps'}`}>
        {stoppedWhat(full.map((c) => c.meter))} until {full.every((c) => LEVELS.includes(c.meter)) ? 'you use less' : day(s.period_end)}
        {s.plan === 'paid'
          ? ', or until the payment goes through.'
          : owner
            ? '. Move to Paid in Billing to carry on now.'
            : '. An owner can move the team to Paid.'}
      </Callout>
    )
  const close = s.caps.filter((c) => c.limit > 0 && c.used / c.limit >= 0.8)
  if (close.length && s.state === 'free')
    return (
      <Callout tone="warning" title={`${list(close.map((c) => c.label))} ${close.length === 1 ? 'is' : 'are'} past 80% of Free's cap`}>
        At the cap, that stops{close.every((c) => LEVELS.includes(c.meter)) ? '' : ` until ${day(s.period_end)}`}.{owner ? ' Paid has far bigger allowances.' : ''}
      </Callout>
    )
  if (s.state === 'past_due')
    return (
      <Callout tone="danger" title="Your last payment didn't go through">
        Paddle is trying the card again.{' '}
        {s.past_due_since
          ? `If it still fails by ${day(new Date(new Date(s.past_due_since).getTime() + 14 * 864e5).toISOString())}, `
          : 'If it keeps failing, '}
        the team moves to Free's caps. Nothing is deleted.
      </Callout>
    )
  if (s.state === 'slowed' && limit !== null)
    return (
      <Callout tone="danger" title={`Usage reached your ${money(limit, true)} limit, so your apps are slowed`} action={change}>
        Function calls and messages are slowed until {day(s.period_end)} or until the limit goes up.{askOwner}
      </Callout>
    )
  if (s.state === 'reached' && limit !== null)
    return (
      <Callout tone="danger" title={`Usage reached your ${money(limit, true)} limit`} action={change}>
        Everything keeps running{s.grace_ends_at ? ` until ${day(s.grace_ends_at)}` : ''}; after that your apps are slowed until the period ends.{askOwner}
      </Callout>
    )
  if (s.state === 'near' && limit !== null)
    return (
      <Callout tone="warning" title={`Usage is at ${s.percent}% of your ${money(limit, true)} limit`} action={change}>
        {money(s.bill.usage_cents)} so far, and the period ends {day(s.period_end)}.{askOwner}
      </Callout>
    )
  return null
}

function list(xs: string[]) {
  if (xs.length <= 1) return xs.join('')
  return `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`
}

/** Caps on what there is now, not on what a period adds up to: using less lifts them. */
const LEVELS = ['active_devices', 'database_bytes', 'file_bytes']

const STOPS: Record<string, string> = {
  function_calls: 'functions don’t run',
  device_messages: 'messages from devices are dropped',
  active_devices: 'no new devices can join',
  database_bytes: 'databases only read',
  file_bytes: 'no new files can be added',
}

/** What stops at each cap, in a sentence: "Functions don't run and no new files can be added". */
function stoppedWhat(meters: string[]) {
  const s = list(meters.map((m) => STOPS[m] ?? `${m} stops`))
  return s.charAt(0).toUpperCase() + s.slice(1)
}

const PRESETS = [2500, 5000, 10000, 25000]

/** Change the spend limit: an amount with presets, or no limit, and what happens at it. */
export function SpendLimitDialog({
  open,
  onOpenChange,
  current,
  graceDays,
  notifyAt,
}: {
  open: boolean
  onOpenChange: (o: boolean) => void
  current: number | null
  graceDays: number
  notifyAt: number[]
}) {
  const set = useSetSpendLimit()
  const [none, setNone] = useState(current === null)
  const [dollars, setDollars] = useState(current === null ? '50' : String(current / 100))
  useEffect(() => {
    if (open) {
      setNone(current === null)
      setDollars(current === null ? '50' : String(current / 100))
    }
  }, [open, current])
  const cents = Math.round(Number(dollars) * 100)
  const ok = none || (Number.isFinite(cents) && cents >= 0 && cents <= 100_000_000)
  const save = () =>
    set.mutate(none ? null : cents, {
      onSuccess: () => {
        toast.success(none ? 'No spend limit now' : `Spend limit is ${money(cents, true)}`)
        onOpenChange(false)
      },
      onError: (e) => toast.error('Not changed', errorMessage(e)),
    })
  const steps = [
    `Owners get an email at ${notifyAt.slice(0, -1).join('% and ')}% of the limit.`,
    `At the limit, another email. Everything keeps running for ${graceDays} days.`,
    'After that, function calls and messages are slowed until the next period, or until you raise the limit.',
    'Nothing is ever stopped or deleted because of the limit.',
  ]
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Spend limit</DialogTitle>
        </DialogHeader>
        <p className="m-0 text-[14px] text-muted-foreground">
          The most usage past your allowances may cost in one period. The $5 base doesn't count toward it.
        </p>
        <div className="flex flex-col gap-2">
          <Label htmlFor="limit-amount">Limit a period</Label>
          <div className="flex flex-wrap items-center gap-2">
            <span className="relative w-36">
              <span aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint">
                $
              </span>
              <Input
                id="limit-amount"
                type="number"
                min={0}
                step={5}
                disabled={none}
                value={dollars}
                onChange={(e) => setDollars(e.target.value)}
                className="pl-7 tabular-nums"
              />
            </span>
            {PRESETS.map((p) => (
              <Button
                key={p}
                size="sm"
                variant={!none && cents === p ? 'primary' : 'secondary'}
                aria-pressed={!none && cents === p}
                onClick={() => {
                  setNone(false)
                  setDollars(String(p / 100))
                }}
              >
                {money(p, true)}
              </Button>
            ))}
            <Button size="sm" variant={none ? 'primary' : 'secondary'} aria-pressed={none} onClick={() => setNone(!none)}>
              No limit
            </Button>
          </div>
        </div>
        <div className="flex flex-col gap-2">
          <span className="text-[12.5px] font-medium text-faint">What happens at the limit</span>
          <ol className="m-0 flex list-none flex-col gap-2 p-0">
            {steps.map((s, i) => (
              <li key={s} className="flex items-start gap-2.5 text-[13.5px]">
                <span
                  aria-hidden="true"
                  className="flex size-5 shrink-0 items-center justify-center rounded-full border border-border text-[11px] text-muted-foreground tabular-nums"
                >
                  {i + 1}
                </span>
                <span>{s}</span>
              </li>
            ))}
          </ol>
        </div>
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button disabled={!ok || set.isPending} onClick={save} data-agent-confirm="Change the team's spend limit">
            {set.isPending ? 'Saving…' : 'Save limit'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

let loaded: Promise<Paddle | undefined> | null = null
let listeners: ((e: PaddleEventData) => void)[] = []

/**
 * Paddle.js, loaded once from Paddle's CDN. Card details only ever go into Paddle's own frame:
 * Floor never sees them.
 */
export function usePaddle(setup: PaddleSetup | null | undefined, onEvent?: (e: PaddleEventData) => void) {
  const [paddle, setPaddle] = useState<Paddle | undefined>()
  const handler = useRef(onEvent)
  useEffect(() => {
    handler.current = onEvent
  })
  useEffect(() => {
    if (!setup) return
    loaded ??= initializePaddle({
      token: setup.client_token,
      environment: setup.environment,
      eventCallback: (e) => {
        for (const l of listeners) l(e)
      },
    })
    const mine = (e: PaddleEventData) => handler.current?.(e)
    listeners.push(mine)
    let live = true
    loaded.then((p) => live && setPaddle(p)).catch(() => undefined)
    return () => {
      live = false
      listeners = listeners.filter((l) => l !== mine)
    }
  }, [setup?.client_token, setup?.environment]) // eslint-disable-line react-hooks/exhaustive-deps
  return paddle
}
