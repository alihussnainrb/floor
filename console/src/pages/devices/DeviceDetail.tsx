import { useQuery } from '@tanstack/react-query'
import { CheckIcon, EllipsisIcon, SendIcon, SquareTerminalIcon } from 'lucide-react'
import { useState } from 'react'
import { usePaneCrumb, usePaneStepper } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { Link, useNavigate, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CommandsCard, ConfigCard, SendCommandDialog } from '@/components/devices/Control'
import { deviceOrder } from '@/pages/devices/DevicesFleet'
import { ConnectionBar, connectionStory, HealthTiles, reportedAgo } from '@/components/devices/Health'
import { fieldLabel, reading } from '@/components/devices/typeText'
import { DevicePositionCard } from '@/components/devices/PositionCards'
import { DeviceStatusBadge, site } from '@/components/devices/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { PageSkeleton, Skeleton } from '@/components/ui/skeleton'
import { api, ApiError, type ConnectSession, type Device, type DeviceUpdate, errorMessage } from '@/lib/api'
import {
  useApproveDevice,
  useDeleteDevice,
  useDevice,
  useDeviceCommands,
  useDeviceConnection,
  useDeviceUpdates,
  useDevices,
  useRevokeDevice,
  useSendCommand,
  useUpdateDevice,
} from '@/lib/queries'
import { paths } from '@/lib/paths'
import { cn, formatAgo, formatDate, formatDuration, formatWhen } from '@/lib/utils'

const UPDATE_STATE: Record<DeviceUpdate['state'], string> = {
  waiting: 'Waiting its turn',
  offered: 'Offered',
  downloading: 'Downloading',
  installing: 'Installing',
  installed: 'Installed',
  failed: 'Failed',
}

/** What Floor sent this device, newest first: each release, and how it went on this one. */
function UpdateHistory({ device }: { device: Device }) {
  const updates = useDeviceUpdates(device.project, device.id)
  const list = (updates.data ?? []).slice(0, 5)
  return (
    <section aria-labelledby="dd-updates" className="flex flex-col">
      <h2 id="dd-updates" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
        Update history
      </h2>
      {updates.error ? (
        <p className="m-0 text-destructive">{errorMessage(updates.error)}</p>
      ) : updates.isPending ? (
        <Skeleton className="my-2 h-3 w-32" />
      ) : list.length === 0 ? (
        <p className="m-0 text-subtle">No release has been rolled out to it yet.</p>
      ) : (
        <dl className="m-0">
          {list.map((u) => (
            <div key={u.release} className="flex min-h-8 items-baseline gap-3 py-1">
              <dt className="w-[92px] shrink-0 truncate">
                <Link to={paths.release(device.project, u.release)} className="font-mono text-[13px] text-foreground no-underline hover:text-brand">
                  {u.version}
                </Link>
              </dt>
              <dd className={cn('m-0 min-w-0 truncate', u.state === 'failed' ? 'text-destructive' : 'text-muted-foreground')} title={u.error ?? undefined}>
                {u.state === 'installed' ? formatWhen(u.updated_at) : u.state === 'downloading' && u.progress ? `Downloading, ${u.progress}%` : UPDATE_STATE[u.state]}
              </dd>
            </div>
          ))}
        </dl>
      )}
    </section>
  )
}

/** Edits name, type and site, from the rail's Edit. */
function EditDetailsDialog({ device, open, onOpenChange }: { device: Device; open: boolean; onOpenChange: (o: boolean) => void }) {
  const update = useUpdateDevice(device.project, device.id)
  const [name, setName] = useState(device.name)
  const [kind, setKind] = useState(device.kind)
  const [siteValue, setSiteValue] = useState(site(device) ?? '')
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Edit {device.hardware_id}</DialogTitle>
          <DialogDescription>The name and site show in the device list and on the map.</DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-3"
          onSubmit={async (e) => {
            e.preventDefault()
            const ok = await update
              .mutateAsync({ name: name.trim(), kind: kind.trim(), labels: { ...device.labels, site: siteValue.trim() || undefined } })
              .catch(() => null)
            if (ok) onOpenChange(false)
          }}
        >
          <Field label="Name" htmlFor="dd-name">
            <Input id="dd-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Optional" />
          </Field>
          <Field label="Type" htmlFor="dd-kind">
            <Input id="dd-kind" value={kind} onChange={(e) => setKind(e.target.value)} placeholder="sl-gateway" className="font-mono" />
          </Field>
          <Field label="Site" htmlFor="dd-site" hint="e.g. Gulberg III, Lahore.">
            <Input id="dd-site" value={siteValue} onChange={(e) => setSiteValue(e.target.value)} />
          </Field>
          {update.error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(update.error)}</p> : null}
          <DialogFooter>
            <Button type="button" variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={update.isPending}>
              {update.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function ConnectionCard({ slug, id }: { slug: string; id: string }) {
  const history = useDeviceConnection(slug, id)
  const story = history.data ? connectionStory(history.data) : null
  return (
    <Card aria-labelledby="dd-uptime" className="gap-0 p-0">
      <div className="flex flex-wrap items-start justify-between gap-2 border-b border-divider px-4 py-3.5">
        <div>
          <h2 id="dd-uptime" className="m-0 text-[14px] font-medium text-heading">
            Connection, last 24 h
          </h2>
          {story ? <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">{story.story}</p> : null}
        </div>
        {story ? <Badge tone={story.pct >= 99 ? 'success' : story.pct >= 90 ? 'warning' : 'danger'}>{story.share}</Badge> : null}
      </div>
      <div className="px-4 pt-4 pb-3.5">
        {history.error ? (
          <p className="m-0 text-[14px] text-destructive">{errorMessage(history.error)}</p>
        ) : history.data ? (
          <ConnectionBar history={history.data} />
        ) : (
          <div className="h-[44px] animate-pulse rounded-md bg-muted" />
        )}
      </div>
    </Card>
  )
}

/** The readings its type declares, last 24 h, one sparkline each. */
function TelemetryPanel({ device }: { device: Device }) {
  const catalog = useQuery({ queryKey: ['projects', device.project, 'telemetry', 'catalog'], queryFn: () => api.telemetryCatalog(device.project) })
  const fields = (catalog.data?.fields ?? []).filter((f) => !device.kind || f.types.includes(device.kind)).slice(0, 4)
  return (
    <Card aria-labelledby="dd-tel" className="gap-0 p-0">
      <div className="flex items-center justify-between border-b border-divider px-4 py-3">
        <h2 id="dd-tel" className="m-0 text-[14px] font-medium text-heading">
          Telemetry
        </h2>
        <Link to={`${paths.telemetry(device.project)}?group=device${device.kind ? `&type=${encodeURIComponent(device.kind)}` : ""}`} className="text-[13.5px] text-muted-foreground no-underline hover:text-ink">
          All readings
        </Link>
      </div>
      {catalog.isPending ? (
        <div className="m-4 h-24 animate-pulse rounded-md bg-muted" />
      ) : fields.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-subtle">
          {device.kind ? (
            <>
              The <span className="font-mono">{device.kind}</span> type declares no readings yet.{' '}
              <Link to={paths.types(device.project)}>Add them to the type</Link>.
            </>
          ) : (
            'Give it a type to see its readings here.'
          )}
        </p>
      ) : (
        <ul className="m-0 list-none p-0">
          {fields.map((f) => (
            <Reading key={f.name} device={device} field={f.name} type={f.type} />
          ))}
        </ul>
      )}
    </Card>
  )
}

function Reading({ device, field, type }: { device: Device; field: string; type: string }) {
  const q = useQuery({
    queryKey: ['projects', device.project, 'telemetry', 'device', device.hardware_id, field],
    queryFn: () => api.telemetryQuery(device.project, { field, agg: 'avg', devices: [device.hardware_id], range: '24h' }),
    refetchInterval: 60_000,
  })
  const points = q.data?.groups[0]?.points ?? []
  const last = points.length ? points[points.length - 1][1] : null
  return (
    <li className="flex items-center gap-4 border-t border-divider px-4 py-3 first:border-t-0">
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13.5px] text-muted-foreground">{fieldLabel(field, q.data?.unit)}</div>
        <div className="font-medium text-ink tabular-nums">{last === null ? (q.isPending ? '…' : 'No readings') : reading(last, type, q.data?.unit)}</div>
      </div>
      {/* A yes or no has no shape worth drawing when it never changed. */}
      {type === 'bool' && points.every((p) => p[1] === points[0][1]) ? null : <Sparkline points={points} />}
    </li>
  )
}

function Sparkline({ points }: { points: [number, number][] }) {
  if (points.length < 2) return null
  const w = 132
  const h = 34
  const xs = points.map((p) => p[0])
  const ys = points.map((p) => p[1])
  const x0 = Math.min(...xs)
  const x1 = Math.max(...xs)
  const y0 = Math.min(...ys)
  const y1 = Math.max(...ys)
  const d = points
    .map((p, i) => `${i ? 'L' : 'M'}${(((p[0] - x0) / (x1 - x0 || 1)) * w).toFixed(1)},${(h - 3 - ((p[1] - y0) / (y1 - y0 || 1)) * (h - 6)).toFixed(1)}`)
    .join(' ')
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true" className="shrink-0">
      <path d={d} fill="none" stroke="var(--brand)" strokeWidth="1.6" strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  )
}

interface Happening {
  at: string
  dot: string
  text: string
  sub?: string
}

/** What happened to it lately: drops, commands, joining. */
function EventsPanel({ device }: { device: Device }) {
  const history = useDeviceConnection(device.project, device.id)
  const commands = useDeviceCommands(device.project, device.hardware_id)
  const start = history.data ? new Date(history.data.from).getTime() : 0
  const list: Happening[] = []
  for (const s of history.data?.segments ?? []) {
    if (s.online || new Date(s.from).getTime() <= start) continue
    const ongoing = new Date(s.to).getTime() >= new Date(history.data!.to).getTime() - 60_000
    list.push({
      at: s.from,
      dot: 'var(--warning)',
      text: ongoing ? 'Went offline' : `Dropped off, back ${formatDuration(Math.round((new Date(s.to).getTime() - new Date(s.from).getTime()) / 1000))} later`,
      sub: s.reason ?? undefined,
    })
  }
  for (const c of commands.data ?? []) {
    list.push({
      at: c.sent_at,
      dot: c.status === 'acked' ? 'var(--success)' : c.status === 'sent' ? 'var(--info)' : 'var(--destructive)',
      text: `${c.sent_by.split('@')[0]} sent ${c.name}`,
      sub: c.error ?? { sent: 'waiting for an answer', acked: 'answered', failed: 'failed', timed_out: 'no answer in time' }[c.status],
    })
  }
  if (device.approved_at) list.push({ at: device.approved_at, dot: 'var(--faint)', text: `Let in${device.approved_by ? ` by ${device.approved_by.split('@')[0]}` : ''}` })
  list.sort((a, b) => b.at.localeCompare(a.at))
  return (
    <Card aria-labelledby="dd-events" className="gap-0 p-0">
      <div className="flex items-center justify-between border-b border-divider px-4 py-3">
        <h2 id="dd-events" className="m-0 text-[14px] font-medium text-heading">
          Recent events
        </h2>
        <Link to={`${paths.logs(device.project)}?q=${encodeURIComponent(device.hardware_id)}`} className="text-[13.5px] text-muted-foreground no-underline hover:text-ink">
          Logs
        </Link>
      </div>
      {list.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-subtle">{history.isPending ? 'Looking…' : 'Nothing in the last day.'}</p>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-4 px-4 py-4">
          {list.slice(0, 5).map((e, i) => (
            <li key={i} className="flex gap-3">
              <span aria-hidden="true" className="mt-[7px] size-2 shrink-0 rounded-full" style={{ background: e.dot }} />
              <div className="min-w-0">
                <div className="truncate text-heading">{e.text}</div>
                <div className="truncate text-[13px] text-muted-foreground">
                  {formatWhen(e.at)}
                  {e.sub ? ` · ${e.sub}` : ''}
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

function bytes(n: number) {
  return n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`
}

function sessionLine(c: ConnectSession) {
  if (!c.ended_at) return c.connected_at ? 'Open now' : 'Ringing'
  if (!c.connected_at) return c.end_reason ? c.end_reason[0].toUpperCase() + c.end_reason.slice(1) : 'Never connected'
  const secs = Math.round((new Date(c.ended_at).getTime() - new Date(c.connected_at).getTime()) / 1000)
  return `${formatDuration(Math.max(secs, 1))} · ${c.end_reason ?? 'ended'} · ${bytes(c.bytes_in)} in, ${bytes(c.bytes_out)} out`
}

/** Floor Connect sessions on this device, as audit rows: who, when, how long, how it ended. */
function SessionsCard({ device }: { device: Device }) {
  const sessions = useQuery({
    queryKey: ['connect-sessions', device.project, device.hardware_id],
    queryFn: () => api.connectSessions(device.project, device.hardware_id),
    refetchInterval: 15_000,
  })
  return (
    <Card aria-labelledby="dd-sessions" className="gap-0 p-0">
      <div className="flex items-center justify-between border-b border-divider px-4 py-3">
        <h2 id="dd-sessions" className="m-0 text-[14px] font-medium text-heading">
          Terminal sessions
        </h2>
        <span className="text-[13.5px] text-muted-foreground">Floor Connect</span>
      </div>
      {sessions.error ? (
        <p className="m-0 px-4 py-4 text-[14px] text-destructive">{errorMessage(sessions.error)}</p>
      ) : !sessions.data?.length ? (
        <p className="m-0 px-4 py-4 text-[14px] text-subtle">
          {sessions.isPending ? 'Looking…' : (
            <>
              Nobody has opened a shell on it yet. Use Connect above, or <span className="font-mono text-[13px]">floor connect {device.project}/{device.hardware_id}</span>.
            </>
          )}
        </p>
      ) : (
        <ul className="m-0 flex list-none flex-col divide-y divide-divider p-0">
          {sessions.data.slice(0, 6).map((c) => (
            <li key={c.id} className="flex items-center gap-3 px-4 py-3">
              <span aria-hidden="true" className="flex size-7 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground">
                <SquareTerminalIcon className="size-4" />
              </span>
              <div className="min-w-0 flex-1">
                <div className="truncate text-heading">
                  {c.actor.split('@')[0]} opened a shell
                </div>
                <div className="truncate text-[13px] text-muted-foreground">{sessionLine(c)}</div>
              </div>
              <span className="shrink-0 text-[13px] text-muted-foreground">{formatWhen(c.started_at)}</span>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

function RailRow({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex min-h-8 items-baseline gap-3 py-1">
      <dt className="w-[92px] shrink-0 text-muted-foreground">{label}</dt>
      <dd className={cn('m-0 min-w-0 truncate text-foreground', mono && 'font-mono text-[13px]')}>{children}</dd>
    </div>
  )
}

export function DeviceDetail() {
  const { slug = '', id = '' } = useParams()
  const navigate = useNavigate()
  const device = useDevice(slug, id)
  const approve = useApproveDevice()
  const revoke = useRevokeDevice()
  const del = useDeleteDevice()
  const [revoking, setRevoking] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [commanding, setCommanding] = useState(false)
  const [rebooting, setRebooting] = useState(false)
  const [editing, setEditing] = useState(false)
  const command = useSendCommand(device.data?.project ?? '', device.data?.hardware_id ?? '')
  useDocumentTitle(device.data?.hardware_id ?? 'Device')
  usePaneCrumb(device.data?.hardware_id)
  const siblings = useDevices(true, slug)
  const list = (siblings.data ?? []).filter((x) => x.status !== 'pending').sort(deviceOrder)
  const at = list.findIndex((x) => x.id === id)
  usePaneStepper(
    at < 0
      ? undefined
      : { index: at + 1, total: list.length, prev: at > 0 ? paths.device(slug, list[at - 1].id) : undefined, next: at < list.length - 1 ? paths.device(slug, list[at + 1].id) : undefined },
  )

  if (device.isPending) return <PageSkeleton />
  // A device from another project isn't one of this project's pages.
  const elsewhere = !!device.data && !!slug && device.data.project !== slug
  if (device.error || elsewhere) {
    const notFound = elsewhere || (device.error instanceof ApiError && device.error.status === 404)
    return (
      <div className="flex flex-col items-start gap-3">
        <h1 className="m-0 text-[28px] font-medium">{notFound ? 'Device not found' : "Couldn't load device"}</h1>
        <p className="m-0 text-subtle">{notFound ? 'It may have been deleted, or it belongs to another project.' : errorMessage(device.error)}</p>
        <Button variant="secondary" asChild>
          <Link to={paths.devices(slug)}>Back to devices</Link>
        </Button>
      </div>
    )
  }

  const d = device.data
  // A failed revoke shows in its confirm dialog.
  const error = approve.error

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <div className="flex flex-col gap-4 @min-[600px]/pane:flex-row @min-[600px]/pane:items-start @min-[600px]/pane:justify-between">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="m-0 text-[24px] font-semibold tracking-[-0.022em]">{d.hardware_id}</h1>
              <DeviceStatusBadge device={d} />
            </div>
            <div className="mt-1 text-muted-foreground">
              {[d.name === d.hardware_id ? '' : d.name, site(d)].filter(Boolean).join(' · ') || 'No name or site yet'}
              <span className="ml-2 font-mono text-[12.5px] text-faint">{d.mqtt_topics}</span>
            </div>
          </div>
          <div className="flex shrink-0 flex-wrap items-center gap-2 max-sm:flex-row-reverse max-sm:justify-end">
            {d.status === 'active' ? (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="icon" aria-label="More actions">
                    <EllipsisIcon />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem disabled={!d.online} onSelect={() => setRebooting(true)}>
                    Reboot
                  </DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => void navigator.clipboard?.writeText(`floor connect ${d.project}/${d.hardware_id}`)}>
                    Copy CLI command
                  </DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => setEditing(true)}>Edit details</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => setRevoking(true)} className="text-destructive">
                    Revoke
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            ) : null}
            {d.status === 'pending' ? (
              <>
                <Button variant="danger-outline" onClick={() => setRevoking(true)}>
                  Reject
                </Button>
                <Button onClick={() => approve.mutate(d)} disabled={approve.isPending}>
                  <CheckIcon />
                  {approve.isPending ? 'Letting in…' : 'Let in'}
                </Button>
              </>
            ) : null}
            {d.status === 'active' ? (
              <>
                <Button variant="secondary" disabled={!d.online} title={d.online ? undefined : 'Commands need it connected'} onClick={() => setCommanding(true)}>
                  <SendIcon />
                  Send command
                </Button>
                <Button
                  disabled={!d.online}
                  title={d.online ? 'Open a shell on it through Floor Connect' : 'It answers once it’s online'}
                  onClick={() => navigate(paths.deviceConnect(d.project, d.id))}
                >
                  <SquareTerminalIcon />
                  Connect
                </Button>
              </>
            ) : null}
          </div>
        </div>
        {d.status === 'pending' && !d.claim_code_registered ? (
          <Alert tone="warning">
            <p className="m-0">
              <strong>Its claim code isn't one you registered.</strong> Let it in only if this fingerprint matches the one on the device's label or console:{' '}
              <span className="font-mono break-all">{d.key_fingerprint}</span>
            </p>
          </Alert>
        ) : null}
        {error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(error)}</p> : null}

        {d.status === 'active' ? (
          <>
            <section aria-labelledby="dd-health" className="flex flex-col gap-3">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h2 id="dd-health" className="m-0 text-[14px] font-medium text-heading">
                  Health
                </h2>
                <span className="text-[13.5px] text-muted-foreground">{reportedAgo(d).replace(/^r/, 'R')}</span>
              </div>
              <HealthTiles device={d} />
            </section>
            <ConnectionCard slug={d.project} id={d.id} />
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(340px,100%),1fr))] gap-4">
              <TelemetryPanel device={d} />
              <EventsPanel device={d} />
            </div>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(340px,100%),1fr))] gap-4">
              <ConfigCard device={d} />
              <CommandsCard device={d} />
            </div>
            <SessionsCard device={d} />
          </>
        ) : null}
        <DevicePositionCard device={d} />
      </div>

      <aside aria-label="About this device" className="rail">
        <section aria-labelledby="dd-details" className="flex flex-col">
          <div className="mb-1.5 flex items-center justify-between">
            <h2 id="dd-details" className="m-0 text-[12px] font-medium text-faint">
              Details
            </h2>
            <button type="button" onClick={() => setEditing(true)} className="cursor-pointer border-0 bg-transparent p-0 text-[13px] text-muted-foreground hover:text-ink">
              Edit
            </button>
          </div>
          <dl className="m-0">
            <RailRow label="Type" mono>
              {d.kind || <span className="font-sans text-faint">None</span>}
            </RailRow>
            <RailRow label="Firmware">{d.firmware_version ?? <span className="text-faint">Unknown</span>}</RailRow>
            <RailRow label="Site">{site(d) ?? <span className="text-faint">None</span>}</RailRow>
            {d.name && d.name !== d.hardware_id ? <RailRow label="Name">{d.name}</RailRow> : null}
            <RailRow label="Last seen">{d.online ? 'Now' : d.last_seen_at ? formatAgo(d.last_seen_at) : 'Never'}</RailRow>
            <RailRow label="Joined">{formatDate(d.claimed_at)}</RailRow>
            {d.claim_code_hint ? (
              <RailRow label="Claimed">
                with <span className="font-mono text-[13px]">{d.claim_code_hint}</span>
              </RailRow>
            ) : null}
          </dl>
        </section>

        <section aria-labelledby="dd-ident" className="flex flex-col">
          <h2 id="dd-ident" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Identity
          </h2>
          <dl className="m-0">
            <RailRow label="Device ID" mono>
              <span title={d.id}>{d.id}</span>
            </RailRow>
            <RailRow label="Key" mono>
              <span title={`${d.key_fingerprint} (P-256)`}>{d.key_fingerprint}</span>
            </RailRow>
            <RailRow label="Token">
              {d.status !== 'active' ? "Can't get tokens" : d.last_token_at ? `Renews hourly · ${d.token_count} issued` : 'Not requested yet'}
            </RailRow>
            <RailRow label="Topics" mono>
              {d.mqtt_topics}
            </RailRow>
            <RailRow label="Video path" mono>
              {d.project}/{d.hardware_id}
            </RailRow>
          </dl>
        </section>

        <UpdateHistory device={d} />

        <section aria-labelledby="dd-danger" className="flex flex-col gap-2">
          <h2 id="dd-danger" className="m-0 text-[12px] font-medium text-faint">
            Danger zone
          </h2>
          <p className="m-0 text-muted-foreground">
            {d.status === 'revoked' ? 'Deleting removes its record.' : 'Revoking stops it connecting at once. Deleting removes its record.'}
          </p>
          <div className="mt-1 flex gap-2">
            {d.status === 'active' ? (
              <Button size="sm" variant="danger-outline" onClick={() => setRevoking(true)}>
                Revoke
              </Button>
            ) : null}
            <Button size="sm" variant="ghost" onClick={() => setDeleting(true)}>
              Delete
            </Button>
          </div>
        </section>
      </aside>

      <EditDetailsDialog key={`${d.name}|${d.kind}|${site(d)}|${editing}`} device={d} open={editing} onOpenChange={setEditing} />
      <ConfirmDialog
        open={revoking}
        onOpenChange={setRevoking}
        title={`${d.status === 'pending' ? 'Reject' : 'Revoke'} ${d.hardware_id}?`}
        description="It can't get new tokens; its current token stops working within the hour. To return, it must claim again and be approved."
        confirmLabel={d.status === 'pending' ? 'Reject device' : 'Revoke device'}
        onConfirm={() => revoke.mutateAsync({ id: d.id, project: d.project, reject: d.status === 'pending' })}
      />
      <SendCommandDialog device={d} open={commanding} onOpenChange={setCommanding} />
      <ConfirmDialog
        open={rebooting}
        onOpenChange={setRebooting}
        title={`Reboot ${d.hardware_id}?`}
        description="Sends the reboot command. The device goes offline for as long as it takes to restart."
        confirmLabel="Reboot"
        onConfirm={() => command.mutateAsync({ name: 'reboot', timeout_secs: 60 })}
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${d.hardware_id}?`}
        description="The device record is removed. If it still has its key it can claim again and land in the approval queue. This can't be undone."
        confirmLabel="Delete device"
        typeToConfirm={d.hardware_id}
        onConfirm={async () => {
          await del.mutateAsync(d)
          navigate(paths.devices(d.project), { replace: true })
        }}
      />
    </div>
  )
}
