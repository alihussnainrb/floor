import { useEffect, useId, useMemo, useRef, useState } from 'react'

import { cn } from '@/lib/utils'

export interface AreaPoint {
  /** Unix seconds. */
  t: number
  v: number
}

function niceStep(span: number, ticks = 3) {
  const raw = span / ticks || 1
  const mag = 10 ** Math.floor(Math.log10(raw))
  const n = raw / mag
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 5 ? 5 : 10) * mag
}

/** A smooth path through the points (monotone cubic: never overshoots between two readings). */
export function smooth(xy: [number, number][]) {
  if (xy.length < 2) return xy.length ? `M${xy[0][0]},${xy[0][1]}` : ''
  const n = xy.length
  const d: number[] = []
  const m: number[] = []
  for (let i = 0; i < n - 1; i++) d.push((xy[i + 1][1] - xy[i][1]) / (xy[i + 1][0] - xy[i][0] || 1))
  m.push(d[0])
  for (let i = 1; i < n - 1; i++) m.push(d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2)
  m.push(d[n - 2])
  let path = `M${xy[0][0]},${xy[0][1]}`
  for (let i = 0; i < n - 1; i++) {
    const [x0, y0] = xy[i]
    const [x1, y1] = xy[i + 1]
    const h = (x1 - x0) / 3
    path += ` C${x0 + h},${y0 + m[i] * h} ${x1 - h},${y1 - m[i + 1] * h} ${x1},${y1}`
  }
  return path
}

const PAD_L = 40
const PAD_R = 8
const PAD_T = 14
const PAD_B = 26

/**
 * One value over time as a soft area under a smooth line, with an optional dashed limit (the
 * most it can be) and a reading under the pointer. Sizes itself to its box.
 */
export function AreaChart({
  points,
  limit,
  limitLabel,
  height = 220,
  label,
  formatTime,
  formatValue = (v) => String(v),
  className,
}: {
  points: AreaPoint[]
  limit?: number
  limitLabel?: string
  height?: number
  /** What the chart shows, for screen readers. */
  label: string
  /** The x-axis label for a time, and the reading's heading. */
  formatTime: (t: number, where: 'axis' | 'reading') => string
  formatValue?: (v: number) => string
  className?: string
}) {
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(640)
  const [hover, setHover] = useState<number | null>(null)
  const id = useId().replace(/:/g, '')
  useEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(([e]) => setWidth(Math.max(240, Math.round(e.contentRect.width))))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const geo = useMemo(() => {
    if (points.length === 0) return null
    const vs = points.map((p) => p.v)
    const top = Math.max(...vs, limit ?? -Infinity)
    const low = Math.min(...vs)
    // Room around the line so a flat fleet doesn't sit on the floor of the chart.
    const span = Math.max(top - low, Math.max(4, top * 0.05))
    const step = niceStep(span)
    const y0 = Math.max(0, Math.floor((low - span * 0.15) / step) * step)
    const y1 = Math.ceil((top + span * 0.08) / step) * step
    const t0 = points[0].t
    const t1 = points[points.length - 1].t
    const x = (t: number) => PAD_L + ((t - t0) / (t1 - t0 || 1)) * (width - PAD_L - PAD_R)
    const y = (v: number) => PAD_T + (1 - (v - y0) / (y1 - y0 || 1)) * (height - PAD_T - PAD_B)
    const ticks: number[] = []
    for (let v = y0; v <= y1 + 1e-9; v += step) ticks.push(v)
    const xy = points.map((p) => [x(p.t), y(p.v)] as [number, number])
    const line = smooth(xy)
    const area = `${line} L${xy[xy.length - 1][0]},${height - PAD_B} L${xy[0][0]},${height - PAD_B} Z`
    const labels = Array.from({ length: 5 }, (_, i) => t0 + ((t1 - t0) * i) / 4)
    return { x, y, ticks, line, area, labels, xy }
  }, [points, limit, width, height])

  if (!geo) return <div ref={box} className={cn('w-full', className)} style={{ height }} />

  const pick = (clientX: number) => {
    const rect = box.current?.getBoundingClientRect()
    if (!rect) return
    const px = clientX - rect.left
    let best = 0
    geo.xy.forEach(([x], i) => {
      if (Math.abs(x - px) < Math.abs(geo.xy[best][0] - px)) best = i
    })
    setHover(best)
  }
  const h = hover !== null ? points[hover] : null
  const hx = hover !== null ? geo.xy[hover][0] : 0
  const hy = hover !== null ? geo.xy[hover][1] : 0

  return (
    <div
      ref={box}
      className={cn('relative w-full select-none', className)}
      style={{ height }}
      onPointerMove={(e) => pick(e.clientX)}
      onPointerLeave={() => setHover(null)}
    >
      <svg width={width} height={height} role="img" aria-label={label} className="block overflow-visible">
        <defs>
          <linearGradient id={`fill-${id}`} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0%" stopColor="var(--chart-1)" stopOpacity="0.28" />
            <stop offset="100%" stopColor="var(--chart-1)" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        {geo.ticks.map((v) => (
          <g key={v}>
            <line x1={PAD_L} x2={width - PAD_R} y1={geo.y(v)} y2={geo.y(v)} stroke="var(--chart-grid)" />
            <text x={PAD_L - 10} y={geo.y(v) + 4} textAnchor="end" className="fill-faint text-[11.5px] tabular-nums">
              {formatValue(v)}
            </text>
          </g>
        ))}
        {limit !== undefined ? (
          <g>
            <line
              x1={PAD_L}
              x2={width - PAD_R}
              y1={geo.y(limit)}
              y2={geo.y(limit)}
              stroke="var(--faint)"
              strokeDasharray="4 4"
              strokeOpacity="0.7"
            />
            {limitLabel ? (
              <text x={width - PAD_R} y={geo.y(limit) - 6} textAnchor="end" className="fill-muted-foreground text-[11.5px]">
                {limitLabel}
              </text>
            ) : null}
          </g>
        ) : null}
        <path d={geo.area} fill={`url(#fill-${id})`} />
        <path d={geo.line} fill="none" stroke="var(--chart-1)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
        {geo.labels.map((t, i) => (
          <text
            key={t}
            x={geo.x(t)}
            y={height - 6}
            textAnchor={i === 0 ? 'start' : i === 4 ? 'end' : 'middle'}
            className="fill-faint text-[11.5px] tabular-nums"
          >
            {i === 4 ? 'Now' : formatTime(t, 'axis')}
          </text>
        ))}
        {h ? (
          <g>
            <line x1={hx} x2={hx} y1={PAD_T} y2={height - PAD_B} stroke="var(--faint)" strokeOpacity="0.6" />
            <circle cx={hx} cy={hy} r="5" fill="var(--card)" stroke="var(--chart-1)" strokeWidth="2.5" />
          </g>
        ) : null}
      </svg>
      {h ? (
        <div
          className="pointer-events-none absolute top-1 rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[12.5px] shadow-[var(--float-shadow)]"
          style={hx > width - 170 ? { right: width - hx + 12 } : { left: hx + 12 }}
        >
          <div className="text-muted-foreground">{formatTime(h.t, 'reading')}</div>
          <div className="font-medium text-heading tabular-nums">{formatValue(h.v)}</div>
        </div>
      ) : null}
    </div>
  )
}
