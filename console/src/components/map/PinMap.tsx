import 'maplibre-gl/dist/maplibre-gl.css'

import maplibregl from 'maplibre-gl'
import { useEffect, useRef } from 'react'

import { bounds, PALETTES, fenceRing, type LngLat } from '@/components/map/geo'
import type { Geofence } from '@/lib/api'

/** A small map with one pin: click the map or drag the pin to place a device. */
export default function PinMap({
  styleUrl,
  at,
  fences,
  onPick,
}: {
  styleUrl: string
  at: { lat: number; lon: number } | null
  fences: Geofence[]
  onPick: (lat: number, lon: number) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const map = useRef<maplibregl.Map | null>(null)
  const pin = useRef<maplibregl.Marker | null>(null)
  const pick = useRef(onPick)
  useEffect(() => {
    pick.current = onPick
  })
  const first = useRef({ at, fences })

  useEffect(() => {
    if (!box.current) return
    const { at: start, fences: fs } = first.current
    const m = new maplibregl.Map({
      container: box.current,
      style: styleUrl,
      center: start ? [start.lon, start.lat] : [0, 20],
      zoom: start ? 16 : 1.5,
      attributionControl: { compact: true },
      dragRotate: false,
    })
    map.current = m
    if (!start) {
      const b = bounds(fs.flatMap((f) => fenceRing(f.shape, f.points, f.radius_m)))
      if (b) m.fitBounds(b, { padding: 30, animate: false, maxZoom: 16 })
    }
    m.on('style.load', () => {
      m.addSource('fences', {
        type: 'geojson',
        data: {
          type: 'FeatureCollection',
          features: fs.map((f) => ({
            type: 'Feature',
            geometry: { type: 'Polygon', coordinates: [fenceRing(f.shape, f.points, f.radius_m)] },
            properties: {},
          })),
        },
      })
      m.addLayer({ id: 'fences-fill', type: 'fill', source: 'fences', paint: { 'fill-color': PALETTES.light.fence, 'fill-opacity': 0.08 } })
      m.addLayer({
        id: 'fences-line',
        type: 'line',
        source: 'fences',
        paint: { 'line-color': PALETTES.light.fence, 'line-width': 1.5, 'line-dasharray': [3, 2] },
      })
    })
    m.on('click', (e) => pick.current(e.lngLat.lat, e.lngLat.lng))
    return () => {
      map.current = null
      pin.current = null
      m.remove()
    }
  }, [styleUrl])

  // The pin follows the position, wherever it was typed or clicked.
  useEffect(() => {
    const m = map.current
    if (!m) return
    if (!at) {
      pin.current?.remove()
      pin.current = null
      return
    }
    const p: LngLat = [at.lon, at.lat]
    if (!pin.current) {
      const mk = new maplibregl.Marker({ color: PALETTES.light.fence, draggable: true }).setLngLat(p).addTo(m)
      mk.on('dragend', () => {
        const q = mk.getLngLat()
        pick.current(q.lat, q.lng)
      })
      pin.current = mk
    } else {
      pin.current.setLngLat(p)
    }
    if (!m.getBounds().contains(p)) m.easeTo({ center: p, zoom: Math.max(m.getZoom(), 15) })
  }, [at])

  // MapLibre makes its container `position: relative`, so it sits inside the filling box.
  return (
    <div className="absolute inset-0">
      <div ref={box} className="size-full" />
    </div>
  )
}
