import type { CSSProperties } from 'react'

// The sign-in panel's illustration (design canvas, sign-in, 2 Dec): an abstract floor. An
// isometric grid of devices, one dashed room per product in its own colour, and signals rising
// from a few devices. It is about the whole product, never live data or a real place. The
// signals move only when reduced motion is off (index.css, "floor-art-rise").

/** The grid's top corner and its two steps (down-left and down-right), in a 600 × 880 box. */
const TOP = { x: 300, y: 184 }
const SIZE = 18

/** Where grid point (a, b) sits: a steps down-left, b steps down-right. */
function at(a: number, b: number) {
  return { x: TOP.x + 24 * (b - a), y: TOP.y + 12 * (a + b) }
}

/** The products' rooms: the devices from a0..a1 by b0..b1, each in its colour. */
const ROOMS = [
  { color: '#46A867', a: [3, 8], b: [2, 6] },
  { color: '#F2B33D', a: [3, 6], b: [9, 13] },
  { color: '#5BC0EB', a: [10, 14], b: [4, 8] },
  { color: '#F0719B', a: [9, 13], b: [11, 15] },
] as const

/** Signals: the device they rise from (grid point) and how high, in each room's colour. */
const SIGNALS: { a: number; b: number; h: number; room: number }[] = [
  { a: 4, b: 5, h: 122, room: 0 },
  { a: 6, b: 3, h: 48, room: 0 },
  { a: 4, b: 4, h: 48, room: 0 },
  { a: 5, b: 11, h: 104, room: 1 },
  { a: 6, b: 13, h: 122, room: 1 },
  { a: 5, b: 9, h: 48, room: 1 },
  { a: 10, b: 5, h: 104, room: 2 },
  { a: 11, b: 6, h: 48, room: 2 },
  { a: 12, b: 7, h: 122, room: 2 },
  { a: 13, b: 13, h: 64, room: 3 },
  { a: 11, b: 15, h: 104, room: 3 },
  { a: 9, b: 12, h: 104, room: 3 },
]

const DURATIONS = [2.6, 3.15, 3.7, 4.25]

const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i)
const pts = (ps: { x: number; y: number }[]) => ps.map((p) => `${p.x},${p.y}`).join(' ')

export function FloorArt({ className }: { className?: string }) {
  const lines = range(0, SIZE).flatMap((i) => {
    const down = at(0, i)
    const across = at(i, 0)
    return [
      { from: down, to: at(SIZE, i) },
      { from: across, to: at(i, SIZE) },
    ]
  })
  const dots = range(0, SIZE).flatMap((a) => range(0, SIZE).map((b) => at(a, b)))
  return (
    <svg aria-hidden="true" viewBox="0 0 600 880" preserveAspectRatio="xMidYMid slice" className={className}>
      <defs>
        <radialGradient id="floor-art-fade" cx="300" cy="400" r="330" gradientUnits="userSpaceOnUse">
          <stop offset="0.45" stopColor="#fff" />
          <stop offset="1" stopColor="#fff" stopOpacity="0" />
        </radialGradient>
        <mask id="floor-art-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="600" height="880">
          <rect width="600" height="880" fill="url(#floor-art-fade)" />
        </mask>
        <filter id="floor-art-glow" x="-10%" y="-10%" width="120%" height="120%">
          <feGaussianBlur stdDeviation="3" result="b" />
          <feMerge>
            <feMergeNode in="b" />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
      </defs>
      <g mask="url(#floor-art-mask)">
        <g stroke="#2A3038" strokeWidth="1">
          {lines.map((l) => (
            <line key={`${l.from.x},${l.from.y},${l.to.x}`} x1={l.from.x} y1={l.from.y} x2={l.to.x} y2={l.to.y} />
          ))}
        </g>
        {ROOMS.map((r) => (
          <polygon
            key={r.color}
            points={pts([
              at(r.a[0] - 0.5, r.b[0] - 0.5),
              at(r.a[0] - 0.5, r.b[1] + 0.5),
              at(r.a[1] + 0.5, r.b[1] + 0.5),
              at(r.a[1] + 0.5, r.b[0] - 0.5),
            ])}
            fill={r.color}
            fillOpacity="0.07"
            stroke={r.color}
            strokeOpacity="0.45"
            strokeWidth="1"
            strokeDasharray="3 4"
          />
        ))}
        <g fill="#3A414B">
          {dots.map((p) => (
            <circle key={`${p.x},${p.y}`} cx={p.x} cy={p.y} r="1.6" />
          ))}
        </g>
        {ROOMS.map((r) => (
          <g key={r.color} fill={r.color} filter="url(#floor-art-glow)">
            {range(r.a[0], r.a[1]).flatMap((a) =>
              range(r.b[0], r.b[1]).map((b) => {
                const p = at(a, b)
                return <circle key={`${a},${b}`} cx={p.x} cy={p.y} r="2.3" />
              }),
            )}
          </g>
        ))}
      </g>
      <g filter="url(#floor-art-glow)">
        {SIGNALS.map((s, i) => {
          const p = at(s.a, s.b)
          const color = ROOMS[s.room].color
          const top = p.y - s.h
          const gap = s.h + 20
          return (
            <g key={`${s.a},${s.b}`}>
              <line x1={p.x} y1={p.y} x2={p.x} y2={top} stroke={color} strokeOpacity="0.38" strokeWidth="1" />
              <line
                className="floor-art-rise"
                x1={p.x}
                y1={p.y}
                x2={p.x}
                y2={top}
                stroke={color}
                strokeWidth="1.6"
                strokeLinecap="round"
                strokeDasharray={`7 ${gap}`}
                style={
                  {
                    '--len': `${gap + 7}px`,
                    animationDuration: `${DURATIONS[i % 4]}s`,
                    animationDelay: `-${((0.37 * i) % 2.4).toFixed(2)}s`,
                  } as CSSProperties
                }
              />
              <circle cx={p.x} cy={top} r="3.4" fill={color} />
              <circle cx={p.x} cy={top} r="7" fill="none" stroke={color} strokeOpacity="0.35" />
            </g>
          )
        })}
      </g>
    </svg>
  )
}
