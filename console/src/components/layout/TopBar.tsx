import { LogOutIcon, MenuIcon, SearchIcon, UserIcon, XIcon } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useRef, useState } from 'react'
import { Link, NavLink, useLocation } from 'react-router'

import { EnvSwitcher, FloorMark, ScopeSwitcher } from '@/components/layout/ScopeSwitcher'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import type { Project } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { FLOOR_COLOR, projectColor } from '@/lib/colors'
import { useMediaQuery } from '@/lib/media'
import { type NavGroup, activeGroup } from '@/lib/nav'
import { paths } from '@/lib/paths'
import { useAlerts, useMe, usePendingDevices } from '@/lib/queries'
import { cn, initials } from '@/lib/utils'

/** Where this console is: from the host name, since a staging Floor looks like production. */
function environmentLabel(): 'Local' | 'Staging' | 'Production' {
  const host = window.location.hostname
  if (host === 'localhost' || host === '127.0.0.1' || host.endsWith('.localhost')) return 'Local'
  if (/(^|[.-])(staging|stage|preview|dev|test|qa)([.-]|$)/.test(host)) return 'Staging'
  return 'Production'
}

/** Counts that need someone, by group: devices waiting to join, alerts going off. */
function useBadges(project?: Project): Record<string, { n: number; label: string } | undefined> {
  const pending = usePendingDevices()
  const alerts = useAlerts()
  const waiting = (pending.data ?? []).filter((d) => !project || d.project === project.slug).length
  const firing = (alerts.data?.active ?? []).filter(
    (a) => a.state === 'firing' && (!project || a.labels.project === project.slug),
  ).length
  return {
    fleet: project && waiting ? { n: waiting, label: `${waiting} waiting to join` } : undefined,
    watch: firing ? { n: firing, label: `${firing} going off` } : undefined,
  }
}

function GroupLink({
  g,
  active,
  badge,
  onNavigate,
  className,
}: {
  g: NavGroup
  active: boolean
  badge?: { n: number; label: string }
  onNavigate?: () => void
  className?: string
}) {
  return (
    <Link
      to={g.items[0].to}
      onClick={onNavigate}
      aria-current={active ? 'page' : undefined}
      className={cn(
        'inline-flex h-9 items-center gap-1.5 rounded-full px-3.5 text-sm font-bold no-underline',
        active ? 'bg-divider text-ink' : 'text-subtle hover:bg-muted hover:text-ink',
        className,
      )}
    >
      {g.label}
      {badge ? (
        <span className="rounded-full bg-warning-bg px-[7px] text-[11px] font-extrabold text-warning-ink">
          {badge.n}
          <span className="sr-only">, {badge.label}</span>
        </span>
      ) : null}
    </Link>
  )
}

function AccountMenu() {
  const { signOut } = useAuth()
  const me = useMe()
  const env = environmentLabel()
  const who =
    me.data?.kind === 'user'
      ? { short: initials(me.data.user.name), name: me.data.user.name, role: 'Platform operator' }
      : me.data?.kind === 'admin_token'
        ? { short: 'AT', name: 'Admin token', role: 'Break-glass access' }
        : { short: '', name: '…', role: '' }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-accent text-xs font-extrabold text-accent-foreground"
        >
          {who.short || <UserIcon className="size-[18px]" aria-hidden="true" />}
          <span className="sr-only">Your account</span>
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent className="min-w-60">
        <div className="flex flex-col gap-0.5 px-2.5 py-2">
          <span className="text-sm font-bold text-heading">{who.name}</span>
          <span className="text-xs text-muted-foreground">
            {who.role}
            {who.role ? ' · ' : ''}
            {env}
          </span>
        </div>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to={paths.tokens} className="no-underline">
            Tokens and AI tools
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={signOut}>
          <LogOutIcon aria-hidden="true" />
          Sign out
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Below lg the groups, and each group's pages, are in a drawer. */
function MenuDrawer({ groups, current, badges }: { groups: NavGroup[]; current?: NavGroup; badges: ReturnType<typeof useBadges> }) {
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  return (
    <DialogPrimitive.Root open={open} onOpenChange={setOpen}>
      <DialogPrimitive.Trigger asChild>
        <button
          ref={button}
          type="button"
          className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-white text-heading"
        >
          <MenuIcon className="size-[18px]" aria-hidden="true" />
          <span className="sr-only">Menu</span>
        </button>
      </DialogPrimitive.Trigger>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-40 bg-navy/45 data-[state=open]:animate-in data-[state=open]:fade-in-0" />
        <DialogPrimitive.Content
          id="main-menu"
          aria-describedby={undefined}
          onCloseAutoFocus={(e) => {
            e.preventDefault()
            button.current?.focus()
          }}
          className="fixed inset-y-0 right-0 z-50 flex w-[300px] max-w-[85vw] flex-col gap-1 overflow-y-auto bg-white p-4 shadow-xl data-[state=open]:animate-in data-[state=open]:slide-in-from-right"
        >
          <div className="flex items-center justify-between pb-2">
            <DialogPrimitive.Title className="m-0 text-base font-extrabold text-ink">Menu</DialogPrimitive.Title>
            <DialogPrimitive.Close className="cursor-pointer rounded-full p-2 text-subtle hover:bg-muted">
              <XIcon className="size-4" aria-hidden="true" />
              <span className="sr-only">Close</span>
            </DialogPrimitive.Close>
          </div>
          <nav aria-label="Sections" className="flex flex-col gap-1">
            {groups.map((g) => (
              <div key={g.id} className="flex flex-col">
                <GroupLink g={g} active={g === current} badge={badges[g.id]} onNavigate={() => setOpen(false)} className="justify-start" />
                {g.items.length > 1 ? (
                  <div className="flex flex-col pl-4">
                    {g.items.map((it) => (
                      <NavLink
                        key={it.to}
                        to={it.to}
                        end={it.end}
                        onClick={() => setOpen(false)}
                        className={({ isActive }) =>
                          cn('rounded-md px-3 py-1.5 text-sm no-underline', isActive ? 'font-bold text-ink' : 'text-subtle')
                        }
                      >
                        {it.label}
                      </NavLink>
                    ))}
                  </div>
                ) : null}
              </div>
            ))}
          </nav>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}

/**
 * The bar across every page: a strip in the project's colour (navy for Floor itself), the F
 * (Floor's home), the switcher, the groups, search and the account.
 */
export function TopBar({
  project,
  root,
  environments = [],
  groups,
  onSearch,
}: {
  project?: Project
  /** The project an environment belongs to (or the project itself). */
  root?: Project
  environments?: Project[]
  groups: NavGroup[]
  onSearch: () => void
}) {
  const { pathname } = useLocation()
  const wide = useMediaQuery('(min-width: 1024px)')
  const current = activeGroup(groups, pathname)
  const badges = useBadges(project)
  const color = project ? projectColor(root?.slug ?? project.slug, root?.color ?? project.color) : FLOOR_COLOR
  // An environment's pages carry its project's colour in stripes: not production.
  const strip = project?.parent ? `repeating-linear-gradient(135deg, ${color} 0 12px, ${color}59 12px 24px)` : color
  return (
    <header className="sticky top-0 z-30 bg-white">
      <div aria-hidden="true" className={project?.parent ? 'h-1.5' : 'h-1'} style={{ background: strip }} />
      {/* One line on a phone: the switcher gives up width, the buttons don't. */}
      <div
        className={cn(
          'flex min-h-16 items-center gap-2 border-b border-border px-3 py-2 sm:gap-3 sm:px-5',
          wide ? 'flex-wrap' : 'flex-nowrap',
        )}
      >
        <Link to={paths.home} className="shrink-0 no-underline">
          <FloorMark />
          <span className="sr-only">Floor itself</span>
        </Link>
        <ScopeSwitcher project={root ?? project} />
        {project && root ? <EnvSwitcher project={project} root={root} environments={environments} /> : null}
        {wide ? (
          <nav aria-label={project ? project.name : 'Floor itself'} className="ml-2 flex flex-wrap gap-0.5">
            {groups.map((g) => (
              <GroupLink key={g.id} g={g} active={g === current} badge={badges[g.id]} />
            ))}
          </nav>
        ) : null}
        <div className="flex-[1_1_8px]" />
        <button
          type="button"
          onClick={onSearch}
          className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-white text-subtle hover:text-ink"
        >
          <SearchIcon className="size-[18px]" aria-hidden="true" />
          <span className="sr-only">Search (Ctrl K)</span>
        </button>
        <AccountMenu />
        {wide ? null : <MenuDrawer groups={groups} current={current} badges={badges} />}
      </div>
    </header>
  )
}
