import type * as React from 'react'
import { envName } from '@/components/layout/ScopeSwitcher'
import { SearchIcon } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router'

import { Dialog, DialogTitle } from '@/components/ui/dialog'
import { ScrollArea } from '@/components/ui/scroll-area'
import { adminGroups, consoleGroups, projectGroups, teamGroups } from '@/lib/nav'
import { useDebounced } from '@/lib/debounce'
import { paths } from '@/lib/paths'
import { useDevicePage, useEarlyAccessOn, useFloorTeam, useProjects, useSuperAdmin, useUsers } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn } from '@/lib/utils'
import { DialogBackdrop, DialogContent } from '@ui-sdk/react/dialog'

interface Item {
  id: string
  group: string
  label: string
  hint?: string
  to: string
  keys?: string
}

type Go = (slug: string | undefined) => string | undefined

/** `g` then a key goes to a page: in the project you're in, or Floor's own. */
export const GO_KEYS: Record<string, Go> = {
  h: (s) => (s ? paths.project(s) : paths.home),
  f: () => paths.home,
  d: (s) => (s ? paths.devices(s) : undefined),
  r: (s) => (s ? paths.releases(s) : undefined),
  c: (s) => (s ? paths.cameras(s) : undefined),
  y: (s) => (s ? paths.deploys(s) : undefined),
  t: (s) => (s ? paths.database(s) : undefined),
  m: (s) => (s ? paths.providers(s) : undefined),
  l: (s) => (s ? paths.logs(s) : paths.watch),
  p: () => paths.people,
  u: () => paths.audit,
  s: (s) => (s ? paths.projectSettings(s) : paths.settings),
}

function keyFor(to: string, slug: string | undefined) {
  const k = Object.entries(GO_KEYS).find(([, go]) => go(slug) === to)?.[0]
  return k ? `g ${k}` : undefined
}

function matches(q: string, ...fields: (string | undefined)[]) {
  return fields.some((f) => f?.toLowerCase().includes(q))
}

/** What the palette finds: pages, then projects, devices and people. */
function Results({
  q,
  onPick,
  onActive,
}: {
  q: string
  onPick: (it: Item) => void
  /** The active result's element id (or none), for the search box's aria-activedescendant. */
  onActive: (id: string | undefined) => void
}) {
  const slug = useProjectSlug()
  const projects = useProjects()
  const superAdmin = useSuperAdmin()
  const floorTeam = useFloorTeam()
  const earlyAccess = useEarlyAccessOn(superAdmin === true)
  // Devices and people across Floor are for super admins to search.
  const typed = useDebounced(q.trim())
  const devices = useDevicePage(undefined, { search: typed, limit: 20 }, superAdmin === true && !!typed)
  const users = useUsers(superAdmin === true)
  const [active, setActive] = useState(0)

  const items = useMemo<Item[]>(() => {
    const query = q.trim().toLowerCase()
    const out: Item[] = []
    const here = slug ? projects.data?.find((p) => p.slug === slug) : undefined
    const pages = [
      ...(slug ? projectGroups(slug, slug, superAdmin === false && !floorTeam).map((g) => ({ g, where: here?.name ?? slug })) : []),
      ...(superAdmin === false ? teamGroups : consoleGroups.filter((g) => g.id !== 'admin')).map((g) => ({
        g,
        where: superAdmin === false ? 'Your team' : 'Projects',
      })),
      ...(superAdmin === true ? adminGroups(earlyAccess === true).map((g) => ({ g, where: 'Admin' })) : []),
    ]
    for (const { g, where } of pages) {
      for (const it of g.items) {
        const label = it.label === g.label || g.items.length === 1 ? it.label : `${g.label} › ${it.label}`
        if (!query || matches(query, label, g.label)) {
          out.push({ id: `s-${it.to}`, group: `Go to · ${where}`, label, to: it.to, keys: keyFor(it.to, slug) })
        }
      }
    }
    if (query) {
      for (const p of projects.data ?? []) {
        if (matches(query, p.slug, p.name, ...p.hostnames)) {
          out.push({
            id: `p-${p.slug}`,
            group: 'Projects',
            label: p.parent ? `${p.name} · ${envName(p.environment)}` : p.name,
            hint: p.slug,
            to: paths.project(p.slug),
          })
        }
      }
      for (const d of devices.data?.devices ?? []) {
        out.push({
          id: `d-${d.id}`,
          group: 'Devices',
          label: d.name || d.hardware_id,
          hint: `${d.project} · ${d.status === 'pending' ? 'waiting to join' : d.status}`,
          to: paths.device(d.project, d.id),
        })
      }
      for (const u of users.data ?? []) {
        if (matches(query, u.email, u.name)) {
          out.push({ id: `u-${u.id}`, group: 'People', label: u.name, hint: u.email, to: paths.person(u.id) })
        }
      }
    }
    return out.slice(0, 40)
  }, [q, slug, superAdmin, floorTeam, earlyAccess, projects.data, devices.data, users.data])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault()
        setActive((a) => Math.min(a + 1, items.length - 1))
      } else if (e.key === 'ArrowUp') {
        e.preventDefault()
        setActive((a) => Math.max(a - 1, 0))
      } else if (e.key === 'Enter' && items[active]) {
        e.preventDefault()
        onPick(items[active])
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [items, active, onPick])

  useEffect(() => {
    document.getElementById(`cp-${items[active]?.id}`)?.scrollIntoView({ block: 'nearest' })
    onActive(items[active] ? `cp-${items[active].id}` : undefined)
  }, [active, items, onActive])
  useEffect(() => () => onActive(undefined), [onActive])

  if (items.length === 0) {
    return <p className="m-0 px-4 py-6 text-center text-muted-foreground">Nothing matches “{q}”.</p>
  }
  let lastGroup = ''
  return (
    <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[min(380px,60vh)]">
      <div
        role="listbox"
        aria-label="Results"
        id="cp-results"
        className="p-1.5"
      >
        {items.map((it, i) => {
          const head = it.group !== lastGroup
          lastGroup = it.group
          return (
            <div key={it.id}>
              {head ? (
                <div className="flex h-7 items-end px-2.5 pb-1 text-[12px] font-medium text-faint">
                  {it.group}
                </div>
              ) : null}
              <div
                id={`cp-${it.id}`}
                role="option"
                aria-selected={i === active}
                onMouseEnter={() => setActive(i)}
                onClick={() => onPick(it)}
                className={cn(
                  'flex min-h-10 cursor-pointer items-center justify-between gap-3 rounded-[9px] border px-2.5 py-1.5 transition-colors',
                  i === active ? 'border-accent-border bg-accent' : 'border-transparent',
                )}
              >
                <span className="min-w-0 truncate">
                  <span className="font-medium text-heading">{it.label}</span>
                  {it.hint ? <span className="text-muted-foreground"> · {it.hint}</span> : null}
                </span>
                {it.keys ? (
                  <kbd className="shrink-0 rounded-[5px] bg-active px-1.5 py-0.5 font-sans text-[11px] font-medium text-subtle">{it.keys}</kbd>
                ) : i === active ? (
                  <Key>↵</Key>
                ) : null}
              </div>
            </div>
          )
        })}
      </div>
    </ScrollArea>
  )
}

/** A key, as the command menu shows one. */
function Key({ children }: { children: React.ReactNode }) {
  return (
    <kbd aria-hidden="true" className="inline-flex h-5 min-w-5 shrink-0 items-center justify-center rounded-[5px] border border-border bg-active px-1 font-sans text-[11px] font-medium text-subtle">
      {children}
    </kbd>
  )
}

/** Ctrl/Cmd+K: go to any page, project, device or person. */
export function CommandPalette({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const [q, setQ] = useState('')
  // Focus stays in the search box; screen readers follow the active result through it.
  const [activeId, setActiveId] = useState<string | undefined>(undefined)
  const navigate = useNavigate()
  const input = useRef<HTMLInputElement>(null)

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        if (!o) setQ('')
        onOpenChange(o)
      }}
    >
        <DialogBackdrop className="fixed inset-0 z-50 bg-black/55 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards" />
        <DialogContent
          aria-describedby={undefined}
          initialFocus={() => input.current}
          className="fixed top-[12vh] left-1/2 z-50 m-0 w-[calc(100%-2rem)] max-w-[660px] -translate-x-1/2 overflow-hidden rounded-[14px] border border-[color-mix(in_oklab,var(--border)_60%,var(--ink)_10%)] bg-popover p-0 shadow-[var(--float-shadow),0_0_120px_-40px_color-mix(in_oklab,var(--brand)_45%,transparent)] outline-none data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards"
        >
          <DialogTitle className="sr-only">Go to anything</DialogTitle>
          <div className="flex h-14 items-center gap-3 border-b border-divider px-[18px]">
            <SearchIcon className="size-[18px] shrink-0 text-muted-foreground" aria-hidden="true" />
            <input
              ref={input}
              value={q}
              onChange={(e) => setQ(e.target.value)}
              aria-label="Search Floor"
              role="combobox"
              aria-autocomplete="list"
              aria-expanded={activeId !== undefined}
              aria-controls="cp-results"
              aria-activedescendant={activeId}
              placeholder="Search projects, devices, people, pages…"
              className="min-w-0 flex-1 border-0 bg-transparent text-[16px] text-heading caret-[var(--brand)] outline-none placeholder:text-faint"
            />
            <kbd className="rounded-[5px] bg-active px-1.5 py-0.5 font-sans text-[11px] font-medium text-subtle">Esc</kbd>
          </div>
          {open ? (
            <Results
              // A new search starts at its first result.
              key={q}
              q={q}
              onActive={setActiveId}
              onPick={(it) => {
                setQ('')
                onOpenChange(false)
                navigate(it.to)
              }}
            />
          ) : null}
          <div className="flex h-10 flex-wrap items-center gap-4 border-t border-divider px-[18px] text-[12px] text-faint">
            <span className="flex items-center gap-1.5"><Key>↵</Key>Open</span>
            <span className="flex items-center gap-1.5"><Key>↑↓</Key>Move</span>
            <span className="flex items-center gap-1.5"><Key>/</Key>Search the page</span>
            <span className="ml-auto flex items-center gap-1.5"><Key>g</Key>then a letter goes to a page</span>
          </div>
        </DialogContent>
    </Dialog>
  )
}
