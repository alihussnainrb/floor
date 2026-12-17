import { EyeIcon, VideoOffIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import type * as React from 'react'

import { CameraViewer } from '@/components/media/CameraViewer'
import { formatKbps } from '@/components/media/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { CopyBlock } from '@/components/CopyBlock'
import { site } from '@/components/devices/shared'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { type Camera, errorMessage, type ViewerLease } from '@/lib/api'
import { useCameras, useDevices, useMediaOverview, useSuperAdmin, useViewerLeases } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatTime, initials } from '@/lib/utils'

function viewers(n: number) {
  return `${n} viewer${n === 1 ? '' : 's'}`
}

/** Three lamp glows on a dark tile, so a camera that's idle still reads as a street view. */
function TileArt({ dim }: { dim?: boolean }) {
  return (
    <div aria-hidden="true" className={`absolute inset-0 bg-[#141b24] ${dim ? 'opacity-45 saturate-50' : ''}`}>
      {[
        [22, 34],
        [50, 26],
        [78, 38],
      ].map(([x, y]) => (
        <span
          key={x}
          className="absolute size-16 -translate-x-1/2 -translate-y-1/2 rounded-full"
          style={{ left: `${x}%`, top: `${y}%`, background: 'radial-gradient(circle, rgba(255,226,170,0.9) 0 6%, rgba(255,210,140,0.28) 22%, transparent 60%)' }}
        />
      ))}
      <span className="absolute inset-x-0 bottom-0 h-[22%] bg-[linear-gradient(transparent,rgba(255,255,255,0.05))]" />
    </div>
  )
}

const STATUS: Record<Camera['status'], { label: string; tone: 'success' | 'warning' | 'neutral' | 'danger' }> = {
  live: { label: 'Live', tone: 'success' },
  weak: { label: 'Weak', tone: 'warning' },
  offline: { label: 'Offline', tone: 'neutral' },
  starting: { label: 'Starting', tone: 'neutral' },
  idle: { label: 'Idle', tone: 'neutral' },
}

function CameraTile({ camera, site, onOpen }: { camera: Camera; site?: string; onOpen: () => void }) {
  const pushing = camera.status === 'live' || camera.status === 'weak'
  const offline = camera.status === 'offline'
  const st = STATUS[camera.status] ?? STATUS.idle
  const detail = pushing
    ? [camera.tracks.find((t) => /\d{3,4}p/.test(t)), camera.bitrate_kbps !== null ? formatKbps(camera.bitrate_kbps) : null, camera.status === 'weak' ? 'dropping frames' : null]
        .filter(Boolean)
        .join(' · ')
    : offline
      ? `Asked to push and not publishing: ${camera.device} or its uplink is down`
      : camera.status === 'starting'
        ? 'Asked to push; waiting for the stream'
        : camera.on_demand
          ? 'Idle · starts pushing when someone opens it'
          : 'Idle'
  return (
    <div className="flex flex-col gap-2">
      <button
        type="button"
        onClick={onOpen}
        aria-label={`Watch ${camera.label || camera.name}, ${st.label}`}
        className="relative flex aspect-video cursor-pointer items-center justify-center overflow-hidden rounded-xl border border-border bg-card p-0 text-left font-[inherit] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
      >
        {offline ? (
          <span className="flex flex-col items-center gap-2 text-[13.5px] text-muted-foreground">
            <VideoOffIcon className="size-5" aria-hidden="true" />
            {camera.live_since ? `No picture since ${formatTime(camera.live_since)}` : 'No picture'}
          </span>
        ) : (
          <TileArt dim={!pushing} />
        )}
        <span className="absolute top-2.5 left-2.5">
          <Badge tone={st.tone}>
            {camera.status === 'live' ? <span className="mr-1 inline-block size-1.5 rounded-full bg-current" aria-hidden="true" /> : null}
            {st.label}
          </Badge>
        </span>
        {camera.readers ? (
          <span className="absolute top-2.5 right-2.5 flex items-center gap-1 rounded-md bg-black/60 px-1.5 py-0.5 text-[12px] text-white">
            <EyeIcon className="size-3.5" aria-label="Watching" />
            {camera.readers}
          </span>
        ) : null}
        {pushing ? (
          <span className="absolute inset-x-0 bottom-0 bg-[linear-gradient(transparent,rgba(0,0,0,0.55))] px-3 pt-6 pb-2 font-mono text-[11.5px] text-[#E4E8E4]">
            {camera.path}
          </span>
        ) : null}
      </button>
      <div className="min-w-0">
        <div className="truncate">
          <span className="font-medium text-heading">{camera.label || camera.name}</span>
          {site ? <span className="ml-2 text-muted-foreground">{site}</span> : null}
        </div>
        <div className={`truncate text-[13.5px] ${camera.status === 'weak' ? 'text-warning' : 'text-muted-foreground'}`}>{detail}</div>
      </div>
    </div>
  )
}

function useNow(everyMs: number) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), everyMs)
    return () => clearInterval(t)
  }, [everyMs])
  return now
}

function LeaseRow({ lease, labels }: { lease: ViewerLease; labels: Map<string, string> }) {
  // Only the countdowns tick each second, not the whole camera grid.
  const now = useNow(1000)
  const left = lease.expires_at ? Math.max(0, Math.round((new Date(lease.expires_at).getTime() - now) / 1000)) : null
  const who = lease.viewer || lease.held_by
  return (
    <li className="flex gap-3">
      <span className="grid size-7 shrink-0 place-items-center rounded-full bg-muted text-[11px] font-medium text-foreground">{initials(who)}</span>
      <div className="min-w-0">
        <div className="truncate text-heading">{who}</div>
        <div className="truncate text-[13px] text-muted-foreground">
          {lease.cameras.map((c) => labels.get(`${lease.project}/${c.name}`) ?? c.label ?? c.name).join(', ')} · {lease.pinned ? 'pinned' : `renews in ${left} s`}
        </div>
      </div>
    </li>
  )
}

function RailRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[96px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className="m-0 min-w-0 text-foreground">{children}</dd>
    </div>
  )
}

export function MediaCameras() {
  // The page's project; the overview counts every project's cameras (super admins only), so with one set
  // the chips count its cameras instead, like the grid.
  const project = useProjectSlug()
  const overview = useMediaOverview(useSuperAdmin() === true)
  const cameras = useCameras(true, project)
  const leases = useViewerLeases(project)
  const [watching, setWatching] = useState<string | null>(null)

  const all = cameras.data ?? []
  const shown = all.filter((c) => !project || c.project === project)
  const count = (st: string) => shown.filter((c) => c.status === st).length
  const labels = new Map(all.map((c) => [`${c.project}/${c.name}`, c.label || c.name]))
  const o = overview.data
  const open = all.find((c) => c.id === watching) ?? null
  const shownLeases = (leases.data ?? []).filter((l) => !project || l.project === project)
  const fleet = useDevices(true, project)
  const sites = new Map((fleet.data ?? []).map((d) => [d.hardware_id, site(d) ?? '']))

  const recording = shown.filter((c) => c.record)
  const keepDays = [...new Set(recording.map((c) => c.record_days))]

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Cameras"
          description="This project's cameras, streamed through Floor. They push video only while someone watches, and nobody outside the project can."
        />

        {o && !o.mediamtx ? (
          <Card className="flex-row items-center gap-3 px-4 py-3">
            <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
              <VideoOffIcon className="size-4" />
            </span>
            <span className="text-heading">
              Floor's video server isn't answering. <span className="text-muted-foreground">Camera states may be out of date and nobody can watch until it's back.</span>
            </span>
          </Card>
        ) : null}

        <section aria-label="Cameras">
          {cameras.error ? (
            <Card className="p-5 text-destructive">{errorMessage(cameras.error)}</Card>
          ) : cameras.isPending ? (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-5">
              {[0, 1].map((i) => (
                <div key={i} className="aspect-video animate-pulse rounded-xl bg-muted" />
              ))}
            </div>
          ) : shown.length === 0 ? (
            <Card className="items-start gap-2 p-5">
              <h2 className="m-0 text-[15px] font-medium text-heading">No cameras yet</h2>
              <p className="m-0 text-muted-foreground">
                Add one from the CLI, with the device it hangs off and its stream. To try it without hardware, run{' '}
                <span className="font-mono text-[13px]">floor devices simulate {project ?? '<project>'} --camera ffmpeg</span>.
              </p>
            </Card>
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-x-5 gap-y-6">
              {shown.map((c) => (
                <CameraTile key={c.id} camera={c} site={sites.get(c.device)} onOpen={() => setWatching(c.id)} />
              ))}
            </div>
          )}
        </section>
      </div>

      <aside aria-label="About cameras" className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        <section aria-labelledby="mc-leases" className="flex flex-col">
          <h2 id="mc-leases" className="m-0 mb-2 text-[12px] font-medium text-faint">
            Watching now
          </h2>
          {leases.error ? (
            <p className="m-0 text-destructive">{errorMessage(leases.error)}</p>
          ) : shownLeases.length === 0 ? (
            <p className="m-0 text-subtle">Nobody. Cameras stop pushing 30 s after the last viewer leaves.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col gap-3 p-0">
              {shownLeases.map((l) => (
                <LeaseRow key={l.id} lease={l} labels={labels} />
              ))}
            </ul>
          )}
        </section>

        <section aria-labelledby="mc-rec" className="flex flex-col">
          <h2 id="mc-rec" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Cameras
          </h2>
          <dl className="m-0">
            <RailRow label="Live">
              {count('live') + count('weak')} of {shown.length}
              {count('weak') ? <span className="text-warning"> · {count('weak')} weak</span> : null}
            </RailRow>
            <RailRow label="Watching">{viewers(shown.reduce((n, c) => n + c.readers, 0))}</RailRow>
            <RailRow label="Recording">
              {recording.length ? `${recording.length} of ${shown.length}, kept ${keepDays.length === 1 ? `${keepDays[0]} days` : 'per camera'}` : 'Off'}
            </RailRow>
            {o ? <RailRow label="Server">{o.mediamtx ? 'MediaMTX, healthy' : <span className="text-destructive">MediaMTX not answering</span>}</RailRow> : null}
          </dl>
        </section>

        <section aria-labelledby="mc-cli" className="flex flex-col gap-2">
          <h2 id="mc-cli" className="m-0 text-[12px] font-medium text-faint">
            Add from the CLI
          </h2>
          <CopyBlock text={`floor media add ${project ?? '<project>'} gulberg-junction \\\n  --device SL-GW-0141 --stream cam1`} label="the add camera command" />
        </section>
      </aside>

      <CameraViewer camera={open} onClose={() => setWatching(null)} />
    </div>
  )
}
