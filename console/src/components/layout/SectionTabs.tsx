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
 * The tabs under a section's header, each a page of its own. Underlined in a row on wider
 * screens; on a phone they wrap as pills, so no underline ends up between two rows.
 */
export function SectionTabs({ label, tabs }: { label: string; tabs: SectionTab[] }) {
  return (
    <nav
      aria-label={label}
      className="-mt-1 flex flex-wrap gap-2 sm:gap-x-6 sm:gap-y-0 sm:border-b sm:border-border"
    >
      {tabs.map((t) => (
        <NavLink
          key={t.to}
          to={t.to}
          end={t.end}
          className={({ isActive }) =>
            cn(
              'flex items-center gap-1.5 no-underline',
              // Phone: pills.
              'rounded-full border px-3 py-1.5',
              // Wider: underline tabs.
              'sm:-mb-px sm:rounded-none sm:border-0 sm:border-b-2 sm:px-0 sm:py-2.5',
              isActive
                ? 'border-accent-border bg-accent font-bold text-accent-foreground sm:border-brand sm:bg-transparent'
                : 'border-border bg-white font-medium text-subtle hover:text-heading sm:border-transparent sm:bg-transparent',
            )
          }
        >
          {t.label}
          {t.count !== undefined && (t.count > 0 || t.countTone !== 'danger') ? (
            <span
              className={cn(
                t.countTone === 'danger'
                  ? 'rounded-full bg-destructive-bg px-1.5 text-xs font-bold text-destructive'
                  : 'font-medium text-subtle',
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
