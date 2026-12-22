import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { LayersIcon, MapPinOffIcon, MaximizeIcon, MinusIcon, PlusIcon, SearchIcon, Undo2Icon, XIcon } from 'lucide-react'
import type { Map as MapLibreMap } from 'maplibre-gl'
import { useEffect, useMemo, useRef, useState } from 'react'
import type * as React from 'react'
import { Link, useSearchParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { site } from '@/components/devices/shared'
import { secs } from '@/components/devices/typeText'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { type Draft, FleetMapCanvas } from '@/components/map/FleetMapCanvas'
import {
  basemapCredit,
  bounds,
  compass,
  distance,
  DOTS,
  fenceRing,
  formatArea,
  formatDistance,
  formatLatLon,
  formatSpeed,
  isMoving,
  type LngLat,
  ringArea,
  statusOf,
  styleUrl,
} from '@/components/map/geo'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button, buttonVariants } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Field, Input } from '@/components/ui/input'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { Label } from '@/components/ui/label'
import { Popover, PopoverAnchor, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  api,
  errorMessage,
  type Geofence,
  type GeofenceInput,
  type GeofenceRule,
  type MapDevice,
  type MapSettings,
  type MapType,
  type ProjectMap,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { useDevices } from '@/lib/queries'
import { useTheme } from '@/lib/theme'
import { cn, formatAgo, formatDuration, listed, plural, secondsSince } from '@/lib/utils'

type Show = 'all' | 'needs' | 'moving' | 'parked'
type TrailHours = '0' | '1' | '2' | '24'

interface Editing {
  /** The saved geofence being changed, or none for a new one. */
  name: string | null
  draft: Draft
  history: Draft[]
  title: string
  device_type: string
  dwell_secs: number
}

const FLOAT = 'border border-border bg-popover/95 shadow-float backdrop-blur-sm'
const MAP_BUTTON =
  'flex size-9 cursor-pointer items-center justify-center text-subtle hover:bg-active hover:text-ink focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring'

/** The floating card's lists stop short of the bottom of the map, then scroll. */
const LIST_HEIGHT = '[&>[data-slot=scroll-area-viewport]]:max-h-[max(330px,calc(100dvh-440px))]'

const DWELL = [0, 10, 30, 60, 120, 300, 600, 1800, 3600]

function ago(iso: string) {
  const s = secondsSince(iso)
  return s < 5 ? 'just now' : `${formatDuration(s)} ago`
}

/** What a geofence rule waits for, in a word or two. */
function ruleWhen(r: GeofenceRule) {
  if (!r.for_secs) return r.inside ? 'Arrives' : 'Leaves'
  return r.inside ? `Stays ${secs(r.for_secs)}` : `Away ${secs(r.for_secs)}`
}

function Dot({ colour }: { colour: string }) {
  return <span aria-hidden="true" className="size-2 shrink-0 rounded-full" style={{ background: colour }} />
}

const STATUS_LABEL = { alerting: 'Alerting', online: 'Online', offline: 'Offline' } as const
const STATUS_TONE = { alerting: 'warning', online: 'success', offline: 'neutral' } as const

/** The project's devices on its basemap, live, with the geofences whose crossings run rules. */
export function FleetMap() {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const [params, setParams] = useSearchParams()
  const key = ['projects', slug, 'map']
  const data = useQuery({ queryKey: key, queryFn: () => api.projectMap(slug), refetchInterval: 5000 })

  const mapRef = useRef<MapLibreMap | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [mapError, setMapError] = useState(false)
  const [selected, setSelected] = useState<string | null>(null)
  const [selectedFence, setSelectedFence] = useState<string | null>(params.get('geofence'))
  const [show, setShow] = useState<Show>('all')
  const [hiddenTypes, setHiddenTypes] = useState<Set<string>>(new Set())
  const [showFences, setShowFences] = useState(true)
  const [group, setGroup] = useState(true)
  const [names, setNames] = useState(false)
  const [trailHours, setTrailHours] = useState<TrailHours>('2')
  const [theme, setTheme] = useState<'light' | 'dark' | null>(null)
  const [cardTab, setCardTab] = useState<'needs' | 'fences'>(params.get('geofence') ? 'fences' : 'needs')
  const [editing, setEditing] = useState<Editing | null>(null)

  const map = data.data
  const settings = map?.settings
  // `auto` follows the console's own theme.
  const look = useTheme()
  const dark = (theme ?? (settings && settings.theme !== 'auto' ? settings.theme : look)) === 'dark'
  const url = settings ? styleUrl(settings, dark) : null

  const devices = useMemo(() => map?.devices ?? [], [map])
  const fences = useMemo(() => map?.geofences ?? [], [map])
  const types = useMemo(() => map?.types ?? [], [map])
  const typeName = useMemo(() => new Map(types.map((t) => [t.slug, t.name])), [types])

  const needs = useMemo(
    () => devices.filter((d) => d.alerting || !d.online).sort((a, b) => Number(b.alerting) - Number(a.alerting) || b.ts.localeCompare(a.ts)),
    [devices],
  )
  const visible = useMemo(
    () =>
      devices.filter((d) => {
        if (hiddenTypes.has(d.kind)) return false
        if (show === 'needs') return d.alerting || !d.online
        if (show === 'moving') return isMoving(d)
        if (show === 'parked') return !isMoving(d)
        return true
      }),
    [devices, hiddenTypes, show],
  )
  const device = devices.find((d) => d.id === selected) ?? null
  const fence = fences.find((f) => f.name === selectedFence) ?? null

  const hours = Number(trailHours)
  const trail = useQuery({
    queryKey: ['projects', slug, 'trail', selected, hours],
    queryFn: () => api.deviceTrail(slug, selected as string, hours),
    enabled: !!device && device.source === 'reported' && hours > 0 && !editing,
    refetchInterval: 15_000,
  })
  const trailPoints = device && hours > 0 && !editing ? (trail.data ?? []) : []

  // The first view: the project's own, or every device and geofence.
  const fitted = useRef(false)
  const fitAll = (animate: boolean) => {
    const m = mapRef.current
    if (!m) return
    const pts: LngLat[] = [
      ...devices.map((d) => [d.lon, d.lat] as LngLat),
      ...(showFences ? fences.flatMap((f) => fenceRing(f.shape, f.points, f.radius_m)) : []),
    ]
    const b = bounds(pts)
    if (!b) return
    m.fitBounds(b, { padding: room(m), maxZoom: 15, animate })
  }
  useEffect(() => {
    const m = mapRef.current
    if (!loaded || !m || !settings || fitted.current) return
    fitted.current = true
    if (settings.start_view) {
      m.jumpTo({ center: [settings.start_view.lon, settings.start_view.lat], zoom: settings.start_view.zoom })
    } else if (fence) {
      const b = bounds(fenceRing(fence.shape, fence.points, fence.radius_m))
      if (b) m.fitBounds(b, { padding: 120, animate: false })
    } else {
      fitAll(false)
    }
    // Once, when both the map and the first data are in.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, settings])

  const flyTo = (d: MapDevice) => mapRef.current?.flyTo({ center: [d.lon, d.lat], zoom: Math.max(mapRef.current.getZoom(), 14) })
  const pick = (d: MapDevice) => {
    setSelected(d.id)
    setSelectedFence(null)
    flyTo(d)
  }
  const pickFence = (f: Geofence) => {
    setSelectedFence(f.name)
    setSelected(null)
    const b = bounds(fenceRing(f.shape, f.points, f.radius_m))
    if (b) mapRef.current?.fitBounds(b, { padding: room(mapRef.current), maxZoom: 16 })
  }
  const selectFence = (name: string | null) => {
    setSelectedFence(name)
    if (name) setCardTab('fences')
    if (params.get('geofence')) {
      params.delete('geofence')
      setParams(params, { replace: true })
    }
  }

  const startEdit = (f: Geofence | null) => {
    setSelected(null)
    setSelectedFence(null)
    setEditing(
      f
        ? {
            name: f.name,
            draft: { shape: f.shape, points: f.points, radius_m: f.radius_m ?? 0, closed: true },
            history: [],
            title: f.title,
            device_type: f.device_type ?? '',
            dwell_secs: f.dwell_secs,
          }
        : {
            name: null,
            draft: { shape: 'polygon', points: [], radius_m: 0, closed: false },
            history: [],
            title: '',
            device_type: '',
            dwell_secs: 30,
          },
    )
    if (f) {
      const b = bounds(fenceRing(f.shape, f.points, f.radius_m))
      if (b) mapRef.current?.fitBounds(b, { padding: 60, maxZoom: 17 })
    }
  }
  const changeDraft = (d: Draft) => setEditing((e) => (e ? { ...e, draft: d, history: [...e.history, e.draft].slice(-50) } : e))

  // What each one is about: when it was last heard from and where it stands, from the device list.
  const list = useDevices(true, slug)
  const known = useMemo(() => new Map((list.data ?? []).map((d) => [d.id, { seen: d.last_seen_at, site: site(d) }])), [list.data])
  const pickMany = (ds: MapDevice[]) => {
    if (ds.length === 1) return pick(ds[0])
    setSelected(null)
    setSelectedFence(null)
    setShow('needs')
    const b = bounds(ds.map((d) => [d.lon, d.lat] as LngLat))
    if (b) mapRef.current?.fitBounds(b, { padding: room(mapRef.current), maxZoom: 16 })
  }

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {editing ? (
        <div className="border-b border-divider px-4 py-4 sm:px-6">
          <PageHeader
            title={editing.name ? `Editing ${fences.find((f) => f.name === editing.name)?.title ?? editing.name}` : 'New geofence'}
            description="Changes apply to new positions. Devices already inside are checked again when you save."
          />
        </div>
      ) : null}

      {data.isLoadingError ? (
        <div className={cn('absolute top-1/2 left-1/2 z-20 w-[min(440px,calc(100%-24px))] -translate-1/2 rounded-xl', FLOAT)}>
          <LoadError error={data.error} what="the map" />
        </div>
      ) : null}

      <div className={cn('relative flex min-h-0 flex-1 flex-col', editing && 'overflow-auto')}>
        <div className={cn('relative min-h-[420px] flex-1 overflow-hidden bg-inner', editing && 'min-h-[55%] flex-none basis-[55%]')}>
          {url ? (
            <FleetMapCanvas
              styleUrl={url}
              dark={dark}
              devices={editing ? [] : visible}
              fences={showFences || editing ? fences : []}
              group={group}
              names={names}
              selected={selected}
              selectedFence={selectedFence}
              editing={editing?.name ?? null}
              trail={trailPoints}
              draft={editing?.draft ?? null}
              mapRef={mapRef}
              onDraft={changeDraft}
              onSelect={setSelected}
              onSelectFence={selectFence}
              onLoad={() => setLoaded(true)}
              onError={setMapError}
            />
          ) : null}

          {mapError && !editing && !device && !fence ? (
            <div className={cn('absolute bottom-[76px] left-1/2 z-10 flex w-max max-w-[calc(100%-24px)] -translate-x-1/2 items-center gap-2 rounded-full px-3.5 py-2 text-[13px] text-muted-foreground md:bottom-3', FLOAT)} role="status">
              <MapPinOffIcon className="size-4 shrink-0 text-warning" aria-hidden="true" />
              <span>
                No streets: the basemap didn’t answer.{' '}
                <Link to={paths.projectSettings(slug)} className="text-foreground underline decoration-input underline-offset-3">
                  Change it
                </Link>
              </span>
            </div>
          ) : null}

          {editing ? (
            <DrawingBar
              editing={editing}
              onShape={(shape) =>
                setEditing((e) =>
                  e ? { ...e, draft: { shape, points: [], radius_m: 0, closed: shape === 'circle' }, history: [...e.history, e.draft] } : e,
                )
              }
              onUndo={() =>
                setEditing((e) => (e && e.history.length ? { ...e, draft: e.history[e.history.length - 1], history: e.history.slice(0, -1) } : e))
              }
              onClose={() => changeDraft({ ...editing.draft, closed: true })}
            />
          ) : (
            <TopBar ready={!!map} devices={devices} needs={needs.length} show={show} onShow={setShow} onPick={pick} known={known} />
          )}

          {!editing && !device && !fence && devices.length ? (
            <div className={cn('absolute right-3 bottom-3 z-10 hidden rounded-full px-3.5 py-2 md:block', FLOAT)}>
              <Legend devices={visible} updated={data.dataUpdatedAt} />
            </div>
          ) : null}

          <div className="absolute top-3 right-3 z-10 flex flex-col gap-2">
            <div className={cn('flex flex-col overflow-hidden rounded-xl', FLOAT)}>
            <button type="button" aria-label="Zoom in" className={MAP_BUTTON} onClick={() => mapRef.current?.zoomIn()}>
              <PlusIcon className="size-4" aria-hidden="true" />
            </button>
            <button type="button" aria-label="Zoom out" className={MAP_BUTTON} onClick={() => mapRef.current?.zoomOut()}>
              <MinusIcon className="size-4" aria-hidden="true" />
            </button>
            <button type="button" aria-label="Fit all devices" className={MAP_BUTTON} onClick={() => fitAll(true)}>
              <MaximizeIcon className="size-4" aria-hidden="true" />
            </button>
            </div>
            {editing || !map ? null : (
              <Layers
                map={map}
                hiddenTypes={hiddenTypes}
                onType={(kind, on) =>
                  setHiddenTypes((h) => {
                    const n = new Set(h)
                    if (on) n.delete(kind)
                    else n.add(kind)
                    return n
                  })
                }
                showFences={showFences}
                onFences={setShowFences}
                group={group}
                onGroup={setGroup}
                names={names}
                onNames={setNames}
                trailHours={trailHours}
                onTrail={setTrailHours}
                dark={dark}
                onDark={(d) => setTheme(d ? 'dark' : 'light')}
              />
            )}
          </div>

          {!editing && map && devices.length ? (
            <FloatingCard
              aside={!!device || !!fence}
              tab={cardTab}
              onTab={setCardTab}
              needs={needs}
              fences={fences}
              selectedFence={selectedFence}
              slug={slug}
              known={known}
              onPick={pickMany}
              onPickFence={pickFence}
              onDraw={() => startEdit(null)}
            />
          ) : null}

          {!editing && map && !devices.length ? <Empty slug={slug} types={types} /> : null}

          {!editing && device ? (
            <DeviceCard
              slug={slug}
              device={device}
              seen={known.get(device.id)?.seen ?? null}
              typeName={typeName.get(device.kind) ?? device.kind}
              fences={fences}
              settings={map?.settings}
              trailKm={trailPoints.length > 1 ? trailLength(trailPoints.map((p) => [p.lon, p.lat])) : null}
              trailHours={hours}
              onShowTrail={() => setTrailHours('2')}
              onClose={() => setSelected(null)}
            />
          ) : null}

          {!editing && !device && fence ? (
            <FenceCard
              slug={slug}
              fence={fence}
              typeName={typeName}
              units={map?.settings.units ?? 'km'}
              onEdit={() => startEdit(fence)}
              onClose={() => setSelectedFence(null)}
            />
          ) : null}
        </div>

        {editing && map ? (
          <GeofenceForm
            slug={slug}
            editing={editing}
            onChange={setEditing}
            types={types}
            fence={fences.find((f) => f.name === editing.name) ?? null}
            units={map.settings.units}
            onDone={(name) => {
              setEditing(null)
              if (name) {
                setSelectedFence(name)
                setCardTab('fences')
              }
              void qc.invalidateQueries({ queryKey: key })
            }}
          />
        ) : null}
      </div>

    </div>
  )
}

/** When each device was last heard from, and the site it stands at. */
type Known = Map<string, { seen: string | null | undefined; site: string | null }>

/** What needs someone: each alerting device, then the quiet ones a site at a time. */
function needsRows(needs: MapDevice[], known: Known) {
  const rows: { key: string; status: 'alerting' | 'offline'; text: string; sub: string; at?: string | null; devices: MapDevice[] }[] = []
  for (const d of needs.filter((x) => x.alerting)) {
    rows.push({ key: d.id, status: 'alerting', text: d.alerts[0] ?? `${d.name || d.hardware_id} is alerting`, sub: known.get(d.id)?.site ?? d.hardware_id, devices: [d] })
  }
  const quiet = new Map<string, MapDevice[]>()
  for (const d of needs.filter((x) => !x.alerting)) {
    const at = known.get(d.id)?.site ?? ''
    quiet.set(at, [...(quiet.get(at) ?? []), d])
  }
  for (const [where, ds] of [...quiet].sort((a, b) => b[1].length - a[1].length)) {
    const seen = ds.map((d) => known.get(d.id)?.seen).filter((x): x is string => !!x).sort().at(-1)
    const names = ds.map((d) => d.name || d.hardware_id)
    rows.push({
      key: `quiet ${where}`,
      status: 'offline',
      text: ds.length === 1 ? `${names[0]} is offline` : `${ds.length} offline${where ? ` in ${where}` : ''}`,
      sub: ds.length === 1 ? where || 'No site set' : listed(names),
      at: seen,
      devices: ds,
    })
  }
  return rows
}

/** What the floating parts cover, so a fit lands in the open middle of the map. */
function room(m: MapLibreMap) {
  return m.getContainer().clientWidth < 720 ? { top: 120, bottom: 90, left: 28, right: 64 } : { top: 80, bottom: 70, left: 350, right: 80 }
}

function trailLength(points: LngLat[]) {
  let m = 0
  for (let i = 1; i < points.length; i++) m += distance(points[i - 1], points[i])
  return m
}

function UpdatedAgo({ at }: { at: number }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  const s = Math.max(0, Math.round((now - at) / 1000))
  return <span>Updated {s < 2 ? 'just now' : `${formatDuration(s)} ago`}.</span>
}

function TopBar({
  ready,
  devices,
  needs,
  show,
  onShow,
  onPick,
  known,
}: {
  devices: MapDevice[]
  needs: number
  show: Show
  onShow: (s: Show) => void
  onPick: (d: MapDevice) => void
  known: Known
  /** False until the devices are here, so the counts don't say none. */
  ready: boolean
}) {
  const [q, setQ] = useState('')
  const [open, setOpen] = useState(false)
  const needle = q.trim().toLowerCase()
  const found = needle
    ? devices.filter((d) => [d.name, d.hardware_id, known.get(d.id)?.site ?? ''].some((x) => x.toLowerCase().includes(needle))).slice(0, 6)
    : []
  // Only a fleet that reports where it is can move.
  const roams = devices.some((d) => d.source === 'reported')
  const moving = devices.filter(isMoving).length
  const choose = (d: MapDevice) => {
    onPick(d)
    setQ('')
    setOpen(false)
  }
  return (
    <div className="pointer-events-none absolute top-3 right-[60px] left-3 z-10 flex flex-wrap items-center gap-2 *:pointer-events-auto">
      <Popover
        open={open && !!needle}
        onOpenChange={(next, details) => {
          // Clicks in the search field keep the results open.
          const t = details.event?.target
          const inField = t instanceof Element && t.closest('[data-slot=popover-anchor]')
          if (!next && inField && details.reason !== 'escape-key') return details.cancel()
          setOpen(next)
        }}
      >
        <PopoverAnchor className="relative min-w-0 flex-[1_1_100%] md:flex-[0_1_310px]">
          <label className={cn('flex h-10 items-center gap-2 rounded-full px-3.5', FLOAT)}>
            <SearchIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span className="sr-only">Find a device</span>
            <input
              type="search"
              value={q}
              placeholder="Find a device"
              onChange={(e) => {
                setQ(e.target.value)
                setOpen(true)
              }}
              onFocus={() => setOpen(true)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && found[0]) choose(found[0])
                if (e.key === 'Escape') setQ('')
              }}
              className="min-w-0 flex-1 bg-transparent text-[14px] outline-none placeholder:text-muted-foreground"
            />
          </label>
        </PopoverAnchor>
        <PopoverContent align="start" sideOffset={6} className="w-(--anchor-width) p-1.5" initialFocus="none">
          {found.length ? (
            found.map((d) => (
              <button
                key={d.id}
                type="button"
                onClick={() => choose(d)}
                className="flex w-full cursor-pointer items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left hover:bg-muted"
              >
                <Dot colour={DOTS[statusOf(d)]} />
                <span className="min-w-0 flex-1 truncate text-[13.5px] text-heading">{d.name || d.hardware_id}</span>
                <span className="max-w-[45%] shrink-0 truncate text-[12.5px] text-muted-foreground">{known.get(d.id)?.site}</span>
              </button>
            ))
          ) : (
            <p className="m-0 px-2.5 py-2 text-[13.5px] text-muted-foreground">No device on the map matches.</p>
          )}
        </PopoverContent>
      </Popover>
      <div className={cn('max-w-full overflow-x-auto rounded-full [scrollbar-width:none]', FLOAT)}>
        <ToggleGroup
          type="single"
          variant="segment"
          aria-label="Show"
          className="bg-transparent"
          value={show}
          onValueChange={(v) => {
            if (v) onShow(v as Show)
          }}
        >
          <ToggleGroupItem value="all">{ready ? `All ${devices.length}` : 'All'}</ToggleGroupItem>
          <ToggleGroupItem value="needs">{ready ? `Needs you ${needs}` : 'Needs you'}</ToggleGroupItem>
          {roams ? <ToggleGroupItem value="moving">{`Moving ${moving}`}</ToggleGroupItem> : null}
          {roams ? <ToggleGroupItem value="parked">{`Still ${devices.length - moving}`}</ToggleGroupItem> : null}
        </ToggleGroup>
      </div>
    </div>
  )
}

function Layers({
  map,
  hiddenTypes,
  onType,
  showFences,
  onFences,
  group,
  onGroup,
  names,
  onNames,
  trailHours,
  onTrail,
  dark,
  onDark,
}: {
  map: ProjectMap
  hiddenTypes: Set<string>
  onType: (kind: string, on: boolean) => void
  showFences: boolean
  onFences: (v: boolean) => void
  group: boolean
  onGroup: (v: boolean) => void
  names: boolean
  onNames: (v: boolean) => void
  trailHours: TrailHours
  onTrail: (v: TrailHours) => void
  dark: boolean
  onDark: (v: boolean) => void
}) {
  const slug = useProjectSlug() ?? ''
  const placed = map.types.filter((t) => t.source !== 'none')
  const check = (id: string, label: string, on: boolean, set: (v: boolean) => void, right?: React.ReactNode) => (
    <div className="flex items-center gap-2.5 py-1.5">
      <Checkbox id={id} checked={on} onCheckedChange={(v) => set(v === true)} />
      <Label htmlFor={id} className="flex-1 cursor-pointer font-normal">
        {label}
      </Label>
      {right != null ? <span className="text-[13px] text-muted-foreground tabular-nums">{right}</span> : null}
    </div>
  )
  return (
    <Popover>
      <PopoverTrigger
        aria-label="Map layers"
        className={cn(MAP_BUTTON, FLOAT, 'rounded-xl data-open:text-ink')}
      >
        <LayersIcon className="size-4" aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent
        side="left"
        align="start"
        sideOffset={10}
        collisionPadding={12}
        className="flex w-[310px] max-w-[calc(100vw-24px)] flex-col gap-0.5 px-[18px] py-4"
      >
        <span className="text-[12.5px] text-muted-foreground">Device types</span>
        {placed.length ? (
          placed.map((t) => check(`layer-${t.slug}`, t.name, !hiddenTypes.has(t.slug), (v) => onType(t.slug, v), t.placed))
        ) : (
          <span className="py-1.5 text-[13.5px] text-muted-foreground">No type has a position yet.</span>
        )}
        <span className="mt-2.5 text-[12.5px] text-muted-foreground">On the map</span>
        {check('layer-fences', 'Geofences', showFences, onFences, map.geofences.length)}
        {check('layer-group', 'Group devices that overlap', group, onGroup)}
        {check('layer-names', 'Names on every device', names, onNames)}
        <div className="flex items-center justify-between gap-3 py-1.5">
          <span className="text-[14px]">Trails</span>
          <ToggleGroup
            type="single"
            variant="segment"
            aria-label="Trail of the selected device"
            value={trailHours}
            onValueChange={(v) => {
              if (v) onTrail(v as TrailHours)
            }}
          >
            <ToggleGroupItem value="0">Off</ToggleGroupItem>
            <ToggleGroupItem value="1">1 h</ToggleGroupItem>
            <ToggleGroupItem value="2">2 h</ToggleGroupItem>
            <ToggleGroupItem value="24">24 h</ToggleGroupItem>
          </ToggleGroup>
        </div>
        <span className="mt-2.5 text-[12.5px] text-muted-foreground">Basemap</span>
        {map.settings.basemap === 'openfreemap' ? (
          <ToggleGroup
            type="single"
            variant="segment"
            aria-label="Basemap"
            className="my-1.5"
            value={dark ? 'dark' : 'light'}
            onValueChange={(v) => {
              if (v) onDark(v === 'dark')
            }}
          >
            <ToggleGroupItem value="light">Light</ToggleGroupItem>
            <ToggleGroupItem value="dark">Dark</ToggleGroupItem>
          </ToggleGroup>
        ) : null}
        <span className="mt-1.5 border-t border-divider pt-2 text-[13px] text-muted-foreground">
          The basemap comes from {basemapCredit(map.settings)}. Change it in <Link to={paths.projectSettings(slug)}>Settings</Link>.
        </span>
      </PopoverContent>
    </Popover>
  )
}

function FloatingCard({
  aside,
  tab,
  onTab,
  needs,
  known,
  fences,
  selectedFence,
  slug,
  onPick,
  onPickFence,
  onDraw,
}: {
  /** Something is picked: on a phone its own card takes this one's place. */
  aside: boolean
  tab: 'needs' | 'fences'
  onTab: (t: 'needs' | 'fences') => void
  needs: MapDevice[]
  known: Known
  fences: Geofence[]
  selectedFence: string | null
  slug: string
  onPick: (ds: MapDevice[]) => void
  onPickFence: (f: Geofence) => void
  onDraw: () => void
}) {
  // On a phone the card sits folded at the foot of the map: a tap on either tab opens it.
  const [open, setOpen] = useState(false)
  return (
    <Tabs
      value={tab}
      onValueChange={(v) => onTab(v as 'needs' | 'fences')}
      className={cn('absolute z-10 gap-1.5 rounded-xl p-2 max-md:inset-x-3 max-md:bottom-3 md:top-16 md:left-3 md:w-[310px]', aside && 'max-md:hidden', !open && 'max-md:[&>:not([role=tablist])]:hidden', FLOAT)}
    >
      <TabsList
        className="w-full"
        onClick={(e) => {
          const t = (e.target as HTMLElement).closest('[role=tab]')
          if (t) setOpen(!(open && t.getAttribute('aria-selected') === 'true'))
        }}
      >
        <TabsTrigger value="needs">Needs you {needs.length}</TabsTrigger>
        <TabsTrigger value="fences">Geofences {fences.length}</TabsTrigger>
      </TabsList>
      <TabsContent value="needs">
        <ScrollArea className={LIST_HEIGHT}>
          {needs.length ? (
            needsRows(needs, known).map((n) => (
              <button
                key={n.key}
                type="button"
                onClick={() => {
                  setOpen(false)
                  onPick(n.devices)
                }}
                className="flex w-full cursor-pointer items-center gap-2.5 rounded-[10px] px-2 py-2 text-left hover:bg-muted"
              >
                <Dot colour={DOTS[n.status]} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate text-[13.5px] text-heading">{n.text}</span>
                  <span className="truncate text-[12.5px] text-muted-foreground">{n.sub}</span>
                </span>
                {n.at ? <span className="shrink-0 text-[12.5px] text-muted-foreground">{formatAgo(n.at, true)}</span> : null}
              </button>
            ))
          ) : (
            <p className="m-0 px-2 py-3 text-[13.5px] text-muted-foreground">Nothing on the map needs you. Alerting and offline devices show here.</p>
          )}
        </ScrollArea>
      </TabsContent>
      <TabsContent value="fences">
        <ScrollArea className={LIST_HEIGHT}>
          {fences.length ? (
            fences.map((f) => (
              <button
                key={f.name}
                type="button"
                onClick={() => {
                  setOpen(false)
                  onPickFence(f)
                }}
                aria-current={f.name === selectedFence}
                className={cn(
                  'flex w-full cursor-pointer flex-col gap-0.5 rounded-[12px] px-2.5 py-2 text-left hover:bg-muted',
                  f.name === selectedFence && 'bg-accent',
                )}
              >
                <span className="flex justify-between gap-2">
                  <span className="truncate text-[14px] font-medium text-heading">{f.title}</span>
                  <span className="shrink-0 text-[13px] tabular-nums">{f.inside} inside</span>
                </span>
                <span className="flex justify-between gap-2 text-[12.5px] text-muted-foreground">
                  <span>{f.crossings_today ? `${plural(f.crossings_today, 'crossing')} today` : 'No crossings today'}</span>
                  <span>{f.rules.length ? plural(f.rules.length, 'rule') : 'No rule'}</span>
                </span>
              </button>
            ))
          ) : (
            <p className="m-0 px-2 py-3 text-[13.5px] text-muted-foreground">
              No geofences yet. Draw one around a depot or a site and rules can act when devices arrive or leave.
            </p>
          )}
        </ScrollArea>
      </TabsContent>
      <div className="flex items-center justify-between gap-2 border-t border-divider px-1.5 pt-2">
        {tab === 'needs' ? (
          <Link to={paths.devices(slug)} className="text-[12.5px] text-muted-foreground no-underline hover:text-heading">
            Every device in a list
          </Link>
        ) : (
          <>
            <span className="text-[12.5px] text-muted-foreground">Crossings run rules</span>
            <Button size="sm" variant="secondary" onClick={onDraw}>
              <PlusIcon aria-hidden="true" />
              Draw a geofence
            </Button>
          </>
        )}
      </div>
    </Tabs>
  )
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex gap-3 border-t border-divider py-1.5 text-[13.5px] first:border-t-0">
      <span className="w-[86px] shrink-0 text-muted-foreground">{label}</span>
      <span className="min-w-0 flex-1">{children}</span>
    </div>
  )
}

function DeviceCard({
  slug,
  device: d,
  seen,
  typeName,
  fences,
  settings,
  trailKm,
  trailHours,
  onShowTrail,
  onClose,
}: {
  slug: string
  device: MapDevice
  /** When it was last heard from, if ever. */
  seen: string | null
  typeName: string
  fences: Geofence[]
  settings?: MapSettings
  trailKm: number | null
  trailHours: number
  onShowTrail: () => void
  onClose: () => void
}) {
  const status = statusOf(d)
  const units = settings?.units ?? 'km'
  const inside = d.geofences.map((n) => fences.find((f) => f.name === n)?.title ?? n)
  return (
    <section
      aria-labelledby="map-device"
      className={cn('absolute right-3 bottom-3 left-3 z-10 flex flex-col gap-2 rounded-xl p-[18px] md:left-auto md:w-[360px]', FLOAT)}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-2">
          <Badge tone={STATUS_TONE[status]}>{STATUS_LABEL[status]}</Badge>
          <span className="text-[13px] text-muted-foreground">{typeName}</span>
        </span>
        <button
          type="button"
          aria-label="Close"
          onClick={onClose}
          className="flex size-7 cursor-pointer items-center justify-center rounded-[8px] text-muted-foreground hover:bg-muted"
        >
          <XIcon className="size-3.5" aria-hidden="true" />
        </button>
      </div>
      <h2 id="map-device" className="m-0 font-mono text-[16px] font-medium text-heading">
        {d.name || d.hardware_id}
      </h2>
      {d.alerts.length ? <p className="m-0 text-[14px] text-warning">{d.alerts.join(' · ')}</p> : null}
      <div>
        <Row label="Position">
          <span className="font-mono text-[13px]">{formatLatLon(d.lat, d.lon)}</span>
          {d.source === 'set' ? ' · set by hand' : d.accuracy_m != null ? ` · ±${Math.round(d.accuracy_m)} m` : ''}
        </Row>
        <Row label="Heard from">{seen ? formatAgo(seen) : 'Never'}</Row>
        <Row label={d.source === 'set' ? 'Placed' : 'Last fix'}>
          {ago(d.ts)}
          {d.source === 'reported' && d.speed_kmh != null
            ? isMoving(d)
              ? ` · ${formatSpeed(d.speed_kmh, units)}${d.heading != null ? ` ${compass(d.heading)}` : ''}`
              : ' · still'
            : ''}
        </Row>
        <Row label="Geofence">{inside.length ? inside.join(', ') : 'None now'}</Row>
        {d.source === 'reported' ? (
          <Row label="Trail">
            {trailHours === 0 ? (
              <button type="button" onClick={onShowTrail} className="cursor-pointer p-0 text-brand hover:underline">
                Show the last 2 hours
              </button>
            ) : trailKm != null ? (
              `Last ${trailHours} h, ${formatDistance(trailKm, units)}`
            ) : (
              `No movement in the last ${trailHours} h`
            )}
          </Row>
        ) : null}
      </div>
      <div className="mt-1 flex flex-wrap gap-2">
        <Link to={paths.device(slug, d.id)} className={buttonVariants({ size: 'sm' })}>
          Open device
        </Link>
      </div>
    </section>
  )
}

function FenceCard({
  slug,
  fence: f,
  typeName,
  units,
  onEdit,
  onClose,
}: {
  slug: string
  fence: Geofence
  typeName: Map<string, string>
  units: MapSettings['units']
  onEdit: () => void
  onClose: () => void
}) {
  return (
    <section
      aria-labelledby="map-fence"
      className={cn('absolute right-3 bottom-3 left-3 z-10 flex flex-col gap-2 rounded-xl p-[18px] md:left-auto md:w-[360px]', FLOAT)}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="text-[13px] text-muted-foreground">
          Geofence · {f.shape === 'circle' ? 'circle' : `${f.points.length} corners`} · {formatArea(f.area_m2, units)}
        </span>
        <button
          type="button"
          aria-label="Close"
          onClick={onClose}
          className="flex size-7 cursor-pointer items-center justify-center rounded-[8px] text-muted-foreground hover:bg-muted"
        >
          <XIcon className="size-3.5" aria-hidden="true" />
        </button>
      </div>
      <h2 id="map-fence" className="m-0 text-[16px] font-medium text-heading">
        {f.title}
      </h2>
      <div>
        <Row label="Inside">{plural(f.inside, 'device')}</Row>
        <Row label="Watches">{f.device_type ? (typeName.get(f.device_type) ?? f.device_type) : 'Every type with a position'}</Row>
        <Row label="Today">{f.crossings_today ? plural(f.crossings_today, 'crossing') : 'No crossings'}</Row>
        <Row label="Rules">
          {f.rules.length ? (
            <span className="flex flex-col">
              {f.rules.map((r) => (
                <Link key={r.name} to={paths.rule(slug, r.name)} className="flex justify-between gap-2 no-underline">
                  <span className={cn('truncate', !r.enabled && 'text-muted-foreground')}>{r.name}</span>
                  <span className="text-muted-foreground">{ruleWhen(r)}</span>
                </Link>
              ))}
            </span>
          ) : (
            'None yet'
          )}
        </Row>
      </div>
      <div className="mt-1 flex flex-wrap gap-2">
        <Button size="sm" onClick={onEdit}>
          Edit
        </Button>
        <Link
          to={`${paths.rules(slug)}?new=1&geofence=${encodeURIComponent(f.name)}`}
          className={buttonVariants({ size: 'sm', variant: 'secondary' })}
        >
          New rule
        </Link>
      </div>
    </section>
  )
}

function DrawingBar({
  editing,
  onShape,
  onUndo,
  onClose,
}: {
  editing: Editing
  onShape: (s: Draft['shape']) => void
  onUndo: () => void
  onClose: () => void
}) {
  const d = editing.draft
  const hint =
    d.shape === 'circle'
      ? d.points.length
        ? 'Drag the centre to move it, the edge to resize'
        : 'Click the map to place the centre'
      : d.closed
        ? 'Drag a corner · click a dot to add one'
        : d.points.length < 3
          ? 'Click the map to add corners'
          : 'Add more corners, or click the first one to finish'
  return (
    <div
      role="toolbar"
      aria-label="Drawing"
      className={cn(
        'absolute top-3 left-3 z-10 flex max-w-[calc(100%-70px)] md:max-w-[calc(100%-430px)] flex-wrap items-center gap-2 rounded-xl py-1 pr-1 pl-3',
        FLOAT,
      )}
    >
      <span className="text-[13px] text-muted-foreground">Shape</span>
      <ToggleGroup
        type="single"
        variant="segment"
        aria-label="Shape"
        value={d.shape}
        onValueChange={(v) => {
          if (v) onShape(v as Draft['shape'])
        }}
      >
        <ToggleGroupItem value="polygon">Polygon</ToggleGroupItem>
        <ToggleGroupItem value="circle">Circle</ToggleGroupItem>
      </ToggleGroup>
      <button
        type="button"
        aria-label="Undo"
        disabled={!editing.history.length}
        onClick={onUndo}
        className="flex size-8 cursor-pointer items-center justify-center rounded-full hover:bg-muted disabled:cursor-default disabled:opacity-40"
      >
        <Undo2Icon className="size-4" aria-hidden="true" />
      </button>
      <span className="pr-2 text-[13px] text-muted-foreground">{hint}</span>
      {d.shape === 'polygon' && !d.closed && d.points.length >= 3 ? (
        <Button size="sm" onClick={onClose}>
          Finish shape
        </Button>
      ) : null}
    </div>
  )
}

function GeofenceForm({
  slug,
  editing: e,
  onChange,
  types,
  fence,
  units,
  onDone,
}: {
  slug: string
  editing: Editing
  onChange: (f: (e: Editing | null) => Editing | null) => void
  types: MapType[]
  fence: Geofence | null
  units: MapSettings['units']
  onDone: (name: string | null) => void
}) {
  const confirm = useConfirm()
  const d = e.draft
  const ready = d.shape === 'circle' ? d.points.length === 1 && d.radius_m >= 10 : d.closed && d.points.length >= 3
  const area = d.shape === 'circle' ? Math.PI * d.radius_m ** 2 : d.closed ? ringArea(d.points) : 0
  const set = (patch: Partial<Editing>) => onChange((x) => (x ? { ...x, ...patch } : x))
  const watched = types.find((t) => t.slug === e.device_type)

  const body: GeofenceInput = {
    title: e.title.trim(),
    shape: d.shape,
    points: d.points,
    radius_m: d.shape === 'circle' ? d.radius_m : undefined,
    device_type: e.device_type || undefined,
    dwell_secs: e.dwell_secs,
  }
  const save = useMutation({
    mutationFn: (b: GeofenceInput) => (e.name ? api.putGeofence(slug, e.name, b) : api.createGeofence(slug, b)),
    onSuccess: (f) => onDone(f.name),
    meta: { success: e.name ? 'Geofence saved' : 'Geofence added' },
  })
  const remove = useMutation({
    mutationFn: () => api.deleteGeofence(slug, e.name as string),
    onSuccess: () => onDone(null),
    meta: { success: 'Geofence deleted' },
  })

  return (
    <section
      aria-labelledby="fence-form"
      className={cn(
        'mt-3 flex flex-col overflow-hidden rounded-xl md:absolute md:top-3 md:right-14 md:bottom-8 md:z-20 md:mt-0 md:w-[350px]',
        FLOAT,
      )}
    >
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-4 p-[18px] pb-4">
          <div className="flex items-baseline justify-between gap-2">
            <h2 id="fence-form" className="m-0 text-[16px] font-medium text-heading">
              {e.name ? 'Geofence' : 'New geofence'}
            </h2>
            <span className="text-[13px] text-muted-foreground">
              {d.shape === 'circle'
                ? d.points.length
                  ? `Radius ${formatDistance(d.radius_m, units)} · ${formatArea(area, units)}`
                  : 'No centre yet'
                : `${plural(d.points.length, 'corner')}${area ? ` · ${formatArea(area, units)}` : ''}`}
            </span>
          </div>
          <Field label="Name" htmlFor="fence-title">
            <Input id="fence-title" value={e.title} maxLength={80} placeholder="North depot" onChange={(ev) => set({ title: ev.target.value })} />
          </Field>
          <Field
            label="Watches"
            htmlFor="fence-type"
            hint={watched?.source === 'set' ? 'These devices are placed by hand, so they only cross when someone moves them.' : undefined}
          >
            <Select
              id="fence-type"
              value={e.device_type}
              onValueChange={(v) => set({ device_type: v })}
              options={[
                { value: '', label: 'Every type with a position' },
                ...types
                  .filter((t) => t.source !== 'none' || t.slug === e.device_type)
                  .map((t) => ({ value: t.slug, label: `${t.name} · ${plural(t.placed, 'device')}` })),
              ]}
            />
          </Field>
          <Field label="A crossing counts after" htmlFor="fence-dwell" hint="So one position that jumps over the edge doesn’t count.">
            <Select
              id="fence-dwell"
              value={String(e.dwell_secs)}
              onValueChange={(v) => set({ dwell_secs: Number(v) })}
              options={DWELL.map((s) => ({ value: String(s), label: s ? `${secs(s)} on the new side` : 'Straight away' }))}
            />
          </Field>
          {e.name ? (
            <div className="flex flex-col gap-1.5">
              <span className="text-[13px] font-medium text-heading">Rules that use it</span>
              {fence?.rules.map((r) => (
                <Link
                  key={r.name}
                  to={paths.rule(slug, r.name)}
                  className="flex justify-between rounded-[12px] bg-muted px-3 py-2 text-[14px] no-underline"
                >
                  <span className="truncate">{r.name}</span>
                  <span className="text-muted-foreground">{ruleWhen(r)}</span>
                </Link>
              ))}
              <Link
                to={`${paths.rules(slug)}?new=1&geofence=${encodeURIComponent(e.name)}`}
                className="px-0.5 text-[13px] text-muted-foreground no-underline hover:text-heading"
              >
                + New rule for this geofence
              </Link>
            </div>
          ) : (
            <p className="m-0 text-[13px] text-muted-foreground">
              Once it’s saved, rules can act when devices arrive, leave, or stay longer than a set time.
            </p>
          )}
          {/* A refusal stays only while the geofence is as it was sent. */}
          {save.error && JSON.stringify(save.variables) === JSON.stringify(body) ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
        </div>
      </ScrollArea>
      <div className="flex shrink-0 items-center justify-between gap-2 border-t border-divider px-[18px] py-3">
        {e.name ? (
          <Button
            variant="ghost"
            className="text-destructive"
            disabled={remove.isPending}
            onClick={() =>
              void confirm({
                title: `Delete ${e.title}?`,
                description: fence?.rules.length
                  ? 'Rules still use it. Delete those rules or point them at another geofence first.'
                  : 'Its crossings are deleted with it.',
                confirmLabel: 'Delete geofence',
                destructive: true,
                onConfirm: () => remove.mutateAsync(),
              })
            }
          >
            Delete
          </Button>
        ) : (
          <span />
        )}
        <span className="flex gap-2">
          <Button variant="secondary" onClick={() => onDone(null)}>
            Cancel
          </Button>
          <Button disabled={!ready || !e.title.trim() || save.isPending} onClick={() => save.mutate(body)}>
            {e.name ? 'Save geofence' : 'Add geofence'}
          </Button>
        </span>
      </div>
    </section>
  )
}

/** No device has a position yet: say how each type can get one. */
function Empty({ slug, types }: { slug: string; types: MapType[] }) {
  const qc = useQueryClient()
  const set = useMutation({
    mutationFn: ({ kind, body }: { kind: string; body: Parameters<typeof api.setTypePosition>[2] }) => api.setTypePosition(slug, kind, body),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['projects', slug, 'map'] }),
    meta: { success: 'Saved' },
  })
  const base = { keep_days: 30, min_move_m: 25 }
  return (
    <section
      aria-labelledby="map-empty"
      className={cn(
        'absolute top-1/2 left-1/2 z-10 flex w-[min(560px,calc(100%-24px))] -translate-x-1/2 -translate-y-1/2 flex-col gap-3 rounded-xl p-5',
        FLOAT,
      )}
    >
      <div>
        <h2 id="map-empty" className="m-0 text-[16px] font-medium text-heading">
          No device has a position yet
        </h2>
        <p className="m-0 mt-1 text-[14px] text-muted-foreground">
          Devices that move report theirs in telemetry. Those that stay put get one set by hand.
        </p>
      </div>
      {types.length ? (
        <div className="flex flex-col">
          {types.map((t) => (
            <div key={t.slug} className="flex flex-wrap items-center gap-3 border-t border-divider py-3">
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="font-medium text-heading">
                  {t.name} <span className="font-normal text-muted-foreground">· {plural(t.devices, 'device')}</span>
                </span>
                <span className="text-[13.5px] text-muted-foreground">
                  {t.source === 'reported' ? (
                    'Waiting for their first position.'
                  ) : t.source === 'set' ? (
                    <>
                      Set by hand: place each one on its <Link to={paths.devices(slug)}>device’s page</Link>.
                    </>
                  ) : t.suggested ? (
                    <>
                      Their telemetry has <span className="font-mono">{t.suggested[0]}</span> and <span className="font-mono">{t.suggested[1]}</span>.
                    </>
                  ) : (
                    'No position in their telemetry. If they stay put, place them by hand.'
                  )}
                </span>
              </span>
              {t.source === 'none' ? (
                <span className="flex gap-2">
                  {t.suggested ? (
                    <Button
                      size="sm"
                      disabled={set.isPending}
                      onClick={() =>
                        set.mutate({ kind: t.slug, body: { source: 'reported', lat: t.suggested?.[0], lon: t.suggested?.[1], ...base } })
                      }
                    >
                      Use these fields
                    </Button>
                  ) : null}
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={set.isPending}
                    onClick={() => set.mutate({ kind: t.slug, body: { source: 'set', ...base } })}
                  >
                    Set by hand
                  </Button>
                </span>
              ) : (
                <Link to={paths.type(slug, t.slug)} className="text-[13.5px]">
                  Change
                </Link>
              )}
            </div>
          ))}
        </div>
      ) : (
        <p className="m-0 text-[14px] text-muted-foreground">
          This project has no device types yet. <Link to={paths.types(slug)}>Add one</Link>, then its devices can go on the map.
        </p>
      )}
      {set.error ? <Alert tone="danger">{errorMessage(set.error)}</Alert> : null}
    </section>
  )
}

function Legend({ devices, updated }: { devices: MapDevice[]; updated?: number }) {
  const count = (st: ReturnType<typeof statusOf>) => devices.filter((d) => statusOf(d) === st).length
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[12.5px] text-muted-foreground">
      {(['online', 'alerting', 'offline'] as const).map((st) =>
        count(st) ? (
          <span key={st} className="flex items-center gap-1.5">
            <Dot colour={DOTS[st]} />
            {STATUS_LABEL[st]} {count(st)}
          </span>
        ) : null,
      )}
      {updated ? (
        <span className="text-faint">
          <UpdatedAgo at={updated} />
        </span>
      ) : null}
    </div>
  )
}
