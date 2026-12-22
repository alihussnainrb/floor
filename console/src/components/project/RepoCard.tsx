import { useState } from 'react'
import type * as React from 'react'

import { GithubMark } from '@/components/brand/GithubMark'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LoadError } from '@/components/layout/LoadError'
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
import { errorMessage, type LinkedRepo } from '@/lib/api'
import { useLinkRepo, useRepos, useFloorTeam, useUnlinkRepo } from '@/lib/queries'

function appText(r: LinkedRepo) {
  if (r.app_installed === null)
    return { text: 'GitHub App not set up', note: 'Deploys work; no checks or comments on pull requests.', tone: 'text-subtle' }
  if (r.app_installed) return { text: 'GitHub App can read it', note: null, tone: 'text-success' }
  return {
    text: 'GitHub App not on this repository yet',
    note: 'Add it for checks and preview links on pull requests.',
    tone: 'text-warning',
  }
}

/** Link a repository to this project by name (for repositories not listed by the GitHub App). */
export function LinkRepoDialog({
  slug,
  open,
  onOpenChange,
}: {
  slug: string
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const link = useLinkRepo()
  const [repo, setRepo] = useState('')
  const [branch, setBranch] = useState('main')
  const valid = /^[\w.-]+\/[\w.-]+$/.test(repo.trim()) && branch.trim()

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      await link.mutateAsync({ slug, repository: repo.trim(), production_branch: branch.trim() })
      setRepo('')
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) link.reset()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Link a repository</DialogTitle>
          <DialogDescription>
            Its GitHub Actions can then deploy here, signing in with GitHub&apos;s own token. Pushes to the
            branch go live. Pull requests don't deploy.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Repository" htmlFor="lr-repo" hint="owner/name, e.g. acme/dashboard">
            <Input id="lr-repo" value={repo} onChange={(e) => setRepo(e.target.value)} className="font-mono" autoFocus />
          </Field>
          <Field label="Branch" htmlFor="lr-branch">
            <Input id="lr-branch" value={branch} onChange={(e) => setBranch(e.target.value)} className="font-mono" />
          </Field>
          {link.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(link.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || link.isPending}>
              {link.isPending ? 'Linking…' : 'Link it'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** The repositories that deploy to this project. */
export function RepoCard({ slug }: { slug: string }) {
  const repos = useRepos(true, slug)
  // Floor's GitHub App reads Floor's repositories: its own team links them, and a super admin
  // links another team's first one.
  const mayLink = useFloorTeam()
  const unlink = useUnlinkRepo()
  const [linking, setLinking] = useState(false)
  const [unlinking, setUnlinking] = useState<LinkedRepo | null>(null)
  const mine = (repos.data ?? []).filter((r) => r.project === slug)

  return (
    <Card aria-labelledby="ps-repo">
      <CardHeader>
        <CardTitle id="ps-repo">Repository</CardTitle>
        {mayLink ? (
          <Button variant="secondary" size="sm" onClick={() => setLinking(true)}>
            Link a repository
          </Button>
        ) : null}
      </CardHeader>
      {repos.isPending ? (
        <SkeletonRows rows={1} />
      ) : repos.isLoadingError ? (
        <LoadError error={repos.error} what="the repository" />
      ) : mine.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">
          {mayLink
            ? 'None yet. Link one and its pushes deploy here: sites and apps from its floor.toml.'
            : 'None yet. Ask Floor to link yours; then its pushes deploy here: sites and apps from its floor.toml.'}
        </p>
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {mine.map((r) => {
            const app = appText(r)
            return (
              <li key={r.repository} className="flex items-center gap-3.5 border-b border-divider py-3 pr-2 pl-4 last:border-b-0">
                <span aria-hidden="true" className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">
                  <GithubMark className="size-[18px]" />
                </span>
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <a href={`https://github.com/${r.repository}`} target="_blank" rel="noreferrer" className="font-mono text-[13.5px] break-all text-ink no-underline hover:underline">
                    {r.repository}
                  </a>
                  <span className="text-[13px] text-muted-foreground">
                    Deploys from <span className="font-mono text-[12.5px] text-foreground">{r.production_branch}</span> · <span className={app.tone}>{app.text}</span>
                  </span>
                  {app.note ? <span className="text-[13px] text-muted-foreground">{app.note}</span> : null}
                </div>
                <Button size="sm" variant="ghost" onClick={() => setUnlinking(r)} aria-label={`Unlink ${r.repository}`}>
                  Unlink
                </Button>
              </li>
            )
          })}
        </ul>
      )}
      <LinkRepoDialog slug={slug} open={linking} onOpenChange={setLinking} />
      <ConfirmDialog
        open={!!unlinking}
        onOpenChange={(o) => !o && setUnlinking(null)}
        title={`Unlink ${unlinking?.repository ?? ''}?`}
        description="Its GitHub Actions can no longer deploy here. What's live keeps running."
        confirmLabel="Unlink"
        onConfirm={() =>
          unlinking ? unlink.mutateAsync({ slug, repository: unlinking.repository }) : Promise.resolve()
        }
      />
    </Card>
  )
}
