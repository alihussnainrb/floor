import type * as React from 'react'
import { Link } from 'react-router'

import { cn } from '@/lib/utils'

const tones = {
  muted: 'text-faint',
  warning: 'text-warning',
  success: 'text-success',
  danger: 'text-destructive',
}

/** A page's few numbers in one strip: side by side on a wide pane, two to a row on a phone. */
function Stats({ label, className, children }: { label: string; className?: string; children: React.ReactNode }) {
  return (
    <section aria-label={label} className={cn('stats', className)}>
      {children}
    </section>
  )
}

/** One cell of the strip: a label, a number and its unit, and a line under it. With `to`, a link. */
function Stat({
  to,
  label,
  value,
  unit,
  chart,
  foot,
  footTone = 'muted',
}: {
  to?: string
  label: string
  value: React.ReactNode
  unit?: React.ReactNode
  /** A small chart of the number, under it. */
  chart?: React.ReactNode
  foot?: React.ReactNode
  footTone?: keyof typeof tones
}) {
  const cell = 'flex min-w-0 flex-col gap-1.5 px-4 pt-3.5 pb-3'
  const inside = (
    <>
      <span className="truncate text-[12.5px] text-muted-foreground">{label}</span>
      <span className="flex min-w-0 items-baseline gap-1.5">
        <span className="truncate text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">{value}</span>
        {unit ? <span className="truncate text-[12.5px] text-faint">{unit}</span> : null}
      </span>
      {chart}
      {foot ? <span className={cn('truncate text-[12px]', tones[footTone])}>{foot}</span> : null}
    </>
  )
  return to ? (
    <Link to={to} className={cn(cell, 'text-foreground no-underline transition-colors hover:bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))]')}>
      {inside}
    </Link>
  ) : (
    <div className={cell}>{inside}</div>
  )
}

export { Stat, Stats }
