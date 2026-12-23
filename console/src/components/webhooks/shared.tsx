import { Badge } from '@/components/ui/badge'
import { Checkbox } from '@/components/ui/checkbox'
import type { DeliveryStatus, WebhookEndpoint } from '@/lib/api'

/** Events Floor sends today. Endpoints may also name patterns (`device.*`) or a rule's own event. */
export const EVENT_GROUPS: { name: string; events: { type: string; about: string }[] }[] = [
  {
    name: 'Devices',
    events: [
      { type: 'device.online', about: 'A device connected' },
      { type: 'device.offline', about: 'A device disconnected or went quiet' },
      { type: 'device.command', about: 'A command was answered, failed or timed out' },
    ],
  },
  {
    name: 'Rules and alerts',
    events: [
      { type: 'rule.fired', about: 'A rule started to hold for a device' },
      { type: 'rule.cleared', about: 'It stopped holding' },
      { type: 'alert.fired', about: 'An alert opened' },
      { type: 'alert.resolved', about: 'An alert closed' },
    ],
  },
  {
    name: 'Releases',
    events: [
      { type: 'release.paused', about: 'A rollout paused itself because devices failed' },
      { type: 'release.completed', about: 'A rollout reached its last device' },
    ],
  },
  {
    name: 'Messages',
    events: [
      { type: 'message.received', about: 'A reply came in on WhatsApp' },
      { type: 'message.status', about: 'A message was sent, delivered, read or failed' },
    ],
  },
]

const KNOWN = EVENT_GROUPS.flatMap((g) => g.events.map((e) => e.type))

/** Same rules as floor-webhooks `matches`: exact, `prefix.*`, `*`; empty matches all. */
export function matches(patterns: string[], kind: string) {
  return (
    patterns.length === 0 ||
    patterns.some((p) => p === '*' || p === kind || (p.endsWith('.*') && kind.startsWith(p.slice(0, -1))))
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
  if (!e.enabled) return { label: 'Off', tone: 'neutral' }
  if (e.failed > 0) return { label: 'Failing', tone: 'danger' }
  if (e.retrying > 0) return { label: 'Retrying', tone: 'warning' }
  if (!e.last_delivery_at) return { label: 'Nothing sent yet', tone: 'neutral' }
  return { label: 'Healthy', tone: 'success' }
}

const statusTone = {
  delivered: 'success',
  retrying: 'warning',
  failed: 'danger',
  pending: 'info',
} as const

export function DeliveryBadge({ status }: { status: DeliveryStatus }) {
  return <Badge tone={statusTone[status]}>{status.charAt(0).toUpperCase() + status.slice(1)}</Badge>
}

/**
 * The event filter as checkboxes: "Every event", then each known type by what it's about.
 * Patterns that cover none of the known types (a rule's own event) are kept as they are.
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
  const others = value.filter((p) => p !== '*' && !KNOWN.some((k) => matches([p], k)))
  const checked = (type: string) => all || matches(value, type)

  function toggle(type: string, on: boolean) {
    const chosen = KNOWN.filter((k) => (k === type ? on : checked(k)))
    onChange(chosen.length === KNOWN.length && others.length === 0 ? [] : [...chosen, ...others])
  }

  return (
    <fieldset className="@container m-0 flex flex-col gap-4 border-0 p-0" disabled={disabled}>
      <legend className="sr-only">Events</legend>
      {/* Labels sit beside the checkbox (a button): wrapping it would toggle twice per click. */}
      <div className="flex items-center gap-2.5">
        <Checkbox
          id={`${idPrefix}-all`}
          checked={all}
          disabled={disabled}
          // Unticking it starts from every known type, ready to untick the unwanted ones.
          onCheckedChange={(on) => onChange(on === true ? [] : [...KNOWN])}
        />
        <label htmlFor={`${idPrefix}-all`} className="cursor-pointer text-heading">
          Every event, including ones Floor adds later
        </label>
      </div>
      {all ? null : (
        <div className="grid gap-x-6 gap-y-4 @min-[460px]:grid-cols-2">
          {EVENT_GROUPS.map((g) => (
            <div key={g.name} role="group" aria-label={g.name} className="flex flex-col gap-2.5">
              <span className="text-[12.5px] text-muted-foreground">{g.name}</span>
              {g.events.map((e) => (
                <div key={e.type} className="flex items-start gap-2.5">
                  <Checkbox
                    id={`${idPrefix}-${e.type}`}
                    className="mt-0.5"
                    checked={checked(e.type)}
                    disabled={disabled}
                    aria-describedby={`${idPrefix}-${e.type}-about`}
                    onCheckedChange={(on) => toggle(e.type, on === true)}
                  />
                  <div>
                    <label htmlFor={`${idPrefix}-${e.type}`} className="cursor-pointer font-mono text-[13px] text-heading">
                      {e.type}
                    </label>
                    <span id={`${idPrefix}-${e.type}-about`} className="block text-[13px] text-muted-foreground">
                      {e.about}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          ))}
        </div>
      )}
      {others.length ? (
        <p className="m-0 text-[13px] text-muted-foreground">
          Also <span className="font-mono">{others.join(', ')}</span>
        </p>
      ) : null}
    </fieldset>
  )
}
