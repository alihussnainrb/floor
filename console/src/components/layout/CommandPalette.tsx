import { SearchIcon } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router'

import { Dialog, DialogTitle } from '@/components/ui/dialog'
import { ScrollArea } from '@/components/ui/scroll-area'
import { adminGroups, consoleGroups, projectGroups, teamGroups } from '@/lib/nav'
import { paths } from '@/lib/paths'
import { useDevices, useEarlyAccessOn, useProjects, useSuperAdmin, useUsers } from '@/lib/queries'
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
  const earlyAccess = useEarlyAccessOn(superAdmin === true)
  // Devices and people across Floor are for super admins to search.
  const devices = useDevices(superAdmin === true)
  const users = useUsers(superAdmin === true)
  const [active, setActive] = useState(0)

  const items = useMemo<Item[]>(() => {
    const query = q.trim().toLowerCase()
    const out: Item[] = []
    const here = slug ? projects.data?.find((p) => p.slug === slug) : undefined
    const pages = [
      ...(slug ? projectGroups(slug, slug, superAdmin === false).map((g) => ({ g, where: here?.name ?? slug })) : []),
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
            label: p.parent ? `${p.name} · ${p.environment}` : p.name,
            hint: p.slug,
            to: paths.project(p.slug),
          })
        }
      }
      for (const d of devices.data ?? []) {
        if (matches(query, d.hardware_id, d.name)) {
          out.push({
            id: `d-${d.id}`,
            group: 'Devices',
            label: d.name || d.hardware_id,
            hint: `${d.project} · ${d.status === 'pending' ? 'waiting to join' : d.status}`,
            to: paths.device(d.project, d.id),
          })
        }
      }
      for (const u of users.data ?? []) {
        if (matches(query, u.email, u.name)) {
          out.push({ id: `u-${u.id}`, group: 'People', label: u.name, hint: u.email, to: paths.person(u.id) })
        }
      }
    }
    return out.slice(0, 40)
  }, [q, slug, superAdmin, earlyAccess, projects.data, devices.data, users.data])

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
                <div className="px-2.5 pt-2 pb-1 text-[13px] font-medium tracking-[0.06em] text-muted-foreground uppercase">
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
                  'flex cursor-pointer items-center justify-between gap-3 rounded-lg px-2.5 py-2',
                  i === active ? 'bg-accent' : '',
                )}
              >
                <span className="min-w-0 truncate">
                  <span className="font-medium text-heading">{it.label}</span>
                  {it.hint ? <span className="text-subtle"> · {it.hint}</span> : null}
                </span>
                {it.keys ? (
                  <kbd className="shrink-0 font-mono text-xs text-muted-foreground">{it.keys}</kbd>
                ) : i === active ? (
                  <span className="shrink-0 font-medium text-accent-foreground" aria-hidden="true">
                    ↵
                  </span>
                ) : null}
              </div>
            </div>
          )
        })}
      </div>
    </ScrollArea>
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
        <DialogBackdrop className="fixed inset-0 z-50 bg-navy/45 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards" />
        <DialogContent
          aria-describedby={undefined}
          initialFocus={() => input.current}
          className="fixed top-[12vh] left-1/2 z-50 m-0 w-[calc(100%-2rem)] max-w-[640px] -translate-x-1/2 overflow-hidden rounded-2xl border-0 bg-white p-0 shadow-2xl outline-none data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0 data-closed:fill-mode-forwards"
        >
          <DialogTitle className="sr-only">Go to anything</DialogTitle>
          <div className="flex items-center gap-2.5 border-b border-divider px-4 py-3">
            <SearchIcon className="size-5 shrink-0 text-muted-foreground" aria-hidden="true" />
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
              placeholder="Search projects, devices, people…"
              className="min-w-0 flex-1 border-0 bg-transparent text-base text-heading outline-none"
            />
            <kbd className="rounded-sm border border-border px-1.5 font-mono text-xs text-subtle">Esc</kbd>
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
          <div className="flex flex-wrap gap-3.5 border-t border-divider px-4 py-2.5 text-[13px] text-subtle">
            <span>↑↓ move</span>
            <span>↵ open</span>
            <span>Ctrl K anywhere</span>
            <span>/ searches the page</span>
            <span>g then a letter goes to a page</span>
          </div>
        </DialogContent>
    </Dialog>
  )
}
