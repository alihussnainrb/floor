import { useId, useMemo, useState } from 'react'

import { cn } from '@/lib/utils'

/** Categorical colours for groups, in order; distinct in hue and lightness. */
export const SERIES_COLORS = ['var(--chart-1)', 'var(--chart-2)', 'var(--chart-3)', 'var(--chart-4)', 'var(--chart-5)', '#c9a24a', '#8fbf5a', '#8a96a8']

export interface TimeSeries {
  key: string
  label: string
  color: string
  /** [unix seconds, value] */
  points: [number, number][]
  dashed?: boolean
}

const W = 720
const H = 240
const PAD_L = 44
const PAD_B = 22

function niceStep(max: number) {
  const raw = max / 4
  const mag = 10 ** Math.floor(Math.log10(raw || 1))
  const n = raw / mag
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 5 ? 5 : 10) * mag
}

function clock(t: number, long: boolean) {
  const d = new Date(t * 1000)
  return long
    ? d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })
    : d.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })
}

/**
 * Lines over time, one per group, with a legend, a y axis in the field's unit and a reading
 * under the pointer. Dashed series are comparisons (the usual night).
 */
export function TimeChart({
  series,
  from,
  to,
  unit,
  label,
  height = 260,
  endsNow = true,
}: {
  series: TimeSeries[]
  from: number
  to: number
  unit?: string | null
  label: string
  height?: number
  /** Label the last tick "now". */
  endsNow?: boolean
}) {
  const id = useId()
  const [hover, setHover] = useState<number | null>(null)
  const values = series.flatMap((s) => s.points.map((p) => p[1]))
  const dataLo = values.length ? Math.min(...values) : 0
  const dataHi = values.length ? Math.max(...values) : 0
  // A reading that sits far from zero (mains at 229 V) is drawn around where it is, not against 0.
  const zoom = dataLo > 0 && dataHi - dataLo < dataHi * 0.5
  const span = dataHi - dataLo || Math.abs(dataHi) * 0.05 || 1
  const step = zoom ? niceStep(span * 1.4) : niceStep(Math.max(dataHi, 0) - Math.min(0, dataLo) || 1)
  const lo = zoom ? Math.floor((dataLo - span * 0.2) / step) * step : Math.min(0, dataLo)
  const top = zoom ? Math.ceil((dataHi + span * 0.2) / step) * step : Math.ceil(Math.max(dataHi, 0) / step) * step || step
  // A share stops at 100%, so its axis does too.
  const hi = unit === '%' && dataHi <= 100 ? Math.min(top, 100) : top
  const ticks = useMemo(() => {
    const out: number[] = []
    for (let v = Math.floor(lo / step) * step; v <= hi + 1e-9; v += step) out.push(v)
    return out
  }, [lo, hi, step])
  const x = (t: number) => PAD_L + ((t - from) / Math.max(1, to - from)) * (W - PAD_L - 6)
  const y = (v: number) => H - PAD_B - ((v - lo) / Math.max(1e-9, hi - lo)) * (H - PAD_B - 8)
  const long = to - from > 2 * 86400
  const xTicks = [0, 0.25, 0.5, 0.75, 1].map((f) => from + f * (to - from))
  const fmt = (v: number) =>
    `${new Intl.NumberFormat('en-GB', { maximumFractionDigits: v >= 100 ? 0 : 1 }).format(v)}${unit ? (unit === '%' ? '%' : ` ${unit}`) : ''}`

  // The reading nearest the pointer, per series.
  const at =
    hover == null
      ? null
      : series
          .map((s) => {
            let best: [number, number] | null = null
            for (const p of s.points) if (!best || Math.abs(p[0] - hover) < Math.abs(best[0] - hover)) best = p
            return best ? { s, p: best } : null
          })
          .filter((r): r is { s: TimeSeries; p: [number, number] } => r != null)

  if (values.length === 0) {
    return (
      <div className="flex items-center justify-center text-[14px] text-muted-foreground" style={{ height }}>
        No readings in this range
      </div>
    )
  }
  return (
    <figure className="m-0 flex flex-col gap-2">
      <ul className="m-0 flex list-none flex-wrap gap-x-4 gap-y-1 p-0 text-[13px] text-muted-foreground" aria-label="Legend">
        {series.map((s) => (
          <li key={s.key} className="flex items-center gap-1.5">
            <svg width="14" height="6" aria-hidden="true">
              <path d="M0 3H14" stroke={s.color} strokeWidth="2" strokeDasharray={s.dashed ? '3 2' : undefined} />
            </svg>
            {s.label}
          </li>
        ))}
      </ul>
      <div className="relative">
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          role="img"
          aria-labelledby={`${id}-t`}
          className="block w-full"
          style={{ height }}
          onPointerMove={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            const px = ((e.clientX - r.left) / r.width) * W
            const t = from + ((px - PAD_L) / (W - PAD_L - 6)) * (to - from)
            setHover(t >= from && t <= to ? t : null)
          }}
          onPointerLeave={() => setHover(null)}
        >
          <title id={`${id}-t`}>{label}</title>
          {ticks.map((v) => (
            <g key={v}>
              <path d={`M${PAD_L} ${y(v)}H${W}`} stroke="var(--chart-grid)" vectorEffect="non-scaling-stroke" />
            </g>
          ))}
          {series.map((s) => {
            const pts = s.points.filter((p) => Number.isFinite(p[1]))
            if (!pts.length) return null
            return (
              <polyline
                key={s.key}
                points={pts.map((p) => `${x(p[0]).toFixed(1)},${y(p[1]).toFixed(1)}`).join(' ')}
                fill="none"
                stroke={s.color}
                strokeWidth={s.dashed ? 1.5 : 2}
                strokeDasharray={s.dashed ? '5 4' : undefined}
                strokeLinejoin="round"
                vectorEffect="non-scaling-stroke"
              />
            )
          })}
          {hover != null ? (
            <path d={`M${x(hover)} 4V${H - PAD_B}`} stroke="var(--faint)" vectorEffect="non-scaling-stroke" />
          ) : null}
        </svg>
        {/* Axis labels in HTML so they keep their size when the chart stretches. */}
        {ticks.map((v) => (
          <span
            key={v}
            className="pointer-events-none absolute left-0 -translate-y-1/2 text-[12px] text-muted-foreground"
            style={{ top: `${(y(v) / H) * 100}%` }}
          >
            {fmt(v)}
          </span>
        ))}
        {at && at.length ? (
          <div
            className={cn(
              'pointer-events-none absolute top-1 z-10 flex min-w-[150px] flex-col gap-0.5 rounded-lg border border-border bg-card px-2.5 py-1.5 text-[12.5px] shadow-sm',
            )}
            style={
              x(hover!) / W > 0.6
                ? { right: `${100 - (x(hover!) / W) * 100 + 1}%` }
                : { left: `${(x(hover!) / W) * 100 + 1}%` }
            }
          >
            <span className="text-muted-foreground">{clock(at[0]!.p[0], long)}{long ? ` ${clock(at[0]!.p[0], false)}` : ''}</span>
            {at.map(({ s, p }) => (
              <span key={s.key} className="flex items-center justify-between gap-3">
                <span className="flex items-center gap-1.5">
                  <span className="size-2 rounded-full" style={{ background: s.color }} />
                  {s.label}
                </span>
                <span className="font-medium text-heading">{fmt(p[1])}</span>
              </span>
            ))}
          </div>
        ) : null}
      </div>
      <div className="flex justify-between pl-[6%] text-[12px] text-muted-foreground">
        {xTicks.map((t, i) => (
          <span key={i}>{i === 4 && endsNow ? 'now' : clock(t, long)}</span>
        ))}
      </div>
    </figure>
  )
}
