import { useState } from 'react'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { Link, useNavigate, useParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { DetailState } from '@/components/layout/DetailState'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PauseRolloutDialog, StartRolloutDialog } from '@/components/releases/ReleaseDialogs'
import { kindLabel, releaseName, rolloutHeadline } from '@/components/releases/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type ReleaseDetail, type Rollout, type RolloutDevice, type RolloutRing } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDeleteRelease, useRelease, useRolloutAction } from '@/lib/queries'
import { formatBytes, formatDateTime, formatTime, formatWhen, zoneAbbr } from '@/lib/utils'

function ringState(r: Rollout, ring: RolloutRing) {
  if (r.state === 'complete' || ring.ring < r.ring) return { label: 'Done', tone: 'success' as const }
  if (ring.ring > r.ring) return { label: 'Waiting', tone: 'neutral' as const }
  if (r.state === 'paused') return { label: 'Paused', tone: 'warning' as const }
  if (r.state === 'aborted') return { label: 'Aborted', tone: 'neutral' as const }
  if (r.soak_until) return { label: 'Soaking', tone: 'brand' as const }
  return { label: 'In progress', tone: 'brand' as const }
}

function ringNote(r: Rollout, ring: RolloutRing, index: number) {
  if (ring.ring > r.ring) {
    return r.state === 'rolling'
      ? `Starts after ring ${ring.ring - 1}${r.soak_minutes ? ` soaks ${r.soak_minutes} min` : ''}`
      : 'Not started'
  }
  const parts: string[] = []
  if (ring.in_progress) parts.push(`${ring.in_progress} installing`)
  if (ring.failed) parts.push(`${ring.failed} failed`)
  if (ring.ring === r.ring && r.soak_until) parts.push(`soak ends ${formatTime(r.soak_until)} ${zoneAbbr(new Date(r.soak_until))}`)
  if (!parts.length && (ring.ring < r.ring || r.state === 'complete')) {
    parts.push(r.soak_minutes && index < r.rings.length - 1 ? `Soaked ${r.soak_minutes} min` : 'All reported in')
  }
  return parts.join(' · ')
}

function deviceState(d: RolloutDevice) {
  switch (d.state) {
    case 'installed':
      return <span className="font-medium text-success">Installed {formatTime(d.updated_at)}</span>
    case 'failed':
      return (
        <span className="font-medium text-destructive" title={d.error ?? undefined}>
          Failed{d.error ? `: ${d.error}` : ''}
        </span>
      )
    case 'downloading':
      return (
        <span className="font-medium text-accent-foreground">
          Downloading{d.progress !== null ? ` ${d.progress}%` : ''}
        </span>
      )
    case 'installing':
      return <span className="font-medium text-accent-foreground">Installing</span>
    case 'offered':
      return <span className="text-subtle">Offered {formatTime(d.updated_at)}</span>
    default:
      return <span className="text-muted-foreground">Waiting</span>
  }
}

function Rings({ rollout }: { rollout: Rollout }) {
  return (
    <section aria-label="Rings" className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3">
      {rollout.rings.map((ring, i) => {
        const s = ringState(rollout, ring)
        const current = ring.ring === rollout.ring && rollout.state !== 'complete'
        return (
          <div
            key={ring.ring}
            className={`rounded-xl border bg-card px-4 py-3.5 ${current ? 'border-accent-border bg-active' : 'border-border'}`}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="text-[14px] font-medium text-heading">
                Ring {ring.ring} · {i === 0 && rollout.rings.length > 1 ? 'canary ' : ''}
                {ring.percent}%
              </span>
              <Badge tone={s.tone}>{s.label}</Badge>
            </div>
            <div className="mt-1 text-[22px] font-medium text-heading">
              {ring.installed} <span className="text-[14px] font-medium text-muted-foreground">of {ring.devices}</span>
            </div>
            <div className="text-[13px] text-muted-foreground">{ringNote(rollout, ring, i) || ' '}</div>
          </div>
        )
      })}
    </section>
  )
}

function FailureCard({ rollout }: { rollout: Rollout }) {
  const rate = rollout.failure_rate
  // Room past the auto-pause line, but never past 100%.
  const scale = Math.min(100, Math.max(rollout.fail_percent * 4, 20))
  return (
    <Card aria-labelledby="ro-fail">
      <CardHeader>
        <CardTitle id="ro-fail">Failure rate</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-2 text-[14px]">
        <div className="text-[28px] font-medium text-heading">{rate.toFixed(1)}%</div>
        <div className="text-subtle">
          {rollout.failed} failed of {rollout.attempted} attempted
        </div>
        <div className="relative mt-2 h-2 rounded bg-divider" aria-hidden="true">
          <div
            className={`h-full rounded ${rate >= rollout.fail_percent ? 'bg-destructive' : 'bg-brand'}`}
            style={{ width: `${Math.min(100, (rate / scale) * 100)}%` }}
          />
          <div
            className="absolute -top-1 h-4 w-0.5 bg-warning"
            style={{ left: `${(rollout.fail_percent / scale) * 100}%` }}
          />
        </div>
        <div className="flex justify-between text-[13px] text-muted-foreground">
          <span>0%</span>
          <span>auto-pause at {rollout.fail_percent}%</span>
          <span>{scale}%</span>
        </div>
        <p className="m-0 text-muted-foreground">
          A failure is a device that doesn't report the new version within {rollout.install_minutes} minutes, or
          reports an error.
        </p>
      </CardContent>
    </Card>
  )
}

function ArtifactCard({ release }: { release: ReleaseDetail }) {
  const rows: [string, React.ReactNode][] = [
    ['Kind', kindLabel[release.kind]],
    ['Size', formatBytes(release.size_bytes)],
    [
      'SHA-256',
      <span key="sha" className="font-mono" title={release.sha256}>
        {release.sha256.slice(0, 4)}…{release.sha256.slice(-4)}
      </span>,
    ],
    [
      'Signed by',
      release.signed_by ? (
        <span key="sig">
          <span className="font-mono">{release.signed_by}</span> (P-256){' '}
          <span className="font-medium text-success">verified</span>
        </span>
      ) : release.status === 'rejected' ? (
        <span key="sig" className="font-medium text-destructive">
          not verified
        </span>
      ) : (
        <span key="sig" className="text-subtle">
          waiting for the upload
        </span>
      ),
    ],
    ['Channel', release.channel],
    ['Uploaded', `${formatDateTime(release.created_at)} by ${release.uploaded_by}`],
  ]
  return (
    <Card aria-labelledby="ro-artifact">
      <CardHeader>
        <CardTitle id="ro-artifact">Artifact</CardTitle>
      </CardHeader>
      <CardContent>
        <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-[14px]">
          {rows.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-subtle">{k}</dt>
              <dd className="m-0 text-heading">{v}</dd>
            </div>
          ))}
        </dl>
        {release.notes ? <p className="m-0 mt-3 text-[14px] text-foreground">{release.notes}</p> : null}
      </CardContent>
    </Card>
  )
}

export function ReleaseRollout() {
  const { slug = '', id = '' } = useParams()
  const navigate = useNavigate()
  const release = useRelease(slug, id)
  const act = useRolloutAction()
  const remove = useDeleteRelease()
  const confirm = useConfirm()
  useDocumentTitle(release.data ? releaseName(release.data) : 'Release')
  usePaneCrumb(release.data ? releaseName(release.data) : undefined)
  const [starting, setStarting] = useState(false)
  const [pausing, setPausing] = useState(false)
  const [aborting, setAborting] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [showAll, setShowAll] = useState(false)

  const name = release.data ? releaseName(release.data) : '…'
  const crumb = (
    <div className="text-[14px] text-muted-foreground">
      <Link to={paths.releases(slug)} className="text-subtle no-underline">
        Releases
      </Link>{' '}
      / {name}
      {release.data?.rollout ? ' / Rollout' : ''}
    </div>
  )

  if (release.error || release.isPending) {
    return <DetailState crumb={crumb} error={release.error} what="release" back={{ to: paths.releases(slug), label: 'Back to releases' }} />
  }

  const r = release.data
  const ro = r.rollout
  const head = rolloutHeadline(ro)
  const devices = [...r.devices].sort((a, b) => b.ring - a.ring || b.updated_at.localeCompare(a.updated_at))
  const shownDevices = showAll ? devices : devices.slice(0, 12)
  const lastRing = ro ? ro.ring >= ro.rings.length : true
  const finished = !ro || ro.state === 'complete' || ro.state === 'aborted'

  const run = (action: 'resume' | 'advance') => act.mutate({ slug: r.project, id: r.id, action })

  return (
    <>
      {crumb}
      <div className="-mt-2 flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="m-0 text-[28px] font-medium text-heading">{name}</h1>
            <Badge tone={head.tone}>{head.label}</Badge>
          </div>
          <div className="mt-0.5 text-subtle">
            {[
              ro ? `${ro.total} ${r.target} devices` : null,
              `${r.channel} channel`,
              ro ? `started ${formatWhen(ro.started_at)} by ${ro.started_by}` : null,
            ]
              .filter(Boolean)
              .join(' · ')}
          </div>
        </div>
        <div className="flex flex-wrap gap-2.5">
          {ro && (ro.state === 'rolling' || ro.state === 'paused') ? (
            <Button variant="danger-outline" onClick={() => setAborting(true)}>
              Abort
            </Button>
          ) : null}
          {ro?.state === 'rolling' ? (
            <Button variant="secondary" onClick={() => setPausing(true)}>
              Pause
            </Button>
          ) : null}
          {ro?.state === 'paused' ? (
            <Button disabled={act.isPending} onClick={() => run('resume')}>
              Resume
            </Button>
          ) : null}
          {ro?.state === 'rolling' && !lastRing ? (
            <Button
              disabled={act.isPending}
              onClick={() => {
                const cur = ro.rings.find((x) => x.ring === ro.ring)
                const next = ro.rings.find((x) => x.ring === ro.ring + 1)
                void confirm({
                  title: `Start ring ${ro.ring + 1} now?`,
                  description: `${releaseName(r)} goes to ${next?.devices ?? 'the next'} more device${next?.devices === 1 ? '' : 's'} without waiting out the ${ro.soak_minutes}-minute soak.${cur ? ` Ring ${cur.ring}: ${cur.installed} installed, ${cur.failed} failed, ${cur.in_progress} in progress.` : ''}`,
                  confirmLabel: `Start ring ${ro.ring + 1}`,
                  destructive: false,
                  onConfirm: () => act.mutateAsync({ slug: r.project, id: r.id, action: 'advance' }),
                })
              }}
            >
              Start ring {ro.ring + 1} now
            </Button>
          ) : null}
          {!ro && r.status === 'verified' ? <Button onClick={() => setStarting(true)}>Start rollout</Button> : null}
          {finished ? (
            <Button variant="danger-outline" onClick={() => setDeleting(true)}>
              Delete release
            </Button>
          ) : null}
        </div>
      </div>

      {act.error ? <Alert tone="danger">{errorMessage(act.error)}</Alert> : null}
      {r.status === 'rejected' ? (
        <Alert tone="danger">This upload was rejected: {r.problem ?? 'its hash or signature did not match'}. Upload it again.</Alert>
      ) : r.status === 'pending' ? (
        <Alert tone="warning">Waiting for the file. The CLI uploads it and asks Floor to check it.</Alert>
      ) : null}
      {ro?.state === 'paused' && ro.paused_reason ? (
        <Alert tone="warning">Paused: {ro.paused_reason}</Alert>
      ) : null}

      {ro ? <Rings rollout={ro} /> : null}

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(420px,100%),1fr))] gap-4">
        {ro ? <FailureCard rollout={ro} /> : null}
        <ArtifactCard release={r} />
      </div>

      {ro ? (
        <Card aria-labelledby="ro-devices" className="overflow-hidden">
          <CardHeader>
            <CardTitle id="ro-devices">Devices</CardTitle>
          </CardHeader>
          {devices.length === 0 ? (
            <CardContent>
              <p className="m-0 text-[14px] text-subtle">No devices of this type on the {r.channel} channel.</p>
            </CardContent>
          ) : (
            <>
              <Table stackBelow={700} className="text-[14px]">
                <TableHeader>
                  <tr>
                    <TableHead>Device</TableHead>
                    <TableHead>Ring</TableHead>
                    <TableHead>From</TableHead>
                    <TableHead>State</TableHead>
                  </tr>
                </TableHeader>
                <TableBody>
                  {shownDevices.map((d) => (
                    <TableRow key={d.device}>
                      <TableCell>
                        <span className="font-mono text-heading">{d.device}</span>
                        {d.name && d.name !== d.device ? <div className="text-muted-foreground">{d.name}</div> : null}
                      </TableCell>
                      <TableCell>{d.ring}</TableCell>
                      <TableCell className="font-mono">{d.from_version ?? '—'}</TableCell>
                      <TableCell>{deviceState(d)}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
              {devices.length > shownDevices.length ? (
                <div className="border-t border-divider px-5 py-3">
                  <Button variant="ghost" size="sm" onClick={() => setShowAll(true)}>
                    Show all {devices.length} devices
                  </Button>
                </div>
              ) : null}
            </>
          )}
        </Card>
      ) : null}

      {r.timeline.length ? (
        <Card aria-labelledby="ro-timeline">
          <CardHeader>
            <CardTitle id="ro-timeline">Timeline</CardTitle>
          </CardHeader>
          <CardContent>
            <ol className="m-0 list-none p-0 text-[14px]">
              {r.timeline.map((e, i) => (
                <li key={`${e.at}${i}`} className="flex gap-4 border-b border-divider py-2 last:border-b-0">
                  <span className="w-24 shrink-0 font-mono text-subtle">{formatWhen(e.at)}</span>
                  <span className="text-foreground">
                    {e.message}
                    {e.actor ? <span className="text-muted-foreground"> · {e.actor}</span> : null}
                  </span>
                </li>
              ))}
            </ol>
          </CardContent>
        </Card>
      ) : null}

      <StartRolloutDialog release={r} open={starting} onOpenChange={setStarting} />
      <PauseRolloutDialog release={r} open={pausing} onOpenChange={setPausing} />
      <ConfirmDialog
        open={aborting}
        onOpenChange={setAborting}
        title={`Abort the rollout of ${name}?`}
        description="Devices that haven't started are told to forget the offer. Devices that installed it keep it; to undo, roll out the previous version."
        confirmLabel="Abort rollout"
        onConfirm={() => act.mutateAsync({ slug: r.project, id: r.id, action: 'abort' })}
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${name}?`}
        description="The file is removed from storage. Devices that installed it keep it."
        confirmLabel="Delete release"
        onConfirm={async () => {
          await remove.mutateAsync({ slug: r.project, id: r.id })
          navigate(paths.releases(r.project))
        }}
      />
    </>
  )
}
