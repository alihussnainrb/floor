import { fieldLabel, guessField } from '@/components/devices/typeText'
import { Stat, Stats } from '@/components/ui/stats'
import type { ConnectionHistory, Device } from '@/lib/api'
import { formatDuration, formatTime, secondsSince } from '@/lib/utils'

type Tile = { label: string; value: string; unit?: string; note?: string; tone?: 'good' | 'bad' }

const num = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : null)

function signalNote(dbm: number) {
  if (dbm >= -70) return 'Good'
  if (dbm >= -85) return 'Fair'
  return 'Weak'
}

/** `238 MB`, `140 KB`: what a board or a Linux box has free. */
function memory(bytes: number) {
  if (bytes >= 1024 ** 3) return { value: (bytes / 1024 ** 3).toFixed(1), unit: 'GB' }
  return bytes >= 1024 ** 2 ? { value: String(Math.round(bytes / 1024 ** 2)), unit: 'MB' } : { value: String(Math.round(bytes / 1024)), unit: 'KB' }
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
  const heapKb = pick('free_heap_kb', 'free_memory_kb', 'heap_free_kb', 'free_mem_kb')
  const heapB = heapKb === null ? pick('free_heap', 'free_memory', 'free_heap_bytes', 'free_memory_bytes', 'heap_free') : null
  const free = heapKb !== null ? heapKb * 1024 : heapB
  if (free !== null) {
    const totalKb = pick('total_heap_kb', 'total_memory_kb', 'heap_total_kb')
    const total = totalKb !== null ? totalKb * 1024 : pick('total_heap', 'total_memory', 'total_memory_bytes')
    out.push({ label: 'Free memory', ...memory(free), note: total !== null ? `Of ${memory(total).value} ${memory(total).unit}` : undefined })
  }
  const temp = pick('temp_c', 'board_temp_c', 'temperature_c', 'cpu_temp_c')
  if (temp !== null) out.push({ label: 'Board temp', value: String(temp), unit: '°C', note: temp >= 70 ? 'Too hot' : 'Normal', tone: temp >= 70 ? 'bad' : undefined })
  const cpu = pick('cpu_pct', 'cpu_percent', 'cpu_load_pct', 'cpu')
  if (cpu !== null) out.push({ label: 'CPU', value: String(Math.round(cpu)), unit: '%', note: cpu >= 90 ? 'Working hard' : undefined, tone: cpu >= 90 ? 'bad' : undefined })
  const battery = pick('battery_pct', 'battery')
  if (battery !== null) out.push({ label: 'Battery', value: String(Math.round(battery)), unit: '%', note: battery < 20 ? 'Low' : undefined, tone: battery < 20 ? 'bad' : undefined })
  // Firmware shows in the page's details, as Floor has it on record (what releases target). Only a
  // health report that says something else is worth a tile.
  const fwKey = ['firmware', 'firmware_version', 'fw', 'fw_version'].find((k) => typeof health[k] === 'string')
  if (fwKey) used.add(fwKey)
  const reported = fwKey ? String(health[fwKey]) : null
  if (reported && reported !== registered) {
    out.push({ label: 'Firmware', value: reported, note: registered ? `Floor has ${registered} on record` : undefined, tone: registered ? 'bad' : undefined })
  }
  for (const [k, v] of Object.entries(health)) {
    if (used.has(k) || out.length >= 6) continue
    if (num(v) !== null) {
      const g = guessField(k)
      out.push({ label: g.label, value: (v as number).toLocaleString('en-GB'), unit: g.unit })
    } else if (typeof v === 'boolean') out.push({ label: fieldLabel(k), value: v ? 'Yes' : 'No' })
    else if (typeof v === 'string' && v.length <= 24) out.push({ label: fieldLabel(k), value: v })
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
    <Stats label="Health">
      {list.map((t) => (
        <Stat key={t.label} label={t.label} value={t.value} unit={t.unit} foot={t.note} footTone={t.tone === 'good' ? 'success' : t.tone === 'bad' ? 'danger' : 'muted'} />
      ))}
    </Stats>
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
