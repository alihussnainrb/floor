import { CheckIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { Popover } from 'radix-ui'
import { type ReactElement, useMemo, useState } from 'react'
import { Link, useLocation } from 'react-router'

import type { Project } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import { useProjects } from '@/lib/queries'
import { cn } from '@/lib/utils'

export function ProjectDot({ slug, color, size = 34 }: { slug: string; color?: string | null; size?: number }) {
  const label = slug.length > 2 ? slug.slice(0, 2) : slug
  return (
    <span
      aria-hidden="true"
      className="flex shrink-0 items-center justify-center rounded-full font-extrabold text-white uppercase"
      style={{ background: projectColor(slug, color), width: size, height: size, fontSize: size * 0.34 }}
    >
      {label}
    </span>
  )
}

// Floor's mark: an F laid in floor tiles, on a 3×3 grid (design: "F logo › Floor tiles").
const TILES: [number, number, boolean][] = [
  [4, 4, true], [24, 4, true], [44, 4, true],
  [4, 24, true], [24, 24, true], [44, 24, false],
  [4, 44, true], [24, 44, false], [44, 44, false],
]

/**
 * Floor's mark. `tile` sets it on a navy square, for small sizes and dark-on-light contrast;
 * `white` draws it in white, on a coloured fill.
 */
export function FloorMark({ size = 34, tile = false, white = false }: { size?: number; tile?: boolean; white?: boolean }) {
  const fill = white ? '#ffffff' : tile ? '#1aa8c6' : '#0e92ae'
  const empty = white ? 'rgba(255,255,255,0.28)' : tile ? 'rgba(255,255,255,0.1)' : 'rgba(14,146,174,0.14)'
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" className="shrink-0">
      {tile ? <rect width="64" height="64" rx="15" fill="#06121b" /> : null}
      <g transform={tile ? 'translate(12 12) scale(0.625)' : undefined}>
        {TILES.map(([x, y, on]) => (
          <rect key={`${x}-${y}`} x={x} y={y} width="16" height="16" rx="4" fill={on ? fill : empty} />
        ))}
      </g>
    </svg>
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

  return (
    <Popover.Root
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        if (!o) setQ('')
      }}
    >
      <Popover.Trigger asChild>{trigger}</Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          align="start"
          side={side}
          sideOffset={side === 'right' ? 16 : 8}
          collisionPadding={12}
          className="z-[60] flex w-[360px] max-w-[calc(100vw-24px)] flex-col gap-0.5 rounded-[18px] border border-border bg-white p-2.5 shadow-xl data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95"
        >
          <label className="mb-1 flex h-10 items-center gap-2 border-b border-divider px-2.5 text-muted-foreground">
            <SearchIcon className="size-4" aria-hidden="true" />
            <span className="sr-only">Find a project</span>
            <input
              type="search"
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Find a project…"
              className="min-w-0 flex-1 border-0 bg-transparent text-sm text-heading outline-none"
            />
          </label>
          <Link
            to={paths.home}
            onClick={() => setOpen(false)}
            className={cn(
              'flex min-h-[52px] items-center gap-3 rounded-[10px] px-2.5 py-2 text-heading no-underline hover:bg-muted',
              !project && 'bg-accent',
            )}
          >
            <FloorMark />
            <span className="flex flex-1 flex-col">
              <span className="text-sm font-extrabold">Floor itself</span>
              <span className="text-xs text-muted-foreground">Server, gateway, people, backups</span>
            </span>
            {!project ? <CheckIcon className="size-4 text-primary" aria-hidden="true" /> : null}
          </Link>
          <span aria-hidden="true" className="mx-1 my-1.5 h-px bg-divider" />
          {projects.isPending ? <p className="m-0 px-2.5 py-2 text-sm text-muted-foreground">Loading projects…</p> : null}
          {!projects.isPending && list.length === 0 ? (
            <p className="m-0 px-2.5 py-2 text-sm text-muted-foreground">
              {q ? 'No project matches.' : 'No projects yet.'}
            </p>
          ) : null}
          <div className="flex max-h-[50vh] flex-col gap-0.5 overflow-y-auto">
            {list.map((p) => {
              const here = p.slug === project?.slug
              return (
                <Link
                  key={p.slug}
                  to={switchTarget(pathname, p.slug)}
                  onClick={() => setOpen(false)}
                  aria-current={here ? 'true' : undefined}
                  className={cn(
                    'flex min-h-[52px] items-center gap-3 rounded-[10px] px-2.5 py-2 text-heading no-underline hover:bg-muted',
                    here && 'bg-accent',
                  )}
                >
                  <ProjectDot slug={p.slug} color={p.color} />
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate text-sm font-extrabold">{p.name}</span>
                    <span className="truncate text-xs text-muted-foreground">{p.hostnames[0] ?? p.slug}</span>
                  </span>
                  {here ? <CheckIcon className="size-4 text-primary" aria-hidden="true" /> : null}
                </Link>
              )
            })}
          </div>
          <Link
            to={paths.newProject}
            onClick={() => setOpen(false)}
            className="mt-1 flex min-h-[48px] items-center gap-3 rounded-[10px] px-2.5 text-sm font-extrabold text-primary no-underline hover:bg-muted"
          >
            <span className="flex size-[34px] items-center justify-center rounded-full border border-dashed border-input">
              <PlusIcon className="size-4" aria-hidden="true" />
            </span>
            New project
          </Link>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}

/** The dot for an environment: green for production, amber for any other. */
export function envDot(environment: string) {
  return environment === 'production' ? '#12b76a' : '#f79009'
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
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>{trigger}</Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          align="start"
          side={side}
          sideOffset={side === 'right' ? 16 : 8}
          collisionPadding={12}
          className="z-[60] flex w-[380px] max-w-[calc(100vw-24px)] flex-col gap-0.5 rounded-[18px] border border-border bg-white p-2.5 shadow-xl data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95"
        >
          <span className="px-3 pt-1.5 pb-1 text-[11px] font-extrabold tracking-[0.06em] text-muted-foreground uppercase">{root.name}</span>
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
                  <span className="text-sm font-extrabold">{envName(e.environment)}</span>
                  <span className="truncate text-xs text-subtle">{e.hostnames[0] ?? e.slug}</span>
                </span>
                {on ? <CheckIcon className={cn('size-4', isProd ? 'text-primary' : 'text-warning')} aria-hidden="true" /> : null}
              </Link>
            )
          })}
          <Link
            to={paths.environments(root.slug)}
            onClick={() => setOpen(false)}
            className="mt-1 flex min-h-12 items-center gap-3 rounded-xl border-t border-divider px-3 text-sm font-extrabold text-primary no-underline hover:bg-muted"
          >
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            Add an environment
          </Link>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}
