// Words for device type definitions: healthy ranges, defaults, arguments and durations, as the
// Types page and the rule editor show them.

import type { CommandArg, SettingDef, TelemetryField } from '@/lib/api'

const nf = new Intl.NumberFormat('en-GB', { maximumFractionDigits: 2 })

export function num(n: number) {
  return nf.format(n).replace('-', '−')
}

/** `86 W`, `70%`, `39 °C`. */
export function withUnit(n: number, unit?: string | null) {
  if (!unit) return num(n)
  return unit === '%' ? `${num(n)}%` : `${num(n)} ${unit}`
}

/** What a field name ends in when it carries its unit: the unit shows beside the value instead. */
const SUFFIX: Record<string, string> = {
  pct: '%', percent: '%', v: 'V', mv: 'mV', a: 'A', ma: 'mA', w: 'W', kw: 'kW', kwh: 'kWh', c: '°C', f: '°F', dbm: 'dBm', lx: 'lx',
  hz: 'Hz', pa: 'Pa', hpa: 'hPa', kb: 'KB', mb: 'MB', kbps: 'kbps', ms: 'ms', s: 's', m: 'm', km: 'km', kmh: 'km/h', rpm: 'rpm',
}
const ACRONYMS = new Set(['cpu', 'gpu', 'ram', 'gps', 'ph', 'id', 'ip', 'co2', 'pm25', 'rssi', 'snr', 'usb', 'sim', 'lte', 'led', 'ac', 'dc'])

/** A field's name in words: `mains_v` in volts → `Mains`, `cabinet_open` → `Cabinet open`, `rssi_dbm` → `RSSI`. */
export function fieldLabel(name: string, unit?: string | null) {
  const words = name.split(/[_.\s]+/).filter(Boolean)
  if (words.length > 1 && unit && SUFFIX[words.at(-1)!.toLowerCase()]?.toLowerCase() === unit.toLowerCase()) words.pop()
  const text = words.map((w) => (ACRONYMS.has(w.toLowerCase()) ? (w.toLowerCase() === 'ph' ? 'pH' : w.toUpperCase()) : w)).join(' ')
  return text.charAt(0).toUpperCase() + text.slice(1)
}

/** A field's name in words and the unit its ending gives away, for a report with no type behind it. */
export function guessField(name: string): { label: string; unit?: string } {
  const last = name.split(/[_.\s]+/).at(-1)!.toLowerCase()
  const unit = name.includes('_') ? SUFFIX[last] : undefined
  return { label: fieldLabel(name, unit), unit }
}

/** A reading, in the words of its type: `231.6 V`, `Yes`. */
export function reading(v: number, type?: string | null, unit?: string | null) {
  if (type === 'bool') return v >= 0.5 ? 'Yes' : 'No'
  return withUnit(v, unit)
}

/** 300 → `300 s`, 600 → `10 min`, 7200 → `2 h`. */
export function secs(s: number) {
  if (s % 86400 === 0 && s >= 86400) return `${s / 86400} d`
  if (s % 3600 === 0 && s >= 3600) return `${s / 3600} h`
  if (s % 60 === 0 && s >= 120) return `${s / 60} min`
  return `${s} s`
}

/** `30s` → 30. */
export function parseDuration(v: unknown): number | null {
  if (typeof v === 'number') return v
  if (typeof v !== 'string') return null
  const m = /^(\d+)\s*(s|m|h|d)?$/.exec(v.trim())
  if (!m) return null
  const n = Number(m[1])
  return n * ({ s: 1, m: 60, h: 3600, d: 86400 } as Record<string, number>)[m[2] ?? 's']!
}

function span([lo, hi]: [number, number], unit?: string) {
  const u = unit === '%' ? '%' : unit ? ` ${unit}` : ''
  if (lo < 0) return `${num(lo)} to ${num(hi)}${u}`
  return `${num(lo)}–${num(hi)}${u}`
}

/** What a healthy device sends for this field, in words. */
export function expected(f: TelemetryField): string {
  const parts: string[] = []
  if (f.expect_on) parts.push(`${span(f.expect_on, f.unit)} when on`)
  if (f.expect_off) {
    parts.push(
      f.expect_off[0] === 0
        ? `under ${withUnit(f.expect_off[1], f.unit)} when off`
        : `${span(f.expect_off, f.unit)} when off`,
    )
  }
  if (f.expect) parts.push(span(f.expect, f.unit))
  const lasting = f.alert_for_secs ? ` for ${secs(f.alert_for_secs)}` : ''
  if (f.alert_over != null) parts.push(`alerts above ${withUnit(f.alert_over, f.unit)}${lasting}`)
  if (f.alert_under != null) parts.push(`alerts under ${withUnit(f.alert_under, f.unit)}${lasting}`)
  if (f.type === 'counter') parts.push('only goes up; a reset is flagged, not stored as a drop')
  if (f.from) {
    const scale = f.div ? ` ÷ ${num(f.div)}` : f.mul ? ` × ${num(f.mul)}` : ''
    parts.push(`read from ${f.from}${scale}`)
  }
  if (f.renamed_from) parts.push(`was ${f.renamed_from}`)
  if (f.note) parts.push(f.note)
  const text = parts.join('; ')
  return text ? text[0]!.toUpperCase() + text.slice(1) : '—'
}

function show(v: unknown, kind: SettingDef['type']): string {
  if (v == null) return '—'
  if (kind === 'bool') return v ? 'On' : 'Off'
  if (kind === 'duration') {
    const s = parseDuration(v)
    return s == null ? String(v) : secs(s)
  }
  return String(v)
}

export function settingDefault(s: SettingDef) {
  return show(s.default, s.type)
}

export function settingAllowed(s: SettingDef) {
  if (s.type === 'bool') return 'On or off'
  if (s.type === 'enum') return (s.values ?? []).join(', ')
  if (s.range) return `${show(s.range[0], s.type)} to ${show(s.range[1], s.type)}`
  return s.note ?? 'Anything'
}

export function argText(a: CommandArg) {
  return a.min != null && a.max != null ? `${a.name}: ${num(a.min)}–${num(a.max)}` : `${a.name}: ${a.type}`
}

/** A line diff for two type files: `-` lines from `a`, `+` lines from `b`, the rest shared. */
export function lineDiff(a: string, b: string): { kind: ' ' | '-' | '+'; text: string }[] {
  const x = a.split('\n')
  const y = b.split('\n')
  const n = x.length
  const m = y.length
  const lcs: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0))
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      lcs[i]![j] = x[i] === y[j] ? lcs[i + 1]![j + 1]! + 1 : Math.max(lcs[i + 1]![j]!, lcs[i]![j + 1]!)
    }
  }
  const out: { kind: ' ' | '-' | '+'; text: string }[] = []
  let i = 0
  let j = 0
  while (i < n && j < m) {
    if (x[i] === y[j]) {
      out.push({ kind: ' ', text: x[i]! })
      i++
      j++
    } else if (lcs[i + 1]![j]! >= lcs[i]![j + 1]!) {
      out.push({ kind: '-', text: x[i++]! })
    } else {
      out.push({ kind: '+', text: y[j++]! })
    }
  }
  while (i < n) out.push({ kind: '-', text: x[i++]! })
  while (j < m) out.push({ kind: '+', text: y[j++]! })
  return out
}
