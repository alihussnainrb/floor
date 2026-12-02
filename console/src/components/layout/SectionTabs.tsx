import { NavLink } from 'react-router'

import { cn } from '@/lib/utils'

export interface SectionTab {
  to: string
  label: string
  end?: boolean
  /** A count shown beside the label: plain (how many), or red (how many need someone). */
  count?: number
  countTone?: 'neutral' | 'danger'
  /** What the count means, for screen readers (e.g. "firing"). */
  countLabel?: string
}

/**
 * The tabs under a section's header, each a page of its own: a segmented pill on the panel (the
 * folder tabs above the panel are the group's pages). It wraps on a phone.
 */
export function SectionTabs({ label, tabs }: { label: string; tabs: SectionTab[] }) {
  return (
    <nav aria-label={label} className="flex flex-wrap gap-1 self-start rounded-[18px] bg-muted p-1">
      {tabs.map((t) => (
        <NavLink
          key={t.to}
          to={t.to}
          end={t.end}
          className={({ isActive }) =>
            cn(
              'flex min-h-8 items-center gap-1.5 rounded-full px-3.5 font-medium no-underline transition-colors',
              isActive
                ? 'bg-white text-foreground shadow-[0_0_0_1px_var(--border)]'
                : 'text-muted-foreground hover:text-ink',
            )
          }
        >
          {t.label}
          {t.count !== undefined && (t.count > 0 || t.countTone !== 'danger') ? (
            <span
              className={cn(
                t.countTone === 'danger'
                  ? 'rounded-full bg-destructive-bg px-1.5 text-[12px] font-medium text-destructive'
                  : 'font-medium text-muted-foreground',
              )}
            >
              {t.count}
              {t.countLabel ? <span className="sr-only"> {t.countLabel}</span> : null}
            </span>
          ) : null}
        </NavLink>
      ))}
    </nav>
  )
}
