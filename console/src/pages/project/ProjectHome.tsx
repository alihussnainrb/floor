import { useMemo, useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import type { Device } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import {
  useAlerts,
  useCameras,
  useDeployments,
  useDevices,
  useMessages,
  useMessaging,
  useReleases,
  useRepos,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatDate, formatWhen } from '@/lib/utils'

/** One cell of the stats strip: a label, a number and its unit, and a line under it. */
function Stat({
  to,
  label,
  value,
  unit,
  foot,
  footTone = 'muted',
}: {
  to: string
  label: string
  value: React.ReactNode
  unit?: string
  foot?: React.ReactNode
  footTone?: 'muted' | 'warning' | 'success' | 'danger'
}) {
  return (
    <Link
      to={to}
      className="group flex min-w-0 flex-col gap-1.5 border-divider px-4 pt-3.5 pb-3 text-foreground no-underline transition-colors hover:bg-[color-mix(in_oklab,var(--ink)_2.5%,transparent)] [&:not(:last-child)]:border-r"
    >
      <span className="text-[12.5px] text-muted-foreground">{label}</span>
      <span className="flex items-baseline gap-1.5">
        <span className="text-[22px] leading-none font-semibold tracking-[-0.02em] text-ink tabular-nums">{value}</span>
        {unit ? <span className="text-[12.5px] text-faint">{unit}</span> : null}
      </span>
      {foot ? (
        <span
          className={cn(
            'truncate text-[12px]',
            footTone === 'warning' && 'text-warning',
            footTone === 'success' && 'text-success',
            footTone === 'danger' && 'text-destructive',
            footTone === 'muted' && 'text-faint',
          )}
        >
          {foot}
        </span>
      ) : null}
    </Link>
  )
}

/**
 * The fleet at a glance: a tile per device (online, waiting to join, offline), with a legend whose
 * counts are the same devices the tiles show.
 */
function FleetStrip({ slug, devices }: { slug: string; devices: Device[] }) {
  const online = devices.filter((d) => d.status === 'active' && d.online)
  const waiting = devices.filter((d) => d.status === 'pending')
  const offline = devices.filter((d) => d.status === 'active' && !d.online)
  // Waiting first: they need someone. Then offline, then online.
  const shown = [...waiting, ...offline, ...online].slice(0, 12)
  const more = devices.length - shown.length
  return (
    <section aria-labelledby="ph-fleet" className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 id="ph-fleet" className="m-0 text-[14px] font-medium text-heading">
          Fleet
        </h2>
        <span className="text-faint">
          {online.length} of {devices.length} online
        </span>
        <span className="ml-auto flex gap-3.5 text-[12px] text-muted-foreground">
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full bg-success" />
            Online {online.length}
          </span>
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full border-[1.5px] border-warning" />
            Waiting {waiting.length}
          </span>
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full bg-faint" />
            Offline {offline.length}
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
            {more} more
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
      <span className="w-[104px] shrink-0 text-muted-foreground">{label}</span>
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
  urgent?: boolean
}

const toneColor: Record<Happening['tone'], string> = {
  good: 'var(--success)',
  bad: 'var(--destructive)',
  wait: 'var(--warning)',
  off: 'var(--faint)',
  project: '',
}

/** A project's home: what's live, what just happened, and what needs someone. */
export function ProjectHome() {
  const { project, slug = '' } = useScopedProject()
  // This project's own lists (its team may read them; super admins too).
  const on = !!slug
  const devices = useDevices(on, slug)
  const cameras = useCameras(on, slug)
  const messaging = useMessaging(slug)
  const deploys = useDeployments(on, slug)
  const releases = useReleases(on, slug)
  const messages = useMessages('', slug, on)
  const alerts = useAlerts(on, slug)
  const repos = useRepos(on, slug)
  const color = projectColor(slug, project?.color)

  const mine = useMemo(() => {
    const own = <T extends { project?: string | null }>(xs: T[] | undefined) => (xs ?? []).filter((x) => x.project === slug)
    return {
      devices: own(devices.data).filter((d) => d.status !== 'revoked'),
      cameras: own(cameras.data),
      deploys: own(deploys.data),
      releases: own(releases.data),
      messages: own(messages.data),
      alerts: (alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === slug),
      repo: own(repos.data)[0],
    }
  }, [slug, devices.data, cameras.data, deploys.data, releases.data, messages.data, alerts.data, repos.data])

  const active = mine.devices.filter((d) => d.status === 'active')
  const online = active.filter((d) => d.online)
  const offline = active.filter((d) => !d.online)
  const pending = mine.devices.filter((d) => d.status === 'pending')
  const live = mine.cameras.filter((c) => c.status === 'live' || c.status === 'weak')
  const watching = mine.cameras.reduce((n, c) => n + c.readers, 0)
  const providers = messaging.data?.providers ?? []
  const troubled = providers.filter((p) => p.role !== 'off' && p.check_error)
  const channels = (['email', 'sms', 'whatsapp', 'push'] as const).filter((c) => providers.some((p) => p.channel === c && p.role !== 'off'))
  const [today] = useState(() => new Date().toDateString())
  const sentToday = mine.messages.filter((m) => m.direction === 'out' && new Date(m.created_at).toDateString() === today)

  const happenings = useMemo<Happening[]>(() => {
    const out: Happening[] = []
    for (const d of mine.deploys.slice(0, 6)) {
      const when = d.ready_at ?? d.created_at
      if (d.status === 'failed') {
        out.push({ at: when, tone: 'bad', text: `Deploy of ${d.target} failed`, sub: `${d.commit.slice(0, 7)} · ${d.message}`, to: paths.deploy(slug, d.id) })
      } else if (d.status === 'ready') {
        out.push({
          at: when,
          tone: 'project',
          text: `${d.target} deployed to ${d.environment === 'production' ? 'production' : `preview #${d.pr}`}`,
          sub: `${d.commit.slice(0, 7)} · ${d.message}`,
          to: paths.deploy(slug, d.id),
        })
      }
    }
    for (const d of pending) {
      out.push({ at: d.claimed_at, tone: 'wait', text: <>A new device asked to join: <span className="font-mono text-[13px]">{d.hardware_id}</span></>, to: paths.device(slug, d.id) })
    }
    for (const d of offline) {
      if (d.last_seen_at) out.push({ at: d.last_seen_at, tone: 'off', text: `${d.name || d.hardware_id} went offline`, to: paths.device(slug, d.id) })
    }
    for (const a of mine.alerts) {
      out.push({ at: a.fired_at ?? a.started_at, tone: 'bad', text: a.summary, to: paths.alerts(slug) })
    }
    for (const m of mine.messages.filter((x) => x.status === 'failed').slice(0, 3)) {
      out.push({ at: m.updated_at, tone: 'bad', text: `A${m.channel === 'sms' ? 'n SMS' : m.channel === 'email' ? 'n email' : m.channel === 'whatsapp' ? ' WhatsApp message' : ' push message'} failed`, sub: m.error ?? m.template ?? undefined, to: paths.messageLog(slug) })
    }
    if (sentToday.length) {
      out.push({
        at: sentToday[0].created_at,
        tone: 'good',
        text: `${sentToday.length} ${sentToday.length === 1 ? 'message' : 'messages'} sent today`,
        to: paths.messageLog(slug),
      })
    }
    return out.sort((a, b) => b.at.localeCompare(a.at)).slice(0, 8)
  }, [mine, pending, offline, sentToday, slug])

  const needs: Need[] = []
  if (pending.length)
    needs.push({
      key: 'pending',
      text: pending.length === 1 ? 'A device is waiting to join' : `${pending.length} devices are waiting to join`,
      sub: 'Check the code each one shows before you let it in.',
      to: paths.devices(slug),
      action: 'Look',
      urgent: true,
    })
  for (const a of mine.alerts) needs.push({ key: a.id, text: a.summary, sub: a.rule, to: paths.alerts(slug), action: 'Look', urgent: true })
  for (const d of offline.slice(0, 3))
    needs.push({
      key: d.id,
      text: `${d.name || d.hardware_id} is offline`,
      sub: d.last_seen_at ? `Last seen ${formatWhen(d.last_seen_at)}` : 'Never connected',
      to: paths.device(slug, d.id),
      action: 'Look',
    })
  const lastProd = mine.deploys.find((d) => d.environment === 'production' && d.status !== 'removed')
  if (lastProd?.status === 'failed')
    needs.push({ key: 'deploy', text: `The last deploy of ${lastProd.target} failed`, sub: lastProd.error ?? undefined, to: paths.deploy(slug, lastProd.id), action: 'See why' })
  for (const r of mine.releases.filter((x) => x.rollout?.state === 'paused'))
    needs.push({
      key: r.id,
      text: `${r.target} ${r.version} is paused`,
      sub: r.rollout?.paused_reason ?? `On ${r.rollout?.installed} of ${r.rollout?.total} devices`,
      to: paths.release(slug, r.id),
      action: 'Continue',
    })
  for (const p of troubled)
    needs.push({ key: p.id, text: `${p.name} failed its last test`, sub: p.check_error ?? undefined, to: paths.providers(slug), action: 'Look' })

  const total = mine.devices.length
  const summary = [
    total ? `${total} ${total === 1 ? 'device' : 'devices'}${mine.cameras.length ? ` and ${mine.cameras.length} ${mine.cameras.length === 1 ? 'camera' : 'cameras'}` : ''}.` : 'No devices yet.',
    needs.length === 0
      ? 'Everything is running.'
      : `${needs.length} ${needs.length === 1 ? 'thing needs' : 'things need'} you.`,
  ].join(' ')
  const urgent = needs.filter((n) => n.urgent)
  const rest = needs.filter((n) => !n.urgent)

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-7">
        <PageHeader title={project ? (project.parent ? `${project.name} · ${project.environment}` : project.name) : slug} description={summary} />

        {urgent.map((n) => (
          <div key={n.key} className="flex flex-wrap items-center gap-3 rounded-xl border border-warning-border bg-warning-bg py-1.5 pr-1.5 pl-4">
            <span aria-hidden="true" className="flex size-[22px] shrink-0 items-center justify-center rounded-full border-[1.5px] border-warning">
              <span className="size-1.5 rounded-full bg-warning" />
            </span>
            <span className="flex min-w-0 flex-[1_1_220px] flex-col py-1.5">
              <span className="font-medium text-ink">{n.text}</span>
              {n.sub ? <span className="text-[12.5px] text-warning-ink">{n.sub}</span> : null}
            </span>
            <Button asChild size="sm" variant="secondary">
              <Link to={n.to} className="no-underline">
                {n.action}
              </Link>
            </Button>
          </div>
        ))}

        <section aria-label="Live now" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
          <Stat
            to={paths.devices(slug)}
            label="Devices online"
            value={online.length}
            unit={`of ${total}`}
            foot={pending.length ? `${pending.length} waiting to join` : offline.length ? `${offline.length} offline` : total ? 'All connected' : 'None yet'}
            footTone={pending.length ? 'warning' : offline.length ? 'danger' : 'muted'}
          />
          <Stat
            to={paths.cameras(slug)}
            label="Cameras"
            value={live.length}
            unit="live"
            foot={watching ? `${watching} being watched now` : mine.cameras.length ? 'Nobody watching' : 'None yet'}
          />
          <Stat
            to={paths.messageLog(slug)}
            label="Messages"
            value={sentToday.length}
            unit="sent today"
            foot={
              troubled.length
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
            value={mine.deploys.length}
            unit={mine.deploys.length === 1 ? 'deploy' : 'deploys'}
            foot={lastProd ? `Last ${formatWhen(lastProd.ready_at ?? lastProd.created_at)}` : mine.repo ? 'Waiting for a push' : 'No repository linked'}
            footTone={lastProd?.status === 'failed' ? 'danger' : 'muted'}
          />
        </section>

        {total ? <FleetStrip slug={slug} devices={mine.devices} /> : null}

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
                    <span className="ml-auto shrink-0 text-[12.5px] text-faint">{formatWhen(h.at)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>

      <aside aria-label="About this project" className="flex min-w-0 flex-[1_1_260px] flex-col gap-6 lg:max-w-[300px] lg:border-l lg:border-divider lg:pl-8">
        <div className="flex flex-col">
          <span className="mb-1.5 text-[12px] font-medium text-faint">Properties</span>
          <Prop label="Status">
            <span className="flex items-center gap-2">
              <span aria-hidden="true" className={cn('size-[7px] rounded-full', mine.alerts.length || lastProd?.status === 'failed' ? 'bg-destructive' : pending.length || offline.length ? 'bg-warning' : 'bg-success')} />
              {mine.alerts.length || lastProd?.status === 'failed' ? 'Needs attention' : pending.length || offline.length ? 'Waiting on you' : 'Healthy'}
            </span>
          </Prop>
          <Prop label="Environment">{project?.environment ?? 'production'}</Prop>
          <Prop label="Short name">
            <span className="font-mono text-[12.5px]">{slug}</span>
          </Prop>
          <Prop label="Address">
            {project?.hostnames[0] ? (
              <a href={`https://${project.hostnames[0]}`} target="_blank" rel="noreferrer" className="no-underline">
                {project.hostnames[0]}
              </a>
            ) : (
              <Link to={paths.projectSettings(slug)} className="text-muted-foreground no-underline hover:text-ink">
                Add one
              </Link>
            )}
          </Prop>
          <Prop label="Repository">
            {mine.repo ? (
              <span className="font-mono text-[12.5px]">{mine.repo.repository}</span>
            ) : (
              <Link to={paths.projectSettings(slug)} className="text-muted-foreground no-underline hover:text-ink">
                Link one
              </Link>
            )}
          </Prop>
          {project ? <Prop label="Created">{formatDate(project.created_at)}</Prop> : null}
        </div>
        {rest.length ? (
          <div className="flex flex-col gap-1 border-t border-divider pt-5">
            <span className="mb-1 text-[12px] font-medium text-faint">Also needs you</span>
            {rest.map((n) => (
              <Link key={n.key} to={n.to} className="-mx-2 flex flex-col gap-0.5 rounded-md px-2 py-1.5 no-underline hover:bg-muted">
                <span className="text-heading">{n.text}</span>
                {n.sub ? <span className="truncate text-[12.5px] text-muted-foreground">{n.sub}</span> : null}
              </Link>
            ))}
          </div>
        ) : null}
      </aside>
    </div>
  )
}
