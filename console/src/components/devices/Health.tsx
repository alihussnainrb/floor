import type { ConnectionHistory, Device } from '@/lib/api'
import { formatDuration, formatTime, secondsSince } from '@/lib/utils'

type Tile = { label: string; value: string; unit?: string; note?: string; tone?: 'good' | 'bad' }

const num = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : null)

function signalNote(dbm: number) {
  if (dbm >= -70) return 'Good'
  if (dbm >= -85) return 'Fair'
  return 'Weak'
}

/** Known health fields get friendly tiles; anything else numeric or short is shown as is. */
function tiles(health: Record<string, unknown>, registered: string | null): Tile[] {
  const out: Tile[] = []
  const used = new Set<string>()
  const pick = (...keys: string[]) => {
    for (const k of keys) {
      if (k in health && num(health[k]) !== null) {
        used.add(k)
        return num(health[k]) as number
      }
    }
    return null
  }
  const rssi = pick('rssi_dbm', 'rssi', 'signal_dbm')
  if (rssi !== null) out.push({ label: 'Signal', value: String(rssi).replace('-', '−'), unit: 'dBm', note: signalNote(rssi), tone: rssi >= -70 ? 'good' : rssi < -85 ? 'bad' : undefined })
  const uptime = pick('uptime_s', 'uptime')
  if (uptime !== null) out.push({ label: 'Uptime', value: formatDuration(uptime), note: `Since ${formatTime(new Date(Date.now() - uptime * 1000).toISOString())}` })
  const heap = pick('free_heap_kb', 'free_memory_kb', 'heap_free_kb')
  if (heap !== null) out.push({ label: 'Free memory', value: String(heap), unit: 'KB' })
  const temp = pick('temp_c', 'board_temp_c', 'temperature_c')
  if (temp !== null) out.push({ label: 'Board temp', value: String(temp), unit: '°C', note: temp >= 70 ? 'Too hot' : 'Normal', tone: temp >= 70 ? 'bad' : undefined })
  // Firmware: the version Floor has on record (what releases target) leads. A health report that
  // says something else is shown under it, not as a second, contradicting value.
  const fwKey = ['firmware', 'firmware_version', 'fw', 'fw_version'].find((k) => typeof health[k] === 'string')
  if (fwKey) used.add(fwKey)
  const reported = fwKey ? String(health[fwKey]) : null
  if (registered || reported) {
    out.push({
      label: 'Firmware',
      value: registered ?? reported ?? '',
      note: registered && reported && reported !== registered ? `Its health report says ${reported}` : undefined,
    })
  }
  for (const [k, v] of Object.entries(health)) {
    if (used.has(k) || out.length >= 8) continue
    if (num(v) !== null || (typeof v === 'string' && v.length <= 24)) {
      out.push({ label: k.replace(/_/g, ' '), value: String(v) })
    }
  }
  return out
}

export function HealthTiles({ device }: { device: Device }) {
  if (!device.health) {
    return (
      <p className="m-0 text-[14px] text-subtle">
        No health reports yet. The device publishes JSON on{' '}
        <span className="font-mono">
          {device.project}/{device.hardware_id}/health
        </span>{' '}
        (e.g. <span className="font-mono">{'{"rssi_dbm": -71, "uptime_s": 2820, "temp_c": 41}'}</span>).
      </p>
    )
  }
  const list = tiles(device.health, device.firmware_version)
  return (
    <section aria-label="Health" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
      {list.map((t) => (
        <div key={t.label} className="flex min-w-0 flex-col gap-1.5 border-divider px-4 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
          <div className="text-[12.5px] text-muted-foreground first-letter:uppercase">{t.label}</div>
          <div className="truncate text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">
            {t.value}
            {t.unit ? <span className="ml-1 text-[13px] font-normal tracking-normal text-faint">{t.unit}</span> : null}
          </div>
          {t.note ? (
            <div className={`truncate text-[12.5px] ${t.tone === 'good' ? 'text-success' : t.tone === 'bad' ? 'text-destructive' : 'text-faint'}`}>{t.note}</div>
          ) : null}
        </div>
      ))}
    </section>
  )
}

/** The window in 48 blocks: all connected (brand), partly (amber) or not at all (red), as in the design. */
export function ConnectionBar({ history }: { history: ConnectionHistory }) {
  const from = new Date(history.from).getTime()
  const to = new Date(history.to).getTime()
  const n = 48
  const size = (to - from) / n
  const segs = history.segments.map((s) => ({ a: new Date(s.from).getTime(), b: new Date(s.to).getTime(), online: s.online, reason: s.reason }))
  const blocks = Array.from({ length: n }, (_, i) => {
    const a = from + i * size
    const b = a + size
    let up = 0
    let seen = 0
    for (const s of segs) {
      const o = Math.min(b, s.b) - Math.max(a, s.a)
      if (o > 0) {
        seen += o
        if (s.online) up += o
      }
    }
    return { a, b, share: seen ? up / seen : 1 }
  })
  const ticks = [0, 12, 24, 36].map((i) => formatTime(new Date(from + i * size).toISOString()))
  const describe = history.segments
    .filter((s) => !s.online)
    .map((s) => `offline ${formatTime(s.from)} to ${formatTime(s.to)}`)
    .join(', ')
  return (
    <div className="flex flex-col gap-2">
      <div role="img" aria-label={describe || 'Connected the whole time'} className="flex h-[22px] gap-[3px]">
        {blocks.map((k, i) => (
          <div
            key={i}
            title={`${formatTime(new Date(k.a).toISOString())}–${formatTime(new Date(k.b).toISOString())}: ${Math.round(k.share * 100)}% connected`}
            className="flex-1 rounded-[4px] first:rounded-l-md last:rounded-r-md"
            style={{ background: k.share >= 0.999 ? 'var(--brand)' : k.share <= 0.01 ? 'var(--destructive)' : 'var(--warning)', opacity: k.share >= 0.999 ? 0.85 : 1 }}
          />
        ))}
      </div>
      <div className="flex justify-between text-[12.5px] text-faint tabular-nums">
        {ticks.map((t, i) => (
          <span key={i}>{t}</span>
        ))}
        <span>Now</span>
      </div>
    </div>
  )
}

export function connectionSummary(history: ConnectionHistory) {
  const pct = history.connected_ratio * 100
  const share = pct >= 99.95 || pct === 0 ? pct.toFixed(0) : pct.toFixed(1)
  return `${share}% connected · ${history.drops === 0 ? 'no drops' : `${history.drops} drop${history.drops === 1 ? '' : 's'}`}`
}

export function reportedAgo(device: Device) {
  return device.health_at ? `reported ${formatDuration(secondsSince(device.health_at))} ago` : ''
}

/** "Connected 23 h 2 m · dropped once, from 02:30 to 03:28", and the share as a number. */
export function connectionStory(history: ConnectionHistory) {
  const up = history.segments
    .filter((s) => s.online)
    .reduce((t, s) => t + (new Date(s.to).getTime() - new Date(s.from).getTime()) / 1000, 0)
  const start = new Date(history.from).getTime()
  const drops = history.segments.filter((s) => !s.online && new Date(s.from).getTime() > start)
  const pct = history.connected_ratio * 100
  const share = `${pct >= 99.95 || pct === 0 ? pct.toFixed(0) : pct.toFixed(1)}%`
  let story = `Connected ${formatDuration(Math.round(up))}`
  if (drops.length === 0) story += ' · no drops'
  else if (drops.length === 1) {
    const d = drops[0]
    const open = new Date(d.to).getTime() >= new Date(history.to).getTime() - 60_000
    story += open ? ` · offline since ${formatTime(d.from)}` : ` · dropped once, from ${formatTime(d.from)} to ${formatTime(d.to)}`
  } else story += ` · dropped ${drops.length} times, last at ${formatTime(drops[drops.length - 1].from)}`
  return { story, share, pct }
}
