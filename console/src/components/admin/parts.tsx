// Pieces the admin panel's pages share (design: canvas "Round 10 · Admin panel"): the stats
// strip, a panel with a header row, the right rail's labelled values, a team's tile, and the
// machine's figures read from floord's metrics.

import type { LucideIcon } from 'lucide-react'
import type * as React from 'react'
import { Radio, RadioIndicator } from '@ui-sdk/react/radio'
import { Link } from 'react-router'

import { ServiceLogo, type ServiceBrand } from '@/components/brand/ServiceLogos'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import type { PromData, ServiceStatus } from '@/lib/api'
import { useMetricInstant, useMetricRange } from '@/lib/queries'
import { cn, initials } from '@/lib/utils'

/** Real disks, not tmpfs, overlays or network mounts (as the metrics page reads them). */
export const DISKS = 'fstype=~"ext4|xfs|btrfs"'

export function scalar(data: PromData | undefined) {
  const v = data?.result[0]?.value?.[1]
  return v === undefined ? null : Number(v)
}

export function series(data: PromData | undefined, scale = 1) {
  return (data?.result[0]?.values ?? []).map(([t, v]) => ({ t, v: Number(v) * scale }))
}

/** The machine now: CPU and memory in use, and the disk, from floord's own readings. */
export function useMachine() {
  const cpu = scalar(useMetricInstant('100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))').data)
  const memTotal = scalar(useMetricInstant('sum(node_memory_MemTotal_bytes)').data)
  const memAvail = scalar(useMetricInstant('sum(node_memory_MemAvailable_bytes)').data)
  const diskSize = scalar(useMetricInstant(`max(node_filesystem_size_bytes{${DISKS}})`).data)
  const diskAvail = scalar(useMetricInstant(`min(node_filesystem_avail_bytes{${DISKS}})`).data)
  const cores = scalar(useMetricInstant('count(count by (cpu) (node_cpu_seconds_total))').data)
  // The disk's use over the last week, to say when it fills at this rate.
  const week = useMetricRange(`max(node_filesystem_size_bytes{${DISKS}} - node_filesystem_avail_bytes{${DISKS}})`, 7 * 24 * 60)
  const used = series(week.data)
  let perDay: number | null = null
  if (used.length > 1) {
    const a = used[0]
    const b = used[used.length - 1]
    const days = (b.t - a.t) / 86400
    if (days >= 0.5) perDay = (b.v - a.v) / days
  }
  const diskUsed = diskSize !== null && diskAvail !== null ? diskSize - diskAvail : null
  const daysLeft = perDay && perDay > 0 && diskAvail !== null ? diskAvail / perDay : null
  return {
    cpu,
    cores,
    memTotal,
    memUsed: memTotal !== null && memAvail !== null ? memTotal - memAvail : null,
    diskSize,
    diskUsed,
    perDay,
    daysLeft,
  }
}

/** One cell of the stats strip: a label, a number and its unit, and a line under it. */
export function Stat({
  label,
  value,
  unit,
  foot,
  tone = 'muted',
  to,
}: {
  label: string
  value: React.ReactNode
  unit?: string
  foot?: React.ReactNode
  tone?: 'muted' | 'warning' | 'success' | 'danger'
  to?: string
}) {
  const body = (
    <>
      <span className="text-[12.5px] text-muted-foreground">{label}</span>
      <span className="flex items-baseline gap-1.5">
        <span className="text-[22px] leading-none font-semibold tracking-[-0.02em] text-ink tabular-nums">{value}</span>
        {unit ? <span className="text-[12.5px] text-faint">{unit}</span> : null}
      </span>
      {foot ? (
        <span
          className={cn(
            'truncate text-[12px]',
            tone === 'warning' && 'text-warning',
            tone === 'success' && 'text-success',
            tone === 'danger' && 'text-destructive',
            tone === 'muted' && 'text-faint',
          )}
        >
          {foot}
        </span>
      ) : null}
    </>
  )
  const cell = 'flex min-w-0 flex-col gap-1.5 border-divider px-4 pt-3.5 pb-3 [&:not(:last-child)]:border-r'
  return to ? (
    <Link to={to} className={cn(cell, 'text-foreground no-underline transition-colors hover:bg-[color-mix(in_oklab,var(--ink)_2.5%,transparent)]')}>
      {body}
    </Link>
  ) : (
    <div className={cell}>{body}</div>
  )
}

/** The strip the Stats sit in. */
export function Stats({ children, label }: { children: React.ReactNode; label: string }) {
  return (
    <Card aria-label={label} className="grid grid-cols-2 overflow-hidden p-0 md:grid-cols-4">
      {children}
    </Card>
  )
}

/** A panel with a header row: its title, a line under it, and whatever goes on the right. */
export function Panel({
  id,
  title,
  sub,
  right,
  children,
  className,
}: {
  id: string
  title: React.ReactNode
  sub?: React.ReactNode
  right?: React.ReactNode
  children: React.ReactNode
  className?: string
}) {
  return (
    <Card aria-labelledby={id} className={cn('gap-0 overflow-hidden p-0', className)}>
      <div className="flex min-h-12 flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-2.5">
        <div className="flex min-w-0 flex-col">
          <h2 id={id} className="m-0 flex items-center gap-2 text-[14px] font-medium text-heading">
            {title}
          </h2>
          {sub ? <span className="text-[12.5px] text-muted-foreground">{sub}</span> : null}
        </div>
        {right}
      </div>
      {children}
    </Card>
  )
}

export interface Need {
  key: string
  text: React.ReactNode
  sub?: React.ReactNode
  to: string
  action: string
  icon: LucideIcon
  tone: 'warning' | 'danger' | 'muted'
}

const chipTone: Record<Need['tone'], string> = {
  warning: 'bg-warning-bg text-warning',
  danger: 'bg-destructive-bg text-destructive',
  muted: 'bg-muted text-muted-foreground',
}

/** What needs a super admin, in one panel: an icon chip, what it is, and the one thing to do. */
export function NeedsYou({ needs }: { needs: Need[] }) {
  return (
    <Panel
      id="ad-needs"
      title={
        <>
          Needs you <span className="rounded-full bg-muted px-1.5 text-[12px] font-normal text-muted-foreground tabular-nums">{needs.length}</span>
        </>
      }
    >
      {needs.length === 0 ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">Nothing needs you. Floor is running and nobody is waiting.</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {needs.map((n) => {
            const Icon = n.icon
            return (
              <li key={n.key} className="flex items-center gap-3 border-divider px-4 py-3 [&:not(:last-child)]:border-b">
                <span aria-hidden="true" className={cn('flex size-8 shrink-0 items-center justify-center rounded-lg', chipTone[n.tone])}>
                  <Icon className="size-4" />
                </span>
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate text-heading">{n.text}</span>
                  {n.sub ? <span className="truncate text-[12.5px] text-muted-foreground">{n.sub}</span> : null}
                </span>
                <Button asChild size="sm" variant="secondary">
                  <Link to={n.to} className="no-underline">
                    {n.action}
                  </Link>
                </Button>
              </li>
            )
          })}
        </ul>
      )}
    </Panel>
  )
}

/** The page's right rail. */
export function Rail({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <aside aria-label={label} className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
      {children}
    </aside>
  )
}

/** A section of the rail: a small heading (with an optional link on its right) and its rows. */
export function RailSection({ title, link, children }: { title: string; link?: { to: string; label: string }; children: React.ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <div className="flex items-center justify-between">
        <h2 className="m-0 text-[12px] font-medium text-faint">{title}</h2>
        {link ? (
          <Link to={link.to} className="text-[12.5px] text-muted-foreground no-underline hover:text-ink">
            {link.label}
          </Link>
        ) : null}
      </div>
      {children}
    </section>
  )
}

/** A label above its value, as the rail shows them. */
export function Fact({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <span className="text-[12.5px] text-muted-foreground">{label}</span>
      <span className={cn('min-w-0 text-foreground', mono && 'font-mono text-[13px]')}>{children}</span>
    </div>
  )
}

/** The page body: the main column and its rail. */
export function PageWithRail({ children, rail }: { children: React.ReactNode; rail: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_600px] flex-col gap-6">{children}</div>
      {rail}
    </div>
  )
}

const TILE = ['#e8590c', '#7c83f5', '#3d9a66', '#e7a23a', '#ef6b73', '#4ba3c7', '#a072e8', '#2b6a3f']

/** A team's tile: its initials on a colour picked from its name. */
export function TeamTile({ name, size = 30 }: { name: string; size?: number }) {
  let h = 0
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return (
    <span
      aria-hidden="true"
      className="flex shrink-0 items-center justify-center font-semibold text-white uppercase"
      style={{ width: size, height: size, borderRadius: Math.round(size * 0.27), fontSize: Math.round(size * 0.38), background: TILE[h % TILE.length] }}
    >
      {initials(name).slice(0, 2) || name.slice(0, 2)}
    </span>
  )
}

/** A person's initials in a small round chip. */
export function PersonChip({ name }: { name: string }) {
  return (
    <span
      aria-hidden="true"
      className="flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-[11px] font-medium text-muted-foreground uppercase"
    >
      {initials(name).slice(0, 2)}
    </span>
  )
}

/** Which real mark a service in floord's settings list gets, if any. */
export function serviceBrand(s: ServiceStatus): ServiceBrand | null {
  const n = s.name.toLowerCase()
  if (n.startsWith('postgres')) return 'postgres'
  if (n.startsWith('valkey') || n.startsWith('cache')) return 'valkey'
  if (n.startsWith('mediamtx')) return 'mediamtx'
  if (n.startsWith('blob')) return /s3|amazon|aws/i.test(s.detail) ? 'aws' : /garage/i.test(s.detail) ? 'garage' : null
  if (n.startsWith('functions')) return 'workerd'
  if (n.startsWith('metrics') && /victoria/i.test(s.detail)) return 'victoriametrics'
  return null
}

/** A service's mark, or a plain icon for Floor's own parts. */
export function ServiceMark({ service, fallback: Fallback, size = 16 }: { service: ServiceStatus; fallback: LucideIcon; size?: number }) {
  const brand = serviceBrand(service)
  return brand ? (
    <ServiceLogo brand={brand} size={size} />
  ) : (
    <Fallback className="shrink-0 text-muted-foreground" style={{ width: size, height: size }} strokeWidth={1.75} aria-hidden="true" />
  )
}

export const serviceTone = { ok: 'success', degraded: 'warning', down: 'danger', off: 'neutral' } as const
export const serviceLabel = { ok: 'Running', degraded: 'Struggling', down: 'Down', off: 'Not set up' } as const
export const serviceDot = { ok: 'var(--success)', degraded: 'var(--warning)', down: 'var(--destructive)', off: 'var(--faint)' } as const

/** One choice in a list of cards: a radio, its name and a line under it. Goes in a RadioGroup. */
export function ChoiceCard({ value, label, about }: { value: string; label: string; about: React.ReactNode }) {
  return (
    <Radio
      value={value}
      className={cn(
        'group flex w-full cursor-pointer items-start gap-3 rounded-[12px] border border-border bg-card px-4 py-3.5 text-left hover:bg-[color-mix(in_oklab,var(--ink)_2.5%,transparent)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',
        'data-checked:border-brand data-checked:bg-accent',
      )}
    >
      <span
        aria-hidden="true"
        className="mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border-2 border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] group-data-checked:border-brand"
      >
        <RadioIndicator className="size-2 rounded-full bg-brand" />
      </span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="font-medium text-heading">{label}</span>
        <span className="text-[13px] text-muted-foreground">{about}</span>
      </span>
    </Radio>
  )
}
