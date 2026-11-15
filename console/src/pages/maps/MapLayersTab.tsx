import { PlusIcon, XIcon } from 'lucide-react'
import { useState } from 'react'

import { Dialog, DialogTitle, SheetContent } from '@/components/ui/dialog'
import { useMediaQuery } from '@/lib/media'
import { layersFor } from '@/components/maps/scope'
import { drawnAs, LAMP, ProjectChip, statusLook, visibilityLabel, visibilityTone } from '@/components/maps/shared'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type MapLayer, type MapStyle, type MapVisibility } from '@/lib/api'
import { useMapLayers, useMapOwners, useUpdateMapLayer } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatWhen } from '@/lib/utils'

const ICONS = ['dot', 'signal', 'junction', 'lamp', 'gateway', 'parking']
const HEX = /^#[0-9A-Fa-f]{6}$/
const WORD = /^[a-z][a-z0-9_]{0,31}$/

function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: T
  options: { value: T; label: React.ReactNode; disabled?: boolean }[]
  onChange: (v: T) => void
}) {
  return (
    <fieldset className="m-0 flex flex-col gap-1.5 border-0 p-0">
      <legend className="pb-1.5 font-semibold text-heading">{label}</legend>
      <div
        className="grid overflow-hidden rounded-md border border-input"
        style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}
      >
        {options.map((o, i) => (
          <button
            key={o.value}
            type="button"
            aria-pressed={value === o.value}
            disabled={o.disabled}
            onClick={() => onChange(o.value)}
            className={cn(
              'min-h-10 cursor-pointer border-0 px-2 font-[inherit] disabled:cursor-not-allowed disabled:opacity-50',
              i > 0 && 'border-l border-input',
              value === o.value ? 'bg-accent font-bold text-accent-foreground' : 'bg-white font-medium text-foreground',
            )}
          >
            {o.label}
          </button>
        ))}
      </div>
    </fieldset>
  )
}

function StatusBar({ l }: { l: MapLayer }) {
  const parts = Object.entries(l.counts).sort((a, b) => b[1] - a[1])
  if (!l.things) return <span className="text-muted-foreground">none yet</span>
  return (
    <>
      <div className="font-bold text-heading">{l.things.toLocaleString('en-US')}</div>
      <div
        role="img"
        aria-label={parts.map(([s, n]) => `${n} ${statusLook(l, s).word}`).join(', ')}
        className="my-1 flex h-1.5 overflow-hidden rounded-[3px] bg-[#EEF2F4]"
      >
        {parts.map(([s, n]) => (
          <span key={s} style={{ width: `${(n / l.things) * 100}%`, background: statusLook(l, s).colour }} />
        ))}
      </div>
      <div className="text-muted-foreground">
        {parts.map(([s, n]) => `${n.toLocaleString('en-US')} ${statusLook(l, s).word.toLowerCase()}`).join(' · ')}
      </div>
    </>
  )
}

function LayerEditor({ layer, onClose }: { layer: MapLayer; onClose: () => void }) {
  const update = useUpdateMapLayer()
  const [name, setName] = useState(layer.name)
  const [visibility, setVisibility] = useState<MapVisibility>(layer.visibility)
  const [style, setStyle] = useState<MapStyle>({ ...layer.style, draw: layer.style.draw ?? '' })
  const [statuses, setStatuses] = useState(() =>
    [...new Set([...Object.keys(layer.style.colors ?? {}), ...Object.keys(layer.style.status_words ?? {})])].map((s) => ({
      status: s,
      colour: layer.style.colors?.[s] ?? '#8B95A1',
      word: layer.style.status_words?.[s] ?? '',
    })),
  )
  const [publicFields, setPublicFields] = useState(layer.public_fields.join(', '))
  const [minzoom, setMinzoom] = useState(String(layer.style.minzoom))
  const points = layer.geometry_type === 'point'
  const zoom = Number(minzoom)
  const badStatus = statuses.find((s) => !WORD.test(s.status) || !HEX.test(s.colour))
  const valid = name.trim() && Number.isFinite(zoom) && zoom >= 0 && zoom <= 22 && !badStatus

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await update.mutateAsync({
        id: layer.id,
        patch: {
          name: name.trim(),
          visibility,
          public_fields: publicFields
            .split(',')
            .map((f) => f.trim())
            .filter(Boolean),
          style: {
            ...style,
            minzoom: zoom,
            colors: Object.fromEntries(statuses.map((s) => [s.status, s.colour])),
            status_words: Object.fromEntries(statuses.filter((s) => s.word.trim()).map((s) => [s.status, s.word.trim()])),
          },
        },
      })
      onClose()
    } catch {
      // shown below
    }
  }

  const drawOptions = [
    {
      value: '',
      label: (
        <span className="flex flex-col items-center gap-1 py-2 text-[13px]">
          <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
            <circle cx="12" cy="12" r="9" fill="#12805C" stroke="#fff" strokeWidth="2" />
          </svg>
          Its icon
        </span>
      ),
    },
    {
      value: 'pie',
      disabled: !points,
      label: (
        <span className="flex flex-col items-center gap-1 py-2 text-[13px]">
          <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 12L12 2A10 10 0 0 1 22 12Z" fill={LAMP.red} />
            <path d="M12 12L22 12A10 10 0 0 1 12 22Z" fill={LAMP.green} />
            <path d="M12 12L12 22A10 10 0 0 1 2 12Z" fill={LAMP.red} />
            <path d="M12 12L2 12A10 10 0 0 1 12 2Z" fill={LAMP.red} />
          </svg>
          Live phases
        </span>
      ),
    },
    {
      value: 'head',
      disabled: !points,
      label: (
        <span className="flex flex-col items-center gap-1 py-2 text-[13px]">
          <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
            <rect x="8" y="2" width="8" height="20" rx="2" fill="#272D37" />
            <circle cx="12" cy="7" r="2.2" fill="#3F4A53" />
            <circle cx="12" cy="12" r="2.2" fill="#3F4A53" />
            <circle cx="12" cy="17" r="2.2" fill={LAMP.green} />
          </svg>
          Signal head
        </span>
      ),
    },
  ]

  return (
    <Card aria-label={`${layer.name}: style and visibility`} className="flex flex-col gap-4 p-5">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h2 className="m-0 text-lg font-extrabold text-heading">{layer.name}</h2>
          <div className="font-mono text-xs text-muted-foreground">
            {layer.id} · {layer.geometry_type}s
          </div>
        </div>
        <Button variant="ghost" size="icon" aria-label="Close" onClick={onClose}>
          <XIcon className="size-4" />
        </Button>
      </div>
      <form onSubmit={save} className="flex flex-col gap-4">
        <Field label="Name" htmlFor="layer-name">
          <Input id="layer-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={80} />
        </Field>
        <div className="flex flex-col gap-1.5">
          <Segmented
            label="Seen by"
            value={visibility}
            onChange={setVisibility}
            options={(['private', 'shared', 'public'] as const).map((v) => ({ value: v, label: visibilityLabel[v] }))}
          />
          <p className="m-0 text-xs text-muted-foreground">
            {visibility === 'private'
              ? `Only the keys of ${layer.owner_name}.`
              : visibility === 'shared'
                ? "Every product's server and browser keys."
                : 'Public keys too, with only the public fields below.'}
          </p>
        </div>
        <Segmented
          label="Drawn as"
          value={style.draw ?? ''}
          onChange={(draw) => setStyle((s) => ({ ...s, draw }))}
          options={drawOptions}
        />
        <div className="flex flex-wrap gap-3">
          <div className="flex-[1_1_120px]">
            <Field label="Icon" htmlFor="layer-icon">
              <Select
                id="layer-icon"
                value={style.icon}
                onValueChange={(icon) => setStyle((s) => ({ ...s, icon }))}
                options={ICONS.map((i) => ({ value: i, label: i }))}
                disabled={(style.draw ?? '') !== ''}
              />
            </Field>
          </div>
          <div className="flex-[1_1_100px]">
            <Field label="From zoom" htmlFor="layer-minzoom">
              <Input id="layer-minzoom" inputMode="decimal" value={minzoom} onChange={(e) => setMinzoom(e.target.value)} />
            </Field>
          </div>
        </div>
        <div className="flex flex-wrap gap-6">
          <label htmlFor="layer-label" className="flex items-center gap-2.5 font-semibold text-heading">
            <Switch id="layer-label" checked={style.label} onCheckedChange={(label) => setStyle((s) => ({ ...s, label }))} />
            Labels
          </label>
          {points ? (
            <label htmlFor="layer-rotate" className="flex items-center gap-2.5 font-semibold text-heading">
              <Switch
                id="layer-rotate"
                checked={!!style.rotate}
                onCheckedChange={(on) => setStyle((s) => ({ ...s, rotate: on ? 'heading' : null }))}
              />
              Turn with heading
            </label>
          ) : null}
        </div>

        <fieldset className="m-0 flex flex-col gap-1.5 border-0 p-0">
          <legend className="pb-1.5 font-semibold text-heading">Status colours and words</legend>
          {statuses.map((s, i) => (
            <div key={i} className="flex items-center gap-2">
              <span
                aria-hidden="true"
                className="size-8 shrink-0 rounded-md border border-input"
                style={{ background: HEX.test(s.colour) ? s.colour : '#fff' }}
              />
              <Input
                aria-label="Status"
                value={s.status}
                onChange={(e) => setStatuses((l) => l.map((x, j) => (j === i ? { ...x, status: e.target.value } : x)))}
                className="w-24 font-mono"
                aria-invalid={!WORD.test(s.status)}
              />
              <Input
                aria-label={`Colour for ${s.status}`}
                value={s.colour}
                onChange={(e) => setStatuses((l) => l.map((x, j) => (j === i ? { ...x, colour: e.target.value } : x)))}
                className="w-24 font-mono"
                aria-invalid={!HEX.test(s.colour)}
              />
              <Input
                aria-label={`Words for ${s.status}`}
                value={s.word}
                onChange={(e) => setStatuses((l) => l.map((x, j) => (j === i ? { ...x, word: e.target.value } : x)))}
                className="flex-1"
              />
              <Button
                variant="ghost"
                size="icon"
                aria-label={`Remove ${s.status}`}
                onClick={() => setStatuses((l) => l.filter((_, j) => j !== i))}
              >
                <XIcon className="size-4" />
              </Button>
            </div>
          ))}
          <Button
            variant="ghost"
            className="self-start"
            onClick={() => setStatuses((l) => [...l, { status: '', colour: '#8B95A1', word: '' }])}
          >
            <PlusIcon className="size-4" /> Add a status
          </Button>
          {badStatus ? (
            <p className="m-0 text-[13px] text-destructive">
              Each status is one lower-case word, with a colour like #12805C.
            </p>
          ) : null}
        </fieldset>

        <Field
          label="Public fields"
          htmlFor="layer-public"
          hint="What a public key sees of each thing's properties, comma separated. Heading and label are drawn anyway."
        >
          <Input id="layer-public" value={publicFields} onChange={(e) => setPublicFields(e.target.value)} className="font-mono" />
        </Field>
        {update.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(update.error)}</p> : null}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!valid || update.isPending}>
            {update.isPending ? 'Saving…' : 'Save layer'}
          </Button>
        </div>
      </form>
    </Card>
  )
}

export function MapLayersTab() {
  const slug = useProjectSlug()
  const layers = useMapLayers()
  const owners = useMapOwners()
  const [editing, setEditing] = useState<string | null>(null)
  const project = (owner: string) => owners.data?.find((o) => o.id === owner)?.project
  // On a project's page: its own layers, then the ones other products share with it.
  const ready = !!layers.data && (!slug || !!owners.data)
  const rows = ready && layers.data ? layersFor(layers.data, owners.data, slug) : []
  const current = rows.find((r) => r.own && r.layer.id === editing)?.layer
  const wide = useMediaQuery('(min-width: 900px)')
  const error = layers.error ?? (slug ? owners.error : null)

  return (
    <div className="flex flex-col gap-3">
      <p className="m-0 text-subtle">
        {slug
          ? "The project makes its layers with its server key. Here you choose who sees them and how they're drawn. Layers other products share with it are listed after its own."
          : 'Each product makes its own layers with its server key. Here you choose who sees them and how they are drawn.'}
      </p>
      <div className="flex flex-wrap items-start gap-4">
        <Card aria-label="Layers" className="min-w-0 flex-[999_1_560px] overflow-hidden">
          {error ? (
            <p className="m-0 p-5 text-destructive">{errorMessage(error)}</p>
          ) : !ready ? (
            <p className="m-0 p-5 text-muted-foreground">Loading layers…</p>
          ) : rows.length === 0 ? (
            <p className="m-0 p-5 text-[13px] text-subtle">
              {slug ? 'No layers yet. The project makes them with its server key.' : 'No layers yet.'}
            </p>
          ) : (
            <Table stackBelow={900} className="text-[13px]">
              <TableHeader>
                <tr>
                  <TableHead>Layer</TableHead>
                  <TableHead>Owner</TableHead>
                  <TableHead>Seen by</TableHead>
                  <TableHead>Things</TableHead>
                  <TableHead>Last sync</TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {rows.map(({ layer: l, own }) => (
                  <TableRow key={l.id} className={editing === l.id ? 'bg-[#FBFCFC]' : undefined}>
                    <TableCell className="py-3">
                      {own ? (
                        <button
                          type="button"
                          onClick={() => setEditing(l.id)}
                          className="cursor-pointer border-0 bg-transparent p-0 text-left font-[inherit] font-bold text-primary hover:underline"
                        >
                          {l.name}
                        </button>
                      ) : (
                        <span className="font-bold text-heading">{l.name}</span>
                      )}
                      <div className="font-mono text-muted-foreground">{l.id}</div>
                      <div className="text-muted-foreground">{drawnAs(l)}</div>
                    </TableCell>
                    <TableCell>
                      <span className="font-semibold text-heading">{l.owner_name}</span>
                      <div>
                        {l.owner === 'maps' ? (
                          <span className="text-muted-foreground">platform</span>
                        ) : (
                          <ProjectChip project={project(l.owner)} />
                        )}
                        {!own ? <span className="text-muted-foreground"> · shared with this project</span> : null}
                      </div>
                    </TableCell>
                    <TableCell>
                      <Badge tone={visibilityTone[l.visibility]}>{visibilityLabel[l.visibility]}</Badge>
                      {l.visibility === 'public' && l.public_fields.length ? (
                        <div className="text-muted-foreground">{l.public_fields.join(', ')}</div>
                      ) : l.id === 'maps.signals' ? (
                        <div className="text-muted-foreground">drawn only here</div>
                      ) : null}
                    </TableCell>
                    <TableCell className="min-w-[150px]">
                      <StatusBar l={l} />
                    </TableCell>
                    <TableCell className="text-subtle">
                      {l.last_sync_at ? formatWhen(l.last_sync_at) : <span className="text-muted-foreground">never</span>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
        {current && wide ? (
          <div className="max-w-[420px] min-w-0 flex-[1_1_340px]">
            <LayerEditor key={current.id} layer={current} onClose={() => setEditing(null)} />
          </div>
        ) : null}
        {!wide ? (
          <Dialog open={!!current} onOpenChange={(o) => (o ? null : setEditing(null))}>
            <SheetContent side="bottom" aria-describedby={undefined}>
              <DialogTitle className="sr-only">Layer</DialogTitle>
              {current ? <LayerEditor key={current.id} layer={current} onClose={() => setEditing(null)} /> : null}
            </SheetContent>
          </Dialog>
        ) : null}
      </div>
    </div>
  )
}
