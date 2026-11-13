import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { projectColor } from '@/components/ProjectAvatar'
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
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type DeployVariable, errorMessage, type LinkedRepo } from '@/lib/api'
import {
  useDeleteDeployVariable,
  useDeployVariables,
  useLinkRepo,
  useProjects,
  usePutDeployVariable,
  useRepos,
  useUnlinkRepo,
} from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

const ENVS = [
  { value: 'production', label: 'Production' },
  { value: 'preview', label: 'Preview' },
  { value: 'all', label: 'All' },
]
const envName = (e: string) => ENVS.find((x) => x.value === e)?.label ?? e

function ErrorLine({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[13px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

function LinkRepoDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const projects = useProjects()
  const link = useLinkRepo()
  const [project, setProject] = useState('')
  const [repo, setRepo] = useState('')
  const [branch, setBranch] = useState('main')
  const valid = project && /^[\w.-]+\/[\w.-]+$/.test(repo.trim()) && branch.trim()

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await link.mutateAsync({ slug: project, repository: repo.trim(), production_branch: branch.trim() })
      setRepo('')
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Link a repo</DialogTitle>
          <DialogDescription>
            Its GitHub Actions may then deploy to the project, signing in with GitHub's own token. Pushes to the
            production branch go live; pull requests get previews.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <Field label="Project" htmlFor="lr-project">
            <Select
              id="lr-project"
              value={project}
              onValueChange={setProject}
              placeholder="Choose"
              options={(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name }))}
            />
          </Field>
          <Field label="Repository" htmlFor="lr-repo" hint="owner/name, e.g. inlights/street-lights">
            <Input id="lr-repo" value={repo} onChange={(e) => setRepo(e.target.value)} className="font-mono" />
          </Field>
          <Field label="Production branch" htmlFor="lr-branch">
            <Input id="lr-branch" value={branch} onChange={(e) => setBranch(e.target.value)} className="font-mono" />
          </Field>
          <ErrorLine error={link.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || link.isPending}>
              {link.isPending ? 'Linking…' : 'Link repo'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function VariableDialog({
  project,
  editing,
  open,
  onOpenChange,
}: {
  project: string
  editing: DeployVariable | null
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const put = usePutDeployVariable()
  const [name, setName] = useState(editing?.name ?? '')
  const [env, setEnv] = useState<string>(editing?.environment ?? 'all')
  const [value, setValue] = useState(editing?.value ?? '')
  const [secret, setSecret] = useState(editing?.secret ?? false)
  const nameOk = /^[A-Z_][A-Z0-9_]{0,63}$/.test(name) && !name.startsWith('FLOOR_') && name !== 'PORT'

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!nameOk) return
    try {
      await put.mutateAsync({ slug: project, environment: env, name, value, secret })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{editing ? `Change ${editing.name}` : 'Add variable'}</DialogTitle>
          <DialogDescription>Apps get it as an environment variable on their next deploy.</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
            <Field
              label="Name"
              htmlFor="dv-name"
              error={name && !nameOk ? 'UPPER_CASE; FLOOR_… and PORT are set by Floor' : null}
            >
              <Input
                id="dv-name"
                value={name}
                onChange={(e) => setName(e.target.value.toUpperCase())}
                disabled={!!editing}
                className="font-mono"
              />
            </Field>
            <Field label="Environment" htmlFor="dv-env">
              <Select id="dv-env" value={env} onValueChange={setEnv} options={ENVS} disabled={!!editing} />
            </Field>
          </div>
          <Field
            label="Value"
            htmlFor="dv-value"
            hint={editing?.secret ? 'A secret: type the new value; the old one is never shown.' : undefined}
          >
            <Textarea id="dv-value" value={value} onChange={(e) => setValue(e.target.value)} rows={3} className="font-mono text-[13px]" />
          </Field>
          <label className="flex items-center gap-3 text-[13px]">
            <Switch checked={secret} onCheckedChange={setSecret} />
            <span>
              <span className="font-semibold text-heading">Secret</span>
              <span className="block text-muted-foreground">Never shown again after saving.</span>
            </span>
          </label>
          <ErrorLine error={put.error} />
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!nameOk || put.isPending}>
              {put.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function appText(r: LinkedRepo) {
  if (r.app_installed === null) return { text: 'App not set up', note: 'deploys work; no checks or PR comments', tone: 'text-subtle' }
  if (r.app_installed) return { text: 'Installed', note: null, tone: 'text-success' }
  return { text: 'Not reached yet', note: 'install the Floor app on this repo for checks and PR comments', tone: 'text-warning' }
}

export function DeploysSetup() {
  const repos = useRepos()
  const projects = useProjects()
  const unlink = useUnlinkRepo()
  const del = useDeleteDeployVariable()
  const [linking, setLinking] = useState(false)
  const [unlinking, setUnlinking] = useState<LinkedRepo | null>(null)
  const [chosen, setChosen] = useState('')
  const project = chosen || projects.data?.[0]?.slug || ''
  const vars = useDeployVariables(project)
  const [editing, setEditing] = useState<DeployVariable | null>(null)
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<DeployVariable | null>(null)
  const projectName = projects.data?.find((p) => p.slug === project)?.name ?? project

  return (
    <>
      <div className="text-[13px] text-muted-foreground">
        <Link to="/deploys" className="text-subtle no-underline">
          Deploys
        </Link>{' '}
        / repos &amp; variables
      </div>
      <div className="-mt-2">
        <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em] text-heading">Repos &amp; variables</h1>
        <p className="m-0 mt-1 max-w-[680px] text-subtle">
          A linked repo's GitHub Actions deploys to its project with GitHub's own sign-in; no secret lives in the repo.
          Apps get these variables when they deploy.
        </p>
      </div>

      <Card aria-labelledby="ds-repos" className="overflow-hidden">
        <CardHeader>
          <CardTitle id="ds-repos">Linked repos</CardTitle>
          <Button size="sm" onClick={() => setLinking(true)}>
            Link a repo
          </Button>
        </CardHeader>
        {repos.error ? (
          <p className="m-0 px-5 pb-4 text-destructive">{errorMessage(repos.error)}</p>
        ) : (repos.data ?? []).length === 0 ? (
          <p className="m-0 px-5 pb-4 text-[13px] text-subtle">No repos linked yet.</p>
        ) : (
          <Table stackBelow={760} className="text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>Repository</TableHead>
                <TableHead>Project</TableHead>
                <TableHead>Production branch</TableHead>
                <TableHead>GitHub App</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {(repos.data ?? []).map((r) => {
                const app = appText(r)
                return (
                  <TableRow key={r.repository}>
                    <TableCell className="font-mono text-heading">{r.repository}</TableCell>
                    <TableCell className="font-mono" style={{ color: projectColor(r.project) }}>
                      {r.project}
                    </TableCell>
                    <TableCell className="font-mono">{r.production_branch}</TableCell>
                    <TableCell>
                      <span className={`font-semibold ${app.tone}`}>{app.text}</span>
                      {app.note ? <div className="text-muted-foreground">{app.note}</div> : null}
                    </TableCell>
                    <TableCell>
                      <div className="flex justify-end">
                        <Button size="sm" variant="danger-outline" onClick={() => setUnlinking(r)}>
                          Unlink
                        </Button>
                      </div>
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Card>

      <div className="flex flex-wrap items-start gap-4">
        <Card aria-labelledby="ds-vars" className="min-w-0 flex-[999_1_600px] overflow-hidden">
          <CardHeader className="flex-wrap">
            <CardTitle id="ds-vars">Variables · {projectName}</CardTitle>
            <div className="flex flex-wrap gap-2">
              <Select
                aria-label="Project"
                value={project}
                onValueChange={setChosen}
                className="min-w-40"
                options={(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name }))}
              />
              <Button size="sm" disabled={!project} onClick={() => setAdding(true)}>
                Add variable
              </Button>
            </div>
          </CardHeader>
          {vars.error ? (
            <p className="m-0 px-5 pb-4 text-destructive">{errorMessage(vars.error)}</p>
          ) : (vars.data ?? []).length === 0 ? (
            <p className="m-0 px-5 pb-4 text-[13px] text-subtle">No variables for this project.</p>
          ) : (
            <Table stackBelow={700} className="text-[13px]">
              <TableHeader>
                <tr>
                  <TableHead>Name</TableHead>
                  <TableHead>Environment</TableHead>
                  <TableHead>Value</TableHead>
                  <TableHead>Updated</TableHead>
                  <TableHead>
                    <span className="sr-only">Actions</span>
                  </TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {(vars.data ?? []).map((v) => (
                  <TableRow key={`${v.environment}/${v.name}`}>
                    <TableCell className="font-mono text-heading">{v.name}</TableCell>
                    <TableCell>{envName(v.environment)}</TableCell>
                    <TableCell className={v.secret ? 'text-muted-foreground' : 'font-mono break-all'}>
                      {v.secret ? 'Secret, never shown again' : v.value}
                    </TableCell>
                    <TableCell className="text-subtle">{formatWhen(v.updated_at)}</TableCell>
                    <TableCell>
                      <div className="flex justify-end gap-2">
                        <Button size="sm" variant="secondary" onClick={() => setEditing(v)}>
                          Change
                        </Button>
                        <Button size="sm" variant="danger-outline" onClick={() => setRemoving(v)}>
                          Remove
                        </Button>
                      </div>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          <p className="m-0 px-5 py-3 text-[13px] text-muted-foreground">
            Previews never get production values. Apps pick changes up on their next deploy.
          </p>
        </Card>

        <Card aria-labelledby="ds-howto" className="flex flex-[1_1_320px] flex-col gap-2.5 px-5 py-4">
          <h2 id="ds-howto" className="m-0 text-base font-bold text-heading">
            Deploy from a repo
          </h2>
          <p className="m-0 text-[13px] text-subtle">
            Add <span className="font-mono">floor.toml</span>, link the repo here, and call Floor's workflow:
          </p>
          <pre className="m-0 rounded-lg bg-navy px-3.5 py-3 font-mono text-xs leading-[1.7] whitespace-pre-wrap text-[#E5EAEE]">
            {`jobs:
  floor:
    uses: inlights/workflows/.github/
      workflows/floor-deploy.yml@main
    with:
      floor-url: ${window.location.origin}
      build: bun run build`}
          </pre>
          <p className="m-0 text-[13px] text-subtle">
            Or deploy from a laptop with <span className="font-mono">floor deploy</span>.
          </p>
        </Card>
      </div>

      <LinkRepoDialog open={linking} onOpenChange={setLinking} />
      {adding ? <VariableDialog project={project} editing={null} open onOpenChange={setAdding} /> : null}
      {editing ? (
        <VariableDialog key={`${editing.environment}/${editing.name}`} project={project} editing={editing} open onOpenChange={(o) => !o && setEditing(null)} />
      ) : null}
      <ConfirmDialog
        open={!!unlinking}
        onOpenChange={(o) => !o && setUnlinking(null)}
        title={`Unlink ${unlinking?.repository ?? ''}?`}
        description="Its GitHub Actions can no longer deploy. What's live keeps serving."
        confirmLabel="Unlink"
        onConfirm={() => (unlinking ? unlink.mutateAsync({ slug: unlinking.project, repository: unlinking.repository }) : Promise.resolve())}
      />
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? ''} (${envName(removing?.environment ?? '')})?`}
        description="Apps lose it on their next deploy."
        confirmLabel="Remove"
        onConfirm={() =>
          removing ? del.mutateAsync({ slug: project, environment: removing.environment, name: removing.name }) : Promise.resolve()
        }
      />
    </>
  )
}
