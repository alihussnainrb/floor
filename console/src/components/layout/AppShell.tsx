import { useEffect, useRef, useState } from 'react'
import { Link, NavLink, Outlet, useLocation, useNavigate } from 'react-router'

import { CommandPalette, GO_KEYS } from '@/components/layout/CommandPalette'
import { TopBar } from '@/components/layout/TopBar'
import { type NavGroup, activeGroup, floorGroups, projectGroups } from '@/lib/nav'
import { paths } from '@/lib/paths'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

/** Keys that belong to what has focus: a field, or a Select/menu/listbox doing typeahead. */
function typing(e: KeyboardEvent) {
  const t = e.target as HTMLElement | null
  if (!t) return false
  if (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName)) return true
  return !!t.closest('[role="combobox"], [role="listbox"], [role="option"], [role="menu"], [role="menuitem"]')
}

/**
 * A dialog, sheet or menu is open: shortcuts would act on the page under it. The navigation
 * drawer doesn't count when `exceptMenu` (Ctrl+K closes it and opens the palette).
 */
function overlayOpen(exceptMenu = false) {
  const open = document.querySelectorAll(
    '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="menu"][data-state="open"], [role="listbox"][data-state="open"]',
  )
  return Array.from(open).some((el) => !(exceptMenu && el.id === 'main-menu'))
}

/** Ctrl/Cmd+K opens the palette; `/` focuses the page's search; `g` then a letter navigates. */
function useShortcuts(openPalette: () => void, slug: string | undefined) {
  const navigate = useNavigate()
  const pendingG = useRef(0)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        if (overlayOpen(true)) return
        e.preventDefault()
        openPalette()
        return
      }
      if (overlayOpen()) return
      if (typing(e) || e.ctrlKey || e.metaKey || e.altKey) return
      if (e.key === '/') {
        const search = document.querySelector<HTMLInputElement>('main input[type="search"]')
        if (search) {
          e.preventDefault()
          search.focus()
        }
        return
      }
      if (e.key === 'g') {
        pendingG.current = Date.now()
        return
      }
      const go = GO_KEYS[e.key]
      if (Date.now() - pendingG.current < 1200 && go) {
        pendingG.current = 0
        const to = go(slug)
        if (to) navigate(to)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [navigate, openPalette, slug])
}

/** A group's pages, down the side on wide screens and as a row of pills on a phone. */
function GroupMenu({ group }: { group: NavGroup }) {
  return (
    <nav aria-label={group.label} className="flex flex-[1_1_220px] flex-col gap-1 lg:sticky lg:top-[92px] lg:max-w-[260px]">
      <span className="hidden px-3 pt-1 pb-2 text-xs font-extrabold tracking-[0.06em] text-muted-foreground uppercase lg:block">
        {group.label}
      </span>
      <div className="flex flex-wrap gap-2 lg:flex-col lg:gap-0.5">
        {group.items.map((it) => (
          <NavLink
            key={it.to}
            to={it.to}
            end={it.end}
            className={({ isActive }) =>
              cn(
                'flex min-h-10 items-center rounded-full border px-3.5 text-sm font-bold no-underline lg:rounded-[10px] lg:border-transparent lg:px-3',
                isActive
                  ? 'border-border bg-white text-ink shadow-[0_1px_2px_rgba(6,18,27,.08)] lg:border-border'
                  : 'border-border bg-white text-foreground hover:text-ink lg:bg-transparent lg:hover:bg-divider',
              )
            }
          >
            {it.label}
          </NavLink>
        ))}
      </div>
    </nav>
  )
}

function MissingProject({ slug }: { slug: string }) {
  return (
    <div className="flex flex-col items-start gap-3 py-10">
      <h1 className="m-0 text-2xl font-extrabold text-ink">There's no project “{slug}”</h1>
      <p className="m-0 text-subtle">It may have been deleted, or the link has a typo.</p>
      <Link to={paths.home} className="font-bold no-underline">
        Back to Floor
      </Link>
    </div>
  )
}

export function AppShell() {
  const { pathname } = useLocation()
  const { slug, project, root, environments, missing } = useScopedProject()
  const groups = slug ? projectGroups(slug, root?.slug) : floorGroups
  const group = activeGroup(groups, pathname)
  const [paletteOpen, setPaletteOpen] = useState(false)
  useShortcuts(() => setPaletteOpen(true), slug)

  const side = group && group.items.length > 1
  return (
    <div className="flex min-h-screen flex-col bg-background">
      <TopBar
        project={project}
        root={root}
        environments={environments}
        groups={groups}
        onSearch={() => setPaletteOpen(true)}
      />
      <div className="mx-auto w-full max-w-[1320px] px-4 pt-6 pb-12 sm:px-6">
        {missing && slug ? (
          <MissingProject slug={slug} />
        ) : (
          <div className="flex flex-wrap items-start gap-6">
            {side ? <GroupMenu group={group} /> : null}
            <main className="flex min-w-0 flex-[999_1_640px] flex-col gap-6">
              {project?.parent ? (
                <p className="m-0 rounded-[14px] border border-warning-border bg-warning-bg px-[18px] py-3.5 text-sm text-warning-ink">
                  <b>This is {project.environment}.</b> It has its own database, devices, files and secrets. Nothing here
                  touches production.
                </p>
              ) : null}
              {/* A new project starts its pages afresh: filters and open panels don't carry over. */}
              <Outlet key={slug ?? 'floor'} />
            </main>
          </div>
        )}
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  )
}
