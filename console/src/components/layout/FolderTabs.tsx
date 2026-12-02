import type { CSSProperties, ReactNode } from 'react'
import { Link } from 'react-router'

import type { NavItem } from '@/lib/nav'
import { cn } from '@/lib/utils'

// Folder tabs (calm pass, 2 Dec, after the reference): each tab has a slanted, rounded right
// edge; the current one is white and runs into the panel below, which has no border; the others
// step back in tint by distance, the left one lying over the right.

/** The tints of the tabs that aren't current, by distance from it. */
const STEPS = ['#f0f4f1', '#e8eee9', '#e2e9e3', '#dce4de']

/** The slanted edge: a 36px wing skewed 24°, behind the tab and in its colour. */
function Wing({ color, side }: { color: string; side: 'left' | 'right' }) {
  const right = side === 'right'
  return (
    <span
      aria-hidden="true"
      className="absolute inset-y-0 -z-10 w-9"
      style={{
        [right ? 'right' : 'left']: -18,
        background: color,
        [right ? 'borderTopRightRadius' : 'borderTopLeftRadius']: 12,
        transform: `skewX(${right ? 24 : -24}deg)`,
        transformOrigin: '0 100%',
      }}
    />
  )
}

/**
 * The current group's pages as folder tabs, with `after` (where you are) at the right. If the row
 * must wrap, `after` goes above the tabs, never between them and the panel.
 */
export function FolderTabs({
  label,
  items,
  current,
  after,
}: {
  label: string
  items: NavItem[]
  /** The index of the page you're on, or -1 (a page of its own, such as one device). */
  current: number
  after?: ReactNode
}) {
  const n = items.length
  const pad = n <= 4 ? 'min-w-[150px] px-7 py-[11px] text-[15px]' : n <= 6 ? 'px-[22px] py-[11px] text-[15px]' : 'px-3 py-2.5 text-[14px]'
  // With no current tab, the first one leads the steps.
  const lead = current < 0 ? 0 : current
  return (
    <div className="flex flex-wrap-reverse items-end">
      <nav aria-label={label} className="relative z-[2] flex min-w-0 flex-wrap pr-[18px]">
        {items.map((it, k) => {
          const on = k === current
          const color = on ? '#ffffff' : STEPS[Math.min(Math.abs(k - lead) - (current < 0 ? 0 : 1), STEPS.length - 1)]
          const style: CSSProperties = { background: color, zIndex: on ? 50 : n - k }
          return (
            <Link
              key={it.to}
              to={it.to}
              aria-current={on ? 'page' : undefined}
              className={cn(
                'relative isolate box-border rounded-t-[14px] text-center font-medium whitespace-nowrap no-underline transition-colors',
                pad,
                on ? 'text-foreground' : 'text-muted-foreground hover:text-ink',
              )}
              style={style}
            >
              {it.label}
              <Wing color={color} side="right" />
              {on && k > 0 ? <Wing color={color} side="left" /> : null}
            </Link>
          )
        })}
      </nav>
      {after}
    </div>
  )
}
