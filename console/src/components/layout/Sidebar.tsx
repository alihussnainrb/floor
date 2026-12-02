import {
  ArrowUpRightIcon,
  BookOpenIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  ChevronsUpDownIcon,
  LogOutIcon,
  MenuIcon,
  PanelLeftCloseIcon,
  PanelLeftOpenIcon,
  SearchIcon,
  UserIcon,
  XIcon,
} from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { type CSSProperties, useRef, useState } from 'react'
import { Link, NavLink, useLocation } from 'react-router'

import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'
import { EnvSwitcher, ScopeSwitcher, envDot, envName } from '@/components/layout/ScopeSwitcher'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import type { Project } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { FLOOR_COLOR, bandBackground, deepColor, projectColor } from '@/lib/colors'
import { type NavGroup, activeGroup, under } from '@/lib/nav'
import { paths } from '@/lib/paths'
import { useAlerts, useMe, usePendingDevices } from '@/lib/queries'
import { cn, initials } from '@/lib/utils'

// The console's navigation down the left (design: "Sidebar", direction 2). The top of the
// sidebar is filled with the project's colour (striped in one of its environments, navy for
// Floor itself) and holds the switchers; below it the groups open to list their pages. On a
// wide screen it folds to icons; below lg it is a bar in the project's colour and a drawer.

/** What the shell is showing: Floor itself, or a project (or one of its environments). */
export interface Scope {
  project?: Project
  /** The project an environment belongs to (or the project itself). */
  root?: Project
  environments: Project[]
  groups: NavGroup[]
}

type Badges = Record<string, { n: number; label: string } | undefined>

interface Look {
  /** The fill behind white text: the colour, deepened as needed, striped off production. */
  band: string
  /** The current page: a wash of the colour, with the colour as text. */
  active: CSSProperties
  striped: boolean
}

function useLook({ project, root }: Scope): Look {
  const color = project ? projectColor(root?.slug ?? project.slug, root?.color ?? project.color) : FLOOR_COLOR
  const deep = deepColor(color)
  const striped = !!project?.parent
  return {
    band: bandBackground(color, striped),
    active: { background: `${deep}1a`, color: deep, fontWeight: 800 },
    striped,
  }
}

/** Where this console is: from the host name, since a staging Floor looks like production. */
function environmentLabel(): 'Local' | 'Staging' | 'Production' {
  const host = window.location.hostname
  if (host === 'localhost' || host === '127.0.0.1' || host.endsWith('.localhost')) return 'Local'
  if (/(^|[.-])(staging|stage|preview|dev|test|qa)([.-]|$)/.test(host)) return 'Staging'
  return 'Production'
}

/** Counts that need someone, by group: devices waiting to join, alerts going off. */
function useBadges(project?: Project): Badges {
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

function Badge({ badge }: { badge: { n: number; label: string } }) {
  return (
    <span className="rounded-full bg-warning-bg px-[7px] text-[11px] font-extrabold text-warning-ink">
      {badge.n}
      <span className="sr-only">, {badge.label}</span>
    </span>
  )
}

function AccountMenu({ variant }: { variant: 'row' | 'icon' }) {
  const { signOut } = useAuth()
  const me = useMe()
  const env = environmentLabel()
  const who =
    me.data?.kind === 'user'
      ? { short: initials(me.data.user.name), name: me.data.user.name, role: 'Platform operator' }
      : me.data?.kind === 'admin_token'
        ? { short: 'AT', name: 'Admin token', role: 'Break-glass access' }
        : { short: '', name: '…', role: '' }
  const avatar = (
    <span
      aria-hidden="true"
      className="flex size-[34px] shrink-0 items-center justify-center rounded-full border border-accent-border bg-accent text-xs font-extrabold text-accent-foreground"
    >
      {who.short || <UserIcon className="size-4" />}
    </span>
  )
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {variant === 'row' ? (
          <button
            type="button"
            className="flex min-h-[46px] w-full cursor-pointer items-center gap-2.5 rounded-[10px] border-0 bg-transparent px-2 py-1 text-left hover:bg-muted"
          >
            {avatar}
            <span className="flex min-w-0 flex-col leading-tight">
              <span className="truncate text-[13px] font-extrabold text-heading">{who.name}</span>
              <span className="truncate text-xs text-muted-foreground">
                {who.role}
                {who.role ? ' · ' : ''}
                {env}
              </span>
            </span>
            <span className="sr-only">, your account</span>
          </button>
        ) : (
          <button type="button" className="flex size-10 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent p-0">
            {avatar}
            <span className="sr-only">Your account</span>
          </button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent side={variant === 'row' ? 'top' : 'right'} align={variant === 'row' ? 'start' : 'end'} className="min-w-60">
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

/** The coloured block at the top: Floor's mark, the scope switcher and the environment chip. */
function ScopeHeader({
  scope,
  look,
  close,
}: {
  scope: Scope
  look: Look
  close: { label: string; icon: 'fold' | 'x'; onClick: () => void }
}) {
  const { project, root, environments } = scope
  const top = root ?? project
  const prod = !project || project.environment === 'production'
  const CloseIcon = close.icon === 'fold' ? PanelLeftCloseIcon : XIcon
  return (
    <div className="flex shrink-0 flex-col gap-2.5 rounded-2xl p-3 text-white" style={{ background: look.band }}>
      <div className="flex items-center gap-2">
        <Link to={paths.home} className="flex items-center rounded-md py-1 no-underline">
          <FloorLogo height={20} tone={top ? 'white' : 'dark'} />
        </Link>
        <span className="flex-1" />
        <button
          type="button"
          onClick={close.onClick}
          className="flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-white/15 text-white hover:bg-white/25"
        >
          <CloseIcon className="size-4" aria-hidden="true" />
          <span className="sr-only">{close.label}</span>
        </button>
      </div>
      <ScopeSwitcher
        project={top}
        trigger={
          <button
            type="button"
            className="flex w-full min-w-0 cursor-pointer items-center gap-2.5 rounded-lg border-0 bg-transparent p-0.5 text-left text-white"
          >
            <span className="flex min-w-0 flex-1 flex-col leading-tight">
              <span className="text-[11px] font-bold text-white/85">{top ? 'Project' : "You're in"}</span>
              <span className="truncate text-[17px] font-extrabold">{top ? top.name : 'Floor itself'}</span>
            </span>
            <ChevronsUpDownIcon className="size-4 shrink-0" aria-hidden="true" />
            <span className="sr-only">, switch</span>
          </button>
        }
      />
      {project && root ? (
        <EnvSwitcher
          project={project}
          root={root}
          environments={environments}
          trigger={
            <button
              type="button"
              className={cn(
                'flex h-[30px] cursor-pointer items-center gap-[7px] self-start rounded-full border-0 px-2.5 text-xs font-extrabold',
                prod ? 'bg-white/20 text-white' : 'bg-warning-bg text-warning-ink',
              )}
            >
              <span aria-hidden="true" className="size-2 rounded-full" style={{ background: envDot(project.environment) }} />
              <span className="sr-only">Environment: </span>
              {envName(project.environment)}
              <ChevronDownIcon className="size-3.5" aria-hidden="true" />
              <span className="sr-only">, switch</span>
            </button>
          }
        />
      ) : null}
    </div>
  )
}

const row =
  'flex min-h-[34px] items-center gap-2.5 rounded-[9px] px-2.5 text-sm font-semibold text-foreground no-underline hover:bg-muted hover:text-ink'

/** The groups, each opening to list its pages; the one you're in starts open. */
function GroupList({
  scope,
  look,
  badges,
  onNavigate,
}: {
  scope: Scope
  look: Look
  badges: Badges
  onNavigate?: () => void
}) {
  const { pathname } = useLocation()
  const current = activeGroup(scope.groups, pathname)
  const [opened, setOpened] = useState<Record<string, boolean>>({})
  // Arriving in a group (from search, a link…) opens it, even if it was closed by hand.
  const [seen, setSeen] = useState(current?.id)
  if (current?.id !== seen) {
    setSeen(current?.id)
    if (current && current.id in opened) {
      const { [current.id]: _, ...rest } = opened
      setOpened(rest)
    }
  }

  return (
    <nav aria-label={scope.project ? scope.project.name : 'Floor itself'} className="flex min-h-0 flex-1 flex-col gap-px overflow-y-auto pt-2.5">
      {scope.groups.map((g) => {
        const Icon = g.icon
        const on = g === current
        const badge = badges[g.id]
        if (g.items.length === 1) {
          return (
            <Link
              key={g.id}
              to={g.items[0].to}
              onClick={onNavigate}
              aria-current={on ? 'page' : undefined}
              className={row}
              style={on ? look.active : undefined}
            >
              <Icon className="size-[18px] shrink-0" aria-hidden="true" />
              <span className="flex-1">{g.label}</span>
              {badge ? <Badge badge={badge} /> : null}
            </Link>
          )
        }
        const open = opened[g.id] ?? on
        return (
          <div key={g.id} className="flex flex-col">
            <button
              type="button"
              aria-expanded={open}
              onClick={() => setOpened((o) => ({ ...o, [g.id]: !open }))}
              className={cn(row, 'w-full cursor-pointer border-0 bg-transparent text-left', on && 'font-extrabold text-ink')}
            >
              <Icon className="size-[18px] shrink-0" aria-hidden="true" />
              <span className="flex-1">{g.label}</span>
              {badge ? <Badge badge={badge} /> : null}
              <ChevronRightIcon
                className={cn('size-4 shrink-0 text-muted-foreground transition-transform', open && 'rotate-90')}
                aria-hidden="true"
              />
            </button>
            {open ? (
              <div className="mt-px mb-1.5 ml-[18px] flex flex-col gap-px border-l-2 border-divider pl-2.5">
                {g.items.map((it) => (
                  <NavLink
                    key={it.to}
                    to={it.to}
                    end={it.end}
                    onClick={onNavigate}
                    className="flex min-h-8 items-center rounded-[9px] px-2.5 text-[13.5px] font-semibold text-foreground no-underline hover:bg-muted hover:text-ink"
                    style={({ isActive }) => (isActive ? look.active : undefined)}
                  >
                    {it.label}
                  </NavLink>
                ))}
              </div>
            ) : null}
          </div>
        )
      })}
    </nav>
  )
}

/** Floor's docs (served by floord at /docs, outside the console), in a new tab. */
const DOCS = '/docs'

function DocsRow() {
  return (
    <a href={DOCS} target="_blank" rel="noopener" className={row}>
      <BookOpenIcon className="size-[18px] shrink-0" aria-hidden="true" />
      <span className="flex-1">Docs</span>
      <ArrowUpRightIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span className="sr-only">, opens in a new tab</span>
    </a>
  )
}

function SearchField({ onSearch }: { onSearch: () => void }) {
  return (
    <button
      type="button"
      onClick={onSearch}
      className="flex h-10 cursor-pointer items-center gap-2.5 rounded-[10px] border border-border bg-background pr-2.5 pl-3 text-[13px] font-semibold text-muted-foreground hover:border-input hover:text-ink"
    >
      <SearchIcon className="size-4 shrink-0" aria-hidden="true" />
      <span className="flex-1 text-left">Search</span>
      <kbd className="rounded-md border border-border bg-white px-1.5 font-sans text-[11px] font-bold text-subtle">Ctrl K</kbd>
    </button>
  )
}

/** The open sidebar's contents, shared by the wide screen and the drawer. */
function OpenMenu({
  scope,
  look,
  close,
  onSearch,
  onNavigate,
}: {
  scope: Scope
  look: Look
  close: { label: string; icon: 'fold' | 'x'; onClick: () => void }
  onSearch: () => void
  onNavigate?: () => void
}) {
  const badges = useBadges(scope.project)
  return (
    <>
      <ScopeHeader scope={scope} look={look} close={close} />
      <GroupList scope={scope} look={look} badges={badges} onNavigate={onNavigate} />
      <div className="mt-2 flex shrink-0 flex-col gap-1.5 border-t border-divider pt-2.5">
        <DocsRow />
        <SearchField onSearch={onSearch} />
        <AccountMenu variant="row" />
      </div>
    </>
  )
}

const railButton =
  'relative flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-[10px] border-0 bg-transparent p-0 text-subtle no-underline hover:bg-muted hover:text-ink'

/** The folded sidebar: the scope as a coloured square, then each group as an icon. */
function Rail({ scope, look, onUnfold, onSearch }: { scope: Scope; look: Look; onUnfold: () => void; onSearch: () => void }) {
  const { pathname } = useLocation()
  const { project, root, environments, groups } = scope
  const top = root ?? project
  const current = activeGroup(groups, pathname)
  const badges = useBadges(project)
  const pip = look.striped ? (
    <span aria-hidden="true" className="absolute -top-[3px] -right-[3px] size-[11px] rounded-full border-2 border-white bg-[#f79009]" />
  ) : null
  return (
    <>
      <ScopeSwitcher
        project={top}
        side="right"
        trigger={
          <button
            type="button"
            title={top ? top.name : 'Floor itself'}
            className="relative flex size-12 shrink-0 cursor-pointer items-center justify-center rounded-[14px] border-0 p-0 text-sm font-extrabold text-white uppercase"
            style={{ background: look.band }}
          >
            {top ? top.slug.slice(0, 2) : <FloorMark size={26} tone="dark" />}
            {pip}
            <span className="sr-only">{top ? top.name : 'Floor itself'}, switch</span>
          </button>
        }
      />
      {project && root ? (
        <EnvSwitcher
          project={project}
          root={root}
          environments={environments}
          side="right"
          trigger={
            <button type="button" title={envName(project.environment)} className={railButton}>
              <span aria-hidden="true" className="size-2.5 rounded-full" style={{ background: envDot(project.environment) }} />
              <span className="sr-only">Environment: {envName(project.environment)}, switch</span>
            </button>
          }
        />
      ) : null}
      <span aria-hidden="true" className="my-1.5 h-px w-8 shrink-0 bg-divider" />
      <nav aria-label={project ? project.name : 'Floor itself'} className="flex min-h-0 flex-1 flex-col items-center gap-1 overflow-y-auto">
        {groups.map((g) => {
          const Icon = g.icon
          const on = g === current
          const badge = badges[g.id]
          const dot = badge ? (
            <span aria-hidden="true" className="absolute top-1 right-1 size-[9px] rounded-full border-2 border-white bg-[#f79009]" />
          ) : null
          const label = `${g.label}${badge ? `, ${badge.label}` : ''}`
          if (g.items.length === 1) {
            return (
              <Link
                key={g.id}
                to={g.items[0].to}
                title={g.label}
                aria-current={on ? 'page' : undefined}
                className={railButton}
                style={on ? look.active : undefined}
              >
                <Icon className="size-5" aria-hidden="true" />
                {dot}
                <span className="sr-only">{label}</span>
              </Link>
            )
          }
          return (
            <DropdownMenu key={g.id}>
              <DropdownMenuTrigger asChild>
                <button type="button" title={g.label} className={railButton} style={on ? look.active : undefined}>
                  <Icon className="size-5" aria-hidden="true" />
                  {dot}
                  <span className="sr-only">{label}</span>
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent side="right" align="start" sideOffset={18} className="w-56 rounded-[14px] p-2">
                <span className="block px-2.5 pt-1 pb-1.5 text-[11px] font-extrabold tracking-[0.06em] text-muted-foreground uppercase">
                  {g.label}
                </span>
                {g.items.map((it) => {
                  const here = under(pathname, it)
                  return (
                    <DropdownMenuItem key={it.to} asChild>
                      <Link to={it.to} aria-current={here ? 'page' : undefined} className="no-underline" style={here ? look.active : undefined}>
                        {it.label}
                      </Link>
                    </DropdownMenuItem>
                  )
                })}
              </DropdownMenuContent>
            </DropdownMenu>
          )
        })}
      </nav>
      <a href={DOCS} target="_blank" rel="noopener" title="Docs" className={railButton}>
        <BookOpenIcon className="size-5" aria-hidden="true" />
        <span className="sr-only">Docs, opens in a new tab</span>
      </a>
      <button type="button" onClick={onSearch} title="Search (Ctrl K)" className={railButton}>
        <SearchIcon className="size-5" aria-hidden="true" />
        <span className="sr-only">Search (Ctrl K)</span>
      </button>
      <AccountMenu variant="icon" />
      <button type="button" onClick={onUnfold} title="Open the menu" className={railButton}>
        <PanelLeftOpenIcon className="size-[18px]" aria-hidden="true" />
        <span className="sr-only">Open the menu</span>
      </button>
    </>
  )
}

/** The sidebar on a wide screen: open, or folded to icons. */
export function Sidebar({
  scope,
  folded,
  onFold,
  onSearch,
}: {
  scope: Scope
  folded: boolean
  onFold: (folded: boolean) => void
  onSearch: () => void
}) {
  const look = useLook(scope)
  return (
    <aside
      className={cn(
        'sticky top-0 z-30 flex h-screen shrink-0 flex-col border-r border-border bg-white',
        folded ? 'w-[72px] items-center gap-1 px-0 py-3' : 'w-[264px] px-2.5 pt-2.5 pb-3',
      )}
    >
      {folded ? (
        <Rail scope={scope} look={look} onUnfold={() => onFold(false)} onSearch={onSearch} />
      ) : (
        <OpenMenu scope={scope} look={look} close={{ label: 'Fold the menu', icon: 'fold', onClick: () => onFold(true) }} onSearch={onSearch} />
      )}
    </aside>
  )
}

/** Below lg: a bar in the project's colour, and the sidebar as a drawer from the left. */
export function MobileBar({ scope, onSearch }: { scope: Scope; onSearch: () => void }) {
  const look = useLook(scope)
  const { pathname } = useLocation()
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const { project, root } = scope
  const current = activeGroup(scope.groups, pathname)
  // Any navigation, from a link in the drawer or its switchers, closes it.
  const [at, setAt] = useState(pathname)
  if (at !== pathname) {
    setAt(pathname)
    setOpen(false)
  }
  const where = [project ? envName(project.environment) : null, current?.label].filter(Boolean).join(' · ')
  return (
    <header className="sticky top-0 z-30 flex min-h-16 items-center gap-2.5 px-3 py-2.5 text-white" style={{ background: look.band }}>
      <DialogPrimitive.Root open={open} onOpenChange={setOpen}>
        <DialogPrimitive.Trigger asChild>
          <button
            ref={button}
            type="button"
            className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-white/15 text-white hover:bg-white/25"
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
            className="fixed inset-y-0 left-0 z-50 flex w-[300px] max-w-[85vw] flex-col bg-white px-2.5 pt-2.5 pb-3 shadow-xl data-[state=open]:animate-in data-[state=open]:slide-in-from-left"
          >
            <DialogPrimitive.Title className="sr-only">Menu</DialogPrimitive.Title>
            <OpenMenu
              scope={scope}
              look={look}
              close={{ label: 'Close the menu', icon: 'x', onClick: () => setOpen(false) }}
              onSearch={() => {
                setOpen(false)
                onSearch()
              }}
              onNavigate={() => setOpen(false)}
            />
          </DialogPrimitive.Content>
        </DialogPrimitive.Portal>
      </DialogPrimitive.Root>
      <div className="flex min-w-0 flex-1 flex-col leading-tight">
        <span className="truncate text-[15px] font-extrabold">{(root ?? project)?.name ?? 'Floor itself'}</span>
        {where ? <span className="truncate text-xs font-semibold text-white/85">{where}</span> : null}
      </div>
      <button
        type="button"
        onClick={onSearch}
        className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-white/15 text-white hover:bg-white/25"
      >
        <SearchIcon className="size-[18px]" aria-hidden="true" />
        <span className="sr-only">Search (Ctrl K)</span>
      </button>
    </header>
  )
}
