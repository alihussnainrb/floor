import { useQuery } from '@tanstack/react-query'
import { CheckIcon, CpuIcon, PlusIcon, TicketIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'

import { ClaimCodesDialog } from '@/components/devices/ClaimCodesDialog'
import { AdmitDialog } from '@/pages/devices/Provisioning'
import { shortFingerprint, site } from '@/components/devices/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { useConfirm } from '@/components/Confirm'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  ShowAll,
} from '@/components/ui/table'
import { type Device, type EnrollmentGroup, api, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useApproveDevice, useDevices, useRevokeDevice } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatAgo } from '@/lib/utils'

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
        <span className="flex items-center gap-2.5">
          <span aria-hidden="true" className="size-2.5 shrink-0 rounded-full border-[1.5px] border-warning" />
          <Link to={paths.device(d.project, d.id)} className="font-mono text-heading no-underline hover:text-brand">
            {d.hardware_id}
          </Link>
          <span className="truncate text-[12.5px] text-muted-foreground max-sm:hidden">{[d.kind, site(d)].filter(Boolean).join(' · ')}</span>
        </span>
        {error ? (
          <div role="alert" className="mt-1 text-destructive">
            {errorMessage(error)}
          </div>
        ) : null}
      </TableCell>
      <TableCell>
        {d.claim_code_hint ? <span className="font-mono">{d.claim_code_hint}</span> : '—'}
        <span className={cn('ml-2 text-[12.5px]', d.claim_code_registered ? 'text-success' : 'text-warning')}>{d.claim_code_registered ? 'Yours' : 'Unknown'}</span>
      </TableCell>
      <TableCell className="font-mono text-subtle">{shortFingerprint(d.key_fingerprint)}</TableCell>
      <TableCell data-minor className="text-muted-foreground">{formatAgo(d.claimed_at)}</TableCell>
      <TableCell data-actions>
        <div className="flex justify-end gap-2">
          <Button
            variant="ghost"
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
              variant="secondary"
              disabled={approve.isPending || revoke.isPending}
              aria-label={`Approve ${d.hardware_id}`}
              onClick={() => approve.mutate(d)}
            >
              <CheckIcon />
              {approve.isPending ? 'Approving…' : 'Approve'}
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
  const [all, setAll] = useState(false)
  return (
    <Card aria-labelledby="df-claims" className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-3">
        <div className="min-w-0 flex-[1_1_360px]">
          <h2 id="df-claims" className="m-0 text-[14px] font-medium text-heading">
            Waiting to join
          </h2>
          <p className="m-0 text-[13px] text-muted-foreground">
            {matched.length === pending.length
              ? 'Each used a claim code you made. Approve the ones you expect.'
              : `${matched.length ? `${pending.length - matched.length} of them` : 'They'} used a claim code Floor doesn't know: match the fingerprint to the one the device prints on its console first.`}
          </p>
        </div>
        {matched.length > 1 ? (
          <Button
            size="sm"
            variant="secondary"
            onClick={() => {
              // A retry after a partial failure carries on where it stopped.
              const done = new Set<string>()
              void confirm({
                title: `Approve ${matched.length} devices?`,
                description: `Each presented a claim code you registered: ${matched
                  .map((d) => d.hardware_id)
                  .join(', ')}. They can connect as soon as they're in.`,
                confirmLabel: `Approve ${matched.length}`,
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
            Approve all {matched.length}
          </Button>
        ) : null}
      </div>
      <Table stackBelow={680} stack="lines" className="text-[14px]">
        <TableHeader>
          <tr>
            <TableHead>Device</TableHead>
            <TableHead>Claim code</TableHead>
            <TableHead>Key fingerprint</TableHead>
            <TableHead>Requested</TableHead>
            <TableHead className="text-right">Decision</TableHead>
          </tr>
        </TableHeader>
        <TableBody>
          {(all ? pending : pending.slice(0, 5)).map((d) => (
            <QueueRow key={d.id} d={d} groups={groups.data ?? []} />
          ))}
        </TableBody>
      </Table>
      {pending.length > 5 ? <ShowAll n={pending.length} open={all} onToggle={() => setAll(!all)} /> : null}
    </Card>
  )
}

const PAGE = 50

/**
 * Offline first (the longest gone at the top), then online by ID, then revoked. Not by when an
 * online device last spoke: that changes every few seconds, and the list would never hold still.
 */
export function deviceOrder(a: Device, b: Device) {
  const rank = (d: Device) => (d.status === 'revoked' ? 2 : d.online ? 1 : 0)
  const gone = rank(a) === 0 && rank(b) === 0 ? (a.last_seen_at ?? '').localeCompare(b.last_seen_at ?? '') : 0
  return rank(a) - rank(b) || gone || a.hardware_id.localeCompare(b.hardware_id, undefined, { numeric: true })
}

export function DevicesFleet() {
  const scoped = useProjectSlug()
  const devices = useDevices(true, scoped)
  const [params, setParams] = useSearchParams()
  const navigate = useNavigate()
  const codesOpen = params.get('add') === '1'
  const setCodesOpen = (o: boolean) =>
    setParams(
      (p) => {
        if (o) p.set('add', '1')
        else p.delete('add')
        return p
      },
      { replace: true },
    )
  const [query, setQuery] = useState('')
  const [kind, setKind] = useState(() => params.get('type') ?? '')
  const [status, setStatus] = useState(() => (params.get('status') === 'revoked' ? 'revoked' : ''))
  const [presence, setPresence] = useState(() => (['online', 'offline'].includes(params.get('show') ?? '') ? params.get('show')! : 'all'))
  const [page, setPage] = useState(0)

  const all = (devices.data ?? []).filter((d) => !scoped || d.project === scoped)
  const pending = all.filter((d) => d.status === 'pending')
  const active = all.filter((d) => d.status === 'active')
  const online = active.filter((d) => d.online)
  const offline = active.filter((d) => !d.online)
  const revoked = all.filter((d) => d.status === 'revoked')
  const kinds = [...new Set(all.map((d) => d.kind).filter(Boolean))].sort()
  const q = query.trim().toLowerCase()
  const rows = all
    .filter(
      (d) =>
        d.status !== 'pending' &&
        (!q ||
          d.hardware_id.toLowerCase().includes(q) ||
          d.name.toLowerCase().includes(q) ||
          (site(d) ?? '').toLowerCase().includes(q) ||
          (d.firmware_version ?? '').toLowerCase().includes(q)) &&
        (!kind || d.kind === kind) &&
        (status ? d.status === status : d.status === 'active') &&
        (presence === 'all' || (presence === 'online') === d.online),
    )
    .sort(deviceOrder)
  const pages = Math.max(1, Math.ceil(rows.length / PAGE))
  const at = Math.min(page, pages - 1)
  const shown = rows.slice(at * PAGE, at * PAGE + PAGE)
  const filter = (fn: () => void) => {
    fn()
    setPage(0)
  }

  const none = devices.isSuccess && all.length === pending.length
  const summary = all.length
    ? `${all.length - revoked.length} ${all.length - revoked.length === 1 ? 'device' : 'devices'}: ${[
        `${online.length} online`,
        offline.length ? `${offline.length} offline` : null,
        pending.length ? `${pending.length} waiting to join` : null,
      ]
        .filter(Boolean)
        .join(', ')
        .replace(/, ([^,]*)$/, ' and $1')}.`
    : 'Controllers and cameras that sign in to this project.'

  return (
    <>
      <PageHeader
        title="Devices"
        description={summary}
        actions={
          <>
            {scoped ? (
              <Button variant="secondary" asChild>
                <Link to={paths.provisioning(scoped)} className="no-underline">
                  <TicketIcon />
                  Claim codes
                </Link>
              </Button>
            ) : null}
            {none && !pending.length ? null : (
              <Button onClick={() => setCodesOpen(true)}>
                <PlusIcon />
                Add devices
              </Button>
            )}
          </>
        }
      />

      {pending.length ? <ApprovalQueue pending={pending} slug={scoped ?? ''} /> : null}

      {none ? (
        <EmptyState
          icon={CpuIcon}
          title={pending.length ? 'No devices let in yet' : 'No devices yet'}
          action={
            <Button variant={pending.length ? 'secondary' : 'primary'} onClick={() => setCodesOpen(true)}>
              <TicketIcon />
              Make claim codes
            </Button>
          }
        >
          A device appears here when it asks to join. Make claim codes to let yours in by themselves, or try a pretend one with{' '}
          <span className="font-mono text-[13px]">floor devices simulate {scoped ?? '<project>'}</span>.
        </EmptyState>
      ) : (
        <Card aria-label="Fleet" className="overflow-hidden">
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-3">
            <SearchInput aria-label="Search devices" placeholder="ID, site or firmware" value={query} onChange={(e) => filter(() => setQuery(e.target.value))} />
            <Select
              pill
              aria-label="Type"
              value={kind}
              onValueChange={(v) => filter(() => setKind(v))}
              options={[{ value: '', label: 'All types' }, ...kinds.map((k) => ({ value: k, label: k }))]}
            />
            <Select
              pill
              aria-label="Status"
              value={status}
              onValueChange={(v) => filter(() => setStatus(v))}
              options={[
                { value: '', label: 'Approved' },
                { value: 'revoked', label: `Revoked${revoked.length ? ` (${revoked.length})` : ''}` },
              ]}
            />
            <ToggleGroup
              type="single"
              variant="segment"
              size="sm"
              aria-label="Online or offline"
              className="sm:ml-auto"
              value={presence}
              onValueChange={(v) => v && filter(() => setPresence(v))}
            >
              <ToggleGroupItem value="all">All {devices.data ? active.length : ''}</ToggleGroupItem>
              <ToggleGroupItem value="online">Online {devices.data ? online.length : ''}</ToggleGroupItem>
              <ToggleGroupItem value="offline">Offline {devices.data ? offline.length : ''}</ToggleGroupItem>
            </ToggleGroup>
          </div>
          {devices.isLoadingError ? (
            <LoadError error={devices.error} what="the devices" />
          ) : devices.isPending ? (
            <SkeletonRows />
          ) : rows.length === 0 ? (
            <p className="m-0 px-4 py-4 text-subtle">No devices match these filters.</p>
          ) : (
            <>
              <Table stackBelow={640} stack="lines" className="text-[14px]">
                <TableHeader>
                  <tr>
                    <TableHead>Device</TableHead>
                    <TableHead>Type</TableHead>
                    <TableHead>Site</TableHead>
                    <TableHead>Firmware</TableHead>
                    <TableHead className="text-right">Last seen</TableHead>
                  </tr>
                </TableHeader>
                <TableBody>
                  {shown.map((d) => {
                    const gone = d.status === 'active' && !d.online
                    return (
                      <TableRow
                        key={d.id}
                        className="cursor-pointer hover:bg-inner"
                        onClick={(e) => {
                          if ((e.target as HTMLElement).closest('a')) return
                          navigate(paths.device(d.project, d.id))
                        }}
                      >
                        <TableCell>
                          <span className="flex items-center gap-2.5">
                            <span
                              aria-hidden="true"
                              className={cn(
                                'size-2 shrink-0 rounded-full',
                                d.status === 'revoked' ? 'bg-faint/50' : d.online ? 'bg-success' : 'border-[1.5px] border-faint',
                              )}
                            />
                            <Link to={paths.device(d.project, d.id)} className="font-mono text-heading no-underline">
                              {d.hardware_id}
                            </Link>
                            <span className="sr-only">{d.status === 'revoked' ? 'revoked' : d.online ? 'online' : 'offline'}</span>
                            {d.name && d.name !== d.hardware_id ? <span className="truncate text-muted-foreground">{d.name}</span> : null}
                          </span>
                        </TableCell>
                        <TableCell className="font-mono text-[13px] text-subtle">{d.kind || '—'}</TableCell>
                        <TableCell>{site(d) ?? <span className="text-faint">—</span>}</TableCell>
                        <TableCell>
                          {d.firmware_version ? (
                            <span className="rounded-md bg-muted px-1.5 py-0.5 font-mono text-[12.5px] text-subtle">{d.firmware_version}</span>
                          ) : (
                            <span className="text-faint">—</span>
                          )}
                        </TableCell>
                        <TableCell className={cn('text-right tabular-nums', gone && d.last_seen_at ? 'text-destructive' : 'text-muted-foreground')}>
                          {d.status === 'revoked' ? 'Revoked' : d.last_seen_at ? formatAgo(d.last_seen_at) : d.online ? 'now' : 'Never'}
                        </TableCell>
                      </TableRow>
                    )
                  })}
                </TableBody>
              </Table>
              <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
                <span className="text-[13px] text-muted-foreground">
                  {shown.length === rows.length ? rows.length : `${at * PAGE + 1}-${at * PAGE + shown.length} of ${rows.length}`}{' '}
                  {status === 'revoked' ? 'revoked ' : ''}{rows.length === 1 ? 'device' : 'devices'}{offline.length && presence === 'all' && !status ? ', offline first' : ''}
                </span>
                {pages > 1 ? (
                  <span className="flex gap-2">
                    <Button size="sm" variant="secondary" disabled={at === 0} onClick={() => setPage(at - 1)}>
                      Previous
                    </Button>
                    <Button size="sm" variant="secondary" disabled={at >= pages - 1} onClick={() => setPage(at + 1)}>
                      Next
                    </Button>
                  </span>
                ) : null}
              </div>
            </>
          )}
        </Card>
      )}
      <ClaimCodesDialog open={codesOpen} onOpenChange={setCodesOpen} />
    </>
  )
}
