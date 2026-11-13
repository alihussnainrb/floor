import 'maplibre-gl/dist/maplibre-gl.css'

import maplibregl, {
  type LayerSpecification,
  type Map as MapLibreMap,
  type StyleSpecification,
  type VectorTileSource,
} from 'maplibre-gl'
import { useEffect, useRef, useState } from 'react'

import type { MapLayer } from '@/lib/api'

export const THINGS = 'inlights-things'

/** Islamabad, when the map data names no area. */
const HOME: [number, number] = [73.06, 33.69]

export type LiveState = 'connecting' | 'live' | 'reconnecting'

/** A style with only things on a plain ground: the server has no map data yet. */
function thingsOnly(base: string, layers: MapLayer[]): StyleSpecification {
  const colour = (l: MapLayer): unknown => {
    const entries = Object.entries(l.style.colors ?? {})
    if (!entries.length) return '#8B95A1'
    return [
      'match',
      ['coalesce', ['feature-state', 'status'], ['get', 'status']],
      ...entries.flat(),
      '#8B95A1',
    ]
  }
  const order = { polygon: 0, line: 1, point: 2 } as const
  const sorted = [...layers].sort((a, b) => order[a.geometry_type] - order[b.geometry_type])
  const thingLayers = sorted.map((l): LayerSpecification => {
    const common = {
      id: `things:${l.id}`,
      source: THINGS,
      'source-layer': 'things',
      filter: ['==', ['get', 'layer'], l.id],
      metadata: { 'inlights:layer': l.id },
    }
    if (l.geometry_type === 'polygon')
      return { ...common, type: 'fill', paint: { 'fill-color': colour(l), 'fill-opacity': 0.25 } } as unknown as LayerSpecification
    if (l.geometry_type === 'line')
      return { ...common, type: 'line', paint: { 'line-color': colour(l), 'line-width': 3 } } as unknown as LayerSpecification
    return {
      ...common,
      type: 'circle',
      paint: {
        'circle-radius': ['interpolate', ['linear'], ['zoom'], 10, 3, 14, 6, 18, 10],
        'circle-color': colour(l),
        'circle-stroke-color': '#FFFFFF',
        'circle-stroke-width': 1.5,
        'circle-opacity': l.id === 'maps.signals' ? 0.45 : 1,
      },
    } as unknown as LayerSpecification
  })
  return {
    version: 8,
    sources: {
      [THINGS]: { type: 'vector', tiles: [`${base}/v1/things/{z}/{x}/{y}`], minzoom: 4, maxzoom: 16, promoteId: 'fid' },
    },
    layers: [{ id: 'ground', type: 'background', paint: { 'background-color': '#EEF1EC' } }, ...thingLayers],
  }
}

/** Reads `GET /v1/live` (SSE) with the operator's token, which EventSource cannot send. */
async function follow(
  url: string,
  token: string,
  signal: AbortSignal,
  onOpen: () => void,
  onChange: (c: Record<string, unknown>) => void,
) {
  const res = await fetch(url, { headers: { authorization: `Bearer ${token}` }, signal })
  if (!res.ok || !res.body) throw new Error(`live answered ${res.status}`)
  onOpen()
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
  let buf = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) return
    buf += value
    let cut = buf.indexOf('\n\n')
    while (cut >= 0) {
      const block = buf.slice(0, cut)
      buf = buf.slice(cut + 2)
      const data = block
        .split('\n')
        .filter((l) => l.startsWith('data:'))
        .map((l) => l.slice(5).trim())
        .join('\n')
      if (data) {
        try {
          onChange(JSON.parse(data) as Record<string, unknown>)
        } catch {
          // not a change
        }
      }
      cut = buf.indexOf('\n\n')
    }
  }
}

/**
 * The console's map: the maps API's own style (every layer, the platform's signals too) read
 * with the operator's token, live changes applied as feature state, and things refetched when
 * they move or come and go.
 */
export function MapView({
  base,
  token,
  layers,
  hidden,
  bbox,
  focus,
  onSelect,
  onLive,
  onBasemap,
  onView,
}: {
  /** The maps hostname's URL, e.g. https://maps.inlights.ai. */
  base: string
  token: string
  layers: MapLayer[]
  hidden: Set<string>
  bbox?: [number, number, number, number]
  /** Fly here when it changes: to a thing found by search (zoom 16), or to a zoom asked for. */
  focus?: { lng: number; lat: number; zoom?: number; key: number } | null
  onSelect: (fid: string | null) => void
  onLive?: (state: LiveState, changesThisMinute: number) => void
  /** Whether the server's own style (with the basemap) loaded, or only things. */
  onBasemap?: (ok: boolean, why?: string) => void
  /** The view after each move: its zoom and centre. */
  onView?: (zoom: number, center: [number, number]) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const map = useRef<MapLibreMap | null>(null)
  const [ready, setReady] = useState(false)
  const latest = useRef({ onSelect, onLive, onBasemap, onView, layers })
  useEffect(() => {
    latest.current = { onSelect, onLive, onBasemap, onView, layers }
  })

  // The map, once per maps host and token.
  useEffect(() => {
    if (!box.current) return
    const run = { cancelled: false }
    const authed = (url: string) => url.startsWith(base)
    const m = new maplibregl.Map({
      container: box.current,
      style: { version: 8, sources: {}, layers: [] },
      center: HOME,
      zoom: 11,
      attributionControl: { compact: true },
      // On touch screens one finger scrolls the page; two move the map.
      cooperativeGestures: window.matchMedia('(pointer: coarse)').matches,
      transformRequest: (url) =>
        authed(url) ? { url, headers: { Authorization: `Bearer ${token}` } } : { url },
    })
    m.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'top-right')
    map.current = m

    fetch(`${base}/v1/style.json`, { headers: { authorization: `Bearer ${token}` } })
      .then(async (res) => {
        if (run.cancelled) return
        if (res.ok) {
          m.setStyle((await res.json()) as StyleSpecification)
          latest.current.onBasemap?.(true)
        } else {
          let why = `the maps host answered ${res.status}`
          try {
            why = ((await res.json()) as { message?: string }).message ?? why
          } catch {
            // not JSON
          }
          m.setStyle(thingsOnly(base, latest.current.layers))
          latest.current.onBasemap?.(false, why)
        }
      })
      .catch(() => {
        if (run.cancelled) return
        m.setStyle(thingsOnly(base, latest.current.layers))
        latest.current.onBasemap?.(false, `${base} is not answering`)
      })

    m.on('style.load', () => setReady(true))
    const view = () => {
      const c = m.getCenter()
      latest.current.onView?.(m.getZoom(), [c.lng, c.lat])
    }
    m.on('moveend', view)
    m.on('load', view)
    m.on('click', (e) => {
      const ids = (m.getStyle().layers ?? [])
        .filter((l) => (l as { source?: string }).source === THINGS)
        .map((l) => l.id)
      const hit = m.queryRenderedFeatures(e.point, { layers: ids })[0]
      const fid = hit?.properties?.fid
      latest.current.onSelect(typeof fid === 'string' ? fid : null)
    })
    m.on('mousemove', (e) => {
      const ids = (m.getStyle()?.layers ?? []).filter((l) => (l as { source?: string }).source === THINGS).map((l) => l.id)
      m.getCanvas().style.cursor = m.queryRenderedFeatures(e.point, { layers: ids }).length ? 'pointer' : ''
    })

    // Live: feature state for status and live values; things refetched when they change shape.
    const abort = new AbortController()
    const timer: { refetch: ReturnType<typeof setTimeout> | null } = { refetch: null }
    const changes: number[] = []
    const report = (state: LiveState) => {
      const now = Date.now()
      while (changes.length && now - changes[0]! >= 60_000) changes.shift()
      latest.current.onLive?.(state, changes.length)
    }
    const onChange = (c: Record<string, unknown>) => {
      changes.push(Date.now())
      report('live')
      const fid = c.fid as string | undefined
      if (!fid || !m.getSource(THINGS)) return
      const target = { source: THINGS, sourceLayer: 'things', id: fid }
      if (c.type === 'status') m.setFeatureState(target, { status: c.status })
      else if (c.type === 'live') {
        const live = (c.live ?? {}) as { aspect?: string; slice?: number }
        m.setFeatureState(target, { aspect: live.aspect ?? null, slice: live.slice ?? null })
      } else {
        if (timer.refetch) clearTimeout(timer.refetch)
        timer.refetch = setTimeout(() => {
          const src = m.getSource(THINGS) as VectorTileSource | undefined
          if (src?.tiles) src.setTiles([...src.tiles])
        }, 1500)
      }
    }
    void (async () => {
      const backoff = { ms: 1000 }
      report('connecting')
      while (!abort.signal.aborted) {
        try {
          await follow(`${base}/v1/live`, token, abort.signal, () => {
            backoff.ms = 1000
            report('live')
          }, onChange)
        } catch {
          // dropped or refused: try again
        }
        if (abort.signal.aborted) return
        report('reconnecting')
        await new Promise((r) => setTimeout(r, backoff.ms))
        backoff.ms = Math.min(backoff.ms * 2, 30_000)
      }
    })()

    return () => {
      run.cancelled = true
      abort.abort()
      if (timer.refetch) clearTimeout(timer.refetch)
      m.remove()
      map.current = null
      setReady(false)
    }
  }, [base, token])

  // Layers shown or hidden.
  useEffect(() => {
    const m = map.current
    if (!m || !ready) return
    for (const l of m.getStyle().layers ?? []) {
      const owner = (l.metadata as Record<string, unknown> | undefined)?.['inlights:layer']
      if (typeof owner === 'string')
        m.setLayoutProperty(l.id, 'visibility', hidden.has(owner) ? 'none' : 'visible')
    }
  }, [hidden, ready])

  // The map data's area.
  useEffect(() => {
    const m = map.current
    if (!m || !bbox || bbox.every((v) => v === 0)) return
    m.fitBounds(
      [
        [bbox[0], bbox[1]],
        [bbox[2], bbox[3]],
      ],
      // Close enough to see things, not so close that one thing fills the map.
      { padding: 48, duration: 0, maxZoom: 16 },
    )
  }, [bbox])

  // A thing found by search.
  useEffect(() => {
    const m = map.current
    if (!m || !focus) return
    m.flyTo({ center: [focus.lng, focus.lat], zoom: focus.zoom ?? Math.max(m.getZoom(), 16) })
  }, [focus])

  // MapLibre makes its container position: relative, so the box that fills the section is a
  // wrapper around it.
  return (
    <div className="absolute inset-0" role="region" aria-label="Live map">
      <div ref={box} className="h-full w-full" />
    </div>
  )
}
