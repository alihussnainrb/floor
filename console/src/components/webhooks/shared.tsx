import { NavLink } from 'react-router'
import type * as React from 'react'

import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Checkbox } from '@/components/ui/checkbox'
import type { DeliveryStatus, WebhookEndpoint } from '@/lib/api'
import { cn } from '@/lib/utils'

/** Events Floor sends today. Endpoints may also name patterns (`device.*`) or future types. */
export const EVENT_TYPES = [
  { type: 'device.online', about: 'A device connected to MQTT' },
  { type: 'device.offline', about: 'A device disconnected or timed out' },
  { type: 'device.command', about: 'A command was answered, failed or timed out' },
] as const

/** Same rules as floor-webhooks `matches`: exact, `prefix.*`, `*`; empty matches all. */
export function matches(patterns: string[], kind: string) {
  return (
    patterns.length === 0 ||
    patterns.some(
      (p) => p === '*' || p === kind || (p.endsWith('.*') && kind.startsWith(p.slice(0, -1))),
    )
  )
}

export function eventsLabel(events: string[]) {
  return events.length === 0 || events.includes('*') ? 'All events' : events.join(', ')
}

/** Host and path without the scheme, as the design shows endpoints. */
export function shortUrl(url: string) {
  return url.replace(/^https?:\/\//, '')
}

export function successRate(e: WebhookEndpoint) {
  return e.deliveries_24h ? (e.delivered_24h / e.deliveries_24h) * 100 : null
}

export function formatRate(rate: number | null) {
  if (rate === null) return '—'
  return rate === 100 || rate === 0 ? `${rate}%` : `${rate.toFixed(1)}%`
}

export function endpointHealth(e: WebhookEndpoint): {
  label: string
  tone: 'success' | 'warning' | 'danger' | 'neutral'
} {
  if (!e.enabled) return { label: 'Disabled', tone: 'neutral' }
  if (e.failed > 0) return { label: 'Failing', tone: 'danger' }
  if (e.retrying > 0) return { label: 'Retrying', tone: 'warning' }
  if (!e.last_delivery_at) return { label: 'No deliveries yet', tone: 'neutral' }
  return { label: 'Healthy', tone: 'success' }
}

const statusTone = {
  delivered: 'success',
  retrying: 'warning',
  failed: 'danger',
  pending: 'info',
} as const

export function DeliveryBadge({ status }: { status: DeliveryStatus }) {
  return (
    <Badge tone={statusTone[status]}>{status.charAt(0).toUpperCase() + status.slice(1)}</Badge>
  )
}

function Tab({ to, end, label }: { to: string; end?: boolean; label: string }) {
  return (
    <NavLink
      to={to}
      end={end}
      className={({ isActive }) =>
        cn(
          '-mb-px border-b-2 py-2.5 no-underline',
          isActive
            ? 'border-brand font-bold text-accent-foreground'
            : 'border-transparent font-medium text-subtle hover:text-heading',
        )
      }
    >
      {label}
    </NavLink>
  )
}

/** Page title, the tab's own description and action, and the two tabs. */
export function WebhooksHeader({
  description,
  actions,
}: {
  description: React.ReactNode
  actions?: React.ReactNode
}) {
  return (
    <>
      <PageHeader title="Webhooks" description={description} actions={actions} />
      <nav aria-label="Webhook sections" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <Tab to="/webhooks" end label="Endpoints" />
        <Tab to="/webhooks/deliveries" label="Delivery log" />
      </nav>
    </>
  )
}

/**
 * The event filter as checkboxes: "All events", then each known type. Patterns that cover
 * none of the known types (future events like `message.*`) are kept as they are.
 */
export function EventPicker({
  idPrefix,
  value,
  onChange,
  disabled,
}: {
  idPrefix: string
  value: string[]
  onChange: (events: string[]) => void
  disabled?: boolean
}) {
  const all = value.length === 0 || value.includes('*')
  const known = EVENT_TYPES.map((e) => e.type as string)
  const others = value.filter((p) => p !== '*' && !known.some((k) => matches([p], k)))
  const checked = (type: string) => all || matches(value, type)

  function toggle(type: string, on: boolean) {
    const chosen = known.filter((k) => (k === type ? on : checked(k)))
    onChange(chosen.length === known.length && others.length === 0 ? [] : [...chosen, ...others])
  }

  return (
    <fieldset className="m-0 flex flex-col gap-2 border-0 p-0" disabled={disabled}>
      <legend className="mb-1 text-[13px] font-semibold text-heading">Events</legend>
      {/* Labels sit beside the checkbox (a button): wrapping it would toggle twice per click. */}
      <div className="flex items-center gap-2">
        <Checkbox
          id={`${idPrefix}-all`}
          checked={all}
          disabled={disabled}
          // Unticking "All" starts from every known type, ready to untick the unwanted ones.
          onCheckedChange={(on) => onChange(on === true ? [] : [...known])}
        />
        <label htmlFor={`${idPrefix}-all`} className="cursor-pointer">
          All events, including ones Floor adds later
        </label>
      </div>
      {EVENT_TYPES.map((e) => (
        <div key={e.type} className="flex items-start gap-2">
          <Checkbox
            id={`${idPrefix}-${e.type}`}
            className="mt-0.5"
            checked={checked(e.type)}
            disabled={disabled || all}
            aria-describedby={`${idPrefix}-${e.type}-about`}
            onCheckedChange={(on) => toggle(e.type, on === true)}
          />
          <div>
            <label
              htmlFor={`${idPrefix}-${e.type}`}
              className="cursor-pointer font-mono text-[13px] text-heading"
            >
              {e.type}
            </label>
            <span id={`${idPrefix}-${e.type}-about`} className="block text-[12px] text-muted-foreground">
              {e.about}
            </span>
          </div>
        </div>
      ))}
      {others.length ? (
        <p className="m-0 text-[12px] text-muted-foreground">
          Also: <span className="font-mono">{others.join(', ')}</span>
        </p>
      ) : null}
    </fieldset>
  )
}
