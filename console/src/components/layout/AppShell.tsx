import { useCallback, useEffect, useRef, useState } from 'react'
import { Link, Outlet, useLocation, useNavigate } from 'react-router'

import { CommandPalette, GO_KEYS } from '@/components/layout/CommandPalette'
import { MobileBar, Sidebar } from '@/components/layout/Sidebar'
import { useMediaQuery } from '@/lib/media'
import { floorGroups, projectGroups } from '@/lib/nav'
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

const FOLDED_KEY = 'floor.sidebar.folded'

/** Whether the wide-screen sidebar is folded to icons, remembered in this browser. */
function useFolded(): [boolean, (folded: boolean) => void] {
  const [folded, setFolded] = useState(() => {
    try {
      return localStorage.getItem(FOLDED_KEY) === '1'
    } catch {
      return false
    }
  })
  const set = (f: boolean) => {
    setFolded(f)
    try {
      if (f) localStorage.setItem(FOLDED_KEY, '1')
      else localStorage.removeItem(FOLDED_KEY)
    } catch {
      // Private window or blocked storage: it just isn't remembered.
    }
  }
  return [folded, set]
}

export function AppShell() {
  const { slug, project, root, environments, missing } = useScopedProject()
  const groups = slug ? projectGroups(slug, root?.slug) : floorGroups
  const scope = { project, root, environments: environments ?? [], groups }
  const [paletteOpen, setPaletteOpen] = useState(false)
  const openPalette = useCallback(() => setPaletteOpen(true), [])
  useShortcuts(openPalette, slug)
  const wide = useMediaQuery('(min-width: 1024px)')
  const [folded, setFolded] = useFolded()
  // The live map uses the whole width; other pages keep a readable column.
  const { pathname } = useLocation()
  const fullWidth = slug !== undefined && pathname === paths.map(slug)

  return (
    <div className="flex min-h-screen bg-background">
      {/* A new scope starts its menu afresh: which groups are open doesn't carry over. */}
      {wide ? <Sidebar key={slug ?? 'floor'} scope={scope} folded={folded} onFold={setFolded} onSearch={openPalette} /> : null}
      <div className="flex min-w-0 flex-1 flex-col">
        {wide ? null : <MobileBar key={slug ?? 'floor'} scope={scope} onSearch={openPalette} />}
        <div className={cn('mx-auto w-full px-4 pt-6 pb-12 sm:px-6 lg:px-8', fullWidth ? null : 'max-w-[1240px]')}>
          {missing && slug ? (
            <MissingProject slug={slug} />
          ) : (
            <main className="flex min-w-0 flex-col gap-6">
              {project?.parent ? (
                <p className="m-0 rounded-[14px] border border-warning-border bg-warning-bg px-[18px] py-3.5 text-sm text-warning-ink">
                  <b>This is {project.environment}.</b> It has its own database, devices, files and secrets. Nothing here
                  touches production.
                </p>
              ) : null}
              {/* A new project starts its pages afresh: filters and open panels don't carry over. */}
              <Outlet key={slug ?? 'floor'} />
            </main>
          )}
        </div>
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  )
}
