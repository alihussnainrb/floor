import { BoxIcon, PlusIcon, RocketIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useSearchParams } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { ProjectDot, envName } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { Skeleton } from '@/components/ui/skeleton'
import { type Project, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAlerts, useDeployments, useDevices, useMe, useOrgs, useProjects, useSuperAdmin } from '@/lib/queries'
import { cn, formatWhen, initials, plural } from '@/lib/utils'

const GRID = 'grid grid-cols-[repeat(auto-fill,minmax(min(340px,100%),1fr))] gap-3'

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
        <span className="flex h-[27px] items-baseline gap-1.5 text-faint tabular-nums">
          {mine.length ? (
            <>
              <span className="text-[18px] font-semibold tracking-[-0.02em] text-ink">{online.toLocaleString()}</span>
              of {plural(mine.length, 'device')} online
            </>
          ) : devices.isPending ? (
            <Skeleton className="my-auto h-4 w-32" />
          ) : (
            <span className="my-auto">No devices yet</span>
          )}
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

/** A card's shape while the projects load. */
function CardSkeleton() {
  return (
    <div aria-hidden="true" className="flex flex-col gap-4 rounded-xl border border-border p-4">
      <div className="flex items-center gap-3">
        <Skeleton className="size-8 rounded-[9px]" />
        <div className="flex flex-1 flex-col gap-2">
          <Skeleton className="h-3.5 w-32" />
          <Skeleton className="h-3 w-24" />
        </div>
      </div>
      <Skeleton className="h-5 w-40" />
      <Skeleton className="h-2 w-full" />
      <Skeleton className="h-3.5 w-3/4" />
      <Skeleton className="h-3 w-28" />
    </div>
  )
}

/** One team in the filter, with how many projects it has. */
function TeamRow({ on, onClick, n, children }: { on: boolean; onClick: () => void; n: number; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={cn(
        '-mx-2 flex h-8 cursor-pointer items-center gap-2.5 rounded-lg border-0 bg-transparent px-2 text-left text-[13.5px] hover:bg-active',
        on ? 'bg-active font-medium text-ink' : 'text-foreground',
      )}
    >
      {children}
      <span className="ml-auto text-[12.5px] font-normal text-faint tabular-nums">{n}</span>
    </button>
  )
}

/** The console's home: a team's projects as cards. A super admin, who sees every team's, filters them by team beside. */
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
  const list = roots.filter((p) => (!team || p.org === team) && (!query || p.name.toLowerCase().includes(query) || p.slug.includes(query)))
  const teams = superAdmin ? (orgs.data ?? []).map((o) => ({ slug: o.slug, name: o.name, n: roots.filter((p) => p.org === o.slug).length })) : []
  const teamName = team ? (teams.find((t) => t.slug === team)?.name ?? team) : null
  const title = teamName ?? (user && !user.operator && user.customer ? (user.org?.name ?? 'Your team') : 'All projects')
  // A search and a list of teams are for finding one among many.
  const many = roots.length > 3 || q !== ''

  return (
    <>
      <PageHeader
        title={title}
        description={projects.data ? (roots.length ? plural(team ? list.length : roots.length, 'project') : undefined) : 'Loading projects…'}
        actions={
          <Button asChild>
            <Link to={paths.newProject} className="no-underline">
              <PlusIcon className="size-4" aria-hidden="true" />
              New project
            </Link>
          </Button>
        }
      />

      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-4">
          {many ? <SearchInput aria-label="Search projects" placeholder="Search projects…" value={q} onChange={(e) => setQ(e.target.value)} className="flex-none sm:w-[320px]" /> : null}
          {projects.error ? (
            <Card className="items-start gap-3 p-6">
              <h2 className="m-0 text-[17px] font-medium text-heading">The projects didn&apos;t load</h2>
              <p className="m-0 text-muted-foreground" role="alert">
                {errorMessage(projects.error)}
              </p>
              <Button variant="secondary" size="sm" onClick={() => void projects.refetch()}>
                Try again
              </Button>
            </Card>
          ) : projects.isPending ? (
            <div role="status" aria-label="Loading projects" className={GRID}>
              <CardSkeleton />
              <CardSkeleton />
              <CardSkeleton />
            </div>
          ) : list.length === 0 ? (
            query || team ? (
              <Card className="items-start gap-3 p-6">
                <p className="m-0 text-muted-foreground">{query ? `No project matches “${q.trim()}”.` : `${teamName} has no projects yet.`}</p>
                {query ? (
                  <Button variant="secondary" size="sm" onClick={() => setQ('')}>
                    Clear the search
                  </Button>
                ) : null}
              </Card>
            ) : (
              <Card className="items-start gap-3 p-6">
                <span className="grid size-10 place-items-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
                  <BoxIcon className="size-5" />
                </span>
                <h2 className="m-0 text-[17px] font-medium text-heading">Make your first project</h2>
                <p className="m-0 max-w-[540px] text-muted-foreground">
                  A project is one product: its devices, database, files, messages and deploys, kept apart from the others.
                </p>
                <Button asChild>
                  <Link to={paths.newProject} className="no-underline">
                    <PlusIcon className="size-4" aria-hidden="true" />
                    New project
                  </Link>
                </Button>
              </Card>
            )
          ) : (
            <div className={GRID}>
              {list.map((p) => (
                <ProjectCard key={p.id} p={p} environments={all.filter((e) => e.parent === p.slug)} />
              ))}
            </div>
          )}
        </div>
        {teams.length > 1 ? (
          <aside aria-label="Teams" className="rail">
            <RailSection title="Teams">
              <div className="flex flex-col gap-0.5">
                <TeamRow on={!team} onClick={() => setParams({})} n={roots.length}>
                  All teams
                </TeamRow>
                {teams.map((t) => (
                  <TeamRow key={t.slug} on={team === t.slug} onClick={() => setParams({ team: t.slug })} n={t.n}>
                    <span
                      aria-hidden="true"
                      className="flex size-5 shrink-0 items-center justify-center rounded-[6px] bg-gradient-to-br from-[#3d8a55] to-[#2b6a3f] text-[9px] font-semibold text-white uppercase"
                    >
                      {initials(t.name).slice(0, 2)}
                    </span>
                    <span className="truncate">{t.name}</span>
                  </TeamRow>
                ))}
              </div>
            </RailSection>
          </aside>
        ) : null}
      </div>
    </>
  )
}
