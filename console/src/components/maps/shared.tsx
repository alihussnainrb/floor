import { Badge } from '@/components/ui/badge'
import { projectColor } from '@/components/ProjectAvatar'
import type { MapKeyKind, MapLayer, MapServiceState, MapVisibility } from '@/lib/api'

export const LAMP = { red: '#E5484D', amber: '#F5A524', green: '#30A46C', grey: '#9AA4AE' } as const

export const visibilityLabel: Record<MapVisibility, string> = {
  private: 'Its owner',
  shared: 'Products',
  public: 'Everyone',
}

export const visibilityTone: Record<MapVisibility, 'neutral' | 'brand' | 'success'> = {
  private: 'neutral',
  shared: 'brand',
  public: 'success',
}

export const kindLabel: Record<MapKeyKind, string> = { server: 'Server', browser: 'Browser', public: 'Public' }
export const kindTone: Record<MapKeyKind, 'neutral' | 'brand' | 'success'> = {
  server: 'neutral',
  browser: 'brand',
  public: 'success',
}

/** How a layer is drawn, in a few words. */
export function drawnAs(l: MapLayer) {
  if (l.geometry_type === 'polygon') return 'areas'
  if (l.geometry_type === 'line') return 'lines'
  if (l.style.draw === 'pie') return 'live phases'
  if (l.style.draw === 'head') return `signal head${l.style.rotate ? ', turned to heading' : ''}`
  if (l.id === 'maps.signals') return 'icon, faded where linked'
  return l.style.icon && l.style.icon !== 'dot' ? `${l.style.icon} icon` : 'dots'
}

/** The words and colour a layer gives a status. */
export function statusLook(l: MapLayer | undefined, status: string) {
  return {
    word: l?.style.status_words?.[status] || status || 'No status',
    colour: l?.style.colors?.[status] ?? '#8B95A1',
  }
}

export function ServiceBadge({ state }: { state: MapServiceState }) {
  if (state === 'up') return <Badge tone="success">Up</Badge>
  if (state === 'down') return <Badge tone="danger">Down</Badge>
  return <Badge tone="neutral">Not set up</Badge>
}

export function ProjectChip({ project }: { project: string | null | undefined }) {
  if (!project) return <span className="text-muted-foreground">no project</span>
  return (
    <span className="font-mono" style={{ color: projectColor(project) }}>
      {project}
    </span>
  )
}

/** A junction as a pie of `n` phases, the live one lit. */
export function Pie({
  n,
  slice,
  aspect,
  size = 40,
}: {
  n: number
  slice: number | undefined
  aspect: string | undefined
  size?: number
}) {
  const c = size / 2
  const r = c - 2
  const lit = aspect === 'green' || aspect === 'amber' || aspect === 'red' ? LAMP[aspect] : LAMP.grey
  const dark = !aspect || aspect === 'grey'
  const phases = Math.max(1, Math.min(6, n))
  const wedges = Array.from({ length: phases }, (_, i) => {
    const a0 = (i / phases) * Math.PI * 2
    const a1 = ((i + 1) / phases) * Math.PI * 2
    const pt = (a: number) => `${(c + r * Math.sin(a)).toFixed(1)} ${(c - r * Math.cos(a)).toFixed(1)}`
    const fill = dark ? LAMP.grey : slice === -1 || slice === i ? lit : LAMP.red
    return phases === 1 ? (
      <circle key={i} cx={c} cy={c} r={r} fill={fill} />
    ) : (
      <path key={i} d={`M${c} ${c}L${pt(a0)}A${r} ${r} 0 0 1 ${pt(a1)}Z`} fill={fill} stroke="#fff" strokeWidth={1.5} />
    )
  })
  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
      {wedges}
    </svg>
  )
}

/** The first position of a GeoJSON geometry. */
export function firstPosition(coords: unknown): [number, number] | null {
  let c = coords
  while (Array.isArray(c) && Array.isArray(c[0])) c = c[0]
  return Array.isArray(c) && typeof c[0] === 'number' && typeof c[1] === 'number' ? [c[0], c[1]] : null
}
