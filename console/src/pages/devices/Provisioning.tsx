import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EllipsisIcon, HourglassIcon, PlusIcon, TicketIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { ClaimCodesDialog } from '@/components/devices/ClaimCodesDialog'
import { shortFingerprint } from '@/components/devices/shared'
import { LoadError, LoadErrorCard } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  type CaState,
  type CertificateAuthority,
  type EnrollmentEvent,
  type EnrollmentGroup,
  type EnrollmentMethod,
  type QuarantinedDevice,
  api,
  errorMessage,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import { useFleetCounts } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatDate, formatWhen, plural } from '@/lib/utils'

const key = (slug: string, what: string) => ['projects', slug, 'provisioning', what] as const
const count = new Intl.NumberFormat('en-GB')

/** Changes here move devices too: refresh both. */
function useProvisioningMutation<V, R>(slug: string, fn: (v: V) => Promise<R>, success?: (r: R, v: V) => string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['projects', slug, 'provisioning'] })
      void qc.invalidateQueries({ queryKey: ['devices'] })
    },
    meta: success ? { success: (r: unknown, v: unknown) => success(r as R, v as V) } : undefined,
  })
}


/** What letting a device in needs to know about it: a quarantined device or a pending one. */
type Admittable = Pick<QuarantinedDevice, 'id' | 'hardware_id' | 'key_fingerprint'> & { cert_issuer?: string | null }

/**
 * Letting a device in: compare its key fingerprint, pick the enrollment group it joins. The one
 * way in, used by Devices › Waiting to join.
 */
export function AdmitDialog({ d, groups, onClose }: { d: Admittable; groups: EnrollmentGroup[]; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const [group, setGroup] = useState('none')
  const admit = useProvisioningMutation(
    slug,
    (g: string) => api.admitDevice(slug, d.id, g === 'none' ? null : g),
    (r) => `${r.hardware_id} is in; it can connect now`,
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[500px]">
        <DialogHeader>
          <DialogTitle>Let {d.hardware_id} in?</DialogTitle>
          <DialogDescription>
            It gets device tokens and can send data and take commands. Only let in a device you can account for.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-4">
          {d.cert_issuer ? null : (
            <div className="rounded-xl bg-inner p-3 text-[14px]">
              <span className="text-muted-foreground">Key fingerprint, to compare with the device</span>
              <div className="mt-1 font-mono text-[13px] break-all text-heading">{d.key_fingerprint}</div>
            </div>
          )}
          <Field label="Enrollment group" htmlFor="adm-group" hint="Its type and slots apply. You can leave it outside any group.">
            <Select
              id="adm-group"
              value={group}
              onValueChange={setGroup}
              options={[
                { value: 'none', label: 'No group' },
                ...groups.map((g) => ({
                  value: g.id,
                  label: `${g.name}${g.slots !== null ? ` · ${count.format(Math.max(0, g.slots - g.used))} slots left` : ''}`,
                })),
              ]}
            />
          </Field>
          {admit.error ? <Alert tone="danger">{errorMessage(admit.error)}</Alert> : null}
        </div>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={admit.isPending} onClick={() => admit.mutate(group, { onSuccess: onClose })}>
            {admit.isPending ? 'Letting in…' : 'Let in'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// ---- Enrollment groups ----------------------------------------------------------------------

function GroupCard({ g }: { g: EnrollmentGroup }) {
  const slug = useProjectSlug() ?? ''
  const confirm = useConfirm()
  const [codes, setCodes] = useState(false)
  const toggle = useProvisioningMutation(
    slug,
    (enabled: boolean) => api.updateEnrollmentGroup(slug, g.id, { enabled }),
    (r) => `${r.name} ${r.enabled ? 'admits devices again' : 'is turned off'}`,
  )
  const remove = useProvisioningMutation(slug, () => api.deleteEnrollmentGroup(slug, g.id))
  const full = g.slots !== null && g.used >= g.slots
  const share = g.slots ? Math.min(1, g.used / g.slots) : 0
  const certificate = g.method === 'certificate'
  const blurb =
    g.description ||
    (certificate
      ? `Certificates from ${g.ca_name ?? 'its CA'}${g.hardware_prefix ? ` for hardware IDs starting ${g.hardware_prefix}` : ''}.`
      : 'A technician enters the code from the label; the device joins at once.')
  const who = g.hardware_prefix ? `IDs starting ${g.hardware_prefix}` : g.description || 'Any hardware ID'
  return (
    <TableRow>
      <TableCell className="py-3">
        <div className="font-medium text-heading">{g.name}</div>
        <div className="text-muted-foreground">{who}</div>
      </TableCell>
      <TableCell className="max-w-[260px]">{certificate ? `A certificate from ${g.ca_name ?? 'its CA'}` : 'A claim code on the label'}</TableCell>
      <TableCell data-line className="w-[220px] stacked:order-4! stacked:pt-1.5!">
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <span className="flex h-1.5 overflow-hidden rounded-full bg-divider" aria-hidden="true">
            <span className={cn('rounded-full', full ? 'bg-warning' : 'bg-success')} style={{ width: `${g.slots ? share * 100 : g.used ? 100 : 0}%` }} />
          </span>
          <span className="text-muted-foreground tabular-nums" title={blurb}>
            {count.format(g.used)} of {g.slots !== null ? count.format(g.slots) : '∞'}
            {!certificate && g.codes_unused ? ` · ${plural(g.codes_unused, 'code')} unused` : ''}
          </span>
        </div>
      </TableCell>
      <TableCell>{g.device_type ? <span className="font-mono">{g.device_type}</span> : <span className="text-muted-foreground">Whatever the device says</span>}</TableCell>
      <TableCell className="pr-3 text-right">
        <span className="inline-flex items-center gap-1">
          {!g.enabled ? <Badge tone="neutral">Off</Badge> : full ? <Badge tone="neutral">Full</Badge> : <Badge tone="success">Open</Badge>}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" className="size-8" aria-label={`${g.name} actions`}>
                <EllipsisIcon className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {certificate ? null : <DropdownMenuItem onSelect={() => setCodes(true)}>Make claim codes…</DropdownMenuItem>}
              <DropdownMenuItem onSelect={() => toggle.mutate(!g.enabled)}>{g.enabled ? 'Turn off' : 'Turn on'}</DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                tone="danger"
                onSelect={() =>
                  confirm({
                    title: `Delete ${g.name}?`,
                    description: `Its ${plural(g.used, 'device')} stay, outside any group${certificate ? '' : '; its unused claim codes stop working'}. New devices it would have admitted wait in quarantine.`,
                    confirmLabel: 'Delete group',
                    onConfirm: () => remove.mutateAsync(undefined),
                  })
                }
              >
                Delete group
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
        {toggle.error ? <div className="text-[13px] text-destructive">{errorMessage(toggle.error)}</div> : null}
        {codes ? <ClaimCodesDialog open onOpenChange={(o) => !o && setCodes(false)} group={g} /> : null}
      </TableCell>
    </TableRow>
  )
}

function NewGroupDialog({ cas, onClose }: { cas: CertificateAuthority[]; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const trusted = cas.filter((c) => c.state !== 'blocked')
  const types = useQuery({ queryKey: ['projects', slug, 'device-types'], queryFn: () => api.deviceTypes(slug) })
  const [name, setName] = useState('')
  const [method, setMethod] = useState<EnrollmentMethod>(trusted.length ? 'certificate' : 'claim_code')
  const [ca, setCa] = useState(trusted[0]?.id ?? '')
  const [prefix, setPrefix] = useState('')
  const [type, setType] = useState('none')
  const [slots, setSlots] = useState('')
  const [description, setDescription] = useState('')
  const [tried, setTried] = useState(false)
  const create = useProvisioningMutation(
    slug,
    () =>
      api.createEnrollmentGroup(slug, {
        name: name.trim(),
        description: description.trim(),
        method,
        ca_id: method === 'certificate' ? ca : undefined,
        hardware_prefix: prefix.trim(),
        device_type: type === 'none' ? undefined : type,
        slots: slots ? Number(slots) : undefined,
      }),
    (g) => `${g.name} created`,
  )
  const nameError = name.trim() ? null : 'Give it a name.'
  const caError = method === 'certificate' && !ca ? 'Add a certificate authority first.' : null
  const prefixError = /^[A-Za-z0-9._-]{0,64}$/.test(prefix.trim()) ? null : "Letters, digits, '.', '_' and '-'."
  const slotsError = slots && Number(slots) < 1 ? 'At least 1, or empty for no limit.' : null
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>New enrollment group</DialogTitle>
          <DialogDescription>
            How a set of devices proves it's yours. A device a group admits joins at once; anything else waits in
            quarantine.
          </DialogDescription>
        </DialogHeader>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            setTried(true)
            if (nameError || caError || prefixError || slotsError) return
            create.mutate(undefined, { onSuccess: onClose })
          }}
        >
          <Field label="Name" htmlFor="ng-name" error={tried ? nameError : null}>
            <Input id="ng-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} placeholder="Controller v3 · batch 2026-12" />
          </Field>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="Devices prove it with" htmlFor="ng-method">
              <Select
                id="ng-method"
                value={method}
                onValueChange={(v) => setMethod(v as EnrollmentMethod)}
                options={[
                  { value: 'certificate', label: 'A certificate from a CA' },
                  { value: 'claim_code', label: 'A claim code on the label' },
                ]}
              />
            </Field>
            {method === 'certificate' ? (
              <Field label="Certificate authority" htmlFor="ng-ca" error={tried ? caError : null}>
                <Select
                  id="ng-ca"
                  value={ca}
                  onValueChange={setCa}
                  placeholder={trusted.length ? 'Choose…' : 'No CAs yet'}
                  disabled={!trusted.length}
                  options={trusted.map((c) => ({ value: c.id, label: c.name }))}
                />
              </Field>
            ) : null}
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field
              label="Hardware IDs starting (optional)"
              htmlFor="ng-prefix"
              error={prefixError}
              hint="A batch's serials, e.g. INL-C3-2612-."
            >
              <Input id="ng-prefix" className="font-mono" value={prefix} onChange={(e) => setPrefix(e.target.value)} />
            </Field>
            <Field label="Slots (optional)" htmlFor="ng-slots" error={tried ? slotsError : null} hint="Empty for no limit.">
              <Input
                id="ng-slots"
                inputMode="numeric"
                value={slots}
                onChange={(e) => setSlots(e.target.value.replace(/\D/g, ''))}
                placeholder="600"
              />
            </Field>
          </div>
          <Field label="Device type" htmlFor="ng-type" hint="For devices that don't say what they are.">
            <Select
              id="ng-type"
              value={type}
              onValueChange={setType}
              options={[
                { value: 'none', label: 'Whatever the device says' },
                ...(types.data ?? []).map((t) => ({ value: t.slug, label: t.name })),
              ]}
            />
          </Field>
          <Field label="Description (optional)" htmlFor="ng-desc">
            <Textarea
              id="ng-desc"
              rows={2}
              maxLength={300}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
          </Field>
          {create.error ? <Alert tone="danger">{errorMessage(create.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? 'Creating…' : 'Create group'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

// ---- Certificate authorities ------------------------------------------------------------------

const caTone: Record<CaState, 'success' | 'warning' | 'danger'> = {
  trusted: 'success',
  retiring: 'warning',
  blocked: 'danger',
}
const caLabel: Record<CaState, string> = { trusted: 'Trusted', retiring: 'Retiring', blocked: 'Blocked' }

function CaRow({ c }: { c: CertificateAuthority }) {
  const slug = useProjectSlug() ?? ''
  const confirm = useConfirm()
  const set = useProvisioningMutation(
    slug,
    (state: CaState) => api.updateCertificateAuthority(slug, c.id, { state }),
    (r) => `${r.name} is ${caLabel[r.state].toLowerCase()}`,
  )
  const remove = useProvisioningMutation(slug, () => api.deleteCertificateAuthority(slug, c.id))
  const [now] = useState(() => Date.now())
  const expired = Date.parse(c.not_after) < now
  return (
    <TableRow>
      <TableCell className="py-3">
        <div className="font-medium text-heading">{c.name}</div>
        <div className="max-w-[340px] truncate text-muted-foreground" title={c.subject}>
          {c.subject} · {plural(c.devices, 'device')}
        </div>
        {set.error ? <div className="text-[13px] text-destructive">{errorMessage(set.error)}</div> : null}
      </TableCell>
      <TableCell className="font-mono text-muted-foreground" title={c.fingerprint}>
        {shortFingerprint(c.fingerprint)}
      </TableCell>
      <TableCell className={expired ? 'text-destructive' : 'text-muted-foreground'}>
        {expired ? 'Expired ' : ''}
        {formatDate(c.not_after)}
      </TableCell>
      <TableCell className="pr-3 text-right">
        <span className="inline-flex items-center gap-1">
          <Badge tone={caTone[c.state]}>{caLabel[c.state]}</Badge>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" className="size-8 shrink-0" aria-label={`${c.name} actions`}>
                <EllipsisIcon className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {c.state !== 'trusted' ? <DropdownMenuItem onSelect={() => set.mutate('trusted')}>Trust</DropdownMenuItem> : null}
              {c.state === 'trusted' ? <DropdownMenuItem onSelect={() => set.mutate('retiring')}>Mark as retiring</DropdownMenuItem> : null}
              {c.state !== 'blocked' ? (
                <DropdownMenuItem
                  tone="danger"
                  onSelect={() =>
                    confirm({
                      title: `Block ${c.name}?`,
                      description: 'New claims with a certificate from it are refused. Devices already in keep working; revoke them on their pages if they should go too.',
                      confirmLabel: 'Block CA',
                      onConfirm: () => set.mutateAsync('blocked'),
                    })
                  }
                >
                  Block
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuSeparator />
              <DropdownMenuItem
                tone="danger"
                onSelect={() =>
                  confirm({
                    title: `Delete ${c.name}?`,
                    description: 'Floor forgets it. Devices it signed keep working; new ones it signs wait in quarantine.',
                    confirmLabel: 'Delete CA',
                    onConfirm: () => remove.mutateAsync(undefined),
                  })
                }
              >
                Delete
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </TableCell>
    </TableRow>
  )
}

function AddCaDialog({ onClose }: { onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const [name, setName] = useState('')
  const [pem, setPem] = useState('')
  const [tried, setTried] = useState(false)
  const add = useProvisioningMutation(
    slug,
    () => api.createCertificateAuthority(slug, { name: name.trim(), certificate: pem }),
    (c) => `${c.name} added; devices it signs can join`,
  )
  const nameError = name.trim() ? null : 'Give it a name.'
  const pemError = pem.includes('BEGIN CERTIFICATE') ? null : 'Paste the PEM, starting -----BEGIN CERTIFICATE-----.'
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Add a certificate authority</DialogTitle>
          <DialogDescription>
            The CA that signs your devices' certificates at the factory. Only its certificate: never its private key.
          </DialogDescription>
        </DialogHeader>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            setTried(true)
            if (nameError || pemError) return
            add.mutate(undefined, { onSuccess: onClose })
          }}
        >
          <Field label="Name" htmlFor="ca-name" error={tried ? nameError : null}>
            <Input id="ca-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} placeholder="Acme Factory CA G2" />
          </Field>
          <Field label="Certificate (PEM)" htmlFor="ca-pem" error={tried ? pemError : null}>
            <Textarea
              id="ca-pem"
              rows={8}
              spellCheck={false}
              className="font-mono text-[12.5px]"
              value={pem}
              onChange={(e) => setPem(e.target.value)}
              placeholder={'-----BEGIN CERTIFICATE-----\n…\n-----END CERTIFICATE-----'}
            />
          </Field>
          {add.error ? <Alert tone="danger">{errorMessage(add.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={add.isPending}>
              {add.isPending ? 'Adding…' : 'Add CA'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

// ---- The log ------------------------------------------------------------------------------

const dot: Record<EnrollmentEvent['outcome'], string> = {
  enrolled: 'bg-success',
  approved: 'bg-success',
  quarantined: 'bg-violet',
  rejected: 'bg-destructive',
  refused: 'bg-warning',
}

function EventRow({ e, first }: { e: EnrollmentEvent; first: boolean }) {
  return (
    <div className={cn('grid grid-cols-[92px_1fr] gap-3 px-4 py-3 text-[14px]', !first && 'border-t border-divider')}>
      <time className="text-subtle tabular-nums" dateTime={e.at}>
        {formatWhen(e.at)}
      </time>
      <span className="min-w-0 [overflow-wrap:anywhere]">
        <span className={cn('mr-2 inline-block size-2 rounded-full align-middle', dot[e.outcome])} aria-hidden="true" />
        <span className="font-mono font-medium text-heading">{e.hardware_id}</span>{' '}
        <span className="text-muted-foreground">
          {e.detail}
          {e.actor ? ` By ${e.actor}.` : ''}
          {e.count > 1 ? ` ${count.format(e.count)} times.` : ''}
        </span>
      </span>
    </div>
  )
}

// ---- The page -------------------------------------------------------------------------------

export function Provisioning() {
  const slug = useProjectSlug() ?? ''
  const quarantine = useQuery({ queryKey: key(slug, 'quarantine'), queryFn: () => api.quarantine(slug), refetchInterval: 10_000 })
  const groups = useQuery({ queryKey: key(slug, 'groups'), queryFn: () => api.enrollmentGroups(slug) })
  const cas = useQuery({ queryKey: key(slug, 'cas'), queryFn: () => api.certificateAuthorities(slug) })
  const events = useQuery({ queryKey: key(slug, 'events'), queryFn: () => api.enrollments(slug, 30), refetchInterval: 15_000 })
  const fleet = useFleetCounts(slug)
  const [dialog, setDialog] = useState<'group' | 'ca' | null>(null)
  const [codes, setCodes] = useState(false)

  const waiting = quarantine.data ?? []
  const groupList = groups.data ?? []
  const caList = cas.data ?? []
  const enrolled = fleet.data ? fleet.data.online + fleet.data.offline : null

  const slots = groupList.reduce((n, g) => n + (g.slots ?? 0), 0)
  const used = groupList.reduce((n, g) => n + (g.slots !== null ? g.used : 0), 0)

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="Provisioning"
        description="How a new device proves it's yours. You let devices in, or reject them, from the device list."
        actions={
          <>
            <Button variant="secondary" onClick={() => setCodes(true)}>
              <TicketIcon aria-hidden="true" />
              Make claim codes
            </Button>
            <Button onClick={() => setDialog('group')}>
              <PlusIcon aria-hidden="true" />
              New enrollment group
            </Button>
          </>
        }
      />
      {quarantine.isLoadingError ? <LoadErrorCard error={quarantine.error} what="who is waiting to join" /> : null}

      {waiting.length ? (
        <Card className="flex-row flex-wrap items-center gap-3 px-4 py-3">
          <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-warning-bg text-warning-ink" aria-hidden="true">
            <HourglassIcon className="size-4" />
          </span>
          <span className="min-w-0 flex-[1_1_240px] text-heading">
            {waiting.length === 1 ? 'A device is' : `${plural(waiting.length, 'device')} are`} waiting to join.
            {enrolled === null ? null : <span className="text-muted-foreground"> {count.format(enrolled)} in so far.</span>}
          </span>
          <Button asChild size="sm" variant="secondary">
            <Link to={`${paths.devices(slug)}?status=pending`} className="no-underline">
              Review on Devices
            </Link>
          </Button>
        </Card>
      ) : null}

      <Card aria-labelledby="pv-groups" className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-divider px-4 py-3.5">
          <h2 id="pv-groups" className="m-0 text-[15px] font-medium text-heading">
            Enrollment groups
          </h2>
          {slots ? <span className="text-[13px] text-muted-foreground tabular-nums">{count.format(used)} of {count.format(slots)} slots used</span> : null}
        </div>
        {groups.isPending ? (
          <SkeletonRows rows={3} />
        ) : groups.isLoadingError ? (
          <LoadError error={groups.error} what="the groups" />
        ) : groupList.length === 0 ? (
          <div className="flex flex-col items-start gap-3 px-4 py-4">
            <p className="m-0 max-w-[620px] text-muted-foreground">
              None yet, so every new device waits for you on the device list. Make a claim-code group for devices with a code on the label, or add the CA that signs your devices at the factory and a group for each batch.
            </p>
            <Button size="sm" onClick={() => setDialog('group')}>
              Create a group
            </Button>
          </div>
        ) : (
          <Table stackBelow={860} stack="lines" className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Group</TableHead>
                <TableHead>Devices prove it with</TableHead>
                <TableHead>Slots</TableHead>
                <TableHead>Device type</TableHead>
                <TableHead>
                  <span className="sr-only">State</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {groupList.map((g) => (
                <GroupCard key={g.id} g={g} />
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <Card aria-labelledby="pv-cas" className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-3.5">
          <div>
            <h2 id="pv-cas" className="m-0 text-[15px] font-medium text-heading">
              Certificate authorities
            </h2>
            <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">Devices that join with a certificate must chain to one of these.</p>
          </div>
          <Button size="sm" variant="secondary" onClick={() => setDialog('ca')}>
            <PlusIcon />
            Add a certificate authority
          </Button>
        </div>
        {cas.isPending ? (
          <SkeletonRows rows={1} />
        ) : cas.isLoadingError ? (
          <LoadError error={cas.error} what="the certificate authorities" />
        ) : caList.length === 0 ? (
          <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">None yet. Add the CA your factory signs device certificates with, and devices that present one can join by certificate.</p>
        ) : (
          <Table stackBelow={760} stack="lines" className="text-[14px]">
            <TableHeader>
              <tr>
                <TableHead>Certificate authority</TableHead>
                <TableHead>Fingerprint</TableHead>
                <TableHead>Expires</TableHead>
                <TableHead>
                  <span className="sr-only">State</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {caList.map((c) => (
                <CaRow key={c.id} c={c} />
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <div className="grid items-start gap-5 lg:grid-cols-2">
        <Card aria-labelledby="pv-how" className="gap-0 p-0">
          <h2 id="pv-how" className="m-0 border-b border-divider px-4 py-3.5 text-[15px] font-medium text-heading">
            How a new device joins
          </h2>
          <ol className="m-0 flex list-none flex-col gap-3 px-4 py-4">
            {[
              <>A device boots with its claim code or factory certificate and asks to join.</>,
              <>Floor checks it against a group here. A claim code is used once; a certificate must chain to a trusted CA.</>,
              <>
                It shows up in{' '}
                <Link to={paths.devices(slug)} className="font-medium text-heading">
                  Devices
                </Link>{' '}
                as waiting, with a key fingerprint to compare with the device's console, unless its group lets it straight in.
              </>,
            ].map((t, i) => (
              <li key={i} className="flex gap-3">
                <span className="grid size-6 shrink-0 place-items-center rounded-full bg-muted text-[12px] text-muted-foreground tabular-nums">{i + 1}</span>
                <span className="text-foreground">{t}</span>
              </li>
            ))}
          </ol>
        </Card>

        <Card aria-labelledby="pv-log" className="gap-0 overflow-hidden p-0">
          <h2 id="pv-log" className="m-0 border-b border-divider px-4 py-3.5 text-[15px] font-medium text-heading">
            Recent enrollments
          </h2>
          {events.isLoadingError ? (
            <LoadError error={events.error} what="the enrollments" />
          ) : events.isPending ? (
            <SkeletonRows rows={3} />
          ) : (events.data ?? []).length === 0 ? (
            <p className="m-0 px-4 py-3 text-[14px] text-muted-foreground">Every claim, decision and refusal shows here.</p>
          ) : (
            (events.data ?? []).slice(0, 6).map((e, i) => <EventRow key={e.id} e={e} first={i === 0} />)
          )}
        </Card>
      </div>

      {dialog === 'group' ? <NewGroupDialog cas={caList} onClose={() => setDialog(null)} /> : null}
      {dialog === 'ca' ? <AddCaDialog onClose={() => setDialog(null)} /> : null}
      <ClaimCodesDialog open={codes} onOpenChange={setCodes} />
    </div>
  )
}
