import { useMemo, useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Card } from '@/components/ui/card'
import type { Device } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import {
  useAlerts,
  useCameras,
  useDeployments,
  useDevices,
  useMessages,
  useNumbers,
  useReleases,
  useRepos,
  useWorkers,
} from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatWhen } from '@/lib/utils'

function Tile({
  to,
  label,
  children,
  foot,
}: {
  to: string
  label: string
  children: React.ReactNode
  foot?: React.ReactNode
}) {
  return (
    <Link
      to={to}
      className="flex min-w-0 flex-col gap-3 rounded-2xl border border-border bg-white p-[18px] text-foreground no-underline hover:border-accent-border"
    >
      <span className="text-[13px] font-extrabold text-subtle">{label}</span>
      <span className="text-[22px] font-extrabold text-ink">{children}</span>
      {foot ? <span className="text-[13px] text-subtle">{foot}</span> : null}
    </Link>
  )
}

const Small = ({ children }: { children: React.ReactNode }) => (
  <span className="text-sm font-semibold text-muted-foreground">{children}</span>
)

/** A square per device: green online, grey offline, amber waiting to join. */
function DeviceSquares({ devices }: { devices: Device[] }) {
  const shown = devices.slice(0, 60)
  const online = devices.filter((d) => d.status === 'active' && d.online).length
  const waiting = devices.filter((d) => d.status === 'pending').length
  return (
    <span
      role="img"
      aria-label={`${online} online, ${devices.length - online - waiting} offline, ${waiting} waiting`}
      className="flex flex-wrap gap-1"
    >
      {shown.map((d) => (
        <span
          key={d.id}
          className="size-3.5 rounded-[4px]"
          style={{
            background: d.status === 'pending' ? '#f79009' : d.online ? '#12b76a' : '#b4bec6',
          }}
        />
      ))}
    </span>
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
  good: '#12b76a',
  bad: '#d92d20',
  wait: '#f79009',
  off: '#b4bec6',
  project: '',
}

/** A project's home: what's live, what just happened, and what needs someone. */
export function ProjectHome() {
  const { project, slug = '' } = useScopedProject()
  const devices = useDevices()
  const cameras = useCameras()
  const workers = useWorkers()
  const numbers = useNumbers()
  const deploys = useDeployments()
  const releases = useReleases()
  const messages = useMessages('', slug)
  const alerts = useAlerts()
  const repos = useRepos()
  const color = projectColor(slug, project?.color)

  const mine = useMemo(() => {
    const own = <T extends { project?: string | null }>(xs: T[] | undefined) => (xs ?? []).filter((x) => x.project === slug)
    return {
      devices: own(devices.data).filter((d) => d.status !== 'revoked'),
      cameras: own(cameras.data),
      workers: own(workers.data),
      numbers: own(numbers.data),
      deploys: own(deploys.data),
      releases: own(releases.data),
      messages: own(messages.data),
      alerts: (alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === slug),
      repo: own(repos.data)[0],
    }
  }, [slug, devices.data, cameras.data, workers.data, numbers.data, deploys.data, releases.data, messages.data, alerts.data, repos.data])

  const active = mine.devices.filter((d) => d.status === 'active')
  const online = active.filter((d) => d.online)
  const offline = active.filter((d) => !d.online)
  const pending = mine.devices.filter((d) => d.status === 'pending')
  const live = mine.cameras.filter((c) => c.status === 'live' || c.status === 'weak')
  const watching = mine.cameras.reduce((n, c) => n + c.readers, 0)
  const running = mine.workers.filter((w) => w.enabled && w.active_version !== null)
  const sending = mine.numbers.filter((n) => n.status === 'active' || n.status === 'warming')
  const troubled = mine.numbers.filter((n) => ['paused', 'disconnected', 'logged_out', 'banned'].includes(n.status))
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
      out.push({ at: m.updated_at, tone: 'bad', text: `A ${m.channel === 'whatsapp' ? 'WhatsApp message' : m.channel} failed`, sub: m.error ?? m.template ?? undefined, to: paths.messageLog(slug) })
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
  for (const n of troubled)
    needs.push({ key: n.id, text: `WhatsApp number ${n.label} needs attention`, sub: n.status.replace('_', ' '), to: paths.whatsapp(slug), action: 'Look' })

  return (
    <>
      <PageHeader
        title={project ? (project.parent ? `${project.name} · ${project.environment}` : project.name) : slug}
        description={
          <span className="flex flex-wrap gap-x-2">
            {project?.hostnames[0] ? (
              <a href={`https://${project.hostnames[0]}`} target="_blank" rel="noreferrer" className="font-semibold no-underline">
                {project.hostnames[0]}
              </a>
            ) : null}
            {mine.repo ? <span className="font-mono text-[13px]">{mine.repo.repository}</span> : null}
          </span>
        }
      />

      <section aria-label="Live now" className="grid grid-cols-[repeat(auto-fit,minmax(210px,1fr))] gap-3.5">
        <Tile to={paths.devices(slug)} label="Devices" foot={mine.devices.length ? <DeviceSquares devices={mine.devices} /> : 'None yet'}>
          {online.length} <Small>of {active.length} online</Small>
        </Tile>
        <Tile to={paths.cameras(slug)} label="Cameras" foot={watching ? `${watching} being watched now` : mine.cameras.length ? 'Nobody watching' : 'None yet'}>
          {live.length} <Small>live</Small>
        </Tile>
        <Tile to={paths.workers(slug)} label="Workers" foot={running.length ? <span className="font-mono">{running.map((w) => w.name).join(' · ')}</span> : 'None yet'}>
          {running.length} <Small>running</Small>
        </Tile>
        <Tile
          to={paths.whatsapp(slug)}
          label="WhatsApp"
          foot={mine.numbers.length ? `${mine.numbers.length} ${mine.numbers.length === 1 ? 'number' : 'numbers'}` : 'No number yet'}
        >
          {sending.length ? (
            <span className="flex items-center gap-2 text-lg text-success">
              <span aria-hidden="true" className="size-2.5 rounded-full bg-[#12b76a]" />
              Sending
            </span>
          ) : troubled.length ? (
            <span className="text-lg text-warning">Needs attention</span>
          ) : (
            <span className="text-lg text-subtle">Not sending</span>
          )}
        </Tile>
      </section>

      <div className="flex flex-wrap items-start gap-5">
        <Card aria-labelledby="ph-happening" className="min-w-0 flex-[999_1_520px] px-[22px] pt-2 pb-3">
          <div className="flex items-center justify-between pt-3 pb-1.5">
            <h2 id="ph-happening" className="m-0 text-base font-extrabold text-heading">
              What&apos;s happening
            </h2>
            <Link to={paths.logs(slug)} className="text-[13px] font-bold no-underline">
              Logs
            </Link>
          </div>
          {happenings.length === 0 ? (
            <p className="m-0 py-3 text-[13px] text-subtle">Quiet so far. Deploys, devices and messages show up here.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {happenings.map((h, i) => (
                <li key={i} className="border-b border-divider last:border-b-0">
                  <Link to={h.to ?? paths.project(slug)} className="flex items-start gap-3.5 py-3 text-foreground no-underline hover:text-ink">
                    <span className="min-w-[64px] pt-0.5 font-mono text-xs text-muted-foreground">{formatWhen(h.at)}</span>
                    <span
                      aria-hidden="true"
                      className="mt-[5px] size-2.5 shrink-0 rounded-full"
                      style={{ background: h.tone === 'project' ? color : toneColor[h.tone] }}
                    />
                    <span className="flex min-w-0 flex-col gap-0.5 text-sm text-heading">
                      <span>{h.text}</span>
                      {h.sub ? <span className="truncate font-mono text-xs text-subtle">{h.sub}</span> : null}
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card aria-labelledby="ph-needs" className="flex flex-[1_1_320px] flex-col gap-3.5 px-[22px] py-5">
          <h2 id="ph-needs" className="m-0 text-base font-extrabold text-heading">
            Needs you
          </h2>
          {needs.length === 0 ? (
            <p className="m-0 text-[13px] text-subtle">Nothing right now.</p>
          ) : (
            needs.map((n) => (
              <div
                key={n.key}
                className={cn(
                  'flex flex-wrap items-center justify-between gap-3',
                  n.urgent && 'rounded-xl border border-warning-border bg-warning-bg p-3.5',
                )}
              >
                <span className="flex min-w-0 flex-[1_1_180px] flex-col gap-0.5">
                  <span className={cn('text-sm font-bold', n.urgent ? 'text-warning-ink' : 'text-heading')}>{n.text}</span>
                  {n.sub ? <span className={cn('text-[13px]', n.urgent ? 'text-warning-ink' : 'text-muted-foreground')}>{n.sub}</span> : null}
                </span>
                <Link to={n.to} className="text-[13px] font-bold no-underline">
                  {n.action}
                </Link>
              </div>
            ))
          )}
        </Card>
      </div>
    </>
  )
}
