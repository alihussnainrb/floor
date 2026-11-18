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
import { api, errorMessage } from '@/lib/api'
import { PROJECT_COLORS, projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import { useCreateProject, useGithubRepositories, useLinkRepo } from '@/lib/queries'
import { cn } from '@/lib/utils'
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
  return (
    <ul className="m-0 grid list-none grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-2 p-0 text-[13px]">
      {[
        ['Device sign-in and topics', `${s}:<hardware id> on ${s}/…`],
        ['A home for its files', `${s}/`],
        ['Key-value and queues', s],
        ['Deploys', repo ? `pushes to ${repo} deploy here` : 'from a repository, or floor deploy'],
      ].map(([what, how]) => (
        <li key={what} className="flex flex-col gap-0.5 rounded-[10px] bg-background px-3 py-2.5">
          <span className="font-bold text-heading">{what}</span>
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
  const github = useGithubRepositories()
  // A repository the GitHub App knows has no floor.toml on that branch isn't built for Floor:
  // refused here, before the project is made (Floor refuses the link too).
  const listed = github.data?.accounts
    .flatMap((a) => a.repositories)
    .find((r) => r.full_name.toLowerCase() === repo.trim().toLowerCase())
  const notForFloor = listed?.floor_toml === false && listed.default_branch === branch.trim()
  const shown = slugTouched ? slug : suggestSlug(name)
  const pick = color || projectColor(shown || 'new')
  const problems = {
    name: name.trim() ? null : 'Give it a name.',
    slug: slugError(shown),
    repo:
      repo.trim() && !/^[\w.-]+\/[\w.-]+$/.test(repo.trim())
        ? 'owner/name, e.g. inlights3/street-lights'
        : notForFloor
          ? `It has no floor.toml on ${branch.trim()}, so it isn't built for Floor yet.`
          : null,
    branch: repo.trim() && !branch.trim() ? 'Which branch goes live?' : null,
  }
  const bad = Object.values(problems).some(Boolean)
  const busy = create.isPending || link.isPending
  const error = create.error ?? link.error ?? colorError

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (bad) return
    const project = await create.mutateAsync({ slug: shown, name: name.trim(), hostnames: [] }).catch(() => null)
    if (!project) return
    if (color) {
      // A colour is set after the project exists; failing it only leaves the picked default.
      await api.updateProject(project.slug, { color }).catch((e: unknown) => setColorError(e))
      await qc.invalidateQueries({ queryKey: ['projects'] })
    }
    if (repo.trim()) {
      const ok = await link
        .mutateAsync({ slug: project.slug, repository: repo.trim(), production_branch: branch.trim() })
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
        description="Each InLights product gets one: its own devices, data, messages and deploys, kept apart from the others."
      />
      <form onSubmit={submit} noValidate className="flex flex-wrap items-start gap-5">
        <Card className="flex min-w-0 flex-[1_1_360px] flex-col gap-3 p-5">
          <div className="flex flex-col gap-0.5">
            <h2 className="m-0 text-[15px] font-extrabold text-heading">Pick a repository</h2>
            <span className="text-[13px] text-subtle">Or leave it for later: a project can link one from its settings.</span>
          </div>
          <RepoPicker
            value={repo}
            onPick={(r) => {
              setRepo(r.full_name)
              setBranch(r.default_branch)
              if (!nameTouched || !name.trim()) setName(nameFromRepo(r.full_name.split('/')[1] ?? ''))
            }}
          />
        </Card>
        <Card className="flex min-w-0 flex-[999_1_520px] flex-col gap-5 p-6">
          <div className="flex items-center gap-3.5">
            <ProjectDot slug={shown || 'new'} color={pick} size={44} />
            <div className="flex min-w-0 flex-col">
              <h2 className="m-0 truncate text-xl font-extrabold text-ink">{name.trim() || 'Your project'}</h2>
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
            <span id="np-color" className="text-[13px] font-semibold text-heading">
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
          <div className="flex flex-col gap-3 border-t border-divider pt-5">
            <div className="flex flex-col gap-0.5">
              <span className="text-[15px] font-extrabold text-heading">Repository</span>
              <span className="text-[13px] text-subtle">
                Its pushes to the production branch go live; add environments such as staging, each with its own branch, later. It builds on GitHub
                Actions, which signs in to Floor with GitHub&apos;s own token, so there&apos;s no secret to copy.
              </span>
            </div>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Repository" htmlFor="np-repo" error={show('repo')} hint="Picked from the list, or typed as owner/name.">
                <Input id="np-repo" value={repo} onChange={(e) => setRepo(e.target.value)} placeholder="inlights3/street-lights" className="font-mono" />
              </Field>
              <Field label="Production branch" htmlFor="np-branch" error={show('branch')}>
                <Input id="np-branch" value={branch} onChange={(e) => setBranch(e.target.value)} className="font-mono" />
              </Field>
            </div>
          </div>
          <div className="flex flex-col gap-2 border-t border-divider pt-5">
            <span className="text-[15px] font-extrabold text-heading">What Floor sets up for it</span>
            <Sets slug={shown} repo={repo.trim()} />
            <span className="text-[13px] text-muted-foreground">
              Its database and cache are made when it needs them, from its Data page.
            </span>
          </div>
          {error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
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
