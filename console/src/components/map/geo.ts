import type { Geofence, MapDevice, MapSettings } from '@/lib/api'

export type LngLat = [number, number]

/** What the map draws in, over a light basemap or a dark one: the console's own status colours. */
export const PALETTES = {
  light: { alerting: '#C9780E', offline: '#8A929E', online: '#2F8A4F', fence: '#2B6A3F', ink: '#16171A', ground: '#FFFFFF', land: '#F0F0F3' },
  dark: { alerting: '#E8B04F', offline: '#8A8F98', online: '#5AAE78', fence: '#5AAE78', ink: '#E3E4E6', ground: '#101112', land: '#141517' },
} as const

export type Palette = (typeof PALETTES)['light' | 'dark']

/** The same colours for dots beside the map, which follow the console's theme. */
export const DOTS = { alerting: 'var(--warning)', offline: 'var(--faint)', online: 'var(--success)' } as const

export type Status = 'alerting' | 'offline' | 'online'

export function statusOf(d: MapDevice): Status {
  if (d.alerting) return 'alerting'
  return d.online ? 'online' : 'offline'
}

/** Moving: a reported position with a speed over walking pace. */
export function isMoving(d: MapDevice) {
  return d.source === 'reported' && (d.speed_kmh ?? 0) > 3
}

const OPENFREEMAP = 'https://tiles.openfreemap.org/styles'

/** The style URL a project's map draws on, with its provider key filled in. */
export function styleUrl(s: MapSettings, dark: boolean) {
  if (s.basemap === 'style' && s.style_url) {
    return s.style_url.replaceAll('{key}', encodeURIComponent(s.style_key ?? ''))
  }
  return `${OPENFREEMAP}/${dark ? 'dark' : 'positron'}`
}

/** Who to credit under the map. */
export function basemapCredit(s: MapSettings) {
  return s.basemap === 'style' ? 'Your map provider' : 'OpenFreeMap'
}

const EARTH = 6_371_008.8
const rad = (d: number) => (d * Math.PI) / 180
const deg = (r: number) => (r * 180) / Math.PI

/** Metres between two points. */
export function distance([lon1, lat1]: LngLat, [lon2, lat2]: LngLat) {
  const a =
    Math.sin(rad(lat2 - lat1) / 2) ** 2 +
    Math.cos(rad(lat1)) * Math.cos(rad(lat2)) * Math.sin(rad(lon2 - lon1) / 2) ** 2
  return 2 * EARTH * Math.asin(Math.sqrt(a))
}

/** The point `metres` from `from` towards `bearing` degrees. */
export function offset([lon, lat]: LngLat, metres: number, bearing: number): LngLat {
  const d = metres / EARTH
  const b = rad(bearing)
  const la = rad(lat)
  const la2 = Math.asin(Math.sin(la) * Math.cos(d) + Math.cos(la) * Math.sin(d) * Math.cos(b))
  const lo2 = rad(lon) + Math.atan2(Math.sin(b) * Math.sin(d) * Math.cos(la), Math.cos(d) - Math.sin(la) * Math.sin(la2))
  return [deg(lo2), deg(la2)]
}

/** A circle as a closed ring of corners. */
export function circleRing(centre: LngLat, radius: number, corners = 64): LngLat[] {
  const ring: LngLat[] = []
  for (let i = 0; i < corners; i++) ring.push(offset(centre, radius, (360 * i) / corners))
  ring.push(ring[0])
  return ring
}

/** A geofence's outline as a closed ring. */
export function fenceRing(shape: Geofence['shape'], points: LngLat[], radius: number | null): LngLat[] {
  if (shape === 'circle') return points[0] && radius ? circleRing(points[0], radius) : []
  return points.length ? [...points, points[0]] : []
}

/** A polygon's area in square metres, near enough for showing. */
export function ringArea(points: LngLat[]) {
  if (points.length < 3) return 0
  const lat0 = rad(points.reduce((s, p) => s + p[1], 0) / points.length)
  const xy = points.map(([lon, lat]) => [rad(lon) * EARTH * Math.cos(lat0), rad(lat) * EARTH])
  let a = 0
  for (let i = 0; i < xy.length; i++) {
    const [x1, y1] = xy[i]
    const [x2, y2] = xy[(i + 1) % xy.length]
    a += x1 * y2 - x2 * y1
  }
  return Math.abs(a) / 2
}

export function formatArea(m2: number, units: MapSettings['units']) {
  if (units === 'mi') {
    const mi2 = m2 / 2_589_988
    return mi2 >= 0.1 ? `${mi2.toFixed(mi2 >= 10 ? 0 : 1)} mi²` : `${Math.round(m2 * 10.7639).toLocaleString()} ft²`
  }
  const km2 = m2 / 1e6
  return km2 >= 0.1 ? `${km2.toFixed(km2 >= 10 ? 0 : 1)} km²` : `${Math.round(m2).toLocaleString()} m²`
}

export function formatDistance(m: number, units: MapSettings['units']) {
  if (units === 'mi') {
    const mi = m / 1609.344
    return mi >= 0.2 ? `${mi.toFixed(mi >= 10 ? 0 : 1)} mi` : `${Math.round(m * 3.28084)} ft`
  }
  return m >= 1000 ? `${(m / 1000).toFixed(m >= 10_000 ? 0 : 1)} km` : `${Math.round(m)} m`
}

export function formatSpeed(kmh: number, units: MapSettings['units']) {
  return units === 'mi' ? `${Math.round(kmh / 1.609344)} mph` : `${Math.round(kmh)} km/h`
}

const COMPASS = ['north', 'north-east', 'east', 'south-east', 'south', 'south-west', 'west', 'north-west']

export function compass(heading: number) {
  return COMPASS[Math.round((((heading % 360) + 360) % 360) / 45) % 8]
}

/** The box around some points, or none. */
export function bounds(points: LngLat[]): [LngLat, LngLat] | null {
  if (!points.length) return null
  let [w, s] = points[0]
  let [e, n] = points[0]
  for (const [lon, lat] of points) {
    w = Math.min(w, lon)
    e = Math.max(e, lon)
    s = Math.min(s, lat)
    n = Math.max(n, lat)
  }
  return [
    [w, s],
    [e, n],
  ]
}

export function formatLatLon(lat: number, lon: number) {
  return `${lat.toFixed(5)}, ${lon.toFixed(5)}`
}

/** "51.5072, -0.1276" (or with a space, or the minus sign) as a position. */
export function parseLatLon(text: string): { lat: number; lon: number } | null {
  const m = text
    .replaceAll('−', '-')
    .trim()
    .match(/^(-?\d+(?:\.\d+)?)\s*[,\s]\s*(-?\d+(?:\.\d+)?)$/)
  if (!m) return null
  const lat = Number(m[1])
  const lon = Number(m[2])
  if (Math.abs(lat) > 90 || Math.abs(lon) > 180) return null
  return { lat, lon }
}
