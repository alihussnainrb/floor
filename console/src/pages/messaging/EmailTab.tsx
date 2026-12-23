import { CheckIcon, CopyIcon, EllipsisIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Navigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { MessagingHeader } from '@/components/messaging/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { PageSkeleton } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type DnsRecord, type EmailDomain, type EmailSender, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import {
  useAddEmailDomain,
  useAddEmailSender,
  useAddSuppression,
  useCheckEmailDomain,
  useEmail,
  useFloorTeam,
  useProjects,
  useRemoveEmailDomain,
  useRemoveEmailSender,
  useRemoveSuppression,
  useSuperAdmin,
  useSuppressions,
} from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatWhen } from '@/lib/utils'
import { useForgetGone } from '@/lib/picked'

function DnsBadge({ state }: { state: EmailDomain['spf'] }) {
  if (state === 'pass') return <Badge tone="success">Pass</Badge>
  if (state === 'mismatch') return <Badge tone="warning">Wrong value</Badge>
  return <Badge tone="danger">Missing</Badge>
}

function DmarcBadge({ policy }: { policy?: string | null }) {
  if (!policy) return <Badge tone="danger">Missing</Badge>
  return <Badge tone={policy === 'none' ? 'warning' : 'success'}>p={policy}</Badge>
}

function Stat({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="rounded-xl border border-border bg-card px-4 py-3.5">
      <div className="text-[14px] text-subtle">{label}</div>
      {children}
    </div>
  )
}

function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="secondary"
      size="sm"
      className="min-h-8 px-2.5"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 2000)
        } catch {
          // clipboard blocked: the value is selectable
        }
      }}
    >
      {copied ? <CheckIcon className="size-4" /> : <CopyIcon className="size-4" />}
      {copied ? 'Copied' : 'Copy'}
    </Button>
  )
}

function RecordBox({ r }: { r: DnsRecord }) {
  return (
    <div className="rounded-lg border border-border px-3 py-2.5 text-[14px]">
      <div className="flex items-center justify-between gap-2">
        <span className="font-medium text-heading">
          {r.purpose} · {r.kind} {r.ok ? <CheckIcon className="inline size-4 text-success" aria-label="in place" /> : null}
        </span>
        <CopyButton text={r.value} />
      </div>
      <div className="mt-1 font-mono text-[12px] break-all text-foreground select-all">
        {r.name} → {r.value}
      </div>
    </div>
  )
}

function RecordsPanel({ d, enforce }: { d: EmailDomain; enforce: boolean }) {
  const check = useCheckEmailDomain()
  const missing = d.records.filter((r) => !r.ok)
  // Floor's own domain (no project) sends without them: the relay checks and signs it.
  const own = d.project == null
  return (
    <section
      aria-labelledby="em-fix"
      className="flex min-w-0 flex-col gap-2.5 rounded-xl border border-border bg-card px-4 py-4"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <h2 id="em-fix" className="m-0 text-[15px] font-medium break-all text-heading">
          {!missing.length ? `${d.domain} is set up` : own ? `${d.domain} is sending` : `Add these records for ${d.domain}`}
        </h2>
        <Button variant="secondary" size="sm" disabled={check.isPending} onClick={() => check.mutate(d.id)}>
          {check.isPending ? 'Checking…' : 'Check now'}
        </Button>
      </div>
      <p className="m-0 text-[14px] text-subtle">
        {!missing.length
          ? 'SPF, DKIM and DMARC are in place.'
          : own
            ? 'It’s Floor’s own domain, so it sends now and the relay signs its mail. Add these records too if you want Floor’s own signature on it; Floor checks every 10 minutes.'
            : 'Add them at your DNS host. Floor checks every 10 minutes and sends from this domain once SPF and DKIM pass.'}
        {d.checked_at ? ` Last checked ${formatWhen(d.checked_at)}.` : ''}
        {!enforce ? ' This floord sends regardless (DNS checks not enforced, for development).' : ''}
      </p>
      {d.check_error ? <Alert tone="warning">The last check couldn&apos;t finish: {d.check_error}</Alert> : null}
      {check.error ? <Alert tone="danger">{errorMessage(check.error)}</Alert> : null}
      {(missing.length ? missing : d.records).map((r) => (
        <RecordBox key={r.purpose} r={r} />
      ))}
    </section>
  )
}

function AddDomainDialog({ open, onOpenChange, onAdded }: { open: boolean; onOpenChange: (o: boolean) => void; onAdded: (id: string) => void }) {
  const projects = useProjects()
  const add = useAddEmailDomain()
  const [domain, setDomain] = useState('')
  // On a project's page the domain is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const valid = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$/.test(domain)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    const d = await add.mutateAsync({ domain, project: project || undefined }).catch(() => null)
    if (d) {
      onOpenChange(false)
      onAdded(d.id)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[520px]">
        <DialogHeader>
          <DialogTitle>Add sending domain</DialogTitle>
          <DialogDescription>
            Floor makes a DKIM key for the domain and lists the DNS records to add. Use a subdomain per product, like street-lights.example.com.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Domain" htmlFor="em-domain" error={domain && !valid ? 'A domain name, lowercase, like street-lights.example.com' : null}>
            <Input
              id="em-domain"
              value={domain}
              onChange={(e) => setDomain(e.target.value.trim().toLowerCase())}
              placeholder="street-lights.example.com"
              className="font-mono"
            />
          </Field>
          {scoped ? null : (
            <Field label="Used by" htmlFor="em-project">
              <Select
                id="em-project"
                value={project}
                onValueChange={setProject}
                options={[
                  { value: '', label: 'The platform (invites, password resets)' },
                  ...(projects.data ?? []).map((p) => ({ value: p.slug, label: `${p.slug} · ${p.name}` })),
                ]}
              />
            </Field>
          )}
          {add.error ? <Alert tone="danger">{errorMessage(add.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || add.isPending}>
              {add.isPending ? 'Adding…' : 'Add domain'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function AddSenderDialog({ open, onOpenChange, domains }: { open: boolean; onOpenChange: (o: boolean) => void; domains: EmailDomain[] }) {
  const add = useAddEmailSender()
  const [local, setLocal] = useState('')
  const [domain, setDomain] = useState(domains[0]?.domain ?? '')
  const [name, setName] = useState('')
  const valid = /^[a-z0-9._+-]+$/.test(local) && domain && name.trim()

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    const s = await add.mutateAsync({ address: `${local}@${domain}`, name: name.trim() }).catch(() => null)
    if (s) onOpenChange(false)
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[520px]">
        <DialogHeader>
          <DialogTitle>Add sender</DialogTitle>
          <DialogDescription>The From address and name people see. It belongs to its domain&apos;s project.</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
            <Field label="Address" htmlFor="em-local" error={local && !/^[a-z0-9._+-]+$/.test(local) ? 'Letters, digits and . _ + -' : null}>
              <Input id="em-local" value={local} onChange={(e) => setLocal(e.target.value.trim().toLowerCase())} placeholder="alerts" className="font-mono" />
            </Field>
            <Field label="Domain" htmlFor="em-sender-domain">
              <Select
                id="em-sender-domain"
                value={domain}
                onValueChange={setDomain}
                placeholder="Choose…"
                options={domains.map((d) => ({ value: d.domain, label: `@${d.domain}` }))}
              />
            </Field>
          </div>
          <Field label="Name" htmlFor="em-name">
            <Input id="em-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} placeholder="Street Lights" />
          </Field>
          {add.error ? <Alert tone="danger">{errorMessage(add.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || add.isPending}>
              {add.isPending ? 'Adding…' : 'Add sender'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function SuppressionsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const list = useSuppressions(open)
  const add = useAddSuppression()
  const remove = useRemoveSuppression()
  const [address, setAddress] = useState('')
  const valid = /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(address)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>Suppressed addresses</DialogTitle>
          <DialogDescription>Floor doesn&apos;t send to these. Hard bounces land here on their own; remove an address once it works again.</DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={async (e) => {
            e.preventDefault()
            if (!valid) return
            const ok = await add
              .mutateAsync({ address, detail: '' })
              .then(() => true)
              .catch(() => false)
            if (ok) setAddress('')
          }}
        >
          <div className="min-w-[220px] flex-1">
            <Field label="Add an address" htmlFor="em-suppress">
              <Input id="em-suppress" value={address} onChange={(e) => setAddress(e.target.value.trim())} placeholder="someone@example.com" />
            </Field>
          </div>
          <Button type="submit" variant="secondary" disabled={!valid || add.isPending}>
            Suppress
          </Button>
        </form>
        {add.error || remove.error ? <Alert tone="danger">{errorMessage(add.error ?? remove.error)}</Alert> : null}
        <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[320px]">
          {list.data?.length ? (
            <ul className="m-0 list-none p-0 text-[14px]">
              {list.data.map((s) => (
                <li key={s.address} className="flex items-center justify-between gap-3 border-b border-divider py-2 last:border-b-0">
                  <div className="min-w-0">
                    <div className="font-medium break-all text-heading">{s.address}</div>
                    <div className="break-words text-muted-foreground">
                      {s.reason === 'bounce' ? 'Bounced' : s.reason === 'complaint' ? 'Complaint' : `Added by ${s.created_by}`} · {formatWhen(s.created_at)}
                      {s.detail ? ` · ${s.detail}` : ''}
                    </div>
                  </div>
                  <Button variant="ghost" size="sm" disabled={remove.isPending} onClick={() => remove.mutate(s.address)}>
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="m-0 text-[14px] text-subtle">{list.isLoading ? 'Loading…' : 'No suppressed addresses.'}</p>
          )}
        </ScrollArea>
      </DialogContent>
    </Dialog>
  )
}

/**
 * Domains and senders on Floor's own relay, which Floor's team looks after. A customer's email goes
 * through a provider of theirs, or Floor's built-in sender: both are on Providers.
 */
export function EmailTab() {
  const superAdmin = useSuperAdmin()
  const floorTeam = useFloorTeam()
  const slug = useProjectSlug()
  if (superAdmin === undefined) return <PageSkeleton />
  if (slug && !floorTeam) return <Navigate to={paths.providers(slug)} replace />
  return <EmailRelay />
}

function EmailRelay() {
  const email = useEmail()
  // On a project's page, only its own domains and senders (not the platform's).
  const scoped = useProjectSlug()
  const removeDomain = useRemoveEmailDomain()
  const removeSender = useRemoveEmailSender()
  const check = useCheckEmailDomain()
  const [picked, setPicked] = useState<string | null>(null)
  const [adding, setAdding] = useState<'domain' | 'sender' | null>(null)
  const [suppressions, setSuppressions] = useState(false)
  // What to remove stays set while the dialog fades out; `removeOpen` drives it.
  const [removing, setRemoving] = useState<{ domain?: EmailDomain; sender?: EmailSender } | null>(null)
  const [removeOpen, setRemoveOpen] = useState(false)
  const askRemove = (r: { domain?: EmailDomain; sender?: EmailSender }) => {
    setRemoving(r)
    setRemoveOpen(true)
  }
  const o = email.data
  const domains = (o?.domains ?? []).filter((d) => !scoped || d.project === scoped)
  const senders = (o?.senders ?? []).filter((s) => !scoped || s.project === scoped)
  useForgetGone(picked, o ? domains.map((d) => d.id) : undefined, () => setPicked(null))
  const selected = domains.find((d) => d.id === picked) ?? domains.find((d) => d.records.some((r) => !r.ok)) ?? domains[0]

  return (
    <div className="flex flex-col gap-6">
      <MessagingHeader
        title={scoped ? 'Email domains' : 'Email senders'}
        description={
          scoped
            ? "The domains and addresses this project's email comes from. Each domain needs SPF, DKIM and DMARC so mail lands in the inbox."
            : 'Floor sends through one SMTP relay. Each sending domain needs SPF, DKIM and DMARC so mail lands in the inbox.'
        }
        actions={
          <Button onClick={() => setAdding('domain')}>
            <PlusIcon className="size-4" />
            Add sending domain
          </Button>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {email.error ? <Alert tone="danger">{errorMessage(email.error)}</Alert> : null}
          {o && !o.configured ? (
            <Alert tone="warning">
              Email is off: set <span className="font-mono">notify.smtp_url</span> in floord&apos;s config. Messages stay queued until then.
            </Alert>
          ) : null}

          {o && !scoped ? (
            <section aria-label="Relay" className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3">
              <Stat label="SMTP relay">
                <div className="font-medium break-words text-heading">{o.relay}</div>
                <div className="text-[13px] text-muted-foreground">set in floord&apos;s config; any SMTP works</div>
              </Stat>
              <Stat label="Sent today">
                <div className="text-[22px] font-medium text-heading">{o.sent_today.toLocaleString('en-US')}</div>
              </Stat>
              <Stat label="Failed, 30 days">
                <div className="text-[22px] font-medium text-heading">{o.bounce_rate_30d.toFixed(1)}%</div>
              </Stat>
              <Stat label="Suppressed addresses">
                <div className="text-[22px] font-medium text-heading">{o.suppressed}</div>
                <button
                  type="button"
                  onClick={() => setSuppressions(true)}
                  className="cursor-pointer border-0 bg-transparent p-0 text-[13px] font-medium text-brand hover:text-primary-hover"
                >
                  View list
                </button>
              </Stat>
            </section>
          ) : null}

          {o && domains.length === 0 ? (
            <Card className="flex flex-col items-start gap-3 px-6 py-8">
              <h2 className="m-0 text-base font-medium">No sending domains yet</h2>
              <p className="m-0 max-w-[560px] text-subtle">
                {scoped ? 'Add the domain this project sends from, like street-lights.example.com.' : 'Add a domain per product (and one for the platform).'}{' '}
                Floor signs every email with the domain&apos;s DKIM key and shows the DNS records to add.
              </p>
              <Button onClick={() => setAdding('domain')}>
                <PlusIcon className="size-4" />
                Add domain
              </Button>
            </Card>
          ) : null}

          {domains.length ? (
            <Card aria-labelledby="em-domains" className="gap-0 overflow-hidden p-0">
              <div className="border-b border-divider px-4 py-3.5">
                <h2 id="em-domains" className="m-0 text-[15px] font-medium text-heading">
                  Domains
                </h2>
              </div>
              <Table stackBelow={700} className="text-[14px]">
                <TableHeader className="bg-card">
                  <TableRow>
                    <TableHead>Domain</TableHead>
                    <TableHead>SPF</TableHead>
                    <TableHead>DKIM</TableHead>
                    <TableHead>DMARC</TableHead>
                    <TableHead>{scoped ? 'Senders' : 'Used by'}</TableHead>
                    <TableHead>
                      <span className="sr-only">Actions</span>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {domains.map((d) => (
                    <TableRow
                      key={d.id}
                      aria-selected={selected?.id === d.id}
                      onClick={() => setPicked(d.id)}
                      className={cn('cursor-pointer', selected?.id === d.id ? 'bg-active' : !d.can_send ? 'bg-destructive-bg' : '')}
                    >
                      <TableCell className="font-medium break-all text-heading">{d.domain}</TableCell>
                      <TableCell>
                        <DnsBadge state={d.spf} />
                      </TableCell>
                      <TableCell>
                        <DnsBadge state={d.dkim} />
                      </TableCell>
                      <TableCell>
                        <DmarcBadge policy={d.dmarc} />
                      </TableCell>
                      <TableCell className="break-words">
                        {scoped
                          ? d.senders.length
                            ? `${d.senders.length} sender${d.senders.length === 1 ? '' : 's'}`
                            : 'No senders'
                          : `${d.project ?? 'platform'}${d.senders.length ? ` · ${d.senders.length} sender${d.senders.length === 1 ? '' : 's'}` : ' · no senders'}`}
                        {!d.can_send ? <strong className="text-destructive"> · sending paused</strong> : null}
                      </TableCell>
                      <TableCell data-actions onClick={(e) => e.stopPropagation()}>
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <Button variant="ghost" size="icon" aria-label={`Actions for ${d.domain}`}>
                              <EllipsisIcon className="size-4" />
                            </Button>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="end">
                            <DropdownMenuItem onSelect={() => setPicked(d.id)}>Show DNS records</DropdownMenuItem>
                            <DropdownMenuItem onSelect={() => check.mutate(d.id)}>Check DNS now</DropdownMenuItem>
                            <DropdownMenuSeparator />
                            <DropdownMenuItem tone="danger" onSelect={() => askRemove({ domain: d })}>
                              Remove domain
                            </DropdownMenuItem>
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </Card>
          ) : null}

          {o && domains.length ? (
            <div className="flex flex-col gap-5">
              {selected ? <RecordsPanel key={selected.id} d={selected} enforce={o.enforce_dns} /> : null}
              <section aria-labelledby="em-senders" className="flex min-w-0 flex-col gap-2 rounded-xl border border-border bg-card px-4 py-4">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex flex-col gap-0.5">
                    <h2 id="em-senders" className="m-0 text-[15px] font-medium text-heading">
                      Senders
                    </h2>
                    <span className="text-[13px] text-muted-foreground">The From address and name people see.</span>
                  </div>
                  <Button variant="secondary" size="sm" onClick={() => setAdding('sender')}>
                    <PlusIcon className="size-4" />
                    Add sender
                  </Button>
                </div>
                {senders.length ? (
                  <ul className="m-0 list-none p-0 text-[14px]">
                    {senders.map((s) => (
                      <li key={s.id} className="flex items-start justify-between gap-2 border-b border-divider py-2 last:border-b-0">
                        <div className="min-w-0">
                          <div className="font-medium break-all text-heading">{s.address}</div>
                          <div className={s.can_send ? 'text-muted-foreground' : 'text-destructive'}>
                            &ldquo;{s.name}&rdquo;{scoped ? '' : ` · ${s.project ?? 'platform'}`}
                            {s.can_send ? '' : ' · paused until DKIM and SPF pass'}
                          </div>
                        </div>
                        <Button variant="ghost" size="sm" onClick={() => askRemove({ sender: s })}>
                          Remove
                        </Button>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="m-0 text-[14px] text-subtle">
                    No senders yet. Add the From address {scoped ? 'this project sends' : 'products send'} as, like alerts@{domains[0].domain}.
                  </p>
                )}
              </section>
            </div>
          ) : null}
        </div>
        {o && scoped ? (
          <aside className="rail">
            <section className="flex flex-col gap-3">
              <h3 className="m-0 text-[12px] font-medium text-faint">Across Floor</h3>
              <dl className="m-0 flex flex-col gap-2.5">
                <div className="flex items-baseline gap-3">
                  <dt className="w-[120px] shrink-0 text-muted-foreground">Sent today</dt>
                  <dd className="m-0 text-ink tabular-nums">{o.sent_today.toLocaleString('en-US')}</dd>
                </div>
                <div className="flex items-baseline gap-3">
                  <dt className="w-[120px] shrink-0 text-muted-foreground">Failed, 30 days</dt>
                  <dd className="m-0 text-ink tabular-nums">{o.bounce_rate_30d.toFixed(1)}%</dd>
                </div>
              </dl>
              <span className="text-[13px] text-faint">The relay is Floor&apos;s, shared by every project.</span>
            </section>
            <section className="flex flex-col gap-2">
              <h3 className="m-0 text-[12px] font-medium text-faint">Suppressed addresses</h3>
              <span className="text-[13.5px] text-muted-foreground">
                Floor doesn&apos;t send to {o.suppressed.toLocaleString('en-US')} address{o.suppressed === 1 ? '' : 'es'} that bounced or complained, for any
                project.
              </span>
              <button
                type="button"
                onClick={() => setSuppressions(true)}
                className="cursor-pointer self-start border-0 bg-transparent p-0 text-[13.5px] text-ink hover:underline"
              >
                See the list
              </button>
            </section>
            <section className="flex flex-col gap-2">
              <h3 className="m-0 text-[12px] font-medium text-faint">Why DNS</h3>
              <span className="text-[13.5px] text-muted-foreground">
                SPF says Floor may send for the domain, DKIM signs each email, and DMARC tells inboxes what to do with mail that fails both.
              </span>
            </section>
          </aside>
        ) : null}
      </div>

      <AddDomainDialog open={adding === 'domain'} onOpenChange={(o) => setAdding(o ? 'domain' : null)} onAdded={setPicked} />
      {adding === 'sender' ? <AddSenderDialog open onOpenChange={(o) => setAdding(o ? 'sender' : null)} domains={domains} /> : null}
      <SuppressionsDialog open={suppressions} onOpenChange={setSuppressions} />
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={removing?.domain ? 'Remove this domain?' : 'Remove this sender?'}
        description={
          removing?.domain ? (
            <>
              Its DKIM key and its {removing.domain.senders.length} sender
              {removing.domain.senders.length === 1 ? '' : 's'} go too; queued mail from them won&apos;t send.
            </>
          ) : (
            <>Products can no longer send as {removing?.sender?.address}.</>
          )
        }
        confirmLabel={removing?.domain ? 'Remove domain' : 'Remove sender'}
        onConfirm={() => (removing?.domain ? removeDomain.mutateAsync(removing.domain.id) : removeSender.mutateAsync(removing?.sender?.id ?? ''))}
      />
    </div>
  )
}
