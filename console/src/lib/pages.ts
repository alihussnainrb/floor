// The console's pages as the assistant names them: "Fleet › Devices" and the path it lives at.

import type { NavGroup } from '@/lib/nav'

export interface PageEntry {
  label: string
  path: string
}

/** Every page of these groups, labelled by group when the group has several. */
export function pagesOf(groups: NavGroup[]): PageEntry[] {
  return groups.flatMap((g) =>
    g.items.map((it) => ({ label: it.label === g.label ? it.label : `${g.label} › ${it.label}`, path: it.to })),
  )
}

const plain = (s: string) => s.toLowerCase().replace(/[›>]/g, ' ').replace(/\s+/g, ' ').trim()

/** The path `to` means: a console path as given, or the page it names. */
export function resolvePage(to: string, pages: PageEntry[]): { path: string } | { error: string } {
  if (to.startsWith('/') && !to.startsWith('//')) return { path: to }
  const want = plain(to)
  const exact = pages.filter((p) => plain(p.label) === want || plain(p.label.split('›').pop() ?? '') === want)
  const near = exact.length ? exact : pages.filter((p) => plain(p.label).includes(want))
  if (near.length === 1) return { path: near[0].path }
  const known = pages.map((p) => p.label).join(', ')
  if (near.length > 1) return { error: `“${to}” could be ${near.map((p) => p.label).join(' or ')}: say which.` }
  return { error: `There is no page “${to}” here. Pages: ${known}. A path like /p/<project>/fleet/devices works too.` }
}
