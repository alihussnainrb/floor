// A team's Billing (design: "Round 10 · Billing and payments", R10-TeamBilling and
// R10-TeamGoPaid). Owners only, on Floor's hosted service. Paid: the plan, this period's bill,
// the card (in Paddle), receipts, the spend limit and moving to Free. Paid that Floor gave: what it
// used, and a way to add a card and start paying. Free: Free next to Paid,
// then Go Paid: the order, a spend limit to start with, and Paddle's form in the page, which
// `floord paddle-setup` gives the console's look. Card details only go into Paddle's own frame:
// Floor never sees them.

import type { CheckoutEventsData, PaddleEventData } from '@paddle/paddle-js'
import { useQueryClient } from '@tanstack/react-query'
import { ArrowLeftIcon, CheckIcon, CreditCardIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router'

import { Fact, PageWithRail, Panel, Rail, RailSection } from '@/components/admin/parts'
import { BillLines, Callout, SpendLimitDialog, StandingCallout, amount, day, money, periodText, rate, usePaddle } from '@/components/billing/parts'
import { useConfirm } from '@/components/Confirm'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { PageSkeleton } from '@/components/ui/skeleton'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { type PaddleSetup, type TeamBilling, api, errorMessage } from '@/lib/api'
import { useChangeCard, useCheckout, useKeepPaid, useMoveToFree, useTeamBilling } from '@/lib/queries'
import { useTheme } from '@/lib/theme'
import { cn, formatDate } from '@/lib/utils'

export function TeamBillingPage() {
  const billing = useTeamBilling()
  const b = billing.data
  if (billing.isPending) return <PageSkeleton />
  if (billing.error || !b) return <p className="m-0 text-destructive">{errorMessage(billing.error)}</p>
  if (b.plan !== 'paid') return <FreeBilling b={b} />
  return b.billed ? <PaidBilling b={b} /> : <GivenPaid b={b} />
}

/**
 * Floor gave the team Paid: there's no bill or limit, so what it used, and a way to add a card.
 * Paddle keeps a card only with a subscription, so adding one starts the usual bill (`?go=paid`).
 */
function GivenPaid({ b }: { b: TeamBilling }) {
  const [params, setParams] = useSearchParams()
  // Paddle's emails link here with a transaction to pay: Paddle.js opens it as it loads.
  const [linked] = useState(() => params.has('_ptxn'))
  usePaddle(linked ? b.checkout : null)
  if (params.get('go') === 'paid') return <GoPaid b={b} given onBack={() => setParams({})} />
  return (
    <>
      <PageHeader title="Billing" description="Floor gave your team Paid. Nothing is charged, and there's no spend limit." />
      <Panel
        id="bill-card"
        title="Card"
        sub="Kept by Paddle, who charges it. Floor never sees the number."
        right={
          b.checkout ? (
            <Button size="sm" variant="secondary" onClick={() => setParams({ go: 'paid' })}>
              Add a card
            </Button>
          ) : null
        }
      >
        <CardRow title="No card">
          {b.checkout
            ? `You don't need one. Adding it starts your bill: ${money(b.base_cents, true)} a month, plus usage past what's included.`
            : "You don't need one, and this Floor isn't set up to take payments yet."}
        </CardRow>
      </Panel>
      <Panel id="bill-now" title="This period's usage" sub={`${periodText(b)}. What it would have cost; nothing is charged.`}>
        <BillLines lines={b.bill.lines} paid />
      </Panel>
    </>
  )
}

function PaidBilling({ b }: { b: TeamBilling }) {
  const [limitOpen, setLimitOpen] = useState(false)
  // Paddle's emails link here to pay or change the card: Paddle.js opens the link's transaction
  // as it loads.
  const [linked] = useState(() => new URLSearchParams(window.location.search).has('_ptxn'))
  usePaddle(linked ? b.checkout : null)
  const notCharged = b.bill.base_cents + b.bill.usage_cents - b.bill.total_cents
  return (
    <>
      <PageHeader title="Billing" description="Your plan, this period's bill, the card it goes on, and your receipts. Payments are handled by Paddle." />
      <PageWithRail rail={<BillingRail b={b} onLimit={() => setLimitOpen(true)} />}>
        <PlanStrip b={b} />
        <StandingCallout s={b} owner onLimit={() => setLimitOpen(true)} />
        {b.cancel_at ? <KeepPaid b={b} /> : null}
        <Panel id="bill-now" title="This period's bill" sub={`${periodText(b)}. Charged on ${day(b.period_end)}, the base for next period with it.`}>
          <BillLines lines={b.bill.lines} paid />
          <div className="flex flex-col gap-1 border-t border-divider px-4 py-3 text-[13.5px]">
            <span className="flex justify-between">
              <span className="text-muted-foreground">Base</span>
              <span className="tabular-nums">{money(b.bill.base_cents)}</span>
            </span>
            <span className="flex justify-between">
              <span className="text-muted-foreground">Usage past the allowances</span>
              <span className="tabular-nums">{money(b.bill.usage_cents)}</span>
            </span>
            {notCharged > 0 ? (
              <span className="flex justify-between">
                <span className="text-muted-foreground">Past your spend limit, not charged</span>
                <span className="tabular-nums">−{money(notCharged)}</span>
              </span>
            ) : null}
            <span className="flex justify-between font-medium text-heading">
              <span>So far</span>
              <span className="tabular-nums">{money(b.bill.total_cents)}</span>
            </span>
            <span className="text-[12.5px] text-faint">Tax is added by Paddle where it applies.</span>
          </div>
        </Panel>
        <CardPanel b={b} />
        <Receipts b={b} />
      </PageWithRail>
      <SpendLimitDialog
        open={limitOpen}
        onOpenChange={setLimitOpen}
        current={b.spend_limit_cents}
        graceDays={b.prices.paid.grace_days}
        notifyAt={b.prices.paid.notify_at}
      />
    </>
  )
}

const STATES: Record<TeamBilling['state'], { label: string; tone: 'success' | 'warning' | 'danger' }> = {
  free: { label: 'Active', tone: 'success' },
  ok: { label: 'Active', tone: 'success' },
  near: { label: 'Active', tone: 'success' },
  reached: { label: 'Limit reached', tone: 'warning' },
  slowed: { label: 'Slowed', tone: 'danger' },
  past_due: { label: 'Payment failed', tone: 'danger' },
}

function PlanStrip({ b }: { b: TeamBilling }) {
  const state = STATES[b.state]
  return (
    <Card aria-label="Plan" className="flex-row flex-wrap items-center gap-x-8 gap-y-3 px-4 py-3.5">
      <span className="flex items-center gap-2">
        <span className="text-[16px] font-semibold text-heading">Paid</span>
        <Badge tone={state.tone}>{state.label}</Badge>
      </span>
      <Fact label="Price">{money(b.base_cents)} a month + usage</Fact>
      <Fact label="This period">{periodText(b)}</Fact>
      <Fact label="So far">{money(b.bill.total_cents)}</Fact>
      {b.paid_since ? <Fact label="Paid since">{formatDate(b.paid_since)}</Fact> : null}
    </Card>
  )
}

function KeepPaid({ b }: { b: TeamBilling }) {
  const keep = useKeepPaid()
  return (
    <Callout
      tone="warning"
      title={`Your team moves to Free on ${day(b.cancel_at!)}`}
      action={
        <Button
          size="sm"
          variant="secondary"
          disabled={keep.isPending}
          onClick={() =>
            keep.mutate(undefined, { onSuccess: () => toast.success('Staying on Paid'), onError: (e) => toast.error('Not changed', errorMessage(e)) })
          }
        >
          Stay on Paid
        </Button>
      }
    >
      This period's usage is still billed then. After that, Free's caps apply.
    </Callout>
  )
}

/** The card, or that there's none, with a line about it. */
function CardRow({ title, children }: { title: React.ReactNode; children?: React.ReactNode }) {
  return (
    <div className="flex items-center gap-3 px-4 py-3.5">
      <span aria-hidden="true" className="flex size-9 shrink-0 items-center justify-center rounded-lg border border-border bg-muted">
        <CreditCardIcon className="size-4 text-muted-foreground" />
      </span>
      <span className="flex min-w-0 flex-col">
        <span className="text-heading">{title}</span>
        {children ? <span className="text-[12.5px] text-muted-foreground">{children}</span> : null}
      </span>
    </div>
  )
}

function CardPanel({ b }: { b: TeamBilling }) {
  const change = useChangeCard()
  const { ask, pending } = useLeavePaid(b)
  const qc = useQueryClient()
  const [setup, setSetup] = useState<PaddleSetup | null>(null)
  const [txn, setTxn] = useState<string | null>(null)
  const paddle = usePaddle(setup, (e) => {
    if (e.name === 'checkout.completed') {
      toast.success('Card changed')
      setTimeout(() => qc.invalidateQueries({ queryKey: ['team-billing'] }), 3000)
    }
  })
  useEffect(() => {
    if (paddle && txn) {
      paddle.Checkout.open({ transactionId: txn, settings: { displayMode: 'overlay' } })
      setTxn(null)
    }
  }, [paddle, txn])
  const open = () =>
    change.mutate(undefined, {
      onSuccess: (r) => {
        setSetup({ client_token: r.client_token, environment: r.environment })
        setTxn(r.transaction_id)
      },
      onError: (e) => toast.error("Couldn't open Paddle", errorMessage(e)),
    })
  return (
    <Panel
      id="bill-card"
      title="Card"
      sub="Kept by Paddle, who charges it. Floor never sees the number."
      right={
        <span className="flex flex-wrap gap-2">
          {b.cancel_at ? null : (
            <Button
              size="sm"
              variant="ghost"
              disabled={pending}
              onClick={() =>
                ask(
                  'Remove your card?',
                  `To pay with another card, use Change card instead. Paid needs a card, so removing it moves your team to Free on ${day(b.period_end)}. This period's usage is charged to it then, for the last time.`,
                )
              }
            >
              Remove card
            </Button>
          )}
          <Button size="sm" variant="secondary" disabled={change.isPending} onClick={open}>
            {change.isPending ? 'Opening…' : 'Change card'}
          </Button>
        </span>
      }
    >
      {b.card ? (
        <CardRow
          title={
            <>
              <span className="capitalize">{b.card.brand ?? 'Card'}</span> ending {b.card.last4}
            </>
          }
        >
          {[b.card.expires ? `Expires ${b.card.expires}` : null, b.cancel_at ? `Not charged after ${day(b.cancel_at)}` : null].filter(Boolean).join(' · ')}
        </CardRow>
      ) : (
        <CardRow title="Paddle hasn't told Floor which card yet." />
      )}
    </Panel>
  )
}

const STATUS: Record<string, { label: string; tone: 'success' | 'warning' | 'danger' | 'neutral' }> = {
  completed: { label: 'Paid', tone: 'success' },
  paid: { label: 'Paid', tone: 'success' },
  billed: { label: 'Due', tone: 'warning' },
  past_due: { label: 'Failed', tone: 'danger' },
  canceled: { label: 'Cancelled', tone: 'neutral' },
}

function Receipts({ b }: { b: TeamBilling }) {
  const [opening, setOpening] = useState<string | null>(null)
  const download = (id: string) => {
    setOpening(id)
    api
      .receiptUrl(id)
      .then((r) => window.open(r.url, '_blank', 'noopener'))
      .catch((e) => toast.error("Couldn't get the receipt", errorMessage(e)))
      .finally(() => setOpening(null))
  }
  return (
    <Panel id="bill-receipts" title="Receipts" sub="Each payment Paddle took, as a PDF from Paddle.">
      {b.receipts.length === 0 ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">No payments yet.</p>
      ) : (
        <Table stackBelow={560}>
          <TableHeader>
            <TableRow>
              <TableHead>Date</TableHead>
              <TableHead>Period</TableHead>
              <TableHead>Status</TableHead>
              <TableHead className="text-right">Amount</TableHead>
              <TableHead>
                <span className="sr-only">Receipt</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {b.receipts.map((r) => {
              const st = STATUS[r.status] ?? { label: r.status, tone: 'neutral' as const }
              return (
                <TableRow key={r.id}>
                  <TableCell className="whitespace-nowrap">{r.billed_at ? formatDate(r.billed_at) : '—'}</TableCell>
                  <TableCell className="whitespace-nowrap text-muted-foreground">
                    {r.period_start && r.period_end ? periodText({ period_start: r.period_start, period_end: r.period_end }) : '—'}
                  </TableCell>
                  <TableCell>
                    <Badge tone={st.tone}>{st.label}</Badge>
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{money(r.amount_cents)}</TableCell>
                  <TableCell className="text-right">
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={opening === r.id}
                      onClick={() => download(r.id)}
                      aria-label={`Download the receipt for ${r.invoice_number ?? r.id}`}
                    >
                      {opening === r.id ? 'Opening…' : 'PDF'}
                    </Button>
                  </TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      )}
    </Panel>
  )
}

/** Leaving Paid when the period ends: from the Plan section, or by removing the card. */
function useLeavePaid(b: TeamBilling) {
  const move = useMoveToFree()
  const confirm = useConfirm()
  const ask = (title: string, first: string) =>
    confirm({
      title,
      description: `${first} After that, Free's caps apply: if you use more, things stop until the month starts over. Nothing is deleted.`,
      confirmLabel: 'Move to Free',
      destructive: true,
      onConfirm: () => move.mutateAsync(undefined).then(() => toast.success(`Moving to Free on ${day(b.period_end)}`)),
    })
  return { ask, pending: move.isPending }
}

function BillingRail({ b, onLimit }: { b: TeamBilling; onLimit: () => void }) {
  const { ask, pending } = useLeavePaid(b)
  const toFree = () => ask('Move to Free?', `Your team stays on Paid until ${day(b.period_end)}, and this period's usage is billed then.`)
  return (
    <Rail label="Billing settings">
      <RailSection title="Spend limit">
        <Fact label="Limit a period">{b.spend_limit_cents !== null ? money(b.spend_limit_cents, true) : 'No limit'}</Fact>
        <span className="text-[12.5px] text-muted-foreground">
          Owners get an email at {b.prices.paid.notify_at.join('%, ')}%. The base doesn't count toward it.
        </span>
        <Button size="sm" variant="secondary" className="self-start" onClick={onLimit}>
          Change the limit
        </Button>
      </RailSection>
      <RailSection title="Owners">
        <span className="text-[12.5px] text-muted-foreground">They see Billing and get its emails.</span>
        <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[13.5px]">
          {b.owners.map((o) => (
            <li key={o} className="truncate">
              {o}
            </li>
          ))}
        </ul>
      </RailSection>
      {!b.cancel_at ? (
        <RailSection title="Plan">
          <span className="text-[12.5px] text-muted-foreground">Move to Free at the end of this period. You can come back any time.</span>
          <Button size="sm" variant="danger-outline" className="self-start" disabled={pending} onClick={toFree}>
            Move to Free
          </Button>
        </RailSection>
      ) : null}
    </Rail>
  )
}

// --- Free: going Paid ---------------------------------------------------------------------

const LIMITS = [
  { value: '5000', label: '$50', about: 'Most teams start here. You can change it any time.' },
  { value: '10000', label: '$100', about: 'For a fleet that is growing.' },
  { value: 'none', label: 'No limit', about: 'Usage is always billed in full. Emails still come at each step.' },
]

/** On Free: what Paid adds, and the way to it. Checkout is a step of its own (`?go=paid`). */
function FreeBilling({ b }: { b: TeamBilling }) {
  const [params, setParams] = useSearchParams()
  // Paddle's emails link here with a transaction to pay: Paddle.js opens it as it loads.
  const [linked] = useState(() => params.has('_ptxn'))
  usePaddle(linked ? b.checkout : null)
  if (params.get('go') === 'paid') return <GoPaid b={b} onBack={() => setParams({})} />

  const free = (m: string) => b.prices.free.caps.find((c) => c.meter === m)
  const rows = b.prices.paid.lines.filter((l) => l.meter !== 'function_cpu_ms')
  return (
    <>
      <PageHeader
        title="Billing"
        description={`Your team is on Free. Paid is ${money(b.base_cents, true)} a month with far bigger allowances, and you only pay for what you use past them.`}
        actions={<Button onClick={() => setParams({ go: 'paid' })}>Go Paid</Button>}
      />
      <StandingCallout s={b} owner />
      <Panel id="go-compare" title="Free and Paid" sub="What each includes every month">
        <Table stackBelow={560}>
          <TableHeader>
            <TableRow>
              <TableHead>What</TableHead>
              <TableHead className="text-right">Free, now</TableHead>
              <TableHead className="text-right">Paid includes</TableHead>
              <TableHead className="text-right">Past it</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow>
              <TableCell className="text-heading">Price</TableCell>
              <TableCell className="text-right">$0</TableCell>
              <TableCell className="text-right">{money(b.base_cents)} a month</TableCell>
              <TableCell className="text-right text-muted-foreground">—</TableCell>
            </TableRow>
            <TableRow>
              <TableCell className="text-heading">Projects</TableCell>
              <TableCell className="text-right tabular-nums">{b.prices.free.projects}</TableCell>
              <TableCell className="text-right">As many as you need</TableCell>
              <TableCell className="text-right text-muted-foreground">—</TableCell>
            </TableRow>
            {rows.map((l) => {
              const cap = free(l.meter)
              return (
                <TableRow key={l.meter}>
                  <TableCell className="text-heading">{l.label}</TableCell>
                  <TableCell className="text-right whitespace-nowrap tabular-nums">{cap ? amount(l.meter, cap.limit) : '—'}</TableCell>
                  <TableCell className="text-right whitespace-nowrap tabular-nums">{amount(l.meter, l.included)}</TableCell>
                  <TableCell className="text-right whitespace-nowrap text-muted-foreground tabular-nums">{rate(l)}</TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      </Panel>
    </>
  )
}

/** The order as Paddle has it: the tax is only known once it has the country. */
type Order = Pick<CheckoutEventsData, 'currency_code' | 'totals' | 'recurring_totals'>

/** Checkout. `given`: the team has Paid from Floor already, and adds a card to start paying. */
function GoPaid({ b, given, onBack }: { b: TeamBilling; given?: boolean; onBack: () => void }) {
  const theme = useTheme()
  const qc = useQueryClient()
  const [limit, setLimit] = useState('5000')
  const [order, setOrder] = useState<Order | null>(null)
  const [done, setDone] = useState(false)
  const checkout = useCheckout(!!b.checkout)
  const txn = checkout.data?.transaction_id
  const email = b.checkout?.email
  const paddle = usePaddle(b.checkout, (e: PaddleEventData) => {
    if (e.data?.totals) setOrder(e.data)
    if (e.name === 'checkout.completed') {
      setDone(true)
      api
        .setSpendLimit(limit === 'none' ? null : Number(limit))
        .catch((err) => toast.error("The spend limit isn't set: it's $50 until you change it", errorMessage(err)))
      // Paddle tells floord through its webhook; look again once it has.
      for (const ms of [3000, 8000, 15000]) setTimeout(() => qc.invalidateQueries({ queryKey: ['team-billing'] }), ms)
    }
  })
  useEffect(() => {
    if (!paddle || !txn) return
    paddle.Checkout.open({
      transactionId: txn,
      ...(email ? { customer: { email } } : {}),
      settings: {
        displayMode: 'inline',
        variant: 'one-page',
        // Not PayPal: with a second way to pay, Paddle adds a row of tiles whose grey can't be
        // styled, and the card form moves down.
        allowedPaymentMethods: ['card', 'apple_pay', 'google_pay'],
        // Not `paddle-frame`: that's Paddle's own class, and it removes what has it as it opens.
        frameTarget: 'floor-checkout',
        frameInitialHeight: 450,
        // color-scheme: Paddle's page is a light one with light text for the dark theme. In a dark
        // page the browser would paint it white, and its text couldn't be read.
        frameStyle: 'width: 100%; min-width: 286px; background-color: transparent; border: none; color-scheme: light;',
        theme,
        showAddDiscounts: false,
      },
    })
  }, [paddle, txn, email, theme])

  const paid = (n: number) => new Intl.NumberFormat('en-US', { style: 'currency', currency: order?.currency_code ?? 'USD' }).format(n)
  const base = b.base_cents / 100
  const monthly = order?.recurring_totals?.total ?? base
  return (
    <>
      <PageHeader
        title={given ? 'Add a card' : 'Go Paid'}
        description={
          given
            ? "Your team starts paying for Paid today. What it used before today isn't charged."
            : 'More included every month. Past that you pay only for what you use, up to a limit you set.'
        }
        actions={
          <Button variant="ghost" onClick={onBack}>
            <ArrowLeftIcon />
            Back to Billing
          </Button>
        }
      />
      <Card className="gap-0 overflow-hidden p-0">
        {done ? (
          <div className="flex flex-col items-start gap-2 px-6 py-8">
            <span aria-hidden="true" className="flex size-9 items-center justify-center rounded-full bg-success-bg text-success">
              <CheckIcon className="size-5" />
            </span>
            <span className="font-medium text-heading">{given ? 'Your card is added' : "You're on Paid"}</span>
            <span className="text-[13px] text-muted-foreground">Paddle is telling Floor. This page updates in a few seconds.</span>
          </div>
        ) : (
          // The line between the halves is the gap's: it stays between them stacked or side by side.
          <div className="flex flex-wrap gap-px bg-divider">
            <section aria-labelledby="go-order" className="flex min-w-0 flex-[1_1_300px] flex-col gap-6 bg-card p-6">
              <div className="flex flex-col gap-3">
                <h2 id="go-order" className="m-0 text-[14px] font-medium text-heading">
                  Your order
                </h2>
                <dl className="m-0 flex flex-col gap-2 text-[13.5px]">
                  <OrderLine label="Floor Paid, monthly" value={paid(order?.totals.subtotal ?? base)} />
                  <OrderLine label="Tax" value={order?.totals.tax ? paid(order.totals.tax) : 'Added for your country'} quiet={!order?.totals.tax} />
                  <div className="mt-1 border-t border-divider pt-3">
                    <OrderLine label="Due today" value={paid(order?.totals.total ?? base)} strong />
                  </div>
                </dl>
                <p className="m-0 text-[12.5px] text-muted-foreground">
                  Then {paid(monthly)} a month, plus any usage past what's included.{' '}
                  {given ? "If you leave Paid later, your team moves to Free: the Paid that Floor gave it doesn't come back." : 'Move back to Free any time.'}
                </p>
              </div>
              <div className="flex flex-col gap-3">
                <div className="flex flex-col">
                  <h2 className="m-0 text-[14px] font-medium text-heading">Spend limit</h2>
                  <span className="text-[12.5px] text-muted-foreground">The most your usage can cost in a month. The base doesn't count.</span>
                </div>
                <ToggleGroup
                  type="single"
                  variant="segment"
                  aria-label="Spend limit"
                  value={limit}
                  // Pressing the pick again would leave none.
                  onValueChange={(v) => v && setLimit(v)}
                  className="w-full"
                >
                  {LIMITS.map((l) => (
                    <ToggleGroupItem key={l.value} value={l.value} className="flex-1">
                      {l.label}
                    </ToggleGroupItem>
                  ))}
                </ToggleGroup>
                <span className="text-[12.5px] text-muted-foreground">{LIMITS.find((l) => l.value === limit)?.about}</span>
              </div>
            </section>
            <section aria-labelledby="go-pay" className="flex min-w-0 flex-[1.3_1_340px] flex-col gap-4 bg-card p-6">
              <div className="flex flex-col">
                <h2 id="go-pay" className="m-0 text-[14px] font-medium text-heading">
                  Pay
                </h2>
                <span className="text-[12.5px] text-muted-foreground">
                  Paddle takes the payment. Floor never sees your card.
                  {b.checkout?.environment === 'sandbox' ? ' Test mode: no real money moves.' : ''}
                </span>
              </div>
              {checkout.error ? (
                <p className="m-0 text-muted-foreground">Checkout didn't open: {errorMessage(checkout.error)}</p>
              ) : b.checkout ? (
                <div className="relative min-h-[450px]">
                  {order ? null : <p className="absolute m-0 text-[13px] text-muted-foreground">Opening checkout…</p>}
                  <div className="floor-checkout" />
                </div>
              ) : (
                <p className="m-0 text-muted-foreground">This Floor isn't set up to take payments yet. Ask Floor's team, or try again later.</p>
              )}
            </section>
          </div>
        )}
      </Card>
    </>
  )
}

function OrderLine({ label, value, quiet, strong }: { label: string; value: string; quiet?: boolean; strong?: boolean }) {
  return (
    <div className={cn('flex justify-between gap-4', strong && 'font-medium')}>
      <dt className={strong ? 'text-heading' : 'text-muted-foreground'}>{label}</dt>
      <dd className={cn('m-0 text-right tabular-nums', quiet ? 'text-faint' : 'text-heading')}>{value}</dd>
    </div>
  )
}
