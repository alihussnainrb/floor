import 'maplibre-gl/dist/maplibre-gl.css'

import type * as GeoJSON from 'geojson'

import maplibregl, { type GeoJSONSource, type Map as MapLibreMap, type MapMouseEvent } from 'maplibre-gl'
import { type RefObject, useEffect, useRef } from 'react'

import { COLOURS, distance, fenceRing, isMoving, type LngLat, offset, statusOf } from '@/components/map/geo'
import type { Geofence, GeofenceShape, MapDevice, TrailPoint } from '@/lib/api'

/** A geofence being drawn or changed. */
export interface Draft {
  shape: GeofenceShape
  points: LngLat[]
  radius_m: number
  /** A polygon is closed once its last corner joins the first; until then a click adds a corner. */
  closed: boolean
}

const DEVICES = 'floor-devices'
const FENCES = 'floor-fences'
const TRAIL = 'floor-trail'
const DRAFT = 'floor-draft'
const DEVICE_LAYERS = ['floor-clusters', 'floor-cluster-count', 'floor-halo', 'floor-dev-circle', 'floor-dev-square', 'floor-dev-heading', 'floor-dev-label']
const HIT_LAYERS = ['floor-clusters', 'floor-dev-circle', 'floor-dev-square']

type Collection = GeoJSON.FeatureCollection

const statusColour = [
  'match',
  ['get', 'status'],
  'alerting',
  COLOURS.alerting,
  'offline',
  COLOURS.offline,
  COLOURS.online,
] as maplibregl.ExpressionSpecification

/** A plain shape drawn into an image, used as a signed-distance icon so it takes any colour. */
function shapeImage(draw: (c: CanvasRenderingContext2D, size: number) => void, size = 32) {
  const canvas = document.createElement('canvas')
  canvas.width = size
  canvas.height = size
  const c = canvas.getContext('2d')
  if (!c) return null
  c.fillStyle = '#000'
  draw(c, size)
  return c.getImageData(0, 0, size, size)
}

function addImages(m: MapLibreMap) {
  if (!m.hasImage('floor-square')) {
    const img = shapeImage((c, s) => {
      c.beginPath()
      c.roundRect(7, 7, s - 14, s - 14, 4)
      c.fill()
    })
    if (img) m.addImage('floor-square', img, { sdf: true, pixelRatio: 2 })
  }
  if (!m.hasImage('floor-arrow')) {
    const img = shapeImage((c, s) => {
      c.beginPath()
      c.moveTo(s / 2, 4)
      c.lineTo(s - 8, s - 8)
      c.lineTo(s / 2, s - 13)
      c.lineTo(8, s - 8)
      c.closePath()
      c.fill()
    })
    if (img) m.addImage('floor-arrow', img, { sdf: true, pixelRatio: 2 })
  }
}

function deviceData(devices: MapDevice[], selected: string | null): Collection {
  return {
    type: 'FeatureCollection',
    features: devices.map((d) => ({
      type: 'Feature',
      geometry: { type: 'Point', coordinates: [d.lon, d.lat] },
      properties: {
        id: d.id,
        name: d.name || d.hardware_id,
        status: statusOf(d),
        set: d.source === 'set',
        heading: isMoving(d) && d.heading != null ? d.heading : null,
        selected: d.id === selected,
        alerting: d.alerting ? 1 : 0,
        offline: !d.online ? 1 : 0,
      },
    })),
  }
}

function fenceData(fences: Geofence[], selected: string | null, editing: string | null): Collection {
  return {
    type: 'FeatureCollection',
    features: fences
      .filter((f) => f.name !== editing)
      .map((f) => ({
        type: 'Feature',
        geometry: { type: 'Polygon', coordinates: [fenceRing(f.shape, f.points, f.radius_m)] },
        properties: { name: f.name, selected: f.name === selected },
      })),
  }
}

function trailData(trail: TrailPoint[]): Collection {
  return {
    type: 'FeatureCollection',
    features:
      trail.length > 1
        ? [{ type: 'Feature', geometry: { type: 'LineString', coordinates: trail.map((p) => [p.lon, p.lat]) }, properties: {} }]
        : [],
  }
}

function draftData(d: Draft | null): Collection {
  if (!d || !d.points.length) return { type: 'FeatureCollection', features: [] }
  if (d.shape === 'circle') {
    return {
      type: 'FeatureCollection',
      features: [{ type: 'Feature', geometry: { type: 'Polygon', coordinates: [fenceRing('circle', d.points, d.radius_m)] }, properties: {} }],
    }
  }
  const geometry: GeoJSON.Geometry =
    d.closed && d.points.length >= 3
      ? { type: 'Polygon', coordinates: [fenceRing('polygon', d.points, null)] }
      : { type: 'LineString', coordinates: d.points }
  return { type: 'FeatureCollection', features: [{ type: 'Feature', geometry, properties: {} }] }
}

function addDeviceLayers(m: MapLibreMap, group: boolean, names: boolean) {
  m.addSource(DEVICES, {
    type: 'geojson',
    data: { type: 'FeatureCollection', features: [] },
    cluster: group,
    clusterRadius: 36,
    clusterMaxZoom: 15,
    clusterProperties: { alerting: ['+', ['get', 'alerting']], offline: ['+', ['get', 'offline']] },
  })
  const single: maplibregl.FilterSpecification = ['!', ['has', 'point_count']]
  m.addLayer({
    id: 'floor-clusters',
    type: 'circle',
    source: DEVICES,
    filter: ['has', 'point_count'],
    paint: {
      'circle-color': '#FFFFFF',
      'circle-radius': ['step', ['get', 'point_count'], 13, 10, 16, 50, 20],
      'circle-stroke-width': 2.5,
      'circle-stroke-color': ['case', ['>', ['get', 'alerting'], 0], COLOURS.alerting, ['>', ['get', 'offline'], 0], COLOURS.offline, COLOURS.online],
    },
  })
  m.addLayer({
    id: 'floor-cluster-count',
    type: 'symbol',
    source: DEVICES,
    filter: ['has', 'point_count'],
    layout: { 'text-field': ['get', 'point_count_abbreviated'], 'text-font': ['Noto Sans Regular'], 'text-size': 12, 'text-allow-overlap': true },
    paint: { 'text-color': COLOURS.ink },
  })
  m.addLayer({
    id: 'floor-halo',
    type: 'circle',
    source: DEVICES,
    filter: ['all', single, ['==', ['get', 'selected'], true]],
    paint: { 'circle-radius': 15, 'circle-color': statusColour, 'circle-opacity': 0.22 },
  })
  m.addLayer({
    id: 'floor-dev-heading',
    type: 'symbol',
    source: DEVICES,
    filter: ['all', single, ['!=', ['get', 'heading'], null]],
    layout: {
      'icon-image': 'floor-arrow',
      'icon-size': 0.7,
      'icon-rotate': ['get', 'heading'],
      'icon-rotation-alignment': 'map',
      'icon-offset': [0, -22],
      'icon-allow-overlap': true,
      'icon-ignore-placement': true,
    },
    paint: { 'icon-color': statusColour },
  })
  m.addLayer({
    id: 'floor-dev-circle',
    type: 'circle',
    source: DEVICES,
    filter: ['all', single, ['==', ['get', 'set'], false]],
    paint: { 'circle-radius': 6, 'circle-color': statusColour, 'circle-stroke-color': '#FFFFFF', 'circle-stroke-width': 2 },
  })
  m.addLayer({
    id: 'floor-dev-square',
    type: 'symbol',
    source: DEVICES,
    filter: ['all', single, ['==', ['get', 'set'], true]],
    layout: { 'icon-image': 'floor-square', 'icon-allow-overlap': true, 'icon-ignore-placement': true },
    paint: { 'icon-color': statusColour, 'icon-halo-color': '#FFFFFF', 'icon-halo-width': 2 },
  })
  m.addLayer({
    id: 'floor-dev-label',
    type: 'symbol',
    source: DEVICES,
    filter: names ? single : ['all', single, ['==', ['get', 'selected'], true]],
    layout: {
      'text-field': ['get', 'name'],
      'text-font': ['Noto Sans Regular'],
      'text-size': 12,
      'text-offset': [0, 1.3],
      'text-anchor': 'top',
      'text-optional': true,
    },
    paint: { 'text-color': COLOURS.ink, 'text-halo-color': '#FFFFFF', 'text-halo-width': 1.5 },
  })
}

function addOverlays(m: MapLibreMap, group: boolean, names: boolean) {
  addImages(m)
  m.addSource(FENCES, { type: 'geojson', data: { type: 'FeatureCollection', features: [] } })
  m.addLayer({
    id: 'floor-fences-fill',
    type: 'fill',
    source: FENCES,
    paint: { 'fill-color': COLOURS.fence, 'fill-opacity': ['case', ['==', ['get', 'selected'], true], 0.2, 0.08] },
  })
  m.addLayer({
    id: 'floor-fences-line',
    type: 'line',
    source: FENCES,
    paint: {
      'line-color': COLOURS.fence,
      'line-width': ['case', ['==', ['get', 'selected'], true], 2.5, 1.5],
      'line-dasharray': [3, 2],
    },
  })
  m.addSource(TRAIL, { type: 'geojson', data: { type: 'FeatureCollection', features: [] } })
  m.addLayer({
    id: 'floor-trail-line',
    type: 'line',
    source: TRAIL,
    layout: { 'line-cap': 'round', 'line-join': 'round' },
    paint: { 'line-color': COLOURS.ink, 'line-width': 3, 'line-opacity': 0.5 },
  })
  m.addSource(DRAFT, { type: 'geojson', data: { type: 'FeatureCollection', features: [] } })
  m.addLayer({
    id: 'floor-draft-fill',
    type: 'fill',
    source: DRAFT,
    filter: ['==', ['geometry-type'], 'Polygon'],
    paint: { 'fill-color': COLOURS.fence, 'fill-opacity': 0.14 },
  })
  m.addLayer({
    id: 'floor-draft-line',
    type: 'line',
    source: DRAFT,
    paint: { 'line-color': COLOURS.fence, 'line-width': 2 },
  })
  addDeviceLayers(m, group, names)
}

function source(m: MapLibreMap, id: string) {
  return m.getSource(id) as GeoJSONSource | undefined
}

function handle(className: string, label: string) {
  const el = document.createElement('button')
  el.type = 'button'
  el.className = className
  el.setAttribute('aria-label', label)
  return el
}

const CORNER = 'size-3.5 cursor-grab rounded-full border-2 border-primary bg-white shadow-sm active:cursor-grabbing'
const MIDDLE = 'size-2.5 cursor-copy rounded-full bg-primary/50 hover:bg-primary'

/**
 * The fleet map: a project's basemap with its devices, geofences and one device's trail, and
 * the handles for drawing a geofence. Data comes in as props; the page drives zoom and fit
 * through `mapRef`.
 */
export function FleetMapCanvas({
  styleUrl,
  devices,
  fences,
  group,
  names,
  selected,
  selectedFence,
  editing,
  trail,
  draft,
  mapRef,
  onDraft,
  onSelect,
  onSelectFence,
  onLoad,
  onError,
}: {
  styleUrl: string
  devices: MapDevice[]
  fences: Geofence[]
  group: boolean
  names: boolean
  selected: string | null
  selectedFence: string | null
  /** The saved geofence being changed: hidden while its draft is drawn. */
  editing: string | null
  trail: TrailPoint[]
  draft: Draft | null
  mapRef: RefObject<MapLibreMap | null>
  onDraft: (d: Draft) => void
  onSelect: (id: string | null) => void
  onSelectFence: (name: string | null) => void
  onLoad: () => void
  onError: (message: string | null) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const state = useRef({ devices, fences, selected, selectedFence, editing, trail, draft, group, names })
  const handlers = useRef({ onDraft, onSelect, onSelectFence, onLoad, onError })
  useEffect(() => {
    handlers.current = { onDraft, onSelect, onSelectFence, onLoad, onError }
  })

  /** Puts the latest data on the map. */
  const apply = (m: MapLibreMap) => {
    const s = state.current
    source(m, DEVICES)?.setData(deviceData(s.devices, s.selected))
    source(m, FENCES)?.setData(fenceData(s.fences, s.selectedFence, s.editing))
    source(m, TRAIL)?.setData(trailData(s.trail))
    source(m, DRAFT)?.setData(draftData(s.draft))
  }

  // The map, once; its style changes in place.
  useEffect(() => {
    if (!box.current) return
    const m = new maplibregl.Map({
      container: box.current,
      style: styleUrl,
      center: [0, 20],
      zoom: 1.5,
      attributionControl: { compact: true },
      dragRotate: false,
      pitchWithRotate: false,
    })
    m.touchZoomRotate.disableRotation()
    mapRef.current = m
    let loaded = false
    m.on('style.load', () => {
      handlers.current.onError(null)
      addOverlays(m, state.current.group, state.current.names)
      apply(m)
      if (!loaded) {
        loaded = true
        handlers.current.onLoad()
      }
    })
    m.on('error', (e) => {
      if (!m.isStyleLoaded()) handlers.current.onError(e.error?.message ?? 'The basemap did not load.')
    })

    const at = (e: MapMouseEvent) => m.queryRenderedFeatures(e.point, { layers: HIT_LAYERS.filter((l) => m.getLayer(l)) })
    m.on('click', (e) => {
      // A click on a handle is the handle's own.
      if (!(e.originalEvent.target instanceof HTMLCanvasElement)) return
      const s = state.current
      if (s.draft) {
        const d = s.draft
        const p: LngLat = [e.lngLat.lng, e.lngLat.lat]
        if (d.shape === 'polygon' && !d.closed) handlers.current.onDraft({ ...d, points: [...d.points, p] })
        if (d.shape === 'circle' && !d.points.length) {
          // A quarter of the view's height, so the circle fits where it was put.
          const b = m.getBounds()
          const r = Math.max(10, Math.round(distance([b.getWest(), b.getSouth()], [b.getWest(), b.getNorth()]) / 8))
          handlers.current.onDraft({ ...d, points: [p], radius_m: Math.min(100_000, r) })
        }
        return
      }
      const hit = at(e)[0]
      if (hit) {
        const props = hit.properties as Record<string, unknown>
        if (props.cluster_id != null) {
          const g = hit.geometry as GeoJSON.Point
          void source(m, DEVICES)
            ?.getClusterExpansionZoom(props.cluster_id as number)
            .then((zoom) => m.easeTo({ center: g.coordinates as LngLat, zoom }))
          return
        }
        handlers.current.onSelect(props.id as string)
        handlers.current.onSelectFence(null)
        return
      }
      const fence = m.getLayer('floor-fences-fill') ? m.queryRenderedFeatures(e.point, { layers: ['floor-fences-fill'] })[0] : undefined
      handlers.current.onSelect(null)
      handlers.current.onSelectFence(fence ? (fence.properties.name as string) : null)
    })
    m.on('mousemove', (e) => {
      if (state.current.draft) {
        m.getCanvas().style.cursor = 'crosshair'
        return
      }
      const fence = m.getLayer('floor-fences-fill') && m.queryRenderedFeatures(e.point, { layers: ['floor-fences-fill'] }).length
      m.getCanvas().style.cursor = at(e).length || fence ? 'pointer' : ''
    })
    return () => {
      mapRef.current = null
      m.remove()
    }
    // The map is made once; later style URLs go through setStyle below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // A new basemap: the overlays are added again once it loads.
  const firstStyle = useRef(styleUrl)
  useEffect(() => {
    const m = mapRef.current
    if (!m || styleUrl === firstStyle.current) return
    firstStyle.current = styleUrl
    m.setStyle(styleUrl, { diff: false })
  }, [styleUrl, mapRef])

  // Grouping is a source option, so the devices' source is made again.
  useEffect(() => {
    const before = state.current
    state.current = { devices, fences, selected, selectedFence, editing, trail, draft, group, names }
    const m = mapRef.current
    if (!m || !m.getSource(DEVICES)) return
    if (before.group !== group || before.names !== names) {
      for (const l of DEVICE_LAYERS) if (m.getLayer(l)) m.removeLayer(l)
      m.removeSource(DEVICES)
      addDeviceLayers(m, group, names)
    }
    apply(m)
  })

  // The draft's handles: drag a corner, click a dot between two corners to add one.
  useEffect(() => {
    const m = mapRef.current
    if (!m || !draft || !draft.points.length) return
    const markers: maplibregl.Marker[] = []
    const add = (el: HTMLElement, at: LngLat, draggable: boolean) => {
      const mk = new maplibregl.Marker({ element: el, draggable }).setLngLat(at).addTo(m)
      markers.push(mk)
      return mk
    }
    /** Draws a moved handle straight away; the draft itself changes when the drag ends. */
    const preview = (d: Draft) => source(m, DRAFT)?.setData(draftData(d))

    if (draft.shape === 'circle') {
      const centre = draft.points[0]
      const edge = offset(centre, draft.radius_m, 90)
      const c = add(handle(CORNER, 'Centre of the circle: drag to move it'), centre, true)
      const r = add(handle(CORNER, 'Edge of the circle: drag to change its size'), edge, true)
      c.on('drag', () => {
        const p = c.getLngLat()
        const next = { ...draft, points: [[p.lng, p.lat] as LngLat] }
        r.setLngLat(offset(next.points[0], draft.radius_m, 90))
        preview(next)
      })
      c.on('dragend', () => {
        const p = c.getLngLat()
        handlers.current.onDraft({ ...draft, points: [[p.lng, p.lat]] })
      })
      const radius = () => {
        const p = r.getLngLat()
        return Math.min(100_000, Math.max(10, Math.round(distance(centre, [p.lng, p.lat]))))
      }
      r.on('drag', () => preview({ ...draft, radius_m: radius() }))
      r.on('dragend', () => handlers.current.onDraft({ ...draft, radius_m: radius() }))
    } else {
      const pts = draft.points
      pts.forEach((p, i) => {
        const el = handle(CORNER, i === 0 && !draft.closed && pts.length >= 3 ? 'First corner: click to close the shape' : `Corner ${i + 1}: drag to move it`)
        const mk = add(el, p, true)
        const moved = () => {
          const q = mk.getLngLat()
          return pts.map((x, j) => (j === i ? ([q.lng, q.lat] as LngLat) : x))
        }
        mk.on('drag', () => preview({ ...draft, points: moved() }))
        mk.on('dragend', () => handlers.current.onDraft({ ...draft, points: moved() }))
        if (i === 0 && !draft.closed) {
          el.addEventListener('click', (ev) => {
            ev.stopPropagation()
            if (pts.length >= 3) handlers.current.onDraft({ ...draft, closed: true })
          })
        }
      })
      if (draft.closed) {
        pts.forEach((a, i) => {
          const b = pts[(i + 1) % pts.length]
          const mid: LngLat = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]
          const el = handle(MIDDLE, `Add a corner between corners ${i + 1} and ${((i + 1) % pts.length) + 1}`)
          el.addEventListener('click', (ev) => {
            ev.stopPropagation()
            handlers.current.onDraft({ ...draft, points: [...pts.slice(0, i + 1), mid, ...pts.slice(i + 1)] })
          })
          add(el, mid, false)
        })
      }
    }
    return () => {
      for (const mk of markers) mk.remove()
    }
  }, [draft, mapRef])

  // MapLibre makes its container `position: relative`, so it sits inside the filling box.
  return (
    <div className="absolute inset-0">
      <div ref={box} className="size-full" />
    </div>
  )
}
