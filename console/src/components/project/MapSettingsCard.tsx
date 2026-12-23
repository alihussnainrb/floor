import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { LoadError } from '@/components/layout/LoadError'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { RadioGroup, RadioGroupItem } from '@/components/ui/radio-group'
import { Skeleton } from '@/components/ui/skeleton'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { api, errorMessage, type MapSettings } from '@/lib/api'
import { paths } from '@/lib/paths'

/** Numbers typed into the start view, kept as text while they're typed. */
interface ViewText {
  lat: string
  lon: string
  zoom: string
}

function viewOf(t: ViewText) {
  const lat = Number(t.lat)
  const lon = Number(t.lon)
  const zoom = Number(t.zoom)
  if (!t.lat.trim() || !t.lon.trim() || !t.zoom.trim()) return null
  if (!(Math.abs(lat) <= 90 && Math.abs(lon) <= 180 && zoom >= 0 && zoom <= 22)) return null
  return { lat, lon, zoom }
}

/** The project's settings page: what every map in this project draws on. */
export function MapSettingsCard({ slug }: { slug: string }) {
  const qc = useQueryClient()
  const key = ['projects', slug, 'map', 'settings']
  const q = useQuery({ queryKey: key, queryFn: () => api.mapSettings(slug) })
  // A change not saved yet; none shows what's saved.
  const [draft, setDraft] = useState<MapSettings | null>(null)
  const [view, setView] = useState<ViewText | null>(null)
  const save = useMutation({
    mutationFn: (body: MapSettings) => api.setMapSettings(slug, body),
    onSuccess: (d) => {
      qc.setQueryData(key, d)
      void qc.invalidateQueries({ queryKey: ['projects', slug, 'map'], exact: true })
      setDraft(null)
      setView(null)
    },
    meta: { success: 'Saved' },
  })

  const saved = q.data
  const v = draft ?? saved
  const viewText: ViewText | null =
    view ?? (v?.start_view ? { lat: String(v.start_view.lat), lon: String(v.start_view.lon), zoom: String(v.start_view.zoom) } : null)
  const fixedView = viewText != null
  const next: MapSettings | null = v
    ? {
        ...v,
        style_url: v.basemap === 'style' ? v.style_url?.trim() || undefined : undefined,
        style_key: v.basemap === 'style' ? v.style_key?.trim() || undefined : undefined,
        start_view: viewText ? (viewOf(viewText) ?? undefined) : undefined,
      }
    : null
  const urlOk = !next || next.basemap !== 'style' || (!!next.style_url && /^https:\/\//.test(next.style_url) && next.style_url.length <= 500)
  const viewOk = !viewText || viewOf(viewText) != null
  const dirty =
    !!next &&
    !!saved &&
    JSON.stringify(next) !==
      JSON.stringify({
        ...saved,
        style_url: saved.style_url ?? undefined,
        style_key: saved.style_key ?? undefined,
        start_view: saved.start_view ?? undefined,
      })
  const set = (patch: Partial<MapSettings>) => v && setDraft({ ...v, ...patch })

  return (
    <Card aria-labelledby="ps-map">
      <CardHeader>
        <CardTitle id="ps-map">Map</CardTitle>
        {dirty ? (
          <Button size="sm" disabled={!urlOk || !viewOk || save.isPending} onClick={() => next && save.mutate(next)}>
            {save.isPending ? 'Saving…' : 'Save'}
          </Button>
        ) : (
          <span className="text-[13px] text-muted-foreground">
            What <Link to={paths.map(slug)}>Fleet › Map</Link> and the device pages draw on
          </span>
        )}
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {q.isLoadingError ? <LoadError error={q.error} what="the map's settings" className="p-0" /> : null}
        {!v ? (
          q.isLoadingError ? null : (
            <Skeleton className="h-3.5 w-60" />
          )
        ) : (
          <>
            <RadioGroup
              aria-label="Basemap"
              value={v.basemap}
              onValueChange={(b) => set({ basemap: b as MapSettings['basemap'] })}
              className="gap-2.5"
            >
              <ChoiceCard
                id="basemap-openfreemap"
                value="openfreemap"
                title="OpenFreeMap"
                description="Free and needs no key. Light and dark. Tiles come from openfreemap.org."
                badge={<Badge tone="neutral">Default</Badge>}
              />
              <ChoiceCard
                id="basemap-style"
                value="style"
                title="A map provider’s style"
                description="Bring a MapLibre style URL and a key from a provider you pay."
              >
                {v.basemap === 'style' ? (
                  <div className="flex flex-col gap-3 px-[18px] pb-4 pl-12">
                    <Field
                      label="Style URL"
                      htmlFor="map-style"
                      hint={
                        <>
                          Any MapLibre style: MapTiler, Stadia, Mapbox, your own. <span className="font-mono">{'{key}'}</span> in it is replaced by
                          the key below.
                        </>
                      }
                      error={v.style_url && !urlOk ? 'Starts with https://, up to 500 characters.' : null}
                    >
                      <Input
                        id="map-style"
                        className="font-mono"
                        value={v.style_url ?? ''}
                        placeholder="https://api.maptiler.com/maps/streets-v2/style.json?key={key}"
                        onChange={(e) => set({ style_url: e.target.value })}
                      />
                    </Field>
                    <Field
                      label="Key"
                      htmlFor="map-key"
                      hint="Every visitor’s browser sees it, so restrict it to your console’s and apps’ addresses at the provider."
                    >
                      <Input
                        id="map-key"
                        className="font-mono"
                        value={v.style_key ?? ''}
                        maxLength={200}
                        autoComplete="off"
                        spellCheck={false}
                        onChange={(e) => set({ style_key: e.target.value })}
                      />
                    </Field>
                  </div>
                ) : null}
              </ChoiceCard>
            </RadioGroup>

            <div className="flex flex-col gap-2 border-t border-divider pt-4">
              <span className="text-[14px] font-medium text-heading">Opens on</span>
              <ToggleGroup
                type="single"
                variant="segment"
                aria-label="Opens on"
                className="max-w-[380px]"
                value={fixedView ? 'saved' : 'fit'}
                onValueChange={(v) => {
                  if (v === 'fit') {
                    setView(null)
                    set({ start_view: undefined })
                  } else if (v === 'saved') {
                    setView(viewText ?? { lat: '', lon: '', zoom: '12' })
                  }
                }}
              >
                <ToggleGroupItem value="fit">All devices</ToggleGroupItem>
                <ToggleGroupItem value="saved">A set view</ToggleGroupItem>
              </ToggleGroup>
              {fixedView && viewText ? (
                <div className="flex flex-wrap gap-3">
                  <Field label="Latitude" htmlFor="map-lat" className="flex-[1_1_150px]">
                    <Input
                      id="map-lat"
                      className="font-mono"
                      inputMode="decimal"
                      value={viewText.lat}
                      onChange={(e) => setView({ ...viewText, lat: e.target.value })}
                    />
                  </Field>
                  <Field label="Longitude" htmlFor="map-lon" className="flex-[1_1_150px]">
                    <Input
                      id="map-lon"
                      className="font-mono"
                      inputMode="decimal"
                      value={viewText.lon}
                      onChange={(e) => setView({ ...viewText, lon: e.target.value })}
                    />
                  </Field>
                  <Field label="Zoom" htmlFor="map-zoom" hint="0 is the world, 15 a few streets." className="flex-[1_1_120px]">
                    <Input
                      id="map-zoom"
                      className="font-mono"
                      inputMode="decimal"
                      value={viewText.zoom}
                      onChange={(e) => setView({ ...viewText, zoom: e.target.value })}
                    />
                  </Field>
                </div>
              ) : null}
            </div>

            <div className="flex flex-wrap gap-4 border-t border-divider pt-4">
              <div className="flex max-w-[360px] flex-[1_1_240px] flex-col gap-1.5">
                <span className="text-[14px] font-medium text-heading">Style</span>
                <ToggleGroup
                  type="single"
                  variant="segment"
                  aria-label="Style"
                  value={v.theme}
                  onValueChange={(v) => {
                    if (v) set({ theme: v as MapSettings['theme'] })
                  }}
                >
                  <ToggleGroupItem value="light">Light</ToggleGroupItem>
                  <ToggleGroupItem value="dark">Dark</ToggleGroupItem>
                  <ToggleGroupItem value="auto">Like the console</ToggleGroupItem>
                </ToggleGroup>
              </div>
              <div className="flex max-w-[280px] flex-[1_1_200px] flex-col gap-1.5">
                <span className="text-[14px] font-medium text-heading">Distances in</span>
                <ToggleGroup
                  type="single"
                  variant="segment"
                  aria-label="Distances in"
                  value={v.units}
                  onValueChange={(v) => {
                    if (v) set({ units: v as MapSettings['units'] })
                  }}
                >
                  <ToggleGroupItem value="km">Kilometres</ToggleGroupItem>
                  <ToggleGroupItem value="mi">Miles</ToggleGroupItem>
                </ToggleGroup>
              </div>
            </div>
            {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
          </>
        )}
      </CardContent>
    </Card>
  )
}

/** One choice of a shadcn RadioGroup as a card: the label holds the radio, what goes with it sits under. */
function ChoiceCard({
  id,
  value,
  title,
  description,
  badge,
  children,
}: {
  id: string
  value: string
  title: string
  description: string
  badge?: React.ReactNode
  children?: React.ReactNode
}) {
  return (
    <div className="rounded-xl border border-border bg-inner has-[[data-slot=radio][data-checked]]:border-primary has-[[data-slot=radio][data-checked]]:bg-card">
      <Label htmlFor={id} className="cursor-pointer items-start gap-3 px-[18px] py-4 leading-normal font-normal">
        <RadioGroupItem value={value} id={id} className="mt-0.5" />
        <span className="flex flex-col gap-0.5">
          <span className="flex items-center gap-2 font-medium text-heading">
            {title}
            {badge}
          </span>
          <span className="text-muted-foreground">{description}</span>
        </span>
      </Label>
      {children}
    </div>
  )
}
