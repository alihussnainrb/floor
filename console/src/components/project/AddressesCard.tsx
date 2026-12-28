import { ChevronDownIcon, RefreshCwIcon } from 'lucide-react'
import { useId, useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyButton } from '@/components/CopyButton'
import { Records } from '@/components/gateway/Records'
import { LoadError } from '@/components/layout/LoadError'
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
import { Field, Input } from '@/components/ui/input'
import { SkeletonRows } from '@/components/ui/skeleton'
import { errorMessage, type Project, type ProjectDomain, type ProjectDomainState } from '@/lib/api'
import { appOrigin, projectAddress } from '@/lib/hosts'
import {
  useAddProjectDomain,
  useCheckProjectDomain,
  useProjectDomains,
  useRemoveProjectDomain,
} from '@/lib/queries'
import { cn, formatDate, whenIn } from '@/lib/utils'
import { hostnameError, pastedHostname } from '@/lib/validate'

const STATES: Record<ProjectDomainState, { label: string; tone: 'neutral' | 'success' | 'warning' | 'danger' | 'info' }> = {
  needs_proof: { label: 'Waiting for DNS', tone: 'warning' },
  needs_dns: { label: 'Waiting for DNS', tone: 'warning' },
  ready: { label: 'Connected', tone: 'success' },
  getting_certificate: { label: 'Getting its certificate', tone: 'info' },
  certificate_failed: { label: 'No certificate', tone: 'danger' },
  live: { label: 'Live', tone: 'success' },
  away: { label: 'Points elsewhere', tone: 'danger' },
  let_go: { label: 'Not connected', tone: 'danger' },
}

/** Its records are in order: there's nothing for the person to do in DNS. */
function connected(d: ProjectDomain) {
  return !['needs_proof', 'needs_dns', 'away', 'let_go'].includes(d.state)
}

function ErrorText({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

function AddDomainDialog({
  project,
  open,
  onOpenChange,
  onAdded,
}: {
  project: Project
  open: boolean
  onOpenChange: (open: boolean) => void
  onAdded: (hostname: string) => void
}) {
  const add = useAddProjectDomain(project.slug)
  const [text, setText] = useState('')
  const [touched, setTouched] = useState(false)
  const host = pastedHostname(text)
  const error = text.trim() ? hostnameError(host) : 'Enter a domain.'

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setText('')
      setTouched(false)
      add.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (error) return
    const added = await add.mutateAsync(host).catch(() => null)
    if (added) {
      close(false)
      onAdded(added.hostname)
    }
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add a domain</DialogTitle>
          <DialogDescription>
            A domain you own, or a name under it. Next, Floor shows the DNS records to add for it.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Domain" htmlFor="ad-host" error={touched ? error : null}>
            <Input
              id="ad-host"
              value={text}
              onChange={(e) => setText(e.target.value)}
              placeholder="app.example.com"
              autoCapitalize="none"
              spellCheck={false}
              autoFocus
            />
          </Field>
          <ErrorText error={add.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={add.isPending}>
              {add.isPending ? 'Adding…' : 'Add domain'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** What to do about a domain: the records to remove and add, and a button that looks again. */
function DomainSteps({ slug, d }: { slug: string; d: ProjectDomain }) {
  const check = useCheckProjectDomain(slug)
  const [other, setOther] = useState(false)
  const at = d.dns?.provider ?? 'your DNS provider'
  const waiting = !connected(d)
  const points = d.dns && waiting && d.dns.state !== 'valid' ? d.dns : null
  const add = [...(d.proof ? [d.proof] : []), ...(points?.records ?? [])]
  const cloudflare = d.dns?.provider === 'Cloudflare'
  return (
    <div className="flex flex-col gap-3 text-[14px]">
      <p className="m-0 text-foreground">{d.message}</p>
      {d.certificate_error ? <p className="m-0 text-subtle">{d.certificate_error}</p> : null}
      {d.lets_go_at ? (
        <p className="m-0 text-subtle">Floor lets it go on {formatDate(d.lets_go_at)} if it still points elsewhere.</p>
      ) : null}
      {points?.remove.length ? (
        <div className="flex flex-col gap-2">
          <h3 className="m-0 text-[14px] font-medium text-heading">
            Remove {points.remove.length === 1 ? 'this record' : 'these records'} at {at}
          </h3>
          <Records records={points.remove} cloudflare={false} tone="remove" />
        </div>
      ) : null}
      {add.length ? (
        <div className="flex flex-col gap-2">
          <h3 className="m-0 text-[14px] font-medium text-heading">
            {points?.remove.length ? 'Then add' : 'Add'} {add.length === 1 ? 'this record' : 'these records'} at {at}
          </h3>
          <Records records={add} cloudflare={cloudflare && !!points} />
          {d.proof ? (
            <p className="m-0 text-muted-foreground">
              The TXT record proves the domain is yours.
              {points?.records.length ? ' The other one brings visitors here.' : null}
            </p>
          ) : null}
        </div>
      ) : null}
      {points?.alternative.length ? (
        <div className="flex flex-col gap-2">
          <button
            type="button"
            className="flex w-fit cursor-pointer items-center gap-1 text-subtle hover:text-heading"
            aria-expanded={other}
            onClick={() => setOther((o) => !o)}
          >
            <ChevronDownIcon className={cn('size-4 transition-transform', other ? 'rotate-180' : '')} aria-hidden="true" />
            Can&apos;t add a CNAME?
          </button>
          {other ? (
            <>
              <p className="m-0 text-subtle">Add this in its place. If Floor&apos;s address changes, you&apos;d have to change it too.</p>
              <Records records={points.alternative} cloudflare={cloudflare} />
            </>
          ) : null}
        </div>
      ) : null}
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <span className="min-w-0 flex-[1_1_240px] text-muted-foreground">
          {waiting ? 'New records can take a few minutes to show. ' : null}
          {d.checked_at ? `Checked ${whenIn(d.checked_at)}.` : null}
        </span>
        <Button size="sm" variant="secondary" disabled={check.isPending} onClick={() => check.mutate(d.hostname)}>
          <RefreshCwIcon className={cn('size-4', check.isPending ? 'animate-spin' : '')} aria-hidden="true" />
          {check.isPending ? 'Checking…' : 'Check now'}
        </Button>
      </div>
      <ErrorText error={check.error} />
    </div>
  )
}

function DomainRow({
  slug,
  d,
  mayChange,
  startOpen,
  onRemove,
}: {
  slug: string
  d: ProjectDomain
  mayChange: boolean
  startOpen: boolean
  onRemove: () => void
}) {
  const id = useId()
  const wants = !connected(d) || d.state === 'certificate_failed'
  // Until the person says, open while there's something for them to do.
  const [said, setSaid] = useState<boolean | null>(null)
  const open = !d.from_floor && (said ?? (wants || startOpen))
  const state = STATES[d.state]
  return (
    <li className="border-b border-divider">
      <div className="flex min-h-12 items-center gap-2 py-2 pr-2 pl-4">
        <span className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          {d.state === 'live' ? (
            <a href={`https://${d.hostname}`} target="_blank" rel="noreferrer" className="text-[14px] font-medium break-all text-ink no-underline hover:underline">
              {d.hostname}
            </a>
          ) : (
            <span className="text-[14px] font-medium break-all text-ink">{d.hostname}</span>
          )}
          {d.from_floor && d.state === 'ready' ? null : <Badge tone={state.tone}>{state.label}</Badge>}
        </span>
        {mayChange && !d.from_floor ? (
          <Button variant="ghost" size="sm" onClick={onRemove} aria-label={`Remove ${d.hostname}`}>
            Remove
          </Button>
        ) : null}
        {d.from_floor ? null : (
          <Button
            variant="ghost"
            size="icon"
            className="size-8 shrink-0"
            aria-expanded={open}
            aria-controls={id}
            aria-label={`${open ? 'Hide' : 'Show'} details of ${d.hostname}`}
            onClick={() => setSaid(!open)}
          >
            <ChevronDownIcon className={cn('size-4 transition-transform', open ? 'rotate-180' : '')} aria-hidden="true" />
          </Button>
        )}
      </div>
      {open ? (
        <div id={id} className="px-4 pb-4">
          <DomainSteps slug={slug} d={d} />
        </div>
      ) : null}
    </li>
  )
}

/** Where the project answers: its address on Floor and the team's own domains. */
export function AddressesCard({ project }: { project: Project }) {
  const list = useProjectDomains(project.slug)
  const remove = useRemoveProjectDomain(project.slug)
  const [adding, setAdding] = useState(false)
  const [added, setAdded] = useState<string | null>(null)
  // What to remove stays set while the dialog fades out; `removeOpen` drives it.
  const [removing, setRemoving] = useState<ProjectDomain | null>(null)
  const [removeOpen, setRemoveOpen] = useState(false)
  const address = projectAddress(project.slug)
  // Without an address of its own the project's devices use Floor's.
  const own = address !== null && project.hostnames.includes(address)
  const mqtts = `mqtts://${own ? address : new URL(appOrigin()).hostname}:8883`
  const domains = list.data?.domains ?? []
  const mayChange = list.data?.may_change ?? false
  return (
    <Card aria-labelledby="ps-hosts" className="gap-0 overflow-hidden p-0">
      <CardHeader className="border-b border-divider">
        <CardTitle id="ps-hosts">Addresses</CardTitle>
        {mayChange ? (
          <Button variant="secondary" size="sm" onClick={() => setAdding(true)}>
            Add a domain
          </Button>
        ) : null}
      </CardHeader>
      {list.isPending ? (
        <SkeletonRows rows={1} />
      ) : list.isLoadingError ? (
        <LoadError error={list.error} what="the addresses" />
      ) : domains.length === 0 ? (
        <p className="m-0 border-b border-divider px-4 py-4 text-[14px] text-muted-foreground">
          {address ? (
            <>
              None yet. Its first deploy goes to <span className="font-mono text-[13px] break-all text-ink">{address}</span>.
            </>
          ) : mayChange ? (
            'None yet. Add a domain you own, like app.example.com, to serve this project on it.'
          ) : (
            'None yet.'
          )}
        </p>
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {domains.map((d) => (
            <DomainRow
              key={d.hostname}
              slug={project.slug}
              d={d}
              mayChange={mayChange}
              startOpen={d.hostname === added}
              onRemove={() => {
                setRemoving(d)
                setRemoveOpen(true)
              }}
            />
          ))}
        </ul>
      )}
      <div className="flex min-h-12 items-center gap-3 py-2 pr-2 pl-4">
        <span className="min-w-0 flex-1 text-[14px] text-muted-foreground">
          {own ? 'Devices connect at' : 'Devices connect to Floor itself, at'} <span className="font-mono text-[13px] break-all text-ink">{mqtts}</span>
        </span>
        <CopyButton text={mqtts} label="the address for devices" />
      </div>
      {list.data && !mayChange ? (
        <p className="m-0 border-t border-divider px-4 py-3 text-[13px] text-muted-foreground">
          Your team&apos;s owners can add a domain of your own here.
        </p>
      ) : null}
      <AddDomainDialog project={project} open={adding} onOpenChange={setAdding} onAdded={setAdded} />
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={`Remove ${removing?.hostname ?? ''}?`}
        description={
          removing && ['needs_proof', 'let_go'].includes(removing.state)
            ? 'Floor stops looking for its DNS records.'
            : `Visitors no longer reach ${project.name} there. To bring it back, you add it and prove it again.`
        }
        confirmLabel="Remove domain"
        onConfirm={() => (removing ? remove.mutateAsync(removing.hostname) : Promise.resolve())}
      />
    </Card>
  )
}
