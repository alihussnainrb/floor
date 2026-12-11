import type * as React from 'react'

import { cn, initials } from '@/lib/utils'

/** A steady colour per organization, from its slug. */
function hue(seed: string) {
  let h = 0
  for (const c of seed) h = (h * 31 + c.charCodeAt(0)) % 360
  return h
}

/** An organization's mark: its image, else its initials on a colour of its own. */
export function OrgAvatar({ name, slug, image, size = 32 }: { name: string; slug: string; image?: string | null; size?: number }) {
  const style = { width: size, height: size, fontSize: Math.round(size * 0.34) }
  if (image) {
    return <img src={image} alt="" className="shrink-0 rounded-lg object-cover" style={style} />
  }
  const h = hue(slug)
  return (
    <span
      aria-hidden="true"
      className="flex shrink-0 items-center justify-center rounded-lg font-semibold text-white"
      style={{ ...style, background: `linear-gradient(135deg, oklch(0.58 0.11 ${h}), oklch(0.5 0.1 ${(h + 24) % 360}))` }}
    >
      {initials(name) || '?'}
    </span>
  )
}

/** A person's initials in a round chip. */
export function PersonChip({ name, className }: { name: string; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        'flex size-6 shrink-0 items-center justify-center rounded-full border border-card bg-active text-[10px] font-semibold text-ink',
        className,
      )}
    >
      {initials(name) || '?'}
    </span>
  )
}

/** One cell of a stats strip: a label, a big number and a line under it. */
export function StatCell({ label, value, badge, foot }: { label: string; value: React.ReactNode; badge?: React.ReactNode; foot?: React.ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5 border-divider px-4 pt-3.5 pb-3 [&:not(:last-child)]:border-r max-lg:[&:nth-child(2)]:border-r-0">
      <span className="flex items-center justify-between gap-2 text-[12.5px] text-muted-foreground">
        {label}
        {badge}
      </span>
      <span className="text-[22px] leading-none font-semibold tracking-[-0.02em] text-ink tabular-nums">{value}</span>
      {foot ? <span className="truncate text-[12px] text-faint">{foot}</span> : null}
    </div>
  )
}

/** A settings row: what it is and what it does on the left, its control on the right. */
export function SettingRow({
  title,
  body,
  htmlFor,
  children,
}: {
  title: string
  body: React.ReactNode
  htmlFor?: string
  children: React.ReactNode
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3 border-divider px-4 py-3.5 [&:not(:last-child)]:border-b">
      <div className="flex min-w-[240px] flex-1 flex-col gap-0.5">
        {htmlFor ? (
          <label htmlFor={htmlFor} className="text-[14px] font-medium text-heading">
            {title}
          </label>
        ) : (
          <span className="text-[14px] font-medium text-heading">{title}</span>
        )}
        <span className="text-[13px] text-muted-foreground">{body}</span>
      </div>
      <div className="flex shrink-0 items-center">{children}</div>
    </div>
  )
}

/** JSON for reading, in the code block style. */
export function JsonBlock({ value, className }: { value: unknown; className?: string }) {
  return (
    <pre
      className={cn(
        'm-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12.5px] leading-relaxed text-ink',
        className,
      )}
    >
      {JSON.stringify(value, null, 2)}
    </pre>
  )
}
