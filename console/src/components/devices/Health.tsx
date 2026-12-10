import type { ConnectionHistory, Device } from '@/lib/api'
import { formatDuration, formatTime, formatWhen, secondsSince } from '@/lib/utils'

type Tile = { label: string; value: string; note?: string }

const num = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : null)

function signalNote(dbm: number) {
  if (dbm >= -70) return 'good'
  if (dbm >= -85) return 'fair'
  return 'weak'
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
  if (rssi !== null) out.push({ label: 'Signal', value: `${rssi} dBm`, note: signalNote(rssi) })
  const uptime = pick('uptime_s', 'uptime')
  if (uptime !== null) out.push({ label: 'Uptime', value: formatDuration(uptime) })
  const heap = pick('free_heap_kb', 'free_memory_kb', 'heap_free_kb')
  if (heap !== null) out.push({ label: 'Free memory', value: `${heap} KB` })
  const temp = pick('temp_c', 'board_temp_c', 'temperature_c')
  if (temp !== null) out.push({ label: 'Board temp', value: `${temp} °C`, note: temp >= 70 ? 'too hot' : undefined })
  // Firmware: the version Floor has on record (what releases target) leads. A health report that
  // says something else is shown under it, not as a second, contradicting value.
  const fwKey = ['firmware', 'firmware_version', 'fw', 'fw_version'].find((k) => typeof health[k] === 'string')
  if (fwKey) used.add(fwKey)
  const reported = fwKey ? String(health[fwKey]) : null
  if (registered || reported) {
    out.push({
      label: 'Firmware',
      value: registered ?? reported ?? '',
      note: registered && reported && reported !== registered ? `its health report says ${reported}` : undefined,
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
          <div className="text-[12.5px] capitalize text-muted-foreground">{t.label}</div>
          <div className="truncate text-[20px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">{t.value}</div>
          {t.note ? <div className="truncate text-[12px] text-faint">{t.note}</div> : null}
        </div>
      ))}
    </section>
  )
}

/** Online (brand) and offline (amber) stretches over the window, as in the design. */
export function ConnectionBar({ history }: { history: ConnectionHistory }) {
  const total = new Date(history.to).getTime() - new Date(history.from).getTime()
  const drops = history.segments.filter((s) => !s.online && new Date(s.from).getTime() > new Date(history.from).getTime())
  const describe = history.segments
    .map((s) => `${s.online ? 'connected' : 'offline'} ${formatTime(s.from)} to ${formatTime(s.to)}`)
    .join(', ')
  return (
    <div className="flex flex-col gap-2">
      <div role="img" aria-label={describe} className="flex h-[22px] gap-0.5 overflow-hidden rounded-md">
        {history.segments.map((s, i) => {
          const share = (new Date(s.to).getTime() - new Date(s.from).getTime()) / total
          return (
            <div
              key={i}
              title={`${s.online ? 'Connected' : 'Offline'} ${formatTime(s.from)}–${formatTime(s.to)}${s.reason ? ` (${s.reason})` : ''}`}
              style={{ flex: Math.max(share, 0.004), background: s.online ? 'var(--brand)' : 'var(--warning)' }}
            />
          )
        })}
      </div>
      <div className="flex justify-between text-[13px] text-muted-foreground">
        <span>{formatWhen(history.from)}</span>
        {drops.length ? (
          <span>
            last drop {formatTime(drops[drops.length - 1].from)}
            {drops[drops.length - 1].reason ? ` (${drops[drops.length - 1].reason})` : ''}
          </span>
        ) : null}
        <span>now</span>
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
