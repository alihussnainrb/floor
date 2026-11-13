import { ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { ClientsCard } from '@/components/identity/ClientsCard'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectAvatar } from '@/components/ProjectAvatar'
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
import { Field, Input, Textarea } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { ApiError, errorMessage, type Project } from '@/lib/api'
import {
  useCacheServer,
  useDatabaseServer,
  useDeleteProject,
  useDeleteSecret,
  useProject,
  usePutSecret,
  useSecrets,
  useUpdateProject,
  useWebhooks,
} from '@/lib/queries'
import { formatDate, formatDateTime } from '@/lib/utils'
import { hostnameError, parseHostnames, secretNameError } from '@/lib/validate'

function Mono({ children }: { children: React.ReactNode }) {
  return <span className="font-mono text-heading">{children}</span>
}

function EditProjectDialog({
  project,
  open,
  onOpenChange,
}: {
  project: Project
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const update = useUpdateProject(project.slug)
  const [name, setName] = useState(project.name)
  const [hosts, setHosts] = useState(project.hostnames.join('\n'))
  const hostnames = parseHostnames(hosts)
  const hostError = hostnames.map(hostnameError).find(Boolean) ?? null
  const nameError = name.trim() ? null : 'Give the project a name.'

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (hostError || nameError) return
    const ok = await update
      .mutateAsync({ name: name.trim(), hostnames })
      .then(() => true)
      .catch(() => false)
    if (ok) onOpenChange(false)
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (o) {
          setName(project.name)
          setHosts(project.hostnames.join('\n'))
          update.reset()
        }
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Edit {project.name}</DialogTitle>
          <DialogDescription>The slug ({project.slug}) can't change.</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Name" htmlFor="ep-name" error={nameError}>
            <Input id="ep-name" value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field
            label="Hostnames"
            htmlFor="ep-hosts"
            hint="One per line. The first is the primary. This replaces the whole list."
            error={hostError}
          >
            <Textarea id="ep-hosts" value={hosts} onChange={(e) => setHosts(e.target.value)} />
          </Field>
          {update.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(update.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={update.isPending}>
              {update.isPending ? 'Saving…' : 'Save changes'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function AddHostnameDialog({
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
    ? 'Enter a hostname.'
    : project.hostnames.includes(normalized)
      ? 'This project already has that hostname.'
      : hostnameError(normalized)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (error) return
    const ok = await update
      .mutateAsync({ hostnames: [...project.hostnames, normalized] })
      .then(() => true)
      .catch(() => false)
    if (ok) {
      onOpenChange(false)
      setHost('')
      setTouched(false)
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) {
          setHost('')
          setTouched(false)
          update.reset()
        }
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add hostname</DialogTitle>
          <DialogDescription>
            Floor's gateway will route this hostname to {project.name}. A hostname can belong to
            only one project.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Hostname" htmlFor="ah-host" error={touched ? error : null}>
            <Input
              id="ah-host"
              value={host}
              onChange={(e) => setHost(e.target.value)}
              placeholder={`${project.slug}.inlights.ai`}
              autoFocus
            />
          </Field>
          {update.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(update.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={update.isPending}>
              {update.isPending ? 'Adding…' : 'Add hostname'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Create a secret, or replace an existing one when `name` is given. */
function SecretDialog({
  slug,
  name: fixedName,
  open,
  onOpenChange,
}: {
  slug: string
  name: string | null
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const put = usePutSecret(slug)
  const [name, setName] = useState('')
  const [value, setValue] = useState('')
  const [touched, setTouched] = useState(false)
  const finalName = fixedName ?? name
  const nameErr = fixedName ? null : secretNameError(name)
  const valueErr = value ? null : 'Enter a value.'

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setValue('')
      setTouched(false)
      put.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (nameErr || valueErr) return
    const ok = await put
      .mutateAsync({ name: finalName, value })
      .then(() => true)
      .catch(() => false)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{fixedName ? `Replace ${fixedName}` : 'Add secret'}</DialogTitle>
          <DialogDescription>
            Values are encrypted at rest and write-only: nobody can read them back here. Floor
            services and workers read them at runtime.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          {fixedName ? null : (
            <Field label="Name" htmlFor="sd-name" error={touched ? nameErr : null}>
              <Input
                id="sd-name"
                value={name}
                onChange={(e) => setName(e.target.value.toUpperCase())}
                className="font-mono"
                placeholder="SMTP_PASSWORD"
                autoFocus
                autoComplete="off"
              />
            </Field>
          )}
          <Field label="Value" htmlFor="sd-value" error={touched ? valueErr : null}>
            <Textarea
              id="sd-value"
              value={value}
              onChange={(e) => setValue(e.target.value)}
              autoComplete="off"
              spellCheck={false}
              autoFocus={!!fixedName}
            />
          </Field>
          {put.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={put.isPending}>
              {put.isPending ? 'Saving…' : fixedName ? 'Replace value' : 'Add secret'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function SecretsCard({ slug }: { slug: string }) {
  const secrets = useSecrets(slug)
  const del = useDeleteSecret(slug)
  const [editing, setEditing] = useState<{ name: string | null } | null>(null)
  const [deleting, setDeleting] = useState<string | null>(null)

  return (
    <Card aria-labelledby="pd-secrets">
      <CardHeader>
        <CardTitle id="pd-secrets">Secrets</CardTitle>
        <Button variant="secondary" size="sm" onClick={() => setEditing({ name: null })}>
          Add secret
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-2.5">
        {secrets.isPending ? (
          <p className="m-0 text-[13px] text-muted-foreground">Loading…</p>
        ) : secrets.error ? (
          <p className="m-0 text-destructive" role="alert">
            {errorMessage(secrets.error)}
          </p>
        ) : secrets.data.length === 0 ? (
          <p className="m-0 text-[13px] text-subtle">No secrets yet.</p>
        ) : (
          <Table stackBelow={440} className="text-[13px]">
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Version</TableHead>
                <TableHead>Updated</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {secrets.data.map((s) => (
                <TableRow key={s.name}>
                  <TableCell className="font-mono break-all text-heading">{s.name}</TableCell>
                  <TableCell>v{s.version}</TableCell>
                  <TableCell className="text-subtle">{formatDateTime(s.updated_at)}</TableCell>
                  <TableCell data-actions className="text-right">
                    <button
                      type="button"
                      onClick={() => setEditing({ name: s.name })}
                      aria-label={`Replace ${s.name}`}
                      className="cursor-pointer rounded-sm px-2 py-1 font-semibold text-primary hover:bg-accent"
                    >
                      Replace
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleting(s.name)}
                      aria-label={`Delete ${s.name}`}
                      className="cursor-pointer rounded-sm px-2 py-1 font-semibold text-destructive hover:bg-destructive-bg"
                    >
                      Delete
                    </button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
        <p className="m-0 text-[13px] text-muted-foreground">
          Values are write-only and encrypted at rest. Workers and Floor services read them; nobody
          can view them here.
        </p>
      </CardContent>

      <SecretDialog
        slug={slug}
        name={editing?.name ?? null}
        open={editing !== null}
        onOpenChange={(o) => !o && setEditing(null)}
      />
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting}?`}
        description="Anything that reads this secret will stop working until it's set again. This can't be undone."
        confirmLabel="Delete secret"
        onConfirm={() => del.mutateAsync(deleting ?? '')}
      />
    </Card>
  )
}

/** The project's database or cache, or a link to create it. */
function DataLink({ slug, kind }: { slug: string; kind: 'database' | 'cache' }) {
  const dbs = useDatabaseServer()
  const caches = useCacheServer()
  const found =
    kind === 'database'
      ? dbs.data?.databases.find((d) => d.project === slug)
      : caches.data?.caches.find((c) => c.project === slug)
  const loading = kind === 'database' ? dbs.isPending : caches.isPending
  if (loading) return <span className="text-muted-foreground">…</span>
  if (!found)
    return (
      <Link to="/data" className="text-[13px] font-semibold no-underline">
        None yet · create in Data
      </Link>
    )
  return (
    <Link to="/data" className="no-underline">
      {'role' in found ? (
        <>
          <Mono>{found.name}</Mono> <span className="text-muted-foreground">· role {found.role}</span>
        </>
      ) : (
        <>
          <Mono>{found.key_prefix}*</Mono> <span className="text-muted-foreground">· user {found.username}</span>
        </>
      )}
    </Link>
  )
}

/** The product's webhook endpoints: where Floor sends its events. */
function WebhooksCard({ slug }: { slug: string }) {
  const hooks = useWebhooks()
  const mine = (hooks.data ?? []).filter((h) => h.project === slug)
  return (
    <Card>
      <CardHeader>
        <CardTitle>Webhooks</CardTitle>
        <Link to="/webhooks" className="text-[13px] font-semibold">
          Manage
        </Link>
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        {hooks.isPending ? (
          <p className="m-0 text-[13px] text-muted-foreground">Loading…</p>
        ) : hooks.error ? (
          <p role="alert" className="m-0 text-[13px] text-destructive">
            Couldn't load webhooks: {errorMessage(hooks.error)}
          </p>
        ) : mine.length === 0 ? (
          <p className="m-0 text-[13px] text-subtle">
            No endpoints yet. Add one to send this product signed events: devices, messages, rollouts.
          </p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {mine.map((h) => (
              <li key={h.id} className="flex items-center justify-between gap-3 border-t border-divider py-2 first:border-t-0">
                <div className="min-w-0">
                  <div className="font-mono text-[13px] break-all text-heading">{h.url}</div>
                  <div className="text-xs text-muted-foreground">
                    {h.events.length ? h.events.join(', ') : 'every event'} · {h.deliveries_24h} in 24 h
                  </div>
                </div>
                <Badge tone={!h.enabled ? 'neutral' : h.failed ? 'danger' : 'success'}>
                  {!h.enabled ? 'Disabled' : h.failed ? `${h.failed} failed` : 'Delivering'}
                </Badge>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  )
}

export function ProjectDetail() {
  const { slug = '' } = useParams()
  const navigate = useNavigate()
  const project = useProject(slug)
  const update = useUpdateProject(slug)
  const remove = useDeleteProject()
  const [editing, setEditing] = useState(false)
  const [addingHost, setAddingHost] = useState(false)
  const [removingHost, setRemovingHost] = useState<string | null>(null)
  const [deleting, setDeleting] = useState(false)

  if (project.isPending) return <p className="text-muted-foreground">Loading project…</p>
  if (project.error) {
    const notFound = project.error instanceof ApiError && project.error.status === 404
    return (
      <div className="flex flex-col items-start gap-3">
        <h1 className="m-0 text-[28px] font-extrabold">
          {notFound ? 'Project not found' : "Couldn't load project"}
        </h1>
        <p className="m-0 text-subtle">
          {notFound ? `There's no project with the slug "${slug}".` : errorMessage(project.error)}
        </p>
        <Button variant="secondary" asChild>
          <Link to="/projects">Back to projects</Link>
        </Button>
      </div>
    )
  }

  const p = project.data
  const primary = p.hostnames[0]

  return (
    <>
      <div className="text-[13px] text-muted-foreground">
        <Link to="/projects" className="text-subtle no-underline hover:text-primary">
          Projects
        </Link>{' '}
        / {p.name}
      </div>
      <div className="-mt-2">
        <PageHeader
          leading={<ProjectAvatar slug={p.slug} size="lg" />}
          title={p.name}
          description={
            <div className="flex flex-wrap items-center gap-2">
              <span className="font-mono text-[13px] text-subtle">slug {p.slug}</span>
              {p.hostnames.length === 0 ? <Badge tone="neutral">No hostname yet</Badge> : null}
            </div>
          }
          actions={
            <>
              {primary ? (
                <Button variant="secondary" asChild>
                  <a href={`https://${primary}`} target="_blank" rel="noreferrer">
                    Open {primary}
                    <ExternalLinkIcon className="size-4" aria-hidden="true" />
                  </a>
                </Button>
              ) : null}
              <Button onClick={() => setEditing(true)}>Edit project</Button>
            </>
          }
        />
      </div>

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(440px,100%),1fr))] gap-4">
        <Card aria-labelledby="pd-tenancy">
          <CardHeader className="flex-col items-start gap-1">
            <CardTitle id="pd-tenancy">Tenancy</CardTitle>
            <CardDescription>
              Where this project's data lives on Floor. The slug is the prefix everywhere.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <dl className="m-0 grid grid-cols-[150px_1fr] gap-x-4 gap-y-2 text-[13px]">
              <dt className="text-muted-foreground">Project ID</dt>
              <dd className="m-0 break-all">
                <Mono>{p.id}</Mono>
              </dd>
              <dt className="text-muted-foreground">MQTT prefix</dt>
              <dd className="m-0">
                <Mono>{p.slug}/#</Mono>
              </dd>
              <dt className="text-muted-foreground">Media paths</dt>
              <dd className="m-0">
                <Mono>{p.slug}/*</Mono>
              </dd>
              <dt className="text-muted-foreground">Blob prefix</dt>
              <dd className="m-0">
                <Mono>{p.slug}/</Mono>
              </dd>
              <dt className="text-muted-foreground">KV namespace</dt>
              <dd className="m-0">
                <Mono>{p.slug}</Mono>
              </dd>
              <dt className="text-muted-foreground">Database</dt>
              <dd className="m-0">
                <DataLink slug={p.slug} kind="database" />
              </dd>
              <dt className="text-muted-foreground">Cache</dt>
              <dd className="m-0">
                <DataLink slug={p.slug} kind="cache" />
              </dd>
              <dt className="text-muted-foreground">Created</dt>
              <dd className="m-0 text-heading">{formatDate(p.created_at)}</dd>
            </dl>
          </CardContent>
        </Card>

        <Card aria-labelledby="pd-hosts">
          <CardHeader>
            <CardTitle id="pd-hosts">Hostnames</CardTitle>
            <Button variant="secondary" size="sm" onClick={() => setAddingHost(true)}>
              Add hostname
            </Button>
          </CardHeader>
          <CardContent className="flex flex-col gap-3">
            {p.hostnames.length === 0 ? (
              <p className="m-0 text-[13px] text-subtle">
                No hostnames yet. Add the domain this product is served on.
              </p>
            ) : (
              <ul className="m-0 flex list-none flex-col p-0">
                {p.hostnames.map((h, i) => (
                  <li
                    key={h}
                    className="flex flex-wrap items-center justify-between gap-2 border-b border-divider py-2.5 last:border-b-0"
                  >
                    <div>
                      <div className="font-semibold text-heading">{h}</div>
                      <div className="text-[13px] text-muted-foreground">
                        {i === 0 ? 'Primary' : 'Additional'}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => setRemovingHost(h)}
                      aria-label={`Remove ${h}`}
                      className="cursor-pointer rounded-sm px-2 py-1 text-[13px] font-semibold text-destructive hover:bg-destructive-bg"
                    >
                      Remove
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {primary ? (
              <p className="m-0 text-[13px] text-muted-foreground">
                Devices will connect to <span className="font-mono">mqtts://{primary}:8883</span>;
                keep this hostname when moving servers.
              </p>
            ) : null}
          </CardContent>
        </Card>

        <SecretsCard slug={p.slug} />

        <WebhooksCard slug={p.slug} />
        <ClientsCard slug={p.slug} host={primary} />
      </div>

      <Card className="flex-row flex-wrap items-center justify-between gap-4 border-destructive-border px-5 py-[18px]">
        <div className="flex-[1_1_300px]">
          <h2 className="m-0 text-base font-bold">Delete this project</h2>
          <p className="m-0 mt-0.5 text-subtle">
            Removes the project, its hostnames and all its secrets. Delete its database and cache first. This can't be undone.
          </p>
        </div>
        <Button variant="danger-outline" onClick={() => setDeleting(true)}>
          Delete project
        </Button>
      </Card>

      {/* Mounted fresh on each open, so it starts from the project as it is now. */}
      {editing ? <EditProjectDialog project={p} open onOpenChange={setEditing} /> : null}
      <AddHostnameDialog project={p} open={addingHost} onOpenChange={setAddingHost} />
      <ConfirmDialog
        open={removingHost !== null}
        onOpenChange={(o) => !o && setRemovingHost(null)}
        title={`Remove ${removingHost}?`}
        description={`Floor will stop routing this hostname to ${p.name}.`}
        confirmLabel="Remove hostname"
        onConfirm={() =>
          update.mutateAsync({ hostnames: p.hostnames.filter((h) => h !== removingHost) })
        }
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${p.name}?`}
        description="The project, its hostnames and every secret are deleted. Products using it will lose access."
        confirmLabel="Delete project"
        typeToConfirm={p.slug}
        onConfirm={async () => {
          await remove.mutateAsync(p.slug)
          navigate('/projects', { replace: true })
        }}
      />
    </>
  )
}
