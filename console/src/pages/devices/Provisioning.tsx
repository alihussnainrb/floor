import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { useConfirm } from '@/components/Confirm'
import { ClaimCodesDialog } from '@/components/devices/ClaimCodesDialog'
import { shortFingerprint } from '@/components/devices/shared'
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
import { useDevices } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatDate, formatWhen } from '@/lib/utils'

const key = (slug: string, what: string) => ['projects', slug, 'provisioning', what] as const
const count = new Intl.NumberFormat('en-GB')

function plural(n: number, word: string, many = `${word}s`) {
  return `${count.format(n)} ${n === 1 ? word : many}`
}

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

function Pill({ tone, children }: { tone: 'plain' | 'green' | 'violet' | 'amber' | 'red'; children: React.ReactNode }) {
  const tones = {
    plain: 'bg-[#F0F3F0] text-[#414B44]',
    green: 'bg-success-bg text-success',
    violet: 'bg-[#EEE8FC] text-[#5A3DB5]',
    amber: 'bg-warning-bg text-warning',
    red: 'bg-destructive-bg text-destructive',
  }
  return (
    <span className={cn('inline-flex shrink-0 rounded-full px-2 py-0.5 text-[12px] font-medium', tones[tone])}>
      {children}
    </span>
  )
}

// ---- Quarantine ---------------------------------------------------------------------------

function why(d: QuarantinedDevice): { label: string; tone: 'violet' | 'amber' | 'plain' } {
  if (d.ca_name) return { label: `Signed by ${d.ca_name}`, tone: 'violet' }
  if (d.cert_issuer) return { label: "Issuer you don't trust", tone: 'amber' }
  if (d.claim_code_hint) return { label: 'Claim code', tone: 'plain' }
  return { label: 'No proof', tone: 'plain' }
}

function QuarantineRow({ d, groups, first }: { d: QuarantinedDevice; groups: EnrollmentGroup[]; first: boolean }) {
  const [asking, setAsking] = useState<'admit' | 'reject' | null>(null)
  const w = why(d)
  return (
    <div className={cn('flex flex-wrap items-center justify-between gap-3 py-3.5', !first && 'border-t border-border')}>
      <div className="flex min-w-0 flex-[1_1_280px] flex-col gap-1">
        <span className="flex flex-wrap items-center gap-2">
          <span
            className={cn('size-2 rounded-full', w.tone === 'violet' ? 'bg-[#8763E0]' : w.tone === 'amber' ? 'bg-warning' : 'bg-[#9AA39D]')}
            aria-hidden="true"
          />
          <span className="font-mono font-medium break-all text-heading">{d.hardware_id}</span>
          <Pill tone={w.tone}>{w.label}</Pill>
        </span>
        <span className="text-[14px] text-muted-foreground">
          First seen {formatWhen(d.first_seen_at)}
          {d.attempts > 1 ? ` · tried ${count.format(d.attempts)} times` : ''}
          {d.kind ? ` · says it's a ${d.kind}` : ' · reports no device type'}
        </span>
        <span className="text-[13px] [overflow-wrap:anywhere] text-subtle">
          {d.cert_issuer ? (
            <>
              Issuer <span className="font-mono">{d.cert_issuer}</span> ·{' '}
            </>
          ) : d.claim_code_hint ? (
            <>
              Code <span className="font-mono">{d.claim_code_hint}</span> ·{' '}
            </>
          ) : null}
          {d.reason}
        </span>
      </div>
      <span className="flex gap-1.5">
        <Button size="sm" variant="secondary" onClick={() => setAsking('admit')} aria-label={`Let in ${d.hardware_id}`}>
          Let in
        </Button>
        <Button size="sm" variant="danger-outline" onClick={() => setAsking('reject')} aria-label={`Reject ${d.hardware_id}`}>
          Reject…
        </Button>
      </span>
      {asking === 'admit' ? <AdmitDialog d={d} groups={groups} onClose={() => setAsking(null)} /> : null}
      {asking === 'reject' ? <RejectDialog d={d} onClose={() => setAsking(null)} /> : null}
    </div>
  )
}

function AdmitDialog({ d, groups, onClose }: { d: QuarantinedDevice; groups: EnrollmentGroup[]; onClose: () => void }) {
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
            <div className="rounded-xl bg-[#F6F8F6] p-3 text-[14px]">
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

function RejectDialog({ d, onClose }: { d: QuarantinedDevice; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const [reason, setReason] = useState('')
  const reject = useProvisioningMutation(
    slug,
    (r: string) => api.rejectDevice(slug, d.id, r),
    (r) => `${r.hardware_id} rejected; its key is blocked`,
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[500px]">
        <DialogHeader>
          <DialogTitle>Reject {d.hardware_id}?</DialogTitle>
          <DialogDescription>
            Floor blocks its key{d.cert_issuer ? ' and its certificate' : ''} in this project, so it can't ask again. A
            device that should be here has to come back with a new key.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            reject.mutate(reason, { onSuccess: onClose })
          }}
        >
          <Field label="Why (optional)" htmlFor="rej-reason" hint="Shown in the enrollment log.">
            <Input
              id="rej-reason"
              value={reason}
              maxLength={300}
              onChange={(e) => setReason(e.target.value)}
              placeholder="A supplier's test unit"
            />
          </Field>
          {reject.error ? <Alert tone="danger">{errorMessage(reject.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" variant="danger" disabled={reject.isPending}>
              {reject.isPending ? 'Rejecting…' : 'Reject and block'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function Quarantine({ list, groups }: { list: QuarantinedDevice[]; groups: EnrollmentGroup[] }) {
  return (
    <section aria-labelledby="pv-q" className="flex flex-col overflow-hidden rounded-[22px] bg-shell p-[5px]">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-t-[17px] bg-[#1D2127] px-5 py-4 text-white">
        <div className="flex flex-col gap-0.5">
          <span className="text-[13px] font-medium text-white/70">Quarantine</span>
          <h2 id="pv-q" className="m-0 text-[18px] font-medium tracking-[-0.01em] text-white">
            {list.length === 0
              ? 'Nobody is waiting'
              : `${plural(list.length, 'unknown device')} ${list.length === 1 ? 'wants' : 'want'} in`}
          </h2>
        </div>
        <span className="text-[14px] text-white/70">
          {list.length === 0
            ? 'A device no enrollment group admits waits here.'
            : "They can't send data or take commands until you decide."}
        </span>
      </div>
      <div className="flex flex-col rounded-b-[17px] border border-t-0 border-border bg-white px-5 pt-1 pb-4">
        {list.map((d, i) => (
          <QuarantineRow key={d.id} d={d} groups={groups} first={i === 0} />
        ))}
        <p className={cn('m-0 text-[13px] text-muted-foreground', list.length > 0 ? 'border-t border-border pt-3' : 'pt-3')}>
          Letting a device in puts it in the enrollment group you pick. Rejecting blocks its key and certificate in this
          project.
        </p>
      </div>
    </section>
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
  return (
    <div className="flex flex-col gap-3 rounded-[20px] border border-border bg-white p-[18px]">
      <span className="flex items-start justify-between gap-2">
        <span className="flex flex-wrap gap-1.5">
          <Pill tone="plain">{certificate ? 'Certificate' : 'Claim code'}</Pill>
          {!g.enabled ? <Pill tone="plain">Off</Pill> : full ? <Pill tone="amber">Full</Pill> : <Pill tone="green">Open</Pill>}
        </span>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon" className="-mt-1.5 -mr-1.5 size-8" aria-label={`${g.name} actions`}>
              <EllipsisIcon className="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {certificate ? null : <DropdownMenuItem onSelect={() => setCodes(true)}>Make claim codes…</DropdownMenuItem>}
            <DropdownMenuItem onSelect={() => toggle.mutate(!g.enabled)}>
              {g.enabled ? 'Turn off' : 'Turn on'}
            </DropdownMenuItem>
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
      <strong className="font-medium text-heading">{g.name}</strong>
      <span className="text-[14px] [overflow-wrap:anywhere] text-muted-foreground">{blurb}</span>
      <span className="mt-auto flex justify-between gap-2 text-[13px] text-muted-foreground">
        <span>
          {certificate
            ? g.slots !== null
              ? `${count.format(g.used)} of ${count.format(g.slots)} slots used`
              : `${plural(g.used, 'device')} · no limit`
            : `${count.format(g.used)} claimed, ${plural(g.codes_unused, 'code')} unused`}
        </span>
        {g.slots ? <span className="tabular-nums">{Math.round(share * 100)}%</span> : null}
      </span>
      {g.slots ? (
        <span className="flex h-1.5 overflow-hidden rounded-full bg-[#E0E5E0]" aria-hidden="true">
          <span className={cn('rounded-full', full ? 'bg-warning' : 'bg-[#179A76]')} style={{ width: `${share * 100}%` }} />
        </span>
      ) : null}
      <span className="text-[13px] text-muted-foreground">
        {[
          g.slots !== null && !full ? `${count.format(g.slots - g.used)} left` : null,
          g.device_type ? `joins as ${g.device_type}` : null,
          g.last_enrolled_at ? `last joined ${formatWhen(g.last_enrolled_at)}` : 'nobody joined yet',
        ]
          .filter(Boolean)
          .join(' · ')}
      </span>
      {toggle.error ? <span className="text-[13px] text-destructive">{errorMessage(toggle.error)}</span> : null}
      {codes ? <ClaimCodesDialog open onOpenChange={(o) => !o && setCodes(false)} group={g} /> : null}
    </div>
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

function CaRow({ c, first }: { c: CertificateAuthority; first: boolean }) {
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
    <div className={cn('flex items-start justify-between gap-3 py-3.5', !first && 'border-t border-border')}>
      <div className="flex min-w-0 flex-col gap-1">
        <span className="flex flex-wrap items-center gap-2">
          <span className="font-medium text-heading">{c.name}</span>
          <Badge tone={caTone[c.state]}>{caLabel[c.state]}</Badge>
        </span>
        <span className="text-[14px] [overflow-wrap:anywhere] text-muted-foreground">
          {c.subject} · {plural(c.devices, 'device')} · {expired ? 'expired' : 'expires'} {formatDate(c.not_after)}
        </span>
        <span className="font-mono text-[12.5px] text-subtle">SHA-256 {shortFingerprint(c.fingerprint)}</span>
        {set.error ? <span className="text-[13px] text-destructive">{errorMessage(set.error)}</span> : null}
      </div>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="icon" className="size-8 shrink-0" aria-label={`${c.name} actions`}>
            <EllipsisIcon className="size-4" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {c.state !== 'trusted' ? <DropdownMenuItem onSelect={() => set.mutate('trusted')}>Trust</DropdownMenuItem> : null}
          {c.state === 'trusted' ? (
            <DropdownMenuItem onSelect={() => set.mutate('retiring')}>Mark as retiring</DropdownMenuItem>
          ) : null}
          {c.state !== 'blocked' ? (
            <DropdownMenuItem
              tone="danger"
              onSelect={() =>
                confirm({
                  title: `Block ${c.name}?`,
                  description:
                    'New claims with a certificate from it are refused. Devices already in keep working; revoke them on their pages if they should go too.',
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
    </div>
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
  enrolled: 'bg-[#179A76]',
  approved: 'bg-[#179A76]',
  quarantined: 'bg-[#8763E0]',
  rejected: 'bg-destructive',
  refused: 'bg-warning',
}

function EventRow({ e, first }: { e: EnrollmentEvent; first: boolean }) {
  return (
    <div className={cn('grid grid-cols-[92px_1fr] gap-3 py-3 text-[14px]', !first && 'border-t border-border')}>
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
  const devices = useDevices(true, slug)
  const [dialog, setDialog] = useState<'group' | 'ca' | null>(null)

  const waiting = quarantine.data ?? []
  const groupList = groups.data ?? []
  const caList = cas.data ?? []
  const enrolled = (devices.data ?? []).filter((d) => d.project === slug && d.status === 'active').length
  const trusted = caList.filter((c) => c.state !== 'blocked').length
  const error = quarantine.error ?? groups.error ?? cas.error

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title={
          waiting.length
            ? `${plural(waiting.length, 'device')} ${waiting.length === 1 ? 'is' : 'are'} waiting in quarantine`
            : 'Provisioning'
        }
        description={`${count.format(enrolled)} enrolled · ${plural(groupList.length, 'enrollment group')} · ${plural(trusted, 'certificate authority', 'certificate authorities')} you trust`}
        actions={
          <Button variant="secondary" onClick={() => setDialog('group')}>
            <PlusIcon className="size-4" aria-hidden="true" />
            New enrollment group
          </Button>
        }
      />
      {error ? <Alert tone="danger">{errorMessage(error)}</Alert> : null}

      {quarantine.isPending ? (
        <p className="m-0 text-muted-foreground">Loading quarantine…</p>
      ) : (
        <Quarantine list={waiting} groups={groupList} />
      )}

      <section aria-labelledby="pv-groups" className="flex flex-col gap-3">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 id="pv-groups" className="m-0 text-[15px] font-medium text-heading">
            Enrollment groups
          </h2>
          <span className="text-[13px] text-muted-foreground">How a new device proves it's yours</span>
        </div>
        {groups.isPending ? null : groupList.length === 0 ? (
          <Card className="items-start gap-3 p-6">
            <h3 className="m-0 text-[16px] font-medium text-heading">No enrollment groups yet</h3>
            <p className="m-0 max-w-[600px] text-muted-foreground">
              Without one, every new device waits in quarantine for you. Add the CA that signs your devices at the
              factory and a group for each batch, or a claim-code group for devices with a code on the label.
            </p>
            <Button onClick={() => setDialog('group')}>Create a group</Button>
          </Card>
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-4">
            {groupList.map((g) => (
              <GroupCard key={g.id} g={g} />
            ))}
          </div>
        )}
      </section>

      <div className="grid items-start gap-5 lg:grid-cols-2">
        <Card className="gap-1 px-5 py-4" aria-labelledby="pv-cas">
          <div className="flex items-center justify-between gap-2">
            <h2 id="pv-cas" className="m-0 text-[15px] font-medium text-heading">
              Certificate authorities
            </h2>
            <Button size="sm" variant="secondary" onClick={() => setDialog('ca')}>
              Add CA
            </Button>
          </div>
          {cas.isPending ? null : caList.length === 0 ? (
            <p className="m-0 py-3 text-[14px] text-muted-foreground">
              None yet. Add the CA your factory signs device certificates with, and devices that present one can join
              by certificate.
            </p>
          ) : (
            caList.map((c, i) => <CaRow key={c.id} c={c} first={i === 0} />)
          )}
        </Card>

        <Card className="gap-1 px-5 py-4" aria-labelledby="pv-log">
          <h2 id="pv-log" className="m-0 text-[15px] font-medium text-heading">
            Recent enrollments
          </h2>
          {events.error ? (
            <p className="m-0 py-3 text-[14px] text-destructive">{errorMessage(events.error)}</p>
          ) : (events.data ?? []).length === 0 ? (
            <p className="m-0 py-3 text-[14px] text-muted-foreground">
              Every claim, decision and refusal shows here.
            </p>
          ) : (
            (events.data ?? []).map((e, i) => <EventRow key={e.id} e={e} first={i === 0} />)
          )}
        </Card>
      </div>

      {dialog === 'group' ? <NewGroupDialog cas={caList} onClose={() => setDialog(null)} /> : null}
      {dialog === 'ca' ? <AddCaDialog onClose={() => setDialog(null)} /> : null}
    </div>
  )
}
