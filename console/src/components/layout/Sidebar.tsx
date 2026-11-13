import { LogOutIcon, SearchIcon } from 'lucide-react'
import { NavLink } from 'react-router'

import { useAuth } from '@/lib/auth'
import { useAlerts, useDevices, useMe } from '@/lib/queries'
import { type Section, sections } from '@/lib/sections'
import { cn, initials } from '@/lib/utils'

function NavIcon({ d }: { d: string }) {
  return (
    <svg
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={d} />
    </svg>
  )
}

/** Counts that need someone: devices waiting for approval, alerts firing. */
function useBadges(): Partial<Record<Section['id'], { n: number; tone: 'brand' | 'danger'; label: string }>> {
  const devices = useDevices()
  const alerts = useAlerts()
  const waiting = devices.data?.filter((d) => d.status === 'pending').length ?? 0
  const firing = alerts.data?.active.filter((a) => a.state === 'firing').length ?? 0
  return {
    devices: waiting ? { n: waiting, tone: 'brand', label: `${waiting} waiting for approval` } : undefined,
    observability: firing ? { n: firing, tone: 'danger', label: `${firing} alerts firing` } : undefined,
  }
}

function NavItem({
  section,
  onNavigate,
  badge,
}: {
  section: Section
  onNavigate?: () => void
  badge?: { n: number; tone: 'brand' | 'danger'; label: string }
}) {
  return (
    <NavLink
      to={section.path}
      end={section.path === '/'}
      onClick={onNavigate}
      className={({ isActive }) =>
        cn(
          'flex items-center gap-2.5 rounded-md px-2.5 py-2 no-underline',
          isActive
            ? 'bg-accent font-bold text-accent-foreground'
            : 'font-medium text-foreground hover:bg-background',
        )
      }
    >
      <NavIcon d={section.icon} />
      <span className="flex-1">{section.label}</span>
      {badge ? (
        <span
          className={cn(
            'rounded-full px-1.5 text-xs font-bold text-white',
            badge.tone === 'danger' ? 'bg-destructive' : 'bg-primary',
          )}
        >
          {badge.n}
          <span className="sr-only">, {badge.label}</span>
        </span>
      ) : null}
      {section.phase ? (
        <span className="text-[11px] font-semibold text-muted-foreground">P{section.phase}</span>
      ) : null}
    </NavLink>
  )
}

export function Wordmark({ className }: { className?: string }) {
  return (
    <span className={cn('text-base leading-[1.1] font-extrabold tracking-[0.16em]', className)}>
      <span className="text-brand">IN</span>
      <span className="text-ink">LIGHTS</span>
    </span>
  )
}

/** Where this console is: from the host name, since a staging Floor looks like production. */
function environmentLabel(): 'Local' | 'Staging' | 'Production' {
  const host = window.location.hostname
  if (host === 'localhost' || host === '127.0.0.1' || host.endsWith('.localhost')) return 'Local'
  if (/(^|[.-])(staging|stage|preview|dev|test|qa)([.-]|$)/.test(host)) return 'Staging'
  return 'Production'
}

function useWho() {
  const me = useMe()
  if (me.data?.kind === 'user') {
    return { initials: initials(me.data.user.name), name: me.data.user.name, role: 'Platform operator' }
  }
  if (me.data?.kind === 'admin_token') {
    return { initials: 'AT', name: 'Admin token', role: 'Break-glass access' }
  }
  return { initials: '…', name: '…', role: '' }
}

export function Sidebar({ onNavigate, onSearch }: { onNavigate?: () => void; onSearch?: () => void }) {
  const { signOut } = useAuth()
  const who = useWho()
  const env = environmentLabel()
  const badges = useBadges()
  const group = (g: Section['group']) => sections.filter((s) => s.group === g)

  return (
    <nav aria-label="Main" className="flex min-h-full flex-col gap-1 px-3.5 py-5">
      <div className="flex items-center justify-between gap-2 px-2 pb-3.5">
        <div className="flex flex-col gap-0.5">
          <Wordmark />
          <span className="text-xs font-semibold tracking-[0.02em] text-muted-foreground">
            Floor console
          </span>
        </div>
        <span
          className={cn(
            'rounded-full border px-2 py-px text-xs font-semibold',
            env === 'Production'
              ? 'border-success-border bg-success-bg text-success'
              : env === 'Staging'
                ? 'border-warning-border bg-warning-bg text-warning-ink'
                : 'border-accent-border bg-accent text-accent-foreground',
          )}
        >
          {env}
        </span>
      </div>

      {onSearch ? (
        <button
          type="button"
          onClick={onSearch}
          className="mb-2 flex cursor-pointer items-center gap-2 rounded-md border border-border px-2.5 py-2 text-left text-muted-foreground hover:border-input hover:text-heading"
        >
          <SearchIcon className="size-4" aria-hidden="true" />
          <span className="flex-1">Search</span>
          <kbd className="font-mono text-xs">Ctrl K</kbd>
        </button>
      ) : null}

      {group('top').map((s) => (
        <NavItem key={s.id} section={s} onNavigate={onNavigate} badge={badges[s.id]} />
      ))}

      <div className="px-2.5 pt-4 pb-1 text-xs font-bold tracking-[0.04em] text-muted-foreground">
        BUILD
      </div>
      {group('build').map((s) => (
        <NavItem key={s.id} section={s} onNavigate={onNavigate} badge={badges[s.id]} />
      ))}

      <div className="px-2.5 pt-4 pb-1 text-xs font-bold tracking-[0.04em] text-muted-foreground">
        OPERATE
      </div>
      {group('operate').map((s) => (
        <NavItem key={s.id} section={s} onNavigate={onNavigate} badge={badges[s.id]} />
      ))}

      <div className="mt-auto flex items-center gap-2.5 border-t border-divider px-2.5 pt-4">
        <span className="flex size-8 shrink-0 items-center justify-center rounded-full bg-accent text-xs font-bold text-accent-foreground">
          {who.initials}
        </span>
        <div className="min-w-0 flex-1 leading-[1.3]">
          <div className="truncate text-[13px] font-semibold text-heading">{who.name}</div>
          <div className="truncate text-xs text-muted-foreground">{who.role}</div>
        </div>
        <button
          type="button"
          onClick={signOut}
          className="cursor-pointer rounded-sm p-1.5 text-muted-foreground hover:bg-muted hover:text-heading"
          title="Sign out"
        >
          <LogOutIcon className="size-4" aria-hidden="true" />
          <span className="sr-only">Sign out</span>
        </button>
      </div>
    </nav>
  )
}
