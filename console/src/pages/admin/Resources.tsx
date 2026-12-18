// Resources (design: "Round 10 · Admin panel", Resources): the machine Floor runs on in four
// numbers and a chart, every service on it, and which teams keep the most on it. The rail says
// what the machine is and which alerts watch it.

import { ActivityIcon, ArchiveIcon, BoxesIcon, MailIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { AreaChart } from '@/components/charts/AreaChart'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import {
  DISKS,
  Fact,
  Panel,
  PageWithRail,
  Rail,
  RailSection,
  ServiceMark,
  Stat,
  Stats,
  TeamTile,
  scalar,
  series,
  serviceLabel,
  serviceTone,
  useMachine,
} from '@/components/admin/parts'
import type { AdminTeam, PromData, ServiceStatus } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAdminSummary, useAlerts, useMetricInstant, useMetricRange, useReady, useSettings } from '@/lib/queries'
import { formatBytes, formatDate } from '@/lib/utils'

/** Interfaces that are the server's own traffic, not containers' bridges. */
const NIC = 'device!~"lo|veth.*|docker.*|br-.*|cni.*|flannel.*|ifb.*"'

const RANGES = [
  { value: '60', label: '1 h' },
  { value: '1440', label: '24 h' },
  { value: '10080', label: '7 d' },
  { value: '43200', label: '30 d' },
] as const

type Show = 'cpu' | 'memory' | 'disk' | 'out'

const CHARTS: Record<Show, { title: string; sub: string; query: string; scale?: number; format: (v: number) => string }> = {
  cpu: {
    title: 'CPU',
    sub: 'Across every core.',
    query: '100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))',
    format: (v) => `${Math.round(v)}%`,
  },
  memory: {
    title: 'Memory',
    sub: 'In use, without what the kernel can give back.',
    query: 'sum(node_memory_MemTotal_bytes) - sum(node_memory_MemAvailable_bytes)',
    format: formatBytes,
  },
  disk: {
    title: 'Disk',
    sub: 'Used on the fullest disk.',
    query: `max(node_filesystem_size_bytes{${DISKS}} - node_filesystem_avail_bytes{${DISKS}})`,
    format: formatBytes,
  },
  out: {
    title: 'Data out',
    sub: 'What the machine sent out, per second.',
    query: `sum(rate(node_network_transmit_bytes_total{${NIC}}[5m]))`,
    format: (v) => `${formatBytes(v)}/s`,
  },
}

function MachineChart({ minutes }: { minutes: number }) {
  const [show, setShow] = useState<Show>('cpu')
  const chart = CHARTS[show]
  const range = useMetricRange(chart.query, minutes)
  const points = series(range.data)
  const long = minutes > 1440
  const fmt = (t: number) =>
    new Intl.DateTimeFormat('en-GB', long ? { day: 'numeric', month: 'short' } : { hour: '2-digit', minute: '2-digit', hour12: false }).format(
      new Date(t * 1000),
    )
  return (
    <Panel
      id="rs-chart"
      title={chart.title}
      sub={chart.sub}
      right={
        <ToggleGroup type="single" variant="segment" size="sm" value={show} onValueChange={(v) => v && setShow(v as Show)} aria-label="What the chart shows">
          <ToggleGroupItem value="cpu">CPU</ToggleGroupItem>
          <ToggleGroupItem value="memory">Memory</ToggleGroupItem>
          <ToggleGroupItem value="disk">Disk</ToggleGroupItem>
          <ToggleGroupItem value="out">Data out</ToggleGroupItem>
        </ToggleGroup>
      }
    >
      <div className="px-4 pt-3 pb-2">
        {points.length < 2 ? (
          <p className="m-0 flex h-[220px] items-center justify-center text-muted-foreground">
            {range.isLoading ? 'Reading the numbers…' : 'No readings for this time yet.'}
          </p>
        ) : (
          <AreaChart
            points={points}
            limit={show === 'cpu' ? 80 : undefined}
            limitLabel={show === 'cpu' ? 'Alert at 80%' : undefined}
            label={`${chart.title} over time`}
            formatTime={(t) => fmt(t)}
            formatValue={chart.format}
          />
        )}
      </div>
    </Panel>
  )
}

function byService(data: PromData | undefined) {
  const out = new Map<string, number>()
  for (const r of data?.result ?? []) {
    const name = r.metric.service
    if (name && r.value) out.set(name.toLowerCase(), Number(r.value[1]))
  }
  return out
}

/** The systemd unit a service in floord's list runs as, when floord can read its cgroup. */
function unitFor(s: ServiceStatus, units: Map<string, number>) {
  const word = s.name.toLowerCase().split(/\s+/)[0]
  for (const key of units.keys()) if (key.startsWith(word) || word.startsWith(key)) return key
  return null
}

const FALLBACK: Record<string, typeof BoxesIcon> = { email: MailIcon, backups: ArchiveIcon, metrics: ActivityIcon, logs: ActivityIcon }

function fallbackIcon(s: ServiceStatus) {
  const key = Object.keys(FALLBACK).find((k) => s.name.toLowerCase().startsWith(k))
  return key ? FALLBACK[key] : BoxesIcon
}

function Services() {
  const settings = useSettings()
  const ready = useReady()
  const cpu = byService(useMetricInstant('100 * rate(floor_service_cpu_seconds_total[5m])').data)
  const mem = byService(useMetricInstant('floor_service_memory_bytes').data)
  const floordCpu = cpu.get('floord') ?? null
  const floordMem = mem.get('floord') ?? null
  const s = settings.data
  return (
    <Panel id="rs-services" title="Services" sub="Everything on the machine, and what each one does for teams.">
      <Table stackBelow={640}>
        <TableHeader>
          <TableRow>
            <TableHead>Service</TableHead>
            <TableHead>Status</TableHead>
            <TableHead className="text-right">CPU</TableHead>
            <TableHead className="text-right">Memory</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          <TableRow>
            <TableCell>
              <span className="flex items-center gap-3">
                <span className="flex size-8 shrink-0 items-center justify-center rounded-lg border border-border">
                  <img src="/favicon.svg" alt="" className="size-4" />
                </span>
                <span className="flex min-w-0 flex-col">
                  <span className="text-heading">floord</span>
                  <span className="truncate text-[12.5px] text-muted-foreground">API, sign-in, realtime, MQTT, deploys{s ? ` · ${s.version}` : ''}</span>
                </span>
              </span>
            </TableCell>
            <TableCell>
              {ready.error ? (
                <Badge tone="danger">Can't be reached</Badge>
              ) : ready.data?.status === 'degraded' ? (
                <Badge tone="warning">Struggling</Badge>
              ) : (
                <Badge tone="success">Running</Badge>
              )}
            </TableCell>
            <TableCell className="text-right tabular-nums">{floordCpu !== null ? `${Math.round(floordCpu)}%` : '—'}</TableCell>
            <TableCell className="text-right tabular-nums">{floordMem !== null ? formatBytes(floordMem) : '—'}</TableCell>
          </TableRow>
          {(s?.services ?? []).map((svc) => {
            const unit = unitFor(svc, mem)
            const c = unit ? cpu.get(unit) : undefined
            const m = unit ? mem.get(unit) : undefined
            return (
              <TableRow key={svc.name}>
                <TableCell>
                  <span className="flex items-center gap-3">
                    <span className="flex size-8 shrink-0 items-center justify-center rounded-lg border border-border">
                      <ServiceMark service={svc} fallback={fallbackIcon(svc)} />
                    </span>
                    <span className="flex min-w-0 flex-col">
                      <span className="text-heading">{svc.name}</span>
                      <span className="truncate text-[12.5px] text-muted-foreground">{svc.note ? `${svc.detail} · ${svc.note}` : svc.detail}</span>
                    </span>
                  </span>
                </TableCell>
                <TableCell>
                  <Badge tone={serviceTone[svc.status]}>{serviceLabel[svc.status]}</Badge>
                </TableCell>
                <TableCell className="text-right tabular-nums">{c !== undefined ? `${Math.round(c)}%` : '—'}</TableCell>
                <TableCell className="text-right tabular-nums">{m !== undefined ? formatBytes(m) : '—'}</TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
    </Panel>
  )
}

function kept(t: AdminTeam) {
  return t.database_bytes + t.file_bytes
}

/** Which teams keep the most on the machine: devices, database and files. */
function WhoUsesIt() {
  const navigate = useNavigate()
  const summary = useAdminSummary(true)
  const teams = [...(summary.data?.teams ?? [])].sort((a, b) => kept(b) - kept(a)).slice(0, 8)
  const most = Math.max(1, ...teams.map(kept))
  const counted = summary.data?.files_counted_at
  return (
    <Panel
      id="rs-who"
      title="Who uses it"
      sub={`Each team's devices, database and files${counted ? `, files counted ${formatDate(counted)}` : ''}. Open a team for its limits.`}
    >
      {teams.length === 0 ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">No teams yet.</p>
      ) : (
        <Table stackBelow={640}>
          <TableHeader>
            <TableRow>
              <TableHead>Team</TableHead>
              <TableHead>Kept on the machine</TableHead>
              <TableHead className="text-right">Devices</TableHead>
              <TableHead className="text-right">Database</TableHead>
              <TableHead className="text-right">Files</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {teams.map((t) => (
              <TableRow key={t.slug} className="cursor-pointer" onClick={() => navigate(paths.adminTeam(t.slug))}>
                <TableCell>
                  <span className="flex min-w-0 items-center gap-3">
                    <TeamTile name={t.name} />
                    <span className="flex min-w-0 flex-col">
                      <Link to={paths.adminTeam(t.slug)} className="truncate text-heading no-underline hover:underline" onClick={(e) => e.stopPropagation()}>
                        {t.name}
                      </Link>
                      <span className="text-[12.5px] text-muted-foreground">
                        {t.projects.length} {t.projects.length === 1 ? 'project' : 'projects'}
                      </span>
                    </span>
                  </span>
                </TableCell>
                <TableCell>
                  <span className="flex items-center gap-3">
                    <span aria-hidden="true" className="h-1.5 w-28 overflow-hidden rounded-full bg-muted">
                      <span className="block h-full rounded-full bg-brand" style={{ width: `${Math.max(3, (100 * kept(t)) / most)}%` }} />
                    </span>
                    <span className="tabular-nums">{formatBytes(kept(t))}</span>
                  </span>
                </TableCell>
                <TableCell className="text-right tabular-nums">{t.devices.toLocaleString()}</TableCell>
                <TableCell className="text-right tabular-nums">{formatBytes(t.database_bytes)}</TableCell>
                <TableCell className="text-right tabular-nums">{formatBytes(t.file_bytes)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Panel>
  )
}

function ResourcesRail() {
  const settings = useSettings()
  const alerts = useAlerts()
  const machine = useMachine()
  const s = settings.data
  const rules = (alerts.data?.rules ?? []).filter((r) => r.builtin && r.enabled).slice(0, 6)
  const days = s ? Math.floor((Date.now() - Date.parse(s.started_at)) / 86_400_000) : null
  return (
    <Rail label="The machine">
      <RailSection title="Machine">
        <Fact label="Host">{s?.host ?? '…'}</Fact>
        <Fact label="Size">
          {[
            machine.cores ? `${machine.cores} ${machine.cores === 1 ? 'core' : 'cores'}` : null,
            machine.memTotal ? formatBytes(machine.memTotal) : null,
            machine.diskSize ? `${formatBytes(machine.diskSize)} disk` : null,
          ]
            .filter(Boolean)
            .join(' · ') || '…'}
        </Fact>
        <Fact label="floord running for">{days === null ? '…' : days < 1 ? 'Less than a day' : `${days} ${days === 1 ? 'day' : 'days'}`}</Fact>
        <Fact label="Time zone">{s?.timezone ?? '…'}</Fact>
      </RailSection>
      <RailSection title="Alerts" link={{ to: paths.watchAlerts, label: 'Change' }}>
        {rules.length === 0 ? (
          <p className="m-0 text-muted-foreground">No alerts watch the machine.</p>
        ) : (
          <ul className="m-0 flex list-none flex-col gap-2 p-0">
            {rules.map((r) => (
              <li key={r.id} className="flex items-baseline justify-between gap-3" title={r.description || r.summary}>
                <span className="min-w-0 truncate text-foreground">{r.name}</span>
                <span className="shrink-0 text-[12.5px] text-muted-foreground">{r.for_minutes ? `for ${r.for_minutes} min` : 'at once'}</span>
              </li>
            ))}
          </ul>
        )}
        <Fact label="Who hears">{alerts.data?.recipients.length ? `${alerts.data.recipients.length} by email` : 'Every super admin, by email'}</Fact>
      </RailSection>
      <RailSection title="Limits" link={{ to: paths.rateLimits, label: 'Rate limits' }}>
        <p className="m-0 text-[13px] text-muted-foreground">
          Sign-in and request throttles keep one team from taking the whole machine. Reset one when someone is locked out.
        </p>
      </RailSection>
    </Rail>
  )
}

export function Resources() {
  const [minutes, setMinutes] = useState('1440')
  const machine = useMachine()
  const cpuSeries = series(useMetricRange(CHARTS.cpu.query, Number(minutes)).data)
  const peak = cpuSeries.length ? Math.max(...cpuSeries.map((p) => p.v)) : null
  const out = scalar(useMetricInstant(`sum(increase(node_network_transmit_bytes_total{${NIC}}[30d]))`).data)
  const memPct = machine.memUsed !== null && machine.memTotal ? Math.round((100 * machine.memUsed) / machine.memTotal) : null
  const span = RANGES.find((r) => r.value === minutes)?.label ?? ''
  const { daysLeft } = machine
  return (
    <>
      <PageHeader
        title="Resources"
        description="The machine Floor runs on, its services, and what each team keeps on it."
        actions={
          <ToggleGroup type="single" variant="segment" size="sm" value={minutes} onValueChange={(v) => v && setMinutes(v)} aria-label="Time to show">
            {RANGES.map((r) => (
              <ToggleGroupItem key={r.value} value={r.value}>
                {r.label}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
        }
      />
      <PageWithRail rail={<ResourcesRail />}>
        <Stats label="The machine now">
          <Stat
            label="CPU"
            value={machine.cpu !== null ? Math.round(machine.cpu) : '—'}
            unit="%"
            foot={peak !== null ? `Peak ${Math.round(peak)}% in ${span}` : undefined}
          />
          <Stat
            label="Memory"
            value={machine.memUsed !== null ? (machine.memUsed / 1024 ** 3).toFixed(1) : '—'}
            unit={machine.memTotal ? `GB of ${Math.round(machine.memTotal / 1024 ** 3)}` : undefined}
            foot={memPct !== null ? `${memPct}% in use` : undefined}
          />
          <Stat
            label="Disk"
            value={machine.diskUsed !== null ? Math.round(machine.diskUsed / 1024 ** 3) : '—'}
            unit={machine.diskSize ? `GB of ${Math.round(machine.diskSize / 1024 ** 3)}` : undefined}
            foot={
              daysLeft === null
                ? 'Not growing'
                : daysLeft < 1.5
                  ? 'Full within a day'
                  : daysLeft < 14
                    ? `Full in about ${Math.round(daysLeft)} days`
                    : daysLeft < 120
                      ? `Full in about ${Math.round(daysLeft / 7)} weeks`
                      : 'Months of room'
            }
            tone={daysLeft !== null && daysLeft < 60 ? 'danger' : 'muted'}
          />
          <Stat
            label="Data out"
            value={out !== null ? formatBytes(out).split(' ')[0] : '—'}
            unit={out !== null ? formatBytes(out).split(' ')[1] : undefined}
            foot="Last 30 days"
          />
        </Stats>
        <MachineChart minutes={Number(minutes)} />
        <Services />
        <WhoUsesIt />
      </PageWithRail>
    </>
  )
}
