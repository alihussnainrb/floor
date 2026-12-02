import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Alert } from '@/components/ui/alert'
import { ServiceBadge } from '@/components/maps/shared'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type MapSwitching } from '@/lib/api'
import { useMapLayers, useMapsStatus, useMapVersions, useSeedSignals, useUseMapVersion } from '@/lib/queries'
import { formatBytes, formatWhen } from '@/lib/utils'

const STAGE: Record<MapSwitching['stage'], string> = {
  downloading: 'downloading',
  unpacking: 'unpacking',
  switching: 'switching',
  restarting: 'restarting routes and search',
  done: 'done',
  failed: 'failed',
}

function Switching({ s, current }: { s: MapSwitching; current: string | null }) {
  if (s.stage === 'done') {
    return (
      <div role="status" className="mx-5 mb-4 rounded-[10px] border border-success-border bg-success-bg px-3.5 py-3 text-[14px] text-success">
        Switched to <span className="font-mono">{s.version}</span>
        {s.finished_at ? ` ${formatWhen(s.finished_at)}` : ''}.
      </div>
    )
  }
  if (s.stage === 'failed') {
    return (
      <div role="alert" className="mx-5 mb-4 rounded-[10px] border border-destructive-border bg-destructive-bg px-3.5 py-3 text-[14px] text-destructive">
        Switching to <span className="font-mono">{s.version}</span> failed: {s.error}. Maps keep serving{' '}
        {current ?? 'what they had'}.
      </div>
    )
  }
  const pct = s.total ? Math.round((s.bytes / s.total) * 100) : null
  return (
    <div role="status" className="mx-5 mb-4 flex flex-col gap-2 rounded-[10px] border border-[#B2DDFF] bg-info-bg px-3.5 py-3 text-info">
      <div className="flex flex-wrap justify-between gap-2">
        <span className="font-medium">
          Switching to {s.version}: {STAGE[s.stage]}
        </span>
        {s.stage === 'downloading' && s.total ? (
          <span className="text-[14px]">
            {formatBytes(s.bytes)} of {formatBytes(s.total)}
          </span>
        ) : null}
      </div>
      {pct !== null && s.stage === 'downloading' ? (
        <div aria-hidden="true" className="h-1.5 overflow-hidden rounded-[3px] bg-[#D1E9FF]">
          <div className="h-full bg-[#2E90FA]" style={{ width: `${pct}%` }} />
        </div>
      ) : null}
      <span className="text-[13px]">Maps keep serving {current ?? 'what they have'} until the switch.</span>
    </div>
  )
}

export function MapDataTab() {
  const status = useMapsStatus()
  const versions = useMapVersions()
  const layers = useMapLayers()
  const switchTo = useUseMapVersion()
  const seed = useSeedSignals()
  const [confirm, setConfirm] = useState<string | null>(null)
  const [confirming, setConfirming] = useState(false)
  const [seeding, setSeeding] = useState(false)
  const s = status.data
  const v = versions.data
  const data = s?.data
  const signals = layers.data?.find((l) => l.id === 'maps.signals')
  const busy = !!v?.switching && !v.switching.finished_at

  const rows = (() => {
    if (!v) return []
    const names = new Set([...v.stored.map((x) => x.version), ...v.local])
    return [...names]
      .sort((a, b) => b.localeCompare(a))
      .map((name) => ({
        name,
        stored: v.stored.find((x) => x.version === name),
        local: v.local.includes(name),
        current: v.current === name,
      }))
  })()

  return (
    <div className="flex flex-col gap-4">
      <p className="m-0 max-w-[680px] text-subtle">
        The basemap, routes and search come from the monthly OpenStreetMap build. Things products placed are in Floor's
        database and never change with it.
      </p>

      {s ? (
        <section aria-label="Services" className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3">
          <Card className="px-4 py-3.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-heading">Basemap tiles</span>
              <ServiceBadge state={s.services.tiles} />
            </div>
            <div className="text-[14px] text-subtle">
              {data?.ok ? (
                data.tiles ? (
                  'area.pmtiles, read by floord'
                ) : (
                  <span title={data.tiles_error ?? undefined}>This version has no area.pmtiles</span>
                )
              ) : (
                'No map data yet'
              )}
            </div>
          </Card>
          <Card className="px-4 py-3.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-heading">Routes</span>
              <ServiceBadge state={s.services.routing} />
            </div>
            <div className="text-[14px] text-subtle">Valhalla, behind floord</div>
          </Card>
          <Card className="px-4 py-3.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-heading">Search</span>
              <ServiceBadge state={s.services.search} />
            </div>
            <div className="text-[14px] text-subtle">Photon, behind floord</div>
          </Card>
          <Card className="px-4 py-3.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-heading">Live</span>
              <Badge tone="success">Up</Badge>
            </div>
            <div className="text-[14px] text-subtle">
              {s.live_listeners} {s.live_listeners === 1 ? 'map' : 'maps'} following · {s.things.toLocaleString('en-US')}{' '}
              things
            </div>
          </Card>
        </section>
      ) : status.error ? (
        <p className="m-0 text-destructive">{errorMessage(status.error)}</p>
      ) : null}

      <div className="flex flex-wrap items-start gap-4">
        <Card aria-label="Versions" className="min-w-0 flex-[999_1_520px] overflow-hidden">
          <div className="px-5 pt-4">
            <h2 className="m-0 text-base font-medium text-heading">Versions</h2>
            <p className="mt-0.5 mb-3 text-[14px] text-subtle">
              {v?.data_project ? (
                <>
                  From <span className="font-mono">maps-data/</span> in the{' '}
                  <span className="font-mono">{v.data_project}</span> project's storage.
                </>
              ) : (
                <>maps.data_project is not set, so only versions already on the server can be used.</>
              )}{' '}
              Switching fetches one, points the server at it and restarts routes and search; the previous one stays for a
              rollback.
            </p>
          </div>
          {v?.stored_error ? (
            <div className="px-5 pb-3">
              <Alert tone="warning">Only the versions on this server are listed: {v.stored_error}.</Alert>
            </div>
          ) : null}
          {v?.switching ? <Switching s={v.switching} current={v.current} /> : null}
          {versions.error ? (
            <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(versions.error)}</p>
          ) : !v ? (
            <p className="m-0 px-5 pb-5 text-muted-foreground">Loading…</p>
          ) : rows.length === 0 ? (
            <p className="m-0 px-5 pb-5 text-[14px] text-subtle">
              No map data versions yet. The monthly build uploads each as{' '}
              <span className="font-mono">maps-data/&lt;version&gt;.tar</span>.
            </p>
          ) : (
            <Table stackBelow={700} className="text-[14px]">
              <TableHeader>
                <tr>
                  <TableHead>Version</TableHead>
                  <TableHead>Size</TableHead>
                  <TableHead>Where</TableHead>
                  <TableHead>
                    <span className="sr-only">Actions</span>
                  </TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {rows.map((r) => (
                  <TableRow key={r.name} className={r.current ? 'bg-[#FBFCFC]' : undefined}>
                    <TableCell className="py-3">
                      <span className="font-mono font-medium text-heading">{r.name}</span>
                      {r.stored?.last_modified ? (
                        <div className="text-muted-foreground">uploaded {formatWhen(r.stored.last_modified)}</div>
                      ) : null}
                    </TableCell>
                    <TableCell>{r.stored ? formatBytes(r.stored.size) : '—'}</TableCell>
                    <TableCell>
                      {r.current ? (
                        <Badge tone="success">Serving</Badge>
                      ) : r.local ? (
                        <Badge tone="brand">On the server</Badge>
                      ) : (
                        <Badge tone="neutral">Stored</Badge>
                      )}
                    </TableCell>
                    <TableCell className="text-right">
                      {!r.current ? (
                        <Button variant="secondary" size="sm" disabled={busy} onClick={() => {
                            setConfirm(r.name)
                            setConfirming(true)
                          }}>
                          {r.local && v.current && r.name < v.current ? 'Roll back to this' : 'Use'}
                        </Button>
                      ) : null}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>

        <div className="flex max-w-[400px] flex-[1_1_320px] flex-col gap-4">
          <Card aria-label="Signalised junctions" className="flex flex-col gap-2.5 px-5 py-[18px]">
            <h2 className="m-0 text-base font-medium text-heading">Signalised junctions</h2>
            <p className="m-0 text-[14px] text-subtle">
              Every traffic signal in OpenStreetMap, grouped into junctions (lights within 60 m are one). A junction is
              linked while a product's thing names it as its <span className="font-mono">signal_id</span>.
            </p>
            {signals ? (
              <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-[14px]">
                <dt className="text-muted-foreground">Junctions</dt>
                <dd className="m-0 text-heading">{signals.things.toLocaleString('en-US')}</dd>
                <dt className="text-muted-foreground">Linked</dt>
                <dd className="m-0 text-heading">{(signals.counts.linked ?? 0).toLocaleString('en-US')}</dd>
                <dt className="text-muted-foreground">Seeded</dt>
                <dd className="m-0 text-heading">{signals.last_sync_at ? formatWhen(signals.last_sync_at) : 'not yet'}</dd>
              </dl>
            ) : null}
            <Button
              variant="secondary"
              className="self-start"
              disabled={!data?.ok || seed.isPending}
              onClick={() => setSeeding(true)}
            >
              {seed.isPending ? 'Seeding…' : signals?.things ? 'Seed again from this version' : 'Seed from this version'}
            </Button>
            {seed.data ? (
              <p role="status" className="m-0 text-[14px] text-success">
                {seed.data.lights.toLocaleString('en-US')} lights make {seed.data.junctions.toLocaleString('en-US')}{' '}
                junctions: {seed.data.result.added} added, {seed.data.result.changed} changed, {seed.data.result.removed}{' '}
                removed.
              </p>
            ) : null}
            {seed.error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(seed.error)}</p> : null}
            <p className="m-0 text-[13px] text-muted-foreground">
              Seeding replaces only the platform's layer. Junctions OpenStreetMap no longer has are removed; links follow
              at once.
            </p>
          </Card>

          <Card aria-label="Icons" className="flex flex-col gap-2 px-5 py-[18px]">
            <h2 className="m-0 text-base font-medium text-heading">Icons</h2>
            <p className="m-0 text-[14px] text-subtle">
              {data?.ok && data.sprite ? (
                <>
                  Our icons are merged into this version's sprite, served as{' '}
                  <span className="font-mono text-heading">{data.sprite}</span>. A new icon ships with floord, without a
                  new build.
                </>
              ) : data?.ok && data.sprite_error ? (
                <>Our icons could not be merged ({data.sprite_error}); maps get the data's own sprite.</>
              ) : (
                <>Merged into the sprite once map data is on the server.</>
              )}
            </p>
          </Card>
        </div>
      </div>

      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        destructive={false}
        title={`Switch to map data ${confirm ?? ''}?`}
        description="floord fetches it if needed, points maps at it and restarts routes and search, which are away for a few seconds. The version serving now stays for a rollback."
        confirmLabel="Switch"
        onConfirm={async () => {
          if (confirm) await switchTo.mutateAsync(confirm)
          setConfirming(false)
        }}
      />
      <ConfirmDialog
        open={seeding}
        onOpenChange={setSeeding}
        destructive={false}
        title="Seed the signalised junctions?"
        description="The platform's layer becomes the junctions in this map data's lights.json. Things products placed are not touched."
        confirmLabel="Seed"
        onConfirm={async () => {
          await seed.mutateAsync(undefined)
          setSeeding(false)
        }}
      />
    </div>
  )
}
