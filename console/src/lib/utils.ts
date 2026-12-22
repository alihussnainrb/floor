export { cn } from 'cn'

/** The modifier key for shortcuts: ⌘ on a Mac, Ctrl elsewhere. */
export const MOD = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'

/**
 * Times show in the time zone of whoever is looking: the browser's, unless they picked one
 * (Account › Time zone, kept in this browser). Never a fixed zone: an operator in Lahore and one
 * in London read the same log line in their own time.
 */
const ZONE_KEY = 'floor.timezone'

export function timeZone(): string | undefined {
  try {
    return localStorage.getItem(ZONE_KEY) || undefined
  } catch {
    return undefined
  }
}

export function setTimeZone(zone: string | null) {
  try {
    if (zone) localStorage.setItem(ZONE_KEY, zone)
    else localStorage.removeItem(ZONE_KEY)
  } catch {
    // private window: for this visit only
  }
}

/** The zone times are shown in, as a name: `Asia/Karachi`, `Europe/London`. */
export function timeZoneName() {
  return timeZone() ?? Intl.DateTimeFormat().resolvedOptions().timeZone
}

/** Every zone the browser knows by name, UTC first. */
export function timeZones(): string[] {
  return ['UTC', ...Intl.supportedValuesOf('timeZone').filter((z) => z !== 'UTC')]
}

/** `14:20`, the time it is in `zone`, or null when there's no such zone. */
export function timeIn(zone: string, d = new Date()): string | null {
  try {
    return new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', timeZone: zone }).format(d)
  } catch {
    return null
  }
}

/** `PKT`, `GMT+1`: the short name of the zone, for a time that names it. */
export function zoneAbbr(d = new Date()) {
  const part = new Intl.DateTimeFormat('en-GB', { timeZoneName: 'short', timeZone: timeZone() })
    .formatToParts(d)
    .find((p) => p.type === 'timeZoneName')
  return part?.value ?? ''
}

/** `12 Sep 2026`, in your time zone. */
export function formatDate(iso: string) {
  return new Intl.DateTimeFormat('en-GB', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    timeZone: timeZone(),
  }).format(new Date(iso))
}

/** `12 Sep, 14:20`, in your time zone. */
export function formatDateTime(iso: string) {
  return new Intl.DateTimeFormat('en-GB', {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: timeZone(),
  }).format(new Date(iso))
}

/** `14:20`, in your time zone. */
export function formatTime(iso: string) {
  return new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: timeZone(),
  }).format(new Date(iso))
}

/** `Tuesday 3 November, 14:27 PKT`, in your time zone. */
export function formatNow(now = new Date()) {
  const day = new Intl.DateTimeFormat('en-GB', {
    weekday: 'long',
    day: 'numeric',
    month: 'long',
    timeZone: timeZone(),
  }).format(now)
  const time = new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: timeZone(),
  }).format(now)
  return `${day.replace(',', '')}, ${time} ${zoneAbbr(now)}`
}

/** `AK` for "Ayesha Khan". */
export function initials(name: string) {
  const parts = name.trim().split(/\s+/)
  const first = parts[0]?.[0] ?? ''
  const last = parts.length > 1 ? (parts[parts.length - 1]?.[0] ?? '') : ''
  return (first + last).toUpperCase()
}

function localDay(d: Date) {
  return new Intl.DateTimeFormat('en-CA', { timeZone: timeZone() }).format(d)
}

/** `Today 14:20`, `Yesterday 09:10`, or `2 Nov`, in your time zone. */
export function formatWhen(iso: string, now = new Date()) {
  const d = new Date(iso)
  const time = new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: timeZone(),
  }).format(d)
  if (localDay(d) === localDay(now)) return `Today ${time}`
  const yesterday = new Date(now.getTime() - 86_400_000)
  if (localDay(d) === localDay(yesterday)) return `Yesterday ${time}`
  return new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: timeZone() }).format(d)
}

/** The same, inside a sentence: `today 14:20`, `yesterday 09:10`, `2 Nov`. */
export function whenIn(iso: string) {
  return formatWhen(iso).replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())
}

/**
 * How long ago, for lists that change by the minute: `12 s ago`, `4 min ago`, `3 h ago`, `2 d ago`,
 * then the date. `short` drops "ago" and the spaces (`now`, `4m`, `3h`, `2d`), for tight columns.
 */
export function formatAgo(iso: string, short = false, now = Date.now()) {
  const s = Math.max(0, Math.round((now - Date.parse(iso)) / 1000))
  const [n, unit] =
    s < 60 ? [s, short ? 's' : ' s'] : s < 3600 ? [Math.floor(s / 60), short ? 'm' : ' min'] : s < 86_400 ? [Math.floor(s / 3600), short ? 'h' : ' h'] : s < 7 * 86_400 ? [Math.floor(s / 86_400), short ? 'd' : ' d'] : [0, '']
  if (!unit) return new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: timeZone() }).format(new Date(iso))
  if (short && s < 60) return 'now'
  return short ? `${n}${unit}` : `${n}${unit} ago`
}

/** `14:27:02` in your time zone, with the day in front when it isn't today. */
export function formatClock(iso: string, now = new Date()) {
  const d = new Date(iso)
  const time = new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
    timeZone: timeZone(),
  }).format(d)
  if (localDay(d) === localDay(now)) return time
  const day = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: timeZone() }).format(d)
  return `${day} ${time}`
}

/** Whole days from now until `iso` (0 if already past). */
export function daysUntil(iso: string, now = new Date()) {
  return Math.max(0, Math.ceil((new Date(iso).getTime() - now.getTime()) / 86_400_000))
}

/** `3.1 GB`, `18.7 MB`, `640 kB`, `12 B` (decimal units, as Postgres and S3 report). */
export function formatBytes(bytes: number) {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} kB`
  return `${bytes} B`
}

/** `formatBytes` as a big number and its unit, for a stat. */
export function splitBytes(bytes: number | null | undefined): { value: string; unit?: string } {
  if (bytes == null) return { value: '—' }
  const [value, unit] = formatBytes(bytes).split(' ')
  return { value, unit }
}

/** `47 min`, `3 h 12 min`, `5 days`. */
export function formatDuration(secs: number) {
  const s = Math.max(0, Math.round(secs))
  if (s < 60) return `${s} s`
  if (s < 3600) return `${Math.round(s / 60)} min`
  if (s < 86_400) {
    const h = Math.floor(s / 3600)
    const m = Math.round((s % 3600) / 60)
    return m ? `${h} h ${m} min` : `${h} h`
  }
  const d = Math.round(s / 86_400)
  return `${d} day${d === 1 ? '' : 's'}`
}

/** Seconds since an ISO time (0 for the future). */
export function secondsSince(iso: string, now = Date.now()) {
  return Math.max(0, (now - new Date(iso).getTime()) / 1000)
}

/** Things that happened within ten minutes of each other, newest first, as one happening. */
export function together<T>(xs: T[], at: (x: T) => string): T[][] {
  const sorted = [...xs].sort((a, b) => at(b).localeCompare(at(a)))
  const out: T[][] = []
  for (const x of sorted) {
    const last = out.at(-1)
    if (last && Date.parse(at(last[0])) - Date.parse(at(x)) < 600_000) last.push(x)
    else out.push([x])
  }
  return out
}

/** `SL-LT-1873, SL-LT-1880 and 5 more`. */
export function listed(names: string[]) {
  if (names.length > 3) return `${names.slice(0, 2).join(', ')} and ${names.length - 2} more`
  return names.join(', ').replace(/, ([^,]*)$/, ' and $1')
}

/** `1 reply`, `1,240 replies`: a count with its word, the plural given when it isn't just an s. */
export function plural(n: number, one: string, many = `${one}s`) {
  return `${n.toLocaleString('en-GB')} ${n === 1 ? one : many}`
}
