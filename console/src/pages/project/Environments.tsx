import { useQueryClient } from '@tanstack/react-query'
import { CpuIcon, DatabaseIcon, EllipsisIcon, FolderIcon, GitBranchIcon, KeyRoundIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LoadErrorCard } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { envName } from '@/components/layout/ScopeSwitcher'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { PageSkeleton } from '@/components/ui/skeleton'
import { api, type Deployment, errorMessage, type LinkedRepo, type Project } from '@/lib/api'
import { environmentAddresses } from '@/lib/hosts'
import { paths } from '@/lib/paths'
import { useCreateEnvironment, useDeleteProject, useEnvironmentDeploys, useLinkRepo } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

const NAME = /^[a-z][a-z0-9-]{0,19}$/

function ErrorLine({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

/** Name, branch, and whether to start from production's variables. */
function AddDialog({ root, repo, open, onOpenChange }: { root: Project; repo: LinkedRepo | undefined; open: boolean; onOpenChange: (o: boolean) => void }) {
  const qc = useQueryClient()
  const create = useCreateEnvironment(root.slug)
  const link = useLinkRepo()
  const [name, setName] = useState('')
  const [branch, setBranch] = useState('')
  const [copy, setCopy] = useState(true)
  const [touched, setTouched] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const n = name.trim().toLowerCase()
  const b = (branch || n).trim()
  const problems = {
    name: !n
      ? 'Give it a name.'
      : n === 'production'
        ? 'Production is the project itself.'
        : !NAME.test(n)
          ? 'Lowercase letters, digits and -, e.g. staging'
          : `${root.slug}-${n}`.length > 32
            ? 'Too long for this project; try a shorter name.'
            : null,
    branch: repo && (!b || /\s/.test(b)) ? 'A branch name, e.g. staging' : null,
  }
  const bad = Object.values(problems).some(Boolean)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setBranch('')
      setCopy(true)
      setTouched(false)
      setError(null)
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (bad) return
    setBusy(true)
    setError(null)
    try {
      const env = await create.mutateAsync({ name: n })
      if (repo) await link.mutateAsync({ slug: env.slug, repository: repo.repository, production_branch: b })
      if (copy) {
        // Production's plain variables; never its secrets.
        const vars = await api.deployVariables(root.slug)
        for (const v of vars.filter((x) => !x.secret && x.value !== null && x.environment !== 'preview')) {
          await api.putDeployVariable(env.slug, v.environment, v.name, { value: v.value ?? '', secret: false })
        }
        await qc.invalidateQueries({ queryKey: ['deploys'] })
      }
      close(false)
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  const show = (k: keyof typeof problems) => (touched ? problems[k] : null)
  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[620px]">
        <DialogHeader>
          <DialogTitle>Add an environment to {root.name}</DialogTitle>
          <DialogDescription>It deploys from its own branch and keeps its own data, apart from production.</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="Name" htmlFor="ae-name" error={show('name')} hint="Lowercase, e.g. staging or qa">
              <Input id="ae-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="staging" autoFocus />
            </Field>
            {repo ? (
              <Field label="Deploys from branch" htmlFor="ae-branch" error={show('branch')}>
                <Input id="ae-branch" value={branch} onChange={(e) => setBranch(e.target.value)} placeholder={n || 'staging'} className="font-mono" />
              </Field>
            ) : null}
          </div>
          {!repo ? (
            <p className="m-0 text-[14px] text-subtle">
              {root.name} has no repository yet, so this environment won&apos;t deploy from a branch until you link one in its settings.
            </p>
          ) : null}
          <div className="flex flex-col gap-2">
            <span className="text-[14px] font-medium text-heading">What it gets of its own</span>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-2">
              {[
                ['Addresses', environmentAddresses(root, n || 'staging').join(', ') || 'Add them in its settings'],
                ['A database', `${root.slug}-${n || 'staging'}, made when it needs one`],
                ['Devices and their topics', `${root.slug}-${n || 'staging'}/…`],
                ['Files, key-value, queues, secrets, sign-in', 'Set up separately'],
              ].map(([what, how]) => (
                <div key={what} className="flex flex-col gap-0.5 rounded-[10px] bg-background px-3 py-2.5">
                  <span className="text-[14px] font-medium text-heading">{what}</span>
                  <span className="font-mono text-xs break-all text-subtle">{how}</span>
                </div>
              ))}
            </div>
          </div>
          <div className="flex items-start gap-2.5">
            <Checkbox id="ae-copy" checked={copy} onCheckedChange={(c) => setCopy(c === true)} className="mt-0.5" />
            <label htmlFor="ae-copy" className="flex cursor-pointer flex-col gap-0.5">
              <span className="text-[15px] font-medium text-heading">Copy production&apos;s variables</span>
              <span className="text-[14px] text-muted-foreground">Not its secrets: set this one&apos;s own, so a test never uses a real key.</span>
            </label>
          </div>
          <ErrorLine error={error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={busy}>
              {busy ? 'Adding…' : `Add ${n || 'it'}`}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Change the branch an environment deploys from. */
function BranchDialog({
  env,
  repo,
  rootRepo,
  onOpenChange,
}: {
  env: Project
  repo: LinkedRepo | undefined
  rootRepo: LinkedRepo | undefined
  onOpenChange: (o: boolean) => void
}) {
  const link = useLinkRepo()
  const repository = repo?.repository ?? rootRepo?.repository ?? ''
  const [branch, setBranch] = useState(repo?.production_branch ?? env.environment)
  const bad = !branch.trim() || /\s/.test(branch.trim())
  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (bad || !repository) return
    const ok = await link
      .mutateAsync({ slug: env.slug, repository, production_branch: branch.trim() })
      .then(() => true)
      .catch(() => false)
    if (ok) onOpenChange(false)
  }
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{envName(env.environment)} deploys from…</DialogTitle>
          <DialogDescription>
            A push to this branch of <span className="font-mono">{repository || 'the repository'}</span> deploys it.
          </DialogDescription>
        </DialogHeader>
        {repository ? (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <Field label="Branch" htmlFor="eb-branch" error={bad ? 'A branch name, e.g. staging' : null}>
              <Input id="eb-branch" value={branch} onChange={(e) => setBranch(e.target.value)} className="font-mono" autoFocus />
            </Field>
            <ErrorLine error={link.error} />
            <DialogFooter>
              <Button variant="secondary" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={bad || link.isPending}>
                {link.isPending ? 'Saving…' : 'Save'}
              </Button>
            </DialogFooter>
          </form>
        ) : (
          <p className="m-0 text-[14px] text-subtle">
            Link a repository to the project first, in its <Link to={paths.projectSettings(env.parent ?? env.slug)}>settings</Link>.
          </p>
        )}
      </DialogContent>
    </Dialog>
  )
}

function Item({ k, children }: { k: string; children: React.ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <dt className="text-[13px] text-muted-foreground">{k}</dt>
      <dd className="m-0 min-w-0 truncate text-[14px] text-ink">{children}</dd>
    </div>
  )
}

function EnvCard({
  env,
  known,
  repo,
  live,
  onBranch,
  onDelete,
}: {
  env: Project
  /** Its repository and deploys have loaded: until then, don't say it has none. */
  known: boolean
  repo: LinkedRepo | undefined
  live: Deployment | undefined
  onBranch: () => void
  onDelete?: () => void
}) {
  const prod = env.environment === 'production'
  return (
    <Card aria-labelledby={`env-${env.slug}`} className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-3.5">
        <span className="flex flex-wrap items-center gap-2.5">
          <span aria-hidden="true" className="size-2 rounded-full" style={{ background: live ? 'var(--success)' : 'var(--faint)' }} />
          <h2 id={`env-${env.slug}`} className="m-0 text-[15px] font-medium text-heading">
            {envName(env.environment)}
          </h2>
          {known && !live ? <Badge tone="neutral">Nothing deployed yet</Badge> : null}
        </span>
        <span className="flex flex-wrap items-center gap-1">
          {!prod ? (
            <Button size="sm" variant="ghost" asChild>
              <Link to={paths.project(env.slug)} className="no-underline">
                Open it
              </Link>
            </Button>
          ) : null}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" aria-label={`More for ${envName(env.environment)}`}>
                <EllipsisIcon className="size-4" aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem disabled={!known} onSelect={onBranch}>{repo ? 'Change branch' : 'Link a branch'}</DropdownMenuItem>
              {onDelete ? (
                <DropdownMenuItem tone="danger" onSelect={onDelete}>
                  Delete the environment
                </DropdownMenuItem>
              ) : null}
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </div>
      <dl className="m-0 grid grid-cols-[repeat(auto-fit,minmax(190px,1fr))] gap-x-6 gap-y-4 px-4 py-4">
        <Item k="Deploys from">
          {repo ? (
            <span className="flex items-center gap-1.5 font-mono text-[13.5px]">
              <GitBranchIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
              {repo.production_branch}
            </span>
          ) : !known ? (
            '—'
          ) : (
            <button type="button" onClick={onBranch} className="cursor-pointer border-0 bg-transparent p-0 text-[14px] text-ink hover:underline">
              Link a branch
            </button>
          )}
        </Item>
        <Item k="Address">
          <span className="font-mono text-[13.5px]">{env.hostnames[0] ?? 'None yet'}</span>
        </Item>
        <Item k="Database">
          <span className="font-mono text-[13.5px]">{env.slug}</span> and its cache
        </Item>
        <Item k="Devices and files">
          <span className="font-mono text-[13.5px]">{env.slug}/</span>
        </Item>
        <Item k="Last deploy">
          {live ? (
            <>
              {live.commit ? <span className="font-mono text-[13.5px]">{live.commit.slice(0, 7)} · </span> : null}
              {formatWhen(live.ready_at ?? live.created_at)}
            </>
          ) : known ? (
            'None yet'
          ) : (
            '—'
          )}
        </Item>
      </dl>
    </Card>
  )
}

/** A project's environments: production and each one besides, with their branches. */
export function Environments() {
  const { root, environments, loading } = useScopedProject()
  const { repos, deploys, pending, error } = useEnvironmentDeploys(environments.map((e) => e.slug))
  const remove = useDeleteProject()
  const [adding, setAdding] = useState(false)
  const [branching, setBranching] = useState<Project | null>(null)
  const [deleting, setDeleting] = useState<Project | null>(null)
  if (loading || !root) return <PageSkeleton />

  const repoOf = (slug: string) => repos.find((r) => r.project === slug)
  const liveOf = (slug: string) =>
    deploys
      .filter((d) => d.project === slug && d.active && d.status === 'ready')
      .sort((a, b) => (b.ready_at ?? b.created_at).localeCompare(a.ready_at ?? a.created_at))[0]

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Environments"
        description="Each one deploys from its own branch and keeps its own data. Pull requests don't deploy."
        actions={
          <Button onClick={() => setAdding(true)}>
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            Add an environment
          </Button>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {error ? <LoadErrorCard error={error} what="the branches and deploys" /> : null}
          {environments.map((e) => (
            <EnvCard
              key={e.slug}
              known={!pending && !error}
              env={e}
              repo={repoOf(e.slug)}
              live={liveOf(e.slug)}
              onBranch={() => setBranching(e)}
              onDelete={e.parent ? () => setDeleting(e) : undefined}
            />
          ))}
        </div>
        <aside className="rail">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">What each one gets</h3>
            {[
              [DatabaseIcon, 'Its own database and cache', 'Empty at first'],
              [FolderIcon, 'Its own files', 'Nothing shared with production'],
              [CpuIcon, 'Its own devices', "A test gateway can't join production"],
              [KeyRoundIcon, 'Its own secrets', 'So a test never uses a real key'],
            ].map(([Icon, t, n]) => {
              const I = Icon as typeof DatabaseIcon
              return (
                <div key={t as string} className="flex items-start gap-3">
                  <I className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="flex flex-col gap-0.5">
                    <span className="text-ink">{t as string}</span>
                    <span className="text-[13px] text-faint">{n as string}</span>
                  </span>
                </div>
              )
            })}
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Variables</h3>
            <span className="text-[13.5px] text-muted-foreground">A new environment can copy production&apos;s variables, but never its secrets.</span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Cost</h3>
            <span className="text-[13.5px] text-muted-foreground">
              An environment uses the server&apos;s memory only for what it runs: its apps. Delete one you don&apos;t need.
            </span>
          </section>
        </aside>
      </div>
      <AddDialog root={root} repo={repoOf(root.slug)} open={adding} onOpenChange={setAdding} />
      {branching ? (
        <BranchDialog
          key={branching.slug}
          env={branching}
          repo={repoOf(branching.slug)}
          rootRepo={repoOf(root.slug)}
          onOpenChange={(o) => !o && setBranching(null)}
        />
      ) : null}
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting ? envName(deleting.environment) : ''}?`}
        description="Its apps stop, its devices are signed out, and its files, addresses, secrets and deploys are deleted. Delete its database and cache first. Production isn't touched. This can't be undone."
        confirmLabel="Delete the environment"
        typeToConfirm={deleting?.slug}
        onConfirm={() => (deleting ? remove.mutateAsync(deleting.slug) : Promise.resolve())}
      />
    </div>
  )
}
