import { useState } from 'react'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { useNavigate, useParams } from 'react-router'
import { ChevronsRightIcon, PauseIcon, PlayIcon } from 'lucide-react'

import { useConfirm } from '@/components/Confirm'
import { DetailState } from '@/components/layout/DetailState'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PauseRolloutDialog, StartRolloutDialog } from '@/components/releases/ReleaseDialogs'
import { kindLabel, releaseName, rolloutHeadline } from '@/components/releases/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type Rollout, type RolloutDevice, type RolloutRing } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDeleteRelease, useDevices, useRelease, useRolloutAction } from '@/lib/queries'
import { formatAgo, formatBytes, formatDateTime, formatTime, formatWhen, zoneAbbr } from '@/lib/utils'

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
      return <Badge tone="success">Installed</Badge>
    case 'failed':
      return (
        <span className="inline-flex items-center gap-2" title={d.error ?? undefined}>
          <Badge tone="danger">Failed</Badge>
          {d.error ? <span className="text-muted-foreground">{d.error}</span> : null}
        </span>
      )
    case 'downloading':
      return <Badge tone="info">Downloading{d.progress !== null ? ` ${d.progress}%` : ''}</Badge>
    case 'installing':
      return <Badge tone="info">Installing</Badge>
    case 'offered':
      return <Badge tone="neutral">Offered</Badge>
    default:
      return <Badge tone="neutral">Waiting</Badge>
  }
}

function Rings({ rollout, target }: { rollout: Rollout; target: string }) {
  return (
    <section aria-label="Rings" className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3">
      {rollout.rings.map((ring, i) => {
        const s = ringState(rollout, ring)
        const pct = ring.devices ? (ring.installed / ring.devices) * 100 : 0
        const bar = s.label === 'Done' ? 'bg-success' : s.label === 'Soaking' || s.label === 'In progress' ? 'bg-info' : s.label === 'Paused' ? 'bg-warning' : 'bg-faint'
        return (
          <div key={ring.ring} className="flex flex-col gap-3 rounded-xl border border-border bg-card px-5 py-4">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-heading">Ring {ring.ring}</span>
              <Badge tone={s.tone === 'brand' ? 'info' : s.tone}>{s.label}</Badge>
            </div>
            <div className="-mt-2 text-[13.5px] text-muted-foreground">
              {ring.percent}% · {ring.devices} {ring.devices === 1 ? target.replace(/^sl-/, '') : `${target.replace(/^sl-/, '')}s`}
            </div>
            <div className="h-1.5 rounded-full bg-divider" role="progressbar" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100} aria-label={`Ring ${ring.ring} installed`}>
              <div className={`h-full rounded-full ${bar}`} style={{ width: `${s.label === 'Done' ? 100 : pct}%` }} />
            </div>
            <div className="text-[13px] text-muted-foreground">{ringNote(rollout, ring, i) || `${ring.installed} of ${ring.devices} installed`}</div>
          </div>
        )
      })}
    </section>
  )
}

/** Installed, failure rate, the install window and the soak, as one strip. */
function Stats({ rollout }: { rollout: Rollout }) {
  const tiles: { label: string; value: string; unit?: string; note: string; tone?: string }[] = [
    { label: 'Installed', value: String(rollout.installed), unit: `of ${rollout.total}`, note: rollout.failed ? `${rollout.failed} failed` : 'None failed', tone: rollout.failed ? 'text-destructive' : undefined },
    {
      label: 'Failure rate',
      value: rollout.failure_rate.toFixed(rollout.failure_rate % 1 ? 1 : 0),
      unit: '%',
      note: `Pauses itself at ${rollout.fail_percent}%`,
      tone: rollout.failure_rate >= rollout.fail_percent ? 'text-destructive' : 'text-success',
    },
    { label: 'Report within', value: String(rollout.install_minutes), unit: 'min', note: 'or it counts as failed' },
    {
      label: 'Soak',
      value: rollout.soak_minutes >= 60 && rollout.soak_minutes % 60 === 0 ? String(rollout.soak_minutes / 60) : String(rollout.soak_minutes),
      unit: rollout.soak_minutes >= 60 && rollout.soak_minutes % 60 === 0 ? 'h' : 'min',
      note: 'between rings',
    },
  ]
  return (
    <section aria-label="Rollout numbers" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] overflow-hidden rounded-xl border border-border">
      {tiles.map((t) => (
        <div key={t.label} className="flex flex-col gap-1.5 border-divider px-5 pt-3.5 pb-3 [&:not(:last-child)]:border-r">
          <div className="text-[12.5px] text-muted-foreground">{t.label}</div>
          <div className="text-[22px] leading-tight font-semibold tracking-[-0.02em] text-ink tabular-nums">
            {t.value}
            {t.unit ? <span className="ml-1 text-[13px] font-normal tracking-normal text-faint">{t.unit}</span> : null}
          </div>
          <div className={`text-[12.5px] ${t.tone ?? 'text-faint'}`}>{t.note}</div>
        </div>
      ))}
    </section>
  )
}

function RailRow({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[96px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className={`m-0 min-w-0 truncate text-foreground ${mono ? 'font-mono text-[13px]' : ''}`}>{children}</dd>
    </div>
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
  const fleet = useDevices(true, slug)
  const byHw = new Map((fleet.data ?? []).map((d) => [d.hardware_id, d]))

  const name = release.data ? releaseName(release.data) : '…'

  if (release.error || release.isPending) {
    return <DetailState error={release.error} what="release" back={{ to: paths.releases(slug), label: 'Back to releases' }} />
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
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="m-0 font-mono text-[26px] font-semibold tracking-[-0.02em] text-heading">{name}</h1>
            <Badge tone={head.tone === 'brand' ? 'info' : head.tone}>{ro?.state === 'rolling' ? 'In progress' : head.label}</Badge>
          </div>
          <div className="mt-1 text-muted-foreground">
            {[kindLabel[r.kind], r.channel, r.notes ? `${r.notes}.` : null, ro ? `Started ${formatWhen(ro.started_at)} by ${ro.started_by.split('@')[0]}.` : null]
              .filter(Boolean)
              .join(' · ')
              .replace('. · Started', '. Started')}
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          {ro?.state === 'rolling' ? (
            <Button variant="secondary" onClick={() => setPausing(true)}>
              <PauseIcon />
              Pause
            </Button>
          ) : null}
          {ro?.state === 'paused' ? (
            <Button disabled={act.isPending} onClick={() => run('resume')}>
              <PlayIcon />
              Resume
            </Button>
          ) : null}
          {ro?.state === 'rolling' && !lastRing ? (
            <Button
              variant="secondary"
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
              <ChevronsRightIcon />
              Skip the soak
            </Button>
          ) : null}
          {ro && (ro.state === 'rolling' || ro.state === 'paused') ? (
            <Button variant="danger-outline" onClick={() => setAborting(true)}>
              Abort
            </Button>
          ) : null}
          {!ro && r.status === 'verified' ? <Button onClick={() => setStarting(true)}>Start rollout</Button> : null}
        </div>
      </div>

      {act.error ? <Alert tone="danger">{errorMessage(act.error)}</Alert> : null}
      {r.status === 'rejected' ? (
        <Alert tone="danger">This upload was rejected: {r.problem ?? 'its hash or signature did not match'}. Upload it again.</Alert>
      ) : r.status === 'pending' ? (
        <Alert tone="warning">Waiting for the file. The CLI uploads it and asks Floor to check it.</Alert>
      ) : null}
      {ro?.state === 'paused' && ro.paused_reason ? <Alert tone="warning">Paused: {ro.paused_reason}</Alert> : null}

      {ro ? <Rings rollout={ro} target={r.target} /> : null}
      {ro ? <Stats rollout={ro} /> : null}

      {ro ? (
        <Card aria-labelledby="ro-devices" className="gap-0 overflow-hidden p-0">
          <div className="flex items-center justify-between border-b border-divider px-5 py-3.5">
            <h2 id="ro-devices" className="m-0 text-[15px] font-medium text-heading">
              Devices
            </h2>
            <span className="text-[13px] text-muted-foreground">
              {shownDevices.length} of {devices.length} shown
            </span>
          </div>
          {devices.length === 0 ? (
            <p className="m-0 px-5 py-4 text-[14px] text-subtle">No devices of this type on the {r.channel} channel.</p>
          ) : (
            <>
              <Table stackBelow={700} className="text-[14px]">
                <TableHeader>
                  <tr>
                    <TableHead className="pl-5">Device</TableHead>
                    <TableHead>Ring</TableHead>
                    <TableHead>From</TableHead>
                    <TableHead>State</TableHead>
                    <TableHead className="pr-5 text-right">When</TableHead>
                  </tr>
                </TableHeader>
                <TableBody>
                  {shownDevices.map((d) => {
                    const live = byHw.get(d.device)
                    return (
                      <TableRow key={d.device} className={live ? 'cursor-pointer hover:bg-inner' : undefined} onClick={live ? () => navigate(paths.device(r.project, live.id)) : undefined}>
                        <TableCell className="pl-5">
                          <span className="flex items-center gap-2.5">
                            <span aria-label={live?.online ? 'Online' : 'Offline'} className={`size-2 shrink-0 rounded-full ${live?.online ? 'bg-success' : 'border border-faint'}`} />
                            <span className="font-mono text-heading">{d.device}</span>
                          </span>
                        </TableCell>
                        <TableCell className="tabular-nums">{d.ring}</TableCell>
                        <TableCell className="font-mono">{d.from_version ?? '—'}</TableCell>
                        <TableCell>
                          {deviceState(d)}
                          {d.state === 'waiting' && live && !live.online && live.last_seen_at ? <span className="ml-2 text-muted-foreground">offline {formatAgo(live.last_seen_at, true).replace(' ago', '')}</span> : null}
                        </TableCell>
                        <TableCell className="pr-5 text-right text-muted-foreground tabular-nums">{d.state === 'waiting' ? '—' : formatTime(d.updated_at)}</TableCell>
                      </TableRow>
                    )
                  })}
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
      </div>

      <aside aria-label="About this release" className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        <section aria-labelledby="ro-artifact" className="flex flex-col">
          <h2 id="ro-artifact" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Artifact
          </h2>
          <dl className="m-0">
            <RailRow label="Kind">{kindLabel[r.kind]}</RailRow>
            <RailRow label="Size">{formatBytes(r.size_bytes)}</RailRow>
            <RailRow label="SHA-256" mono>
              <span title={r.sha256}>{r.sha256.slice(0, 8).replace(/(.{4})/g, '$1 ')}…</span>
            </RailRow>
            <RailRow label="Signed by" mono>
              {r.signed_by ?? <span className="font-sans text-subtle">{r.status === 'rejected' ? 'Not verified' : 'Waiting'}</span>}
            </RailRow>
            <RailRow label="Uploaded">
              <span title={`${formatDateTime(r.created_at)} by ${r.uploaded_by}`}>{formatWhen(r.created_at)}</span>
            </RailRow>
          </dl>
        </section>

        {r.timeline.length ? (
          <section aria-labelledby="ro-timeline" className="flex flex-col">
            <h2 id="ro-timeline" className="m-0 mb-2.5 text-[12px] font-medium text-faint">
              Timeline
            </h2>
            <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
              {r.timeline.slice(0, 8).map((e, i) => (
                <li key={`${e.at}${i}`} className="flex gap-3">
                  <span aria-hidden="true" className={`mt-[7px] size-2 shrink-0 rounded-full ${i === 0 && ro?.state === 'rolling' ? 'bg-info' : /fail|abort|paus/i.test(e.message) ? 'bg-warning' : /done|finish|complete|installed/i.test(e.message) ? 'bg-success' : 'bg-faint'}`} />
                  <div className="min-w-0">
                    <div className="text-heading">{e.message}</div>
                    <div className="text-[13px] text-muted-foreground">
                      {formatWhen(e.at)}
                      {e.actor ? ` · ${e.actor.split('@')[0]}` : ''}
                    </div>
                  </div>
                </li>
              ))}
            </ol>
          </section>
        ) : null}

        {finished ? (
          <section className="flex flex-col gap-2">
            <h2 className="m-0 text-[12px] font-medium text-faint">Danger zone</h2>
            <p className="m-0 text-muted-foreground">Deleting removes the file. Devices that installed it keep it.</p>
            <div>
              <Button size="sm" variant="danger-outline" onClick={() => setDeleting(true)}>
                Delete release
              </Button>
            </div>
          </section>
        ) : null}
      </aside>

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
    </div>
  )
}
