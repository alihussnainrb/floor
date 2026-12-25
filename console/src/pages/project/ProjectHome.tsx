import { useQuery } from '@tanstack/react-query'
import { envName } from '@/components/layout/ScopeSwitcher'
import {
  BatteryLowIcon,
  BellIcon,
  CheckIcon,
  CpuIcon,
  DatabaseIcon,
  MapIcon,
  MessageSquareIcon,
  PauseIcon,
  PlayIcon,
  PlusIcon,
  RocketIcon,
  UserPlusIcon,
  WifiOffIcon,
  type LucideIcon,
} from 'lucide-react'
import { useMemo, useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { AreaChart } from '@/components/charts/AreaChart'
import { site } from '@/components/devices/shared'
import { LoadError, LoadErrorCard } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton, SkeletonRows } from '@/components/ui/skeleton'
import { Stat, Stats } from '@/components/ui/stats'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { type Device, type FleetCounts, type Release, api, errorMessage } from '@/lib/api'
import { OFFLINE_RULE, groupAlerts } from '@/lib/alerts'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import {
  useAlerts,
  useCameras,
  useDeployments,
  useDevicePage,
  useDevicesNamed,
  useFleetCounts,
  useFleetOnline,
  useMessageStats,
  useMessages,
  useMessaging,
  useProjectData,
  useReleases,
  useRepos,
  useRolloutAction,
  useSuperAdmin,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatAgo, formatBytes, formatDate, formatDateTime, formatTime, listed, together } from '@/lib/utils'

/**
 * The fleet at a glance: a tile per device (online, waiting to join, offline), with a legend whose
 * counts are the whole fleet's; the tiles are the first few of each.
 */
function FleetStrip({ slug, counts, online, waiting, offline }: { slug: string; counts: FleetCounts; online: Device[]; waiting: Device[]; offline: Device[] }) {
  const total = counts.online + counts.offline + counts.pending
  // Waiting first: they need someone. Then offline, then online.
  // Two rows: a few of each, so a big batch of one kind doesn't hide the others. The last tile
  // links to the rest.
  const room = total > 12 ? 11 : 12
  const w = Math.min(waiting.length, Math.max(3, room - offline.length - online.length))
  const o = Math.min(offline.length, Math.max(3, room - w - online.length))
  const shown = [...waiting.slice(0, w), ...offline.slice(0, o), ...online.slice(0, room - w - o)]
  const more = total - shown.length
  return (
    <section aria-labelledby="ph-fleet" className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 id="ph-fleet" className="m-0 text-[14px] font-medium text-heading">
          Fleet
        </h2>
        <span className="text-faint">
          {counts.online.toLocaleString('en-GB')} of {total.toLocaleString('en-GB')} online
        </span>
        <span className="ml-auto flex gap-3.5 text-[12px] text-muted-foreground">
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full bg-success" />
            Online {counts.online.toLocaleString('en-GB')}
          </span>
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full border-[1.5px] border-warning" />
            Waiting {counts.pending.toLocaleString('en-GB')}
          </span>
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full bg-faint" />
            Offline {counts.offline.toLocaleString('en-GB')}
          </span>
        </span>
      </div>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(112px,1fr))] gap-1.5">
        {shown.map((d) => {
          const state = d.status === 'pending' ? 'waiting' : d.online ? 'online' : 'offline'
          return (
            <Link
              key={d.id}
              to={paths.device(slug, d.id)}
              className={cn(
                'flex h-[52px] min-w-0 flex-col justify-between rounded-lg border px-2.5 py-2 no-underline transition-colors',
                state === 'online' && 'border-success-border bg-success-bg hover:border-success',
                state === 'waiting' && 'border-warning-border border-dashed bg-transparent hover:border-warning',
                state === 'offline' && 'border-border bg-muted hover:border-input',
              )}
            >
              <span
                className={cn(
                  'truncate font-mono text-[11.5px] font-medium',
                  state === 'online' && 'text-success',
                  state === 'waiting' && 'text-warning',
                  state === 'offline' && 'text-subtle',
                )}
              >
                {d.name || d.hardware_id}
              </span>
              <span className="truncate text-[11px] text-faint">
                {state === 'waiting' ? 'Waiting to join' : state === 'offline' ? 'Offline' : d.firmware_version ? `v${d.firmware_version}` : 'Online'}
              </span>
            </Link>
          )
        })}
        {more > 0 ? (
          <Link
            to={paths.devices(slug)}
            className="flex h-[52px] items-center justify-center rounded-lg border border-border text-[12.5px] text-muted-foreground no-underline hover:text-ink"
          >
            {more.toLocaleString('en-GB')} more
          </Link>
        ) : null}
      </div>
    </section>
  )
}

/** A label and its value, as a property row on the right of a page. */
function Prop({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-8 items-center gap-3">
      <span className="w-[92px] shrink-0 text-muted-foreground">{label}</span>
      <span className="min-w-0 truncate text-foreground">{children}</span>
    </div>
  )
}

interface Happening {
  at: string
  tone: 'good' | 'bad' | 'wait' | 'off' | 'project'
  text: React.ReactNode
  sub?: React.ReactNode
  to?: string
}

interface Need {
  key: string
  text: React.ReactNode
  sub?: React.ReactNode
  to: string
  action: string
  icon: LucideIcon
  tone: 'warning' | 'danger' | 'muted'
}

const chipTone: Record<Need['tone'], string> = {
  warning: 'bg-warning-bg text-warning',
  danger: 'bg-destructive-bg text-destructive',
  muted: 'bg-muted text-muted-foreground',
}

/** What needs someone, in one panel: an icon chip, what it is, and the one thing to do. */
function NeedsYou({ needs, slug }: { needs: Need[]; slug: string }) {
  return (
    <Card aria-labelledby="ph-needs" className="overflow-hidden">
      <div className="flex min-h-12 items-center justify-between gap-3 border-b border-divider px-4">
        <h2 id="ph-needs" className="m-0 flex items-center gap-2 text-[14px] font-medium text-heading">
          Needs you <span className="rounded-full bg-muted px-1.5 text-[12px] font-normal text-muted-foreground tabular-nums">{needs.length}</span>
        </h2>
        <Link to={paths.alerts(slug)} className="text-[12.5px] text-muted-foreground no-underline hover:text-ink">
          Alerts
        </Link>
      </div>
      <ul className="m-0 list-none p-0">
        {needs.map((n) => {
          const Icon = n.icon
          return (
            <li key={n.key} className="flex items-center gap-3 border-divider px-4 py-3 [&:not(:last-child)]:border-b">
              <span aria-hidden="true" className={cn('flex size-8 shrink-0 items-center justify-center rounded-lg', chipTone[n.tone])}>
                <Icon className="size-4" />
              </span>
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="text-heading max-sm:line-clamp-2 sm:truncate">{n.text}</span>
                {n.sub ? <span className="truncate text-[12.5px] text-muted-foreground">{n.sub}</span> : null}
              </span>
              <Button asChild size="sm" variant="secondary">
                <Link to={n.to} className="no-underline">
                  {n.action}
                </Link>
              </Button>
            </li>
          )
        })}
      </ul>
    </Card>
  )
}

/**
 * A new project's first things to do, in place of numbers that would all be zero. Each says what
 * it gives you and has the one button that starts it; it goes once anything is in the project.
 */
function SetUp({ slug, name, repo, provider }: { slug: string; name: string; repo?: string; provider?: string }) {
  const steps: { key: string; icon: LucideIcon; title: string; text: React.ReactNode; to: string; action: string; done?: string }[] = [
    {
      key: 'devices',
      icon: CpuIcon,
      title: 'Add your first device',
      text: (
        <>
          Make a claim code for it, or try a pretend one: <span className="font-mono text-[12.5px] text-subtle">floor devices simulate {slug}</span>
        </>
      ),
      to: `${paths.devices(slug)}?add=1`,
      action: 'Add devices',
    },
    {
      key: 'repo',
      icon: RocketIcon,
      title: 'Deploy from GitHub',
      text: 'Each push to the branch you pick builds your backend, sites and apps, and puts them live.',
      to: paths.projectSettings(slug),
      action: 'Link a repository',
      done: repo,
    },
    {
      key: 'data',
      icon: DatabaseIcon,
      title: 'Make a database',
      text: 'Postgres and a cache of its own, with a SQL editor. Your backend gets their addresses by itself.',
      to: paths.database(slug),
      action: 'Open Data',
    },
    {
      key: 'messages',
      icon: MessageSquareIcon,
      title: 'Send email, SMS or WhatsApp',
      text: 'Connect a provider you already pay for; sign-in codes and alerts go out through it too.',
      to: paths.providers(slug),
      action: 'Add a provider',
      done: provider,
    },
  ]
  return (
    <Card aria-labelledby="ph-setup" className="overflow-hidden">
      <div className="border-b border-divider px-4 py-3">
        <h2 id="ph-setup" className="m-0 text-[14px] font-medium text-heading">
          Set up {name}
        </h2>
        <p className="m-0 text-[13px] text-muted-foreground">Start with whichever you need. None of them has to come first.</p>
      </div>
      <ul className="m-0 list-none p-0">
        {steps.map((s) => {
          const Icon = s.done ? CheckIcon : s.icon
          return (
            <li key={s.key} className="flex flex-wrap items-center gap-x-3 gap-y-2.5 border-divider px-4 py-3.5 [&:not(:last-child)]:border-b">
              <span
                aria-hidden="true"
                className={cn('flex size-8 shrink-0 items-center justify-center rounded-lg', s.done ? 'bg-success-bg text-success' : 'bg-muted text-muted-foreground')}
              >
                <Icon className="size-4" />
              </span>
              <span className="flex min-w-0 flex-[1_1_240px] flex-col">
                <span className="text-heading">{s.title}</span>
                <span className="text-[13px] text-muted-foreground">{s.done ?? s.text}</span>
              </span>
              <Button asChild size="sm" variant="secondary" className="max-sm:ml-11">
                <Link to={s.to} className="no-underline">
                  {s.done ? 'Change' : s.action}
                </Link>
              </Button>
            </li>
          )
        })}
      </ul>
    </Card>
  )
}

const RANGES = [
  { value: '24', label: '24 h', long: 'Last 24 hours' },
  { value: '168', label: '7 d', long: 'Last 7 days' },
  { value: '720', label: '30 d', long: 'Last 30 days' },
]

/** Devices online over time, from their connects and drops, against how many have joined. */
function OnlineChart({ slug }: { slug: string }) {
  const [hours, setHours] = useState('24')
  const q = useFleetOnline(slug, Number(hours))
  const range = RANGES.find((r) => r.value === hours) ?? RANGES[0]
  const step = q.data?.step ?? 1800
  const describe = (sec: number) =>
    sec % 3600 === 0 ? `${sec / 3600} ${sec === 3600 ? 'hour' : 'hours'}` : sec < 3600 ? `${sec / 60} minutes` : `${Math.round((sec / 3600) * 10) / 10} hours`
  const now = q.data?.points.at(-1)?.online
  const low = q.data?.lowest
  const sameDay = (t: number) => new Date(t * 1000).toDateString() === new Date().toDateString()
  return (
    <Card aria-labelledby="ph-online" className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-2.5">
        <div className="flex flex-col">
          <h2 id="ph-online" className="m-0 text-[14px] font-medium text-heading">
            Devices online
          </h2>
          <span className="text-[12.5px] text-muted-foreground">
            {range.long}, every {describe(step)}
          </span>
        </div>
        <ToggleGroup type="single" variant="segment" size="sm" aria-label="Time range" value={hours} onValueChange={(v) => v && setHours(v)}>
          {RANGES.map((r) => (
            <ToggleGroupItem key={r.value} value={r.value}>
              {r.label}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      </div>
      <div className="flex flex-col gap-3 px-4 pt-4 pb-3">
        {q.isLoadingError ? (
          <LoadError error={q.error} what="the chart" className="p-0" />
        ) : (
          <>
            <div className="flex flex-wrap items-baseline gap-x-6 gap-y-1">
              <span className="flex items-baseline gap-2">
                <span className="text-[28px] leading-none font-semibold tracking-[-0.02em] text-ink tabular-nums">{now ?? '–'}</span>
                <span className="text-muted-foreground">online now</span>
              </span>
              {low && q.data && low.online < (now ?? 0) ? (
                <span className="text-muted-foreground">
                  Lowest {low.online} at {sameDay(Date.parse(low.at) / 1000) ? formatTime(low.at) : formatDateTime(low.at)}
                </span>
              ) : null}
            </div>
            <AreaChart
              label={`Devices online, ${range.long.toLowerCase()}`}
              points={(q.data?.points ?? []).map((p) => ({ t: Date.parse(p.at) / 1000, v: p.online }))}
              limit={q.data?.joined}
              limitLabel={q.data ? `${q.data.joined} joined` : undefined}
              formatTime={(t, where) => {
                const iso = new Date(t * 1000).toISOString()
                if (where === 'axis') return Number(hours) > 24 ? formatDate(iso).replace(/ \d{4}$/, '') : formatTime(iso)
                return sameDay(t) ? `${formatTime(iso)} today` : formatDateTime(iso)
              }}
              formatValue={(v) => (Number.isInteger(v) ? String(v) : v.toFixed(1))}
            />
          </>
        )}
      </div>
    </Card>
  )
}

/** The release rolling out now, with the one control that matters while it does. */
function RollingOut({ release }: { release: Release }) {
  const action = useRolloutAction()
  const r = release.rollout!
  const pct = r.total ? Math.round((r.installed / r.total) * 100) : 0
  const paused = r.state === 'paused'
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center justify-between">
        <span className="text-[12px] font-medium text-faint">{paused ? 'Paused' : 'Rolling out'}</span>
        <Link to={paths.releases(release.project)} className="text-[12px] text-muted-foreground no-underline hover:text-ink">
          Releases
        </Link>
      </div>
      <div className="overflow-hidden rounded-xl border border-border">
        <Link to={paths.release(release.project, release.id)} className="flex flex-col gap-2 px-3.5 pt-3 pb-3 text-foreground no-underline hover:bg-inner">
          <span className="flex items-center justify-between gap-2">
            <span className="truncate font-mono text-[13px] text-heading">
              {release.version} to {release.target}
            </span>
            <span className="text-[12.5px] text-muted-foreground tabular-nums">{pct}%</span>
          </span>
          <span aria-hidden="true" className="h-1 overflow-hidden rounded-full bg-muted">
            <span className={cn('block h-full rounded-full', paused ? 'bg-warning' : 'bg-success')} style={{ width: `${pct}%` }} />
          </span>
          <span className="text-[12.5px] text-muted-foreground">
            {r.installed} of {r.total} updated · {r.failed} failed
            {paused && r.paused_reason ? ` · ${r.paused_reason}` : ''}
          </span>
        </Link>
        <div className="flex flex-col gap-2 border-t border-divider bg-inner px-3.5 py-3">
          <span className="text-[12.5px] text-muted-foreground">Stops by itself above {r.fail_percent}% errors</span>
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            disabled={action.isPending}
            onClick={() => action.mutate({ slug: release.project, id: release.id, action: paused ? 'resume' : 'pause' })}
          >
            {paused ? <PlayIcon /> : <PauseIcon />}
            {paused ? 'Continue' : 'Pause'}
          </Button>
          {action.error ? <span role="alert" className="text-[12.5px] text-destructive">{errorMessage(action.error)}</span> : null}
        </div>
      </div>
    </div>
  )
}

/** What the project keeps and sends, as they stand now. */
function Usage({ slug }: { slug: string }) {
  const { db } = useProjectData(slug)
  // This project's own files (a super admin's useBlobStore is Floor-wide).
  const blobs = useQuery({ queryKey: ['blobs', 'scoped', slug], queryFn: () => api.projectBlobStore(slug), refetchInterval: 60_000 })
  const files = blobs.data?.prefixes.find((p) => p.project === slug)
  const stats = useMessageStats(slug)
  const rows: { label: string; value: string | null; to: string }[] = [
    {
      label: 'Messages sent',
      value: stats.data ? (stats.data.sent + stats.data.delivered + stats.data.read).toLocaleString('en-GB') : null,
      to: paths.messageLog(slug),
    },
    {
      label: 'Files',
      value: !blobs.data
        ? null
        : !blobs.data.configured
          ? 'Not set up'
          : !blobs.data.reachable
            ? "Can't reach storage"
            : files?.bytes != null
              ? `${formatBytes(files.bytes)} · ${(files.objects ?? 0).toLocaleString('en-GB')} files`
              : 'Not counted yet',
      to: paths.files(slug),
    },
    { label: 'Database', value: db.data?.size_bytes != null ? formatBytes(db.data.size_bytes) : db.data === null ? 'None yet' : null, to: paths.database(slug) },
  ]
  return (
    <div className="flex flex-col">
      <span className="mb-1.5 text-[12px] font-medium text-faint">Usage</span>
      {rows.map((r) => (
        <Link key={r.label} to={r.to} className="-mx-2 flex min-h-9 items-center justify-between gap-3 rounded-md px-2 text-foreground no-underline hover:bg-muted">
          <span className="text-heading">{r.label}</span>
          <span className="truncate text-muted-foreground tabular-nums">{r.value ?? '–'}</span>
        </Link>
      ))}
    </div>
  )
}

const toneColor: Record<Happening['tone'], string> = {
  good: 'var(--success)',
  bad: 'var(--destructive)',
  wait: 'var(--warning)',
  off: 'var(--faint)',
  project: '',
}

/** How many deploys the list asks for (lib/queries): from there on the count is "or more". */
const DEPLOYS_LISTED = 300

/** How many of the devices that dropped, or asked to join, Home reads: the latest. */
const LATEST = 50
const NO_DEVICES: Device[] = []

/** `7`, or `50+` when they are all that was read and there are more. */
const atLeast = (n: number, read: number, total: number) => (n === read && total > read ? `${n}+` : String(n))

/** A project's home: what's live, what just happened, and what needs someone. */
export function ProjectHome() {
  const { project, root, slug = '' } = useScopedProject()
  // This project's own lists (its team may read them; super admins too).
  const on = !!slug
  const devices = useFleetCounts(slug)
  // The numbers come from the counts. Of the devices themselves, only the latest few of each state.
  const count = { online: devices.data?.online ?? 0, offline: devices.data?.offline ?? 0, pending: devices.data?.pending ?? 0 }
  const waitingPage = useDevicePage(slug, { status: 'pending', sort: 'recent', limit: LATEST }, on && count.pending > 0)
  const offlinePage = useDevicePage(slug, { online: false, sort: 'recent', limit: LATEST }, on && count.offline > 0)
  const onlinePage = useDevicePage(slug, { online: true, limit: 12 }, on && count.online > 0)
  const cameras = useCameras(on, slug)
  const messaging = useMessaging(slug)
  const deploys = useDeployments(on, slug)
  const releases = useReleases(on, slug)
  // Only the ones that failed: the counts come from the log's own totals.
  const messages = useMessages('failed', slug, on)
  const stats = useMessageStats(slug)
  const alerts = useAlerts(on, slug)
  const repos = useRepos(on, slug)
  const superAdmin = useSuperAdmin()
  const color = projectColor(slug, project?.color)

  const mine = useMemo(() => {
    const own = <T extends { project?: string | null }>(xs: T[] | undefined) => (xs ?? []).filter((x) => x.project === slug)
    return {
      cameras: own(cameras.data),
      deploys: own(deploys.data),
      releases: own(releases.data),
      messages: own(messages.data),
      alerts: (alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === slug),
      repo: own(repos.data)[0],
    }
  }, [slug, cameras.data, deploys.data, releases.data, messages.data, alerts.data, repos.data])

  const online = (count.online && onlinePage.data?.devices) || NO_DEVICES
  const offline = (count.offline && offlinePage.data?.devices) || NO_DEVICES
  const pending = (count.pending && waitingPage.data?.devices) || NO_DEVICES
  const live = mine.cameras.filter((c) => c.status === 'live' || c.status === 'weak')
  const watching = mine.cameras.reduce((n, c) => n + c.readers, 0)
  const providers = messaging.data?.providers ?? []
  const troubled = providers.filter((p) => p.role !== 'off' && p.check_error)
  const channels = (['email', 'sms', 'whatsapp', 'push'] as const).filter((c) => providers.some((p) => p.channel === c && p.role !== 'off'))
  // Where each device is, so a group of alerts can say "in Clifton" when they all are.
  const alerting = useDevicesNamed(
    slug,
    mine.alerts.filter((a) => a.rule !== OFFLINE_RULE).map((a) => a.labels.device ?? ''),
  )
  const placeOf = (hw: string) => {
    const d = alerting.get(hw)
    return d ? site(d) : null
  }
  // Devices that dropped show once, from the device list: their alerts would say it again.
  const alertGroups = groupAlerts(mine.alerts, slug, placeOf).filter((g) => g.rule !== OFFLINE_RULE)

  const happenings = useMemo<Happening[]>(() => {
    const out: Happening[] = []
    for (const d of mine.deploys.slice(0, 6)) {
      const when = d.ready_at ?? d.created_at
      if (d.status === 'failed') {
        out.push({ at: when, tone: 'bad', text: `Deploy of ${d.target} failed`, sub: [d.commit.slice(0, 7), d.message].filter(Boolean).join(' · ') || undefined, to: paths.deploy(slug, d.id) })
      } else if (d.status === 'ready') {
        out.push({
          at: when,
          tone: 'project',
          text: `${d.target} deployed to ${d.environment === 'production' ? 'production' : `preview #${d.pr}`}`,
          sub: [d.commit.slice(0, 7), d.message].filter(Boolean).join(' · ') || undefined,
          to: paths.deploy(slug, d.id),
        })
      }
    }
    for (const batch of together(pending, (d) => d.claimed_at)) {
      const [d] = batch
      out.push({
        at: d.claimed_at,
        tone: 'wait',
        text: batch.length > 1 ? `${atLeast(batch.length, pending.length, count.pending)} new devices asked to join` : <>A new device asked to join: <span className="font-mono text-[13px]">{d.hardware_id}</span></>,
        sub: batch.length > 1 ? listed(batch.map((x) => x.hardware_id)) : undefined,
        to: batch.length > 1 ? paths.devices(slug) : paths.device(slug, d.id),
      })
    }
    const gone = offline.filter((d) => d.last_seen_at)
    for (const batch of together(gone, (d) => d.last_seen_at!)) {
      const [d] = batch
      out.push({
        at: d.last_seen_at!,
        tone: 'off',
        text: batch.length > 1 ? `${atLeast(batch.length, gone.length, count.offline)} devices went offline` : `${d.name || d.hardware_id} went offline`,
        sub: batch.length > 1 ? listed(batch.map((x) => x.name || x.hardware_id)) : (site(d) ?? undefined),
        to: batch.length > 1 ? `${paths.devices(slug)}?show=offline` : paths.device(slug, d.id),
      })
    }
    for (const g of groupAlerts(mine.alerts, slug).filter((x) => x.rule !== OFFLINE_RULE)) {
      out.push({ at: g.since, tone: 'bad', text: g.title, sub: g.own ? `rule ${g.rule}` : undefined, to: paths.alerts(slug) })
    }
    for (const m of mine.messages.slice(0, 3)) {
      out.push({ at: m.updated_at, tone: 'bad', text: `A${m.channel === 'sms' ? 'n SMS' : m.channel === 'email' ? 'n email' : m.channel === 'whatsapp' ? ' WhatsApp message' : ' push message'} failed`, sub: m.error ?? m.template ?? undefined, to: paths.messageLog(slug) })
    }
    return out.sort((a, b) => b.at.localeCompare(a.at)).slice(0, 8)
  }, [mine, pending, offline, count.pending, count.offline, slug])

  const needs: Need[] = []
  if (count.pending)
    needs.push({
      key: 'pending',
      text: count.pending === 1 ? 'A device is waiting to join' : `${count.pending.toLocaleString('en-GB')} devices are waiting to join`,
      sub: 'Check the code each one shows before you let it in.',
      to: paths.devices(slug),
      action: 'Review',
      icon: UserPlusIcon,
      tone: 'warning',
    })
  for (const g of alertGroups)
    needs.push({
      key: g.key,
      text: g.title,
      sub: [`${g.own ? 'Rule ' : ''}${g.rule}`, `since ${formatTime(g.since)}`, g.alerts.length > 1 ? listed(g.alerts.map((a) => a.labels.device ?? a.labels.camera ?? '').filter(Boolean)) : null]
        .filter(Boolean)
        .join(' · '),
      to: paths.alerts(slug),
      action: 'Look',
      icon: /battery/i.test(g.rule) ? BatteryLowIcon : BellIcon,
      tone: 'danger',
    })
  if (count.offline === 1 && offline.length) {
    const [d] = offline
    needs.push({
      key: 'offline',
      text: `${d.name || d.hardware_id} is offline`,
      sub: d.last_seen_at ? `Last seen ${formatAgo(d.last_seen_at)}${site(d) ? ` in ${site(d)}` : ''}` : 'It has never connected.',
      to: paths.device(slug, d.id),
      action: 'Look',
      icon: WifiOffIcon,
      tone: 'muted',
    })
  } else if (count.offline > 1) {
    // "Clifton" is enough here: "Clifton, Karachi and Model Town, Lahore" reads as four places.
    // Only when it's known of every one of them.
    const where = new Set(offline.length === count.offline ? offline.map((d) => (site(d) ?? '').split(',')[0]) : [])
    const names = offline.map((d) => d.name || d.hardware_id)
    const latest = offline.map((d) => d.last_seen_at ?? '').sort().at(-1)
    needs.push({
      key: 'offline',
      text: `${count.offline.toLocaleString('en-GB')} devices are offline${where.size === 1 && [...where][0] ? ` in ${[...where][0]}` : ''}`,
      sub: [where.size > 1 ? listed([...where].filter(Boolean)) : names.length < count.offline ? null : listed(names), latest ? `the last dropped ${formatAgo(latest)}` : null].filter(Boolean).join(' · '),
      to: `${paths.devices(slug)}?show=offline`,
      action: 'Look',
      icon: WifiOffIcon,
      tone: 'muted',
    })
  }
  const lastProd = mine.deploys.find((d) => d.environment === 'production' && d.status !== 'removed')
  // Each target's newest production deploy: one that failed needs someone (its last good one serves).
  const failedTargets = [...new Set(mine.deploys.map((d) => d.target))]
    .map((t) => mine.deploys.find((d) => d.target === t && d.environment === 'production' && d.status !== 'removed'))
    .filter((d) => d?.status === 'failed')
  for (const d of failedTargets)
    needs.push({
      key: `deploy-${d!.target}`,
      text: `The last deploy of ${d!.target} failed`,
      sub: [d!.commit.slice(0, 7), d!.error].filter(Boolean).join(' · ') || undefined,
      to: paths.deploy(slug, d!.id),
      action: 'See why',
      icon: RocketIcon,
      tone: 'danger',
    })
  for (const r of mine.releases.filter((x) => x.rollout?.state === 'paused'))
    needs.push({
      key: r.id,
      text: `${r.target} ${r.version} is paused`,
      sub: r.rollout?.paused_reason ?? `On ${r.rollout?.installed} of ${r.rollout?.total} devices`,
      to: paths.release(slug, r.id),
      action: 'Look',
      icon: PauseIcon,
      tone: 'warning',
    })
  for (const p of troubled)
    needs.push({ key: p.id, text: `${p.name} failed its last test`, sub: p.check_error ?? undefined, to: paths.providers(slug), action: 'Look', icon: MessageSquareIcon, tone: 'danger' })

  const total = count.online + count.offline + count.pending
  // Nothing in it yet: say what to do first, instead of a page of zeros.
  const loaded = devices.isSuccess && deploys.isSuccess && cameras.isSuccess && messaging.isSuccess
  // What the page can't tell yet, or couldn't find out: then it never says all is well.
  const parts = { devices, cameras, deploys, alerts, messages: messaging, releases }
  const missing = (Object.keys(parts) as (keyof typeof parts)[]).filter((k) => parts[k].isLoadingError)
  const looking = !missing.length && Object.values(parts).some((q) => q.isPending)
  const fresh = loaded && !total && !mine.cameras.length && !mine.deploys.length && !(stats.data?.total ?? 0)
  const attention = needs.length ? `${needs.length} ${needs.length === 1 ? 'thing needs' : 'things need'} you.` : null
  const summary = looking ? <Skeleton className="my-1 h-3.5 w-56" /> : fresh ? 'New and empty. Its address and sign-in are ready.' : [
    !devices.data ? null : total ? `${total.toLocaleString('en-GB')} ${total === 1 ? 'device' : 'devices'}${mine.cameras.length ? ` and ${mine.cameras.length} ${mine.cameras.length === 1 ? 'camera' : 'cameras'}` : ''}.` : 'No devices yet.',
    attention ?? (missing.length ? null : 'Everything is running.'),
    missing.length ? 'Some of this page is missing.' : null,
  ]
    .filter(Boolean)
    .join(' ')
  const rolling = mine.releases.find((r) => r.rollout && (r.rollout.state === 'rolling' || r.rollout.state === 'paused'))

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-7">
        <PageHeader
          leading={<ProjectDot slug={root?.slug ?? slug} color={root?.color ?? project?.color} size={40} square />}
          title={project ? (project.parent ? `${project.name} · ${envName(project.environment)}` : project.name) : slug}
          description={summary}
          actions={
            <>
              <Button variant="secondary" asChild>
                <Link to={paths.map(slug)} className="no-underline">
                  <MapIcon />
                  Open map
                </Link>
              </Button>
              <Button asChild>
                <Link to={`${paths.devices(slug)}?add=1`} className="no-underline">
                  <PlusIcon />
                  Add devices
                </Link>
              </Button>
            </>
          }
        />

        {missing.length ? <LoadErrorCard error={parts[missing[0]].error} what={missing.length > 3 ? 'most of this page' : `the ${listed(missing)}`} /> : null}
        {!looking && needs.length ? <NeedsYou needs={needs} slug={slug} /> : null}
        {looking ? (
          <>
            <Skeleton className="h-[106px] rounded-xl" />
            <Card className="gap-0 overflow-hidden p-0">
              <SkeletonRows rows={5} label="Looking at its devices, deploys and alerts" />
            </Card>
          </>
        ) : fresh ? (
          <SetUp
            slug={slug}
            name={project?.name ?? slug}
            repo={mine.repo ? `Linked to ${mine.repo.repository}. The next push deploys it.` : undefined}
            provider={providers.length ? `Sending through ${listed(providers.map((p) => p.name))}.` : undefined}
          />
        ) : (
        <Stats label="Live now">
          <Stat
            to={paths.devices(slug)}
            label="Devices online"
            value={devices.data ? count.online.toLocaleString('en-GB') : '—'}
            unit={devices.data ? `of ${total.toLocaleString('en-GB')}` : undefined}
            foot={!devices.data ? "Didn't load" : count.pending ? `${count.pending.toLocaleString('en-GB')} waiting to join` : count.offline ? `${count.offline.toLocaleString('en-GB')} offline` : total ? 'All connected' : 'None yet'}
            footTone={count.pending ? 'warning' : count.offline ? 'danger' : 'muted'}
          />
          <Stat
            to={paths.cameras(slug)}
            label="Cameras"
            value={cameras.data ? live.length : '—'}
            unit={!cameras.data ? undefined : mine.cameras.length ? `of ${mine.cameras.length} live` : 'live'}
            foot={!cameras.data ? "Didn't load" : watching ? `${watching} being watched now` : mine.cameras.length ? 'Nobody watching' : 'None yet'}
          />
          <Stat
            to={paths.messageLog(slug)}
            label="Messages"
            value={stats.data ? stats.data.sent_24h.toLocaleString('en-GB') : '—'}
            unit={stats.data ? 'in 24 h' : undefined}
            foot={
              !messaging.data
                ? "Didn't load"
                : troubled.length
                ? `${troubled.length} provider${troubled.length === 1 ? '' : 's'} failing`
                : channels.length
                  ? `Through ${channels.map((c) => (c === 'sms' ? 'SMS' : c === 'whatsapp' ? 'WhatsApp' : c)).join(', ')}`
                  : 'No providers yet'
            }
            footTone={troubled.length ? 'danger' : 'muted'}
          />
          <Stat
            to={paths.deploys(slug)}
            label="Deploys"
            value={!deploys.data ? '—' : mine.deploys.length >= DEPLOYS_LISTED ? `${DEPLOYS_LISTED}+` : mine.deploys.length}
            unit={!deploys.data ? undefined : mine.deploys.length === 1 ? 'deploy' : 'deploys'}
            foot={!deploys.data ? "Didn't load" : failedTargets.length ? `Last one of ${failedTargets.map((d) => d!.target).join(', ')} failed` : lastProd ? `Last ${formatAgo(lastProd.ready_at ?? lastProd.created_at)}` : mine.repo ? 'Waiting for a push' : 'No repository linked'}
            footTone={failedTargets.length ? 'danger' : 'muted'}
          />
        </Stats>
        )}

        {count.online + count.offline ? <OnlineChart slug={slug} /> : null}

        {devices.data && total ? <FleetStrip slug={slug} counts={devices.data} online={online} waiting={pending} offline={offline} /> : null}

        {fresh || looking || (missing.length && !happenings.length) ? null : (
        <section aria-labelledby="ph-happening" className="flex flex-col">
          <div className="flex items-center justify-between pb-1.5">
            <h2 id="ph-happening" className="m-0 text-[14px] font-medium text-heading">
              Recent activity
            </h2>
            <Link to={paths.logs(slug)} className="text-[12.5px] text-muted-foreground no-underline hover:text-ink">
              Logs
            </Link>
          </div>
          {happenings.length === 0 ? (
            <p className="m-0 py-3 text-subtle">Quiet so far. Deploys, devices and messages show up here.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {happenings.map((h, i) => (
                <li key={i}>
                  <Link
                    to={h.to ?? paths.project(slug)}
                    className="-mx-2 flex min-h-9 items-center gap-3 rounded-md px-2 text-foreground no-underline transition-colors hover:bg-muted"
                  >
                    <span
                      aria-hidden="true"
                      className="size-2 shrink-0 rounded-full"
                      style={{ background: h.tone === 'project' ? color : toneColor[h.tone] }}
                    />
                    <span className="min-w-0 truncate text-heading">{h.text}</span>
                    {h.sub ? <span className="hidden min-w-0 truncate font-mono text-[12px] text-faint md:inline">{h.sub}</span> : null}
                    <span className="ml-auto shrink-0 text-[12.5px] text-faint tabular-nums">{formatAgo(h.at, true)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </section>
        )}
      </div>

      <aside aria-label="About this project" className="rail">
        <div className="flex flex-col">
          <span className="mb-1.5 text-[12px] font-medium text-faint">Properties</span>
          <Prop label="Status">
            <span className="flex items-center gap-2">
              <span
                aria-hidden="true"
                className={cn(
                  'size-[7px] shrink-0 rounded-full',
                  alertGroups.length || failedTargets.length ? 'bg-destructive' : pending.length || offline.length ? 'bg-warning' : looking || missing.length ? 'bg-faint' : 'bg-success',
                )}
              />
              {alertGroups.length || failedTargets.length ? 'Needs attention' : pending.length || offline.length ? 'Waiting on you' : looking ? 'Checking' : missing.length ? 'Not known' : 'Healthy'}
            </span>
          </Prop>
          <Prop label="Environment">{envName(project?.environment ?? 'production')}</Prop>
          <Prop label="Short name">
            <span className="font-mono text-[12.5px]">{slug}</span>
          </Prop>
          <Prop label="Address">
            {project?.hostnames[0] ? (
              <a href={`https://${project.hostnames[0]}`} target="_blank" rel="noreferrer" className="no-underline">
                {project.hostnames[0]}
              </a>
            ) : superAdmin ? (
              <Link to={paths.projectSettings(slug)} className="text-muted-foreground no-underline hover:text-ink">
                Add one
              </Link>
            ) : (
              <span className="text-muted-foreground">None yet</span>
            )}
          </Prop>
          <Prop label="Repository">
            {mine.repo ? (
              <span className="font-mono text-[12.5px]">{mine.repo.repository}</span>
            ) : !repos.data ? (
              <span className="text-muted-foreground">—</span>
            ) : (
              <Link to={paths.projectSettings(slug)} className="text-muted-foreground no-underline hover:text-ink">
                Link one
              </Link>
            )}
          </Prop>
          {project ? <Prop label="Created">{formatDate(project.created_at)}</Prop> : null}
        </div>
        {rolling ? <div className="border-t border-divider pt-5"><RollingOut release={rolling} /></div> : null}
        <div className="border-t border-divider pt-5">
          <Usage slug={slug} />
        </div>
      </aside>
    </div>
  )
}
