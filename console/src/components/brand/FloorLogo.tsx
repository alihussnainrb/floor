import { LOCKUP, LOCKUP_SMALL, MARK, MARK_SMALL } from '@/components/brand/logo-paths'
import { useTheme } from '@/lib/theme'

/** Floor's brand colours: the logo is ink on light and snow on dark; its lit tile is green. */
const INK = '#14171C'
const SNOW = '#F2F4F7'
const FLOOR_GREEN = '#2B6A3F'
const SIGNAL_GREEN = '#4CC38A'

/**
 * How the logo is coloured. `ink` on light backgrounds (lit tile Floor green), `dark` on dark ones
 * (snow, lit tile Signal green), `white` in one colour on a coloured fill such as a project's band.
 */
type Tone = 'ink' | 'dark' | 'white'

function colours(tone: Tone, light?: string) {
  if (tone === 'white') return { boards: '#FFFFFF', light: light ?? '#FFFFFF' }
  if (tone === 'dark') return { boards: SNOW, light: light ?? SIGNAL_GREEN }
  return { boards: INK, light: light ?? FLOOR_GREEN }
}

/**
 * Floor's mark. `tone` as for the logo; `light` colours the lit tile, for a project's own colour;
 * `tile` sets the mark on an ink rounded square (snow, Signal green), as an app icon.
 */
export function FloorMark({
  size = 34,
  tone,
  tile = false,
  light,
}: {
  size?: number
  tone?: Tone
  tile?: boolean
  light?: string
}) {
  // Left out, the tone follows the theme: ink on Porcelain, snow on Graphite.
  const theme = useTheme()
  const c = colours(tile ? 'dark' : (tone ?? (theme === 'light' ? 'ink' : 'dark')), light)
  const inner = tile ? Math.round(size * 0.62) : size
  const m = inner < 25 ? MARK_SMALL : MARK
  const art = (
    <svg width={inner} height={inner} viewBox={m.viewBox} aria-hidden="true" className="shrink-0">
      <path d={m.boards} fill={c.boards} />
      <path d={m.light} fill={c.light} />
    </svg>
  )
  if (!tile) return art
  return (
    <span
      aria-hidden="true"
      className="flex shrink-0 items-center justify-center"
      style={{ width: size, height: size, borderRadius: size * 0.24, background: INK }}
    >
      {art}
    </span>
  )
}

/**
 * Floor's logo: the mark and the "floor" wordmark. `height` is the mark's height; the word sits
 * beside it. It is announced as "Floor" unless `decorative`, when the text next to it says so.
 */
export function FloorLogo({
  height = 24,
  tone,
  light,
  decorative = false,
}: {
  height?: number
  tone?: Tone
  light?: string
  decorative?: boolean
}) {
  const theme = useTheme()
  const c = colours(tone ?? (theme === 'light' ? 'ink' : 'dark'), light)
  const l = height < 25 ? LOCKUP_SMALL : LOCKUP
  const [, , w, h] = l.viewBox.split(' ').map(Number)
  return (
    <svg
      width={(height * w) / h}
      height={height}
      viewBox={l.viewBox}
      className="shrink-0"
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': 'Floor' })}
    >
      <path d={l.boards} fill={c.boards} />
      <path d={l.light} fill={c.light} />
      <path d={l.word} fill={c.boards} />
    </svg>
  )
}
