import { CheckIcon, ChevronDownIcon, CircleCheckIcon, CopyIcon, EllipsisIcon, PlusIcon, RefreshCwIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { FloorMark } from '@/components/brand/FloorLogo'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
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
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import {
  type Certificate,
  type CreateRoute,
  type DomainCheck,
  type DomainRecord,
  errorMessage,
  type GatewayRoute,
  type RouteKind,
} from '@/lib/api'
import {
  useCertificates,
  useCheckDomain,
  useCreateRoute,
  useDeleteRoute,
  useGatewayDomains,
  useGatewayOverview,
  useGatewayRoutes,
  useProjects,
  useRenewCertificate,
  useUpdateRoute,
} from '@/lib/queries'
import { cn, formatDate, formatWhen } from '@/lib/utils'
import { hostnameError } from '@/lib/validate'

const KINDS: { value: RouteKind; label: string; needsProject: boolean }[] = [
  { value: 'upstream', label: "A project's app or backend", needsProject: true },
  { value: 'floor', label: 'Floor itself (console and API)', needsProject: false },
  { value: 'redirect', label: 'Another address (redirect)', needsProject: false },
  { value: 'media', label: 'Live video (WebRTC)', needsProject: false },
  { value: 'mqtt', label: 'Devices (MQTTS on 8883)', needsProject: false },
]

function target(r: GatewayRoute): string {
  switch (r.kind) {
    case 'floor':
      return 'Floor itself: the console and the API'
    case 'upstream':
      return r.upstreams.join(', ') || 'No app address yet'
    case 'redirect':
      return `Sends people to ${r.redirect_to ?? '?'}`
    case 'media':
      return 'Live video for viewers'
    case 'mqtt':
      return 'Devices, over MQTTS'
    case 'functions':
      return "The project's functions, started when needed"
  }
}

function certBadge(c: Certificate | undefined, selfSigned: boolean) {
  if (selfSigned) return <Badge tone="neutral">Self-signed (development)</Badge>
  if (!c) return <Badge tone="neutral">No certificate yet</Badge>
  switch (c.status) {
    case 'active':
      return <Badge tone="success">Certificate valid</Badge>
    case 'pending':
    case 'issuing':
      return <Badge tone="info">Getting a certificate…</Badge>
    case 'failed':
      return <Badge tone="danger">Certificate failed</Badge>
    case 'expired':
      return <Badge tone="danger">Certificate expired</Badge>
  }
}

/** The address's DNS, in a word. */
function dnsBadge(d: DomainCheck | undefined) {
  if (!d) return <Badge tone="neutral">Checking DNS…</Badge>
  switch (d.state) {
    case 'valid':
      return (
        <Badge tone="success">
          <CircleCheckIcon className="size-3.5" aria-hidden="true" />
          Valid configuration
        </Badge>
      )
    case 'pending_dns':
      return <Badge tone="warning">Pending DNS</Badge>
    case 'wrong_records':
      return <Badge tone="danger">Invalid configuration</Badge>
    case 'proxied':
      return <Badge tone="warning">Behind Cloudflare&apos;s proxy</Badge>
    case 'unknown':
      return <Badge tone="neutral">Can&apos;t check DNS</Badge>
  }
}

/** DNS no longer stands in the way of its certificate. */
function dnsReady(d: DomainCheck | undefined) {
  return !d || d.state === 'valid' || d.state === 'proxied' || d.state === 'unknown'
}

function CopyValue({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="ghost"
      size="icon"
      className="size-7 shrink-0 text-muted-foreground"
      aria-label={copied ? 'Copied' : `Copy ${label}`}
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
      {copied ? <CheckIcon className="size-3.5 text-success" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
    </Button>
  )
}

function Records({ records, cloudflare, tone }: { records: DomainRecord[]; cloudflare: boolean; tone?: 'remove' }) {
  return (
    <div className={cn('overflow-hidden rounded-xl border bg-card', tone === 'remove' ? 'border-destructive-border' : 'border-border')}>
      <Table stackBelow={cloudflare ? 600 : 480} className="text-[14px]">
        <TableHeader className={tone === 'remove' ? 'bg-destructive-bg' : undefined}>
          <TableRow>
            <TableHead>Type</TableHead>
            <TableHead>Name</TableHead>
            <TableHead>Value</TableHead>
            {cloudflare ? <TableHead>Proxy</TableHead> : null}
          </TableRow>
        </TableHeader>
        <TableBody>
          {records.map((r) => (
            <TableRow key={`${r.kind} ${r.name} ${r.value}`}>
              <TableCell className="font-mono text-heading">{r.kind}</TableCell>
              <TableCell>
                <span className="inline-flex max-w-full items-center gap-1">
                  <span className="font-mono break-all text-heading select-all">{r.name}</span>
                  {tone === 'remove' ? null : <CopyValue text={r.name} label={`name ${r.name}`} />}
                </span>
              </TableCell>
              <TableCell>
                <span className="inline-flex max-w-full items-center gap-1">
                  <span className="font-mono break-all text-heading select-all">{r.value}</span>
                  {tone === 'remove' ? null : <CopyValue text={r.value} label={`value ${r.value}`} />}
                </span>
              </TableCell>
              {cloudflare ? <TableCell className="text-subtle">{tone === 'remove' ? '—' : 'DNS only'}</TableCell> : null}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  )
}

/** How to connect the address: the records to add (and remove) at its DNS provider. */
function DnsPanel({ d }: { d: DomainCheck }) {
  const check = useCheckDomain()
  const [other, setOther] = useState(false)
  const at = d.provider ?? 'your DNS provider'
  const cloudflare = d.provider === 'Cloudflare'
  const valid = d.state === 'valid'
  return (
    <div className="flex flex-col gap-3 rounded-xl border border-border px-4 py-3.5 text-[14px]">
      <p className="m-0 text-foreground">{d.message}</p>
      {!valid && d.remove.length ? (
        <div className="flex flex-col gap-2">
          <h3 className="m-0 text-[14px] font-medium text-heading">Remove {d.remove.length === 1 ? 'this record' : 'these records'} at {at}</h3>
          <Records records={d.remove} cloudflare={false} tone="remove" />
        </div>
      ) : null}
      {!valid && d.records.length ? (
        <div className="flex flex-col gap-2">
          <h3 className="m-0 text-[14px] font-medium text-heading">
            {d.remove.length ? 'Then add' : 'Add'} {d.records.length === 1 ? 'this record' : 'these records'} at {at}
          </h3>
          <Records records={d.records} cloudflare={cloudflare} />
          {d.alternative.length ? (
            <div className="flex flex-col gap-2">
              <button
                type="button"
                className="flex w-fit cursor-pointer items-center gap-1 text-[14px] text-subtle hover:text-heading"
                aria-expanded={other}
                onClick={() => setOther((o) => !o)}
              >
                <ChevronDownIcon className={cn('size-4 transition-transform', other ? 'rotate-180' : '')} aria-hidden="true" />
                {d.records[0]?.kind === 'CNAME' ? 'Or point it by address (A record)' : 'Another way'}
              </button>
              {other ? (
                <>
                  <p className="m-0 text-subtle">
                    Use this if {at} can&apos;t add a CNAME here. A CNAME follows this server if its address changes; an A
                    record doesn&apos;t.
                  </p>
                  <Records records={d.alternative} cloudflare={cloudflare} />
                </>
              ) : null}
            </div>
          ) : null}
        </div>
      ) : null}
      {d.found.length && (valid || !d.remove.length) ? (
        <p className="m-0 text-subtle">
          DNS answers now:{' '}
          {d.found.map((r, i) => (
            <span key={`${r.kind}${r.value}`}>
              {i ? ', ' : ''}
              <span className="font-mono text-foreground">
                {r.kind} {r.value}
              </span>
            </span>
          ))}
        </p>
      ) : null}
      {d.nameservers.length ? (
        <p className="m-0 text-subtle">
          {d.zone}&apos;s DNS is at {d.provider ?? d.nameservers.slice(0, 2).join(', ')}
          {d.provider ? <span className="text-muted-foreground"> ({d.nameservers.slice(0, 2).join(', ')})</span> : null}.
        </p>
      ) : null}
      {d.error ? <p className="m-0 text-subtle">The last lookup didn&apos;t finish: {d.error}</p> : null}
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-divider pt-3">
        <span className="min-w-0 flex-[1_1_260px] text-muted-foreground">
          {valid
            ? `Checked ${formatWhen(d.checked_at)}.`
            : `DNS changes can take a few minutes to reach everyone, longer with a high TTL. Floor checks again every minute and gets the certificate once it points here. Checked ${formatWhen(d.checked_at)}.`}
        </span>
        <Button size="sm" variant="secondary" disabled={check.isPending} onClick={() => check.mutate(d.hostname)}>
          <RefreshCwIcon className={cn('size-4', check.isPending ? 'animate-spin' : '')} aria-hidden="true" />
          {check.isPending ? 'Checking…' : 'Check again'}
        </Button>
      </div>
      {check.error ? (
        <p className="m-0 text-destructive" role="alert">
          {errorMessage(check.error)}
        </p>
      ) : null}
    </div>
  )
}

/** The certificate, once DNS is right: when it ends, or why it failed in plain words. */
function CertLine({ c }: { c: Certificate | undefined }) {
  const renew = useRenewCertificate()
  const [details, setDetails] = useState(false)
  if (!c) return <span className="text-[14px] text-muted-foreground">Certificate requested next</span>
  if (c.status === 'active' && c.not_after && !c.last_error)
    return <span className="text-[14px] text-muted-foreground">Certificate until {formatDate(c.not_after)}</span>
  if (c.status === 'pending' || c.status === 'issuing')
    return <span className="text-[14px] text-info">Getting a certificate…</span>
  if (!c.last_error)
    return <span className="text-[14px] text-muted-foreground">{c.not_after ? `Certificate until ${formatDate(c.not_after)}` : 'No certificate yet'}</span>
  return (
    <span className="flex flex-col items-start gap-1 text-[14px]">
      <span className="text-destructive">
        {c.status === 'active' ? 'Renewal failing: ' : c.status === 'expired' ? 'Certificate expired: ' : 'No certificate: '}
        {c.error_summary ?? c.last_error}
      </span>
      <span className="flex flex-wrap items-center gap-x-3 gap-y-1 text-muted-foreground">
        {c.next_attempt_at ? <span>Tries again {formatWhen(c.next_attempt_at)}</span> : null}
        <button type="button" className="cursor-pointer underline-offset-2 hover:text-heading hover:underline" aria-expanded={details} onClick={() => setDetails((o) => !o)}>
          {details ? 'Hide details' : 'Details'}
        </button>
        <button type="button" className="cursor-pointer underline-offset-2 hover:text-heading hover:underline disabled:opacity-50" disabled={renew.isPending} onClick={() => renew.mutate(c.hostname)}>
          Try now
        </button>
      </span>
      {details ? <span className="font-mono text-[12.5px] break-all text-subtle select-all">{c.last_error}</span> : null}
      {renew.error ? (
        <span className="text-destructive" role="alert">
          {errorMessage(renew.error)}
        </span>
      ) : null}
    </span>
  )
}

function AddAddressDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const projects = useProjects()
  const create = useCreateRoute()
  const [hostname, setHostname] = useState('')
  const [kind, setKind] = useState<RouteKind>('upstream')
  const [project, setProject] = useState('')
  const [path, setPath] = useState('/')
  const [upstream, setUpstream] = useState('')
  const [redirect, setRedirect] = useState('')
  const [touched, setTouched] = useState(false)
  const meta = KINDS.find((k) => k.value === kind)!
  const host = hostname.trim().toLowerCase()
  const owner = projects.data?.find((p) => p.slug === project)
  const problems = {
    hostname: !host ? 'Enter an address.' : hostnameError(host),
    project: meta.needsProject && !project ? 'Choose the project.' : null,
    owned: owner && host && !owner.hostnames.includes(host) ? `Add ${host} to ${owner.name}'s addresses first (its Settings).` : null,
    path: path.startsWith('/') ? null : 'Starts with /',
    upstream: kind === 'upstream' && !/^https?:\/\/\S+$/.test(upstream.trim()) ? 'Like http://127.0.0.1:3000' : null,
    redirect: kind === 'redirect' && !/^https?:\/\/\S+$/.test(redirect.trim()) ? 'A full address, https://…' : null,
  }
  const bad = Object.values(problems).some(Boolean)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setHostname('')
      setKind('upstream')
      setProject('')
      setPath('/')
      setUpstream('')
      setRedirect('')
      setTouched(false)
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (bad) return
    const body: CreateRoute = { hostname: host, kind, path_prefix: path }
    if (project) body.project = project
    if (kind === 'upstream') body.upstreams = [upstream.trim()]
    if (kind === 'redirect') body.redirect_to = redirect.trim()
    const ok = await create.mutateAsync(body).then(() => true).catch(() => false)
    if (ok) close(false)
  }

  const show = (k: keyof typeof problems) => (touched ? problems[k] : null)
  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>Add an address</DialogTitle>
          <DialogDescription>
            Where requests for this address go. Once it&apos;s added, Floor shows the DNS record to create and gets the
            certificate as soon as the address points here.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3.5">
            <Field label="Address" htmlFor="ga-host" error={show('hostname')}>
              <Input id="ga-host" value={hostname} onChange={(e) => setHostname(e.target.value)} placeholder="app.example.com" autoFocus />
            </Field>
            <Field label="Path" htmlFor="ga-path" error={show('path')} hint="/ for everything">
              <Input id="ga-path" value={path} onChange={(e) => setPath(e.target.value)} className="font-mono" />
            </Field>
          </div>
          <Field label="Goes to" htmlFor="ga-kind">
            <Select id="ga-kind" value={kind} onValueChange={(v) => setKind(v as RouteKind)} options={KINDS.map((k) => ({ value: k.value, label: k.label }))} />
          </Field>
          <Field
            label={meta.needsProject ? 'Project' : 'Project (if it belongs to one)'}
            htmlFor="ga-project"
            error={show('project') ?? show('owned')}
          >
            <Select
              id="ga-project"
              value={project}
              onValueChange={setProject}
              placeholder="Choose…"
              options={[
                ...(meta.needsProject ? [] : [{ value: '', label: 'None' }]),
                ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
              ]}
            />
          </Field>
          {kind === 'upstream' ? (
            <Field label="The app's address on this server" htmlFor="ga-up" error={show('upstream')}>
              <Input id="ga-up" value={upstream} onChange={(e) => setUpstream(e.target.value)} placeholder="http://127.0.0.1:3000" className="font-mono" />
            </Field>
          ) : null}
          {kind === 'redirect' ? (
            <Field label="Send people to" htmlFor="ga-to" error={show('redirect')}>
              <Input id="ga-to" value={redirect} onChange={(e) => setRedirect(e.target.value)} placeholder="https://example.com" />
            </Field>
          ) : null}
          {create.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? 'Adding…' : 'Add it'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

interface Host {
  hostname: string
  routes: GatewayRoute[]
  cert?: Certificate
  dns?: DomainCheck
}

function HostRow({
  h,
  selfSigned,
  checksDns,
  onRemove,
}: {
  h: Host
  selfSigned: boolean
  checksDns: boolean
  onRemove: (r: GatewayRoute) => void
}) {
  const update = useUpdateRoute()
  // Open by default while the address isn't connected; the person's choice wins after.
  const [opened, setOpened] = useState<boolean | null>(null)
  const owner = h.routes.find((r) => r.project)?.project ?? null
  const isFloor = h.routes.some((r) => r.kind === 'floor')
  const ready = dnsReady(h.dns)
  const open = checksDns && !!h.dns && (opened ?? (h.dns.state === 'pending_dns' || h.dns.state === 'wrong_records'))
  const panelId = `dns-${h.hostname}`
  return (
    <li className="flex flex-col gap-2.5 border-t border-divider px-4 py-4 first:border-t-0">
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
        <span className="flex min-w-0 flex-[2_1_240px] items-center gap-3">
          {owner ? <ProjectDot slug={owner} size={26} /> : isFloor ? <FloorMark size={26} /> : null}
          <span className="flex min-w-0 flex-col">
            <span className="text-[15px] font-medium break-all text-ink">{h.hostname}</span>
            <span className="text-[14px] text-subtle">{owner ?? (isFloor ? 'Floor itself' : 'No project')}</span>
          </span>
        </span>
        <span className="flex min-w-0 flex-[1_1_240px] items-start justify-between gap-2">
          <span className="flex min-w-0 flex-col items-start gap-1">
            {checksDns ? (
              <>
                {dnsBadge(h.dns)}
                {ready ? <CertLine c={h.cert} /> : null}
              </>
            ) : (
              <>
                {certBadge(h.cert, selfSigned)}
                {!selfSigned ? <CertLine c={h.cert} /> : null}
              </>
            )}
          </span>
          {checksDns && h.dns ? (
            <Button
              variant="ghost"
              size="icon"
              aria-expanded={open}
              aria-controls={panelId}
              aria-label={open ? `Hide DNS for ${h.hostname}` : `Show DNS for ${h.hostname}`}
              onClick={() => setOpened(!open)}
            >
              <ChevronDownIcon className={cn('size-[18px] transition-transform', open ? 'rotate-180' : '')} aria-hidden="true" />
            </Button>
          ) : null}
        </span>
      </div>
      {open && h.dns ? (
        <div id={panelId} className="sm:pl-[38px]">
          <DnsPanel d={h.dns} />
        </div>
      ) : null}
      <ul className="m-0 flex list-none flex-col gap-1.5 p-0 pl-0 sm:pl-[38px]">
        {h.routes.map((r) => (
          <li key={r.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 rounded-[10px] bg-background px-3 py-2 text-[14px]">
            <span className="font-mono text-heading">{r.path_prefix}</span>
            <span className="min-w-0 flex-[1_1_200px] break-all text-foreground">{target(r)}</span>
            {r.problem ? <Badge tone="danger">{r.problem}</Badge> : null}
            {!r.enabled ? <Badge tone="neutral">Off</Badge> : null}
            <span className="text-muted-foreground">
              {r.requests_24h.toLocaleString()} today{r.errors_24h ? ` · ${r.errors_24h} errors` : ''}
            </span>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon" aria-label={`Actions for ${h.hostname}${r.path_prefix}`}>
                  <EllipsisIcon className="size-[18px]" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent>
                <DropdownMenuItem onSelect={() => update.mutate({ id: r.id, body: { enabled: !r.enabled } })}>
                  {r.enabled ? 'Turn off' : 'Turn on'}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem tone="danger" onSelect={() => onRemove(r)} disabled={r.kind === 'floor' && h.routes.length === 1}>
                  Remove…
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </li>
        ))}
      </ul>
      {update.error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {errorMessage(update.error)}
        </p>
      ) : null}
    </li>
  )
}

/** Every address that reaches this server, where it goes, and its certificate. */
export function Gateway() {
  const overview = useGatewayOverview()
  const routes = useGatewayRoutes()
  const certs = useCertificates()
  const domains = useGatewayDomains()
  const remove = useDeleteRoute()
  const renew = useRenewCertificate()
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<GatewayRoute | null>(null)
  const o = overview.data
  const selfSigned = o?.certificates === 'self_signed'
  const checksDns = !!domains.data?.checks_dns

  const hosts = useMemo<Host[]>(() => {
    const by = new Map<string, Host>()
    for (const r of routes.data ?? []) {
      const h = by.get(r.hostname) ?? { hostname: r.hostname, routes: [] }
      h.routes.push(r)
      by.set(r.hostname, h)
    }
    for (const c of certs.data ?? []) {
      const h = by.get(c.hostname)
      if (h) h.cert = c
    }
    for (const d of domains.data?.domains ?? []) {
      const h = by.get(d.hostname)
      if (h) h.dns = d
    }
    for (const h of by.values()) h.routes.sort((a, b) => b.path_prefix.length - a.path_prefix.length)
    return [...by.values()].sort((a, b) => a.hostname.localeCompare(b.hostname))
  }, [routes.data, certs.data, domains.data])
  const orphans = (certs.data ?? []).filter((c) => c.routes === 0)

  return (
    <>
      <PageHeader
        title="Domains"
        description="Every address that reaches this server, where it goes, and its certificate."
        actions={
          <Button onClick={() => setAdding(true)}>
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            Add an address
          </Button>
        }
      />
      {o && !o.enabled ? (
        <p className="m-0 rounded-xl border border-warning-border bg-warning-bg px-4 py-3 text-[14px] text-warning-ink">
          The gateway is off in floord&apos;s config, so these addresses don&apos;t answer.
        </p>
      ) : null}
      <div className="flex flex-wrap items-start gap-5">
        <Card aria-label="Addresses" className="min-w-0 flex-[999_1_620px] overflow-hidden">
          {routes.isLoadingError ? (
            <LoadError error={routes.error} what="the routes" />
          ) : routes.isPending ? (
            <SkeletonRows />
          ) : hosts.length === 0 ? (
            <p className="m-0 px-4 py-4 text-[14px] text-subtle">No addresses yet. Add Floor&apos;s own first, so the console has a certificate.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {hosts.map((h) => (
                <HostRow key={h.hostname} h={h} selfSigned={selfSigned} checksDns={checksDns} onRemove={setRemoving} />
              ))}
            </ul>
          )}
        </Card>

        <div className="flex flex-[1_1_300px] flex-col gap-5">
          <Card aria-labelledby="gw-certs" className="flex flex-col gap-3 px-4 py-[18px]">
            <CardHeader className="p-0">
              <CardTitle id="gw-certs">Certificates</CardTitle>
            </CardHeader>
            {o ? (
              <dl className="m-0 flex flex-col gap-2 text-[14px]">
                <div className="flex justify-between gap-3">
                  <dt className="text-muted-foreground">From</dt>
                  <dd className="m-0 text-heading">{selfSigned ? 'Self-signed (development)' : "Let's Encrypt"}</dd>
                </div>
                <div className="flex justify-between gap-3">
                  <dt className="text-muted-foreground">Renewed</dt>
                  <dd className="m-0 text-heading">30 days before they end</dd>
                </div>
                <div className="flex justify-between gap-3">
                  <dt className="text-muted-foreground">Valid · failing · ending soon</dt>
                  <dd className="m-0 text-heading">
                    {o.certificates_active} · {o.certificates_failing} · {o.certificates_expiring}
                  </dd>
                </div>
              </dl>
            ) : null}
            {(certs.data ?? [])
              .filter((c) => c.routes > 0 && (c.status === 'failed' || c.status === 'expired'))
              .filter((c) => !checksDns || dnsReady(hosts.find((h) => h.hostname === c.hostname)?.dns))
              .map((c) => (
                <div key={c.hostname} className="flex flex-wrap items-center justify-between gap-2 border-t border-divider pt-2.5 text-[14px]">
                  <span className="min-w-0 break-all">
                    <b className="text-heading">{c.hostname}</b>
                    {c.next_attempt_at ? <span className="text-muted-foreground"> · tries again {formatWhen(c.next_attempt_at)}</span> : null}
                  </span>
                  <Button size="sm" variant="secondary" disabled={renew.isPending} onClick={() => renew.mutate(c.hostname)}>
                    Try now
                  </Button>
                </div>
              ))}
            {orphans.length ? (
              <p className="m-0 text-[14px] text-muted-foreground">
                {orphans.length} certificate{orphans.length === 1 ? '' : 's'} no longer used by any address.
              </p>
            ) : null}
            {renew.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(renew.error)}
              </p>
            ) : null}
          </Card>
          {checksDns && (domains.data?.hostname || domains.data?.addresses.length) ? (
            <Card aria-labelledby="gw-target" className="flex flex-col gap-2 px-4 py-[18px] text-[14px]">
              <h2 id="gw-target" className="m-0 text-base font-medium text-heading">
                Point addresses here
              </h2>
              <p className="m-0 text-subtle">A subdomain can be a CNAME to this server&apos;s name; a domain itself takes an A record.</p>
              {domains.data.hostname ? (
                <div className="flex items-center justify-between gap-2">
                  <span className="text-muted-foreground">CNAME</span>
                  <span className="flex min-w-0 items-center gap-1">
                    <span className="font-mono break-all text-heading select-all">{domains.data.hostname}</span>
                    <CopyValue text={domains.data.hostname} label="this server's name" />
                  </span>
                </div>
              ) : null}
              {domains.data.addresses.map((a) => (
                <div key={a} className="flex items-center justify-between gap-2">
                  <span className="text-muted-foreground">{a.includes(':') ? 'AAAA' : 'A'}</span>
                  <span className="flex min-w-0 items-center gap-1">
                    <span className="font-mono break-all text-heading select-all">{a}</span>
                    <CopyValue text={a} label={`address ${a}`} />
                  </span>
                </div>
              ))}
            </Card>
          ) : null}
          <Card aria-labelledby="gw-ports" className="flex flex-col gap-2 px-4 py-[18px] text-[14px]">
            <h2 id="gw-ports" className="m-0 text-base font-medium text-heading">
              Listening on
            </h2>
            {[
              [o?.http, 'Sites, and certificate checks'],
              [o?.https, 'Sites, the API, video'],
              [o?.mqtts, `Devices (MQTTS) · ${o?.mqtt_connections ?? 0} connected`],
            ]
              .filter(([addr]) => addr)
              .map(([addr, what]) => (
                <div key={addr} className="flex justify-between gap-3">
                  <span className="font-mono text-heading">{addr}</span>
                  <span className="text-right text-subtle">{what}</span>
                </div>
              ))}
            {o ? (
              <span className="text-muted-foreground">
                {o.requests_24h.toLocaleString()} requests today · {o.errors_24h.toLocaleString()} errors
              </span>
            ) : null}
          </Card>
        </div>
      </div>

      <AddAddressDialog open={adding} onOpenChange={setAdding} />
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.hostname ?? ''}${removing?.path_prefix === '/' ? '' : (removing?.path_prefix ?? '')}?`}
        description="Requests for it stop reaching anything. Its certificate is kept until it ends."
        confirmLabel="Remove"
        onConfirm={() => (removing ? remove.mutateAsync(removing.id) : Promise.resolve())}
      />
    </>
  )
}
