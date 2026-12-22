import type * as React from 'react'
import { Link } from 'react-router'

import { cn } from '@/lib/utils'

/** A section of a page's rail: a small heading (with a link on its right, or not) over what's in it. */
export function RailSection({
  title,
  link,
  action,
  children,
}: {
  title: string
  link?: { to: string; label: string }
  /** A control in the link's place, for something on the same page. */
  action?: React.ReactNode
  children: React.ReactNode
}) {
  return (
    <section aria-label={title}>
      <div className="mb-1.5 flex items-center justify-between gap-3">
        <h2 className="m-0 text-[12px] font-medium text-faint">{title}</h2>
        {link ? (
          <Link to={link.to} className="text-[12.5px] text-muted-foreground no-underline hover:text-ink">
            {link.label}
          </Link>
        ) : (
          action
        )}
      </div>
      {children}
    </section>
  )
}

/** One fact in a rail's `<dl>`: its label, and its value beside it. */
export function RailRow({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[104px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className={cn('m-0 min-w-0 [overflow-wrap:anywhere] text-foreground tabular-nums', mono && 'font-mono text-[13px]')}>{children}</dd>
    </div>
  )
}
