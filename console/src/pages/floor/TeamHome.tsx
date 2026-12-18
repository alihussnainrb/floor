import { PlusIcon, RocketIcon, SearchIcon } from 'lucide-react'
import { envName } from '@/components/layout/ScopeSwitcher'
import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'

import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { type Project, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAlerts, useDeployments, useDevices, useMe, useOrgs, useProjects, useSuperAdmin } from '@/lib/queries'
import { cn, formatWhen, initials } from '@/lib/utils'

/** A strip of the fleet: a segment per device (up to 18), online, waiting, then offline. */
function Strip({ online, waiting, offline }: { online: number; waiting: number; offline: number }) {
  const total = online + waiting + offline
  if (!total) return <span aria-hidden="true" className="flex h-2 rounded-[2px] bg-[color-mix(in_oklab,var(--ink)_6%,transparent)]" />
  const cells = Math.min(total, 18)
  const share = (n: number) => (n === 0 ? 0 : Math.max(1, Math.round((n / total) * cells)))
  const w = share(waiting)
  const o = share(offline)
  const segs = [
    ...Array.from({ length: Math.max(0, cells - w - o) }, () => 'bg-[color-mix(in_oklab,var(--success)_62%,transparent)]'),
    ...Array.from({ length: w }, () => 'bg-[color-mix(in_oklab,var(--warning)_70%,transparent)]'),
    ...Array.from({ length: o }, () => 'bg-[color-mix(in_oklab,var(--ink)_14%,transparent)]'),
  ]
  return (
    <span aria-hidden="true" className="flex gap-[2px]">
      {segs.map((c, i) => (
        <span key={i} className={cn('h-2 flex-1 rounded-[2px]', c)} />
      ))}
    </span>
  )
}

/** One project as a card: its fleet, its last deploy, and what needs someone. */
function ProjectCard({ p, environments }: { p: Project; environments: Project[] }) {
  const devices = useDevices(true, p.slug)
  const deploys = useDeployments(true, p.slug)
  const alerts = useAlerts(true, p.slug)
  const mine = (devices.data ?? []).filter((d) => d.project === p.slug && d.status !== 'revoked')
  const online = mine.filter((d) => d.status === 'active' && d.online).length
  const waiting = mine.filter((d) => d.status === 'pending').length
  const offline = mine.filter((d) => d.status === 'active' && !d.online).length
  const firing = (alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === p.slug)
  const last = (deploys.data ?? []).find((d) => d.project === p.slug && d.environment === 'production')
  const need = waiting
    ? { text: `${waiting} waiting to join`, dot: 'var(--warning)', to: `${paths.devices(p.slug)}?status=pending` }
    : firing.length
      ? { text: firing.length === 1 ? (firing[0].summary || firing[0].rule) : `${firing.length} alerts going off`, dot: 'var(--destructive)', to: paths.alerts(p.slug) }
      : null
  return (
    <div className="relative flex flex-col gap-3.5 rounded-xl border border-border bg-[color-mix(in_oklab,var(--ink)_1.5%,transparent)] p-4 transition-colors hover:border-[color-mix(in_oklab,var(--ink)_14%,transparent)]">
      <div className="flex items-center gap-3">
        <ProjectDot slug={p.slug} color={p.color} size={32} square />
        <div className="flex min-w-0 flex-1 flex-col">
          <Link to={paths.project(p.slug)} className="truncate text-[14px] font-medium text-ink no-underline after:absolute after:inset-0 after:rounded-xl">
            {p.name}
          </Link>
          <span className="truncate text-[12px] text-faint">{p.hostnames[0] ?? p.slug}</span>
        </div>
        <span className="ml-auto flex shrink-0 gap-1 whitespace-nowrap">
          {[p, ...environments].map((e) => (
            <span key={e.slug} className="flex h-[22px] items-center gap-1.5 rounded-full border border-border px-2 text-[11.5px] text-subtle">
              <span aria-hidden="true" className={cn('size-1.5 rounded-full', e.environment === 'production' ? 'bg-success' : 'bg-warning')} />
              {envName(e.environment)}
            </span>
          ))}
        </span>
      </div>
      <div className="flex flex-col gap-2">
        <span className="flex items-baseline gap-1.5">
          <span className="text-[18px] font-semibold tracking-[-0.02em] text-ink tabular-nums">{online.toLocaleString()}</span>
          <span className="text-faint tabular-nums">
            {mine.length ? `of ${mine.length.toLocaleString()} devices online` : devices.isPending ? 'devices…' : 'devices yet'}
          </span>
        </span>
        <Strip online={online} waiting={waiting} offline={offline} />
      </div>
      <div className="flex min-w-0 items-center gap-2 text-[12.5px] text-muted-foreground">
        <RocketIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" />
        {last ? (
          <>
            <span className="font-mono text-[11.5px] text-subtle">{last.commit.slice(0, 7)}</span>
            <span className="min-w-0 flex-1 truncate text-foreground">{last.message || 'Deploy'}</span>
            <span className="shrink-0 text-faint">{last.status === 'failed' ? 'failed' : formatWhen(last.ready_at ?? last.created_at)}</span>
          </>
        ) : (
          <span className="text-faint">No deploys yet</span>
        )}
      </div>
      {need ? (
        <Link
          to={need.to}
          className="relative z-10 flex h-7 items-center gap-2 rounded-lg border border-border bg-[color-mix(in_oklab,var(--ink)_3%,transparent)] px-2.5 text-[12px] text-foreground no-underline hover:text-ink"
        >
          <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full" style={{ background: need.dot }} />
          <span className="truncate">{need.text}</span>
          <span className="ml-auto text-faint">Open</span>
        </Link>
      ) : (
        <span className="flex h-7 items-center text-[12px] text-faint">Nothing needs you</span>
      )}
    </div>
  )
}

/** The console's home (round 5D): a team's projects as cards, the teams beside them. */
export function TeamHome() {
  const me = useMe()
  const projects = useProjects()
  const superAdmin = useSuperAdmin() === true
  const orgs = useOrgs(superAdmin)
  const [params, setParams] = useSearchParams()
  const [q, setQ] = useState('')
  const user = me.data?.kind === 'user' ? me.data.user : null
  const team = params.get('team')
  const all = projects.data ?? []
  const roots = all.filter((p) => !p.parent)
  const query = q.trim().toLowerCase()
  const list = roots.filter(
    (p) => (!team || p.org === team) && (!query || p.name.toLowerCase().includes(query) || p.slug.includes(query)),
  )
  const teams = superAdmin
    ? (orgs.data ?? []).map((o) => ({ slug: o.slug, name: o.name, n: roots.filter((p) => p.org === o.slug).length }))
    : user?.org
      ? [{ slug: user.org.slug, name: user.org.name, n: roots.filter((p) => p.org === user.org?.slug).length }]
      : []
  const teamName = team ? (teams.find((t) => t.slug === team)?.name ?? team) : null
  const title = teamName ?? (user && !user.operator && user.customer ? (user.org?.name ?? 'Your team') : 'All projects')

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="m-0 text-[24px] font-semibold tracking-[-0.022em] text-ink">{title}</h1>
        <span className="text-faint tabular-nums">{list.length}</span>
        <span className="flex-1" />
        <label className="flex h-8 w-[260px] items-center gap-2 rounded-lg border border-border bg-[color-mix(in_oklab,var(--ink)_2%,transparent)] px-2.5 text-faint">
          <SearchIcon className="size-3.5 shrink-0" aria-hidden="true" />
          <span className="sr-only">Search projects</span>
          <input
            type="search"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search projects…"
            className="min-w-0 flex-1 border-0 bg-transparent text-[13px] text-ink outline-none placeholder:text-faint"
          />
        </label>
        <Button asChild>
          <Link to={paths.newProject} className="no-underline">
            <PlusIcon className="size-4" aria-hidden="true" />
            New project
          </Link>
        </Button>
      </div>

      <div className="grid items-start gap-5 xl:grid-cols-[minmax(0,1fr)_280px]">
        <div className="flex min-w-0 flex-col gap-3">
          {projects.error ? (
            <p className="m-0 text-destructive">{errorMessage(projects.error)}</p>
          ) : projects.isPending ? (
            <p className="m-0 text-muted-foreground">Loading projects…</p>
          ) : list.length === 0 ? (
            <div className="flex flex-col items-start gap-3 rounded-xl border border-dashed border-border p-6">
              <p className="m-0 text-subtle">{query || team ? 'No project matches.' : 'No projects yet. Each product gets one.'}</p>
              <Button variant="secondary" size="sm" asChild>
                <Link to={paths.newProject}>Make one</Link>
              </Button>
            </div>
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(min(340px,100%),1fr))] gap-3">
              {list.map((p) => (
                <ProjectCard key={p.id} p={p} environments={all.filter((e) => e.parent === p.slug)} />
              ))}
            </div>
          )}
        </div>
        {teams.length ? (
          <aside aria-labelledby="th-teams" className="flex flex-col rounded-xl border border-border px-4 pt-3 pb-1.5">
            <h2 id="th-teams" className="m-0 mb-1 text-[13.5px] font-medium text-ink">
              Teams
            </h2>
            <button
              type="button"
              onClick={() => setParams({})}
              className={cn(
                'flex h-9 cursor-pointer items-center gap-2.5 border-0 border-b border-divider bg-transparent p-0 text-left text-[13px] text-foreground hover:text-ink',
                !team && 'font-medium text-ink',
              )}
            >
              All teams
              <span className="ml-auto text-[12px] text-faint tabular-nums">{roots.length}</span>
            </button>
            {teams.map((t) => (
              <button
                key={t.slug}
                type="button"
                onClick={() => setParams({ team: t.slug })}
                className={cn(
                  'flex h-9 cursor-pointer items-center gap-2.5 border-0 border-b border-divider bg-transparent p-0 text-left text-[13px] text-foreground last:border-b-0 hover:text-ink',
                  team === t.slug && 'font-medium text-ink',
                )}
              >
                <span
                  aria-hidden="true"
                  className="flex size-5 shrink-0 items-center justify-center rounded-[6px] bg-gradient-to-br from-[#3d8a55] to-[#2b6a3f] text-[9px] font-semibold text-white uppercase"
                >
                  {initials(t.name).slice(0, 2)}
                </span>
                <span className="truncate">{t.name}</span>
                <span className="ml-auto text-[12px] text-faint tabular-nums">{t.n}</span>
              </button>
            ))}
          </aside>
        ) : null}
      </div>
    </>
  )
}
