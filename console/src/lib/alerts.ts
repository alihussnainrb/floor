import type { Alert } from '@/lib/api'

// Alerts as people read them. Floor opens one per device, so a power cut opens one for every lamp
// on the street: Home, Alerts and the sidebar's count show those as one thing that needs someone.

/** Alerts of one rule that are going off together. */
export interface AlertGroup {
  key: string
  /** The rule's name, without the project in front: `battery-low`, `Device offline`. */
  rule: string
  /** Whether it's one of the project's own rules (Watch › Rules) rather than Floor's. */
  own: boolean
  /** Worst first, then the oldest. */
  alerts: Alert[]
  severity: Alert['severity']
  /** `Battery low on 2 devices`, or the alert's own words when it's alone. */
  title: string
  /** When the first of them started. */
  since: string
}

/** Floor's rule for a device that went quiet. */
export const OFFLINE_RULE = 'Device offline'

/** `battery-low` as a sentence starts: `Battery low`. */
function spoken(rule: string) {
  const words = rule.replace(/[-_]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

/** One alert, in the words for a page about its project (`slug`): the project goes unsaid. */
export function alertText(a: Alert, slug?: string) {
  if (a.rule === OFFLINE_RULE && a.labels.device) return `${a.labels.device} is offline`
  const text = a.summary || spoken(a.rule.replace(/^[^/]+\//, ''))
  return slug ? text.replace(` in ${slug} `, ' ').replace(new RegExp(` in ${slug}$`), '') : text
}

/** What a group's alerts are about: `device`, `camera`, or neither. */
function kindOf(alerts: Alert[]) {
  for (const k of ['device', 'camera'] as const) if (alerts.every((a) => a.labels[k])) return k
  return null
}

function groupTitle(rule: string, alerts: Alert[], slug: string | undefined, place: string | null) {
  const where = place ? ` in ${place}` : ''
  if (alerts.length === 1) return alertText(alerts[0], slug) + where
  const kind = kindOf(alerts)
  if (rule === OFFLINE_RULE) return `${alerts.length} devices are offline${where}`
  return kind ? `${spoken(rule)} on ${alerts.length} ${kind}s${where}` : `${spoken(rule)}, ${alerts.length} times`
}

/**
 * Alerts by rule, the most severe rule first, then the newest. With `placeOf`, a group whose
 * devices are all in one place says where.
 */
export function groupAlerts(alerts: Alert[], slug?: string, placeOf?: (device: string) => string | null | undefined): AlertGroup[] {
  const by = new Map<string, Alert[]>()
  for (const a of alerts) by.set(a.rule, [...(by.get(a.rule) ?? []), a])
  const start = (a: Alert) => a.fired_at ?? a.started_at
  const rank = (s: Alert['severity']) => (s === 'critical' ? 0 : 1)
  return [...by.entries()]
    .map(([key, list]): AlertGroup => {
      const sorted = [...list].sort((a, b) => rank(a.severity) - rank(b.severity) || start(a).localeCompare(start(b)))
      const own = !!slug && key.startsWith(`${slug}/`)
      const rule = own ? key.slice(slug.length + 1) : key
      const places = new Set(sorted.map((a) => (a.labels.device && placeOf?.(a.labels.device)) || ''))
      const place = places.size === 1 ? [...places][0] || null : null
      return {
        key,
        rule,
        own,
        alerts: sorted,
        severity: sorted[0].severity,
        title: groupTitle(rule, sorted, slug, place),
        since: sorted.map(start).sort()[0],
      }
    })
    .sort((a, b) => rank(a.severity) - rank(b.severity) || b.since.localeCompare(a.since))
}
