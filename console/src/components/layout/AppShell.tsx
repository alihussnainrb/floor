import { type ReactNode, useCallback, useEffect, useRef, useState } from 'react'
import { envName } from '@/components/layout/ScopeSwitcher'
import { Link, Outlet, useLocation, useNavigate } from 'react-router'

import { AssistantPanel } from '@/components/assistant/AssistantPanel'
import { type UiHost, useAssistant } from '@/components/assistant/useAssistant'
import { CommandPalette, GO_KEYS } from '@/components/layout/CommandPalette'
import { NotUpdating } from '@/components/layout/NotUpdating'
import { MobileBar, PaneHeader, SideNav } from '@/components/layout/Sidebar'
import { Alert } from '@/components/ui/alert'
import { Dialog, DialogTitle, SheetContent } from '@/components/ui/dialog'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { UiOutcome } from '@/lib/agent'
import { answerAsks } from '@/lib/ask'
import { assistantWasOff, rememberAssistant } from '@/lib/assistant'
import { FLOOR_COLOR, projectColor } from '@/lib/colors'
import { BarTitle, usePaneCrumbValue } from '@/lib/crumb'
import { useMediaQuery } from '@/lib/media'
import { type NavItem, activeGroup, homeGroups, projectGroups, under } from '@/lib/nav'
import { pagesOf, resolvePage } from '@/lib/pages'
import { paths } from '@/lib/paths'
import { useConsoleConfig, useEarlyAccessOn, useFloorTeam, useSuperAdmin, useTeam } from '@/lib/queries'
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
    '[role="dialog"][data-open], [role="alertdialog"][data-open], [role="menu"][data-open], [role="listbox"][data-open]',
  )
  return Array.from(open).some((el) => !(exceptMenu && el.id === 'main-menu'))
}

/** Ctrl/Cmd+K opens the palette, Ctrl/Cmd+J Ask Floor; `/` focuses the page's search; `g` then a letter navigates. */
function useShortcuts(openPalette: () => void, toggleAssistant: () => void, slug: string | undefined) {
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
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'j') {
        // Works from a field too: asking about what you're typing is the point.
        if (overlayOpen(true)) return
        e.preventDefault()
        toggleAssistant()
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
  }, [navigate, openPalette, toggleAssistant, slug])
}

function MissingProject({ slug }: { slug: string }) {
  return (
    <div className="flex flex-col items-start gap-3 py-10">
      <h1 className="m-0 text-2xl font-medium text-ink">There's no project “{slug}”</h1>
      <p className="m-0 text-subtle">It may have been deleted, or the link has a typo.</p>
      <Link to={paths.home} className="font-medium no-underline">
        Back to Floor
      </Link>
    </div>
  )
}

const FOLDED = 'floor.assistant.folded'

/** Whether the assistant's column is folded away (wide screens), remembered in this browser. */
function useFolded(): [boolean, (v: boolean) => void] {
  const [folded, setFolded] = useState(() => {
    try {
      return localStorage.getItem(FOLDED) === '1'
    } catch {
      return false
    }
  })
  const set = useCallback((v: boolean) => {
    setFolded(v)
    try {
      localStorage.setItem(FOLDED, v ? '1' : '0')
    } catch {
      // private window: for this visit only
    }
  }, [])
  return [folded, set]
}

/** The page you're on within its group: the longest page path above it, or -1. */
function currentTab(items: NavItem[], pathname: string) {
  let best = -1
  items.forEach((it, i) => {
    if (under(pathname, { ...it, end: false }) && (best < 0 || it.to.length > items[best].to.length)) best = i
  })
  return best
}

/** Resolves once the console is showing `path` (and has had a moment to load what's on it). */
async function arrived(path: string) {
  const target = path.split('#')[0]
  const here = () => window.location.pathname + window.location.search
  for (let waited = 0; waited < 3000 && here() !== target && window.location.pathname !== target.split('?')[0]; waited += 50) {
    await new Promise((r) => setTimeout(r, 50))
  }
  await new Promise((r) => setTimeout(r, 700))
}

export function AppShell() {
  const { slug, project, root, environments, missing } = useScopedProject()
  const leaf = usePaneCrumbValue()
  const superAdmin = useSuperAdmin()
  const floorTeam = useFloorTeam()
  const earlyAccess = useEarlyAccessOn(superAdmin === true)
  const { pathname } = useLocation()
  const hosted = useConsoleConfig().data?.hosted === true
  const teamOwner = useTeam(superAdmin === false).data?.role === 'owner'
  const groups = (slug ? projectGroups(slug, root?.slug, superAdmin === false && !floorTeam) : homeGroups(superAdmin, earlyAccess === true, pathname)).filter(
    // Feedback comes from the hosted landing page's form: a self-hosted Floor has none.
    (g) => hosted || g.id !== 'feedback',
  ).filter(
    // Billing is on Floor's hosted service, and a team's is its owners'.
    (g) => g.id !== 'billing' || (hosted && (superAdmin !== false || teamOwner)),
  )
  const scope = { project, root, environments: environments ?? [], groups }
  const [paletteOpen, setPaletteOpen] = useState(false)
  const openPalette = useCallback(() => setPaletteOpen(true), [])
  const wide = useMediaQuery('(min-width: 1024px)')
  const group = missing ? undefined : activeGroup(groups, pathname)
  const tab = group ? currentTab(group.items, pathname) : -1
  // On wide screens the page scrolls in a ScrollArea, not the window. A click in the page
  // focuses its viewport (tabindex -1: out of the tab order), so Page Down, Space and the
  // arrow keys scroll it as they did the window.
  const pageScroll = useRef<HTMLDivElement>(null)
  useEffect(() => {
    pageScroll.current?.querySelector(':scope > [data-slot=scroll-area-viewport]')?.setAttribute('tabindex', '-1')
  }, [wide])

  // The assistant: a column of its own from xl, a sheet below that.
  const xl = useMediaQuery('(min-width: 1280px)')
  const [folded, setFolded] = useFolded()
  const [sheet, setSheet] = useState(false)
  const top = root ?? project
  // Everyone signed in gets the assistant: its reads and the changes they approve go through
  // the API as them, so a customer's reach no further than their team's projects.
  const signedIn = superAdmin !== undefined
  // What the assistant may do on the page itself: go to the pages of this scope, and work what's there.
  const pages = pagesOf(groups)
  const routeTo = useNavigate()
  const ui: UiHost = {
    pages,
    navigate: async (to): Promise<UiOutcome> => {
      const found = resolvePage(to, pages)
      if ('error' in found) return { ok: false, result: found.error }
      routeTo(found.path)
      await arrived(found.path)
      const page = pages.find((p) => p.path === found.path.split('?')[0])
      return { ok: true, result: { opened: found.path, page: page?.label ?? null, next: 'Use snapshot to see what is on it.' } }
    },
  }
  const assistant = useAssistant(
    missing ? null : (slug ?? null),
    { path: pathname, title: group ? (tab >= 0 ? group.items[tab].label : group.label) : undefined },
    signedIn,
    ui,
  )
  // One that isn't set up is shown only to whoever can: a customer can do nothing about it. Until
  // Floor says, go by what it said last time, so the page keeps its width.
  const off = assistant.enabled === undefined ? assistantWasOff() : !assistant.enabled
  useEffect(() => {
    if (assistant.enabled !== undefined) rememberAssistant(assistant.enabled)
  }, [assistant.enabled])
  const withAssistant = signedIn && (superAdmin || !off)
  const name = project?.name ?? 'Floor'
  const accent = top ? projectColor(top.slug, top.color) : FLOOR_COLOR
  const column = withAssistant && xl && !folded
  // Pages that fill the pane edge to edge instead of scrolling in it.
  const bleed = !!slug && !missing && /\/(data\/sql|fleet\/map)\/?$/.test(pathname)
  const toggleAssistant = useCallback(() => {
    if (xl) setFolded(!folded)
    else setSheet((o) => !o)
  }, [xl, folded, setFolded])
  useShortcuts(openPalette, toggleAssistant, slug)
  // A page's "Ask Floor why": the assistant opens and answers. While it's busy it only opens.
  const ask = assistant.ask
  const busy = assistant.running
  const askable = withAssistant && !off && !missing
  useEffect(() => {
    if (!askable) return
    return answerAsks((question) => {
      if (xl) setFolded(false)
      else setSheet(true)
      if (!busy) ask(question)
    })
  }, [askable, xl, setFolded, busy, ask])
  const assistantButton = withAssistant ? { open: xl ? column : sheet, toggle: toggleAssistant } : undefined
  const phone = !useMediaQuery('(min-width: 640px)')
  // Not modal: the page behind stays live, so the assistant can work it while you watch (a phone
  // gets a bottom sheet, and the page shows above it).
  const assistantSheet = withAssistant && (
    <Dialog
      open={!xl && sheet}
      onOpenChange={(o, details) => {
        // A press on the page (or on the button that opens it) isn't a way to close it.
        if (!o && details.reason === 'outside-press') details.cancel()
        else setSheet(o)
      }}
      modal={false}
    >
      <SheetContent
        side={phone ? 'bottom' : 'right'}
        backdrop={false}
        aria-describedby={undefined}
        className={phone ? 'max-w-none' : 'max-w-[420px]'}
        bodyClassName={phone ? 'h-[60dvh] gap-0 p-[18px]' : 'h-full gap-0 p-[18px]'}
      >
        <DialogTitle className="sr-only">Assistant</DialogTitle>
        <AssistantPanel state={assistant} name={name} accent={accent} path={pathname} title={group ? (tab >= 0 ? group.items[tab].label : group.label) : undefined} sheet />
      </SheetContent>
    </Dialog>
  )

  const page: ReactNode =
    missing && slug ? (
      <MissingProject slug={slug} />
    ) : (
      <main className={cn('flex min-w-0 flex-col gap-6', bleed && 'min-h-0 flex-1 gap-0')}>
        {/* Said once, on its home: every other page has the header's chip and the sidebar's card. */}
        {project?.parent && pathname.replace(/\/$/, '') === paths.project(project.slug) ? (
          <Alert tone="info">
            <b className="font-medium text-heading">This is {envName(project.environment)}.</b> It has its own database, devices, files and secrets.
            Nothing here touches production.
          </Alert>
        ) : null}
        {/* A new project starts its pages afresh: filters and open panels don't carry over. */}
        <Outlet key={slug ?? 'floor'} />
      </main>
    )

  if (!wide) {
    const at = group ? (tab >= 0 ? group.items[tab] : { label: group.label, to: group.items[0].to }) : undefined
    return (
      // A phone gives the page the whole width: cards sit on the ground, with no pane around them.
      <div className="flex min-h-screen flex-col">
        <MobileBar key={slug ?? 'floor'} scope={scope} page={at} onSearch={openPalette} assistant={assistantButton} />
        <div className={cn('@container/pane relative flex flex-1 flex-col px-4 pt-5 pb-12 sm:px-6', bleed && 'px-0 pt-0 pb-0 sm:px-0')}>
          <NotUpdating className={cn('mb-4 self-start', bleed && 'absolute top-[104px] left-3 z-10 mb-0 bg-popover shadow-lg')} />
          <BarTitle value={!at ? leaf : at.label === 'Home' ? project?.name : at.label}>{page}</BarTitle>
        </div>
        <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
        {assistantSheet}
      </div>
    )
  }

  return (
    // The window doesn't scroll: the sidebar sits on the ground, the page floats beside it in a
    // pane with its own header, and scrolls in a ScrollArea so it gets Floor's scrollbar.
    <div className="flex h-dvh gap-2 p-2">
      <SideNav key={slug ?? 'floor'} scope={scope} onSearch={openPalette} assistant={assistantButton} />
      <section
        aria-label={group ? (tab >= 0 ? group.items[tab].label : group.label) : name}
        className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl border border-border bg-card shadow-[0_1px_0_rgba(255,255,255,0.02)_inset]"
      >
        <PaneHeader
          scope={scope}
          group={group}
          page={tab >= 0 && group ? group.items[tab].label : undefined}
          assistant={assistantButton}
        />
        {bleed ? (
          // A tool that fills the pane (the SQL editor) lays itself out and scrolls its parts.
          <div className="flex min-h-0 flex-1 flex-col">{page}</div>
        ) : (
        <ScrollArea
          ref={pageScroll}
          className={cn(
            'min-h-0 flex-1',
            '[&>[data-slot=scroll-area-viewport]]:focus-visible:ring-0 [&>[data-slot=scroll-area-scrollbar]]:py-2 [&>[data-slot=scroll-area-scrollbar]]:pr-0.5',
          )}
        >
          {/* The page uses the pane's width; only long text and forms cap their own. */}
          <div className="@container/pane mx-auto w-full max-w-[1320px] px-8 pt-7 pb-14">{page}</div>
        </ScrollArea>
        )}
      </section>
      {column ? (
        <aside
          aria-label="Floor assistant"
          className="flex w-[360px] shrink-0 flex-col rounded-xl border border-border bg-card p-4"
        >
          <AssistantPanel state={assistant} name={name} accent={accent} path={pathname} title={group ? (tab >= 0 ? group.items[tab].label : group.label) : undefined} onFold={() => setFolded(true)} />
        </aside>
      ) : null}
      {assistantSheet}
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  )
}
