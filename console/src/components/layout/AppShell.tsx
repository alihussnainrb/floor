import { MenuIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import { Outlet } from 'react-router'

import { Sidebar, Wordmark } from '@/components/layout/Sidebar'
import { cn } from '@/lib/utils'

export function AppShell() {
  const [menuOpen, setMenuOpen] = useState(false)

  return (
    <div className="flex min-h-screen bg-background">
      {/* Below lg the sidebar becomes a drawer opened from the top bar. */}
      <aside
        className={cn(
          'fixed inset-y-0 left-0 z-40 w-[248px] shrink-0 overflow-y-auto border-r border-border bg-white transition-transform lg:sticky lg:top-0 lg:h-screen lg:translate-x-0',
          menuOpen ? 'translate-x-0 shadow-xl' : '-translate-x-full',
        )}
      >
        <Sidebar onNavigate={() => setMenuOpen(false)} />
      </aside>
      {menuOpen ? (
        <button
          type="button"
          aria-label="Close menu"
          className="fixed inset-0 z-30 bg-navy/30 lg:hidden"
          onClick={() => setMenuOpen(false)}
        />
      ) : null}

      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center justify-between border-b border-border bg-white px-4 py-3 lg:hidden">
          <Wordmark />
          <button
            type="button"
            onClick={() => setMenuOpen((o) => !o)}
            className="cursor-pointer rounded-sm p-2 text-heading hover:bg-muted"
            aria-expanded={menuOpen}
          >
            {menuOpen ? <XIcon className="size-5" /> : <MenuIcon className="size-5" />}
            <span className="sr-only">Menu</span>
          </button>
        </header>
        <main className="min-w-0 flex-1 px-4 pt-6 pb-12 sm:px-10 sm:pt-8">
          <div className="mx-auto flex max-w-[1120px] flex-col gap-6">
            <Outlet />
          </div>
        </main>
      </div>
    </div>
  )
}
