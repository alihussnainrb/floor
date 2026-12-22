import {
  ArrowLeftIcon,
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
import { useRef, useState } from 'react'
import type * as React from 'react'
import { Link, NavLink, useLocation } from 'react-router'

import { FloorMark } from '@/components/brand/FloorLogo'
import { EnvSwitcher, ProjectDot, ScopeSwitcher, envDot, envName } from '@/components/layout/ScopeSwitcher'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Sparkle } from '@/components/assistant/Sparkle'
import { NotUpdating } from '@/components/layout/NotUpdating'
import { Dialog, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { Project } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { groupAlerts } from '@/lib/alerts'
import { FLOOR_DOCS } from '@/lib/floor'
import { type NavGroup, activeGroup, inAdmin } from '@/lib/nav'
import { usePaneCrumbValue, usePaneStepperValue } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAdminSummary, useAlerts, useConsoleConfig, useDevices, useFeatureRequests, useHomeName, useMe, useOrgs, useSuperAdmin, useTeamUsage } from '@/lib/queries'
import { setTheme, useTheme } from '@/lib/theme'
import { MOD, cn, initials } from '@/lib/utils'

// The console's navigation. On a wide screen: the sidebar on the ground, beside the page's pane.
// Below lg: a bar across the top, and the same sidebar in a drawer with taller rows.

/** What the shell is showing: Floor itself, or a project (or one of its environments). */
export interface Scope {
  project?: Project
  /** The project an environment belongs to (or the project itself). */
  root?: Project
  environments: Project[]
  groups: NavGroup[]
}

/** A count that needs someone, and the page in the group it's about (by label). */
interface GroupBadge {
  n: number
  label: string
  page?: string
}

type Badges = Record<string, GroupBadge | undefined>

/** Where this console is: from the host name, since a staging Floor looks like production. */
function environmentLabel(): 'Local' | 'Staging' | 'Production' {
  const host = window.location.hostname
  if (host === 'localhost' || host === '127.0.0.1' || host.endsWith('.localhost')) return 'Local'
  if (/(^|[.-])(staging|stage|preview|dev|test|qa)([.-]|$)/.test(host)) return 'Staging'
  return 'Production'
}

/** Counts that need someone, by group: devices waiting to join, alerts going off. */
function useBadges(project?: Project): Badges {
  // In a project: its own lists, which its team may read (the fleet card polls the same devices).
  const devices = useDevices(!!project, project?.slug)
  const alerts = useAlerts(!!project, project?.slug)
  const waiting = project ? (devices.data ?? []).filter((d) => d.status === 'pending' && d.project === project.slug).length : 0
  // One per rule, as Home and Alerts group them: nine lamps in one power cut are one problem.
  const firing = project
    ? groupAlerts((alerts.data?.active ?? []).filter((a) => a.state === 'firing' && a.labels.project === project.slug), project.slug).length
    : 0
  // The admin panel's: who's waiting for early access, and feedback nobody has read.
  const superAdmin = useSuperAdmin() === true
  const { pathname } = useLocation()
  const inPanel = superAdmin && !project && inAdmin(pathname)
  const floorAlerts = useAlerts(inPanel)
  const going = inPanel ? (floorAlerts.data?.active ?? []).filter((a) => a.state === 'firing').length : firing
  const summary = useAdminSummary(inPanel)
  // Feedback comes from the hosted landing page's form: a self-hosted Floor has none.
  const hosted = useConsoleConfig().data?.hosted === true
  const feedback = useFeatureRequests('new', inPanel && hosted)
  const early = summary.data?.early_access.waiting ?? 0
  const unread = feedback.data?.new ?? 0
  return {
    fleet: waiting ? { n: waiting, label: `${waiting} waiting to join`, page: 'Devices' } : undefined,
    watch: going ? { n: going, label: `${going} going off`, page: 'Alerts' } : undefined,
    early: early ? { n: early, label: `${early} waiting for early access` } : undefined,
    feedback: unread ? { n: unread, label: `${unread} new` } : undefined,
  }
}

function AccountMenu({ roomy = false }: { roomy?: boolean }) {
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
  // What you are here: your role in the team, or for Floor's own people, which Floor this is.
  const teamRole = me.data?.kind === 'user' && !me.data.user.operator ? me.data.user.team_role : null
  const badge = teamRole ? teamRole.charAt(0).toUpperCase() + teamRole.slice(1) : env === 'Production' ? 'Super admin' : env
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className={cn(
            'flex w-full cursor-pointer items-center gap-2.5 rounded-md border-0 bg-transparent px-1.5 text-left hover:bg-muted',
            roomy ? 'h-11 text-[15px]' : 'h-9 text-[13.5px]',
          )}
        >
          <span
            aria-hidden="true"
            className={cn(
              'flex shrink-0 items-center justify-center rounded-full bg-active font-semibold text-ink',
              roomy ? 'size-7 text-[11px]' : 'size-[22px] text-[9.5px]',
            )}
          >
            {who.short || <UserIcon className="size-4" />}
          </span>
          <span className="min-w-0 flex-1 truncate text-foreground">{who.name}</span>
          <span className="shrink-0 text-[11.5px] text-faint">{badge}</span>
          <span className="sr-only">, your account</span>
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="min-w-60">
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

/** Floor's docs, on Floor's own site, in a new tab. */
const DOCS = FLOOR_DOCS

/** A row in the sidebar: 28px, quiet until hovered; the current one is raised. */
const navRow =
  'flex h-[30px] min-w-0 items-center gap-2.5 rounded-[7px] px-2 text-[13.5px] text-subtle no-underline transition-colors hover:bg-muted hover:text-ink'
const navRowOn = 'bg-active font-medium text-ink hover:bg-active'
/** The same row in the drawer, where a finger presses it. */
const navRowRoomy = 'h-10 gap-3 px-2.5 text-[15px]'

function Kbd({ children }: { children: React.ReactNode }) {
  return (
    <kbd className="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[5px] border border-border bg-active px-1 font-sans text-[11px] font-medium text-subtle">
      {children}
    </kbd>
  )
}

/** A shortcut's keys, at the end of the row it belongs to. */
function Keys({ k }: { k: string }) {
  return (
    <span aria-hidden="true" className="flex gap-[3px]">
      <Kbd>{MOD}</Kbd>
      <Kbd>{k}</Kbd>
    </span>
  )
}

function NavCount({ badge }: { badge: GroupBadge }) {
  return (
    <span className="ml-auto flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-[color-mix(in_oklab,var(--warning)_14%,transparent)] px-[5px] text-[11px] font-medium text-warning tabular-nums">
      {badge.n}
      <span className="sr-only">, {badge.label}</span>
    </span>
  )
}

/**
 * The groups as a tree: a group with one page is a row; a group with more opens to list them,
 * indented. The group you're in starts open; the chevron opens or closes any other. A closed
 * group shows its count; an open one shows it on the page it's about.
 */
function NavTree({ scope, badges, roomy = false }: { scope: Scope; badges: Badges; roomy?: boolean }) {
  const { pathname } = useLocation()
  const current = activeGroup(scope.groups, pathname)
  const [opened, setOpened] = useState<Record<string, boolean>>({})
  const size = roomy && navRowRoomy
  const icon = cn('shrink-0', roomy ? 'size-[18px]' : 'size-[15px]')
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
            <Link key={g.id} to={g.items[0].to} aria-current={on ? 'page' : undefined} className={cn(navRow, size, on && navRowOn)}>
              <Icon className={cn(icon, on ? 'text-brand' : 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
              <span className="truncate">{g.label}</span>
              {badge ? <NavCount badge={badge} /> : null}
            </Link>,
          ]
        }
        const open = opened[g.id] ?? on
        const about = Math.max(0, g.items.findIndex((it) => it.label === badge?.page))
        const toggle = () => setOpened((o) => ({ ...o, [g.id]: !open }))
        return (
          <div key={g.id} className="flex flex-col gap-px">
            <div className="group/row relative flex">
              {roomy ? (
                // In the drawer a group's row opens it: its pages are one more press, not a page away.
                <button
                  type="button"
                  aria-expanded={open}
                  onClick={toggle}
                  className={cn(navRow, size, 'flex-1 cursor-pointer border-0 bg-transparent pr-9 text-left', on && 'text-ink')}
                >
                  <Icon className={cn(icon, on ? 'text-brand' : 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
                  <span className="truncate">{g.label}</span>
                  {badge && !open ? <NavCount badge={badge} /> : null}
                  <ChevronRightIcon
                    className={cn('absolute right-3 size-4 text-faint transition-transform duration-150', open && 'rotate-90')}
                    aria-hidden="true"
                  />
                </button>
              ) : (
                <>
                  <Link to={g.items[0].to} className={cn(navRow, 'flex-1 pr-8', on && 'text-ink')}>
                    <Icon className={cn(icon, on ? 'text-brand' : 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
                    <span className="truncate">{g.label}</span>
                    {badge && !open ? <NavCount badge={badge} /> : null}
                  </Link>
                  <button
                    type="button"
                    aria-expanded={open}
                    onClick={toggle}
                    className="absolute top-[3px] right-[3px] flex size-6 cursor-pointer items-center justify-center rounded-[5px] border-0 bg-transparent p-0 text-faint transition-colors hover:bg-active hover:text-ink"
                  >
                    <ChevronRightIcon className={cn('size-3.5 transition-transform duration-150', open && 'rotate-90')} aria-hidden="true" />
                    <span className="sr-only">{open ? `Close ${g.label}` : `Open ${g.label}`}</span>
                  </button>
                </>
              )}
            </div>
            {open ? (
              <div className="relative flex flex-col gap-px">
                <span aria-hidden="true" className={cn('absolute top-1 bottom-1 w-px bg-divider', roomy ? 'left-[19px]' : 'left-[15px]')} />
                {g.items.map((it, k) => (
                  <NavLink
                    key={it.to}
                    to={it.to}
                    end={it.end}
                    className={({ isActive }) => cn(navRow, size, roomy ? 'pl-10' : 'pl-[33px]', isActive && navRowOn)}
                  >
                    <span className="truncate">{it.label}</span>
                    {badge && k === about ? <NavCount badge={badge} /> : null}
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
  // A customer's team on Floor's hosted service shows its plan; a self-hosted Floor says so. The
  // places that aren't a team's (All projects, the admin panel) have neither.
  const usage = useTeamUsage(!superAdmin && config.data?.hosted === true && !!mine)
  const plan = !current ? null : config.data && !config.data.hosted ? 'Self-hosted' : usage.data ? (usage.data.plan === 'paid' ? 'Paid' : 'Free') : null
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
export function ProjectPill({ project, wide = false }: { project: Project; wide?: boolean }) {
  return (
    <ScopeSwitcher
      project={project}
      trigger={
        <button
          type="button"
          className={cn(
            'flex min-w-0 cursor-pointer items-center gap-2 rounded-lg border border-border bg-active pr-2 pl-1.5 font-medium text-ink transition-colors hover:border-[color-mix(in_oklab,var(--ink)_16%,transparent)]',
            wide ? 'h-10 w-full text-left text-[15px]' : '-ml-1.5 h-[30px] shrink-0 text-[13.5px]',
          )}
        >
          <ProjectDot slug={project.slug} color={project.color} size={18} square />
          <span className={cn('truncate', wide && 'flex-1')}>{project.name}</span>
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
 * What the sidebar holds, on a wide screen and in the drawer: the team and search at the top, the
 * groups as a tree, and at the foot the assistant, docs, the environment and your account.
 */
function NavBody({
  scope,
  onSearch,
  assistant,
  roomy = false,
  close,
}: {
  scope: Scope
  onSearch: () => void
  /** The assistant's column (or sheet): whether it shows, and the button that shows or folds it. */
  assistant?: { open: boolean; toggle: () => void }
  /** The drawer's: taller rows, the project switcher (the pane header has it otherwise). */
  roomy?: boolean
  close?: React.ReactNode
}) {
  const badges = useBadges(scope.project)
  const top = scope.root ?? scope.project
  const size = roomy && navRowRoomy
  const icon = cn('shrink-0', roomy ? 'size-[18px]' : 'size-[15px]')
  return (
    <>
      <div className="flex h-11 shrink-0 items-center gap-1 pr-1 pl-2.5">
        <Link to={paths.home} title="Floor, all projects" className="flex size-7 shrink-0 items-center justify-center rounded-md no-underline">
          <FloorMark size={18} />
        </Link>
        <span aria-hidden="true" className="mr-0.5 text-[16px] font-light text-[color-mix(in_oklab,var(--faint)_60%,transparent)]">
          /
        </span>
        <TeamButton scope={scope} />
        {close}
      </div>
      {roomy && top ? (
        <div className="mx-2 mb-2 flex shrink-0">
          <ProjectPill project={top} wide />
        </div>
      ) : null}
      <button
        type="button"
        onClick={onSearch}
        className={cn(
          'mx-2 mb-2 flex shrink-0 cursor-pointer items-center gap-2 rounded-lg border border-[color-mix(in_oklab,var(--brand)_28%,transparent)] bg-[color-mix(in_oklab,var(--brand)_6%,transparent)] pr-[7px] pl-2.5 text-subtle transition-colors hover:border-[color-mix(in_oklab,var(--brand)_45%,transparent)] hover:text-ink',
          roomy ? 'h-10 text-[15px]' : 'h-8 text-[13px]',
        )}
      >
        <SearchIcon className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="flex-1 text-left">Search or run…</span>
        {roomy ? null : <Keys k="K" />}
      </button>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col px-1">
          <NavTree scope={scope} badges={badges} roomy={roomy} />
        </div>
      </ScrollArea>
      <div className="flex flex-col gap-px px-1 pt-1">
        {assistant ? (
          <button
            type="button"
            onClick={assistant.toggle}
            aria-pressed={assistant.open}
            className={cn(navRow, size, 'w-full cursor-pointer border-0 bg-transparent text-left', assistant.open && 'text-ink')}
          >
            <Sparkle className={icon} />
            <span className="flex-1">Ask Floor</span>
            {roomy ? null : <Keys k="J" />}
          </button>
        ) : null}
        <a href={DOCS} target="_blank" rel="noopener" className={cn(navRow, size)}>
          <BookOpenIcon className={cn(icon, 'text-muted-foreground')} strokeWidth={1.75} aria-hidden="true" />
          <span className="flex-1">Docs</span>
          <ArrowUpRightIcon className="size-3.5 shrink-0 text-faint" aria-hidden="true" />
          <span className="sr-only">, opens in a new tab</span>
        </a>
        <div className="mt-2 mb-1">
          <EnvCard scope={scope} />
        </div>
        <AccountMenu roomy={roomy} />
      </div>
    </>
  )
}

/** The sidebar on a wide screen (Graphite, round 3): it sits on the ground, beside the page's pane. */
export function SideNav(props: { scope: Scope; onSearch: () => void; assistant?: { open: boolean; toggle: () => void } }) {
  return (
    <aside className="flex w-[236px] shrink-0 flex-col gap-1">
      <NavBody {...props} />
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
  const { pathname } = useLocation()
  const leaf = usePaneCrumbValue()
  const stepper = usePaneStepperValue()
  const { project } = scope
  const top = scope.root ?? project
  // The pages no sidebar item leads to: New project, and your own account's.
  const outside = pathname === paths.newProject ? 'Projects' : pathname.startsWith('/settings/') ? 'Your account' : home
  const crumbs = [group?.label ?? (top ? 'Home' : outside), page && page !== group?.label ? page : undefined, leaf].filter(Boolean) as string[]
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
      <NotUpdating />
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

const barButton =
  'flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-card text-ink no-underline hover:bg-active'

/**
 * Below lg: a bar with the page's name over the project's, and the sidebar in a drawer from the
 * left. One thing's own page (a device, a deploy) gets a way back to its list instead.
 */
export function MobileBar({
  scope,
  page,
  onSearch,
  assistant,
}: {
  scope: Scope
  /** The page you're on: its name, and where it is, for the way back to it. */
  page?: { label: string; to: string }
  onSearch: () => void
  assistant?: { open: boolean; toggle: () => void }
}) {
  const home = useHomeName()
  const leaf = usePaneCrumbValue()
  const { pathname } = useLocation()
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const { project, root } = scope
  const top = root ?? project
  // Any navigation, from a link in the drawer or its switchers, closes it.
  const [at, setAt] = useState(pathname)
  if (at !== pathname) {
    setAt(pathname)
    setOpen(false)
  }
  const env = project && project.environment !== 'production' ? envName(project.environment) : null
  const isHome = !!top && page?.label === 'Home'
  const title = leaf ?? (isHome ? top.name : (page?.label ?? top?.name ?? home))
  const under = [leaf ? page?.label : isHome ? 'Home' : (top?.name ?? home), env].filter(Boolean).join(' · ')
  return (
    <header className="sticky top-0 z-30 flex min-h-16 items-center gap-2.5 border-b border-border bg-capsule px-3 py-2.5 backdrop-blur-md">
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogTrigger render={<button ref={button} type="button" className={barButton} />}>
          <MenuIcon className="size-[18px]" aria-hidden="true" />
          <span className="sr-only">Menu</span>
        </DialogTrigger>
        <DialogBackdrop className="fixed inset-0 z-40 bg-black/55 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards" />
        <DialogContent
          id="main-menu"
          aria-describedby={undefined}
          finalFocus={() => button.current}
          className="fixed inset-y-0 left-0 z-50 m-0 flex h-full max-h-none w-[320px] max-w-[88vw] flex-col gap-1 border-0 border-r border-border bg-background p-2 pb-3 shadow-xl outline-none data-open:animate-in data-open:slide-in-from-left data-closed:animate-out data-closed:slide-out-to-left data-closed:fill-mode-forwards"
        >
          <DialogTitle className="sr-only">Menu</DialogTitle>
          <NavBody
            scope={scope}
            roomy
            onSearch={() => {
              setOpen(false)
              onSearch()
            }}
            assistant={
              assistant && {
                open: assistant.open,
                toggle: () => {
                  setOpen(false)
                  assistant.toggle()
                },
              }
            }
            close={
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent text-muted-foreground hover:bg-active hover:text-ink"
              >
                <XIcon className="size-[18px]" aria-hidden="true" />
                <span className="sr-only">Close the menu</span>
              </button>
            }
          />
        </DialogContent>
      </Dialog>
      {leaf && page ? (
        <Link to={page.to} className={barButton}>
          <ArrowLeftIcon className="size-[18px]" aria-hidden="true" />
          <span className="sr-only">Back to {page.label}</span>
        </Link>
      ) : top ? (
        <ProjectDot slug={top.slug} color={top.color} size={40} square />
      ) : (
        <span aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-xl border border-border bg-card">
          <FloorMark size={20} />
        </span>
      )}
      <div className="flex min-w-0 flex-1 flex-col leading-tight">
        <span className="truncate text-[15px] font-medium text-heading">{title}</span>
        <span className={cn('truncate text-[13px]', env ? 'text-warning-ink' : 'text-muted-foreground')}>{under}</span>
      </div>
      {assistant ? (
        <button type="button" onClick={assistant.toggle} aria-pressed={assistant.open} className={barButton}>
          <Sparkle className="size-[18px]" />
          <span className="sr-only">Ask Floor</span>
        </button>
      ) : null}
      <button type="button" onClick={onSearch} className={barButton}>
        <SearchIcon className="size-[18px]" aria-hidden="true" />
        <span className="sr-only">Search</span>
      </button>
    </header>
  )
}
