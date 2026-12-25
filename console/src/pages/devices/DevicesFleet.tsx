import { useQuery } from '@tanstack/react-query'
import { CheckIcon, CpuIcon, PlusIcon, TicketIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router'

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
import { type Device, type DeviceFilter, type EnrollmentGroup, api, errorMessage } from '@/lib/api'
import { useDebounced } from '@/lib/debounce'
import { paths } from '@/lib/paths'
import { useApproveDevice, useDevicePage, useFleetCounts, useRevokeDevice } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatAgo, listed } from '@/lib/utils'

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

/** Those waiting to join: the first of `total`, which `pending` holds. */
function ApprovalQueue({ pending, total, slug }: { pending: Device[]; total: number; slug: string }) {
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
            {total > pending.length ? <span className="font-normal text-muted-foreground"> · {n(pending.length)} of {n(total)}</span> : null}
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
                description: `Each presented a claim code you registered: ${
                  matched.length > 20 ? listed(matched.map((d) => d.hardware_id)) : matched.map((d) => d.hardware_id).join(', ')
                }. They can connect as soon as they're in.`,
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
            Approve {total > pending.length ? 'these' : 'all'} {matched.length}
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
/** How many of those waiting the queue holds: letting them in brings the next ones up. */
const WAITING = 100

const n = (x: number) => x.toLocaleString('en-GB')

/** A choice for each of `names`, and for one the address asks for that isn't among them. */
function choices(all: string, names: string[], chosen: string) {
  const list = chosen && !names.includes(chosen) ? [chosen, ...names] : names
  return [{ value: '', label: all }, ...list.map((x) => ({ value: x, label: x }))]
}

/**
 * The project's devices, a page at a time: Floor finds, filters and counts them, so ten thousand
 * open as fast as ten. The filters are in the address and the page in the browser's history, so
 * Back from a device returns to the same rows.
 */
export function DevicesFleet() {
  const slug = useProjectSlug() ?? ''
  const [params, setParams] = useSearchParams()
  const location = useLocation()
  const navigate = useNavigate()
  const codesOpen = params.get('add') === '1'
  const change = (values: Record<string, string>, state?: unknown) =>
    setParams(
      (p) => {
        for (const [k, v] of Object.entries(values)) {
          if (v) p.set(k, v)
          else p.delete(k)
        }
        return p
      },
      { replace: true, state },
    )
  const setCodesOpen = (o: boolean) => change({ add: o ? '1' : '' }, location.state)

  const kind = params.get('type') ?? ''
  const firmware = params.get('firmware') ?? ''
  const org = params.get('org') ?? ''
  const revoked = params.get('status') === 'revoked'
  const show = revoked ? 'all' : (['online', 'offline'].find((x) => x === params.get('show')) ?? 'all')
  const [query, setQuery] = useState(() => params.get('q') ?? '')
  const search = useDebounced(query.trim())
  const asked = params.get('q') ?? ''
  useEffect(() => {
    // Another search starts at its first page; the same one keeps the page Back came to.
    if (search !== asked) change({ q: search })
    // Only what's typed moves the address.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [search])

  // Where each page so far started; the last is the one shown.
  const cursors: string[] = (location.state as { cursors?: string[] } | null)?.cursors ?? []
  const turn = (to: string[]) => navigate({ search: location.search }, { replace: true, state: { cursors: to } })

  const filter: DeviceFilter = { search: asked, kind, firmware, org }
  const fleet = useFleetCounts(slug)
  const matching = useFleetCounts(slug, filter)
  const list = useDevicePage(slug, {
    ...filter,
    ...(revoked ? { status: 'revoked' } : show === 'all' ? { status: 'active' } : { online: show === 'online' }),
    sort: 'attention',
    limit: PAGE,
    cursor: cursors.at(-1),
  })
  const waiting = useDevicePage(slug, { status: 'pending', limit: WAITING }, !!fleet.data?.pending)
  const pending = fleet.data?.pending ? (waiting.data?.devices ?? []) : []

  const all = fleet.data
  const joined = all ? all.total - all.pending : 0
  const found = matching.data
  const total = !found ? null : revoked ? found.revoked : show === 'online' ? found.online : show === 'offline' ? found.offline : found.online + found.offline
  const rows = list.data?.devices ?? []
  const start = cursors.length * PAGE

  const none = !!all && joined === 0
  const here = all ? all.total - all.revoked : 0
  const summary = all?.total
    ? `${n(here)} ${here === 1 ? 'device' : 'devices'}: ${[
        `${n(all.online)} online`,
        all.offline ? `${n(all.offline)} offline` : null,
        all.pending ? `${n(all.pending)} waiting to join` : null,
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
            <Button variant="secondary" asChild>
              <Link to={paths.provisioning(slug)} className="no-underline">
                <TicketIcon />
                Claim codes
              </Link>
            </Button>
            {none && !pending.length ? null : (
              <Button onClick={() => setCodesOpen(true)}>
                <PlusIcon />
                Add devices
              </Button>
            )}
          </>
        }
      />

      {pending.length ? <ApprovalQueue pending={pending} total={fleet.data?.pending ?? 0} slug={slug} /> : null}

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
          <span className="font-mono text-[13px]">floor devices simulate {slug}</span>.
        </EmptyState>
      ) : (
        <Card aria-label="Fleet" className="overflow-hidden">
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-3">
            <SearchInput aria-label="Search devices" placeholder="ID, name, site or firmware" value={query} onChange={(e) => setQuery(e.target.value)} />
            <Select
              pill
              aria-label="Type"
              value={kind}
              onValueChange={(v) => change({ type: v })}
              options={choices('All types', (all?.kinds ?? []).map((x) => x.name).sort(), kind)}
            />
            {firmware || (all?.firmware.length ?? 0) > 1 ? (
              <Select
                pill
                aria-label="Firmware"
                value={firmware}
                onValueChange={(v) => change({ firmware: v })}
                options={choices('All firmware', (all?.firmware ?? []).map((x) => x.name).sort((a, b) => b.localeCompare(a, undefined, { numeric: true })), firmware)}
              />
            ) : null}
            {org || all?.orgs.length ? (
              <Select
                pill
                aria-label="Organization"
                value={org}
                onValueChange={(v) => change({ org: v })}
                options={choices('All organizations', (all?.orgs ?? []).map((x) => x.name).sort((a, b) => a.localeCompare(b, undefined, { numeric: true })), org)}
              />
            ) : null}
            <Select
              pill
              aria-label="Status"
              value={revoked ? 'revoked' : ''}
              onValueChange={(v) => change({ status: v, show: '' })}
              options={[
                { value: '', label: 'Approved' },
                { value: 'revoked', label: `Revoked${all?.revoked ? ` (${n(all.revoked)})` : ''}` },
              ]}
            />
            {revoked ? null : (
              <ToggleGroup
                type="single"
                variant="segment"
                size="sm"
                aria-label="Online or offline"
                className="sm:ml-auto"
                value={show}
                onValueChange={(v) => v && change({ show: v === 'all' ? '' : v })}
              >
                <ToggleGroupItem value="all">All {found ? n(found.online + found.offline) : ''}</ToggleGroupItem>
                <ToggleGroupItem value="online">Online {found ? n(found.online) : ''}</ToggleGroupItem>
                <ToggleGroupItem value="offline">Offline {found ? n(found.offline) : ''}</ToggleGroupItem>
              </ToggleGroup>
            )}
          </div>
          {list.isLoadingError ? (
            <LoadError error={list.error} what="the devices" />
          ) : list.isPending ? (
            <SkeletonRows />
          ) : rows.length === 0 && !cursors.length ? (
            <p className="m-0 px-4 py-4 text-subtle">No devices match these filters.</p>
          ) : (
            <>
              <Table stackBelow={640} stack="lines" aria-busy={list.isPlaceholderData} className={cn('text-[14px] transition-opacity', list.isPlaceholderData && 'opacity-60')}>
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
                  {rows.map((d) => {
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
                <span className="text-[13px] text-muted-foreground tabular-nums">
                  {!rows.length
                    ? 'No more devices'
                    : total === null
                      ? `${n(start + 1)}-${n(start + rows.length)}`
                      : total <= rows.length && !start
                        ? `${n(rows.length)} ${revoked ? 'revoked ' : ''}${rows.length === 1 ? 'device' : 'devices'}`
                        : `${n(start + 1)}-${n(start + rows.length)} of ${n(total)} ${revoked ? 'revoked ' : ''}devices`}
                  {rows.length && found?.offline && show === 'all' && !revoked ? ', offline first' : ''}
                </span>
                {cursors.length || list.data?.next ? (
                  <span className="flex gap-2">
                    <Button size="sm" variant="secondary" disabled={!cursors.length || list.isPlaceholderData} onClick={() => turn(cursors.slice(0, -1))}>
                      Previous
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={!list.data?.next || list.isPlaceholderData}
                      onClick={() => turn([...cursors, list.data!.next!])}
                    >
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
