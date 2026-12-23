// A team's Usage (design: "Round 10 · Billing and payments", R10-TeamUsage): this period's
// usage against each allowance and its rate, what it has cost day by day against the spend
// limit, and which project used what. Everyone in the team sees it; the limit is owners'.

import { useState } from 'react'
import { Link } from 'react-router'

import { Fact, PageWithRail, Panel, Rail, RailSection, Stat, Stats } from '@/components/admin/parts'
import { BillLines, Meter, SpendLimitDialog, StandingCallout, amount, day, money, periodText } from '@/components/billing/parts'
import { AreaChart } from '@/components/charts/AreaChart'
import { PageHeader } from '@/components/layout/PageHeader'
import { Card } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type TeamUsage, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useConsoleConfig, useTeam, useTeamUsage } from '@/lib/queries'

const SHOWN = ['function_calls', 'active_devices', 'device_messages', 'data_out_bytes', 'database_bytes', 'file_bytes']

function daysLeft(iso: string) {
  return Math.max(0, Math.ceil((new Date(iso).getTime() - Date.now()) / 864e5))
}

export function TeamUsagePage() {
  const usage = useTeamUsage()
  const team = useTeam()
  const hosted = useConsoleConfig().data?.hosted === true
  const owner = team.data?.role === 'owner'
  const [limitOpen, setLimitOpen] = useState(false)
  const u = usage.data

  if (usage.isPending) return <PageSkeleton />
  if (usage.error || !u) return <p className="m-0 text-destructive">{errorMessage(usage.error)}</p>
  const paid = u.plan === 'paid'

  return (
    <>
      <PageHeader
        title="Usage"
        description={
          paid
            ? `What your team used from ${periodText(u)}, against what your plan includes. Usage past it is added to the bill.`
            : `What your team used this month, against Free's caps. Past a cap, that thing stops until the month starts over.`
        }
      />
      <PageWithRail rail={<UsageRail u={u} owner={owner} hosted={hosted} onLimit={() => setLimitOpen(true)} />}>
        <StandingCallout s={u} owner={owner} onLimit={() => setLimitOpen(true)} />
        {paid ? <PaidStats u={u} /> : <FreeStats u={u} />}
        {paid ? (
          <Panel
            id="usage-cost"
            title="Cost so far"
            sub={
              u.spend_limit_cents !== null
                ? `Usage past the allowances, day by day, against your ${money(u.spend_limit_cents, true)} limit`
                : 'Usage past the allowances, day by day'
            }
          >
            <div className="px-3 pt-3 pb-2">
              <AreaChart
                label="Usage cost so far this period, by day"
                points={u.days.map((d) => ({ t: Date.parse(`${d.day}T00:00:00Z`) / 1000, v: d.usage_cents / 100 }))}
                limit={u.spend_limit_cents !== null ? u.spend_limit_cents / 100 : undefined}
                limitLabel="Spend limit"
                height={200}
                formatTime={(t) => day(new Date(t * 1000).toISOString())}
                formatValue={(v) => `$${v % 1 ? v.toFixed(2) : v}`}
              />
            </div>
          </Panel>
        ) : null}
        <Panel
          id="usage-lines"
          title={paid ? 'What your plan includes' : 'Free caps'}
          sub={paid ? 'Each line, its allowance and its rate past it' : 'Each cap, and how close you are'}
        >
          {paid ? (
            <BillLines lines={u.bill.lines} paid />
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {u.caps.map((c) => (
                <li key={c.meter} className="flex flex-col gap-1.5 border-divider px-4 py-3 [&:not(:last-child)]:border-b">
                  <span className="flex items-baseline justify-between gap-3">
                    <span className="text-heading">{c.label}</span>
                    <span className="text-[13px] tabular-nums">
                      {amount(c.meter, c.used)} <span className="text-faint">of {amount(c.meter, c.limit)}</span>
                    </span>
                  </span>
                  <Meter used={c.used} of={c.limit} label={`${c.label} used of Free's cap`} />
                </li>
              ))}
            </ul>
          )}
        </Panel>
        <ByProject u={u} />
      </PageWithRail>
      {owner && hosted ? (
        <SpendLimitDialog open={limitOpen} onOpenChange={setLimitOpen} current={u.spend_limit_cents} graceDays={7} notifyAt={[50, 80, 100]} />
      ) : null}
    </>
  )
}

function PaidStats({ u }: { u: TeamUsage }) {
  const line = (m: string) => u.bill.lines.find((l) => l.meter === m)
  const calls = line('function_calls')
  const devices = line('active_devices')
  return (
    <Stats label="This period">
      <Stat label="Bill so far" value={money(u.bill.total_cents)} foot={`${money(u.bill.base_cents)} base + ${money(u.bill.usage_cents)} usage`} />
      <Stat
        label="Of your spend limit"
        value={u.spend_limit_cents !== null ? `${u.percent}%` : '—'}
        foot={u.spend_limit_cents !== null ? `${money(u.bill.usage_cents)} of ${money(u.spend_limit_cents, true)}` : 'No limit set'}
        tone={u.percent >= 100 ? 'danger' : u.percent >= 80 ? 'warning' : 'muted'}
      />
      <Stat
        label="Function calls"
        value={calls ? amount('function_calls', calls.used) : '—'}
        foot={calls ? `${amount('function_calls', calls.included)} included` : undefined}
      />
      <Stat label="Active devices" value={devices ? devices.used.toLocaleString() : '—'} foot={`Period ends in ${daysLeft(u.period_end)} days`} />
    </Stats>
  )
}

function FreeStats({ u }: { u: TeamUsage }) {
  const cap = (m: string) => u.caps.find((c) => c.meter === m)
  const closest = [...u.caps].sort((a, b) => b.used / b.limit - a.used / a.limit)[0]
  const calls = cap('function_calls')
  const devices = cap('active_devices')
  return (
    <Stats label="This month">
      <Stat label="Plan" value="Free" foot="No bill, hard caps" />
      <Stat
        label="Closest to its cap"
        value={closest ? `${Math.round((closest.used / closest.limit) * 100)}%` : '—'}
        foot={closest?.label}
        tone={closest && closest.used / closest.limit >= 0.8 ? 'warning' : 'muted'}
      />
      <Stat
        label="Function calls"
        value={calls ? amount('function_calls', calls.used) : '—'}
        foot={calls ? `of ${amount('function_calls', calls.limit)}` : undefined}
      />
      <Stat label="Active devices" value={devices ? devices.used.toLocaleString() : '—'} foot={`Month ends in ${daysLeft(u.period_end)} days`} />
    </Stats>
  )
}

function ByProject({ u }: { u: TeamUsage }) {
  const lines = u.bill.lines.filter((l) => SHOWN.includes(l.meter))
  return (
    <Card aria-label="By project" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-col border-b border-divider px-4 py-2.5">
        <h2 className="m-0 text-[14px] font-medium text-heading">By project</h2>
        <span className="text-[12.5px] text-muted-foreground">Which project used what this period.</span>
      </div>
      {u.projects.length === 0 ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">No projects yet.</p>
      ) : (
        <Table stackBelow={720}>
          <TableHeader>
            <TableRow>
              <TableHead>Project</TableHead>
              {lines.map((l) => (
                <TableHead key={l.meter} className="text-right">
                  {l.label}
                </TableHead>
              ))}
            </TableRow>
          </TableHeader>
          <TableBody>
            {u.projects.map((p) => (
              <TableRow key={p.slug}>
                <TableCell>
                  {p.deleted ? (
                    <span className="text-muted-foreground">{p.name} (deleted)</span>
                  ) : (
                    <Link to={paths.project(p.slug)} className="text-heading no-underline hover:underline">
                      {p.name}
                    </Link>
                  )}
                </TableCell>
                {lines.map((l) => (
                  <TableCell key={l.meter} className="text-right whitespace-nowrap tabular-nums">
                    {amount(l.meter, p.used[l.meter] ?? 0)}
                  </TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Card>
  )
}

function UsageRail({ u, owner, hosted, onLimit }: { u: TeamUsage; owner: boolean; hosted: boolean; onLimit: () => void }) {
  const paid = u.plan === 'paid'
  return (
    <Rail label="Your plan">
      <RailSection title="Your plan" link={owner && hosted ? { to: paths.billing, label: 'Billing' } : undefined}>
        <Fact label="Plan">{paid ? 'Paid: $5 a month, plus usage past the allowances' : 'Free'}</Fact>
        <Fact label={paid ? 'This period' : 'This month'}>
          {periodText(u)}, {daysLeft(u.period_end)} days left
        </Fact>
      </RailSection>
      {paid ? (
        <RailSection title="Spend limit">
          <Fact label="Limit a period">{u.spend_limit_cents !== null ? money(u.spend_limit_cents, true) : 'No limit'}</Fact>
          {u.spend_limit_cents !== null ? (
            <span className="flex flex-col gap-1.5">
              <Meter used={u.bill.usage_cents} of={u.spend_limit_cents} label="Usage of the spend limit" />
              <span className="text-[12.5px] text-muted-foreground">
                {money(u.bill.usage_cents)} used, {u.percent}%
              </span>
            </span>
          ) : null}
          {owner && hosted ? (
            <button type="button" onClick={onLimit} className="cursor-pointer self-start border-0 bg-transparent p-0 text-[13px] text-brand hover:underline">
              Change the limit
            </button>
          ) : (
            <span className="text-[12.5px] text-faint">Owners can change it.</span>
          )}
        </RailSection>
      ) : owner && hosted ? (
        <RailSection title="Need more?">
          <span className="text-[13px] text-muted-foreground">Paid is $5 a month with far bigger allowances, and you only pay for usage past them.</span>
          <Link to={paths.billing} className="text-[13px] text-brand no-underline hover:underline">
            See Paid
          </Link>
        </RailSection>
      ) : null}
      <RailSection title="How it's counted">
        <Fact label="Calls and messages">Counted as they happen, added up every minute.</Fact>
        <Fact label="Devices and storage">The period's highest day: devices seen that day, database and files kept.</Fact>
      </RailSection>
    </Rail>
  )
}
