import { useState } from 'react'
import { useDocumentTitle } from '@/lib/media'
import { Link, useNavigate, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CommandsCard, ConfigCard, SendCommandDialog } from '@/components/devices/Control'
import { ConnectionBar, connectionSummary, HealthTiles, reportedAgo } from '@/components/devices/Health'
import { DevicePositionCard } from '@/components/devices/PositionCards'
import { DeviceStatusBadge, site } from '@/components/devices/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { ApiError, type Device, errorMessage } from '@/lib/api'
import {
  useApproveDevice,
  useDeleteDevice,
  useDevice,
  useDeviceConnection,
  useReleases,
  useRevokeDevice,
  useSendCommand,
  useUpdateDevice,
} from '@/lib/queries'
import { paths } from '@/lib/paths'
import { formatDate, formatWhen } from '@/lib/utils'

const ROLLOUT_LABEL = { rolling: 'Rolling out', paused: 'Paused', complete: 'Complete', aborted: 'Aborted' } as const

/** Releases for this kind of device in its project, newest first, and which one it runs. */
function UpdatesCard({ device }: { device: Device }) {
  const releases = useReleases(true, device.project)
  const mine = (releases.data ?? [])
    .filter((r) => r.project === device.project && r.target === device.kind)
    .slice(0, 6)
  return (
    <Card aria-labelledby="dd-updates">
      <CardHeader>
        <CardTitle id="dd-updates">Update history</CardTitle>
        <Link to={paths.releases(device.project)} className="text-[14px] font-medium">
          Releases
        </Link>
      </CardHeader>
      <CardContent>
        {releases.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : releases.error ? (
          <p role="alert" className="m-0 text-[14px] text-destructive">
            {errorMessage(releases.error)}
          </p>
        ) : mine.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">
            No releases for {device.kind || 'this kind of device'} yet.
          </p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0 text-[14px]">
            {mine.map((r) => (
              <li key={r.id} className="flex items-center justify-between gap-3 border-t border-divider py-2 first:border-t-0">
                <div className="min-w-0">
                  <Link to={paths.release(r.project, r.id)} className="font-mono font-medium">
                    {r.version}
                  </Link>{' '}
                  <span className="text-muted-foreground">
                    {r.kind} · {formatDate(r.created_at)}
                  </span>
                </div>
                {r.kind === 'firmware' && device.firmware_version === r.version ? (
                  <Badge tone="success">Installed</Badge>
                ) : r.rollout ? (
                  <Badge tone={r.rollout.state === 'paused' || r.rollout.state === 'aborted' ? 'warning' : 'neutral'}>
                    {ROLLOUT_LABEL[r.rollout.state]}
                  </Badge>
                ) : (
                  <Badge tone="neutral">Not rolled out</Badge>
                )}
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  )
}

function DetailsCard({ device }: { device: Device }) {
  const update = useUpdateDevice(device.project, device.id)
  const [name, setName] = useState(device.name)
  const [kind, setKind] = useState(device.kind)
  const [siteValue, setSiteValue] = useState(site(device) ?? '')
  const dirty = name !== device.name || kind !== device.kind || siteValue !== (site(device) ?? '')

  return (
    <Card aria-labelledby="dd-details">
      <CardHeader>
        <CardTitle id="dd-details">Details</CardTitle>
        {dirty ? (
          <Button
            size="sm"
            disabled={update.isPending}
            onClick={() =>
              update.mutate({
                name: name.trim(),
                kind: kind.trim(),
                labels: { ...device.labels, site: siteValue.trim() || undefined },
              })
            }
          >
            {update.isPending ? 'Saving…' : 'Save'}
          </Button>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
          <Field label="Name" htmlFor="dd-name">
            <Input id="dd-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Optional" />
          </Field>
          <Field label="Type" htmlFor="dd-kind">
            <Input id="dd-kind" value={kind} onChange={(e) => setKind(e.target.value)} placeholder="ESP32 gateway" />
          </Field>
        </div>
        <Field label="Site" htmlFor="dd-site" hint="Shown in the fleet list, e.g. Gulberg III, Lahore.">
          <Input id="dd-site" value={siteValue} onChange={(e) => setSiteValue(e.target.value)} />
        </Field>
        {update.error ? (
          <p className="m-0 text-[14px] text-destructive">{errorMessage(update.error)}</p>
        ) : null}
      </CardContent>
    </Card>
  )
}

function ConnectionCard({ slug, id }: { slug: string; id: string }) {
  const history = useDeviceConnection(slug, id)
  return (
    <Card aria-labelledby="dd-uptime" className="gap-2 px-5 py-4">
      <div className="flex flex-wrap justify-between gap-2">
        <h2 id="dd-uptime" className="m-0 text-base font-medium text-heading">
          Connection, last 24 h
        </h2>
        {history.data ? <span className="text-[14px] text-subtle">{connectionSummary(history.data)}</span> : null}
      </div>
      {history.error ? (
        <p className="m-0 text-[14px] text-destructive">{errorMessage(history.error)}</p>
      ) : history.data ? (
        <ConnectionBar history={history.data} />
      ) : (
        <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
      )}
    </Card>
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
  const command = useSendCommand(device.data?.project ?? '', device.data?.hardware_id ?? '')
  useDocumentTitle(device.data?.hardware_id ?? 'Device')

  if (device.isPending) return <p className="text-muted-foreground">Loading device…</p>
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
    <>
      <div className="text-[14px] text-muted-foreground">
        <Link to={paths.devices(d.project)} className="text-subtle no-underline hover:text-primary">
          Devices
        </Link>{' '}
        / {d.hardware_id}
      </div>
      <div className="-mt-2 flex flex-wrap items-start justify-between gap-4">
        <div className="flex min-w-0 flex-col gap-3.5">
          <div>
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="m-0 font-mono text-[26px] font-semibold tracking-[-0.02em]">{d.hardware_id}</h1>
              <DeviceStatusBadge device={d} detail />
            </div>
            <div className="mt-1 text-muted-foreground">
              {[d.name, site(d)].filter(Boolean).join(' · ') || 'No name or site yet'}
              <span className="ml-2 font-mono text-[12px] text-faint">
                {d.project}/{d.hardware_id}/#
              </span>
            </div>
          </div>
          {/* Its properties as chips, the way the design lays out an item. */}
          <dl className="m-0 flex flex-wrap gap-x-6 gap-y-3">
            {[
              { label: 'Type', value: d.kind || 'None', dot: 'var(--info)' },
              { label: 'Firmware', value: d.firmware_version ?? 'Unknown', dot: 'var(--violet)' },
              { label: 'Last seen', value: d.online ? 'Now' : d.last_seen_at ? formatWhen(d.last_seen_at) : 'Never', dot: d.online ? 'var(--success)' : 'var(--faint)' },
              { label: 'Joined', value: formatDate(d.claimed_at), dot: 'var(--faint)' },
            ].map((p) => (
              <div key={p.label} className="flex flex-col gap-1.5">
                <dt className="text-[12px] text-muted-foreground">{p.label}</dt>
                <dd className="m-0 flex h-7 items-center gap-2 rounded-full border border-border bg-[color-mix(in_oklab,var(--ink)_2%,transparent)] px-2.5 text-[13px] whitespace-nowrap text-foreground">
                  <span aria-hidden="true" className="size-[7px] rounded-full" style={{ background: p.dot }} />
                  {p.value}
                </dd>
              </div>
            ))}
          </dl>
        </div>
        <div className="flex flex-wrap gap-2.5">
          {d.status !== 'revoked' ? (
            <Button variant="danger-outline" onClick={() => setRevoking(true)}>
              {d.status === 'pending' ? 'Reject' : 'Revoke'}
            </Button>
          ) : null}
          {d.status === 'pending' ? (
            <Button onClick={() => approve.mutate(d)} disabled={approve.isPending}>
              {approve.isPending ? 'Letting in…' : 'Let in'}
            </Button>
          ) : null}
          {d.status === 'active' ? (
            <>
              <Button
                variant="secondary"
                disabled={!d.online}
                aria-describedby={d.online ? undefined : 'dd-offline'}
                onClick={() => setRebooting(true)}
              >
                Reboot
              </Button>
              <Button
                disabled={!d.online}
                aria-describedby={d.online ? undefined : 'dd-offline'}
                onClick={() => setCommanding(true)}
              >
                Send command
              </Button>
            </>
          ) : null}
        </div>
      </div>
      {d.status === 'active' && !d.online ? (
        <p id="dd-offline" className="-mt-3 m-0 text-right text-[14px] text-muted-foreground">
          The device is offline{d.last_seen_at ? ` (last seen ${formatWhen(d.last_seen_at)})` : ''}; commands need it connected.
        </p>
      ) : null}
      {d.status === 'pending' && !d.claim_code_registered ? (
        <Alert tone="warning">
          <p className="m-0">
            <strong>Its claim code isn't one you registered.</strong> Let it in only if this
            fingerprint matches the one on the device's label or console:{' '}
            <span className="font-mono break-all">{d.key_fingerprint}</span>
          </p>
        </Alert>
      ) : null}
      {error ? <p className="m-0 text-[14px] text-destructive">{errorMessage(error)}</p> : null}

      {d.status === 'active' ? (
        <>
          <div className="-mb-2 flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="m-0 text-base font-medium text-heading">Health</h2>
            <span className="text-[14px] text-subtle">{reportedAgo(d)}</span>
          </div>
          <HealthTiles device={d} />
          <ConnectionCard slug={d.project} id={d.id} />
        </>
      ) : null}

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(460px,100%),1fr))] gap-4">
        <Card aria-labelledby="dd-ident">
          <CardHeader>
            <CardTitle id="dd-ident">Identity</CardTitle>
          </CardHeader>
          <CardContent>
            <dl className="m-0 grid grid-cols-[140px_1fr] gap-x-3 gap-y-2 text-[14px]">
              <dt className="text-muted-foreground">Device ID</dt>
              <dd className="m-0 font-mono break-all">{d.id}</dd>
              <dt className="text-muted-foreground">Key fingerprint</dt>
              <dd className="m-0 font-mono break-all">{d.key_fingerprint} (P-256)</dd>
              <dt className="text-muted-foreground">Token</dt>
              <dd className="m-0">
                {d.status !== 'active'
                  ? "Can't get tokens"
                  : d.last_token_at
                    ? `Renews hourly · last issued ${formatWhen(d.last_token_at)} · ${d.token_count} issued`
                    : 'Not requested yet'}
              </dd>
              <dt className="text-muted-foreground">Allowed topics</dt>
              <dd className="m-0 font-mono">{d.mqtt_topics}</dd>
              <dt className="text-muted-foreground">Video path</dt>
              <dd className="m-0 font-mono">
                {d.project}/{d.hardware_id}
              </dd>
              <dt className="text-muted-foreground">Firmware</dt>
              <dd className="m-0 font-mono">{d.firmware_version ?? '—'}</dd>
              <dt className="text-muted-foreground">Claimed</dt>
              <dd className="m-0">
                {formatDate(d.claimed_at)}
                {d.claim_code_hint
                  ? ` with code ${d.claim_code_hint} (${d.claim_code_registered ? 'pre-registered' : 'not registered'})`
                  : ''}
                {d.approved_by ? `, approved by ${d.approved_by}` : ''}
              </dd>
            </dl>
          </CardContent>
        </Card>

        <DetailsCard key={`${d.name}|${d.kind}|${site(d)}`} device={d} />
        <DevicePositionCard device={d} />

        {d.status === 'active' ? (
          <>
            <ConfigCard device={d} />
            <CommandsCard device={d} />
          </>
        ) : null}
        <UpdatesCard device={d} />
      </div>

      <Card className="flex-row flex-wrap items-center justify-between gap-4 border-destructive-border px-5 py-[18px]">
        <div className="flex-[1_1_300px]">
          <h2 className="m-0 text-base font-medium">Delete this device</h2>
          <p className="m-0 mt-0.5 text-subtle">
            Removes it from Floor. If it still has its key it can claim again and land in the
            approval queue.
          </p>
        </div>
        <Button variant="danger-outline" onClick={() => setDeleting(true)}>
          Delete device
        </Button>
      </Card>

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
        description="The device record is removed. This can't be undone."
        confirmLabel="Delete device"
        typeToConfirm={d.hardware_id}
        onConfirm={async () => {
          await del.mutateAsync(d)
          navigate(paths.devices(d.project), { replace: true })
        }}
      />
    </>
  )
}
