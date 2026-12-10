import { CheckIcon, LayoutGridIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { type ReactElement, useMemo, useState } from 'react'
import { Link, useLocation } from 'react-router'

import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { Project } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import { useMe, useOrgs, useProjects, useSuperAdmin } from '@/lib/queries'
import { cn } from '@/lib/utils'

export function ProjectDot({
  slug,
  color,
  size = 34,
  square = false,
}: {
  slug: string
  color?: string | null
  size?: number
  /** A tile with soft corners, as in menus, instead of a disc. */
  square?: boolean
}) {
  const label = slug.length > 2 ? slug.slice(0, 2) : slug
  return (
    <span
      aria-hidden="true"
      className={cn('flex shrink-0 items-center justify-center font-semibold text-white uppercase', !square && 'rounded-full')}
      style={{
        background: projectColor(slug, color),
        width: size,
        height: size,
        fontSize: size * (square ? 0.46 : 0.34),
        borderRadius: square ? Math.round(size * 0.28) : undefined,
      }}
    >
      {label}
    </span>
  )
}

/**
 * Where a project's link should go when switching to it: the same page in the other project
 * (its group and page, never a detail that only exists in this one), else its home.
 */
function switchTarget(pathname: string, slug: string) {
  // Detail pages (a device, a deploy…) sit below a page: keep the group and page only.
  const keep = (pathname.match(/^\/p\/[^/]+(\/.*)?$/)?.[1] ?? '').split('/').filter(Boolean).slice(0, 2)
  return keep.length ? `${paths.project(slug)}/${keep.join('/')}` : paths.project(slug)
}

/** `Staging` for `staging`. */
export function envName(e: string) {
  return e.charAt(0).toUpperCase() + e.slice(1)
}

/** A few letters for the rail: Prod, Stg, Dev, Prev, or the name's first four. */
export function envShort(e: string) {
  const known: Record<string, string> = { production: 'Prod', staging: 'Stg', development: 'Dev', preview: 'Prev', testing: 'Test' }
  return known[e] ?? envName(e).slice(0, 4)
}

/**
 * Which project (or Floor itself) you're in, and a list to switch. `project` is the project
 * itself, not an environment of it; `trigger` is the button that opens the list.
 */
export function ScopeSwitcher({
  project,
  trigger,
  side = 'bottom',
}: {
  project?: Project
  trigger: ReactElement
  side?: 'bottom' | 'right'
}) {
  const projects = useProjects()
  const { pathname } = useLocation()
  const [open, setOpen] = useState(false)
  const [q, setQ] = useState('')
  const list = useMemo(() => {
    const query = q.trim().toLowerCase()
    return (projects.data ?? []).filter(
      (p) => !p.parent && (!query || p.name.toLowerCase().includes(query) || p.slug.includes(query)),
    )
  }, [projects.data, q])
  // Projects by team: names from the team list (super admins) or your own team, else the slug.
  const superAdmin = useSuperAdmin() === true
  const orgs = useOrgs(superAdmin)
  const me = useMe()
  const teams = useMemo(() => {
    const names = new Map<string, string>()
    for (const o of orgs.data ?? []) names.set(o.slug, o.name)
    const mine = me.data?.kind === 'user' ? me.data.user.org : null
    if (mine) names.set(mine.slug, mine.name)
    const by = new Map<string, Project[]>()
    for (const p of list) {
      const key = p.org ?? ''
      by.set(key, [...(by.get(key) ?? []), p])
    }
    return [...by.entries()]
      .map(([slug, items]) => ({ slug, name: slug ? (names.get(slug) ?? slug) : 'Floor', items }))
      .sort((a, b) => (a.slug === mine?.slug ? -1 : b.slug === mine?.slug ? 1 : a.name.localeCompare(b.name)))
  }, [list, orgs.data, me.data])

  const row =
    'flex h-8 items-center gap-2.5 rounded-[7px] px-2 text-[13.5px] text-foreground no-underline transition-colors hover:bg-active hover:text-ink'
  return (
    <Popover
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        if (!o) setQ('')
      }}
    >
      <PopoverTrigger render={trigger} />
      <PopoverContent
        align="start"
        side={side}
        sideOffset={side === 'right' ? 16 : 6}
        collisionPadding={12}
        className="flex w-[264px] max-w-[calc(100vw-24px)] flex-col gap-px bg-popover p-1.5"
      >
        <label className="-mx-1.5 -mt-1.5 mb-1 flex h-9 items-center gap-2 border-b border-divider px-3.5 text-faint">
          <SearchIcon className="size-3.5" aria-hidden="true" />
          <span className="sr-only">Find a project</span>
          <input
            type="search"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Find a project…"
            className="min-w-0 flex-1 border-0 bg-transparent text-[13px] text-ink outline-none placeholder:text-faint"
          />
        </label>
        {projects.isPending ? <p className="m-0 px-2 py-1.5 text-[13px] text-muted-foreground">Loading projects…</p> : null}
        {!projects.isPending && list.length === 0 ? (
          <p className="m-0 px-2 py-1.5 text-[13px] text-muted-foreground">{q ? 'No project matches.' : 'No projects yet.'}</p>
        ) : null}
        <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[50vh]">
          <div className="flex flex-col gap-px">
            {teams.map((t) => (
              <div key={t.slug || 'none'} role="group" aria-label={t.name} className="flex flex-col gap-px">
                {teams.length > 1 || t.slug ? (
                  <span className="mt-0.5 flex h-[26px] items-center gap-2 px-2 text-[11.5px] font-medium text-faint">
                    <span aria-hidden="true" className="flex size-3.5 items-center justify-center rounded-[4px] bg-active text-[7px] font-semibold text-muted-foreground uppercase">
                      {t.name.slice(0, 2)}
                    </span>
                    <span className="truncate">{t.name}</span>
                    <span className="ml-auto tabular-nums">{t.items.length}</span>
                  </span>
                ) : null}
                {t.items.map((p) => {
                  const here = p.slug === project?.slug
                  return (
                    <Link
                      key={p.slug}
                      to={switchTarget(pathname, p.slug)}
                      onClick={() => setOpen(false)}
                      aria-current={here ? 'true' : undefined}
                      className={cn(row, here && 'bg-active text-ink')}
                    >
                      <ProjectDot slug={p.slug} color={p.color} size={18} square />
                      <span className="truncate">{p.name}</span>
                      <span className="truncate text-[12px] text-faint">{p.hostnames[0] ?? p.slug}</span>
                      {here ? <CheckIcon className="ml-auto size-3.5 shrink-0 text-brand" aria-hidden="true" /> : null}
                    </Link>
                  )
                })}
              </div>
            ))}
          </div>
        </ScrollArea>
        <span aria-hidden="true" className="mx-0.5 my-1 h-px bg-divider" />
        <Link to={paths.home} onClick={() => setOpen(false)} className={cn(row, !project && 'bg-active text-ink')}>
          <LayoutGridIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
          All projects
          <span className="ml-auto flex gap-[3px]" aria-hidden="true">
            <kbd className="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[5px] border border-border bg-active px-1 font-sans text-[11px] font-medium text-subtle">G</kbd>
            <kbd className="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[5px] border border-border bg-active px-1 font-sans text-[11px] font-medium text-subtle">F</kbd>
          </span>
        </Link>
        <Link to={paths.newProject} onClick={() => setOpen(false)} className={row}>
          <PlusIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
          New project
        </Link>
      </PopoverContent>
    </Popover>
  )
}

/** The dot for an environment: green for production, amber for any other. */
export function envDot(environment: string) {
  return environment === 'production' ? 'var(--success)' : 'var(--warning)'
}

/**
 * Production or one of the project's environments, and a list to switch. `trigger` is the
 * button that opens the list.
 */
export function EnvSwitcher({
  project,
  root,
  environments,
  trigger,
  side = 'bottom',
}: {
  project: Project
  root: Project
  environments: Project[]
  trigger: ReactElement
  side?: 'bottom' | 'right'
}) {
  const { pathname } = useLocation()
  const [open, setOpen] = useState(false)
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={trigger} />
      <PopoverContent
        align="start"
        side={side}
        sideOffset={side === 'right' ? 16 : 8}
        collisionPadding={12}
        className="flex w-[380px] max-w-[calc(100vw-24px)] flex-col gap-0.5 bg-card p-2.5"
      >
        <span className="px-3 pt-1.5 pb-1 text-[12px] font-medium tracking-[0.06em] text-muted-foreground uppercase">{root.name}</span>
        {environments.map((e) => {
          const on = e.slug === project.slug
          const isProd = e.environment === 'production'
          return (
            <Link
              key={e.slug}
              to={switchTarget(pathname, e.slug)}
              onClick={() => setOpen(false)}
              aria-current={on ? 'true' : undefined}
              className={cn(
                'flex min-h-14 items-center gap-3 rounded-xl px-3 py-2 text-heading no-underline hover:bg-muted',
                on && (isProd ? 'bg-accent' : 'bg-warning-bg'),
              )}
            >
              <span aria-hidden="true" className="size-2.5 shrink-0 rounded-full" style={{ background: envDot(e.environment) }} />
              <span className="flex min-w-0 flex-1 flex-col gap-px">
                <span className="text-[15px] font-medium">{envName(e.environment)}</span>
                <span className="truncate text-[13px] text-subtle">{e.hostnames[0] ?? e.slug}</span>
              </span>
              {on ? <CheckIcon className={cn('size-4', isProd ? 'text-brand' : 'text-warning')} aria-hidden="true" /> : null}
            </Link>
          )
        })}
        <Link
          to={paths.environments(root.slug)}
          onClick={() => setOpen(false)}
          className="mt-1 flex min-h-12 items-center gap-3 rounded-xl border-t border-divider px-3 text-[15px] font-medium text-brand no-underline hover:bg-muted"
        >
          <PlusIcon className="size-[18px]" aria-hidden="true" />
          Add an environment
        </Link>
      </PopoverContent>
    </Popover>
  )
}
