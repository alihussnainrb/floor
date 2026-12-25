import { CctvIcon, EyeIcon, PlusIcon, VideoOffIcon } from 'lucide-react'
import { useEffect, useState } from 'react'

import { RailRow, RailSection } from '@/components/layout/Rail'
import { AddCameraDialog } from '@/components/media/AddCameraDialog'
import { CameraViewer } from '@/components/media/CameraViewer'
import { formatKbps } from '@/components/media/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { CopyBlock } from '@/components/CopyBlock'
import { site } from '@/components/devices/shared'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadErrorCard } from '@/components/layout/LoadError'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { type Camera, type ViewerLease } from '@/lib/api'
import { useCameras, useDevicesNamed, useMediaOverview, useSuperAdmin, useViewerLeases } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatTime, initials } from '@/lib/utils'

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
      ? `${camera.device} or its connection is down`
      : camera.status === 'starting'
        ? `Waiting for ${camera.device} to send`
        : camera.on_demand
          ? 'Starts when someone opens it'
          : 'Not sending'
  return (
    <div className="flex flex-col gap-2">
      <button
        type="button"
        onClick={onOpen}
        aria-label={`Watch ${camera.label || camera.name}, ${st.label}`}
        className="group relative flex aspect-video cursor-pointer items-center justify-center overflow-hidden rounded-xl border border-border bg-card p-0 text-left font-[inherit] transition-colors hover:border-[color-mix(in_oklab,var(--ink)_18%,var(--border))] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
      >
        {offline ? (
          <span className="flex flex-col items-center gap-2 text-[13.5px] text-muted-foreground">
            <VideoOffIcon className="size-5" aria-hidden="true" />
            {camera.live_since ? `No picture since ${formatTime(camera.live_since)}` : 'No picture'}
          </span>
        ) : (
          <span className="flex flex-col items-center gap-2 text-[13.5px] text-muted-foreground">
            <CctvIcon className={`size-6 ${pushing ? 'text-success' : 'text-faint'}`} aria-hidden="true" />
            <span className="opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100">Watch</span>
          </span>
        )}
        <span className="absolute top-2.5 left-2.5">
          <Badge tone={st.tone}>
            {camera.status === 'live' ? <span className="mr-1 inline-block size-1.5 rounded-full bg-current" aria-hidden="true" /> : null}
            {st.label}
          </Badge>
        </span>
        {camera.readers ? (
          <span className="absolute top-2.5 right-2.5 flex items-center gap-1 rounded-md bg-muted px-1.5 py-0.5 text-[12px] text-heading">
            <EyeIcon className="size-3.5" aria-label="Watching" />
            {camera.readers}
          </span>
        ) : null}
        {pushing ? (
          <span className="absolute inset-x-3 bottom-2.5 truncate font-mono text-[11.5px] text-faint">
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

export function MediaCameras() {
  // The page's project; the overview counts every project's cameras (super admins only), so with one set
  // the chips count its cameras instead, like the grid.
  const project = useProjectSlug()
  const overview = useMediaOverview(useSuperAdmin() === true)
  const cameras = useCameras(true, project)
  const leases = useViewerLeases(project)
  const [watching, setWatching] = useState<string | null>(null)
  const [adding, setAdding] = useState(false)

  const all = cameras.data ?? []
  const shown = all.filter((c) => !project || c.project === project)
  const count = (st: string) => shown.filter((c) => c.status === st).length
  const labels = new Map(all.map((c) => [`${c.project}/${c.name}`, c.label || c.name]))
  const o = overview.data
  const open = all.find((c) => c.id === watching) ?? null
  const shownLeases = (leases.data ?? []).filter((l) => !project || l.project === project)
  const fleet = useDevicesNamed(
    project ?? '',
    shown.map((c) => c.device),
  )
  const siteOf = (hw: string) => {
    const d = fleet.get(hw)
    return d ? (site(d) ?? '') : undefined
  }

  const recording = shown.filter((c) => c.record)
  const keepDays = [...new Set(recording.map((c) => c.record_days))]

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Cameras"
          description="Live video from your sites. A camera sends only while someone watches, and nobody outside the project can."
          actions={
            project && shown.length ? (
              <Button onClick={() => setAdding(true)}>
                <PlusIcon />
                Add a camera
              </Button>
            ) : null
          }
        />

        {o && o.needed && !o.mediamtx ? (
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
          {cameras.isLoadingError ? (
            <LoadErrorCard error={cameras.error} what="the cameras" />
          ) : cameras.isPending ? (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-5">
              {[0, 1].map((i) => (
                <div key={i} className="aspect-video animate-pulse rounded-xl bg-muted" />
              ))}
            </div>
          ) : shown.length === 0 ? (
            <EmptyState
              icon={CctvIcon}
              title="No cameras yet"
              action={
                project ? (
                  <Button onClick={() => setAdding(true)}>
                    <PlusIcon />
                    Add a camera
                  </Button>
                ) : null
              }
            >
              Add one with the device it's plugged into. It shows up here at once and sends video when someone opens it.
            </EmptyState>
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-x-5 gap-y-6">
              {shown.map((c) => (
                <CameraTile key={c.id} camera={c} site={siteOf(c.device)} onOpen={() => setWatching(c.id)} />
              ))}
            </div>
          )}
        </section>
      </div>

      <aside aria-label="About cameras" className="rail">
        <RailSection title="Watching now">
          {leases.isPending ? (
            <Skeleton className="h-4 w-40" />
          ) : leases.isLoadingError ? (
            <p className="m-0 text-muted-foreground">Couldn&apos;t load it.</p>
          ) : shownLeases.length === 0 ? (
            <p className="m-0 text-muted-foreground">Nobody. A camera stops sending 30 seconds after its last viewer leaves.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col gap-3 p-0">
              {shownLeases.map((l) => (
                <LeaseRow key={l.id} lease={l} labels={labels} />
              ))}
            </ul>
          )}
        </RailSection>

        {shown.length ? (
          <RailSection title="Cameras">
            <dl className="m-0">
              <RailRow label="Live">
                {count('live') + count('weak')} of {shown.length}
                {count('weak') ? <span className="text-warning"> · {count('weak')} weak</span> : null}
              </RailRow>
              <RailRow label="Recording">
                {recording.length ? `${recording.length} of ${shown.length}, kept ${keepDays.length === 1 ? `${keepDays[0]} days` : 'per camera'}` : 'Off'}
              </RailRow>
              {o ? <RailRow label="Server">{o.mediamtx ? 'MediaMTX, healthy' : <span className="text-destructive">MediaMTX not answering</span>}</RailRow> : null}
            </dl>
          </RailSection>
        ) : null}

        <RailSection title="Try it without hardware">
          <CopyBlock text={`floor devices simulate ${project ?? '<project>'} --camera ffmpeg`} label="the simulate command" />
        </RailSection>
      </aside>

      {adding && project ? <AddCameraDialog slug={project} cameras={shown} onClose={() => setAdding(false)} /> : null}
      <CameraViewer camera={open} onClose={() => setWatching(null)} />
    </div>
  )
}
