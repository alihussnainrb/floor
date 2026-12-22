import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { lazy, Suspense, useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { LoadError } from '@/components/layout/LoadError'
import { formatLatLon, parseLatLon, styleUrl } from '@/components/map/geo'
import { Alert } from '@/components/ui/alert'
import { Button, buttonVariants } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { RadioGroup, RadioGroupItem } from '@/components/ui/radio-group'
import { Select } from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { api, type Device, errorMessage, type PositionSource, type TelemetryField, type TypePosition } from '@/lib/api'
import { paths } from '@/lib/paths'
import { cn, formatDuration, secondsSince } from '@/lib/utils'

// MapLibre loads only when a dialog with a map opens.
const PinMap = lazy(() => import('@/components/map/PinMap'))

const KEEP_DAYS = [7, 14, 30, 60, 90, 180, 365]
const MIN_MOVE = [0, 10, 25, 50, 100, 250, 500]

function ago(iso: string) {
  const s = secondsSince(iso)
  return s < 5 ? 'just now' : `${formatDuration(s)} ago`
}

/** On a device type's page: where its devices' positions come from, and how long trails are kept. */
export function TypePositionCard({ slug, kind, fields }: { slug: string; kind: string; fields: TelemetryField[] }) {
  const qc = useQueryClient()
  const key = ['projects', slug, 'device-types', kind, 'position']
  const q = useQuery({ queryKey: key, queryFn: () => api.typePosition(slug, kind) })
  // A change not saved yet; none shows what's saved (or suggested).
  const [draft, setDraft] = useState<TypePosition | null>(null)
  const save = useMutation({
    mutationFn: (body: TypePosition) => api.setTypePosition(slug, kind, body),
    onSuccess: (d) => {
      qc.setQueryData(key, d)
      setDraft(null)
      void qc.invalidateQueries({ queryKey: ['projects', slug, 'map'] })
    },
    meta: { success: 'Saved' },
  })

  const d = q.data
  const v = draft ?? d?.position ?? null
  const dirty = !!v && !!d && (!d.saved || JSON.stringify(v) !== JSON.stringify(d.position))
  const numeric = fields.filter((f) => f.type === 'float' || f.type === 'int')
  const fieldOptions = (optional: boolean) => [
    ...(optional ? [{ value: '', label: 'None' }] : []),
    ...numeric.map((f) => ({ value: f.name, label: f.unit ? `${f.name} · ${f.unit}` : f.name })),
  ]
  const ready = !v || v.source !== 'reported' || (!!v.lat && !!v.lon)
  const rows: { label: string; key: 'lat' | 'lon' | 'accuracy' | 'heading' | 'speed'; unit: string; optional: boolean }[] = [
    { label: 'Latitude', key: 'lat', unit: 'degrees', optional: false },
    { label: 'Longitude', key: 'lon', unit: 'degrees', optional: false },
    { label: 'Accuracy', key: 'accuracy', unit: 'metres', optional: true },
    { label: 'Heading', key: 'heading', unit: 'degrees', optional: true },
    { label: 'Speed', key: 'speed', unit: 'km/h', optional: true },
  ]

  return (
    <Card aria-labelledby="ty-position">
      <CardHeader>
        <CardTitle id="ty-position">Where its devices are</CardTitle>
        {dirty ? (
          <Button size="sm" disabled={!ready || save.isPending} onClick={() => v && save.mutate(v)}>
            {save.isPending ? 'Saving…' : 'Save'}
          </Button>
        ) : (
          <span className="text-[13px] text-muted-foreground">Shown on Fleet › Map and checked against geofences</span>
        )}
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {q.isLoadingError ? <LoadError error={q.error} what="its position settings" className="p-0" /> : null}
        {!d || !v ? (
          q.isLoadingError ? null : (
            <Skeleton className="h-3.5 w-60" />
          )
        ) : (
          <>
            {!d.saved && v.source === 'reported' ? (
              <Alert tone="info">
                Its telemetry has fields that look like a position, so Floor suggests reading them. Nothing is stored until you save.
              </Alert>
            ) : null}
            <RadioGroup
              aria-label="Where its devices' positions come from"
              value={v.source}
              onValueChange={(s) => setDraft({ ...v, source: s as PositionSource })}
              className="gap-2.5"
            >
              <ChoiceCard
                id="pos-reported"
                value="reported"
                title="Each device reports it"
                description="Floor reads the position from telemetry each time it arrives. Pick the fields."
              >
                {v.source === 'reported' ? (
                  <div className="flex flex-col px-[18px] pb-4 pl-12">
                    {numeric.length < 2 ? (
                      <p className="m-0 text-[14px] text-muted-foreground">
                        This type needs two number fields for latitude and longitude. Add them to its definition first.
                      </p>
                    ) : (
                      rows.map((r, i) => (
                        <div key={r.key} className={cn('flex flex-wrap items-center gap-x-4 gap-y-2 py-2', i > 0 && 'border-t border-divider')}>
                          <span className="flex-[1_1_140px] text-[14px]">
                            {r.label} {r.optional ? <span className="text-[13px] text-muted-foreground">optional</span> : null}
                          </span>
                          <Select
                            aria-label={`${r.label} field`}
                            className="max-w-[280px] flex-[1_1_220px]"
                            value={v[r.key] ?? ''}
                            placeholder="Pick a field"
                            onValueChange={(f) => setDraft({ ...v, [r.key]: f || undefined })}
                            options={fieldOptions(r.optional)}
                          />
                          <span className="flex-[0_0_70px] text-[13px] text-muted-foreground">{r.unit}</span>
                        </div>
                      ))
                    )}
                    {d.saved && d.position.source === 'reported' ? (
                      <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2 rounded-[12px] bg-accent px-3 py-2.5 text-[13.5px]">
                        <span className="flex-[1_1_300px]">
                          {d.reported_1h} of {d.devices} sent a position in the last hour.
                          {d.stalest
                            ? ` ${d.stalest[0]}’s last one is ${formatDuration(secondsSince(new Date(d.stalest[1] * 1000).toISOString()))} old.`
                            : ''}
                        </span>
                        <Link to={paths.map(slug)} className="text-[13px]">
                          See them on the map
                        </Link>
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </ChoiceCard>
              <ChoiceCard
                id="pos-set"
                value="set"
                title="Set by hand on each device"
                description="For things that stay put. You place each one on the device’s page."
              >
                {v.source === 'set' && d.saved && d.position.source === 'set' ? (
                  <p className="m-0 px-[18px] pb-4 pl-12 text-[13.5px] text-muted-foreground">
                    {d.placed} of {d.devices} placed.
                  </p>
                ) : null}
              </ChoiceCard>
              <ChoiceCard id="pos-none" value="none" title="No position" description="Devices of this type stay off the map." />
            </RadioGroup>
            {d.saved && d.position.source !== 'none' && v.source === 'none' ? (
              <Alert tone="warning">Saving forgets the positions and trails of this type’s {d.devices} devices.</Alert>
            ) : null}

            {v.source === 'reported' ? (
              <div className="flex flex-wrap items-end gap-4 border-t border-divider pt-3">
                <Field label="Keep positions for" htmlFor="ty-keep" className="max-w-[320px] flex-[1_1_220px]">
                  <Select
                    id="ty-keep"
                    value={String(v.keep_days)}
                    onValueChange={(s) => setDraft({ ...v, keep_days: Number(s) })}
                    options={[...new Set([...KEEP_DAYS, v.keep_days])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: `${n} days` }))}
                  />
                </Field>
                <Field
                  label="Add a trail point when it moves at least"
                  htmlFor="ty-move"
                  hint="Fewer points, same trail. A parked device adds none."
                  className="max-w-[320px] flex-[1_1_220px]"
                >
                  <Select
                    id="ty-move"
                    value={String(v.min_move_m)}
                    onValueChange={(s) => setDraft({ ...v, min_move_m: Number(s) })}
                    options={[...new Set([...MIN_MOVE, v.min_move_m])]
                      .sort((a, b) => a - b)
                      .map((n) => ({ value: String(n), label: n ? `${n} m` : 'Any move' }))}
                  />
                </Field>
              </div>
            ) : null}
            {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
          </>
        )}
      </CardContent>
    </Card>
  )
}

/** On a device's page: where it is, and for devices placed by hand, a way to place it. */
export function DevicePositionCard({ device }: { device: Device }) {
  const slug = device.project
  const qc = useQueryClient()
  const confirm = useConfirm()
  const map = useQuery({ queryKey: ['projects', slug, 'map'], queryFn: () => api.projectMap(slug) })
  const [open, setOpen] = useState(false)
  const clear = useMutation({
    mutationFn: () => api.clearDevicePosition(slug, device.id),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['projects', slug, 'map'] }),
    meta: { success: 'Position cleared' },
  })
  if (map.error) return null
  const m = map.data
  const type = m?.types.find((t) => t.slug === device.kind)
  const at = m?.devices.find((d) => d.id === device.id)
  const source = type?.source ?? 'none'

  return (
    <Card aria-labelledby="dd-position">
      <CardHeader>
        <CardTitle id="dd-position">Position</CardTitle>
        {source === 'set' ? (
          <Button size="sm" variant={at ? 'secondary' : 'primary'} onClick={() => setOpen(true)}>
            {at ? 'Move' : 'Set position'}
          </Button>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-2 text-[14px]">
        {!m ? (
          <Skeleton className="h-3.5 w-60" />
        ) : source === 'none' ? (
          <p className="m-0 text-muted-foreground">
            {type ? `${type.name} devices` : 'Devices of this type'} have no position, so this one is off the map.{' '}
            {type ? <Link to={paths.type(slug, type.slug)}>Give the type one</Link> : null}
          </p>
        ) : at ? (
          <>
            <dl className="m-0 grid grid-cols-[110px_1fr] gap-x-3 gap-y-2">
              <dt className="text-muted-foreground">Where</dt>
              <dd className="m-0 font-mono text-[13.5px]">{formatLatLon(at.lat, at.lon)}</dd>
              <dt className="text-muted-foreground">{at.source === 'set' ? 'Placed' : 'Last fix'}</dt>
              <dd className="m-0">
                {ago(at.ts)}
                {at.source === 'set' ? ' · set by hand' : at.accuracy_m != null ? ` · ±${Math.round(at.accuracy_m)} m` : ''}
              </dd>
              <dt className="text-muted-foreground">Geofences</dt>
              <dd className="m-0">
                {at.geofences.length ? at.geofences.map((n) => m.geofences.find((f) => f.name === n)?.title ?? n).join(', ') : 'None'}
              </dd>
            </dl>
            <div className="flex flex-wrap gap-2">
              <Link to={paths.map(slug)} className={buttonVariants({ size: 'sm', variant: 'secondary' }) + ' no-underline'}>
                On the map
              </Link>
              {at.source === 'set' ? (
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    void confirm({
                      title: 'Clear its position?',
                      description: 'It leaves the map and any geofence it was in, until someone places it again.',
                      confirmLabel: 'Clear position',
                      onConfirm: () => clear.mutateAsync(),
                    })
                  }
                >
                  Clear
                </Button>
              ) : null}
            </div>
          </>
        ) : (
          <p className="m-0 text-muted-foreground">
            {source === 'reported'
              ? 'No position reported yet. It shows on the map with its first one.'
              : 'Not placed yet. Set its position to put it on the map.'}
          </p>
        )}
      </CardContent>
      {open && m ? (
        <SetPositionDialog
          device={device}
          typeName={type?.name ?? device.kind}
          at={at ? { lat: at.lat, lon: at.lon } : null}
          mapStyle={styleUrl(m.settings, m.settings.theme === 'dark')}
          fences={m.geofences}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </Card>
  )
}

function SetPositionDialog({
  device,
  typeName,
  at,
  mapStyle,
  fences,
  onClose,
}: {
  device: Device
  typeName: string
  at: { lat: number; lon: number } | null
  mapStyle: string
  fences: Parameters<typeof PinMap>[0]['fences']
  onClose: () => void
}) {
  const slug = device.project
  const qc = useQueryClient()
  const [lat, setLat] = useState(at ? String(at.lat) : '')
  const [lon, setLon] = useState(at ? String(at.lon) : '')
  const parsed = parseLatLon(`${lat}, ${lon}`)
  const save = useMutation({
    mutationFn: (p: { lat: number; lon: number }) => api.setDevicePosition(slug, device.id, p),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['projects', slug, 'map'] })
      onClose()
    },
    meta: { success: 'Position saved' },
  })
  const pick = (la: number, lo: number) => {
    setLat(la.toFixed(6))
    setLon(lo.toFixed(6))
  }
  /** Pasting "lat, lon" into either box fills both. */
  const paste = (e: React.ClipboardEvent<HTMLInputElement>) => {
    const p = parseLatLon(e.clipboardData.getData('text'))
    if (p) {
      e.preventDefault()
      pick(p.lat, p.lon)
    }
  }
  const name = device.name || device.hardware_id
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>
            Where is <span className="font-mono">{name}</span>?
          </DialogTitle>
          <DialogDescription>
            {typeName} devices don’t report a position. Click the map or drag the pin; it stays until you move it.
          </DialogDescription>
        </DialogHeader>
        <div className="relative h-[300px] overflow-hidden rounded-xl border border-border bg-inner">
          <Suspense fallback={<p className="m-0 p-4 text-muted-foreground">Loading the map…</p>}>
            <PinMap styleUrl={mapStyle} at={parsed} fences={fences} onPick={pick} />
          </Suspense>
        </div>
        <div className="flex flex-wrap gap-3">
          <Field label="Latitude" htmlFor="sp-lat" className="flex-[1_1_200px]">
            <Input id="sp-lat" className="font-mono" inputMode="decimal" value={lat} onPaste={paste} onChange={(e) => setLat(e.target.value)} />
          </Field>
          <Field label="Longitude" htmlFor="sp-lon" className="flex-[1_1_200px]">
            <Input id="sp-lon" className="font-mono" inputMode="decimal" value={lon} onPaste={paste} onChange={(e) => setLon(e.target.value)} />
          </Field>
        </div>
        <span className="text-[13px] text-muted-foreground">Pasting “33.6938, 73.0652” into either box fills both.</span>
        {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={!parsed || save.isPending} onClick={() => parsed && save.mutate(parsed)}>
            Save position
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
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
