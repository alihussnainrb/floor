import { MenuIcon } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useEffect, useRef, useState } from 'react'
import { Outlet, useNavigate } from 'react-router'

import { CommandPalette, GO_KEYS } from '@/components/layout/CommandPalette'
import { Sidebar, Wordmark } from '@/components/layout/Sidebar'
import { useMediaQuery } from '@/lib/media'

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
function useShortcuts(openPalette: () => void) {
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
      if (Date.now() - pendingG.current < 1200 && GO_KEYS[e.key]) {
        pendingG.current = 0
        navigate(GO_KEYS[e.key])
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [navigate, openPalette])
}

export function AppShell() {
  const wide = useMediaQuery('(min-width: 1024px)')
  const [menuOpen, setMenuOpen] = useState(false)
  const menuButton = useRef<HTMLButtonElement>(null)
  const [paletteOpen, setPaletteOpen] = useState(false)
  useShortcuts(() => {
    setMenuOpen(false)
    setPaletteOpen(true)
  })
  const openSearch = () => {
    setMenuOpen(false)
    setPaletteOpen(true)
  }

  return (
    <div className="flex min-h-screen bg-background">
      {wide ? (
        <aside className="sticky top-0 h-screen w-[248px] shrink-0 overflow-y-auto border-r border-border bg-white">
          <Sidebar onSearch={openSearch} />
        </aside>
      ) : (
        // Below lg the sidebar is a real drawer: focus moves in and stays, Esc closes it, and
        // closed it's gone from the tab order and the screen reader's tree.
        <DialogPrimitive.Root open={menuOpen} onOpenChange={setMenuOpen}>
          <DialogPrimitive.Portal>
            <DialogPrimitive.Overlay className="fixed inset-0 z-40 bg-navy/45 data-[state=open]:animate-in data-[state=open]:fade-in-0" />
            <DialogPrimitive.Content
              id="main-menu"
              aria-describedby={undefined}
              // Closed, focus goes back to the button that opened it.
              onCloseAutoFocus={(e) => {
                e.preventDefault()
                menuButton.current?.focus()
              }}
              className="fixed inset-y-0 left-0 z-50 w-[290px] max-w-[85vw] overflow-y-auto bg-white shadow-xl data-[state=open]:animate-in data-[state=open]:slide-in-from-left"
            >
              <DialogPrimitive.Title className="sr-only">Menu</DialogPrimitive.Title>
              <Sidebar onNavigate={() => setMenuOpen(false)} onSearch={openSearch} />
            </DialogPrimitive.Content>
          </DialogPrimitive.Portal>
        </DialogPrimitive.Root>
      )}

      <div className="flex min-w-0 flex-1 flex-col">
        {wide ? null : (
          <header className="flex items-center justify-between border-b border-border bg-white px-4 py-3">
            <Wordmark />
            <button
              ref={menuButton}
              type="button"
              onClick={() => setMenuOpen(true)}
              className="cursor-pointer rounded-md border border-border p-2 text-heading hover:bg-muted"
              aria-expanded={menuOpen}
              aria-controls="main-menu"
            >
              <MenuIcon className="size-5" aria-hidden="true" />
              <span className="sr-only">Menu</span>
            </button>
          </header>
        )}
        <main className="min-w-0 flex-1 px-4 pt-6 pb-12 sm:px-10 sm:pt-8">
          <div className="mx-auto flex max-w-[1600px] flex-col gap-6">
            <Outlet />
          </div>
        </main>
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  )
}
