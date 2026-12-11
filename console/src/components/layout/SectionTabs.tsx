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
    <nav aria-label={label} className="flex flex-wrap gap-1.5 self-start">
      {tabs.map((t) => (
        <NavLink
          key={t.to}
          to={t.to}
          end={t.end}
          className={({ isActive }) =>
            cn(
              'flex h-[30px] items-center gap-1.5 rounded-full border px-3 text-[13px] no-underline transition-colors',
              isActive
                ? 'border-[color-mix(in_oklab,var(--border)_60%,var(--ink)_12%)] bg-active font-medium text-heading'
                : 'border-border text-subtle hover:bg-muted hover:text-ink',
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
