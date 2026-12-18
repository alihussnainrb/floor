// The admin panel's first page (design: "Round 10 · Admin panel", Overview): what needs a super
// admin, the server and the accounts in four numbers, the calls into Floor, the biggest teams,
// and a rail with this server, its services and the latest happenings.

import { BellRingIcon, BoxesIcon, GlobeIcon, HardDriveIcon, InboxIcon, MailIcon, ArchiveIcon, ActivityIcon, ArrowUpRightIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { AreaChart } from '@/components/charts/AreaChart'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import {
  Fact,
  NeedsYou,
  Panel,
  PageWithRail,
  Rail,
  RailSection,
  ServiceMark,
  Stat,
  Stats,
  TeamTile,
  series,
  serviceDot,
  useMachine,
  type Need,
} from '@/components/admin/parts'
import type { AdminSummary, AdminTeam, ServiceStatus } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAdminSummary, useAlerts, useGatewayDomains, useMetricRange, useReady, useSettings } from '@/lib/queries'
import { formatAgo, formatBytes, formatDate, formatWhen } from '@/lib/utils'

const DAY = 86_400_000

function pct(used: number | null, total: number | null) {
  return used !== null && total ? Math.round((100 * used) / total) : null
}

function compact(n: number) {
  return n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e4 ? `${Math.round(n / 1e3)}k` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : String(Math.round(n))
}

function plural(n: number, one: string, many = `${one}s`) {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`
}

/** How long floord has run: `21 days, since 26 Nov`, or hours on its first day. */
function runningFor(started: string) {
  const ms = Date.now() - Date.parse(started)
  const days = Math.floor(ms / DAY)
  if (days < 1) {
    const h = Math.floor(ms / 3_600_000)
    return `${h ? `${h} h` : `${Math.max(1, Math.floor(ms / 60_000))} min`}, since ${formatWhen(started).replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())}`
  }
  return `${plural(days, 'day')}, since ${formatDate(started)}`
}

function waited(iso: string) {
  const days = Math.floor((Date.now() - Date.parse(iso)) / DAY)
  return days < 1 ? 'today' : days === 1 ? 'yesterday' : `${days} days ago`
}

/** What needs a super admin now, from what Floor knows. */
function useNeeds(summary: AdminSummary | undefined): Need[] {
  const machine = useMachine()
  const domains = useGatewayDomains()
  const alerts = useAlerts()
  const needs: Need[] = []
  const ea = summary?.early_access
  if (ea && ea.waiting > 0) {
    needs.push({
      key: 'early',
      icon: InboxIcon,
      tone: 'warning',
      text: ea.waiting === 1 ? 'One person is waiting for early access' : `${ea.waiting} people are waiting for early access`,
      sub: ea.oldest_waiting_at ? `The oldest asked ${waited(ea.oldest_waiting_at)}.` : undefined,
      to: paths.earlyAccess,
      action: 'Review',
    })
  }
  const { daysLeft, diskUsed, diskSize, perDay } = machine
  if (daysLeft !== null && daysLeft < 60 && diskUsed !== null && diskSize !== null && perDay !== null) {
    const weeks = Math.round(daysLeft / 7)
    needs.push({
      key: 'disk',
      icon: HardDriveIcon,
      tone: daysLeft < 14 ? 'danger' : 'warning',
      text:
        daysLeft < 1.5
          ? 'The disk will be full within a day'
          : daysLeft < 14
            ? `The disk will be full in about ${Math.round(daysLeft)} days`
            : `The disk will be full in about ${weeks} weeks`,
      sub: `${formatBytes(diskUsed)} of ${formatBytes(diskSize)}, growing ${formatBytes(perDay)} a day.`,
      to: paths.server,
      action: 'Look',
    })
  }
  for (const a of (alerts.data?.active ?? []).filter((x) => x.state === 'firing').slice(0, 3)) {
    needs.push({
      key: `alert-${a.id}`,
      icon: BellRingIcon,
      tone: a.severity === 'critical' ? 'danger' : 'warning',
      text: a.summary || a.rule,
      sub: `An alert · since ${formatAgo(a.fired_at ?? a.started_at)}`,
      to: paths.watchAlerts,
      action: 'Alerts',
    })
  }
  const broken = (domains.data?.domains ?? []).filter((d) => d.state === 'wrong_records' || d.state === 'pending_dns')
  for (const d of broken.slice(0, 2)) {
    needs.push({
      key: `domain-${d.hostname}`,
      icon: GlobeIcon,
      tone: 'muted',
      text: d.state === 'pending_dns' ? `${d.hostname} doesn't point at Floor yet` : `${d.hostname} stopped pointing at Floor`,
      sub: `A customer domain · checked ${formatAgo(d.checked_at)}`,
      to: paths.gateway,
      action: 'Domains',
    })
  }
  return needs
}

const CALLS = 'sum(increase(floor_http_requests_total[1d]))'
const MESSAGES = 'sum(increase(floor_mqtt_messages_in_total[1d]))'

/** Calls into Floor per day over the last 30 days: the API, or device messages. */
function CallsChart() {
  const [show, setShow] = useState<'calls' | 'messages'>('calls')
  const range = useMetricRange(show === 'calls' ? CALLS : MESSAGES, 30 * 24 * 60)
  const points = series(range.data)
  const what = show === 'calls' ? 'calls' : 'messages'
  const day = (t: number) => new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' }).format(new Date(t * 1000))
  return (
    <Panel
      id="ad-calls"
      title="Calls into Floor"
      sub={show === 'calls' ? "Every team's API and realtime traffic, per day." : 'What devices sent over MQTT, per day.'}
      right={
        <ToggleGroup
          type="single"
          variant="segment"
          size="sm"
          value={show}
          onValueChange={(v) => v && setShow(v as typeof show)}
          aria-label="What the chart shows"
        >
          <ToggleGroupItem value="calls">Calls</ToggleGroupItem>
          <ToggleGroupItem value="messages">Device messages</ToggleGroupItem>
        </ToggleGroup>
      }
    >
      <div className="px-4 pt-3 pb-2">
        {points.length < 2 ? (
          <p className="m-0 flex h-[220px] items-center justify-center text-muted-foreground">
            {range.isLoading ? 'Reading the numbers…' : 'Not enough readings yet. The chart fills in as days pass.'}
          </p>
        ) : (
          <AreaChart
            points={points}
            label={`${what === 'calls' ? 'Calls' : 'Device messages'} into Floor per day, last 30 days`}
            formatTime={(t, where) => (where === 'reading' && Date.now() / 1000 - t < 86_400 ? 'Today' : day(t))}
            formatValue={compact}
          />
        )}
      </div>
    </Panel>
  )
}

function storage(t: AdminTeam) {
  return t.database_bytes + t.file_bytes
}

/** The teams with the most devices, then the most kept. */
function BiggestTeams({ teams }: { teams: AdminTeam[] }) {
  const navigate = useNavigate()
  const top = [...teams].sort((a, b) => b.devices - a.devices || storage(b) - storage(a)).slice(0, 5)
  return (
    <Panel
      id="ad-teams"
      title="Biggest teams"
      right={
        <Link to={paths.orgs} className="text-[13px] text-muted-foreground no-underline hover:text-ink">
          All teams
        </Link>
      }
    >
      {top.length === 0 ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">No teams yet. A team is made when someone you let in signs up.</p>
      ) : (
        <Table stackBelow={560}>
          <TableHeader>
            <TableRow>
              <TableHead>Team</TableHead>
              <TableHead className="text-right">Devices</TableHead>
              <TableHead className="text-right">Kept</TableHead>
              <TableHead>
                <span className="sr-only">Status</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {top.map((t) => (
              <TableRow key={t.slug} className="cursor-pointer" onClick={() => navigate(paths.adminTeam(t.slug))}>
                <TableCell>
                  <span className="flex min-w-0 items-center gap-3">
                    <TeamTile name={t.name} />
                    <span className="flex min-w-0 flex-col">
                      <Link to={paths.adminTeam(t.slug)} className="truncate text-heading no-underline hover:underline" onClick={(e) => e.stopPropagation()}>
                        {t.name}
                      </Link>
                      <span className="truncate text-[12.5px] text-muted-foreground">
                        {plural(t.people, 'person', 'people')} · {plural(t.projects.length, 'project')}
                      </span>
                    </span>
                  </span>
                </TableCell>
                <TableCell className="text-right tabular-nums">{t.devices.toLocaleString()}</TableCell>
                <TableCell className="text-right tabular-nums">{formatBytes(storage(t))}</TableCell>
                <TableCell className="text-right">
                  {t.status === 'suspended' ? <Badge tone="danger">Suspended</Badge> : <Badge tone="success">Active</Badge>}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Panel>
  )
}

const FALLBACK: Record<string, typeof BoxesIcon> = { email: MailIcon, backups: ArchiveIcon, metrics: ActivityIcon, logs: ActivityIcon }

function fallbackIcon(s: ServiceStatus) {
  const key = Object.keys(FALLBACK).find((k) => s.name.toLowerCase().startsWith(k))
  return key ? FALLBACK[key] : BoxesIcon
}

/** The rail: this server, what runs on it, and the latest happenings. */
function OverviewRail({ summary }: { summary: AdminSummary | undefined }) {
  const settings = useSettings()
  const s = settings.data
  const latest = summary?.latest ?? []
  return (
    <Rail label="This server">
      <RailSection title="This server" link={{ to: paths.server, label: 'Resources' }}>
        <Fact label="Machine">{s?.host ?? '…'}</Fact>
        <Fact label="Floor" mono>
          {s?.version ?? '…'}
        </Fact>
        <Fact label="Running for">{s ? runningFor(s.started_at) : '…'}</Fact>
      </RailSection>
      <RailSection title="Services">
        <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
          {(s?.services ?? []).map((svc) => (
            <li key={svc.name} className="flex min-w-0 items-center gap-2.5" title={svc.note ?? undefined}>
              <span aria-hidden="true" className="size-2 shrink-0 rounded-full" style={{ background: serviceDot[svc.status] }} />
              <ServiceMark service={svc} fallback={fallbackIcon(svc)} />
              <span className="shrink-0 text-foreground">{svc.name}</span>
              <span className="sr-only">{svc.status === 'ok' ? ': running' : `: ${svc.status}`}</span>
              <span className="ml-auto min-w-0 truncate text-right text-[12.5px] text-muted-foreground">{svc.detail}</span>
            </li>
          ))}
        </ul>
      </RailSection>
      <RailSection title="Latest">
        {latest.length === 0 ? (
          <p className="m-0 text-muted-foreground">Nothing yet.</p>
        ) : (
          <ol className="m-0 flex list-none flex-col gap-4 p-0">
            {latest.slice(0, 6).map((h, i) => (
              <li key={`${h.at}-${i}`} className="flex gap-3">
                <span
                  aria-hidden="true"
                  className="mt-[7px] size-2 shrink-0 rounded-full"
                  style={{ background: h.kind === 'declined' ? 'var(--faint)' : h.kind === 'asked' ? 'var(--warning)' : 'var(--success)' }}
                />
                <span className="flex min-w-0 flex-col">
                  <span className="text-foreground">{h.text}</span>
                  <span className="truncate text-[12.5px] text-muted-foreground">
                    {h.detail ? `${h.detail} · ` : ''}
                    {formatAgo(h.at)}
                  </span>
                </span>
              </li>
            ))}
          </ol>
        )}
      </RailSection>
    </Rail>
  )
}

export function Overview() {
  const summary = useAdminSummary(true)
  const settings = useSettings()
  const ready = useReady()
  const machine = useMachine()
  const needs = useNeeds(summary.data)
  const d = summary.data
  const monthStart = new Date()
  monthStart.setDate(1)
  monthStart.setHours(0, 0, 0, 0)
  const newTeams = d?.teams.filter((t) => t.created_at && Date.parse(t.created_at) >= monthStart.getTime()).length ?? 0
  const devices = d?.teams.reduce((n, t) => n + t.devices, d.unowned.devices) ?? 0
  const online = d?.teams.reduce((n, t) => n + t.devices_online, d.unowned.devices_online) ?? 0
  const healthy = ready.data?.status === 'ok'
  const cpu = machine.cpu !== null ? Math.round(machine.cpu) : null
  const mem = pct(machine.memUsed, machine.memTotal)
  const host = settings.data ? new URL(settings.data.public_url).host : null

  return (
    <>
      <PageHeader
        title="Overview"
        description={`Floor${host ? ` on ${host}` : ''} today: the server, who wants in, and the teams on it.`}
        actions={
          <Button asChild variant="secondary">
            <Link to={paths.watchAlerts} className="no-underline">
              <ArrowUpRightIcon aria-hidden="true" />
              Alerts
            </Link>
          </Button>
        }
      />
      <PageWithRail rail={<OverviewRail summary={d} />}>
        <NeedsYou needs={needs} />
        <Stats label="Floor in numbers">
          <Stat
            label="Server"
            value={ready.error ? 'Unreachable' : !ready.data ? '…' : healthy ? 'Healthy' : 'Struggling'}
            foot={cpu !== null && mem !== null ? `CPU ${cpu}% · memory ${mem}%` : 'No machine numbers yet'}
            tone={ready.data && !healthy ? 'warning' : 'muted'}
            to={paths.server}
          />
          <Stat
            label="Teams"
            value={d ? d.teams.length : '…'}
            foot={d ? `${newTeams} new this month` : undefined}
            tone={newTeams > 0 ? 'success' : 'muted'}
            to={paths.orgs}
          />
          <Stat label="People" value={d ? d.people.total : '…'} foot={d ? `${d.people.active_7d} active this week` : undefined} to={paths.people} />
          <Stat
            label="Devices"
            value={d ? devices.toLocaleString() : '…'}
            foot={d ? `${online.toLocaleString()} online now` : undefined}
            to={paths.adminUsage}
          />
        </Stats>
        <CallsChart />
        <BiggestTeams teams={d?.teams ?? []} />
      </PageWithRail>
    </>
  )
}
