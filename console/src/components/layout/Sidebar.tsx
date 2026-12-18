import {
  ArrowUpRightIcon,
  CheckIcon,
  LayoutGridIcon,
  UsersIcon,
  BookOpenIcon,
  ChevronDownIcon,
  ChevronUpIcon,
  ChevronRightIcon,
  ChevronsUpDownIcon,
  LogOutIcon,
  MenuIcon,
  MoonIcon,
  SearchIcon,
  SunIcon,
  UserIcon,
  XIcon,
} from 'lucide-react'
import { DialogBackdrop, DialogContent, DialogTrigger } from '@ui-sdk/react/dialog'
import { type CSSProperties, useRef, useState } from 'react'
import { Link, NavLink, useLocation } from 'react-router'

import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'
import { EnvSwitcher, ProjectDot, ScopeSwitcher, envDot, envName } from '@/components/layout/ScopeSwitcher'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Sparkle } from '@/components/assistant/Sparkle'
import { Dialog, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { Project } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { FLOOR_COLOR, bandBackground, deepColor, projectColor } from '@/lib/colors'
import { FLOOR_DOCS } from '@/lib/floor'
import { type NavGroup, activeGroup, inAdmin } from '@/lib/nav'
import { usePaneCrumbValue, usePaneStepperValue } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAdminSummary, useAlerts, useConsoleConfig, useDevices, useFeatureRequests, useHomeName, useMe, useOrgs, usePendingDevices, useSuperAdmin, useTeamUsage } from '@/lib/queries'
import { setTheme, useTheme } from '@/lib/theme'
import { cn, initials } from '@/lib/utils'

// The console's navigation. On a wide screen: a rail of floating capsules down the left (calm
// pass, 2 Dec) and, above the panel, folder tabs for the current group's pages (FolderTabs.tsx).
// Below lg: a bar across the top and a drawer whose header is filled with the project's colour
// (striped in one of its environments) and holds the switchers; its groups open to list pages.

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
    active: { background: `${deep}1a`, color: deep, fontWeight: 500 },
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
  // Floor-wide lists: super admins' (a customer's console doesn't poll them).
  const superAdmin = useSuperAdmin() === true
  const pending = usePendingDevices(superAdmin)
  const alerts = useAlerts(superAdmin)
  const waiting = (pending.data ?? []).filter((d) => !project || d.project === project.slug).length
  const firing = (alerts.data?.active ?? []).filter(
    (a) => a.state === 'firing' && (!project || a.labels.project === project.slug),
  ).length
  // The admin panel's: who's waiting for early access, and feedback nobody has read.
  const { pathname } = useLocation()
  const inPanel = superAdmin && !project && inAdmin(pathname)
  const summary = useAdminSummary(inPanel)
  // Feedback comes from the hosted landing page's form: a self-hosted Floor has none.
  const hosted = useConsoleConfig().data?.hosted === true
  const feedback = useFeatureRequests('new', inPanel && hosted)
  const early = summary.data?.early_access.waiting ?? 0
  const unread = feedback.data?.new ?? 0
  return {
    fleet: project && waiting ? { n: waiting, label: `${waiting} waiting to join` } : undefined,
    watch: firing ? { n: firing, label: `${firing} going off` } : undefined,
    early: early ? { n: early, label: `${early} waiting for early access` } : undefined,
    feedback: unread ? { n: unread, label: `${unread} new` } : undefined,
  }
}

function Badge({ badge }: { badge: { n: number; label: string } }) {
  return (
    <span className="rounded-full bg-warning-bg px-[7px] text-[12px] font-medium text-warning-ink">
      {badge.n}
      <span className="sr-only">, {badge.label}</span>
    </span>
  )
}

function AccountMenu({ variant }: { variant: 'row' | 'icon' }) {
  const { signOut } = useAuth()
  const theme = useTheme()
  const me = useMe()
  const env = environmentLabel()
  const who =
    me.data?.kind === 'user'
      ? { short: initials(me.data.user.name), name: me.data.user.name, role: me.data.user.operator
            ? 'Floor super admin'
            : me.data.user.org
              ? `${me.data.user.org.name}${me.data.user.team_role ? `, ${me.data.user.team_role}` : ''}`
              : 'Setting up' }
      : me.data?.kind === 'admin_token'
        ? { short: 'AT', name: 'Admin token', role: 'Break-glass access' }
        : { short: '', name: '…', role: '' }
  const avatar = (
    <span
      aria-hidden="true"
      className={cn(
        'flex shrink-0 items-center justify-center rounded-full bg-active font-semibold text-ink',
        variant === 'row' ? 'size-[22px] text-[9.5px]' : 'size-[34px] text-[13px]',
      )}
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
            className="flex h-9 w-full cursor-pointer items-center gap-2.5 rounded-md border-0 bg-transparent px-1.5 text-left hover:bg-muted"
          >
            {avatar}
            <span className="min-w-0 flex-1 truncate text-[13.5px] text-foreground">{who.name}</span>
            <span className="shrink-0 text-[11.5px] text-faint">{env}</span>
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
          <span className="text-[15px] font-medium text-heading">{who.name}</span>
          <span className="text-[13px] text-muted-foreground">
            {who.role}
            {who.role ? ' · ' : ''}
            {env}
          </span>
        </div>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to={paths.signIn} className="no-underline">
            Passkeys and sign-in
          </Link>
        </DropdownMenuItem>
        {me.data?.kind === 'user' && !me.data.user.operator ? (
          <DropdownMenuItem asChild>
            <Link to={paths.tokens} className="no-underline">
              Tokens, the CLI and AI tools
            </Link>
          </DropdownMenuItem>
        ) : (
          <DropdownMenuItem asChild>
            <Link to={paths.tokens} className="no-underline">
              Tokens and AI tools
            </Link>
          </DropdownMenuItem>
        )}
        <DropdownMenuItem onSelect={() => setTheme(theme === 'light' ? 'dark' : 'light')}>
          {theme === 'light' ? <MoonIcon aria-hidden="true" /> : <SunIcon aria-hidden="true" />}
          {theme === 'light' ? 'Dark theme' : 'Light theme'}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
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
  close: { label: string; onClick: () => void }
}) {
  const home = useHomeName()
  const { project, root, environments } = scope
  const top = root ?? project
  const prod = !project || project.environment === 'production'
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
          <XIcon className="size-4" aria-hidden="true" />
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
              <span className="text-[12px] font-medium text-white/85">{top ? 'Project' : "You're in"}</span>
              <span className="truncate text-[17px] font-medium">{top ? top.name : home}</span>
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
                'flex h-[30px] cursor-pointer items-center gap-[7px] self-start rounded-full border-0 px-2.5 text-[13px] font-medium',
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
  'flex min-h-[34px] items-center gap-2.5 rounded-md px-2.5 text-[14px] text-foreground no-underline hover:bg-muted hover:text-ink'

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
  const home = useHomeName()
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
    <ScrollArea className="min-h-0 flex-1">
      <nav aria-label={scope.project ? scope.project.name : home} className="flex flex-col gap-px pt-2.5">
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
                className={cn(row, 'w-full cursor-pointer border-0 bg-transparent text-left', on && 'font-medium text-ink')}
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
                      className="flex min-h-8 items-center rounded-[9px] px-2.5 text-[14.5px] font-medium text-foreground no-underline hover:bg-muted hover:text-ink"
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
    </ScrollArea>
  )
}

/** Floor's docs, on Floor's own site, in a new tab. */
const DOCS = FLOOR_DOCS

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
      className="flex h-10 cursor-pointer items-center gap-2.5 rounded-[10px] border border-border bg-background pr-2.5 pl-3 text-[14px] font-medium text-muted-foreground hover:border-input hover:text-ink"
    >
      <SearchIcon className="size-4 shrink-0" aria-hidden="true" />
      <span className="flex-1 text-left">Search</span>
      <kbd className="rounded-md border border-border bg-card px-1.5 font-sans text-[12px] font-medium text-subtle">Ctrl K</kbd>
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
  close: { label: string; onClick: () => void }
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

/** A row in the sidebar: 28px, quiet until hovered; the current one is raised. */
const navRow =
  'flex h-[30px] min-w-0 items-center gap-2.5 rounded-[7px] px-2 text-[13.5px] text-subtle no-underline transition-colors hover:bg-muted hover:text-ink'
const navRowOn = 'bg-active font-medium text-ink hover:bg-active'

/** The modifier for shortcuts: ⌘ on a Mac, Ctrl elsewhere. */
const MOD = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'

function Kbd({ children }: { children: React.ReactNode }) {
  return (
    <kbd className="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[5px] border border-border bg-active px-1 font-sans text-[11px] font-medium text-subtle">
      {children}
    </kbd>
  )
}

function NavCount({ badge }: { badge: { n: number; label: string } }) {
  return (
    <span className="ml-auto flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-[color-mix(in_oklab,var(--warning)_14%,transparent)] px-[5px] text-[11px] font-medium text-warning tabular-nums">
      {badge.n}
      <span className="sr-only">, {badge.label}</span>
    </span>
  )
}

/**
 * The groups as a tree: a group with one page is a row; a group with more opens to list them,
 * indented. The group you're in starts open; the chevron opens or closes any other.
 */
function NavTree({ scope, badges }: { scope: Scope; badges: Badges }) {
  const { pathname } = useLocation()
  const current = activeGroup(scope.groups, pathname)
  const [opened, setOpened] = useState<Record<string, boolean>>({})
  return (
    <nav aria-label={scope.project ? scope.project.name : 'Floor'} className="flex flex-col gap-px">
      {scope.groups.map((g) => {
        const Icon = g.icon
        const on = g === current
        const badge = badges[g.id]
        const heading = g.section ? (
          <span key={`${g.id}-section`} className="mt-3.5 flex h-6 items-center px-2 text-[12px] font-medium text-faint">
            {g.section}
          </span>
        ) : null
        if (g.items.length === 1) {
          return [
            heading,
            <Link key={g.id} to={g.items[0].to} aria-current={on ? 'page' : undefined} className={cn(navRow, on && navRowOn)}>
              <Icon className={cn('size-[15px] shrink-0', on ? 'text-brand' : 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
              <span className="truncate">{g.label}</span>
              {badge ? <NavCount badge={badge} /> : null}
            </Link>,
          ]
        }
        const open = opened[g.id] ?? on
        return (
          <div key={g.id} className="flex flex-col gap-px">
            <div className="group/row relative flex">
              <Link to={g.items[0].to} className={cn(navRow, 'flex-1 pr-7', on && 'text-ink')}>
                <Icon className={cn('size-[15px] shrink-0', on ? 'text-brand' : 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
                <span className="truncate">{g.label}</span>
                {badge && !open ? <NavCount badge={badge} /> : null}
              </Link>
              <button
                type="button"
                aria-expanded={open}
                onClick={() => setOpened((o) => ({ ...o, [g.id]: !open }))}
                className="absolute top-0.5 right-0.5 flex size-6 cursor-pointer items-center justify-center rounded-[5px] border-0 bg-transparent p-0 text-faint opacity-0 transition-opacity group-hover/row:opacity-100 hover:bg-active hover:text-ink focus-visible:opacity-100 aria-expanded:opacity-100"
              >
                <ChevronRightIcon className={cn('size-3.5 transition-transform duration-150', open && 'rotate-90')} aria-hidden="true" />
                <span className="sr-only">{open ? `Close ${g.label}` : `Open ${g.label}`}</span>
              </button>
            </div>
            {open ? (
              <div className="relative flex flex-col gap-px">
                <span aria-hidden="true" className="absolute top-1 bottom-1 left-[15px] w-px bg-divider" />
                {g.items.map((it, k) => (
                  <NavLink
                    key={it.to}
                    to={it.to}
                    end={it.end}
                    className={({ isActive }) => cn(navRow, 'pl-[33px]', isActive && navRowOn)}
                  >
                    <span className="truncate">{it.label}</span>
                    {badge && k === 0 ? <NavCount badge={badge} /> : null}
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

/** A team's tile: its first two letters on Floor green. */
function TeamTile({ name, size = 20 }: { name: string; size?: number }) {
  return (
    <span
      aria-hidden="true"
      className="flex shrink-0 items-center justify-center bg-gradient-to-br from-[#3d8a55] to-[#2b6a3f] font-semibold text-white uppercase"
      style={{ width: size, height: size, borderRadius: Math.round(size * 0.3), fontSize: Math.round(size * 0.44) }}
    >
      {initials(name).slice(0, 2) || name.slice(0, 2)}
    </span>
  )
}

/**
 * The team at the top of the sidebar (round 5, after Vercel): its tile, name and plan. It opens
 * the teams you can see and the way to all projects.
 */
function TeamButton({ scope }: { scope: Scope }) {
  const me = useMe()
  const superAdmin = useSuperAdmin() === true
  const orgs = useOrgs(superAdmin)
  const config = useConsoleConfig()
  const home = useHomeName()
  const [open, setOpen] = useState(false)
  const mine = me.data?.kind === 'user' ? me.data.user.org : null
  const teams = superAdmin
    ? (orgs.data ?? []).map((o) => ({ slug: o.slug, name: o.name, n: o.projects.length as number | undefined }))
    : mine
      ? [{ slug: mine.slug, name: mine.name, n: undefined }]
      : []
  const current = (scope.root ?? scope.project)?.org ?? mine?.slug ?? null
  const name = teams.find((t) => t.slug === current)?.name ?? mine?.name ?? home
  // A customer's team on Floor's hosted service shows its plan; a self-hosted Floor says so.
  const usage = useTeamUsage(!superAdmin && config.data?.hosted === true && !!mine)
  const plan = config.data && !config.data.hosted ? 'Self-hosted' : usage.data ? (usage.data.plan === 'paid' ? 'Paid' : 'Free') : null
  const row =
    'flex h-8 items-center gap-2.5 rounded-[7px] px-2 text-[13.5px] text-foreground no-underline transition-colors hover:bg-active hover:text-ink'
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={
          <button
            type="button"
            className="flex h-[30px] min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-[7px] border-0 bg-transparent px-1.5 text-left text-[13.5px] font-medium tracking-[-0.01em] text-ink transition-colors hover:bg-active data-[popup-open]:bg-active"
          />
        }
      >
        <TeamTile name={name} />
        <span className="truncate">{name}</span>
        {plan ? (
          <span className="flex h-[18px] shrink-0 items-center rounded-full border border-border px-1.5 text-[10.5px] font-medium text-muted-foreground">{plan}</span>
        ) : null}
        <ChevronsUpDownIcon className="ml-auto size-3.5 shrink-0 text-faint" aria-hidden="true" />
        <span className="sr-only">, switch team</span>
      </PopoverTrigger>
      <PopoverContent align="start" sideOffset={6} collisionPadding={12} className="flex w-[264px] flex-col gap-px bg-popover p-1.5">
        {teams.length ? <span className="flex h-[26px] items-center px-2 text-[11.5px] font-medium text-faint">Teams</span> : null}
        {teams.map((t) => (
          <Link
            key={t.slug}
            to={`${paths.home}?team=${encodeURIComponent(t.slug)}`}
            onClick={() => setOpen(false)}
            className={cn(row, t.slug === current && 'bg-active text-ink')}
          >
            <TeamTile name={t.name} size={18} />
            <span className="truncate">{t.name}</span>
            {t.n !== undefined ? <span className="text-[12px] text-faint tabular-nums">{t.n}</span> : null}
            {t.slug === current ? <CheckIcon className="ml-auto size-3.5 shrink-0 text-brand" aria-hidden="true" /> : null}
          </Link>
        ))}
        {teams.length ? <span aria-hidden="true" className="mx-0.5 my-1 h-px bg-divider" /> : null}
        <Link to={paths.home} onClick={() => setOpen(false)} className={row}>
          <LayoutGridIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
          All projects
        </Link>
        {superAdmin ? (
          <Link to={paths.orgs} onClick={() => setOpen(false)} className={row}>
            <UsersIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
            Teams and people
          </Link>
        ) : mine ? (
          <Link to={paths.team} onClick={() => setOpen(false)} className={row}>
            <UsersIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
            Team settings
          </Link>
        ) : null}
      </PopoverContent>
    </Popover>
  )
}

/** The project in the pane's top bar: its tile and name; it opens the project switcher. */
export function ProjectPill({ project }: { project: Project }) {
  return (
    <ScopeSwitcher
      project={project}
      trigger={
        <button
          type="button"
          className="-ml-1.5 flex h-[30px] min-w-0 shrink-0 cursor-pointer items-center gap-2 rounded-lg border border-border bg-active pr-2 pl-1.5 text-[13.5px] font-medium text-ink transition-colors hover:border-[color-mix(in_oklab,var(--ink)_16%,transparent)]"
        >
          <ProjectDot slug={project.slug} color={project.color} size={18} square />
          <span className="truncate">{project.name}</span>
          <ChevronsUpDownIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" />
          <span className="sr-only">, switch project</span>
        </button>
      }
    />
  )
}

/** The fleet in a strip: up to 8 segments, shared out, online first, then waiting, then offline. */
function useFleetHealth(project?: Project) {
  const devices = useDevices(!!project, project?.slug)
  const mine = (devices.data ?? []).filter((d) => d.project === project?.slug && d.status !== 'revoked')
  const online = mine.filter((d) => d.status === 'active' && d.online).length
  const waiting = mine.filter((d) => d.status === 'pending').length
  const offline = mine.filter((d) => d.status === 'active' && !d.online).length
  return { ready: devices.isSuccess, total: mine.length, online, waiting, offline }
}

function FleetStrip({ online, waiting, offline }: { online: number; waiting: number; offline: number }) {
  const total = online + waiting + offline
  const cells = Math.min(total, 8)
  // Each state keeps at least one segment when it has a device.
  const share = (n: number) => (n === 0 ? 0 : Math.max(1, Math.round((n / total) * cells)))
  const w = share(waiting)
  const o = share(offline)
  const on = Math.max(0, cells - w - o)
  const segs = [
    ...Array.from({ length: on }, () => 'bg-[color-mix(in_oklab,var(--success)_62%,transparent)]'),
    ...Array.from({ length: w }, () => 'bg-[color-mix(in_oklab,var(--warning)_70%,transparent)]'),
    ...Array.from({ length: o }, () => 'bg-[color-mix(in_oklab,var(--destructive)_70%,transparent)]'),
  ]
  return (
    <span aria-hidden="true" className="mt-2 flex gap-[3px]">
      {segs.map((c, i) => (
        <span key={i} className={cn('h-[3px] flex-1 rounded-full', c)} />
      ))}
    </span>
  )
}

/** Production or an environment: a quiet card at the foot of the sidebar that switches. */
function EnvCard({ scope }: { scope: Scope }) {
  const { project, root, environments } = scope
  const fleet = useFleetHealth(project)
  if (!project || !root) return null
  const prod = project.environment === 'production'
  const parts = [
    `${fleet.online} online`,
    fleet.waiting ? `${fleet.waiting} waiting` : '',
    fleet.offline ? `${fleet.offline} offline` : '',
  ].filter(Boolean)
  return (
    <EnvSwitcher
      project={project}
      root={root}
      environments={environments}
      trigger={
        <button
          type="button"
          className={cn(
            'flex w-full cursor-pointer flex-col rounded-[10px] border px-2.5 pt-2.5 pb-2 text-left text-[13px] transition-colors',
            prod
              ? 'border-border bg-[color-mix(in_oklab,var(--card)_55%,transparent)] text-foreground hover:bg-card'
              : 'border-warning-border bg-warning-bg text-warning-ink',
          )}
        >
          <span className="flex items-center gap-2">
            <span
              aria-hidden="true"
              className="size-[7px] shrink-0 rounded-full"
              style={{ background: envDot(project.environment), boxShadow: `0 0 0 3px color-mix(in oklab, ${envDot(project.environment)} 16%, transparent)` }}
            />
            <span className="sr-only">Environment: </span>
            <span className="flex-1 truncate">{envName(project.environment)}</span>
            <ChevronsUpDownIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" />
            <span className="sr-only">, switch</span>
          </span>
          {fleet.ready && fleet.total > 0 ? (
            <>
              <span className="mt-1 truncate text-[12px] text-muted-foreground tabular-nums">{parts.join(' · ')}</span>
              <FleetStrip online={fleet.online} waiting={fleet.waiting} offline={fleet.offline} />
            </>
          ) : null}
        </button>
      }
    />
  )
}

/**
 * The sidebar on a wide screen (Graphite, round 3): it sits on the ground, beside the page's
 * pane. The project switcher and search at the top, the groups as a tree, and at the foot the
 * environment, the assistant, docs and your account.
 */
export function SideNav({
  scope,
  onSearch,
  assistant,
}: {
  scope: Scope
  onSearch: () => void
  /** The assistant's column (or sheet): whether it shows, and the button that shows or folds it. */
  assistant?: { open: boolean; toggle: () => void }
}) {
  const badges = useBadges(scope.project)
  return (
    <aside className="flex w-[236px] shrink-0 flex-col gap-1">
      <div className="flex h-11 shrink-0 items-center gap-1 pr-1 pl-2.5">
        <Link to={paths.home} title="Floor, all projects" className="flex size-7 shrink-0 items-center justify-center rounded-md no-underline">
          <FloorMark size={18} />
        </Link>
        <span aria-hidden="true" className="mr-0.5 text-[16px] font-light text-[color-mix(in_oklab,var(--faint)_60%,transparent)]">
          /
        </span>
        <TeamButton scope={scope} />
      </div>
      <button
        type="button"
        onClick={onSearch}
        className="mx-2 mb-2 flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-lg border border-[color-mix(in_oklab,var(--brand)_28%,transparent)] bg-[color-mix(in_oklab,var(--brand)_6%,transparent)] pr-[7px] pl-2.5 text-[13px] text-subtle transition-colors hover:border-[color-mix(in_oklab,var(--brand)_45%,transparent)] hover:text-ink"
      >
        <SearchIcon className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="flex-1 text-left">Search or run…</span>
        <span aria-hidden="true" className="flex gap-[3px]">
          <Kbd>{MOD}</Kbd>
          <Kbd>K</Kbd>
        </span>
      </button>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col px-1">
          <NavTree scope={scope} badges={badges} />
        </div>
      </ScrollArea>
      <div className="flex flex-col gap-px px-1">
        {assistant ? (
          <button
            type="button"
            onClick={assistant.toggle}
            aria-pressed={assistant.open}
            className={cn(navRow, 'w-full cursor-pointer border-0 bg-transparent text-left', assistant.open && 'text-ink')}
          >
            <Sparkle className="size-[15px] shrink-0" />
            <span className="flex-1">Ask Floor</span>
            <span className="text-[11.5px] text-faint">{assistant.open ? 'Open' : ''}</span>
          </button>
        ) : null}
        <a href={DOCS} target="_blank" rel="noopener" className={navRow}>
          <BookOpenIcon className="size-[15px] shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden="true" />
          <span className="flex-1">Docs</span>
          <ArrowUpRightIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" />
          <span className="sr-only">, opens in a new tab</span>
        </a>
        <div className="mt-2 mb-1">
          <EnvCard scope={scope} />
        </div>
        <AccountMenu variant="row" />
      </div>
    </aside>
  )
}

/**
 * The bar across the top of the page's pane: where you are (the group, then the page), and the
 * environment when it isn't production.
 */
export function PaneHeader({
  scope,
  group,
  page,
  assistant,
}: {
  scope: Scope
  group?: NavGroup
  page?: string
  assistant?: { open: boolean; toggle: () => void }
}) {
  const home = useHomeName()
  const leaf = usePaneCrumbValue()
  const stepper = usePaneStepperValue()
  const { project } = scope
  const top = scope.root ?? project
  const crumbs = [group?.label ?? (top ? 'Home' : home), page && page !== group?.label ? page : undefined, leaf].filter(Boolean) as string[]
  return (
    <div className="flex h-12 shrink-0 items-center gap-2 border-b border-divider pr-3 pl-5">
      {top ? (
        <>
          <ProjectPill project={top} />
          <span aria-hidden="true" className="text-[16px] font-light text-[color-mix(in_oklab,var(--faint)_60%,transparent)]">
            /
          </span>
        </>
      ) : null}
      <nav aria-label="You are here" className="flex min-w-0 items-center gap-1.5 text-[13.5px]">
        {crumbs.map((c, i) => (
          <span key={c} className="flex min-w-0 items-center gap-1.5">
            {i > 0 ? <ChevronRightIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" /> : null}
            <span className={cn('truncate', i === crumbs.length - 1 ? 'font-medium text-ink' : 'text-muted-foreground')}>{c}</span>
          </span>
        ))}
      </nav>
      <span className="flex-1" />
      {stepper ? (
        <div className="flex items-center gap-1 text-[13px] text-muted-foreground tabular-nums">
          <span className="mr-1">
            {stepper.index} of {stepper.total}
          </span>
          {[
            { to: stepper.prev, label: 'Previous', Icon: ChevronUpIcon },
            { to: stepper.next, label: 'Next', Icon: ChevronDownIcon },
          ].map(({ to, label, Icon }) =>
            to ? (
              <Link key={label} to={to} aria-label={label} className="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-muted hover:text-ink">
                <Icon className="size-4" />
              </Link>
            ) : (
              <span key={label} aria-hidden="true" className="grid size-7 place-items-center text-faint opacity-50">
                <Icon className="size-4" />
              </span>
            ),
          )}
          <span aria-hidden="true" className="mx-1.5 h-4 w-px bg-divider" />
        </div>
      ) : null}
      {project && project.environment !== 'production' ? (
        <span className="flex h-6 items-center gap-1.5 rounded-full border border-warning-border bg-warning-bg px-2.5 text-[12px] font-medium text-warning-ink">
          <span aria-hidden="true" className="size-1.5 rounded-full" style={{ background: envDot(project.environment) }} />
          {envName(project.environment)}
        </span>
      ) : null}
      {assistant && !assistant.open ? (
        <button
          type="button"
          onClick={assistant.toggle}
          className="flex h-7 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-transparent px-2.5 text-[12.5px] font-medium text-foreground transition-colors hover:bg-active hover:text-ink"
        >
          <Sparkle className="size-3.5" />
          Ask Floor
        </button>
      ) : null}
    </div>
  )
}

/** Below lg: a bar in the project's colour, and the sidebar as a drawer from the left. */
export function MobileBar({
  scope,
  onSearch,
  onAssistant,
}: {
  scope: Scope
  onSearch: () => void
  onAssistant?: () => void
}) {
  const home = useHomeName()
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
    <header className="sticky top-0 z-30 flex min-h-16 items-center gap-2.5 border-b border-border bg-capsule px-3 py-2.5 backdrop-blur-md">
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogTrigger
          render={
            <button
              ref={button}
              type="button"
              className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-card text-ink hover:bg-active"
            />
          }
        >
          <MenuIcon className="size-[18px]" aria-hidden="true" />
          <span className="sr-only">Menu</span>
        </DialogTrigger>
        <DialogBackdrop className="fixed inset-0 z-40 bg-navy/45 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards" />
        <DialogContent
          id="main-menu"
          aria-describedby={undefined}
          finalFocus={() => button.current}
          className="fixed inset-y-0 left-0 z-50 m-0 flex h-full max-h-none w-[300px] max-w-[85vw] flex-col border-0 bg-card px-2.5 pt-2.5 pb-3 shadow-xl outline-none data-open:animate-in data-open:slide-in-from-left data-closed:animate-out data-closed:slide-out-to-left data-closed:fill-mode-forwards"
        >
          <DialogTitle className="sr-only">Menu</DialogTitle>
          <OpenMenu
            scope={scope}
            look={look}
            close={{ label: 'Close the menu', onClick: () => setOpen(false) }}
            onSearch={() => {
              setOpen(false)
              onSearch()
            }}
            onNavigate={() => setOpen(false)}
          />
        </DialogContent>
      </Dialog>
      {root ?? project ? (
        <span aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-full text-[13px] font-medium text-white uppercase" style={{ background: look.band }}>
          {(root ?? project)?.slug.slice(0, 2)}
        </span>
      ) : (
        <span aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-full border border-border bg-card">
          <FloorMark size={22} />
        </span>
      )}
      <div className="flex min-w-0 flex-1 flex-col leading-tight">
        <span className="truncate text-[15px] font-medium text-heading">{(root ?? project)?.name ?? home}</span>
        {where ? <span className="truncate text-[13px] text-muted-foreground">{where}</span> : null}
      </div>
      {onAssistant ? (
        <button
          type="button"
          onClick={onAssistant}
          className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-card text-ink hover:bg-active"
        >
          <Sparkle className="size-[18px]" />
          <span className="sr-only">Assistant</span>
        </button>
      ) : null}
      <button
        type="button"
        onClick={onSearch}
        className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-card text-ink hover:bg-active"
      >
        <SearchIcon className="size-[18px]" aria-hidden="true" />
        <span className="sr-only">Search (Ctrl K)</span>
      </button>
    </header>
  )
}
