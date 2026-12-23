import { useQueryClient } from '@tanstack/react-query'
import { BoxIcon, CpuIcon, DatabaseIcon, GitBranchIcon, GlobeIcon, LinkIcon, type LucideIcon, RocketIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate } from 'react-router'

import { GithubMark } from '@/components/brand/GithubMark'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { ColorPicker } from '@/components/project/ColorPicker'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { type FloorTomlTarget, type GithubFloorToml, type GithubRepository, type Project, api, errorMessage } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { usePaneCrumb } from '@/lib/crumb'
import { projectAddress } from '@/lib/hosts'
import { paths } from '@/lib/paths'
import { useCreateProject, useFloorTeam, useGithubBranches, useGithubFloorToml, useGithubRepositories, useLinkRepo, useProjects } from '@/lib/queries'
import { formatAgo, timeZoneName } from '@/lib/utils'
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

/** "street-lights" → "Street lights". */
function nameFromRepo(repo: string) {
  const words = repo.replace(/[-_.]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

const Mono = ({ children }: { children: React.ReactNode }) => <span className="font-mono text-[0.93em]">{children}</span>

/** Where a field's value came from, once a repository fills the page in. */
function Source({ from }: { from: 'floor.toml' | 'Detected' | 'Edited' }) {
  return (
    <Badge tone={from === 'floor.toml' ? 'brand' : from === 'Edited' ? 'warning' : 'info'} className={from === 'floor.toml' ? 'rounded-md font-mono text-[11.5px]' : 'rounded-md text-[11.5px]'}>
      {from}
    </Badge>
  )
}

/** One thing the project gets. */
function Gets({ icon: Icon, name, children, end }: { icon: LucideIcon; name: string; children: React.ReactNode; end?: React.ReactNode }) {
  return (
    <li className="flex items-center gap-3.5 border-b border-divider px-5 py-3 last:border-b-0">
      <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-muted-foreground">
        <Icon className="size-4" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-[14px] font-medium text-ink">{name}</span>
        <span className="text-[13.5px] [overflow-wrap:anywhere] text-muted-foreground">{children}</span>
      </div>
      {end}
    </li>
  )
}

/** A target of the repository's floor.toml: "Site from web/dist, served at lights.yarrel.com". */
function Target({ t }: { t: FloorTomlTarget }) {
  const icon = t.kind === 'site' ? GlobeIcon : BoxIcon
  const end = t.memory_mb ? <span className="shrink-0 text-[13px] text-muted-foreground tabular-nums">{t.memory_mb} MB</span> : undefined
  return (
    <Gets icon={icon} name={t.name} end={end}>
      {t.kind === 'site' ? (
        <>
          Site from <Mono>{t.dir ?? '.'}</Mono>
        </>
      ) : t.kind === 'backend' ? (
        'Backend'
      ) : (
        'App'
      )}
      {t.hostname ? (
        <>
          , at <Mono>{t.hostname}</Mono>
        </>
      ) : null}
    </Gets>
  )
}

/** The rail's copy of the file, with its keys, strings and comments told apart. */
function Toml({ file }: { file: GithubFloorToml }) {
  return (
    <pre className="m-0 max-h-[420px] overflow-auto rounded-lg border border-divider bg-inner px-3.5 py-3 font-mono text-[12px] leading-relaxed text-foreground">
      {file.text
        .trimEnd()
        .split('\n')
        .map((line, i) => {
          const kv = /^(\s*[\w.-]+)(\s*=\s*)(.*)$/.exec(line)
          return (
            <span key={i} className="block min-h-[1.625em]">
              {/^\s*#/.test(line) ? (
                <span className="text-faint">{line}</span>
              ) : /^\s*\[/.test(line) ? (
                <span className="text-ink">{line}</span>
              ) : kv ? (
                <>
                  <span className="text-info">{kv[1]}</span>
                  <span className="text-faint">{kv[2]}</span>
                  <span className={/^["']/.test(kv[3]) ? 'text-success' : 'text-ink'}>{kv[3]}</span>
                </>
              ) : (
                line
              )}
            </span>
          )
        })}
    </pre>
  )
}

/** The numbered lines of "After you create it". */
function Steps({ steps }: { steps: React.ReactNode[] }) {
  return (
    <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
      {steps.map((s, i) => (
        <li key={i} className="flex gap-3">
          <span aria-hidden="true" className="grid size-5 shrink-0 place-items-center rounded-full bg-muted text-[11.5px] font-medium text-muted-foreground tabular-nums">
            {i + 1}
          </span>
          <span className="min-w-0 text-foreground">{s}</span>
        </li>
      ))}
    </ol>
  )
}

/**
 * Make a project: its name, short name and colour, and for Floor's own team the repository that
 * deploys it. With Floor's GitHub App, the repository is picked from a list and its floor.toml
 * fills the page in; without one, it's typed.
 */
export function NewProject() {
  usePaneCrumb('New project')
  const navigate = useNavigate()
  const qc = useQueryClient()
  const create = useCreateProject()
  const link = useLinkRepo()
  const projects = useProjects()
  // null while a repository or its floor.toml still says it.
  const [typedName, setTypedName] = useState<string | null>(null)
  const [typedSlug, setTypedSlug] = useState<string | null>(null)
  const [color, setColor] = useState('')
  const [picked, setPicked] = useState<GithubRepository | null>(null)
  const [typedRepo, setTypedRepo] = useState('')
  const [branch, setBranch] = useState('')
  const [touched, setTouched] = useState(false)
  const [colorError, setColorError] = useState<unknown>(null)
  /** Made already, when only linking its repository failed: trying again links it, and no more. */
  const [made, setMade] = useState<Project | null>(null)

  // Linking a repository goes through Floor's GitHub App, which is Floor's own team's for now.
  const mayLink = useFloorTeam()
  const github = useGithubRepositories(mayLink)
  const withApp = github.data?.configured === true
  const repo = withApp ? (picked?.full_name ?? '') : typedRepo.trim()
  const repoOk = /^[\w.-]+\/[\w.-]+$/.test(repo)

  // Only a branch with a floor.toml (built for Floor) can go live: Floor refuses any other.
  const branches = useGithubBranches(repo, withApp && repoOk)
  const built = (branches.data?.branches ?? []).filter((b) => b.floor_toml !== false)
  const auto = built.find((b) => b.name === branches.data?.default_branch)?.name ?? built[0]?.name ?? ''
  const live = withApp ? (built.some((b) => b.name === branch) ? branch : auto) : branch.trim() || 'main'
  const file = useGithubFloorToml(repo, live, withApp && repoOk && built.length > 0)
  const toml = withApp && picked ? file.data : undefined

  const name = typedName ?? (picked ? nameFromRepo(picked.full_name.split('/')[1] ?? '') : '')
  const slug = typedSlug ?? toml?.project ?? suggestSlug(name)
  const pick = color || projectColor(slug || 'new')
  const taken = projects.data?.find((p) => p.slug === slug)
  const problems = {
    name: name.trim() ? null : 'Give it a name.',
    slug: slugError(slug) ?? (taken && !made ? `${taken.name} already has this short name.` : null),
    repo: repo && !repoOk ? 'owner/name, e.g. acme/dashboard' : null,
    branch: !picked
      ? null
      : branches.error
        ? errorMessage(branches.error)
        : branches.data && built.length === 0
          ? 'No branch has a floor.toml, so it isn’t built for Floor yet. Add one, push it, then pick the repository again.'
          : null,
  }
  const bad = Object.values(problems).some(Boolean)
  const looking = withApp && repoOk && (branches.isPending || file.isLoading)
  const busy = create.isPending || link.isPending || looking
  const error = create.error ?? link.error ?? colorError

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (bad) return
    setColorError(null)
    let project = made
    if (!project) {
      project = await create.mutateAsync({ slug, name: name.trim(), hostnames: [] }).catch(() => null)
      if (!project) return
      // Set after the project exists; failing it only leaves the picked colour and UTC.
      await api
        .updateProject(project.slug, { color: color || undefined, timezone: timeZoneName() })
        .catch((e: unknown) => color && setColorError(e))
      await qc.invalidateQueries({ queryKey: ['projects'] })
    }
    if (repo) {
      const ok = await link
        .mutateAsync({ slug: project.slug, repository: repo, production_branch: live })
        .then(() => true)
        .catch(() => false)
      if (!ok) {
        setMade(project)
        return
      }
    }
    navigate(paths.project(project.slug))
  }

  const show = (k: keyof typeof problems) => (touched ? problems[k] : null)
  const s = slug || 'short-name'
  const hosts = [...new Set((toml?.targets ?? []).flatMap((t) => (t.hostname ? [t.hostname.split('/')[0]] : [])))]
  const targets = toml?.targets ?? []
  // Its own on Floor's domain, where this Floor has one: nothing to set up.
  const address = projectAddress(s)
  const elsewhere = toml?.project && slug !== toml.project
  return (
    <>
      <PageHeader title="New project" description="Each product gets one: its own devices, data, messages and deploys, kept apart from the others." />
      <form onSubmit={submit} noValidate className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {mayLink ? (
            <Card aria-labelledby="np-repository" className="gap-0 overflow-hidden p-0">
              <CardHeader className="border-b border-divider">
                <CardTitle id="np-repository">Repository</CardTitle>
                <span className="text-[13px] text-muted-foreground">
                  {picked || !withApp ? 'From GitHub, through the Floor app' : 'Pick one, or link it later from the project’s settings'}
                </span>
              </CardHeader>
              {picked ? (
                <div className="flex flex-wrap items-center gap-x-3.5 gap-y-3 px-5 py-4">
                  <span aria-hidden="true" className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">
                    <GithubMark className="size-[18px]" />
                  </span>
                  <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="truncate font-mono text-[14px] text-ink">{picked.full_name}</span>
                    <span className="flex flex-wrap gap-x-3 text-[13px] text-muted-foreground">
                      {live ? (
                        <span className="inline-flex items-center gap-1.5">
                          <GitBranchIcon className="size-3.5" aria-hidden="true" />
                          {live}
                        </span>
                      ) : null}
                      <span>{picked.pushed_at ? `Pushed ${formatAgo(picked.pushed_at)}` : 'Nothing pushed yet'}</span>
                      <span>{picked.private ? 'Private' : 'Public'}</span>
                    </span>
                  </div>
                  {looking ? (
                    <span role="status" className="text-[13px] text-muted-foreground">
                      Reading floor.toml…
                    </span>
                  ) : toml ? (
                    <Badge tone={toml.problem ? 'warning' : 'success'}>{toml.problem ? `${toml.path} needs a look` : `${toml.path} found`}</Badge>
                  ) : null}
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setPicked(null)
                      setBranch('')
                    }}
                  >
                    Change
                  </Button>
                  {problems.branch || toml?.problem || file.error ? (
                    <p className="m-0 basis-full text-[14px] text-destructive" role="alert">
                      {problems.branch ?? (toml?.problem ? `Floor can’t use ${toml.path}: ${toml.problem}.` : errorMessage(file.error))}
                    </p>
                  ) : null}
                </div>
              ) : github.data && !withApp ? (
                <CardContent className="flex flex-col gap-4 py-5">
                  <div className="grid grid-cols-1 gap-4 @min-[600px]/pane:grid-cols-2">
                    <Field label="Repository" htmlFor="np-repo" error={show('repo')} hint="Leave it empty to link one later.">
                      <Input id="np-repo" value={typedRepo} onChange={(e) => setTypedRepo(e.target.value)} placeholder="acme/dashboard" className="font-mono" />
                    </Field>
                    <Field label="Production branch" htmlFor="np-branch" hint="Its pushes go live.">
                      <Input id="np-branch" value={branch} onChange={(e) => setBranch(e.target.value)} placeholder="main" className="font-mono" />
                    </Field>
                  </div>
                  <p className="m-0 text-[13.5px] text-muted-foreground">
                    With a GitHub App of your own, this lists your repositories and deploys report back as checks.{' '}
                    <a href="https://github.com/alihussnainrb/floor/blob/main/docs/deploys.md#the-floor-github-app" target="_blank" rel="noreferrer">
                      Set it up
                    </a>
                  </p>
                </CardContent>
              ) : (
                <RepoPicker onPick={setPicked} />
              )}
            </Card>
          ) : null}

          <Card aria-labelledby="np-project" className="gap-0 overflow-hidden p-0">
            <CardHeader className="border-b border-divider">
              <CardTitle id="np-project">Project</CardTitle>
            </CardHeader>
            <CardContent className="grid grid-cols-1 gap-x-5 gap-y-5 py-5 @min-[600px]/pane:grid-cols-2">
              <Field label="Name" htmlFor="np-name" error={show('name')} tag={picked ? <Source from={typedName === null ? 'Detected' : 'Edited'} /> : null}>
                <Input id="np-name" value={name} onChange={(e) => setTypedName(e.target.value)} placeholder="Street lights" autoFocus={!mayLink} />
              </Field>
              <Field
                label="Short name"
                htmlFor="np-slug"
                error={show('slug') ?? (taken && !made ? problems.slug : null)}
                hint={
                  elsewhere ? (
                    <>
                      floor.toml says <Mono>{toml.project}</Mono>. Change it there too, or its deploys won&apos;t find this project.
                    </>
                  ) : (
                    'Its device topics, database and files use it. It can’t change later.'
                  )
                }
                tag={picked ? <Source from={typedSlug !== null ? 'Edited' : toml?.project ? 'floor.toml' : 'Detected'} /> : null}
              >
                <Input id="np-slug" value={slug} onChange={(e) => setTypedSlug(e.target.value.toLowerCase())} placeholder="street-lights" className="font-mono" autoCapitalize="none" spellCheck={false} />
              </Field>
              {picked && built.length > 0 ? (
                <Field
                  label="Production branch"
                  htmlFor="np-branch"
                  hint={branches.data?.more ? 'Its pushes go live. The first 100 branches are listed.' : 'Its pushes go live. It needs a floor.toml.'}
                  tag={<Source from={branch && branch !== auto ? 'Edited' : 'Detected'} />}
                >
                  <Select
                    id="np-branch"
                    aria-label="Production branch"
                    value={live}
                    onValueChange={setBranch}
                    className="w-full font-mono"
                    options={(branches.data?.branches ?? []).map((b) => ({
                      value: b.name,
                      disabled: b.floor_toml === false,
                      label: (
                        <span className="flex items-center gap-2">
                          <span className="font-mono">{b.name}</span>
                          {b.floor_toml === false ? <span className="text-[13px] text-subtle">no floor.toml</span> : null}
                        </span>
                      ),
                    }))}
                  />
                </Field>
              ) : null}
              <div className="flex flex-col gap-1.5">
                <span id="np-color" className="text-[14px] font-medium text-heading">
                  Colour
                </span>
                <ColorPicker labelId="np-color" value={pick} onChange={setColor} />
                <p className="m-0 text-[14px] text-muted-foreground">Its mark in the sidebar and All projects.</p>
              </div>
            </CardContent>
          </Card>

          <Card aria-labelledby="np-gets" className="gap-0 overflow-hidden p-0">
            <CardHeader className="border-b border-divider">
              <CardTitle id="np-gets">What it sets up</CardTitle>
            </CardHeader>
            <ul className="m-0 flex list-none flex-col p-0">
              {targets.map((t) => (
                <Target key={`${t.kind}-${t.name}`} t={t} />
              ))}
              {address ? (
                <Gets icon={LinkIcon} name={address}>
                  Its own address, with its certificate. Nothing to set up.
                </Gets>
              ) : null}
              {hosts.filter((h) => h !== address).map((h) => (
                <Gets key={h} icon={LinkIcon} name={h}>
                  Needs one DNS record. Floor shows it once the project exists.
                </Gets>
              ))}
              <Gets icon={CpuIcon} name="Device sign-in and topics">
                <Mono>
                  {s}:&lt;hardware id&gt;
                </Mono>{' '}
                on <Mono>{s}/…</Mono>
              </Gets>
              <Gets icon={DatabaseIcon} name="Files, key-value and queues">
                Kept apart under <Mono>{s}</Mono>. A database and a cache are one click away on its Data page.
              </Gets>
              {targets.length ? null : (
                <Gets icon={RocketIcon} name="Deploys">
                  {repoOk ? (
                    <>
                      A push to <Mono>{live || 'main'}</Mono> of <Mono>{repo}</Mono> goes live
                    </>
                  ) : (
                    <>
                      From your computer with <Mono>floor deploy</Mono>, or from a repository
                    </>
                  )}
                </Gets>
              )}
            </ul>
          </Card>

          {error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {made && link.error ? `${made.name} is made, but its repository isn’t linked. ` : null}
              {errorMessage(error)}
            </p>
          ) : null}
          <div className="flex flex-wrap justify-end gap-2.5">
            <Button variant="secondary" asChild>
              {made ? <Link to={paths.project(made.slug)}>Open {made.name}</Link> : <Link to={paths.home}>Cancel</Link>}
            </Button>
            <Button type="submit" disabled={busy}>
              {create.isPending ? 'Creating…' : link.isPending ? 'Linking…' : made ? 'Link it again' : 'Create project'}
            </Button>
          </div>
        </div>

        <aside aria-label="About the new project" className="rail">
          {toml ? (
            <RailSection title={toml.path}>
              <Toml file={toml} />
            </RailSection>
          ) : null}
          <RailSection title="After you create it">
            <Steps
              steps={[
                repoOk && targets.length ? (
                  <>
                    Push to <Mono>{live}</Mono>: Floor deploys {targets.map((t) => t.name).join(' and ')}
                    {hosts[0] ? (
                      <>
                        {' '}
                        and serves {targets.length > 1 ? 'them' : 'it'} at <Mono>{hosts[0]}</Mono>
                      </>
                    ) : null}
                    .
                  </>
                ) : (
                  <>
                    Run <Mono>floor deploy</Mono> in your product&apos;s folder, and its site or backend is live.
                  </>
                ),
                <>
                  Devices join with claim codes. Make them in Provisioning, or with <Mono>floor claim-codes create {s}</Mono>.
                </>,
                repoOk ? 'Every push goes live from then on, and pull requests get previews.' : 'Invite the people who work on it from Access, in its settings.',
              ]}
            />
          </RailSection>
        </aside>
      </form>
    </>
  )
}
