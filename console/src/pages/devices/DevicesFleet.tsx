import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'

import { ClaimCodesDialog } from '@/components/devices/ClaimCodesDialog'
import { AdmitDialog } from '@/pages/devices/Provisioning'
import { DeviceStatusBadge, shortFingerprint, site } from '@/components/devices/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { useConfirm } from '@/components/Confirm'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { type Device, type EnrollmentGroup, api, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useApproveDevice, useDevices, useRevokeDevice } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

function Chip({
  tone,
  children,
}: {
  tone: 'plain' | 'success' | 'warning' | 'brand' | 'neutral'
  children: React.ReactNode
}) {
  const styles = {
    plain: 'border-border bg-transparent text-heading',
    success: 'border-success-border bg-success-bg text-success',
    warning: 'border-warning-border bg-warning-bg text-warning',
    brand: 'border-accent-border bg-accent text-accent-foreground',
    neutral: 'border-border bg-muted text-foreground',
  }
  return (
    <span className={`inline-flex h-7 items-center rounded-full border px-2.5 text-[12.5px] font-medium ${styles[tone]}`}>
      {children}
    </span>
  )
}

/** One claim: its own pending state and error, so the other rows stay usable. */
function QueueRow({ d, groups }: { d: Device; groups: EnrollmentGroup[] }) {
  const [reviewing, setReviewing] = useState(false)
  const approve = useApproveDevice()
  const revoke = useRevokeDevice()
  const confirm = useConfirm()
  // A failed reject shows in its confirm dialog.
  const error = approve.error
  return (
    <TableRow>
      <TableCell className="py-3">
        <Link to={paths.device(d.project, d.id)} className="font-mono text-heading no-underline hover:text-primary">
          {d.hardware_id}
        </Link>
        <div className="text-muted-foreground">
          {[d.kind, site(d)].filter(Boolean).join(' · ') || 'No details yet'}
        </div>
        {error ? (
          <div role="alert" className="mt-1 text-destructive">
            {errorMessage(error)}
          </div>
        ) : null}
      </TableCell>
      <TableCell>
        {d.claim_code_hint ? <span className="font-mono">{d.claim_code_hint}</span> : '—'}{' '}
        {d.claim_code_registered ? (
          <span className="font-medium text-success">pre-registered</span>
        ) : (
          <span className="font-medium text-warning">not registered</span>
        )}
      </TableCell>
      <TableCell className="font-mono">{shortFingerprint(d.key_fingerprint)}</TableCell>
      <TableCell className="text-subtle">{formatWhen(d.claimed_at)}</TableCell>
      <TableCell data-actions>
        <div className="flex justify-end gap-2">
          <Button
            variant="danger-outline"
            size="sm"
            disabled={approve.isPending || revoke.isPending}
            aria-label={`Reject ${d.hardware_id}`}
            onClick={() =>
              confirm({
                title: `Reject ${d.hardware_id}?`,
                description: 'Its key is refused from now on. A device that should be here has to claim again with a new key.',
                confirmLabel: 'Reject device',
                onConfirm: () => revoke.mutateAsync({ id: d.id, project: d.project, reject: true }),
              })
            }
          >
            {revoke.isPending ? 'Rejecting…' : 'Reject'}
          </Button>
          {d.claim_code_registered ? (
            <Button
              size="sm"
              disabled={approve.isPending || revoke.isPending}
              aria-label={`Let in ${d.hardware_id}`}
              onClick={() => approve.mutate(d)}
            >
              {approve.isPending ? 'Letting in…' : 'Let in'}
            </Button>
          ) : (
            // An unknown code: compare the fingerprint, pick its group, then let it in.
            <Button size="sm" variant="secondary" aria-label={`Review ${d.hardware_id}`} onClick={() => setReviewing(true)}>
              Review
            </Button>
          )}
          {reviewing ? <AdmitDialog d={d} groups={groups} onClose={() => setReviewing(false)} /> : null}
        </div>
      </TableCell>
    </TableRow>
  )
}

function ApprovalQueue({ pending, slug }: { pending: Device[]; slug: string }) {
  // The enrollment groups a device can be let into (Provisioning sets them up).
  const groups = useQuery({ queryKey: ['projects', slug, 'provisioning', 'groups'], queryFn: () => api.enrollmentGroups(slug), enabled: !!slug })
  const approve = useApproveDevice()
  const confirm = useConfirm()
  const matched = pending.filter((d) => d.claim_code_registered)
  return (
    <Card aria-labelledby="df-claims" className="overflow-hidden border-warning-border">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider bg-warning-bg px-4 py-3">
        <div className="flex flex-[1_1_360px] items-start gap-3">
          <span aria-hidden="true" className="mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border-[1.5px] border-warning">
            <span className="size-1.5 rounded-full bg-warning" />
          </span>
          <div className="min-w-0">
          <h2 id="df-claims" className="m-0 flex items-center gap-2 text-[14px] font-medium">
            Waiting to join <span className="font-normal text-faint">{pending.length}</span>
          </h2>
          <p className="m-0 text-[13px] text-subtle">
            These devices made their own key and asked to join. Pre-registered codes match a label
            you printed; check the rest by their fingerprint before letting them in.
          </p>
          </div>
        </div>
        {matched.length > 1 ? (
          <Button
            size="sm"
            onClick={() => {
              // A retry after a partial failure carries on where it stopped.
              const done = new Set<string>()
              void confirm({
                title: `Let in ${matched.length} matched devices?`,
                description: `Each presented a claim code you registered: ${matched
                  .map((d) => d.hardware_id)
                  .join(', ')}. They can connect as soon as they're in.`,
                confirmLabel: `Let in ${matched.length}`,
                destructive: false,
                onConfirm: async () => {
                  for (const d of matched) {
                    if (done.has(d.id)) continue
                    await approve.mutateAsync(d)
                    done.add(d.id)
                  }
                },
              })
            }}
          >
            Let in {matched.length} matched
          </Button>
        ) : null}
      </div>
      <Table stackBelow={860} className="text-[14px]">
        <TableHeader className="bg-card">
          <tr>
            <TableHead>Device</TableHead>
            <TableHead>Claim code</TableHead>
            <TableHead>Key fingerprint</TableHead>
            <TableHead>Requested</TableHead>
            <TableHead>
              <span className="sr-only">Decision</span>
            </TableHead>
          </tr>
        </TableHeader>
        <TableBody>
          {pending.map((d) => (
            <QueueRow key={d.id} d={d} groups={groups.data ?? []} />
          ))}
        </TableBody>
      </Table>
    </Card>
  )
}

export function DevicesFleet() {
  const scoped = useProjectSlug()
  const devices = useDevices(true, scoped)
  const [codesOpen, setCodesOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [params] = useSearchParams()
  const [kind, setKind] = useState(() => params.get('type') ?? '')
  const [status, setStatus] = useState(() => params.get('status') ?? '')

  const all = (devices.data ?? []).filter((d) => !scoped || d.project === scoped)
  const pending = all.filter((d) => d.status === 'pending')
  const kinds = [...new Set(all.map((d) => d.kind).filter(Boolean))].sort()
  const q = query.trim().toLowerCase()
  const rows = all.filter(
    (d) =>
      d.status !== 'pending' &&
      (!q ||
        d.hardware_id.toLowerCase().includes(q) ||
        (site(d) ?? '').toLowerCase().includes(q) ||
        (d.firmware_version ?? '').toLowerCase().includes(q)) &&
      (!kind || d.kind === kind) &&
      (!status || d.status === status),
  )

  return (
    <>
      <PageHeader
        title="Devices"
        description="Controllers and cameras that sign in to this project. Each gets 1-hour tokens for its own MQTT topics and video paths only."
        actions={
          <Button variant="secondary" onClick={() => setCodesOpen(true)}>
            Pre-register claim codes
          </Button>
        }
      />

      <div className="flex flex-wrap items-center gap-2">
        <Chip tone="plain">{all.length} devices</Chip>
        <Chip tone="success">{all.filter((d) => d.status === 'active' && d.online).length} online</Chip>
        {all.some((d) => d.status === 'active' && !d.online) ? (
          <Chip tone="warning">{all.filter((d) => d.status === 'active' && !d.online).length} offline</Chip>
        ) : null}
        {pending.length ? <Chip tone="brand">{pending.length} waiting to join</Chip> : null}
        {all.some((d) => d.status === 'revoked') ? (
          <Chip tone="neutral">{all.filter((d) => d.status === 'revoked').length} revoked</Chip>
        ) : null}
      </div>

      {pending.length ? <ApprovalQueue pending={pending} slug={scoped ?? ''} /> : null}

      <div className="flex flex-wrap gap-2.5">
        <label htmlFor="df-search" className="sr-only">
          Search devices
        </label>
        <Input
          id="df-search"
          type="search"
          placeholder="Search ID, site or firmware"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="max-w-[320px] flex-[1_1_240px]"
        />
        <Select
          aria-label="Type"
          value={kind}
          onValueChange={setKind}
          className="min-w-36"
          options={[{ value: '', label: 'All types' }, ...kinds.map((k) => ({ value: k, label: k }))]}
        />
        <Select
          aria-label="Status"
          value={status}
          onValueChange={setStatus}
          className="min-w-36"
          options={[
            { value: '', label: 'Any status' },
            { value: 'active', label: 'Active' },
            { value: 'revoked', label: 'Revoked' },
          ]}
        />
      </div>

      <Card aria-label="Fleet" className="overflow-hidden">
        {devices.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(devices.error)}</p>
        ) : devices.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading devices…</p>
        ) : all.length === 0 ? (
          <div className="flex flex-col items-start gap-2 p-5">
            <p className="m-0 text-subtle">
              No devices yet. Devices appear here when they ask to join; pre-register claim codes
              to let them in automatically, or try one with{' '}
              <span className="font-mono">floor devices simulate {scoped ?? '<project>'}</span>.
            </p>
          </div>
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-subtle">No approved devices match these filters.</p>
        ) : (
          <Table stackBelow={900} className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Device</TableHead>
                <TableHead>Type</TableHead>
                <TableHead>Site</TableHead>
                <TableHead>Firmware</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Last seen</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {rows.map((d) => (
                <TableRow key={d.id} className="hover:bg-inner">
                  <TableCell>
                    <Link to={paths.device(d.project, d.id)} className="font-mono no-underline">
                      {d.hardware_id}
                    </Link>
                  </TableCell>
                  <TableCell>{d.kind || '—'}</TableCell>
                  <TableCell>{site(d) ?? '—'}</TableCell>
                  <TableCell className="font-mono">{d.firmware_version ?? '—'}</TableCell>
                  <TableCell>
                    <DeviceStatusBadge device={d} />
                  </TableCell>
                  <TableCell className="text-subtle">
                    {d.online ? 'now' : d.last_seen_at ? formatWhen(d.last_seen_at) : 'Never'}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      <ClaimCodesDialog open={codesOpen} onOpenChange={setCodesOpen} />
    </>
  )
}
