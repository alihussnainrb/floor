import { EllipsisIcon, PlusIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { FloorMark, ProjectDot } from '@/components/layout/ScopeSwitcher'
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
import {
  type Certificate,
  type CreateRoute,
  errorMessage,
  type GatewayRoute,
  type RouteKind,
} from '@/lib/api'
import {
  useCertificates,
  useCreateRoute,
  useDeleteRoute,
  useGatewayOverview,
  useGatewayRoutes,
  useProjects,
  useRenewCertificate,
  useUpdateRoute,
  useWorkers,
} from '@/lib/queries'
import { formatDate, formatWhen } from '@/lib/utils'
import { hostnameError } from '@/lib/validate'

const KINDS: { value: RouteKind; label: string; needsProject: boolean }[] = [
  { value: 'upstream', label: "A project's app or backend", needsProject: true },
  { value: 'worker', label: "A project's worker", needsProject: true },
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
    case 'worker':
      return `Worker ${r.worker ?? '?'}`
    case 'redirect':
      return `Sends people to ${r.redirect_to ?? '?'}`
    case 'media':
      return 'Live video for viewers'
    case 'mqtt':
      return 'Devices, over MQTTS'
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

function AddAddressDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const projects = useProjects()
  const workers = useWorkers()
  const create = useCreateRoute()
  const [hostname, setHostname] = useState('')
  const [kind, setKind] = useState<RouteKind>('upstream')
  const [project, setProject] = useState('')
  const [path, setPath] = useState('/')
  const [upstream, setUpstream] = useState('')
  const [worker, setWorker] = useState('')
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
    worker: kind === 'worker' && !worker ? 'Choose the worker.' : null,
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
      setWorker('')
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
    if (kind === 'worker') body.worker = worker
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
            Where requests for this address go. Floor gets its certificate once the address&apos;s DNS points at this
            server and port 80 is open.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-3.5">
            <Field label="Address" htmlFor="ga-host" error={show('hostname')}>
              <Input id="ga-host" value={hostname} onChange={(e) => setHostname(e.target.value)} placeholder="sac.floor.inlights.ai" autoFocus />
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
          {kind === 'worker' ? (
            <Field label="Worker" htmlFor="ga-worker" error={show('worker')}>
              <Select
                id="ga-worker"
                value={worker}
                onValueChange={setWorker}
                placeholder={project ? 'Choose…' : 'Choose the project first'}
                disabled={!project}
                options={(workers.data ?? []).filter((w) => w.project === project).map((w) => ({ value: w.name, label: w.name }))}
              />
            </Field>
          ) : null}
          {kind === 'redirect' ? (
            <Field label="Send people to" htmlFor="ga-to" error={show('redirect')}>
              <Input id="ga-to" value={redirect} onChange={(e) => setRedirect(e.target.value)} placeholder="https://inlights.ai" />
            </Field>
          ) : null}
          {create.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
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
}

function HostRow({ h, selfSigned, onRemove }: { h: Host; selfSigned: boolean; onRemove: (r: GatewayRoute) => void }) {
  const update = useUpdateRoute()
  const owner = h.routes.find((r) => r.project)?.project ?? null
  const isFloor = h.routes.some((r) => r.kind === 'floor')
  return (
    <li className="flex flex-col gap-2 border-t border-divider px-5 py-4 first:border-t-0">
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
        <span className="flex min-w-0 flex-[2_1_240px] items-center gap-3">
          {owner ? <ProjectDot slug={owner} size={26} /> : isFloor ? <FloorMark size={26} /> : null}
          <span className="flex min-w-0 flex-col">
            <span className="text-[15px] font-extrabold break-all text-ink">{h.hostname}</span>
            <span className="text-[13px] text-subtle">{owner ?? (isFloor ? 'Floor itself' : 'No project')}</span>
          </span>
        </span>
        <span className="flex flex-[1_1_200px] flex-col items-start gap-0.5">
          {certBadge(h.cert, selfSigned)}
          {h.cert?.status === 'active' && h.cert.not_after ? (
            <span className="text-[13px] text-muted-foreground">until {formatDate(h.cert.not_after)}</span>
          ) : h.cert?.last_error ? (
            <span className="text-[13px] text-destructive">{h.cert.last_error}</span>
          ) : null}
        </span>
      </div>
      <ul className="m-0 flex list-none flex-col gap-1.5 p-0 pl-0 sm:pl-[38px]">
        {h.routes.map((r) => (
          <li key={r.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 rounded-[10px] bg-background px-3 py-2 text-[13px]">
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
        <p className="m-0 text-[13px] text-destructive" role="alert">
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
  const remove = useDeleteRoute()
  const renew = useRenewCertificate()
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<GatewayRoute | null>(null)
  const o = overview.data
  const selfSigned = o?.certificates === 'self_signed'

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
    for (const h of by.values()) h.routes.sort((a, b) => b.path_prefix.length - a.path_prefix.length)
    return [...by.values()].sort((a, b) => a.hostname.localeCompare(b.hostname))
  }, [routes.data, certs.data])
  const orphans = (certs.data ?? []).filter((c) => c.routes === 0)

  return (
    <>
      <PageHeader
        title="Gateway"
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
          {routes.error ? (
            <p className="m-0 px-5 py-4 text-destructive">{errorMessage(routes.error)}</p>
          ) : routes.isPending ? (
            <p className="m-0 px-5 py-4 text-muted-foreground">Loading…</p>
          ) : hosts.length === 0 ? (
            <p className="m-0 px-5 py-4 text-[13px] text-subtle">No addresses yet. Add Floor&apos;s own first, so the console has a certificate.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {hosts.map((h) => (
                <HostRow key={h.hostname} h={h} selfSigned={selfSigned} onRemove={setRemoving} />
              ))}
            </ul>
          )}
        </Card>

        <div className="flex flex-[1_1_300px] flex-col gap-5">
          <Card aria-labelledby="gw-certs" className="flex flex-col gap-3 px-5 py-[18px]">
            <CardHeader className="p-0">
              <CardTitle id="gw-certs">Certificates</CardTitle>
            </CardHeader>
            {o ? (
              <dl className="m-0 flex flex-col gap-2 text-[13px]">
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
              .filter((c) => c.status === 'failed' || c.status === 'expired')
              .map((c) => (
                <div key={c.hostname} className="flex flex-wrap items-center justify-between gap-2 border-t border-divider pt-2.5 text-[13px]">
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
              <p className="m-0 text-[13px] text-muted-foreground">
                {orphans.length} certificate{orphans.length === 1 ? '' : 's'} no longer used by any address.
              </p>
            ) : null}
            {renew.error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
                {errorMessage(renew.error)}
              </p>
            ) : null}
          </Card>
          <Card aria-labelledby="gw-ports" className="flex flex-col gap-2 px-5 py-[18px] text-[13px]">
            <h2 id="gw-ports" className="m-0 text-base font-bold text-heading">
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
