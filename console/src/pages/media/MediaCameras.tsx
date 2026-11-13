import { useEffect, useState } from 'react'

import { CameraViewer } from '@/components/media/CameraViewer'
import { cameraStatus, formatKbps } from '@/components/media/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { projectColor } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { type Camera, errorMessage, type ViewerLease } from '@/lib/api'
import { useCameras, useMediaOverview, useProjects, useViewerLeases } from '@/lib/queries'

function Chip({ tone, children }: { tone: 'plain' | 'success' | 'warning' | 'neutral' | 'danger'; children: React.ReactNode }) {
  const styles = {
    plain: 'border-border bg-white text-heading',
    success: 'border-success-border bg-success-bg text-success',
    warning: 'border-warning-border bg-warning-bg text-warning',
    neutral: 'border-border bg-muted text-foreground',
    danger: 'border-destructive-border bg-destructive-bg text-destructive',
  }
  return <span className={`rounded-full border px-3 py-1 text-[13px] font-semibold ${styles[tone]}`}>{children}</span>
}

function viewers(n: number) {
  return `${n} viewer${n === 1 ? '' : 's'}`
}

/** Road lines on an empty tile, as in the design, so a dark tile reads as a camera view. */
function TileArt() {
  return (
    <svg viewBox="0 0 160 90" preserveAspectRatio="none" aria-hidden="true" className="absolute inset-0 size-full">
      <path d="M58 90 L76 38 M102 90 L84 38 M0 38 H160" stroke="#2C3A48" fill="none" />
    </svg>
  )
}

function CameraTile({ camera, onOpen }: { camera: Camera; onOpen: () => void }) {
  const pushing = camera.status === 'live' || camera.status === 'weak'
  const weak = camera.status === 'weak'
  const offline = camera.status === 'offline'
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label={`Watch ${camera.label || camera.name}, ${cameraStatus[camera.status].label}`}
      className={`relative flex aspect-video cursor-pointer items-center justify-center overflow-hidden rounded-[10px] border-0 p-0 text-left font-[inherit] ${pushing ? 'bg-[#1B2430]' : 'bg-[#2A3440]'} ${weak ? 'outline-2 -outline-offset-2 outline-[#F79009]' : ''} ${offline ? 'outline-2 -outline-offset-2 outline-[#F04438]' : ''} focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2`}
    >
      {pushing ? <TileArt /> : null}
      <span className="absolute top-2 left-2 max-w-[calc(100%-5.5rem)] truncate rounded-md bg-[rgba(5,9,25,0.6)] px-2 py-0.5 text-xs font-semibold text-white">
        <span className="font-mono" style={{ color: '#C4B5FD' }}>
          {camera.project}
        </span>{' '}
        {camera.label || camera.name}
      </span>
      {camera.status === 'live' ? (
        <span className="absolute top-2 right-2 flex items-center gap-1.5 rounded-md bg-[rgba(5,9,25,0.6)] px-1.5 py-0.5 text-[11px] font-bold text-white">
          <span className="size-[7px] rounded-full bg-[#32D583]" />
          LIVE
        </span>
      ) : weak ? (
        <span className="absolute top-2 right-2 rounded-md bg-[#FDB022] px-1.5 py-0.5 text-[11px] font-bold text-[#1F1300]">WEAK</span>
      ) : offline ? (
        <span className="absolute top-2 right-2 rounded-md bg-[#F04438] px-1.5 py-0.5 text-[11px] font-bold text-white">OFFLINE</span>
      ) : camera.status === 'starting' ? (
        <span className="absolute top-2 right-2 rounded-md bg-[rgba(5,9,25,0.6)] px-1.5 py-0.5 text-[11px] font-bold text-white">STARTING</span>
      ) : null}
      {pushing ? (
        <span className={`absolute bottom-2 left-2 font-mono text-[11px] ${weak ? 'text-[#FEC84B]' : 'text-[#E5EAEE]'}`}>
          {camera.bitrate_kbps !== null ? `${formatKbps(camera.bitrate_kbps)} · ` : ''}
          {viewers(camera.readers)}
        </span>
      ) : (
        <span className="px-4 text-center text-xs text-[#CBD5DC]">
          {offline
            ? 'Asked to push for over 30 s and not publishing: the device or its uplink is down'
            : camera.status === 'starting'
              ? 'Asked to push; waiting for the stream'
              : camera.on_demand
                ? 'Idle · starts pushing when someone opens it'
                : 'Idle'}
        </span>
      )}
    </button>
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
  return (
    <div className="rounded-[10px] border border-divider px-3 py-2.5 text-[13px]">
      <div className="flex justify-between gap-2">
        <span className="font-bold text-heading">{lease.viewer || lease.held_by}</span>
        <span className={`font-semibold whitespace-nowrap ${lease.pinned ? 'text-foreground' : 'text-accent-foreground'}`}>
          {lease.pinned ? 'Pinned' : `${left} s left`}
        </span>
      </div>
      <div className="text-muted-foreground">
        <span className="font-mono" style={{ color: projectColor(lease.project) }}>
          {lease.project}
        </span>{' '}
        · {lease.cameras.map((c) => labels.get(`${lease.project}/${c.name}`) ?? c.label ?? c.name).join(', ')}
      </div>
      {lease.viewer && lease.held_by !== lease.viewer ? (
        <div className="text-muted-foreground">by {lease.held_by}</div>
      ) : null}
    </div>
  )
}

export function MediaCameras() {
  const overview = useMediaOverview()
  const cameras = useCameras()
  const leases = useViewerLeases()
  const projects = useProjects()
  const [project, setProject] = useState('')
  const [watching, setWatching] = useState<string | null>(null)

  const all = cameras.data ?? []
  const shown = all.filter((c) => !project || c.project === project)
  const count = (st: string) => shown.filter((c) => c.status === st).length
  const labels = new Map(all.map((c) => [`${c.project}/${c.name}`, c.label || c.name]))
  const o = overview.data
  const open = all.find((c) => c.id === watching) ?? null
  const shownLeases = (leases.data ?? []).filter((l) => !project || l.project === project)

  return (
    <>
      <PageHeader
        title="Media"
        description="Cameras push SRT to Floor's MediaMTX only while someone holds a viewer lease; browsers watch over WebRTC."
        actions={
          <Select
            aria-label="Project"
            value={project}
            onValueChange={setProject}
            className="min-w-40"
            options={[
              { value: '', label: 'All projects' },
              ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
            ]}
          />
        }
      />

      {o && !o.mediamtx ? (
        <Alert tone="warning">MediaMTX isn't answering, so camera states may be out of date and nobody can watch.</Alert>
      ) : null}

      {o ? (
        <div className="flex flex-wrap items-center gap-2">
          {/* With a project picked, the chips count that project's cameras, like the grid. */}
          <Chip tone="plain">{project ? shown.length : o.cameras} cameras</Chip>
          <Chip tone="success">{project ? count('live') : o.live} live</Chip>
          <Chip tone="neutral">{project ? count('idle') : o.idle} idle</Chip>
          {(project ? count('weak') : o.weak) ? (
            <Chip tone="warning">{project ? count('weak') : o.weak} weak signal</Chip>
          ) : null}
          {(project ? count('offline') : o.offline) ? (
            <Chip tone="danger">{project ? count('offline') : o.offline} offline</Chip>
          ) : null}
          <span className="p-1 text-[13px] text-subtle">
            {project ? '' : `In ${formatKbps(o.in_kbps)} · `}
            {viewers(project ? shown.reduce((n, c) => n + c.readers, 0) : o.readers)}
            {(project ? shown.filter((c) => c.record).length : o.recording)
              ? ` · ${project ? shown.filter((c) => c.record).length : o.recording} recording`
              : ''}
          </span>
        </div>
      ) : null}

      <div className="flex flex-wrap items-start gap-4">
        <section aria-label="Cameras" className="min-w-0 flex-[999_1_600px]">
          {cameras.error ? (
            <Card className="p-5 text-destructive">{errorMessage(cameras.error)}</Card>
          ) : cameras.isPending ? (
            <p className="m-0 text-muted-foreground">Loading cameras…</p>
          ) : shown.length === 0 ? (
            <Card className="p-5 text-[13px] text-subtle">
              {all.length === 0 ? (
                <>
                  No cameras yet. Add one with{' '}
                  <span className="font-mono">floor media add &lt;project&gt; &lt;name&gt; --device &lt;id&gt; --stream cam1</span>
                  ; try it without hardware using <span className="font-mono">floor devices simulate &lt;project&gt; --camera ffmpeg</span>.
                </>
              ) : (
                'No cameras in this project.'
              )}
            </Card>
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-3">
              {shown.map((c) => (
                <CameraTile key={c.id} camera={c} onOpen={() => setWatching(c.id)} />
              ))}
            </div>
          )}
        </section>

        <Card aria-labelledby="mc-leases" className="flex flex-[1_1_320px] flex-col gap-3 px-5 py-4.5">
          <div>
            <h2 id="mc-leases" className="m-0 text-base font-bold text-heading">
              Viewer leases
            </h2>
            <p className="m-0 mt-0.5 text-[13px] text-muted-foreground">
              Viewers renew every 30 s. A camera stops pushing 30 s after its last lease ends, which saves site uplink.
            </p>
          </div>
          {leases.error ? (
            <p className="m-0 text-[13px] text-destructive">{errorMessage(leases.error)}</p>
          ) : shownLeases.length === 0 ? (
            <p className="m-0 text-[13px] text-subtle">Nobody is watching right now.</p>
          ) : (
            shownLeases.map((l) => <LeaseRow key={l.id} lease={l} labels={labels} />)
          )}
        </Card>
      </div>

      <CameraViewer camera={open} onClose={() => setWatching(null)} />
    </>
  )
}
