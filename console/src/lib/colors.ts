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

/** Navy: Floor itself, everywhere a project would show its colour. */
export const FLOOR_COLOR = '#06121b'
