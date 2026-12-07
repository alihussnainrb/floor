import {
  ArrowUpRightIcon,
  BookOpenIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  ChevronsUpDownIcon,
  LogOutIcon,
  MenuIcon,
  SearchIcon,
  UserIcon,
  XIcon,
} from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { type CSSProperties, useRef, useState } from 'react'
import { Link, NavLink, useLocation } from 'react-router'

import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'
import { EnvSwitcher, ScopeSwitcher, envDot, envName, envShort } from '@/components/layout/ScopeSwitcher'
import { Sparkle } from '@/components/assistant/Sparkle'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { Project } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { FLOOR_COLOR, bandBackground, deepColor, projectColor } from '@/lib/colors'
import { FLOOR_DOCS } from '@/lib/floor'
import { type NavGroup, activeGroup } from '@/lib/nav'
import { paths } from '@/lib/paths'
import { useAlerts, useHomeName, useMe, usePendingDevices, useSuperAdmin } from '@/lib/queries'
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
  return {
    fleet: project && waiting ? { n: waiting, label: `${waiting} waiting to join` } : undefined,
    watch: firing ? { n: firing, label: `${firing} going off` } : undefined,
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
      className="flex size-[34px] shrink-0 items-center justify-center rounded-full border border-accent-border bg-accent text-[13px] font-medium text-accent-foreground"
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
              <span className="truncate text-[14px] font-medium text-heading">{who.name}</span>
              <span className="truncate text-[13px] text-muted-foreground">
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
  'flex min-h-[34px] items-center gap-2.5 rounded-[9px] px-2.5 text-[15px] font-medium text-foreground no-underline hover:bg-muted hover:text-ink'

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
      <kbd className="rounded-md border border-border bg-white px-1.5 font-sans text-[12px] font-medium text-subtle">Ctrl K</kbd>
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

/** A 40px circle in a rail capsule: the current one gets the active tint. */
const railButton =
  'relative flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent p-0 text-muted-foreground no-underline transition-colors hover:bg-active hover:text-ink'

/** A floating capsule of rail buttons: white at 80%, a hairline, fully round. */
const capsule = 'flex flex-col items-center gap-1 rounded-full border border-border bg-capsule p-[5px] backdrop-blur-sm'

/**
 * The rail on a wide screen (calm pass, after the reference): no column, three floating capsules.
 * The top one is Floor's mark (home) and the project, which switches; the middle one the groups,
 * each opening its first page (its other pages are the folder tabs above the panel); the bottom
 * one docs, search and your account.
 */
export function CapsuleRail({
  scope,
  onSearch,
  assistant,
}: {
  scope: Scope
  onSearch: () => void
  /** The assistant's column (or sheet): whether it shows, and the button that shows or folds it. */
  assistant?: { open: boolean; toggle: () => void }
}) {
  const home = useHomeName()
  const look = useLook(scope)
  const { pathname } = useLocation()
  const { project, root, environments, groups } = scope
  const top = root ?? project
  const current = activeGroup(groups, pathname)
  const badges = useBadges(project)
  const color = top ? projectColor(top.slug, top.color) : FLOOR_COLOR
  return (
    <ScrollArea className="z-30 w-14 shrink-0">
      {/* At least the rail's height, so the last capsule (mt-auto) sits at the bottom. */}
      <aside className="flex min-h-[calc(100dvh-1.5rem)] flex-col gap-3">
        <div className={capsule}>
          <Link to={paths.home} title="Floor" className={railButton}>
            <FloorMark size={22} tone="ink" light={color} />
            <span className="sr-only">Floor, all projects</span>
          </Link>
          <ScopeSwitcher
            project={top}
            side="right"
            trigger={
              <button
                type="button"
                title={top ? `${top.name}: switch` : 'Switch to a project'}
                className={cn(railButton, 'transition-none', top ? 'text-[13px] font-medium text-white uppercase hover:text-white' : 'bg-active text-ink')}
                style={top ? { background: look.band } : undefined}
              >
                {top ? top.slug.slice(0, 2) : <ChevronsUpDownIcon className="size-[18px]" aria-hidden="true" />}
                {look.striped ? (
                  <span aria-hidden="true" className="absolute -top-px -right-px size-[11px] rounded-full border-2 border-white bg-[#f79009]" />
                ) : null}
                <span className="sr-only">{top ? `${top.name}, switch project` : `${home}, switch to a project`}</span>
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
                <button
                  type="button"
                  title={`${envName(project.environment)}: switch environment`}
                  className="group flex h-8 w-10 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent p-0"
                >
                  <span
                    aria-hidden="true"
                    className={cn(
                      'inline-flex h-[22px] min-w-[38px] items-center justify-center rounded-full border px-1.5 text-[11px] leading-none font-semibold tracking-[0.01em] transition-colors',
                      project.environment === 'production'
                        ? 'border-success-border bg-success-bg text-success group-hover:border-success'
                        : 'border-warning-border bg-warning-bg text-warning-ink group-hover:border-warning',
                      'group-data-[state=open]:ring-2 group-data-[state=open]:ring-ring/30',
                    )}
                  >
                    {envShort(project.environment)}
                  </span>
                  <span className="sr-only">Environment: {envName(project.environment)}, switch</span>
                </button>
              }
            />
          ) : null}
        </div>
        <nav aria-label={project ? project.name : home} className={capsule}>
          {groups.map((g) => {
            const Icon = g.icon
            const on = g === current
            const badge = badges[g.id]
            return (
              <Link
                key={g.id}
                to={g.items[0].to}
                title={g.label}
                aria-current={on ? 'page' : undefined}
                className={cn(railButton, on && 'bg-active text-ink')}
              >
                <Icon className="size-[19px]" strokeWidth={1.75} aria-hidden="true" />
                {badge ? (
                  <span aria-hidden="true" className="absolute top-[7px] right-[7px] size-2 rounded-full border-[1.5px] border-white bg-[#f79009]" />
                ) : null}
                <span className="sr-only">{`${g.label}${badge ? `, ${badge.label}` : ''}`}</span>
              </Link>
            )
          })}
        </nav>
        <div className={cn(capsule, 'mt-auto')}>
          <a href={DOCS} target="_blank" rel="noopener" title="Docs" className={railButton}>
            <BookOpenIcon className="size-[19px]" strokeWidth={1.75} aria-hidden="true" />
            <span className="sr-only">Docs, opens in a new tab</span>
          </a>
          <button type="button" onClick={onSearch} title="Search (Ctrl K)" className={railButton}>
            <SearchIcon className="size-[19px]" strokeWidth={1.75} aria-hidden="true" />
            <span className="sr-only">Search (Ctrl K)</span>
          </button>
          {assistant ? (
            <button
              type="button"
              onClick={assistant.toggle}
              aria-pressed={assistant.open}
              title={assistant.open ? 'Fold the assistant' : 'Assistant'}
              className={cn(railButton, assistant.open && 'bg-active text-ink')}
            >
              <Sparkle className="size-[19px]" />
              <span className="sr-only">Assistant</span>
            </button>
          ) : null}
          <AccountMenu variant="icon" />
        </div>
      </aside>
    </ScrollArea>
  )
}

/**
 * Where you are, at the right of the folder tabs: Floor / the project, and the environment as a
 * pill that switches.
 */
export function ScopeCrumb({ scope, assistant }: { scope: Scope; assistant?: { open: boolean; toggle: () => void } }) {
  const home = useHomeName()
  const { project, root, environments } = scope
  const top = root ?? project
  const prod = !project || project.environment === 'production'
  return (
    <div className="ml-auto flex min-w-0 items-center gap-2.5 py-2 pl-3 text-[13px] text-muted-foreground">
      <span className="flex min-w-0 items-center gap-1.5">
        {top ? (
          <>
            <Link to={paths.home} className="text-muted-foreground no-underline hover:text-ink">
              Floor
            </Link>
            <span aria-hidden="true">/</span>
          </>
        ) : null}
        <span className="truncate font-medium text-foreground">{top ? top.name : home}</span>
      </span>
      {project && root ? (
        <EnvSwitcher
          project={project}
          root={root}
          environments={environments}
          trigger={
            <button
              type="button"
              className={cn(
                'flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-[13px] font-medium',
                prod ? 'border-border bg-white/70 text-foreground hover:bg-white' : 'border-warning-border bg-warning-bg text-warning-ink',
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
      {assistant ? (
        <button
          type="button"
          onClick={assistant.toggle}
          aria-pressed={assistant.open}
          title={assistant.open ? 'Fold the assistant' : 'Open the assistant'}
          className={cn(
            'flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-3 text-[13px] font-medium',
            assistant.open ? 'border-transparent bg-active text-ink' : 'border-border bg-white/70 text-foreground hover:bg-white',
          )}
        >
          <Sparkle className="size-4" />
          Assistant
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
      <DialogPrimitive.Root open={open} onOpenChange={setOpen}>
        <DialogPrimitive.Trigger asChild>
          <button
            ref={button}
            type="button"
            className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-white text-ink hover:bg-active"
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
              close={{ label: 'Close the menu', onClick: () => setOpen(false) }}
              onSearch={() => {
                setOpen(false)
                onSearch()
              }}
              onNavigate={() => setOpen(false)}
            />
          </DialogPrimitive.Content>
        </DialogPrimitive.Portal>
      </DialogPrimitive.Root>
      {root ?? project ? (
        <span aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-full text-[13px] font-medium text-white uppercase" style={{ background: look.band }}>
          {(root ?? project)?.slug.slice(0, 2)}
        </span>
      ) : (
        <span aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-full border border-border bg-white">
          <FloorMark size={22} tone="ink" />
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
          className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-white text-ink hover:bg-active"
        >
          <Sparkle className="size-[18px]" />
          <span className="sr-only">Assistant</span>
        </button>
      ) : null}
      <button
        type="button"
        onClick={onSearch}
        className="flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-full border border-border bg-white text-ink hover:bg-active"
      >
        <SearchIcon className="size-[18px]" aria-hidden="true" />
        <span className="sr-only">Search (Ctrl K)</span>
      </button>
    </header>
  )
}
