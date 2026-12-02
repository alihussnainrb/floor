import { XIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import { Link } from 'react-router'

import { Dialog, DialogTitle, SheetContent } from '@/components/ui/dialog'
import { useMediaQuery } from '@/lib/media'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { MapView, type LiveState } from '@/components/maps/MapView'
import { layersFor } from '@/components/maps/scope'
import { firstPosition, Pie, statusLook } from '@/components/maps/shared'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { currentToken, errorMessage, mapsApi, type MapFeature, type MapLayer } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDeleteMapThing, useMapLayers, useMapOwners, useMapsStatus, useMapThing } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'
import { useQuery } from '@tanstack/react-query'

const SECTION = 'text-[13px] font-medium tracking-[0.04em] text-muted-foreground'

function LivePill({ state, perMinute, listeners }: { state: LiveState; perMinute: number; listeners: number }) {
  if (state !== 'live')
    return <Badge tone="warning">{state === 'connecting' ? 'Connecting…' : 'Reconnecting…'}</Badge>
  return (
    <Badge tone="success">
      <span aria-hidden="true" className="size-2 rounded-full bg-[#17B26A]" />
      Live · {listeners} {listeners === 1 ? 'map' : 'maps'} following
      {perMinute ? ` · ${perMinute} changes a minute` : ''}
    </Badge>
  )
}

function Search({ layers, onFound }: { layers?: string; onFound: (f: MapFeature) => void }) {
  const [q, setQ] = useState('')
  const term = q.trim()
  const found = useQuery({
    queryKey: ['maps', 'search', term, layers ?? ''],
    // `layers` is set on a project's map: '' then means it has none to search.
    queryFn: () => (layers === '' ? Promise.resolve([]) : mapsApi.features({ q: term, layers, limit: 8 })),
    enabled: term.length >= 2,
  })
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor="map-search" className={SECTION}>
        FIND A THING
      </label>
      <Input
        id="map-search"
        type="search"
        placeholder="Zero Point, J-17, Faizabad…"
        value={q}
        onChange={(e) => setQ(e.target.value)}
      />
      {term.length >= 2 ? (
        <ul className="m-0 flex list-none flex-col p-0 text-[14px]">
          {found.data?.length ? (
            found.data.map((f) => (
              <li key={f.id}>
                <button
                  type="button"
                  onClick={() => onFound(f)}
                  className="flex min-h-11 w-full cursor-pointer flex-col items-start rounded-md border-0 bg-transparent px-2 py-1.5 text-left font-[inherit] hover:bg-muted"
                >
                  <span className="font-medium text-heading">{f.properties.name || f.properties.id}</span>
                  <span className="font-mono text-xs text-muted-foreground">{f.id}</span>
                </button>
              </li>
            ))
          ) : (
            <li className="px-2 py-1.5 text-muted-foreground">{found.isPending ? 'Looking…' : 'Nothing by that name.'}</li>
          )}
        </ul>
      ) : null}
    </div>
  )
}

function ThingPanel({ fid, layers, onClose }: { fid: string; layers: MapLayer[]; onClose: () => void }) {
  const thing = useMapThing(fid)
  const owners = useMapOwners()
  const remove = useDeleteMapThing()
  const [confirm, setConfirm] = useState(false)
  const f = thing.data?.feature
  const layer = layers.find((l) => l.id === f?.properties.layer)
  const project = owners.data?.find((o) => o.id === layer?.owner)?.project
  const look = statusLook(layer, f?.properties.status ?? '')
  const live = f?.properties.live
  const phases = Number(f?.properties.properties.phases ?? 0)
  const at = f ? firstPosition(f.geometry.coordinates) : null
  const platform = layer?.owner === 'maps'

  return (
    <Card aria-label={f?.properties.name || fid} className="flex flex-col gap-3.5 p-[18px]">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h2 className="m-0 text-lg font-medium text-heading">{f?.properties.name || f?.properties.id || '…'}</h2>
          <div className="font-mono text-xs break-all text-muted-foreground">{fid}</div>
        </div>
        <Button variant="ghost" size="icon" aria-label="Close" onClick={onClose}>
          <XIcon className="size-4" />
        </Button>
      </div>
      {thing.error ? <p className="m-0 text-destructive">{errorMessage(thing.error)}</p> : null}
      {f ? (
        <>
          <div className="flex flex-wrap gap-1.5">
            <span
              className="inline-flex items-center gap-1.5 rounded-full border border-border px-2.5 py-0.5 text-[13px] font-medium text-heading"
            >
              <span aria-hidden="true" className="size-2 rounded-full" style={{ background: look.colour }} />
              {look.word}
            </span>
            <Badge tone="info">
              {layer?.owner_name ?? layer?.owner}
              {project ? ` · ${project}` : ''}
            </Badge>
          </div>
          {f.properties.status_detail ? <p className="m-0 text-[14px] text-subtle">{f.properties.status_detail}</p> : null}
          {live ? (
            <div className="rounded-lg bg-muted p-3">
              <div className={SECTION}>SHOWING NOW</div>
              <div className="mt-1.5 flex items-center gap-2.5">
                {phases > 0 ? <Pie n={phases} slice={live.slice} aspect={live.aspect} /> : null}
                <div className="font-medium text-heading">
                  {live.aspect === 'grey' || !live.aspect
                    ? 'Dark'
                    : phases > 0 && live.slice !== undefined && live.slice >= 0
                      ? `Phase ${live.slice + 1} of ${phases} ${live.aspect}`
                      : live.slice === -1
                        ? `Every phase ${live.aspect}`
                        : `Showing ${live.aspect}`}
                </div>
              </div>
            </div>
          ) : null}
          <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 text-[14px]">
            {f.properties.kind ? (
              <>
                <dt className="text-muted-foreground">Kind</dt>
                <dd className="m-0 text-heading">{f.properties.kind.replaceAll('_', ' ')}</dd>
              </>
            ) : null}
            {Object.entries(f.properties.properties)
              .filter(([, v]) => typeof v !== 'object' || v === null)
              .slice(0, 8)
              .map(([k, v]) => (
                <div key={k} className="contents">
                  <dt className="text-muted-foreground">{k.replaceAll('_', ' ')}</dt>
                  <dd className="m-0 break-all text-heading">{String(v)}</dd>
                </div>
              ))}
            {at ? (
              <>
                <dt className="text-muted-foreground">Where</dt>
                <dd className="m-0 font-mono text-heading">
                  {at[1].toFixed(5)}, {at[0].toFixed(5)}
                </dd>
              </>
            ) : null}
          </dl>
          {thing.data?.history.length ? (
            <div>
              <div className={`${SECTION} pb-1.5`}>HISTORY</div>
              <ol className="m-0 flex list-none flex-col gap-2 p-0 text-[14px]">
                {thing.data.history.map((h, i) => (
                  <li key={i} className="flex justify-between gap-2">
                    <span className="text-heading">{h.text}</span>
                    <span className="shrink-0 text-muted-foreground">{formatWhen(h.at)}</span>
                  </li>
                ))}
              </ol>
            </div>
          ) : null}
          {platform ? (
            <>
              <Button variant="danger-outline" className="self-start" onClick={() => setConfirm(true)}>
                Remove from the map
              </Button>
              <ConfirmDialog
                open={confirm}
                onOpenChange={setConfirm}
                title={`Remove ${f.properties.name || f.properties.id}?`}
                description="It leaves the platform's layer now. Seeding again from the map data brings back junctions OpenStreetMap still has."
                confirmLabel="Remove"
                onConfirm={async () => {
                  await remove.mutateAsync({ layer: f.properties.layer, id: f.properties.id })
                  onClose()
                }}
              />
            </>
          ) : (
            <p className="m-0 text-[13px] text-muted-foreground">
              The server key of {layer?.owner_name ?? 'its product'} changes this thing. Operators change only the
              platform's own layers, such as the signalised junctions.
            </p>
          )}
        </>
      ) : thing.isPending ? (
        <p className="m-0 text-muted-foreground">Loading…</p>
      ) : null}
    </Card>
  )
}

export function MapLiveTab() {
  const slug = useProjectSlug()
  const status = useMapsStatus()
  const layers = useMapLayers()
  const owners = useMapOwners()
  const token = currentToken()
  const [hidden, setHidden] = useState<Set<string>>(() => new Set())
  const [selected, setSelected] = useState<string | null>(null)
  const wide = useMediaQuery('(min-width: 900px)')
  const [focus, setFocus] = useState<{ lng: number; lat: number; zoom?: number; key: number } | null>(null)
  const [view, setView] = useState<{ zoom: number; center: [number, number] } | null>(null)
  // On a project's map: its own layers and the ones shared with it. The rest stay hidden.
  const ready = !!layers.data && (!slug || !!owners.data)
  const shown = useMemo(
    () => (ready && layers.data ? layersFor(layers.data, owners.data, slug) : []),
    [ready, layers.data, owners.data, slug],
  )
  const shownLayers = useMemo(() => shown.map((s) => s.layer), [shown])
  const scope = slug ? shownLayers.map((l) => l.id).join(',') : undefined
  const outside = useMemo(() => {
    const ids = new Set(shownLayers.map((l) => l.id))
    return (layers.data ?? []).filter((l) => !ids.has(l.id)).map((l) => l.id)
  }, [layers.data, shownLayers])
  const hiddenOnMap = useMemo(() => (outside.length ? new Set([...hidden, ...outside]) : hidden), [hidden, outside])
  // Where the things are: the map opens on them rather than the whole map data area.
  const placed = useQuery({
    queryKey: ['maps', 'extent', scope ?? ''],
    queryFn: () => (scope === '' ? Promise.resolve([]) : mapsApi.features({ layers: scope, limit: 5000 })),
    staleTime: 5 * 60_000,
    enabled: ready,
  })
  const [live, setLive] = useState<{ state: LiveState; perMinute: number }>({ state: 'connecting', perMinute: 0 })
  const [basemap, setBasemap] = useState<{ ok: boolean; why?: string } | null>(null)
  const data = status.data?.data
  const bbox = useMemo(() => {
    const things = placed.data ?? []
    // A product's things first (on a project's map, its own); the platform's signals can cover a
    // whole country.
    const mine = new Set(shown.filter((s) => s.own).map((s) => s.layer.id))
    const own = things.filter((f) =>
      slug ? mine.has(f.properties.layer) : !f.properties.layer.startsWith('maps.'),
    )
    const at = (own.length ? own : things)
      .map((f) => firstPosition(f.geometry.coordinates))
      .filter((p): p is [number, number] => !!p)
    if (at.length) {
      const pad = 0.004
      return [
        Math.min(...at.map((p) => p[0])) - pad,
        Math.min(...at.map((p) => p[1])) - pad,
        Math.max(...at.map((p) => p[0])) + pad,
        Math.max(...at.map((p) => p[1])) + pad,
      ] as [number, number, number, number]
    }
    return data?.ok ? data.area.bbox : undefined
  }, [placed.data, data, shown, slug])

  const error = status.error ?? layers.error ?? (slug ? owners.error : null)
  if (error) return <p className="m-0 text-destructive">{errorMessage(error)}</p>
  if (!status.data || !layers.data || !ready || !token || placed.isPending)
    return <p className="m-0 text-muted-foreground">Loading the map…</p>

  const toggle = (id: string) =>
    setHidden((h) => {
      const next = new Set(h)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-end gap-2 text-[14px] text-subtle">
        {data?.ok ? (
          <span>
            Map data <span className="font-mono text-heading">{data.version || 'unnamed'}</span>
          </span>
        ) : null}
        <LivePill state={live.state} perMinute={live.perMinute} listeners={status.data.live_listeners} />
      </div>
      {basemap && !basemap.ok ? (
        <div role="status" className="rounded-[10px] border border-warning-border bg-warning-bg px-4 py-3 text-[14px] text-warning-ink">
          No basemap: {basemap.why}. Things are drawn on a plain ground until map data is on the server (
          <Link to={paths.maps}>Maps</Link>).
        </div>
      ) : null}
      <div className="flex flex-wrap items-stretch gap-4">
        <Card aria-label="Layers on the map" className="flex max-w-[300px] flex-[1_1_240px] flex-col gap-1 p-4">
          <Search
            layers={scope}
            onFound={(f) => {
              const at = firstPosition(f.geometry.coordinates)
              if (at) setFocus({ lng: at[0], lat: at[1], key: Date.now() })
              setSelected(f.id)
            }}
          />
          <div className={`${SECTION} pt-3 pb-1`}>LAYERS</div>
          {slug && shown.length === 0 ? (
            <p className="m-0 px-2 text-[14px] text-subtle">
              No layers yet. The project's server key makes them, and other products can share theirs.
            </p>
          ) : null}
          {shown.map(({ layer: l, own }) => (
            <label
              key={l.id}
              htmlFor={`layer-${l.id}`}
              className="flex min-h-11 cursor-pointer items-center gap-2.5 rounded-lg px-2 py-1.5 hover:bg-muted"
            >
              <Checkbox id={`layer-${l.id}`} checked={!hidden.has(l.id)} onCheckedChange={() => toggle(l.id)} />
              <span className="min-w-0 flex-1">
                <span className="block font-medium text-heading">{l.name}</span>
                <span className="block font-mono text-xs text-muted-foreground">{l.id}</span>
                {!own ? <span className="block text-[13px] text-muted-foreground">Shared by {l.owner_name}</span> : null}
              </span>
              <span className="text-[13px] text-subtle">{l.things.toLocaleString('en-US')}</span>
            </label>
          ))}
          {!slug ? (
            <p className="m-0 pt-3 text-[13px] text-muted-foreground">
              Signalised junctions show only here: a product's map draws the ones it runs through its own layer.
            </p>
          ) : null}
        </Card>

        <section
          aria-label="Map"
          // At most 70% of a phone's screen, so a finger can still scroll the page past it.
          className="relative min-h-[min(620px,70vh)] min-w-0 flex-[999_1_420px] overflow-hidden rounded-xl border border-border bg-[#EEF1EC]"
        >
          <MapView
            base={status.data.public_url}
            token={token}
            layers={shownLayers}
            hidden={hiddenOnMap}
            bbox={bbox}
            focus={focus}
            onSelect={setSelected}
            onLive={(state, perMinute) => setLive({ state, perMinute })}
            onBasemap={(ok, why) => setBasemap({ ok, why })}
            onView={(zoom, center) => setView({ zoom, center })}
          />
          {(() => {
            const away = view
              ? shownLayers.filter((l) => !hidden.has(l.id) && l.things > 0 && view.zoom < l.style.minzoom)
              : []
            if (!view || !away.length) return null
            const from = Math.max(...away.map((l) => l.style.minzoom))
            const names = away.map((l) => l.name)
            const list = names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names[0]
            return (
              <div
                role="status"
                className="absolute top-3 left-3 flex flex-wrap items-center gap-3 rounded-lg border border-border bg-white px-3 py-2 text-[14px] text-heading shadow-sm"
              >
                {list} {away.length > 1 ? 'show' : 'shows'} from zoom {from}.
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => setFocus({ lng: view.center[0], lat: view.center[1], zoom: from + 0.5, key: Date.now() })}
                >
                  Zoom in
                </Button>
              </div>
            )
          })()}
        </section>

        {selected && wide ? (
          <div className="max-w-[340px] min-w-0 flex-[1_1_280px]">
            <ThingPanel fid={selected} layers={layers.data} onClose={() => setSelected(null)} />
          </div>
        ) : null}
        {/* On a phone the thing opens in a sheet over the map, not below everything. */}
        {!wide ? (
          <Dialog open={!!selected} onOpenChange={(o) => (o ? null : setSelected(null))}>
            <SheetContent side="bottom" aria-describedby={undefined}>
              <DialogTitle className="sr-only">Thing</DialogTitle>
              {selected ? (
                <ThingPanel fid={selected} layers={layers.data} onClose={() => setSelected(null)} />
              ) : null}
            </SheetContent>
          </Dialog>
        ) : null}
      </div>
    </div>
  )
}
