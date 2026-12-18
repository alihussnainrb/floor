// Billing (design: "Round 10 · Admin panel", Billing): what Paid teams owe this period, who is
// near or past their limit or behind on a payment, recent payments from Paddle, and the prices
// floord read from its prices file.

import { SearchIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { Fact, PageWithRail, Panel, Rail, RailSection, Stat, Stats, TeamTile } from '@/components/admin/parts'
import { amount, day, money, rate } from '@/components/billing/parts'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type AdminBillingTeam, type BillingState, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAdminBilling } from '@/lib/queries'
import { formatDate } from '@/lib/utils'

export const STATE: Record<BillingState, { label: string; tone: 'success' | 'warning' | 'danger' | 'neutral' }> = {
  free: { label: 'Free', tone: 'neutral' },
  ok: { label: 'Paid', tone: 'success' },
  near: { label: 'Near limit', tone: 'warning' },
  reached: { label: 'At limit', tone: 'danger' },
  slowed: { label: 'Slowed', tone: 'danger' },
  past_due: { label: 'Payment failed', tone: 'danger' },
}

type Show = 'paid' | 'all' | 'attention'

export function AdminBilling() {
  const navigate = useNavigate()
  const billing = useAdminBilling()
  const [query, setQuery] = useState('')
  const [show, setShow] = useState<Show>('paid')
  const d = billing.data
  if (billing.isPending) return <p className="m-0 text-muted-foreground">Loading billing…</p>
  if (billing.error || !d) return <p className="m-0 text-destructive">{errorMessage(billing.error)}</p>

  const attention = (t: AdminBillingTeam) => ['near', 'reached', 'slowed', 'past_due'].includes(t.state)
  const q = query.trim().toLowerCase()
  const rows = d.teams
    .filter((t) => (show === 'paid' ? t.plan === 'paid' : show === 'attention' ? attention(t) : true))
    .filter((t) => !q || t.name.toLowerCase().includes(q) || t.slug.includes(q))
    .sort((a, b) => b.total_cents - a.total_cents || a.name.localeCompare(b.name))
  const failed = d.teams.filter((t) => t.state === 'past_due').length
  const near = d.teams.filter((t) => ['near', 'reached', 'slowed'].includes(t.state)).length
  const free = d.teams.filter((t) => t.plan === 'free').length

  return (
    <>
      <PageHeader title="Billing" description="What Paid teams owe this period, who needs a look, and what Paddle took." />
      <PageWithRail
        rail={
          <Rail label="Payments">
            <RailSection title="Paddle">
              <Fact label="Mode">
                {d.paddle === null ? (
                  'Not set up: add [billing.paddle] to floord.toml'
                ) : d.paddle === 'sandbox' ? (
                  <span className="flex items-center gap-2">
                    Test mode <Badge tone="warning">Sandbox</Badge>
                  </span>
                ) : (
                  'Live'
                )}
              </Fact>
              <Fact label="Card details">Kept by Paddle only. Floor gets the brand and last four digits.</Fact>
            </RailSection>
            <RailSection title="Rules">
              <Fact label="Base">{money(d.prices.paid.base * 100)} a month per Paid team</Fact>
              <Fact label="Default spend limit">{money(d.prices.paid.default_spend_limit * 100, true)} of usage a period</Fact>
              <Fact label="At the limit">
                Emails at {d.prices.paid.notify_at.join('%, ')}%, then {d.prices.paid.grace_days} days of grace
              </Fact>
              <Fact label="Failed payment">Retried for {d.prices.paid.past_due_days} days, then Free's caps. Nothing deleted.</Fact>
            </RailSection>
            <RailSection title="Prices">
              <ul className="m-0 flex list-none flex-col gap-1.5 p-0 text-[13px]">
                {d.prices.paid.lines.map((l) => (
                  <li key={l.meter} className="flex justify-between gap-3">
                    <span className="truncate text-muted-foreground">{l.label}</span>
                    <span className="whitespace-nowrap tabular-nums">{rate(l)}</span>
                  </li>
                ))}
              </ul>
              <span className="text-[12.5px] text-faint">From floord's prices file. Change it there and restart floord.</span>
            </RailSection>
          </Rail>
        }
      >
        <Stats label="This period">
          <Stat label="Paid teams" value={d.paid_teams} foot={`${free} on Free`} />
          <Stat label="Bases" value={money(d.bases_cents, true)} foot={`${money(d.prices.paid.base * 100)} each`} />
          <Stat label="Usage so far" value={money(d.usage_cents)} foot="Past the allowances" />
          <Stat
            label="Needs a look"
            value={failed + near}
            foot={failed ? `${failed} payment${failed === 1 ? '' : 's'} failed` : near ? `${near} near or at the limit` : 'Nobody'}
            tone={failed ? 'danger' : near ? 'warning' : 'muted'}
          />
        </Stats>
        <Card aria-label="Teams" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-col border-b border-divider px-4 py-2.5">
            <h2 className="m-0 text-[14px] font-medium text-heading">Teams</h2>
            <span className="text-[12.5px] text-muted-foreground">This period's bill so far, and how close each is to its spend limit.</span>
          </div>
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-2.5">
            <span className="relative min-w-0 flex-[1_1_220px] sm:max-w-[300px]">
              <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" />
              <Input
                aria-label="Search teams"
                type="search"
                placeholder="Search teams"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                className="h-8 pl-9"
              />
            </span>
            <Select
              aria-label="Show"
              value={show}
              onValueChange={(v) => setShow(v as Show)}
              className="ml-auto min-w-44"
              options={[
                { value: 'paid', label: 'Paid teams' },
                { value: 'attention', label: 'Needs a look' },
                { value: 'all', label: 'Every team' },
              ]}
            />
          </div>
          {rows.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">{show === 'paid' ? 'No team is on Paid yet.' : 'No teams match.'}</p>
          ) : (
            <Table stackBelow={640}>
              <TableHeader>
                <TableRow>
                  <TableHead>Team</TableHead>
                  <TableHead>State</TableHead>
                  <TableHead className="text-right">So far</TableHead>
                  <TableHead className="text-right">Spend limit</TableHead>
                  <TableHead className="text-right">Period ends</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((t) => {
                  const st = STATE[t.state]
                  return (
                    <TableRow key={t.slug} className="cursor-pointer" onClick={() => navigate(paths.adminTeam(t.slug))}>
                      <TableCell>
                        <span className="flex min-w-0 items-center gap-3">
                          <TeamTile name={t.name} />
                          <Link
                            to={paths.adminTeam(t.slug)}
                            className="truncate text-heading no-underline hover:underline"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {t.name}
                          </Link>
                        </span>
                      </TableCell>
                      <TableCell>
                        <Badge tone={st.tone}>{st.label}</Badge>
                      </TableCell>
                      <TableCell className="text-right tabular-nums">{t.plan === 'paid' ? money(t.total_cents) : '—'}</TableCell>
                      <TableCell className="text-right whitespace-nowrap tabular-nums">
                        {t.plan !== 'paid' ? (
                          '—'
                        ) : t.spend_limit_cents === null ? (
                          'None'
                        ) : (
                          <>
                            {t.percent}% <span className="text-faint">of {money(t.spend_limit_cents, true)}</span>
                          </>
                        )}
                      </TableCell>
                      <TableCell className="text-right whitespace-nowrap text-muted-foreground">{day(t.period_end)}</TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
          )}
        </Card>
        <Panel id="bl-receipts" title="Payments" sub="The latest Paddle took, from every team.">
          {d.receipts.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">No payments yet.</p>
          ) : (
            <Table stackBelow={560}>
              <TableHeader>
                <TableRow>
                  <TableHead>Date</TableHead>
                  <TableHead>Team</TableHead>
                  <TableHead>Status</TableHead>
                  <TableHead className="text-right">Amount</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {d.receipts.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell className="whitespace-nowrap">{r.billed_at ? formatDate(r.billed_at) : '—'}</TableCell>
                    <TableCell>
                      <Link to={paths.adminTeam(r.slug)} className="text-heading no-underline hover:underline">
                        {r.team}
                      </Link>
                    </TableCell>
                    <TableCell>
                      <Badge tone={r.status === 'completed' || r.status === 'paid' ? 'success' : r.status === 'past_due' ? 'danger' : 'neutral'}>
                        {r.status === 'completed' || r.status === 'paid' ? 'Paid' : r.status === 'past_due' ? 'Failed' : r.status}
                      </Badge>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{money(r.amount_cents)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Panel>
        <Panel id="bl-free" title="Free caps" sub="A Free team stops at these each month.">
          <ul className="m-0 grid list-none grid-cols-2 gap-x-6 gap-y-2 p-4 text-[13.5px] md:grid-cols-3">
            <li className="flex justify-between gap-2">
              <span className="text-muted-foreground">Projects</span>
              <span className="tabular-nums">{d.prices.free.projects}</span>
            </li>
            {d.prices.free.caps.map((c) => (
              <li key={c.meter} className="flex justify-between gap-2">
                <span className="truncate text-muted-foreground">{d.prices.paid.lines.find((l) => l.meter === c.meter)?.label ?? c.meter}</span>
                <span className="whitespace-nowrap tabular-nums">{amount(c.meter, c.limit)}</span>
              </li>
            ))}
          </ul>
        </Panel>
      </PageWithRail>
    </>
  )
}
