import { ExternalLinkIcon, LockIcon, SearchIcon } from 'lucide-react'
import { RadioGroup } from 'radix-ui'
import { useMemo, useState } from 'react'
import { Link } from 'react-router'

import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import type { GithubAccount, GithubRepository } from '@/lib/api'
import { errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useGithubRepositories, useProjects } from '@/lib/queries'
import { cn, formatDuration, secondsSince } from '@/lib/utils'

function pushed(r: GithubRepository) {
  const seen = r.pushed_at ? `pushed ${formatDuration(secondsSince(r.pushed_at))} ago` : 'nothing pushed yet'
  return `${r.private ? 'Private' : 'Public'} · ${seen}`
}

/** The repositories that can be picked have a floor.toml (or GitHub didn't say: Floor checks on linking). */
function FloorToml({ has }: { has: boolean | null }) {
  return has ? (
    <Badge tone="success" className="font-mono">
      floor.toml
    </Badge>
  ) : null
}

/**
 * A repository whose branches already deploy somewhere: shown with each branch and its
 * environment ("main → Street lights", "staging → Street lights · staging"), not picked.
 */
function Taken({ repo }: { repo: GithubRepository }) {
  const projects = useProjects()
  const named = (slug: string) => projects.data?.find((p) => p.slug === slug)
  const root = repo.links[0]?.root ?? ''
  return (
    <li className="flex min-h-14 items-center gap-3 rounded-[12px] px-3 py-2.5">
      <ProjectDot slug={root} color={named(root)?.color} size={22} />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate text-sm font-bold text-subtle">{repo.full_name.split('/')[1]}</span>
        <span className="flex flex-col gap-0.5 text-xs text-subtle">
          {repo.links.map((l) => (
            <span key={l.branch} className="break-words">
              <span className="font-mono">{l.branch}</span> deploys to{' '}
              <Link to={paths.project(l.project)} className="font-bold">
                {named(l.root)?.name ?? l.root}
                {l.environment === 'production' ? '' : ` · ${l.environment}`}
              </Link>
            </span>
          ))}
        </span>
      </span>
    </li>
  )
}

function Repos({
  account,
  value,
  onPick,
}: {
  account: GithubAccount
  value: string
  onPick: (r: GithubRepository) => void
}) {
  const [search, setSearch] = useState('')
  const q = search.trim().toLowerCase()
  const shown = account.repositories.filter((r) => !q || r.full_name.toLowerCase().includes(q))
  // Only repositories built for Floor (a floor.toml) can be picked; Floor checks again on linking.
  const free = shown.filter((r) => r.links.length === 0 && r.floor_toml !== false)
  const notForFloor = shown.filter((r) => r.links.length === 0 && r.floor_toml === false)
  const taken = shown.filter((r) => r.links.length > 0)
  const picked = account.repositories.find((r) => r.full_name.toLowerCase() === value.trim().toLowerCase())

  if (account.error) {
    return (
      <p className="m-0 rounded-[12px] bg-background px-3.5 py-3 text-[13px] text-destructive" role="alert">
        GitHub didn&apos;t list {account.login}&apos;s repositories: {account.error}
      </p>
    )
  }
  if (account.repositories.length === 0) {
    return (
      <p className="m-0 rounded-[12px] bg-background px-3.5 py-3 text-[13px]">
        The App can&apos;t read any of {account.login}&apos;s repositories yet.
      </p>
    )
  }
  return (
    <>
      <label className="flex h-10 items-center gap-2 rounded-sm border border-input bg-white px-3 text-muted-foreground focus-within:border-brand">
        <SearchIcon className="size-4 shrink-0" aria-hidden="true" />
        <span className="sr-only">Search repositories</span>
        <Input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          // Enter here mustn't make the project.
          onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
          placeholder="Search"
          className="h-full border-0 bg-transparent px-0 py-0 outline-none focus-visible:outline-none"
        />
      </label>
      <div className="flex max-h-[440px] flex-col gap-1 overflow-y-auto">
        {free.length ? (
          <RadioGroup.Root
            aria-label="Repository"
            value={picked && picked.links.length === 0 ? picked.full_name : ''}
            onValueChange={(v) => {
              const r = account.repositories.find((x) => x.full_name === v)
              if (r) onPick(r)
            }}
            className="flex flex-col gap-1"
          >
            {free.map((r) => (
              <RadioGroup.Item
                key={r.full_name}
                value={r.full_name}
                className={cn(
                  'group flex min-h-14 w-full cursor-pointer items-center gap-3 rounded-[12px] border border-transparent px-3 py-2.5 text-left hover:bg-background focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',
                  'data-[state=checked]:border-brand data-[state=checked]:bg-accent',
                )}
              >
                <span
                  aria-hidden="true"
                  className="flex size-[18px] shrink-0 items-center justify-center rounded-full border-2 border-[#B4BEC6] group-data-[state=checked]:border-brand"
                >
                  <RadioGroup.Indicator className="size-2 rounded-full bg-brand" />
                </span>
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="flex items-center gap-1.5 text-sm font-bold text-ink">
                    <span className="truncate">{r.full_name.split('/')[1]}</span>
                    {r.private ? <LockIcon className="size-3 shrink-0 text-subtle" aria-hidden="true" /> : null}
                  </span>
                  <span className="text-xs text-subtle">{pushed(r)}</span>
                </span>
                <FloorToml has={r.floor_toml} />
              </RadioGroup.Item>
            ))}
          </RadioGroup.Root>
        ) : null}
        {free.length === 0 && notForFloor.length > 0 ? (
          <p className="m-0 rounded-[12px] bg-background px-3.5 py-3 text-[13px]">
            None of these repositories is built for Floor yet. Add a <span className="font-mono">floor.toml</span> to
            one (see{' '}
            <a href="/docs/ship/deploy" target="_blank" rel="noreferrer" className="font-bold">
              Deploy
            </a>{' '}
            in the docs), push it, and it shows up here.
          </p>
        ) : null}
        {notForFloor.length ? (
          <div className="flex flex-col gap-1">
            <span className="px-3 pt-2 text-xs font-bold tracking-wide text-subtle uppercase">Not built for Floor</span>
            <ul className="m-0 flex list-none flex-col gap-1 p-0" aria-label="Not built for Floor">
              {notForFloor.map((r) => (
                <li key={r.full_name} className="flex min-h-12 items-center gap-3 rounded-[12px] px-3 py-2">
                  <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="flex items-center gap-1.5 text-sm font-bold text-subtle">
                      <span className="truncate">{r.full_name.split('/')[1]}</span>
                      {r.private ? <LockIcon className="size-3 shrink-0" aria-hidden="true" /> : null}
                    </span>
                    <span className="text-xs text-subtle">
                      No <span className="font-mono">floor.toml</span> on {r.default_branch}
                    </span>
                  </span>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        {taken.length ? (
          <ul className="m-0 flex list-none flex-col gap-1 p-0" aria-label="Already in a project">
            {taken.map((r) => (
              <Taken key={r.full_name} repo={r} />
            ))}
          </ul>
        ) : null}
        {shown.length === 0 ? (
          <p className="m-0 px-3 py-2.5 text-[13px] text-subtle">No repository matches “{search.trim()}”.</p>
        ) : null}
      </div>
    </>
  )
}

/** How to give Floor its GitHub App, for a Floor without one. */
function NotSetUp() {
  return (
    <div className="flex flex-col gap-2.5 rounded-[12px] border border-dashed border-input bg-background p-4">
      <span className="text-[15px] font-extrabold text-heading">Floor isn&apos;t connected to GitHub yet</span>
      <span className="text-[13px]">
        With the Floor GitHub App, this list shows the repositories it may read, and deploys report back to GitHub
        as checks and pull request comments.
      </span>
      <ol className="m-0 flex list-decimal flex-col gap-1 pl-5 text-[13px]">
        <li>Make a GitHub App in your organization&apos;s settings, as docs/deploys.md describes.</li>
        <li>
          Give floord its id, private key and webhook secret under{' '}
          <span className="font-mono text-xs">deploys.github_app</span>, and restart it.
        </li>
        <li>Install the App on the repositories Floor should deploy.</li>
      </ol>
      <span className="text-[13px] text-subtle">Until then, type the repository in.</span>
    </div>
  )
}

/**
 * The repositories the Floor GitHub App can read, by account, to link with a click. Repositories
 * whose branches already deploy somewhere are shown with where, and can't be picked here.
 */
export function RepoPicker({ value, onPick }: { value: string; onPick: (r: GithubRepository) => void }) {
  const q = useGithubRepositories()
  const accounts = useMemo(() => q.data?.accounts ?? [], [q.data])
  const [chosen, setChosen] = useState('')
  const login = accounts.some((a) => a.login === chosen) ? chosen : (accounts[0]?.login ?? '')
  const account = accounts.find((a) => a.login === login)

  if (q.isPending) {
    return <p className="m-0 text-[13px] text-subtle">Asking GitHub for your repositories…</p>
  }
  if (q.error) {
    return (
      <div className="flex flex-col gap-2">
        <p className="m-0 text-[13px] text-destructive" role="alert">
          {errorMessage(q.error)}
        </p>
        <span className="text-[13px] text-subtle">You can still type the repository in.</span>
        <Button type="button" variant="secondary" className="self-start" onClick={() => void q.refetch()}>
          Ask again
        </Button>
      </div>
    )
  }
  if (!q.data.configured) return <NotSetUp />
  if (!account) {
    return (
      <div className="flex flex-col gap-2.5 rounded-[12px] border border-dashed border-input bg-background p-4">
        <span className="text-[15px] font-extrabold text-heading">Floor can&apos;t see GitHub yet</span>
        <span className="text-[13px]">
          Add the Floor app to your GitHub organization and choose the repositories it may read. Then come back to
          this page.
        </span>
        {q.data.install_url ? (
          <Button asChild className="self-start">
            <a href={q.data.install_url} target="_blank" rel="noreferrer">
              Add Floor to GitHub
              <ExternalLinkIcon className="size-4" aria-hidden="true" />
            </a>
          </Button>
        ) : null}
      </div>
    )
  }
  return (
    <div className="flex flex-col gap-3">
      <Select
        aria-label="GitHub account"
        value={login}
        onValueChange={setChosen}
        options={accounts.map((a) => ({
          value: a.login,
          label: `${a.login}${a.kind === 'User' ? ' (personal)' : ''}`,
        }))}
        className="font-bold"
      />
      <Repos key={account.login} account={account} value={value} onPick={onPick} />
      <span className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-subtle">
        {account.settings_url ? (
          <span>
            Not listed?{' '}
            <a href={account.settings_url} target="_blank" rel="noreferrer" className="font-bold">
              Let Floor see more repositories
            </a>
          </span>
        ) : null}
        {q.data.install_url ? (
          <a href={q.data.install_url} target="_blank" rel="noreferrer" className="font-bold">
            Add another GitHub account
          </a>
        ) : null}
      </span>
    </div>
  )
}
