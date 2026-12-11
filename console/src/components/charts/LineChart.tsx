import { formatTime } from '@/lib/utils'

export interface Series {
  label: string
  /** [unix seconds, value] */
  points: [number, number][]
  color?: string
  dashed?: boolean
  /** Fill under the line (the first series only, as in the design). */
  area?: boolean
}

const W = 300
const H = 90

/**
 * A small time-series chart in the console's style: one or two lines, an optional dashed
 * reference line (an alert threshold), and the start, middle and end times underneath.
 */
export function LineChart({
  series,
  reference,
  label,
  height = 110,
  max: fixedMax,
  loading,
}: {
  loading?: boolean
  series: Series[]
  reference?: { value: number; label: string; color?: string }
  label: string
  height?: number
  max?: number
}) {
  const all = series.flatMap((s) => s.points)
  if (all.length === 0) {
    return (
      <div className="flex items-center justify-center text-[14px] text-muted-foreground" style={{ height }}>
        {loading ? 'Loading…' : 'No data in this range'}
      </div>
    )
  }
  const t0 = Math.min(...all.map((p) => p[0]))
  const t1 = Math.max(...all.map((p) => p[0]))
  const vals = all.map((p) => p[1]).filter(Number.isFinite)
  const top = fixedMax ?? Math.max(...vals, reference?.value ?? 0) * 1.15
  const max = top > 0 ? top : 1
  const x = (t: number) => (t1 === t0 ? W / 2 : ((t - t0) / (t1 - t0)) * W)
  const y = (v: number) => H - (Math.max(0, Math.min(v, max)) / max) * (H - 4) - 2
  const mid = t0 + (t1 - t0) / 2
  return (
    <div>
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        role="img"
        aria-label={label}
        className="mt-2 w-full"
        style={{ height }}
      >
        <path d={`M0 ${H / 3}H${W}M0 ${(2 * H) / 3}H${W}`} stroke="var(--chart-grid)" vectorEffect="non-scaling-stroke" />
        {series.map((s, i) => {
          const pts = s.points.filter((p) => Number.isFinite(p[1]))
          if (!pts.length) return null
          const line = pts.map((p) => `${x(p[0]).toFixed(1)},${y(p[1]).toFixed(1)}`).join(' ')
          const color = s.color ?? 'var(--brand)'
          return (
            <g key={s.label}>
              {i === 0 && s.area !== false ? (
                <path
                  d={`M${x(pts[0]![0])} ${H} L${line.replaceAll(' ', ' L')} L${x(pts[pts.length - 1]![0])} ${H} Z`}
                  fill="var(--accent)"
                />
              ) : null}
              <polyline
                points={line}
                fill="none"
                stroke={color}
                strokeWidth={2}
                strokeDasharray={s.dashed ? '5 3' : undefined}
                vectorEffect="non-scaling-stroke"
              />
            </g>
          )
        })}
        {reference && reference.value <= max ? (
          <path
            d={`M0 ${y(reference.value)}H${W}`}
            stroke={reference.color ?? 'var(--warning)'}
            strokeDasharray="4 4"
            vectorEffect="non-scaling-stroke"
          />
        ) : null}
      </svg>
      <div className="flex justify-between text-[13px] text-muted-foreground">
        <span>{formatTime(new Date(t0 * 1000).toISOString())}</span>
        {reference && reference.value <= max ? (
          <span style={{ color: 'var(--warning)' }}>{reference.label}</span>
        ) : (
          <span>{formatTime(new Date(mid * 1000).toISOString())}</span>
        )}
        <span>{formatTime(new Date(t1 * 1000).toISOString())}</span>
      </div>
    </div>
  )
}
