import { CheckIcon, ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { MapSettingsCard } from '@/components/project/MapSettingsCard'
import { RepoCard } from '@/components/project/RepoCard'
import { TimeZoneInput } from '@/components/project/TimeZoneInput'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { errorMessage, type Project } from '@/lib/api'
import { PROJECT_COLORS, projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import { useDeleteProject, useProjectData, useSuperAdmin, useUpdateProject } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatDate, timeIn } from '@/lib/utils'
import { hostnameError, parseHostnames } from '@/lib/validate'

function Mono({ children }: { children: React.ReactNode }) {
  return <span className="font-mono text-heading">{children}</span>
}

function ErrorLine({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

/** Name and colour. The short name (slug) can't change: it's the prefix everywhere. */
function ProjectCard({ project }: { project: Project }) {
  const update = useUpdateProject(project.slug)
  const [name, setName] = useState(project.name)
  const color = projectColor(project.slug, project.color)
  const nameError = name.trim() ? null : 'Give the project a name.'
  const changed = name.trim() !== project.name

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (nameError || !changed) return
    await update.mutateAsync({ name: name.trim() }).catch(() => null)
  }

  return (
    <Card aria-labelledby="ps-project">
      <CardHeader>
        <CardTitle id="ps-project">The project</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {/* Both fields start at the top, whatever line sits under either; Save sits beside the
            name it saves. */}
        <form onSubmit={save} className="flex flex-wrap items-start gap-x-4 gap-y-3" noValidate>
          <div className="min-w-0 flex-[2_1_300px]">
            <Field label="Name" htmlFor="ps-name" error={nameError}>
              <div className="flex items-center gap-2">
                <Input id="ps-name" aria-label="Project name" className="min-w-0 flex-1" value={name} onChange={(e) => setName(e.target.value)} />
                <Button type="submit" variant="secondary" className="shrink-0" disabled={!changed || !!nameError || update.isPending}>
                  {update.isPending && changed ? 'Saving…' : 'Save'}
                </Button>
              </div>
            </Field>
          </div>
          <div className="min-w-0 flex-[1_1_160px]">
            <Field label="Short name" htmlFor="ps-slug" hint="Can't change">
              <Input id="ps-slug" value={project.slug} readOnly className="bg-background font-mono text-subtle" />
            </Field>
          </div>
        </form>
        <div className="flex flex-col gap-2">
          <span id="ps-color" className="text-[14px] font-medium text-heading">
            Colour
          </span>
          <div role="radiogroup" aria-labelledby="ps-color" className="flex flex-wrap items-center gap-2.5">
            {PROJECT_COLORS.map((c) => {
              const on = c.value === color
              return (
                <button
                  key={c.value}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  aria-label={c.label}
                  disabled={update.isPending}
                  onClick={() => !on && update.mutate({ color: c.value })}
                  className={cn(
                    'flex size-9 cursor-pointer items-center justify-center rounded-full text-white',
                    on && 'ring-2 ring-offset-2',
                  )}
                  style={{ background: c.value, ['--tw-ring-color' as string]: c.value }}
                >
                  {on ? <CheckIcon className="size-4" aria-hidden="true" /> : null}
                </button>
              )
            })}
          </div>
          <span className="text-[14px] text-muted-foreground">
            The strip across the top of this project&apos;s pages, and its button in the switcher.
          </span>
        </div>
        <ErrorLine error={update.error} />
      </CardContent>
    </Card>
  )
}

/** Whose midnight and whose 02:00 the project goes by. */
function TimeZoneCard({ project }: { project: Project }) {
  const update = useUpdateProject(project.slug)
  const [zone, setZone] = useState(project.timezone)
  const now = timeIn(zone.trim())
  const changed = zone.trim() !== project.timezone

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!now || !changed) return
    await update.mutateAsync({ timezone: zone.trim() }).catch(() => null)
  }

  return (
    <Card aria-labelledby="ps-zone">
      <CardHeader>
        <CardTitle id="ps-zone">Time zone</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <form onSubmit={save} noValidate>
          <Field
            label="Schedules and daily counts use"
            htmlFor="ps-tz"
            error={now ? null : 'Pick one from the list, like Europe/Berlin.'}
            hint={now ? `It's ${now} there now.` : undefined}
          >
            <div className="flex items-center gap-2">
              <div className="min-w-0 max-w-[340px] flex-1">
                <TimeZoneInput id="ps-tz" value={zone} onChange={setZone} />
              </div>
              <Button type="submit" variant="secondary" className="shrink-0" disabled={!changed || !now || update.isPending}>
                {update.isPending ? 'Saving…' : 'Save'}
              </Button>
            </div>
          </Field>
        </form>
        <p className="m-0 text-[14px] text-muted-foreground">
          A schedule that names a time zone of its own keeps it. The others move with this one.
        </p>
        <ErrorLine error={update.error} />
      </CardContent>
    </Card>
  )
}

function AddAddressDialog({
  project,
  open,
  onOpenChange,
}: {
  project: Project
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const update = useUpdateProject(project.slug)
  const [host, setHost] = useState('')
  const [touched, setTouched] = useState(false)
  const normalized = parseHostnames(host)[0] ?? ''
  const error = !normalized
    ? 'Enter an address.'
    : project.hostnames.includes(normalized)
      ? 'This project already has it.'
      : hostnameError(normalized)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setHost('')
      setTouched(false)
      update.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (error) return
    const ok = await update
      .mutateAsync({ hostnames: [...project.hostnames, normalized] })
      .then(() => true)
      .catch(() => false)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add an address</DialogTitle>
          <DialogDescription>
            Floor&apos;s gateway sends this address to {project.name}, and gets its certificate once its DNS
            points at the server. An address belongs to one project only.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Address" htmlFor="aa-host" error={touched ? error : null}>
            <Input
              id="aa-host"
              value={host}
              onChange={(e) => setHost(e.target.value)}
              placeholder={`${project.slug}.example.com`}
              autoFocus
            />
          </Field>
          <ErrorLine error={update.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={update.isPending}>
              {update.isPending ? 'Adding…' : 'Add it'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function AddressesCard({ project }: { project: Project }) {
  const update = useUpdateProject(project.slug)
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<string | null>(null)
  const primary = project.hostnames[0]
  return (
    <Card aria-labelledby="ps-hosts">
      <CardHeader>
        <CardTitle id="ps-hosts">Addresses</CardTitle>
        <Button variant="secondary" size="sm" onClick={() => setAdding(true)}>
          Add an address
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {project.hostnames.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">No addresses yet. Add the domain this project is served on.</p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {project.hostnames.map((h, i) => (
              <li
                key={h}
                className="flex flex-wrap items-center justify-between gap-2 border-b border-divider py-2.5 last:border-b-0"
              >
                <span className="flex flex-wrap items-center gap-2">
                  <span className="font-medium break-all text-heading">{h}</span>
                  {i === 0 ? <Badge tone="brand">Main</Badge> : null}
                </span>
                <button
                  type="button"
                  onClick={() => setRemoving(h)}
                  aria-label={`Remove ${h}`}
                  className="cursor-pointer rounded-sm px-2 py-1 text-[14px] font-medium text-destructive hover:bg-destructive-bg"
                >
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
        {primary ? (
          <p className="m-0 text-[14px] text-muted-foreground">
            Devices connect to <span className="font-mono">mqtts://{primary}:8883</span>. Keep this address when
            moving servers.
          </p>
        ) : null}
      </CardContent>
      <AddAddressDialog project={project} open={adding} onOpenChange={setAdding} />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing}?`}
        description={`Floor stops sending this address to ${project.name}.`}
        confirmLabel="Remove address"
        onConfirm={() => update.mutateAsync({ hostnames: project.hostnames.filter((h) => h !== removing) })}
      />
    </Card>
  )
}

/** The project's database or cache, or where to make one. */
function DataLink({ slug, kind }: { slug: string; kind: 'database' | 'cache' }) {
  const data = useProjectData(slug)
  // The Data pages are super admins' for now: a customer sees the names without the link.
  const superAdmin = useSuperAdmin() === true
  const db = data.db.data
  const cache = data.cache.data
  if (kind === 'database' ? data.db.isPending : data.cache.isPending) return <span className="text-muted-foreground">…</span>
  const to = paths.database(slug)
  const go = (children: React.ReactNode, className = 'no-underline') =>
    superAdmin ? (
      <Link to={to} className={className}>
        {children}
      </Link>
    ) : (
      <span>{children}</span>
    )
  if (kind === 'database' && db)
    return go(
      <>
        <Mono>{db.name}</Mono> <span className="text-muted-foreground">· role {db.role}</span>
      </>,
    )
  if (kind === 'cache' && cache)
    return go(
      <>
        <Mono>{cache.key_prefix}*</Mono> <span className="text-muted-foreground">· user {cache.username}</span>
      </>,
    )
  return superAdmin ? go('None yet · make one in Data', 'text-[14px] font-medium no-underline') : <span className="text-subtle">None yet</span>
}

function SetAsideCard({ project: p }: { project: Project }) {
  return (
    <Card aria-labelledby="ps-tenancy">
      <CardHeader className="flex-col items-start gap-1">
        <CardTitle id="ps-tenancy">What Floor set aside for it</CardTitle>
        <CardDescription>Its short name is the prefix everywhere.</CardDescription>
      </CardHeader>
      <CardContent>
        <dl className="m-0 grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-x-6 gap-y-3 text-[14px]">
          {[
            ['Device topics', <Mono key="t">{p.slug}/#</Mono>],
            ['Camera paths', <Mono key="m">{p.slug}/*</Mono>],
            ['Files', <Mono key="f">{p.slug}/</Mono>],
            ['Key-value', <Mono key="k">{p.slug}</Mono>],
            ['Database', <DataLink key="d" slug={p.slug} kind="database" />],
            ['Cache', <DataLink key="c" slug={p.slug} kind="cache" />],
            ['Project ID', <Mono key="i">{p.id}</Mono>],
            ['Made', <span key="w" className="text-heading">{formatDate(p.created_at)}</span>],
          ].map(([label, value]) => (
            <div key={label as string} className="flex min-w-0 flex-col gap-0.5">
              <dt className="text-muted-foreground">{label}</dt>
              <dd className="m-0 break-all">{value}</dd>
            </div>
          ))}
        </dl>
      </CardContent>
    </Card>
  )
}

/** A project's settings: name and colour, addresses, repository, what Floor set aside, delete. */
export function Settings() {
  const { project, loading } = useScopedProject()
  const navigate = useNavigate()
  const remove = useDeleteProject()
  const [deleting, setDeleting] = useState(false)

  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  const primary = project.hostnames[0]

  return (
    <>
      <PageHeader
        title="Settings"
        actions={
          primary ? (
            <Button variant="secondary" asChild>
              <a href={`https://${primary}`} target="_blank" rel="noreferrer">
                Open {primary}
                <ExternalLinkIcon className="size-4" aria-hidden="true" />
              </a>
            </Button>
          ) : null
        }
      />
      {/* Remounted when the project changes, so its form starts from what's saved. */}
      <ProjectCard key={`${project.slug}:${project.name}`} project={project} />
      <TimeZoneCard key={`${project.slug}:${project.timezone}`} project={project} />
      <AddressesCard project={project} />
      <RepoCard slug={project.slug} />
      <MapSettingsCard slug={project.slug} />
      <SetAsideCard project={project} />

      <Card className="flex-row flex-wrap items-center justify-between gap-4 border-destructive-border px-5 py-[18px]">
        <div className="flex-[1_1_300px]">
          <h2 className="m-0 text-base font-medium">Delete this project</h2>
          <p className="m-0 mt-0.5 text-subtle">
            Its devices stop signing in, and its addresses and secrets go. Delete its database and cache
            first. This can&apos;t be undone.
          </p>
        </div>
        <Button variant="danger-outline" onClick={() => setDeleting(true)}>
          Delete the project
        </Button>
      </Card>
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${project.name}?`}
        description="The project, its addresses and every secret are deleted. Apps using it lose access."
        confirmLabel="Delete the project"
        typeToConfirm={project.slug}
        onConfirm={async () => {
          await remove.mutateAsync(project.slug)
          navigate(paths.home, { replace: true })
        }}
      />
    </>
  )
}
