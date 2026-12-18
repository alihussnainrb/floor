import { PlusIcon } from 'lucide-react'
import { envName } from '@/components/layout/ScopeSwitcher'
import type * as React from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { errorMessage, type PromData } from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAlerts,
  useBackups,
  useDeployments,
  useDevices,
  useMetricInstant,
  useProjects,
  useReady,
  useRepos,
  useSettings,
} from '@/lib/queries'
import { formatBytes, formatWhen } from '@/lib/utils'

function scalar(data: PromData | undefined) {
  const v = data?.result[0]?.value?.[1]
  return v === undefined ? null : Number(v)
}

const DISKS = 'fstype!~"tmpfs|overlay|squashfs|devtmpfs",mountpoint="/"'

function Vital({ label, value, note, bar, warn }: { label: string; value: React.ReactNode; note?: React.ReactNode; bar?: number | null; warn?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <span className="text-[14px] font-medium text-[#9aa6b0]">{label}</span>
      <span className={warn ? 'text-xl font-medium text-[#fec84b]' : 'text-xl font-medium text-white'}>{value}</span>
      {bar != null ? (
        <span className="flex h-1.5 overflow-hidden rounded-full bg-navy">
          <span style={{ width: `${Math.min(100, Math.max(2, bar))}%`, background: bar > 80 ? 'var(--warning)' : 'var(--brand)' }} />
        </span>
      ) : null}
      {note ? <span className="text-[14px] text-[#9aa6b0]">{note}</span> : null}
    </div>
  )
}

/** The server at a glance: memory, disk, floord, backups, and every service. */
function ServerPanel() {
  const ready = useReady()
  const settings = useSettings()
  const backups = useBackups()
  const memTotal = scalar(useMetricInstant('sum(node_memory_MemTotal_bytes)').data)
  const memAvail = scalar(useMetricInstant('sum(node_memory_MemAvailable_bytes)').data)
  const diskSize = scalar(useMetricInstant(`sum(node_filesystem_size_bytes{${DISKS}})`).data)
  const diskFree = scalar(useMetricInstant(`sum(node_filesystem_avail_bytes{${DISKS}})`).data)
  const memUsed = memTotal !== null && memAvail !== null ? memTotal - memAvail : null
  const diskUsed = diskSize !== null && diskFree !== null ? diskSize - diskFree : null
  const checks = ready.data?.checks ?? []
  // A readiness check and a service can be the same thing (Postgres): show it once.
  const services = (settings.data?.services ?? []).filter((s) => !checks.some((c) => c.name.toLowerCase() === s.name.toLowerCase()))
  const b = backups.data
  const latest = b?.backups.reduce<string | null>((at, x) => (!at || x.finished_at > at ? x.finished_at : at), null) ?? null
  const local = !!b?.repository && !/^(s3|r2|gcs|azure):|https?:/i.test(b.repository)

  return (
    <section aria-label="The server now" className="flex flex-col gap-[18px] rounded-xl bg-navy p-[22px]">
      <div className="grid grid-cols-[repeat(auto-fit,minmax(190px,1fr))] gap-5">
        <Vital
          label="Memory"
          value={memUsed !== null && memTotal ? `${formatBytes(memUsed)} of ${formatBytes(memTotal)}` : '—'}
          bar={memUsed !== null && memTotal ? (100 * memUsed) / memTotal : null}
          note={memUsed === null ? 'No machine numbers yet' : undefined}
        />
        <Vital
          label="Disk"
          value={diskUsed !== null && diskSize ? `${formatBytes(diskUsed)} of ${formatBytes(diskSize)}` : '—'}
          bar={diskUsed !== null && diskSize ? (100 * diskUsed) / diskSize : null}
        />
        <Vital
          label="floord"
          value={ready.error ? "Can't be reached" : ready.data ? (ready.data.status === 'ok' ? 'Running' : 'Something is down') : '…'}
          warn={!!ready.error || ready.data?.status === 'degraded'}
          note={settings.data ? `${settings.data.version} · up since ${formatWhen(settings.data.started_at)}` : undefined}
        />
        <Vital
          label="Backups"
          value={!b ? '…' : !b.configured ? 'Off' : latest ? `Last ${formatWhen(latest)}` : 'None yet'}
          warn={!!b && (!b.configured || !latest || local)}
          note={
            !b?.configured
              ? 'Set them up to keep a copy of every database'
              : local
                ? 'On this server only; add R2 to keep a copy away'
                : b.repository
          }
        />
      </div>
      <ul className="m-0 flex list-none flex-wrap gap-2 p-0">
        {checks.map((c) => (
          <li
            key={c.name}
            className="inline-flex h-[30px] items-center gap-2 rounded-full bg-navy px-3 text-[14px] text-[#e4e8e4] capitalize"
            title={c.detail ?? undefined}
          >
            <span aria-hidden="true" className="size-2 rounded-full" style={{ background: c.ok ? 'var(--success)' : 'var(--destructive)' }} />
            {c.name}
            <span className="sr-only">{c.ok ? ': working' : ': down'}</span>
          </li>
        ))}
        {services.map((s) => (
          <li
            key={s.name}
            className="inline-flex h-[30px] items-center gap-2 rounded-full bg-navy px-3 text-[14px] text-[#e4e8e4]"
            title={s.detail ?? undefined}
          >
            <span
              aria-hidden="true"
              className="size-2 rounded-full"
              style={{ background: s.status === 'ok' ? 'var(--success)' : s.status === 'off' ? 'var(--faint)' : s.status === 'degraded' ? 'var(--warning)' : 'var(--destructive)' }}
            />
            {s.name}
            <span className="sr-only">: {s.status}</span>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** Every project, with its live state, a line each. */
function ProjectsCard() {
  const projects = useProjects()
  const devices = useDevices()
  const deploys = useDeployments()
  const repos = useRepos()
  const alerts = useAlerts()
  const all = projects.data ?? []
  const list = all.filter((p) => !p.parent)

  return (
    <Card aria-labelledby="fh-projects" className="min-w-0 flex-[999_1_560px] overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
        <h2 id="fh-projects" className="m-0 text-base font-medium text-heading">
          Projects on this Floor
        </h2>
        <Button size="sm" asChild>
          <Link to={paths.newProject} className="no-underline">
            <PlusIcon className="size-4" aria-hidden="true" />
            New project
          </Link>
        </Button>
      </div>
      {projects.error ? (
        <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(projects.error)}</p>
      ) : projects.isPending ? (
        <p className="m-0 px-5 pb-5 text-muted-foreground">Loading projects…</p>
      ) : list.length === 0 ? (
        <div className="flex flex-col items-start gap-3 px-5 pb-5">
          <p className="m-0 text-subtle">No projects yet. Each product gets one.</p>
          <Button variant="secondary" size="sm" asChild>
            <Link to={paths.newProject}>Make the first one</Link>
          </Button>
        </div>
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {list.map((p) => {
            const devs = (devices.data ?? []).filter((d) => d.project === p.slug)
            const active = devs.filter((d) => d.status === 'active')
            const online = active.filter((d) => d.online).length
            const waiting = devs.filter((d) => d.status === 'pending').length
            const firing = (alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === p.slug).length
            const last = (deploys.data ?? []).find((d) => d.project === p.slug && d.environment === 'production')
            const repo = (repos.data ?? []).find((r) => r.project === p.slug)
            const needs = waiting + firing
            return (
              <li key={p.id} className="border-t border-divider">
                <Link
                  to={paths.project(p.slug)}
                  className="flex flex-wrap items-center gap-x-[18px] gap-y-2 px-5 py-4 text-foreground no-underline hover:bg-background"
                >
                  <ProjectDot slug={p.slug} color={p.color} size={36} />
                  <span className="flex min-w-0 flex-[2_1_200px] flex-col gap-0.5">
                    <span className="text-[15px] font-medium text-ink">{p.name}</span>
                    <span className="truncate text-[14px] text-subtle">{repo?.repository ?? p.hostnames[0] ?? 'No repository linked'}</span>
                    {all.some((e) => e.parent === p.slug) ? (
                      <span className="flex flex-wrap gap-1 pt-0.5">
                        {all
                          .filter((e) => e.parent === p.slug)
                          .map((e) => (
                            <span key={e.slug} className="rounded-full bg-warning-bg px-2 text-[12px] font-medium text-warning-ink">
                              {envName(e.environment)}
                            </span>
                          ))}
                      </span>
                    ) : null}
                  </span>
                  <span className="flex-[1_1_150px] text-[14px] text-heading">
                    {active.length ? (
                      <>
                        <b>
                          {online} of {active.length + waiting}
                        </b>{' '}
                        devices online
                      </>
                    ) : (
                      'No devices yet'
                    )}
                  </span>
                  <span className="flex-[1_1_130px] text-[14px] text-subtle">
                    {!last
                      ? 'No deploys'
                      : last.status === 'failed'
                        ? 'Last deploy failed'
                        : last.status === 'ready'
                          ? `Deployed ${formatWhen(last.ready_at ?? last.created_at)}`
                          : 'Deploying…'}
                  </span>
                  {needs ? <Badge tone="warning">{needs} needs you</Badge> : null}
                </Link>
              </li>
            )
          })}
        </ul>
      )}
    </Card>
  )
}

/** What the server can't do until someone sets it up. */
function SetupCard() {
  const settings = useSettings()
  const off = (settings.data?.services ?? []).filter((s) => s.status === 'off')
  return (
    <Card aria-labelledby="fh-setup" className="flex flex-[1_1_300px] flex-col gap-3.5 px-[22px] py-5">
      <h2 id="fh-setup" className="m-0 text-base font-medium text-heading">
        Still to set up
      </h2>
      {!settings.data ? (
        <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
      ) : off.length === 0 && !settings.data.admin_token_enabled ? (
        <p className="m-0 text-[14px] text-subtle">Nothing. Every service Floor knows about is set up.</p>
      ) : (
        <>
          {settings.data.admin_token_enabled ? (
            <div className="flex items-center justify-between gap-3">
              <span className="flex flex-col gap-0.5">
                <span className="text-[15px] font-medium text-heading">The admin token still works</span>
                <span className="text-[14px] text-muted-foreground">Turn it off once operators sign in</span>
              </span>
              <Link to={paths.settings} className="text-[14px] font-medium no-underline">
                Look
              </Link>
            </div>
          ) : null}
          {off.map((s) => (
            <div key={s.name} className="flex items-center justify-between gap-3">
              <span className="flex flex-col gap-0.5">
                <span className="text-[15px] font-medium text-heading">{s.name}</span>
                {s.detail ? <span className="text-[14px] text-muted-foreground">{s.detail}</span> : null}
              </span>
              <Link to={paths.settings} className="text-[14px] font-medium no-underline">
                Set up
              </Link>
            </div>
          ))}
        </>
      )}
    </Card>
  )
}

/** Floor itself: the server, the projects on it, and what's left to set up. */
export function FloorHome() {
  const ready = useReady()
  const settings = useSettings()
  const failing = ready.data?.checks?.filter((c) => !c.ok) ?? []
  return (
    <>
      <PageHeader
        title="Admin"
        description={settings.data ? `${settings.data.public_url.replace(/^https?:\/\//, '')} · ${settings.data.host} · ${settings.data.version}` : undefined}
      />
      {failing.length > 0 ? (
        <Alert tone="danger">
          <p className="m-0">
            <strong className="font-medium">{failing.map((c) => c.name).join(', ')} unavailable.</strong>{' '}
            {failing[0].detail ?? 'floord reports this as down.'} Projects and secrets can&apos;t change until it&apos;s back.
          </p>
        </Alert>
      ) : null}
      <ServerPanel />
      <div className="flex flex-wrap items-start gap-5">
        <ProjectsCard />
        <SetupCard />
      </div>
    </>
  )
}
