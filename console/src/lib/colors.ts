// Each project's colour: the strip across the top of its pages, its switcher button and its
// avatar. A project can set one (Settings › General); otherwise it gets a stable pick.

/** The colours a project can choose from, in the order the picker shows them. */
export const PROJECT_COLORS = [
  { value: '#6941c6', label: 'Violet' },
  { value: '#dc6803', label: 'Orange' },
  { value: '#1570ef', label: 'Blue' },
  { value: '#079455', label: 'Green' },
  { value: '#dd2590', label: 'Pink' },
  { value: '#c4320a', label: 'Red' },
  { value: '#444ce7', label: 'Indigo' },
  { value: '#0e9384', label: 'Sea' },
]

// The products we know, so they look the same before anyone picks.
const known: Record<string, string> = { sac: '#6941c6', sl: '#dc6803', stc: '#1570ef' }

// Colours projects have set, filled in whenever the project list loads.
const chosen = new Map<string, string>()

export function rememberColors(projects: { slug: string; color: string | null }[]) {
  for (const p of projects) {
    if (p.color) chosen.set(p.slug, p.color)
    else chosen.delete(p.slug)
  }
}

export function projectColor(slug: string, color?: string | null) {
  if (color) return color
  const set = chosen.get(slug)
  if (set) return set
  if (known[slug]) return known[slug]
  let h = 0
  for (const c of slug) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return PROJECT_COLORS[h % PROJECT_COLORS.length].value
}

/** Floor green: Floor itself, everywhere a project would show its colour. */
export const FLOOR_COLOR = '#2b6a3f'

function rgb(hex: string): [number, number, number] {
  const h = hex.replace('#', '')
  const full = h.length === 3 ? h.replace(/./g, (c) => c + c) : h.slice(0, 6)
  const n = Number.parseInt(full, 16)
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255]
}

function hex([r, g, b]: [number, number, number]) {
  return `#${[r, g, b].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`
}

/** `color` mixed toward black by `amount` (0–1). */
export function darken(color: string, amount: number) {
  return hex(rgb(color).map((v) => v * (1 - amount)) as [number, number, number])
}

function contrastWithWhite(color: string) {
  const [r, g, b] = rgb(color).map((v) => {
    const c = v / 255
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  })
  return 1.05 / (0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05)
}

/** The colour, darkened only as far as white text on it needs (4.5:1): orange stays orange. */
export function deepColor(color: string) {
  let c = color
  for (let i = 0; i < 12 && contrastWithWhite(c) < 4.5; i++) c = darken(c, 0.06)
  return c
}

/**
 * The fill behind white text in the project's colour: solid in production, striped with a
 * darker shade in one of its environments (it isn't production).
 */
export function bandBackground(color: string, striped: boolean) {
  const deep = deepColor(color)
  return striped ? `repeating-linear-gradient(135deg, ${deep} 0 12px, ${darken(deep, 0.22)} 12px 24px)` : deep
}
