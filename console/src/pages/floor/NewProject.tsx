import { useQueryClient } from '@tanstack/react-query'
import { CheckIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { api, errorMessage } from '@/lib/api'
import { PROJECT_COLORS, projectColor } from '@/lib/colors'
import { projectAddress } from '@/lib/hosts'
import { paths } from '@/lib/paths'
import { useCreateProject, useGithubBranches, useGithubRepositories, useLinkRepo, useFloorTeam } from '@/lib/queries'
import { cn, timeZoneName } from '@/lib/utils'
import { slugError } from '@/lib/validate'

import { RepoPicker } from './RepoPicker'

/** "Street lights" → "street-lights", cut to fit a short name. */
function suggestSlug(name: string) {
  return name
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 32)
}

function Sets({ slug, repo }: { slug: string; repo: string }) {
  const s = slug || '<short name>'
  const address = projectAddress(s)
  return (
    <ul className="m-0 grid list-none grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-2 p-0 text-[14px]">
      {[
        ...(address ? [['An address, with its certificate', address]] : []),
        ['Device sign-in and topics', `${s}:<hardware id> on ${s}/…`],
        ['A home for its files', `${s}/`],
        ['Key-value and queues', s],
        ['Deploys', repo ? `pushes to ${repo} deploy here` : 'from a repository, or floor deploy'],
      ].map(([what, how]) => (
        <li key={what} className="flex flex-col gap-0.5 rounded-[10px] bg-background px-3 py-2.5">
          <span className="font-medium text-heading">{what}</span>
          <span className="font-mono text-xs break-all text-subtle">{how}</span>
        </li>
      ))}
    </ul>
  )
}

/** "street-lights" → "Street lights". */
function nameFromRepo(repo: string) {
  const words = repo.replace(/[-_.]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

/**
 * Make a project: its name, short name and colour, and optionally the repository that deploys it,
 * picked from what the Floor GitHub App can read or typed in.
 */
export function NewProject() {
  const navigate = useNavigate()
  const create = useCreateProject()
  const link = useLinkRepo()
  const [name, setName] = useState('')
  const [nameTouched, setNameTouched] = useState(false)
  const [slug, setSlug] = useState('')
  const [slugTouched, setSlugTouched] = useState(false)
  const [color, setColor] = useState('')
  const [repo, setRepo] = useState('')
  const [branch, setBranch] = useState('main')
  const [touched, setTouched] = useState(false)
  const qc = useQueryClient()
  const [colorError, setColorError] = useState<unknown>(null)
  // Linking a repository goes through Floor's GitHub App, which is Floor's own team's for now.
  const mayLink = useFloorTeam()
  const github = useGithubRepositories(mayLink)
  // With the GitHub App, the branch is picked from the repository's branches, and only one with a
  // floor.toml (built for Floor) can be: Floor refuses linking any other.
  const repoOk = /^[\w.-]+\/[\w.-]+$/.test(repo.trim())
  const withApp = github.data?.configured === true
  const branches = useGithubBranches(repo.trim(), withApp && repoOk)
  const built = (branches.data?.branches ?? []).filter((b) => b.floor_toml !== false)
  const auto =
    built.find((b) => b.name === branches.data?.default_branch)?.name ?? built[0]?.name ?? ''
  const live = withApp && repoOk ? (built.some((b) => b.name === branch) ? branch : auto) : branch.trim()
  const shown = slugTouched ? slug : suggestSlug(name)
  const pick = color || projectColor(shown || 'new')
  const problems = {
    name: name.trim() ? null : 'Give it a name.',
    slug: slugError(shown),
    repo: repo.trim() && !repoOk ? 'owner/name, e.g. acme/dashboard' : null,
    branch: !repo.trim()
      ? null
      : withApp && repoOk
        ? branches.error
          ? errorMessage(branches.error)
          : branches.data && built.length === 0
            ? 'No branch of it has a floor.toml, so it isn’t built for Floor yet. Add one, push it, and pick the repository again.'
            : null
        : !branch.trim()
          ? 'Which branch goes live?'
          : null,
  }
  const bad = Object.values(problems).some(Boolean)
  const looking = withApp && repoOk && branches.isPending
  const busy = create.isPending || link.isPending || looking
  const error = create.error ?? link.error ?? colorError

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (bad) return
    const project = await create.mutateAsync({ slug: shown, name: name.trim(), hostnames: [] }).catch(() => null)
    if (!project) return
    // Set after the project exists; failing it only leaves the picked colour and UTC.
    await api
      .updateProject(project.slug, { color: color || undefined, timezone: timeZoneName() })
      .catch((e: unknown) => color && setColorError(e))
    await qc.invalidateQueries({ queryKey: ['projects'] })
    if (repo.trim()) {
      const ok = await link
        .mutateAsync({ slug: project.slug, repository: repo.trim(), production_branch: live })
        .then(() => true)
        .catch(() => false)
      // The project exists either way; the repository can be linked again from its settings.
      if (!ok) {
        navigate(paths.projectSettings(project.slug))
        return
      }
    }
    navigate(paths.project(project.slug))
  }

  const show = (k: keyof typeof problems) => (touched ? problems[k] : null)
  return (
    <>
      <PageHeader
        title="New project"
        description="Each product gets one: its own devices, data, messages and deploys, kept apart from the others."
      />
      <form onSubmit={submit} noValidate className="flex flex-wrap items-start gap-5">
        {mayLink ? (
        <Card className="flex min-w-0 flex-[1_1_360px] flex-col gap-3 p-5">
          <div className="flex flex-col gap-0.5">
            <h2 className="m-0 text-[15px] font-medium text-heading">Pick a repository</h2>
            <span className="text-[14px] text-subtle">Or leave it for later: a project can link one from its settings.</span>
          </div>
          <RepoPicker
            value={repo}
            onPick={(r) => {
              setRepo(r.full_name)
              // The branch is then picked from its branches that have a floor.toml.
              setBranch('')
              if (!nameTouched || !name.trim()) setName(nameFromRepo(r.full_name.split('/')[1] ?? ''))
            }}
          />
        </Card>
        ) : null}
        <Card className="flex min-w-0 flex-[999_1_520px] flex-col gap-5 p-6">
          <div className="flex items-center gap-3.5">
            <ProjectDot slug={shown || 'new'} color={pick} size={44} />
            <div className="flex min-w-0 flex-col">
              <h2 className="m-0 truncate text-xl font-medium text-ink">{name.trim() || 'Your project'}</h2>
              <span className="font-mono text-[13px] text-subtle">{shown || 'short-name'}</span>
            </div>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            <Field label="Name" htmlFor="np-name" error={show('name')}>
              <Input
                id="np-name"
                value={name}
                onChange={(e) => {
                  setNameTouched(true)
                  setName(e.target.value)
                }}
                placeholder="Street lights"
                autoFocus
              />
            </Field>
            <Field label="Short name" htmlFor="np-slug" error={show('slug')} hint="Its device topics, database and files use it. It can't change later.">
              <Input
                id="np-slug"
                value={shown}
                onChange={(e) => {
                  setSlugTouched(true)
                  setSlug(e.target.value.toLowerCase())
                }}
                className="font-mono"
              />
            </Field>
          </div>
          <div className="flex flex-col gap-2">
            <span id="np-color" className="text-[14px] font-medium text-heading">
              Colour
            </span>
            <div role="radiogroup" aria-labelledby="np-color" className="flex flex-wrap gap-2.5">
              {PROJECT_COLORS.map((c) => {
                const on = c.value === pick
                return (
                  <button
                    key={c.value}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    aria-label={c.label}
                    onClick={() => setColor(c.value)}
                    className={cn('flex size-9 cursor-pointer items-center justify-center rounded-full text-white', on && 'ring-2 ring-offset-2')}
                    style={{ background: c.value, ['--tw-ring-color' as string]: c.value }}
                  >
                    {on ? <CheckIcon className="size-4" aria-hidden="true" /> : null}
                  </button>
                )
              })}
            </div>
          </div>
          {mayLink ? (
          <div className="flex flex-col gap-3 border-t border-divider pt-5">
            <div className="flex flex-col gap-0.5">
              <span className="text-[15px] font-medium text-heading">Repository</span>
              <span className="text-[14px] text-subtle">
                Its pushes to the production branch go live; add environments such as staging, each with its own branch, later. It builds on GitHub
                Actions, which signs in to Floor with GitHub&apos;s own token, so there&apos;s no secret to copy.
              </span>
            </div>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Repository" htmlFor="np-repo" error={show('repo')} hint="Picked from the list, or typed as owner/name.">
                <Input id="np-repo" value={repo} onChange={(e) => setRepo(e.target.value)} placeholder="acme/dashboard" className="font-mono" />
              </Field>
              {withApp && repoOk ? (
                <Field
                  label="Production branch"
                  htmlFor="np-branch"
                  error={problems.branch}
                  hint={
                    looking
                      ? 'Looking at its branches…'
                      : branches.data?.more
                        ? 'Only a branch with a floor.toml can go live. The first 100 branches are listed.'
                        : 'Only a branch with a floor.toml can go live.'
                  }
                >
                  <Select
                    id="np-branch"
                    aria-label="Production branch"
                    value={live}
                    onValueChange={setBranch}
                    disabled={looking || built.length === 0}
                    placeholder={looking ? 'Looking…' : 'No branch has a floor.toml'}
                    className="font-mono"
                    options={(branches.data?.branches ?? []).map((b) => ({
                      value: b.name,
                      disabled: b.floor_toml === false,
                      label: (
                        <span className="flex items-center gap-2">
                          <span className="font-mono">{b.name}</span>
                          <span className="text-[13px] text-subtle">
                            {b.floor_toml === false ? 'no floor.toml' : b.floor_toml ? 'floor.toml' : 'not checked'}
                          </span>
                        </span>
                      ),
                    }))}
                  />
                </Field>
              ) : (
                <Field label="Production branch" htmlFor="np-branch" error={show('branch')}>
                  <Input id="np-branch" value={branch} onChange={(e) => setBranch(e.target.value)} className="font-mono" />
                </Field>
              )}
            </div>
          </div>
          ) : null}
          <div className="flex flex-col gap-2 border-t border-divider pt-5">
            <span className="text-[15px] font-medium text-heading">What Floor sets up for it</span>
            <Sets slug={shown} repo={repo.trim()} />
            <span className="text-[14px] text-muted-foreground">
              Its database and cache are made when it needs them, from its Data page.
            </span>
          </div>
          {error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(error)}
            </p>
          ) : null}
          <div className="flex flex-wrap justify-end gap-2.5">
            <Button variant="secondary" asChild>
              <Link to={paths.home}>Cancel</Link>
            </Button>
            <Button type="submit" disabled={busy}>
              {busy ? 'Making it…' : `Make ${name.trim() || 'the project'}`}
            </Button>
          </div>
        </Card>
      </form>
    </>
  )
}
